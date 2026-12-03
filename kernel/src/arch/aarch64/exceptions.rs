//! ARM64 Exception Handling
//! Synchronous exceptions, IRQ, FIQ, SError

use super::registers::{far_el1_read, cpacr_el1_read, cpacr_el1_write};
use crate::scheduler;
use crate::arch::aarch64::isb;

/// Exception Syndrome Register (ESR_EL1) Exception Class codes
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExceptionClass {
    Unknown = 0x00,
    WFI_WFE = 0x01,
    MCR_MRC_CP15 = 0x03,
    MCRR_MRRC_CP15 = 0x04,
    MCR_MRC_CP14 = 0x05,
    LDC_STC_CP14 = 0x06,
    FP_SIMD = 0x07,
    CP14_RT = 0x08,
    SVE = 0x0B,
    PointerAuth = 0x0C,
    BranchTarget = 0x0D,
    IllegalExec = 0x0E,
    SVC64 = 0x15,
    HVC64 = 0x16,
    SMC64 = 0x17,
    MSR_MRS = 0x18,
    SVE_Trap = 0x1C,
    InstrAbortLower = 0x20,
    InstrAbortSame = 0x21,
    PCAlignment = 0x22,
    DataAbortLower = 0x24,
    DataAbortSame = 0x25,
    SPAlignment = 0x26,
    FPException = 0x28,
    SError = 0x2F,
    BreakpointLower = 0x30,
    BreakpointSame = 0x31,
    WatchpointLower = 0x34,
    WatchpointSame = 0x35,
    BKPT = 0x38,
    VectorCatch = 0x3A,
    BRK = 0x3C,
}

impl From<u32> for ExceptionClass {
    fn from(val: u32) -> Self {
        match val {
            0x00 => ExceptionClass::Unknown,
            0x01 => ExceptionClass::WFI_WFE,
            0x03 => ExceptionClass::MCR_MRC_CP15,
            0x04 => ExceptionClass::MCRR_MRRC_CP15,
            0x05 => ExceptionClass::MCR_MRC_CP14,
            0x06 => ExceptionClass::LDC_STC_CP14,
            0x07 => ExceptionClass::FP_SIMD,
            0x08 => ExceptionClass::CP14_RT,
            0x0B => ExceptionClass::SVE,
            0x0C => ExceptionClass::PointerAuth,
            0x0D => ExceptionClass::BranchTarget,
            0x0E => ExceptionClass::IllegalExec,
            0x15 => ExceptionClass::SVC64,
            0x16 => ExceptionClass::HVC64,
            0x17 => ExceptionClass::SMC64,
            0x18 => ExceptionClass::MSR_MRS,
            0x1C => ExceptionClass::SVE_Trap,
            0x20 => ExceptionClass::InstrAbortLower,
            0x21 => ExceptionClass::InstrAbortSame,
            0x22 => ExceptionClass::PCAlignment,
            0x24 => ExceptionClass::DataAbortLower,
            0x25 => ExceptionClass::DataAbortSame,
            0x26 => ExceptionClass::SPAlignment,
            0x28 => ExceptionClass::FPException,
            0x2F => ExceptionClass::SError,
            0x30 => ExceptionClass::BreakpointLower,
            0x31 => ExceptionClass::BreakpointSame,
            0x34 => ExceptionClass::WatchpointLower,
            0x35 => ExceptionClass::WatchpointSame,
            0x38 => ExceptionClass::BKPT,
            0x3A => ExceptionClass::VectorCatch,
            0x3C => ExceptionClass::BRK,
            _ => ExceptionClass::Unknown,
        }
    }
}

/// Data Abort Syndrome (ISS for Data Abort)
#[derive(Debug, Clone, Copy)]
pub struct DataAbortSyndrome {
    pub iss: u32,
}

impl DataAbortSyndrome {
    pub fn from_esr(esr: u32) -> Self {
        Self { iss: esr & 0x1FF_FFFF }
    }

    pub fn is_write(&self) -> bool {
        (self.iss >> 6) & 1 == 1
    }

    pub fn access_size(&self) -> u8 {
        ((self.iss >> 22) & 0x3) as u8
    }

    pub fn sas(&self) -> u8 {
        ((self.iss >> 24) & 0x3) as u8
    }

    pub fn sse(&self) -> bool {
        (self.iss >> 26) & 1 == 1
    }

    pub fn sas_iss(&self) -> u8 {
        ((self.iss >> 24) & 0x3) as u8
    }

    pub fn ar(&self) -> bool {
        (self.iss >> 11) & 1 == 1
    }

    pub fn vncr(&self) -> bool {
        (self.iss >> 12) & 1 == 1
    }

