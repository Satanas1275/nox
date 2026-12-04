//! Minimal polling SDHCI driver for the Topaz microSD slot.
//!
//! DTB node: `soc/mmc@4784000`, compatible `qcom,sm6225-sdhci` /
//! `qcom,sdhci-msm-v5`. Only single-block PIO reads are implemented. The
//! bootloader is currently expected to leave regulators, pinmux and interface
//! clocks usable. RPMh regulator setup is still required for a full cold start.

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
const CORE_VENDOR_SPEC: u64 = 0x20c;
const CORE_VENDOR_SPEC_POR: u32 = 0x0a9c;

const PRESENT_CMD_INHIBIT: u32 = 1 << 0;
const PRESENT_DATA_INHIBIT: u32 = 1 << 1;
const PRESENT_CARD_INSERTED: u32 = 1 << 16;

const CLOCK_INTERNAL_EN: u16 = 1 << 0;
const CLOCK_INTERNAL_STABLE: u16 = 1 << 1;
const CLOCK_SD_EN: u16 = 1 << 2;
const RESET_ALL: u8 = 1 << 0;

const INT_CMD_COMPLETE: u32 = 1 << 0;
const INT_DATA_END: u32 = 1 << 1;
const INT_BUFFER_READ_READY: u32 = 1 << 5;
const INT_ERROR: u32 = 1 << 15;
const TRANSFER_READ: u16 = 1 << 4;

const RESPONSE_NONE: u16 = 0;
const RESPONSE_136: u16 = 1;
const RESPONSE_48: u16 = 2;
const RESPONSE_48_BUSY: u16 = 3;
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
const TIMEOUT: usize = 1_000_000;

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

fn wait_us(us: u64) {
    let frequency: u64;
    let start: u64;
    unsafe {
        core::arch::asm!("mrs {0}, cntfrq_el0", out(reg) frequency, options(nostack));
        core::arch::asm!("mrs {0}, cntpct_el0", out(reg) start, options(nostack));
    }
    let ticks = us.saturating_mul(frequency.max(1)) / 1_000_000;
    loop {
        let now: u64;
        unsafe { core::arch::asm!("mrs {0}, cntpct_el0", out(reg) now, options(nostack)) };
        if now.wrapping_sub(start) >= ticks {
            break;
        }
        core::hint::spin_loop();
    }
}

fn configure_pins() {
    // Dedicated SDC2 pins share one control register in TLMM SOUTH. Drive
    // strengths are encoded as (mA / 2) - 1; pull-ups use the value 3.
    let mut pins = read32(SDC2_PIN_CONTROL);
    pins &= !((0x7 << 6) | (0x3 << 14)); // clock: 16 mA, no bias
    pins |= 0x7 << 6;
    pins &= !((0x7 << 3) | (0x3 << 11)); // command: 10 mA, pull-up
    pins |= (0x4 << 3) | (0x3 << 11);
    pins &= !(0x7 | (0x3 << 9)); // data: 10 mA, pull-up
    pins |= 0x4 | (0x3 << 9);
    write32(SDC2_PIN_CONTROL, pins);

    // GPIO88: GPIO function, input, 2 mA, pull-up (active-high card detect).
    let cd = (read32(SD_CD_CONTROL) & !0x3ff) | (0x3 << 0);
    write32(SD_CD_CONTROL, cd);
    wait_us(10_000);
}

