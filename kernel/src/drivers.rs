//! Device Drivers

pub use crate::arch::aarch64::drivers::*;

/// Initialize all device drivers
pub fn init() {
    crate::arch::aarch64::drivers::init();
}