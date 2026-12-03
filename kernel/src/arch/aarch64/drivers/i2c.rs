//! I2C / QUP Driver for SM6225

use super::super::registers::mmio::{read32, write32, modify32};
use super::super::registers::sm6225::QUP_BASE;
use core::sync::atomic::{AtomicBool, Ordering};
use alloc::vec::Vec;

/// QUP (Qualcomm Unified Peripheral) I2C Master
/// Multiple QUP blocks on SM6225, each can be I2C, SPI, or UART

// QUP Register Offsets (per QUP block, 0x200000 stride)
const QUP_CONFIG: u64 = 0x0000;
const QUP_STATE: u64 = 0x0004;
const QUP_IO_MODES: u64 = 0x0008;
const QUP_SW_RESET: u64 = 0x000C;
const QUP_OPERATIONAL: u64 = 0x0010;
const QUP_ERROR_FLAGS: u64 = 0x0014;
const QUP_ERROR_FLAGS_EN: u64 = 0x0018;
const QUP_MX_OUTPUT_COUNT: u64 = 0x001C;
const QUP_MX_INPUT_COUNT: u64 = 0x0020;
const QUP_MX_READ_COUNT: u64 = 0x0024;
const QUP_MX_WRITE_COUNT: u64 = 0x0028;
const QUP_MX_TX_DATA: u64 = 0x0030;
const QUP_MX_RX_DATA: u64 = 0x0034;
const QUP_MX_TX_FIFO_CNT: u64 = 0x0038;
const QUP_MX_RX_FIFO_CNT: u64 = 0x003C;

// I2C Specific Registers
const I2C_CONFIG: u64 = 0x0040;
const I2C_MASTER_CLK_CTL: u64 = 0x0044;
const I2C_MASTER_BUS_CTL: u64 = 0x0048;
const I2C_MASTER_BUS_STATUS: u64 = 0x004C;
const I2C_MASTER_DATA_CTL: u64 = 0x0050;
const I2C_MASTER_STATUS: u64 = 0x0054;
const I2C_MASTER_WRITE: u64 = 0x0058;
const I2C_MASTER_READ: u64 = 0x005C;

// QUP Config bits
const QUP_CONFIG_MINI_CORE: u32 = 0x3 << 0; // 0=SPI, 1=I2C, 2=UART
const QUP_CONFIG_N: u32 = 1 << 8;           // N-bit mode
const QUP_CONFIG_PACK_EN: u32 = 1 << 12;

// QUP State bits
const QUP_STATE_VALID: u32 = 1 << 0;
const QUP_STATE_CODE: u32 = 0xF << 1; // State machine code
const QUP_STATE_I2C_MASTER_GEN: u32 = 0x1 << 1; // I2C Master Gen

// I2C Master Clk CTL
const I2C_CLK_CTL_FS_DIV: u32 = 0xFF << 0;   // Fast speed divider
const I2C_CLK_CTL_HS_DIV: u32 = 0xFF << 8;   // High speed divider
const I2C_CLK_CTL_FS_DIV_VAL: u32 = 0x1F << 16; // FS divider val
const I2C_CLK_CTL_HS_DIV_VAL: u32 = 0x1F << 24; // HS divider val

// I2C Master Bus CTL
const I2C_BUS_CTL_BUS_CLR: u32 = 1 << 0;
const I2C_BUS_CTL_ACK: u32 = 1 << 1;
const I2C_BUS_CTL_NO_OUTPUT: u32 = 1 << 2;

// I2C Master Status
const I2C_STATUS_BUS_MASTER: u32 = 1 << 0;
const I2C_STATUS_BUS_ACTIVE: u32 = 1 << 1;
const I2C_STATUS_OUTPUT_FIFO_NOT_FULL: u32 = 1 << 2;
const I2C_STATUS_INPUT_FIFO_NOT_EMPTY: u32 = 1 << 3;
const I2C_STATUS_OUTPUT_FIFO_EMPTY: u32 = 1 << 4;
const I2C_STATUS_INPUT_FIFO_FULL: u32 = 1 << 5;

