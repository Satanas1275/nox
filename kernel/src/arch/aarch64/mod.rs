//! ARM64 Architecture Support

pub mod registers;
pub mod mmu;
pub mod timer;
pub mod gic;
pub mod exceptions;
pub mod cpu;
pub mod init;
pub mod drivers;

use core::arch::asm;

/// Current CPU ID
#[inline]
pub fn cpu_id() -> u64 {
    let id: u64;
    unsafe { asm!("mrs {}, mpidr_el1", out(reg) id) };
    id & 0xFF
}

/// Wait for interrupt
#[inline]
pub fn wfi() {
    unsafe { asm!("wfi") };
}

/// Memory barrier
#[inline]
pub fn dsb(sy: bool) {
    if sy {
        unsafe { asm!("dsb sy") };
    } else {
        unsafe { asm!("dsb ish") };
    }
}

#[inline]
pub fn isb() {
    unsafe { asm!("isb") };
}

#[inline]
pub fn dmb() {
    unsafe { asm!("dmb ish") };
}

/// Enable interrupts
#[inline]
pub fn enable_irqs() {
    unsafe { asm!("msr daifclr, #2") };
}

/// Disable interrupts
#[inline]
pub fn disable_irqs() {
    unsafe { asm!("msr daifset, #2") };
}

/// Read DAIF
#[inline]
pub fn daif() -> u64 {
    let val: u64;
    unsafe { asm!("mrs {}, daif", out(reg) val) };
    val
}

/// Current exception level
#[inline]
pub fn current_el() -> u8 {
    let el: u64;
    unsafe { asm!("mrs {}, currentel", out(reg) el) };
    ((el >> 2) & 0x3) as u8
}

pub use registers::*;

/// Initialize architecture
pub fn init(dtb_ptr: u64, cpu_id: u64) {
    init::init(dtb_ptr, cpu_id);
}