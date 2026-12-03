//! ARM64 Architecture Initialization

use super::mmu::{self, PageTableEntry, TABLE_ENTRIES};
use super::timer;
use super::gic;
use super::cpu;
use super::exceptions;
use super::drivers;
use crate::init;

/// Initialize ARM64 architecture
pub fn init(dtb_ptr: u64, cpu_id: u64) {
    // Initialize per-CPU data for boot CPU
    cpu::init_primary(cpu_id as u32);

    // Initialize exception vectors (already set in assembly)
    init_exceptions();

    // Initialize GIC
    gic::init();

    // Initialize generic timer
    timer::init();

    // Initialize MMU (identity map for now)
    unsafe {
        mmu::identity_map_kernel(mmu::page_tables_ptr() as *mut [PageTableEntry; TABLE_ENTRIES]);
    }
    mmu::init_mmu();

    // Bring up secondary CPUs
    cpu::smp_bringup();

    // Initialize device drivers
    drivers::init();

    // Initialize kernel subsystems
    init::init_subsystems(dtb_ptr, cpu_id);
}

/// Secondary CPU entry (called from assembly)
#[unsafe(no_mangle)]
pub unsafe extern "C" fn secondary_cpu_init() {
    let cpu_id = crate::arch::aarch64::cpu_id() as u32;
    cpu::init_secondary(cpu_id);
}

/// Exception initialization (called after MMU enabled)
pub fn init_exceptions() {
    // Exception vectors already set in entry.S
    // Enable FP/SIMD
    unsafe {
        let mut cpacr = crate::arch::aarch64::registers::cpacr_el1_read();
        // Set FPEN to 0b11 (traps disabled, FP/SIMD enabled at EL0/EL1)
        cpacr |= 0b11 << 20;
        crate::arch::aarch64::registers::cpacr_el1_write(cpacr);
        crate::arch::aarch64::isb();
    }
}