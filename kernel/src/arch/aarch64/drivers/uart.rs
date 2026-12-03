//! PL011 UART Driver (ARM PrimeCell UART)
//! Used on QEMU virt and as debug UART on SM6225

use super::super::registers::mmio::{read32, write32};
use crate::arch::aarch64::registers::sm6225;
use core::fmt::{self, Write};
use spin::Mutex;

static UART_BASE: Mutex<Option<u64>> = Mutex::new(None);
static UART_INITIALIZED: Mutex<bool> = Mutex::new(false);

// PL011 Register Offsets
const UART_DR: u64 = 0x000;    // Data Register
const UART_RSR: u64 = 0x004;   // Receive Status Register / Error Clear
const UART_FR: u64 = 0x018;    // Flag Register
const UART_ILPR: u64 = 0x020;  // IrDA Low-Power Register
const UART_IBRD: u64 = 0x024;  // Integer Baud Rate Divisor
const UART_FBRD: u64 = 0x028;  // Fractional Baud Rate Divisor
const UART_LCR_H: u64 = 0x02C; // Line Control Register
const UART_CR: u64 = 0x030;    // Control Register
const UART_IFLS: u64 = 0x034;  // Interrupt FIFO Level Select
const UART_IMSC: u64 = 0x038;  // Interrupt Mask Set/Clear
const UART_RIS: u64 = 0x03C;   // Raw Interrupt Status
const UART_MIS: u64 = 0x040;   // Masked Interrupt Status
const UART_ICR: u64 = 0x044;   // Interrupt Clear Register
const UART_DMACR: u64 = 0x048; // DMA Control Register
const UART_ITCR: u64 = 0x080;  // Test Control Register
const UART_ITIP: u64 = 0x084;  // Test Input Register
const UART_ITOP: u64 = 0x088;  // Test Output Register
const UART_TDR: u64 = 0x08C;   // Test Data Register

// Flag Register bits
const FR_RI: u32 = 1 << 0;    // Ring Indicator
const FR_CTS: u32 = 1 << 1;   // Clear To Send
const FR_DCD: u32 = 1 << 2;   // Data Carrier Detect
const FR_DSR: u32 = 1 << 3;   // Data Set Ready
const FR_BUSY: u32 = 1 << 4;  // UART Busy
const FR_RXFE: u32 = 1 << 5;  // RX FIFO Empty
const FR_TXFF: u32 = 1 << 6;  // TX FIFO Full
const FR_RXFF: u32 = 1 << 7;  // RX FIFO Full
const FR_TXFE: u32 = 1 << 8;  // TX FIFO Empty

// Control Register bits
const CR_UARTEN: u32 = 1 << 0;    // UART Enable
const CR_SIREN: u32 = 1 << 1;     // IrDA Enable
const CR_SIRLP: u32 = 1 << 2;     // IrDA Low Power
const CR_LBE: u32 = 1 << 7;       // Loop Back Enable
const CR_TXE: u32 = 1 << 8;       // TX Enable
const CR_RXE: u32 = 1 << 9;       // RX Enable
const CR_DTR: u32 = 1 << 10;      // Data Terminal Ready
const CR_RTS: u32 = 1 << 11;      // Request To Send
const CR_RTSEN: u32 = 1 << 14;    // RTS Flow Control Enable
const CR_CTSEN: u32 = 1 << 15;    // CTS Flow Control Enable

// Line Control Register bits
const LCR_H_BRK: u32 = 1 << 0;    // Send Break
const LCR_H_PEN: u32 = 1 << 1;    // Parity Enable
const LCR_H_EPS: u32 = 1 << 2;    // Even Parity Select
const LCR_H_STP2: u32 = 1 << 3;   // Two Stop Bits
const LCR_H_FEN: u32 = 1 << 4;    // FIFO Enable
const LCR_H_WLEN_5: u32 = 0 << 5; // 5 bits
const LCR_H_WLEN_6: u32 = 1 << 5; // 6 bits
const LCR_H_WLEN_7: u32 = 2 << 5; // 7 bits
const LCR_H_WLEN_8: u32 = 3 << 5; // 8 bits

