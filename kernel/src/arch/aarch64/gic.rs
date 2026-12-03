//! ARM64 GICv3 Driver (GIC-500/600 on SM6225)
//! Supports GICD (Distributor) + GICR (Redistributor) + ICC (CPU Interface)

use super::registers::sm6225::*;
use super::registers::*;
use crate::arch::aarch64::isb;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

// Manual bitfield constants (since tock-registers bitfield types are not accessible)
// GICD_CTLR bits
const GICD_CTLR_ENABLE_GRP0: u32 = 1 << 0;
const GICD_CTLR_ENABLE_GRP1: u32 = 1 << 1;
const GICD_CTLR_ENABLE_GRP1NS: u32 = 1 << 2;
const GICD_CTLR_ENABLE_GRP1S: u32 = 1 << 3;
const GICD_CTLR_ARE_NS: u32 = 1 << 4;
const GICD_CTLR_ARE_S: u32 = 1 << 5;
const GICD_CTLR_DS: u32 = 1 << 6;
const GICD_CTLR_E1NWF: u32 = 1 << 7;
const GICD_CTLR_RW: u32 = 1 << 31;

// GICR_CTLR bits
const GICR_CTLR_ENABLE_GRP0: u32 = 1 << 0;
const GICR_CTLR_ENABLE_GRP1: u32 = 1 << 1;
const GICR_CTLR_ENABLE_GRP1NS: u32 = 1 << 2;

// ICC_SRE_EL1 bits
const ICC_SRE_EL1_SRE: u32 = 1 << 0;
const ICC_SRE_EL1_DIB: u32 = 1 << 1;
const ICC_SRE_EL1_DFB: u32 = 1 << 2;

// ICC_CTLR_EL1 bits
const ICC_CTLR_EL1_CBPR_OFF: u32 = 1 << 0;
const ICC_CTLR_EL1_EOI_MODE: u32 = 1 << 1;
const ICC_CTLR_EL1_PRIORITY_MASK: u32 = 1 << 2;

static GICD_BASE_PTR: AtomicU64 = AtomicU64::new(GICD_BASE);
static GICR_BASE_PTR: AtomicU64 = AtomicU64::new(GICR_BASE);
static IRQ_HANDLERS: [AtomicU64; 1020] = [const { AtomicU64::new(0) }; 1020];

// GICD Register offsets
const GICD_OFF_CTLR: u64 = 0x0000;
const GICD_OFF_TYPER: u64 = 0x0004;
const GICD_OFF_IIDR: u64 = 0x0008;
const GICD_OFF_IGROUPR: u64 = 0x0080;
const GICD_OFF_ISENABLER: u64 = 0x0100;
const GICD_OFF_ICENABLER: u64 = 0x0180;
const GICD_OFF_ISPENDR: u64 = 0x0200;
const GICD_OFF_ICPENDR: u64 = 0x0280;
const GICD_OFF_ISACTIVER: u64 = 0x0300;
const GICD_OFF_ICACTIVER: u64 = 0x0380;
const GICD_OFF_IPRIORITYR: u64 = 0x0400;
const GICD_OFF_ITARGETSR: u64 = 0x0800;
const GICD_OFF_ICFGR: u64 = 0x0C00;
const GICD_OFF_IGRPMODR: u64 = 0x0D00;
const GICD_OFF_SGIR: u64 = 0x0F00;

// GICR Register offsets (per-redistributor)
const GICR_OFF_CTLR: u64 = 0x0000;
const GICR_OFF_IIDR: u64 = 0x0004;
const GICR_OFF_TYPER: u64 = 0x0008;
const GICR_OFF_WAKER: u64 = 0x0014;
const GICR_OFF_IGROUPR0: u64 = 0x0080;
const GICR_OFF_ISENABLER0: u64 = 0x0100;
const GICR_OFF_ICENABLER0: u64 = 0x0180;
const GICR_OFF_ISPENDR0: u64 = 0x0200;
const GICR_OFF_ICPENDR0: u64 = 0x0280;
const GICR_OFF_ISACTIVER0: u64 = 0x0300;
const GICR_OFF_ICACTIVER0: u64 = 0x0380;
const GICR_OFF_IPRIORITYR0: u64 = 0x0400;
const GICR_OFF_ICFGR0: u64 = 0x0C00;
const GICR_OFF_IGRPMODR0: u64 = 0x0D00;

