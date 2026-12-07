//! Minimal polling SDHCI driver for the Topaz microSD slot.
//!
//! DTB node: `soc/mmc@4784000`, compatible `qcom,sm6225-sdhci` /
//! `qcom,sdhci-msm-v5`. Only single-block PIO reads are implemented. The
//! bootloader is currently expected to leave regulators, pinmux and interface
//! clocks usable. RPM regulator setup is still required for a full cold start.
//! The SDCC2 reset and low-speed clock/DLL sequence follows the working U-Boot
//! `msm_sdhci` driver rather than the higher-level Linux clocking path.

use super::super::registers::mmio::{read32, write32};
use core::fmt;
use spin::Mutex;

#[cfg(feature = "sm6225")]
macro_rules! sd_log {
    ($($arg:tt)*) => { crate::fb_println!($($arg)*) };
}
#[cfg(not(feature = "sm6225"))]
macro_rules! sd_log {
    ($($arg:tt)*) => {{}};
}

const GCC_BASE: u64 = 0x0140_0000;
const GCC_GPLL0_STATUS: u64 = GCC_BASE;
const GCC_GPLL0_ENABLE_VOTE: u64 = GCC_BASE + 0x7_9000;
const GCC_SDCC2_BCR: u64 = GCC_BASE + 0x1e000;
const GCC_SDCC2_APPS_CBCR: u64 = GCC_BASE + 0x1e004;
const GCC_SDCC2_AHB_CBCR: u64 = GCC_BASE + 0x1e008;
const GCC_SDCC2_APPS_CMD_RCGR: u64 = GCC_BASE + 0x1e00c;
const TLMM_SOUTH: u64 = 0x0090_0000;
const TLMM_EAST: u64 = 0x00d0_0000;
const SDC2_PIN_CONTROL: u64 = TLMM_SOUTH + 0x73000;
const SD_CD_PIN: u32 = 88;
const SD_CD_CONTROL: u64 = TLMM_EAST + SD_CD_PIN as u64 * 0x1000;
const SD_CD_IO: u64 = SD_CD_CONTROL + 4;

const SDHCI_BLOCK_SIZE: u64 = 0x04;
const SDHCI_BLOCK_COUNT: u64 = 0x06;
const SDHCI_ARGUMENT: u64 = 0x08;
const SDHCI_TRANSFER_MODE: u64 = 0x0c;
const SDHCI_COMMAND: u64 = 0x0e;
const SDHCI_RESPONSE: u64 = 0x10;
const SDHCI_BUFFER: u64 = 0x20;
const SDHCI_PRESENT_STATE: u64 = 0x24;
const SDHCI_POWER_CONTROL: u64 = 0x29;
const SDHCI_CLOCK_CONTROL: u64 = 0x2c;
const SDHCI_TIMEOUT_CONTROL: u64 = 0x2e;
const SDHCI_SOFTWARE_RESET: u64 = 0x2f;
const SDHCI_INT_STATUS: u64 = 0x30;
const SDHCI_CAPABILITIES: u64 = 0x40;
const CORE_DLL_CONFIG: u64 = 0x200;
const CORE_DLL_PDN: u32 = 1 << 29;
const CORE_DLL_RST: u32 = 1 << 30;
const CORE_VENDOR_SPEC: u64 = 0x20c;
const CORE_VENDOR_SPEC_POR: u32 = 0x0a9c;
const CORE_VENDOR_CAPABILITIES: u64 = 0x21c;
const CORE_VERSION: u64 = 0x318;
const SDHCI_HOST_VERSION: u64 = 0xfe;

const PRESENT_CMD_INHIBIT: u32 = 1 << 0;
const PRESENT_DATA_INHIBIT: u32 = 1 << 1;
const PRESENT_CARD_INSERTED: u32 = 1 << 16;

