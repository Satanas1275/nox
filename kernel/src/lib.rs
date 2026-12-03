//! Nox Kernel - From-scratch Rust kernel for SM6225/Topaz
//!
//! Architecture: ARM64 (AArch64)
//! Targets: QEMU virt (dev), SM6225 (Xiaomi Topaz/Tapas)

#![no_std]
#![no_main]
#![feature(lang_items)]
#![feature(alloc_error_handler)]
#![feature(naked_functions)]
#![feature(asm_const)]
#![feature(const_mut_refs)]
#![feature(ptr_metadata)]
#![feature(slice_ptr_get)]
#![feature(strict_provenance)]
#![feature(sync_unsafe_cell)]

extern crate alloc;

pub mod arch;
pub mod mm;
pub mod scheduler;
pub mod drivers;
pub mod fs;
pub mod syscall;
pub mod dtb;
pub mod init;
pub mod heap;

use core::panic::PanicInfo;

// Simple test function called from assembly
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rust_test_function() {
    // Direct UART write - use byte writes like assembly
    const UART_DR: u64 = 0x000;
    const UART_BASE: u64 = 0x0900_0000;
    let ptr = (UART_BASE + UART_DR) as *mut u8;
    core::ptr::write_volatile(ptr, b'R');
    core::ptr::write_volatile(ptr, b'U');
    core::ptr::write_volatile(ptr, b'S');
    core::ptr::write_volatile(ptr, b'T');
    core::ptr::write_volatile(ptr, b'\n');
}

/// Kernel entry point from assembly
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kernel_init(dtb_ptr: u64, cpu_id: u64) -> ! {
    // DIRECT UART WRITE - bypass all Rust code to verify we're here
    // Use byte writes (strb equivalent) like assembly does
    const UART_DR: u64 = 0x000;
    const UART_BASE: u64 = 0x0900_0000;

    // Write "KRS\n" directly without checking flags (UART not initialized yet)
    let ptr = (UART_BASE + UART_DR) as *mut u8;
    core::ptr::write_volatile(ptr, b'K');
    core::ptr::write_volatile(ptr, b'R');
    core::ptr::write_volatile(ptr, b'S');
    core::ptr::write_volatile(ptr, b'\n');

    // Early init: UART for logging - MUST init UART first!
    arch::aarch64::drivers::uart::init_early();
    arch::aarch64::drivers::uart::puts("RUST: kernel_init entered\n");
    arch::aarch64::drivers::uart::puts("RUST: UART initialized\n");
    arch::aarch64::drivers::uart::puts("=== Nox Kernel Starting ===\n");
    arch::aarch64::drivers::uart::puts("Rust code is running!\n");
    arch::aarch64::drivers::uart::puts("Kernel initialized successfully (minimal mode)\n");

    // Simple loop with WFI
    loop {
        unsafe { core::arch::asm!("wfi") };
    }
}

/// Panic handler
#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    log::error!("KERNEL PANIC: {}", info);
    loop {
        unsafe { core::arch::asm!("wfi") };
    }
}

/// Allocation error handler
#[alloc_error_handler]
fn alloc_error(layout: core::alloc::Layout) -> ! {
    panic!("Allocation failed: {:?}", layout);
}

/// Kernel version
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Kernel build info
pub fn build_info() -> &'static str {
    concat!(
        "Nox Kernel ", env!("CARGO_PKG_VERSION"), "\n",
        "Target: aarch64-unknown-none"
    )
}