pub fn gicd_base() -> u64 { GICD_BASE_PTR.load(Ordering::Relaxed) }
pub fn gicr_base() -> u64 { GICR_BASE_PTR.load(Ordering::Relaxed) }

/// Initialize GICv3
pub fn init() {
    // Read GICD_TYPER to get info
    let typer = unsafe { read32(gicd_base() + GICD_OFF_TYPER) };
    let num_irqs = 32 * ((typer & 0x1F) + 1);
    let has_lpi = (typer >> 17) & 1 == 1;
    let has_are = (typer >> 4) & 1 == 1;

    log::info!("GICD: {} IRQs, LPI: {}, ARE: {}", num_irqs, has_lpi, has_are);

    // Disable distributor
    unsafe { write32(gicd_base() + GICD_OFF_CTLR, 0) };

    // Set all SPIs to Group 1 (non-secure)
    for i in 0..((num_irqs - 32) / 32) {
        unsafe { write32(gicd_base() + GICD_OFF_IGROUPR + (i as u64) * 4, 0xFFFF_FFFF) };
    }

    // Set all SPI priorities to default (0x80)
    for i in 32..num_irqs {
        unsafe { write32(gicd_base() + GICD_OFF_IPRIORITYR + (i as u64) * 4, 0x80) };
    }

    // Set all SPIs to level-triggered (default)
    for i in 0..((num_irqs - 16) / 16) {
        unsafe { write32(gicd_base() + GICD_OFF_ICFGR + (i as u64) * 4, 0x0000_0000) };
    }

    // Enable distributor with ARE (Affinity Routing Enable)
    let ctlr = GICD_CTLR_ENABLE_GRP1 | GICD_CTLR_ENABLE_GRP1NS | GICD_CTLR_ARE_NS;
    unsafe { write32(gicd_base() + GICD_OFF_CTLR, ctlr) };

    // Initialize CPU interface (GICR for this CPU)
    init_cpu_interface();

    // Enable system registers for CPU interface
    let sre = ICC_SRE_EL1_SRE | ICC_SRE_EL1_DIB | ICC_SRE_EL1_DFB;
    icc_sre_el1_write(sre);
    isb();

    // Configure CPU interface
    let ctlr = ICC_CTLR_EL1_EOI_MODE | ICC_CTLR_EL1_CBPR_OFF;
    icc_ctlr_el1_write(ctlr);

    // Set priority mask to accept all (0xFF = lowest)
    icc_pmr_el1_write(0xFF);

    // Enable Group 1 interrupts at CPU interface
    let gicr_ctlr = GICR_CTLR_ENABLE_GRP1 | GICR_CTLR_ENABLE_GRP1NS;
    unsafe { write32(gicr_base() + GICR_OFF_CTLR, gicr_ctlr) };

    log::info!("GICv3 initialized");
}

fn init_cpu_interface() {
    // Wake up the redistributor
    let mut waker = unsafe { read32(gicr_base() + GICR_OFF_WAKER) };
    waker &= !1; // Clear ProcessorSleep
    unsafe { write32(gicr_base() + GICR_OFF_WAKER, waker) };

    // Wait for ChildrenAsleep to clear
    while unsafe { read32(gicr_base() + GICR_OFF_WAKER) } & 2 != 0 {
        core::hint::spin_loop();
    }

    // Configure PPIs/SGIs (interrupts 0-31)
    for i in 0..32 {
        unsafe { write32(gicr_base() + GICR_OFF_IPRIORITYR0 + i * 4, 0x80) };
    }

    // Enable PPIs (16-31) and SGIs (0-15) for Group 1
    unsafe { write32(gicr_base() + GICR_OFF_ISENABLER0, 0xFFFF_FFFF) };
    unsafe { write32(gicr_base() + GICR_OFF_IGROUPR0, 0xFFFF_FFFF) };
}

/// Enable an SPI interrupt
pub fn enable_irq(irq: u32) {
    if irq < 32 {
        // PPI/SGI - per CPU
        let reg = irq / 32;
        let bit = irq % 32;
        unsafe { write32(gicr_base() + GICR_OFF_ISENABLER0 + (reg as u64) * 4, 1 << bit) };
    } else if irq < 1020 {
        // SPI
        let reg = (irq - 32) / 32;
        let bit = (irq - 32) % 32;
        unsafe { write32(gicd_base() + GICD_OFF_ISENABLER + (reg as u64) * 4, 1 << bit) };
    }
}