const CLOCK_INTERNAL_EN: u16 = 1 << 0;
const CLOCK_INTERNAL_STABLE: u16 = 1 << 1;
const CLOCK_SD_EN: u16 = 1 << 2;
const RESET_ALL: u8 = 1 << 0;
const RESET_CMD: u8 = 1 << 1;
const RESET_DATA: u8 = 1 << 2;
const CMD8_INIT_ATTEMPTS: usize = 3;

const INT_CMD_COMPLETE: u32 = 1 << 0;
const INT_DATA_END: u32 = 1 << 1;
const INT_BUFFER_READ_READY: u32 = 1 << 5;
const INT_ERROR: u32 = 1 << 15;
const TRANSFER_READ: u16 = 1 << 4;

const RESPONSE_NONE: u16 = 0;
const RESPONSE_136: u16 = 1;
const RESPONSE_48: u16 = 2;
const RESPONSE_48_BUSY: u16 = 3;
const RESPONSE_BUSY_BIT: u16 = 1;
const CMD_CRC_ENABLE: u16 = 1 << 3;
const CMD_INDEX_CHECK: u16 = 1 << 4;
const CMD_DATA_PRESENT: u16 = 1 << 5;

const CMD0: u16 = 0;
const CMD2: u16 = 2;
const CMD3: u16 = 3;
const CMD7: u16 = 7;
const CMD8: u16 = 8;
const CMD16: u16 = 16;
const CMD17: u16 = 17;
const CMD55: u16 = 55;
const ACMD41: u16 = 41;

// Match U-Boot's real-time limits. Iteration-count timeouts made release builds
// give up before the physical card was ready, while slower debug builds worked.
const RESET_TIMEOUT_US: u64 = 100_000;
const CLOCK_TIMEOUT_US: u64 = 100_000;
const COMMAND_INHIBIT_TIMEOUT_US: u64 = 100_000;
const COMMAND_STATUS_TIMEOUT_US: u64 = 1_000_000;
const DATA_TIMEOUT_US: u64 = 1_000_000;
const CARD_READY_TIMEOUT_US: u64 = 1_000_000;

#[inline]
fn read8(address: u64) -> u8 {
    unsafe { core::ptr::read_volatile(address as *const u8) }
}

#[inline]
fn write8(address: u64, value: u8) {
    unsafe { core::ptr::write_volatile(address as *mut u8, value) }
}

#[inline]
fn read16(address: u64) -> u16 {
    unsafe { core::ptr::read_volatile(address as *const u16) }
}

#[inline]
fn write16(address: u64, value: u16) {
    unsafe { core::ptr::write_volatile(address as *mut u16, value) }
}

struct Deadline {
    start: u64,
    ticks: u64,
}

impl Deadline {
    fn after_us(us: u64) -> Self {
        let frequency: u64;
        let start: u64;
        unsafe {
            core::arch::asm!("mrs {0}, cntfrq_el0", out(reg) frequency, options(nostack));
            core::arch::asm!("mrs {0}, cntpct_el0", out(reg) start, options(nostack));
        }
        Self {
            start,
            ticks: us.saturating_mul(frequency.max(1)) / 1_000_000,
        }
    }

    fn expired(&self) -> bool {
        let now: u64;
        unsafe {
            core::arch::asm!("mrs {0}, cntpct_el0", out(reg) now, options(nostack));
        }
        now.wrapping_sub(self.start) >= self.ticks
    }
}

fn wait_us(us: u64) {
    let deadline = Deadline::after_us(us);
    while !deadline.expired() {
        core::hint::spin_loop();
    }
}

fn configure_pins() {
    // U-Boot's SM6115 pinctrl driver deliberately leaves special pins 113..120
    // untouched: SDC2 is already configured by ABL. Do not overwrite its drive
    // strength and bias settings here; only configure the ordinary CD GPIO.
    sd_log!(
        "       SD: SDC2 pins before={:#x}",
        read32(SDC2_PIN_CONTROL)
    );

    // GPIO88: GPIO function, input, 2 mA, pull-up (active-high card detect).
    let cd = (read32(SD_CD_CONTROL) & !0x3ff) | (0x3 << 0);
    write32(SD_CD_CONTROL, cd);
    wait_us(10_000);
}