    pub fn set(&self) -> u8 {
        ((self.iss >> 13) & 0x3) as u8
    }

    pub fn fnv(&self) -> bool {
        (self.iss >> 10) & 1 == 1
    }

    pub fn ea(&self) -> bool {
        (self.iss >> 9) & 1 == 1
    }

    pub fn cm(&self) -> bool {
        (self.iss >> 8) & 1 == 1
    }

    pub fn wnr(&self) -> bool {
        (self.iss >> 6) & 1 == 1
    }

    pub fn dfsc(&self) -> u8 {
        (self.iss & 0x3F) as u8
    }
}

/// Instruction Abort Syndrome
#[derive(Debug, Clone, Copy)]
pub struct InstrAbortSyndrome {
    pub iss: u32,
}

impl InstrAbortSyndrome {
    pub fn from_esr(esr: u32) -> Self {
        Self { iss: esr & 0x1FF_FFFF }
    }

    pub fn ifsc(&self) -> u8 {
        (self.iss & 0x3F) as u8
    }
}

/// Fault Status Codes (DFSC/IFSC)
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaultStatus {
    AddressSizeL0 = 0x00,
    AddressSizeL1 = 0x01,
    AddressSizeL2 = 0x02,
    AddressSizeL3 = 0x03,
    TranslationL0 = 0x05,
    TranslationL1 = 0x06,
    TranslationL2 = 0x07,
    TranslationL3 = 0x08,
    AccessFlagL1 = 0x09,
    AccessFlagL2 = 0x0A,
    AccessFlagL3 = 0x0B,
    PermissionL1 = 0x0D,
    PermissionL2 = 0x0E,
    PermissionL3 = 0x0F,
    SyncExternal = 0x10,
    SyncExternalWalk = 0x11,
    AsyncExternal = 0x14,
    AsyncExternalWalk = 0x15,
    Alignment = 0x1F,
    TLBIConflict = 0x18,
    Unsupported = 0x1C,
}

impl From<u8> for FaultStatus {
    fn from(val: u8) -> Self {
        match val {
            0x00 => FaultStatus::AddressSizeL0,
            0x01 => FaultStatus::AddressSizeL1,
            0x02 => FaultStatus::AddressSizeL2,
            0x03 => FaultStatus::AddressSizeL3,
            0x05 => FaultStatus::TranslationL0,
            0x06 => FaultStatus::TranslationL1,
            0x07 => FaultStatus::TranslationL2,
            0x08 => FaultStatus::TranslationL3,
            0x09 => FaultStatus::AccessFlagL1,
            0x0A => FaultStatus::AccessFlagL2,
            0x0B => FaultStatus::AccessFlagL3,
            0x0D => FaultStatus::PermissionL1,
            0x0E => FaultStatus::PermissionL2,
            0x0F => FaultStatus::PermissionL3,
            0x10 => FaultStatus::SyncExternal,
            0x11 => FaultStatus::SyncExternalWalk,
            0x14 => FaultStatus::AsyncExternal,
            0x15 => FaultStatus::AsyncExternalWalk,
            0x1F => FaultStatus::Alignment,
            0x18 => FaultStatus::TLBIConflict,
            0x1C => FaultStatus::Unsupported,
            _ => FaultStatus::Unsupported,
        }
    }
}

/// Exception context saved on entry
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ExceptionContext {
    pub x0: u64, pub x1: u64, pub x2: u64, pub x3: u64,
    pub x4: u64, pub x5: u64, pub x6: u64, pub x7: u64,
    pub x8: u64, pub x9: u64, pub x10: u64, pub x11: u64,
    pub x12: u64, pub x13: u64, pub x14: u64, pub x15: u64,
    pub x16: u64, pub x17: u64, pub x18: u64, pub x19: u64,
    pub x20: u64, pub x21: u64, pub x22: u64, pub x23: u64,
    pub x24: u64, pub x25: u64, pub x26: u64, pub x27: u64,
    pub x28: u64, pub x29: u64, pub x30: u64,
    pub sp_el0: u64,
    pub esr: u32,
    pub far: u64,
    pub elr: u64,
    pub spsr: u64,
}

impl ExceptionContext {
    pub fn is_user(&self) -> bool {
        (self.spsr & 0xF) == 0x0 // EL0t
    }

    pub fn is_kernel(&self) -> bool {
        (self.spsr & 0xF) == 0x4 || (self.spsr & 0xF) == 0x5 // EL1h/EL1t
    }
}

