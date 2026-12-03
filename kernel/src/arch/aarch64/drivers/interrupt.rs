//! Interrupt Controller Driver - GICv3 wrapper

use super::super::gic;

/// Initialize interrupt controller
pub fn init() {
    gic::init();
    log::info!("Interrupt controller (GICv3) initialized");
}

/// Enable interrupt
pub fn enable(irq: u32) {
    gic::enable_irq(irq);
}

/// Disable interrupt
pub fn disable(irq: u32) {
    gic::disable_irq(irq);
}

/// Register handler
pub fn register(irq: u32, handler: extern "C" fn(u32)) {
    gic::register_handler(irq, handler);
}

/// Unregister handler
pub fn unregister(irq: u32) {
    gic::unregister_handler(irq);
}

/// Set priority
pub fn set_priority(irq: u32, priority: u8) {
    gic::set_priority(irq, priority);
}

/// Set target CPU
pub fn set_target(irq: u32, cpu_mask: u64) {
    gic::set_target(irq, cpu_mask);
}

/// Set config (edge/level)
pub fn set_config(irq: u32, edge: bool) {
    gic::set_config(irq, edge);
}

/// Send IPI (SGI)
pub fn send_ipi(target_mask: u64, sgi: u32) {
    gic::send_sgi(sgi, target_mask);
}

/// Common IRQ numbers for SM6225 (from DT)
pub mod irqs {
    // PPIs (per-CPU)
    pub const TIMER_PHYS: u32 = 30;
    pub const TIMER_VIRT: u32 = 27;
    pub const TIMER_HYP: u32 = 26;
    pub const TIMER_SEC: u32 = 29;

    // SGIs (0-15)
    pub const SGI_RESCHEDULE: u32 = 0;
    pub const SGI_CALL_FUNC: u32 = 1;
    pub const SGI_TLB_FLUSH: u32 = 2;
    pub const SGI_GENERIC: u32 = 3;

    // SPIs (32-1019) - SM6225 specific (from DT)
    // These are example allocations, real ones from DT
    pub const UART_DEBUG: u32 = 32;
    pub const GPIO_0: u32 = 33;
    pub const GPIO_1: u32 = 34;
    pub const I2C_0: u32 = 35;
    pub const I2C_1: u32 = 36;
    pub const I2C_2: u32 = 37;
    pub const I2C_3: u32 = 38;
    pub const I2C_4: u32 = 39;
    pub const I2C_5: u32 = 40;
    pub const I2C_6: u32 = 41;
    pub const I2C_7: u32 = 42;
    pub const UFS: u32 = 43;
    pub const DPU: u32 = 44;
    pub const DPU_VBIF: u32 = 45;
    pub const GPU: u32 = 46;
    pub const VENUS: u32 = 47;
    pub const ADSP: u32 = 48;
    pub const CDSP: u32 = 49;
    pub const MODEM: u32 = 50;
    pub const RPMH: u32 = 51;
    pub const SPMI: u32 = 52;
    pub const TLMM: u32 = 53;
    pub const TCSR: u32 = 54;
    pub const GCC: u32 = 55;
    pub const USB_HS: u32 = 56;
    pub const USB_SS: u32 = 57;
    pub const PCIe: u32 = 58;
    pub const CRYPTO: u32 = 59;
    pub const CAMERA_CCI_0: u32 = 60;
    pub const CAMERA_CCI_1: u32 = 61;
    pub const CAMERA_CSIPHY_0: u32 = 62;
    pub const CAMERA_CSIPHY_1: u32 = 63;
    pub const CAMERA_CSIPHY_2: u32 = 64;
    pub const CAMERA_CSIPHY_3: u32 = 65;
    pub const TOUCH: u32 = 66;
    pub const AUDIO_WCD: u32 = 67;
    pub const AUDIO_MI2S: u32 = 68;
    pub const SENSORS: u32 = 69;
}