fn configure_gcc() -> Result<(), SdError> {
    // U-Boot resets the entire SDCC2 block before enabling its interface.
    write32(GCC_SDCC2_BCR, read32(GCC_SDCC2_BCR) | 1);
    wait_us(200);
    write32(GCC_SDCC2_BCR, read32(GCC_SDCC2_BCR) & !1);
    wait_us(200);

    // Vote for GPLL0 (600 MHz), then select it with pre-divider 3 for a
    // 200 MHz core. Generic SDHCI subsequently derives the 400 kHz bus clock.
    if read32(GCC_GPLL0_STATUS) & (1 << 31) == 0 {
        write32(GCC_GPLL0_ENABLE_VOTE, read32(GCC_GPLL0_ENABLE_VOTE) | 1);
        let deadline = Deadline::after_us(CLOCK_TIMEOUT_US);
        while read32(GCC_GPLL0_STATUS) & (1 << 31) == 0 {
            if deadline.expired() {
                return Err(SdError::ClockTimeout);
            }
            core::hint::spin_loop();
        }
    }
    write32(GCC_SDCC2_APPS_CMD_RCGR + 8, 0);
    write32(GCC_SDCC2_APPS_CMD_RCGR + 12, 0);
    write32(GCC_SDCC2_APPS_CMD_RCGR + 16, 0xff);
    let config = read32(GCC_SDCC2_APPS_CMD_RCGR + 4);
    let config = (config & !((0x1f << 0) | (0x7 << 8) | (0x3 << 12) | (1 << 20))) | 5 | (1 << 8);
    write32(GCC_SDCC2_APPS_CMD_RCGR + 4, config);
    write32(GCC_SDCC2_APPS_CMD_RCGR, read32(GCC_SDCC2_APPS_CMD_RCGR) | 1);
    let deadline = Deadline::after_us(CLOCK_TIMEOUT_US);
    loop {
        if read32(GCC_SDCC2_APPS_CMD_RCGR) & 1 == 0 {
            write32(GCC_SDCC2_AHB_CBCR, read32(GCC_SDCC2_AHB_CBCR) | 1);
            write32(GCC_SDCC2_APPS_CBCR, read32(GCC_SDCC2_APPS_CBCR) | 1);
            sd_log!(
                "       SD: GPLL0={:#x} RCG={:#x} APPS={:#x} AHB={:#x}",
                read32(GCC_GPLL0_STATUS),
                read32(GCC_SDCC2_APPS_CMD_RCGR + 4),
                read32(GCC_SDCC2_APPS_CBCR),
                read32(GCC_SDCC2_AHB_CBCR)
            );
            return Ok(());
        }
        if deadline.expired() {
            return Err(SdError::ClockTimeout);
        }
        core::hint::spin_loop();
    }
}

pub struct SdhciController {
    base: u64,
    initialized: bool,
    rca: u32,
    high_capacity: bool,
}

impl SdhciController {
    pub const fn new(base: u64) -> Self {
        Self {
            base,
            initialized: false,
            rca: 0,
            high_capacity: false,
        }
    }