static I2C_BUSY: AtomicBool = AtomicBool::new(false);

/// Initialize I2C controller
pub fn init() {
    // Configure first QUP as I2C master
    let base = QUP_BASE;

    // Reset QUP
    write32(base + QUP_SW_RESET, 1);
    while read32(base + QUP_SW_RESET) & 1 != 0 {
        core::hint::spin_loop();
    }

    // Set to I2C mode
    write32(base + QUP_CONFIG, QUP_CONFIG_MINI_CORE | QUP_CONFIG_PACK_EN);

    // Configure clock for 400kHz fast mode
    // Assuming 19.2MHz source clock
    // FS_DIV = 19_200_000 / (2 * 400_000) - 1 = 23
    write32(base + I2C_MASTER_CLK_CTL, 23 | (23 << 8));

    // Set operational
    write32(base + QUP_OPERATIONAL, 1);

    log::info!("I2C/QUP initialized at {:#x}", base);
}

/// I2C transfer
pub fn transfer(addr: u8, write_data: &[u8], read_data: &mut [u8]) -> Result<(), I2cError> {
    if !I2C_BUSY.compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed).is_ok() {
        return Err(I2cError::Busy);
    }

    let base = QUP_BASE;
    let result = do_transfer(base, addr, write_data, read_data);

    I2C_BUSY.store(false, Ordering::Release);
    result
}

fn do_transfer(base: u64, addr: u8, write_data: &[u8], read_data: &mut [u8]) -> Result<(), I2cError> {
    let total_write = write_data.len();
    let total_read = read_data.len();

    // Wait for bus idle
    let mut timeout = 10000;
    while read32(base + I2C_MASTER_STATUS) & I2C_STATUS_BUS_ACTIVE != 0 {
        if timeout == 0 { return Err(I2cError::Timeout); }
        timeout -= 1;
        core::hint::spin_loop();
    }

    // Set output count (address + write data)
    let output_count = 1 + total_write; // Address byte + data
    write32(base + QUP_MX_OUTPUT_COUNT, output_count as u32);

    // Set input count (read data)
    write32(base + QUP_MX_INPUT_COUNT, total_read as u32);

    // Write address byte (with R/W bit)
    let addr_byte = (addr << 1) | if total_read > 0 { 1 } else { 0 };
    write32(base + QUP_MX_TX_DATA, addr_byte as u32);

    // Write data bytes
    for &byte in write_data {
        write32(base + QUP_MX_TX_DATA, byte as u32);
    }

    // Set read count if reading
    if total_read > 0 {
        write32(base + QUP_MX_READ_COUNT, total_read as u32);
    }

    // Start transfer
    write32(base + I2C_MASTER_DATA_CTL, 1); // Start

    // Wait for completion
    let mut timeout = 100000;
    while timeout > 0 {
        let status = read32(base + I2C_MASTER_STATUS);
        if status & I2C_STATUS_BUS_ACTIVE == 0 {
            break;
        }
        timeout -= 1;
        core::hint::spin_loop();
    }

    if timeout == 0 {
        return Err(I2cError::Timeout);
    }

    // Check for errors
    let status = read32(base + I2C_MASTER_STATUS);
    if status & 0xF00 != 0 { // Error bits
        return Err(I2cError::Nack);
    }

    // Read data
    for i in 0..total_read {
        read_data[i] = read32(base + QUP_MX_RX_DATA) as u8;
    }

    Ok(())
}

/// Scan I2C bus for devices
pub fn scan() -> Vec<u8> {
    let mut devices = Vec::new();
    for addr in 0x08..=0x77 {
        let mut dummy = [0u8; 1];
        if transfer(addr, &[], &mut dummy).is_ok() {
            devices.push(addr);
        }
    }
    devices
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum I2cError {
    Busy,
    Timeout,
    Nack,
    ArbitrationLost,
    InvalidArgument,
}

/// Initialize I2C subsystem (called from drivers::init)
pub fn init_subsystem() {
    init();
    log::info!("I2C subsystem ready");
}