/// Disable an SPI interrupt
pub fn disable_irq(irq: u32) {
    if irq < 32 {
        let reg = irq / 32;
        let bit = irq % 32;
        unsafe { write32(gicr_base() + GICR_OFF_ICENABLER0 + (reg as u64) * 4, 1 << bit) };
    } else if irq < 1020 {
        let reg = (irq - 32) / 32;
        let bit = (irq - 32) % 32;
        unsafe { write32(gicd_base() + GICD_OFF_ICENABLER + (reg as u64) * 4, 1 << bit) };
    }
}

/// Set interrupt priority (0 = highest, 255 = lowest)
pub fn set_priority(irq: u32, priority: u8) {
    if irq < 32 {
        unsafe { write32(gicr_base() + GICR_OFF_IPRIORITYR0 + irq as u64 * 4, priority as u32) };
    } else if irq < 1020 {
        unsafe { write32(gicd_base() + GICD_OFF_IPRIORITYR + irq as u64 * 4, priority as u32) };
    }
}

/// Set interrupt target CPU (for SPIs, using affinity routing)
pub fn set_target(irq: u32, cpu_mask: u64) {
    if irq >= 32 && irq < 1020 {
        // With ARE=1, use GICD_ITARGETSR with affinity
        let affinity = cpu_mask & 0xFF; // Simplified: single target
        unsafe { write32(gicd_base() + GICD_OFF_ITARGETSR + irq as u64 * 4, affinity as u32) };
    }
}

/// Set interrupt configuration (edge/level)
pub fn set_config(irq: u32, edge: bool) {
    if irq >= 16 && irq < 1020 {
        let reg = (irq - 16) / 16;
        let bit = ((irq - 16) % 16) * 2;
        let mut val = unsafe { read32(gicd_base() + GICD_OFF_ICFGR + reg as u64 * 4) };
        if edge {
            val |= 2 << bit; // Edge-triggered
        } else {
            val &= !(3 << bit); // Level-triggered
        }
        unsafe { write32(gicd_base() + GICD_OFF_ICFGR + reg as u64 * 4, val) };
    }
}

/// Register an IRQ handler
pub fn register_handler(irq: u32, handler: extern "C" fn(u32)) {
    if irq < 1020 {
        IRQ_HANDLERS[irq as usize].store(handler as u64, Ordering::Relaxed);
        enable_irq(irq);
    }
}

/// Unregister an IRQ handler
pub fn unregister_handler(irq: u32) {
    if irq < 1020 {
        disable_irq(irq);
        IRQ_HANDLERS[irq as usize].store(0, Ordering::Relaxed);
    }
}

/// Acknowledge interrupt and get INTID
pub fn ack() -> u32 {
    icc_iar1_el1_read() & 0xFFFFFF
}

/// End of Interrupt
pub fn eoi(intid: u32) {
    icc_eoir1_el1_write(intid);
}

/// Deactivate interrupt (for level-triggered)
pub fn deactivate(intid: u32) {
    icc_dir_el1_write(intid);
}

/// Complete interrupt handling (EOI + deactivate)
pub fn complete(intid: u32) {
    eoi(intid);
    deactivate(intid);
}

/// Handle pending interrupts - call from EL1 IRQ vector
pub fn handle_irqs() {
    loop {
        let intid = ack();
        if intid >= 1020 { break; } // Spurious or special

        let handler_ptr = IRQ_HANDLERS[intid as usize].load(Ordering::Relaxed);
        if handler_ptr != 0 {
            let handler: extern "C" fn(u32) = unsafe { core::mem::transmute(handler_ptr) };
            handler(intid);
        }

        complete(intid);
    }
}

/// Send SGI (Software Generated Interrupt) to target CPUs
pub fn send_sgi(sgi: u32, target_mask: u64) {
    if sgi < 16 {
        let sgir = ((target_mask & 0xFF) << 16) as u32 | (sgi & 0xF);
        unsafe { write32(gicd_base() + GICD_OFF_SGIR, sgir) };
    }
}

fn read32(addr: u64) -> u32 {
    unsafe { core::ptr::read_volatile(addr as *const u32) }
}

fn write32(addr: u64, val: u32) {
    unsafe { core::ptr::write_volatile(addr as *mut u32, val) }
}