    pub fn init(&mut self) -> Result<(), SdError> {
        self.initialized = false;
        configure_pins();
        configure_gcc()?;
        sd_log!("       SD: SDC2 pins after={:#x}", read32(SDC2_PIN_CONTROL));
        self.reset()?;
        write32(self.base + CORE_VENDOR_SPEC, CORE_VENDOR_SPEC_POR);
        let version = read32(self.base + CORE_VERSION);
        let major = version >> 28;
        let minor = version & 0xff;
        if major >= 1 && minor != 0x11 && minor != 0x12 {
            let capabilities = read32(self.base + SDHCI_CAPABILITIES)
                | (1 << 25) // 3.0 V bus power
                | (1 << 18); // 8-bit host capability (the card bus remains 4-bit)
            write32(self.base + CORE_VENDOR_CAPABILITIES, capabilities);
        }
        sd_log!(
            "       SD: core={:#x} SDHCI version={:#x}",
            version,
            read16(self.base + SDHCI_HOST_VERSION)
        );

        let cd_control = read32(SD_CD_CONTROL);
        let cd_io = read32(SD_CD_IO);
        let present = read32(self.base + SDHCI_PRESENT_STATE);
        let capabilities = read32(self.base + SDHCI_CAPABILITIES);
        sd_log!(
            "       SD: CD ctl={:#x} io={:#x} present={:#x}",
            cd_control,
            cd_io,
            present
        );
        sd_log!("       SD: capabilities={:#x}", capabilities);
        write32(self.base + 0x34, 0); // SDHCI host control 2: legacy timing.
        // Poll normal/error command and data status, with signals masked as in
        // U-Boot. Do not erase command errors before the polling loop reads them.
        write32(self.base + SDHCI_INT_STATUS, 0xffff_ffff);
        write32(self.base + SDHCI_INT_STATUS + 4, 0x0000_0137);
        write32(self.base + SDHCI_INT_STATUS + 8, 0);

        // Physical Topaz probing and the mainline DT both show GPIO88 high with
        // a card inserted, despite the old vendor overlay declaring active-low.
        // The SDHCI internal card-present bit is not wired to this slot.
        if cd_io & 1 == 0 {
            return Err(SdError::NoCard);
        }

        // Bus power on, 3.0 V signaling. L22A/L5A/L7A remain RPM-controlled;
        // ABL must have left these supplies enabled in this early implementation.
        write8(self.base + SDHCI_POWER_CONTROL, 0x0d);
        wait_us(10_000);
        write8(self.base + SDHCI_TIMEOUT_CONTROL, 0x0e);
        self.enable_clock(400_000)?;
        sd_log!("       SD: host clock stable; starting card protocol");
        self.card_init()?;
        self.initialized = true;
        Ok(())
    }

    fn reset(&self) -> Result<(), SdError> {
        write8(self.base + SDHCI_SOFTWARE_RESET, RESET_ALL);
        let deadline = Deadline::after_us(RESET_TIMEOUT_US);
        while read8(self.base + SDHCI_SOFTWARE_RESET) & RESET_ALL != 0 {
            if deadline.expired() {
                sd_log!(
                    "       SD: reset timeout reset={:#x} int={:#x} present={:#x}",
                    read8(self.base + SDHCI_SOFTWARE_RESET),
                    read32(self.base + SDHCI_INT_STATUS),
                    read32(self.base + SDHCI_PRESENT_STATE)
                );
                return Err(SdError::ResetTimeout);
            }
            core::hint::spin_loop();
        }
        Ok(())
    }

    fn reset_transfer_circuits(&self) -> Result<(), SdError> {
        // Both U-Boot and Linux reset CMD and DAT separately after a failed
        // command. In particular, a timed-out command can leave CMD_INHIBIT
        // asserted, so retrying without this recovery cannot make progress.
        for mask in [RESET_CMD, RESET_DATA] {
            write8(self.base + SDHCI_SOFTWARE_RESET, mask);
            let deadline = Deadline::after_us(RESET_TIMEOUT_US);
            while read8(self.base + SDHCI_SOFTWARE_RESET) & mask != 0 {
                if deadline.expired() {
                    sd_log!(
                        "       SD: line reset timeout mask={:#x} reset={:#x} int={:#x} present={:#x}",
                        mask,
                        read8(self.base + SDHCI_SOFTWARE_RESET),
                        read32(self.base + SDHCI_INT_STATUS),
                        read32(self.base + SDHCI_PRESENT_STATE)
                    );
                    return Err(SdError::ResetTimeout);
                }
                core::hint::spin_loop();
            }
        }
        write32(self.base + SDHCI_INT_STATUS, 0xffff_ffff);
        Ok(())
    }

