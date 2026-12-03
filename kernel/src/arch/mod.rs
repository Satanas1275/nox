//! Architecture-specific initialization

pub mod aarch64;

#[cfg(target_arch = "aarch64")]
pub use aarch64::*;

/// Initialize architecture-specific subsystems
pub fn init(dtb_ptr: u64, cpu_id: u64) {
    #[cfg(target_arch = "aarch64")]
    aarch64::init(dtb_ptr, cpu_id);
}