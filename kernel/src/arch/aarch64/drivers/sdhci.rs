//! Minimal polling SDHCI driver for the Topaz microSD slot.
//!
//! DTB node: `soc/mmc@4784000`, compatible `qcom,sm6225-sdhci` /
//! `qcom,sdhci-msm-v5`. Only single-block PIO reads are implemented. The
//! bootloader is currently expected to leave regulators, pinmux and interface
//! clocks usable; dedicated GCC/RPMh setup is still required for cold start.

use super::super::registers::mmio::{read32, write32};
use core::fmt;
use spin::Mutex;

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
        self.reset()?;
        if read32(self.base + SDHCI_PRESENT_STATE) & PRESENT_CARD_INSERTED == 0 {
            return Err(SdError::NoCard);
        }

        // Bus power on, 3.3 V signaling. Qualcomm regulators remain under
        // RPMh control and are not programmed by this early driver yet.
        write8(self.base + SDHCI_POWER_CONTROL, 0x0f);
        write8(self.base + SDHCI_TIMEOUT_CONTROL, 0x0e);
        self.enable_clock(400_000)?;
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

    fn enable_clock(&self, frequency: u32) -> Result<(), SdError> {
        write16(self.base + SDHCI_CLOCK_CONTROL, 0);

        let capabilities = read32(self.base + SDHCI_CAPABILITIES);
        let base_mhz = ((capabilities >> 8) & 0xff) as u32;
        // Some Qualcomm firmware leaves this field at zero. Keep the early
        // divider deterministic rather than dividing by zero.
        let base_clock = if base_mhz == 0 { 200_000_000 } else { base_mhz * 1_000_000 };
        let mut divisor = 1;
        while divisor < 1024 && base_clock / divisor > frequency {
            divisor *= 2;
        }
        let encoded = divisor >> 1;
        let divider = (((encoded & 0xff) << 8) | ((encoded >> 8) & 0x03) << 6) as u16;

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