    fn enable_clock(&self, frequency: u32) -> Result<(), SdError> {
        write16(self.base + SDHCI_CLOCK_CONTROL, 0);

        // Match U-Boot's low-speed setup: keep the DLL reset and powered down
        // below 100 MHz. Its generic SDHCI code, not its GCC callback, divides
        // the 200 MHz core into the requested identification clock.
        let mut dll = read32(self.base + CORE_DLL_CONFIG);
        dll |= CORE_DLL_RST;
        write32(self.base + CORE_DLL_CONFIG, dll);
        dll = read32(self.base + CORE_DLL_CONFIG) | CORE_DLL_PDN;
        write32(self.base + CORE_DLL_CONFIG, dll);

        let version = read16(self.base + SDHCI_HOST_VERSION) & 0xff;
        let divider = if version >= 2 {
            // SDHCI 3.0 stores half the actual even divisor.
            let mut actual = 2u16;
            while actual < 2046 && 200_000_000u32 / actual as u32 > frequency {
                actual += 2;
            }
            (actual / 2) & 0x3ff
        } else {
            let mut actual = 1u16;
            while actual < 256 && 200_000_000u32 / actual as u32 > frequency {
                actual *= 2;
            }
            (actual / 2) & 0xff
        };
        let clock_control = ((divider & 0xff) << 8) | ((divider >> 8) << 6);
        write16(
            self.base + SDHCI_CLOCK_CONTROL,
            clock_control | CLOCK_INTERNAL_EN,
        );
        let deadline = Deadline::after_us(CLOCK_TIMEOUT_US);
        loop {
            if read16(self.base + SDHCI_CLOCK_CONTROL) & CLOCK_INTERNAL_STABLE != 0 {
                let clock = clock_control | CLOCK_INTERNAL_EN | CLOCK_SD_EN;
                write16(self.base + SDHCI_CLOCK_CONTROL, clock);
                sd_log!(
                    "       SD: host clock={:#x} DLL={:#x}",
                    clock,
                    read32(self.base + CORE_DLL_CONFIG)
                );
                return Ok(());
            }
            if deadline.expired() {
                return Err(SdError::ClockTimeout);
            }
            core::hint::spin_loop();
        }
    }

    fn card_init(&mut self) -> Result<(), SdError> {
        let mut identified = false;
        let mut last_error = SdError::Timeout;
        for attempt in 0..CMD8_INIT_ATTEMPTS {
            if attempt != 0 {
                sd_log!("       SD: retrying CMD0/CMD8 attempt {}", attempt + 1);
                wait_us(10_000);
            }
            match self.send_command(CMD0, 0, RESPONSE_NONE).and_then(|_| {
                self.send_command(CMD8, 0x1aa, RESPONSE_48 | CMD_CRC_ENABLE | CMD_INDEX_CHECK)
            }) {
                Ok(response) => {
                    if response[0] & 0xfff != 0x1aa {
                        sd_log!("       SD: invalid CMD8 response={:#x}", response[0]);
                        return Err(SdError::InvalidCard);
                    }
                    identified = true;
                    break;
                }
                Err(error) => last_error = error,
            }
        }
        if !identified {
            return Err(last_error);
        }

        let mut ready = false;
        let mut last_ocr = 0;
        let deadline = Deadline::after_us(CARD_READY_TIMEOUT_US);
        loop {
            self.send_command(
                CMD55,
                self.rca << 16,
                RESPONSE_48 | CMD_CRC_ENABLE | CMD_INDEX_CHECK,
            )?;
            let response = self.send_command(ACMD41, 0x40ff_8000, RESPONSE_48)?;
            last_ocr = response[0];
            if response[0] & (1 << 31) != 0 {
                self.high_capacity = response[0] & (1 << 30) != 0;
                ready = true;
                break;
            }
            if deadline.expired() {
                break;
            }
            wait_us(1_000);
        }
        if !ready {
            sd_log!(
                "       SD: ACMD41 not ready OCR={:#x} int={:#x} present={:#x}",
                last_ocr,
                read32(self.base + SDHCI_INT_STATUS),
                read32(self.base + SDHCI_PRESENT_STATE)
            );
            return Err(SdError::CardReadyTimeout);
        }

        self.send_command(CMD2, 0, RESPONSE_136 | CMD_CRC_ENABLE)?;
        let response =
            self.send_command(CMD3, 0, RESPONSE_48 | CMD_CRC_ENABLE | CMD_INDEX_CHECK)?;
        self.rca = response[0] >> 16;
        self.send_command(
            CMD7,
            self.rca << 16,
            RESPONSE_48_BUSY | CMD_CRC_ENABLE | CMD_INDEX_CHECK,
        )?;
        self.send_command(CMD16, 512, RESPONSE_48 | CMD_CRC_ENABLE | CMD_INDEX_CHECK)?;
        Ok(())
    }

