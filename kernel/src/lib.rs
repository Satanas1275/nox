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

/// Debug visuel tant que l'UART du SM6225 n'est pas initialisé : on dessine dans le
/// framebuffer laissé par le bootloader (simple-framebuffer, 1080x2400, 4 octets/pixel).
#[cfg(feature = "sm6225")]
mod early_fb {
    const FB_BASE: usize = 0x5c00_0000;
    const STRIDE_PX: usize = 1080;

    /// Carré 32x32 numéro `n` (ligne y=64 ; l'assembleur utilise la ligne y=16).
    pub fn block(n: usize, color: u32) {
        let (x0, y0) = (16 + n * 48, 64);
        let fb = FB_BASE as *mut u32;
        for y in 0..32 {
            for x in 0..32 {
                unsafe { core::ptr::write_volatile(fb.add((y0 + y) * STRIDE_PX + x0 + x), color) };
            }
        }
    }
}

/// Kernel entry point from assembly
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kernel_init(dtb_ptr: u64, cpu_id: u64) -> ! {
    let _ = (dtb_ptr, cpu_id);

    // SM6225 : pas d'UART PL011 (adresse QEMU) -> debug visuel uniquement
    #[cfg(feature = "sm6225")]
    {
        early_fb::block(0, 0xffff_ffff); // Rust atteint
        // TODO: init UART GENI (0x4a90000) / DPU avant d'utiliser uart::* ici
        early_fb::block(1, 0xffff_ffff);
    }

    // QEMU virt : UART PL011 à 0x0900_0000
    #[cfg(not(feature = "sm6225"))]
    {
        const UART_BASE: u64 = 0x0900_0000;
        let ptr = UART_BASE as *mut u8;
        unsafe {
            core::ptr::write_volatile(ptr, b'K');
            core::ptr::write_volatile(ptr, b'R');
            core::ptr::write_volatile(ptr, b'S');
            core::ptr::write_volatile(ptr, b'\n');
        }

        arch::aarch64::drivers::uart::init_early();
        arch::aarch64::drivers::uart::puts("RUST: kernel_init entered\n");
        arch::aarch64::drivers::uart::puts("=== Nox Kernel Starting ===\n");
        arch::aarch64::drivers::uart::puts("Kernel initialized successfully (minimal mode)\n");
    }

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