/// Early initialization (before heap, for panic output)
pub fn init_early() {
    // QEMU virt UART at 0x0900_0000
    let base = 0x0900_0000u64;
    *UART_BASE.lock() = Some(base);
    *UART_INITIALIZED.lock() = true;

    // Disable UART
    write32(base + UART_CR, 0);

    // Configure baud rate 115200 @ 24MHz clock
    // IBRD = 24_000_000 / (16 * 115200) = 13
    // FBRD = round(0.0208 * 64) = 1
    write32(base + UART_IBRD, 13);
    write32(base + UART_FBRD, 1);

    // 8N1, FIFO enabled
    write32(base + UART_LCR_H, LCR_H_WLEN_8 | LCR_H_FEN);

    // Enable UART, TX, RX
    write32(base + UART_CR, CR_UARTEN | CR_TXE | CR_RXE);
}

/// Full initialization (after heap)
pub fn init() {
    let base_opt = *UART_BASE.lock();
    if base_opt.is_none() {
        init_early();
    }

    #[cfg(feature = "sm6225")]
    {
        // On SM6225, debug UART is at different base (from DTB)
        // For now, keep QEMU virt address
    }

    log::info!("UART initialized");
}

/// Write a single byte (blocking)
pub fn putc(byte: u8) {
    let base = *UART_BASE.lock();
    if let Some(base) = base {
        // Wait for TX FIFO not full
        while read32(base + UART_FR) & FR_TXFF != 0 {
            core::hint::spin_loop();
        }
        write32(base + UART_DR, byte as u32);
    }
}

/// Read a single byte (blocking)
pub fn getc() -> Option<u8> {
    let base_opt = *UART_BASE.lock();
    let base = base_opt?;

    // Check if RX FIFO has data
    if read32(base + UART_FR) & FR_RXFE != 0 {
        return None;
    }

    let dr = read32(base + UART_DR);
    // Check for errors (overflow, break, parity, framing)
    if dr & 0xF00 != 0 {
        // Clear errors
        write32(base + UART_RSR, 0);
        return None;
    }

    Some(dr as u8)
}

/// Write a string
pub fn puts(s: &str) {
    for byte in s.bytes() {
        putc(byte);
    }
}

/// Flush TX FIFO
pub fn flush() {
    let base = *UART_BASE.lock();
    if let Some(base) = base {
        while read32(base + UART_FR) & FR_BUSY != 0 {
            core::hint::spin_loop();
        }
    }
}

// Implement core::fmt::Write for log crate
struct UartWriter;

impl Write for UartWriter {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        puts(s);
        Ok(())
    }
}

// Wrapper that implements Write and holds the MutexGuard
struct UartWriterGuard<'a> {
    guard: spin::MutexGuard<'a, UartWriter>,
}

impl<'a> Write for UartWriterGuard<'a> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        puts(s);
        Ok(())
    }
}

static UART_WRITER: Mutex<UartWriter> = Mutex::new(UartWriter);

/// Get writer for log crate
pub fn writer() -> impl Write {
    UartWriterGuard { guard: UART_WRITER.lock() }
}

/// Initialize logging
pub fn init_logging() {
    use log::SetLoggerError;

    static LOGGER: UartLogger = UartLogger;
    log::set_logger(&LOGGER).unwrap();
    log::set_max_level(log::LevelFilter::Debug);
}

struct UartLogger;

impl log::Log for UartLogger {
    fn enabled(&self, _metadata: &log::Metadata) -> bool { true }

    fn log(&self, record: &log::Record) {
        let mut writer = UART_WRITER.lock();
        let _ = core::write!(writer, "[{}] {}: {}\n",
            record.level(),
            record.target(),
            record.args()
        );
    }

    fn flush(&self) { flush(); }
}

// Global logger for early boot
pub fn early_print(args: fmt::Arguments) {
    UartWriter.write_fmt(args).ok();
    flush();
}

#[macro_export]
macro_rules! early_println {
    ($($arg:tt)*) => {
        $crate::arch::aarch64::drivers::uart::early_print(format_args!($($arg)*))
    };
}