    fn send_command(&self, command: u16, argument: u32, flags: u16) -> Result<[u32; 4], SdError> {
        let inhibit_deadline = Deadline::after_us(COMMAND_INHIBIT_TIMEOUT_US);
        while read32(self.base + SDHCI_PRESENT_STATE) & PRESENT_CMD_INHIBIT != 0 {
            if inhibit_deadline.expired() {
                sd_log!(
                    "       SD: CMD{} inhibit timeout int={:#x} present={:#x}",
                    command,
                    read32(self.base + SDHCI_INT_STATUS),
                    read32(self.base + SDHCI_PRESENT_STATE)
                );
                self.reset_transfer_circuits()?;
                return Err(SdError::CommandInhibitTimeout);
            }
            core::hint::spin_loop();
        }

        write32(self.base + SDHCI_ARGUMENT, argument);
        write16(self.base + SDHCI_COMMAND, (command << 8) | flags);

        let status_deadline = Deadline::after_us(COMMAND_STATUS_TIMEOUT_US);
        loop {
            let status = read32(self.base + SDHCI_INT_STATUS);
            // This controller can omit the command-complete interrupt for an
            // R1b response; U-Boot accepts DAT lines becoming idle instead.
            if flags & RESPONSE_BUSY_BIT != 0
                && read32(self.base + SDHCI_PRESENT_STATE) & (0xf << 20) == 0
            {
                write32(self.base + SDHCI_INT_STATUS, status);
                wait_us(1_000);
                return Ok([0; 4]);
            }
            if status & INT_ERROR != 0 {
                write32(self.base + SDHCI_INT_STATUS, status);
                sd_log!("       SD: CMD{} error status={:#x}", command, status);
                self.reset_transfer_circuits()?;
                return Err(SdError::CommandFailed);
            }
            if status & INT_CMD_COMPLETE != 0 {
                write32(self.base + SDHCI_INT_STATUS, status);
                let response = [
                    read32(self.base + SDHCI_RESPONSE),
                    read32(self.base + SDHCI_RESPONSE + 4),
                    read32(self.base + SDHCI_RESPONSE + 8),
                    read32(self.base + SDHCI_RESPONSE + 12),
                ];
                // U-Boot waits 1 ms after each command on this MSM controller.
                wait_us(1_000);
                return Ok(response);
            }
            if status_deadline.expired() {
                break;
            }
            core::hint::spin_loop();
        }
        sd_log!(
            "       SD: CMD{} timeout int={:#x} present={:#x}",
            command,
            read32(self.base + SDHCI_INT_STATUS),
            read32(self.base + SDHCI_PRESENT_STATE)
        );
        self.reset_transfer_circuits()?;
        Err(SdError::Timeout)
    }