/// External handler for synchronous exceptions (from assembly)
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rust_exception_handler(esr: u32, elr: u64, spsr: u64) {
    let far = far_el1_read();
    let ec = ExceptionClass::from(esr >> 26);

    log::error!("Exception: EC={:?} ESR={:#x} FAR={:#x} ELR={:#x} SPSR={:#x}",
                ec, esr, far, elr, spsr);

    match ec {
        ExceptionClass::SVC64 => {
            // System call - handled by syscall module
            handle_syscall(esr, elr, spsr);
        }
        ExceptionClass::DataAbortLower | ExceptionClass::DataAbortSame => {
            handle_data_abort(esr, far, elr, spsr);
        }
        ExceptionClass::InstrAbortLower | ExceptionClass::InstrAbortSame => {
            handle_instr_abort(esr, far, elr, spsr);
        }
        ExceptionClass::BreakpointLower | ExceptionClass::BreakpointSame
        | ExceptionClass::BKPT | ExceptionClass::BRK => {
            handle_breakpoint(esr, elr, spsr);
        }
        ExceptionClass::FP_SIMD => {
            handle_fp_simd();
        }
        _ => {
            panic!("Unhandled exception: {:?}", ec);
        }
    }
}

fn handle_syscall(esr: u32, elr: u64, spsr: u64) {
    // Syscall number is in ISS (bits 0-15)
    let syscall_num = (esr & 0xFFFF) as u64;

    // Get syscall args from registers (x0-x7)
    // We need to access the saved context on stack
    // For now, just log
    log::info!("Syscall #{}: ELR={:#x}", syscall_num, elr);

    // Return to user with result in x0
    // The assembly will restore registers
}

fn handle_data_abort(esr: u32, far: u64, elr: u64, spsr: u64) {
    let das = DataAbortSyndrome::from_esr(esr);
    let dfsc = FaultStatus::from(das.dfsc());

    log::error!("Data Abort: FAR={:#x} ELR={:#x} DFSC={:?} Write={} FNV={}",
                far, elr, dfsc, das.wnr(), das.fnv());

    match dfsc {
        FaultStatus::TranslationL0 | FaultStatus::TranslationL1
        | FaultStatus::TranslationL2 | FaultStatus::TranslationL3 => {
            // Page fault - handle via page fault handler
            handle_page_fault(far, das.wnr(), elr);
        }
        FaultStatus::PermissionL1 | FaultStatus::PermissionL2 | FaultStatus::PermissionL3 => {
            log::error!("Permission fault at {:#x}", far);
            panic!("Permission fault");
        }
        FaultStatus::Alignment => {
            log::error!("Alignment fault at {:#x}", far);
            // Could emulate unaligned access
            panic!("Alignment fault");
        }
        _ => {
            panic!("Unhandled data abort: {:?}", dfsc);
        }
    }
}

fn handle_instr_abort(esr: u32, far: u64, elr: u64, spsr: u64) {
    let ias = InstrAbortSyndrome::from_esr(esr);
    let ifsc = FaultStatus::from(ias.ifsc());

    log::error!("Instruction Abort: FAR={:#x} ELR={:#x} IFSC={:?}", far, elr, ifsc);

    match ifsc {
        FaultStatus::TranslationL0 | FaultStatus::TranslationL1
        | FaultStatus::TranslationL2 | FaultStatus::TranslationL3 => {
            handle_page_fault(far, false, elr);
        }
        _ => panic!("Unhandled instruction abort: {:?}", ifsc),
    }
}

fn handle_page_fault(vaddr: u64, write: bool, elr: u64) {
    log::warn!("Page fault at {:#x} (write={}) from {:#x}", vaddr, write, elr);

    // TODO: Implement demand paging
    // For now, panic
    panic!("Page fault not handled");
}

fn handle_breakpoint(esr: u32, elr: u64, spsr: u64) {
    log::warn!("Breakpoint at {:#x}", elr);
    // Could implement debugger
    panic!("Breakpoint");
}

fn handle_fp_simd() {
    // Enable FP/SIMD for current task
    let mut cpacr = cpacr_el1_read();
    // Set FPEN to 0b11 (traps disabled, FP/SIMD enabled at EL0/EL1)
    cpacr |= 0b11 << 20;
    cpacr_el1_write(cpacr);
    isb();
}

/// IRQ handler entry from assembly
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rust_irq_handler() {
    // Handle GIC interrupts
    super::gic::handle_irqs();

    // Handle timer interrupt
    super::timer::handle_irq();

    // Yield to scheduler if needed
    scheduler::maybe_yield();
}

/// FIQ handler
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rust_fiq_handler() {
    log::error!("FIQ received!");
    // Handle fast interrupt
}

/// SError handler
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rust_serror_handler(esr: u32, elr: u64, spsr: u64) {
    log::error!("SError: ESR={:#x} ELR={:#x}", esr, elr);
    panic!("SError");
}