fn configure_gcc() -> Result<(), SdError> {
    // SDCC5 ignores the SDHCI internal divider. Use the documented 400 kHz
    // XO M/N/D configuration directly: M=1, N=4, pre-divider=12, dual edge.
    write32(GCC_SDCC2_APPS_CMD_RCGR + 8, 1);
    write32(GCC_SDCC2_APPS_CMD_RCGR + 12, !3u32 & 0xff);
    write32(GCC_SDCC2_APPS_CMD_RCGR + 16, !3u32 & 0xff);
    let config = read32(GCC_SDCC2_APPS_CMD_RCGR + 4);
    let config = (config & !((0x1f << 0) | (0x7 << 8) | (0x3 << 12) | (1 << 20)))
        | 23
        | (2 << 12);
    write32(GCC_SDCC2_APPS_CMD_RCGR + 4, config);
    write32(GCC_SDCC2_APPS_CMD_RCGR, read32(GCC_SDCC2_APPS_CMD_RCGR) | 1);
    for _ in 0..TIMEOUT {
        if read32(GCC_SDCC2_APPS_CMD_RCGR) & 1 == 0 {
            write32(GCC_SDCC2_APPS_CBCR, read32(GCC_SDCC2_APPS_CBCR) | 1);
            write32(GCC_SDCC2_AHB_CBCR, read32(GCC_SDCC2_AHB_CBCR) | 1);
            sd_log!(
                "       SD: RCG={:#x} APPS={:#x} AHB={:#x}",
                read32(GCC_SDCC2_APPS_CMD_RCGR + 4),
                read32(GCC_SDCC2_APPS_CBCR),
                read32(GCC_SDCC2_AHB_CBCR)
            );
            return Ok(());
        }
        core::hint::spin_loop();
    }
    Err(SdError::ClockTimeout)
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
        self.reset()?;
        write32(self.base + CORE_VENDOR_SPEC, CORE_VENDOR_SPEC_POR);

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

        // Physical Topaz probing and the mainline DT both show GPIO88 high with
        // a card inserted, despite the old vendor overlay declaring active-low.
        // The SDHCI internal card-present bit is not wired to this slot.
        if cd_io & 1 == 0 {
            return Err(SdError::NoCard);
        }

        // Bus power on, 3.0 V signaling. L22A/L5A/L7A remain RPMh-controlled;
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
        for _ in 0..TIMEOUT {
            if read8(self.base + SDHCI_SOFTWARE_RESET) & RESET_ALL == 0 {
                return Ok(());
            }
            core::hint::spin_loop();
        }
        Err(SdError::Timeout)
    }

    fn enable_clock(&self, _frequency: u32) -> Result<(), SdError> {
        write16(self.base + SDHCI_CLOCK_CONTROL, 0);

        // Qualcomm explicitly does not use the SDHCI internal divider. The RCG
        // is already at the requested 400 kHz; only the standard enable bits
        // belong in this register.
        let divider = 0;
        write16(self.base + SDHCI_CLOCK_CONTROL, divider | CLOCK_INTERNAL_EN);
        for _ in 0..TIMEOUT {
            if read16(self.base + SDHCI_CLOCK_CONTROL) & CLOCK_INTERNAL_STABLE != 0 {
                write16(
                    self.base + SDHCI_CLOCK_CONTROL,
                    divider | CLOCK_INTERNAL_EN | CLOCK_SD_EN,
                );
                return Ok(());
            }
            core::hint::spin_loop();
        }
        Err(SdError::ClockTimeout)
    }

    fn card_init(&mut self) -> Result<(), SdError> {
        self.send_command(CMD0, 0, RESPONSE_NONE)?;
        self.send_command(CMD8, 0x1aa, RESPONSE_48 | CMD_CRC_ENABLE | CMD_INDEX_CHECK)?;

        let mut ready = false;
        for _ in 0..1000 {
            self.send_command(
                CMD55,
                self.rca << 16,
                RESPONSE_48 | CMD_CRC_ENABLE | CMD_INDEX_CHECK,
            )?;
            let response = self.send_command(ACMD41, 0x40ff_8000, RESPONSE_48)?;
            if response[0] & (1 << 31) == 0 {
                wait_us(1_000);
            }
            if response[0] & (1 << 31) != 0 {
                self.high_capacity = response[0] & (1 << 30) != 0;
                ready = true;
                break;
            }
        }
        if !ready {
            return Err(SdError::Timeout);
        }

        self.send_command(CMD2, 0, RESPONSE_136 | CMD_CRC_ENABLE)?;
        let response = self.send_command(
            CMD3,
            0,
            RESPONSE_48 | CMD_CRC_ENABLE | CMD_INDEX_CHECK,
        )?;
        self.rca = response[0] >> 16;
        self.send_command(
            CMD7,
            self.rca << 16,
            RESPONSE_48_BUSY | CMD_CRC_ENABLE | CMD_INDEX_CHECK,
        )?;
        self.send_command(
            CMD16,
            512,
            RESPONSE_48 | CMD_CRC_ENABLE | CMD_INDEX_CHECK,
        )?;
        Ok(())
    }

    fn send_command(&self, command: u16, argument: u32, flags: u16) -> Result<[u32; 4], SdError> {
        for _ in 0..TIMEOUT {
            if read32(self.base + SDHCI_PRESENT_STATE) & PRESENT_CMD_INHIBIT == 0 {
                break;
            }
            core::hint::spin_loop();
        }
        if read32(self.base + SDHCI_PRESENT_STATE) & PRESENT_CMD_INHIBIT != 0 {
            return Err(SdError::Timeout);
        }

        write32(self.base + SDHCI_INT_STATUS, 0xffff_ffff);
        write32(self.base + SDHCI_ARGUMENT, argument);
        write16(self.base + SDHCI_COMMAND, (command << 8) | flags);

        for _ in 0..TIMEOUT {
            let status = read32(self.base + SDHCI_INT_STATUS);
            if status & INT_ERROR != 0 {
                write32(self.base + SDHCI_INT_STATUS, status);
                sd_log!("       SD: CMD{} error status={:#x}", command, status);
                return Err(SdError::CommandFailed);
            }
            if status & INT_CMD_COMPLETE != 0 {
                write32(self.base + SDHCI_INT_STATUS, INT_CMD_COMPLETE);
                return Ok([
                    read32(self.base + SDHCI_RESPONSE),
                    read32(self.base + SDHCI_RESPONSE + 4),
                    read32(self.base + SDHCI_RESPONSE + 8),
                    read32(self.base + SDHCI_RESPONSE + 12),
                ]);
            }
            core::hint::spin_loop();
        }
        sd_log!(
            "       SD: CMD{} timeout int={:#x} present={:#x}",
            command,
            read32(self.base + SDHCI_INT_STATUS),
            read32(self.base + SDHCI_PRESENT_STATE)
        );
        Err(SdError::Timeout)
    }

    /// Read one 512-byte sector using the SDHCI data FIFO.
    pub fn read_block(&mut self, block: u32, buffer: &mut [u8; 512]) -> Result<(), SdError> {
        if !self.initialized {
            return Err(SdError::NotInitialized);
        }
        for _ in 0..TIMEOUT {
            if read32(self.base + SDHCI_PRESENT_STATE)
                & (PRESENT_CMD_INHIBIT | PRESENT_DATA_INHIBIT)
                == 0
            {
                break;
            }
            core::hint::spin_loop();
        }
        if read32(self.base + SDHCI_PRESENT_STATE)
            & (PRESENT_CMD_INHIBIT | PRESENT_DATA_INHIBIT)
            != 0
        {
            return Err(SdError::Timeout);
        }

        write16(self.base + SDHCI_BLOCK_SIZE, 512);
        write16(self.base + SDHCI_BLOCK_COUNT, 1);
        write16(self.base + SDHCI_TRANSFER_MODE, TRANSFER_READ);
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
        for _ in 0..TIMEOUT {
            let status = read32(self.base + SDHCI_INT_STATUS);
            if status & INT_ERROR != 0 {
                return Err(SdError::DataFailed);
            }
            if status & INT_BUFFER_READ_READY != 0 {
                break;
            }
            core::hint::spin_loop();
        }
        if read32(self.base + SDHCI_INT_STATUS) & INT_BUFFER_READ_READY == 0 {
            return Err(SdError::Timeout);
        }
        for word in buffer.chunks_exact_mut(4) {
            let data = read32(self.base + SDHCI_BUFFER).to_le_bytes();
            word.copy_from_slice(&data);
        }

        for _ in 0..TIMEOUT {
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
            core::hint::spin_loop();
        }
        Err(SdError::Timeout)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SdError {
    NoCard,
    Timeout,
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