    /// Read one 512-byte sector using the SDHCI data FIFO.
    pub fn read_block(&mut self, block: u32, buffer: &mut [u8; 512]) -> Result<(), SdError> {
        if !self.initialized {
            return Err(SdError::NotInitialized);
        }
        let inhibit_deadline = Deadline::after_us(COMMAND_INHIBIT_TIMEOUT_US);
        while read32(self.base + SDHCI_PRESENT_STATE) & (PRESENT_CMD_INHIBIT | PRESENT_DATA_INHIBIT)
            != 0
        {
            if inhibit_deadline.expired() {
                sd_log!(
                    "       SD: sector {} inhibit timeout int={:#x} present={:#x}",
                    block,
                    read32(self.base + SDHCI_INT_STATUS),
                    read32(self.base + SDHCI_PRESENT_STATE)
                );
                return Err(SdError::ReadTimeout);
            }
            core::hint::spin_loop();
        }

        write16(self.base + SDHCI_BLOCK_SIZE, 512);
        write16(self.base + SDHCI_BLOCK_COUNT, 1);
        write16(self.base + SDHCI_TRANSFER_MODE, TRANSFER_READ);
        // With no other cards on SDCC2, a single block does not need the block
        // count enable bit. This matches U-Boot's single-block transfer mode.
        let argument = if self.high_capacity {
            block
        } else {
            block.checked_mul(512).ok_or(SdError::InvalidCard)?
        };
        self.send_command(
            CMD17,
            argument,
            RESPONSE_48 | CMD_CRC_ENABLE | CMD_INDEX_CHECK | CMD_DATA_PRESENT,
        )?;

        // Drain the FIFO before waiting for transfer-complete: the controller
        // may not finish the transfer while its PIO buffer is still full.
        let fifo_deadline = Deadline::after_us(DATA_TIMEOUT_US);
        loop {
            let status = read32(self.base + SDHCI_INT_STATUS);
            if status & INT_ERROR != 0 {
                return Err(SdError::DataFailed);
            }
            if status & INT_BUFFER_READ_READY != 0 {
                break;
            }
            if fifo_deadline.expired() {
                break;
            }
            core::hint::spin_loop();
        }
        if read32(self.base + SDHCI_INT_STATUS) & INT_BUFFER_READ_READY == 0 {
            sd_log!(
                "       SD: sector {} FIFO timeout int={:#x} present={:#x}",
                block,
                read32(self.base + SDHCI_INT_STATUS),
                read32(self.base + SDHCI_PRESENT_STATE)
            );
            return Err(SdError::ReadTimeout);
        }
        for word in buffer.chunks_exact_mut(4) {
            let data = read32(self.base + SDHCI_BUFFER).to_le_bytes();
            word.copy_from_slice(&data);
        }

        let completion_deadline = Deadline::after_us(DATA_TIMEOUT_US);
        loop {
            let status = read32(self.base + SDHCI_INT_STATUS);
            if status & INT_ERROR != 0 {
                return Err(SdError::DataFailed);
            }
            if status & INT_DATA_END != 0 {
                write32(
                    self.base + SDHCI_INT_STATUS,
                    INT_BUFFER_READ_READY | INT_DATA_END,
                );
                return Ok(());
            }
            if completion_deadline.expired() {
                break;
            }
            core::hint::spin_loop();
        }
        sd_log!(
            "       SD: sector {} completion timeout int={:#x} present={:#x}",
            block,
            read32(self.base + SDHCI_INT_STATUS),
            read32(self.base + SDHCI_PRESENT_STATE)
        );
        Err(SdError::ReadTimeout)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SdError {
    NoCard,
    Timeout,
    ResetTimeout,
    CommandInhibitTimeout,
    CardReadyTimeout,
    ReadTimeout,
    ClockTimeout,
    InvalidCard,
    CommandFailed,
    DataFailed,
    NotInitialized,
}

impl fmt::Display for SdError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{:?}", self)
    }
}

static SDHCI: Mutex<SdhciController> = Mutex::new(SdhciController::new(0x0478_4000));

pub fn init() -> Result<(), SdError> {
    SDHCI.lock().init()
}

pub fn read_block(block: u32, buffer: &mut [u8; 512]) -> Result<(), SdError> {
    SDHCI.lock().read_block(block, buffer)
}
