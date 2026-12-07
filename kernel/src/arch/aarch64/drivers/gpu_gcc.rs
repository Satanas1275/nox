//! Strictly read-only GCC inventory for Adreno's external clock dependencies.
//!
//! No GPU, GMU-wrapper or Adreno-SMMU register is accessed by this module.

use super::super::registers::mmio::read32;
use super::super::registers::sm6225::GCC_BASE;
use super::gpu_gcc_plan::{Snapshot, offset as reg};

#[inline]
fn read(offset: u64) -> u32 {
    read32(GCC_BASE + offset)
}

/// Capture the nine GCC registers audited by the pure planning tests.
pub fn probe() -> Snapshot {
    Snapshot {
        gpll0_mode: read(reg::GPLL0_MODE),
        gpll0_user_control: read(reg::GPLL0_USER_CTL),
        gpll0_status: read(reg::GPLL0_STATUS),
        gpll0_opmode: read(reg::GPLL0_OPMODE),
        gpll0_enable: read(reg::GPLL0_ENABLE),
        gpu_gpll0_enable: read(reg::GPU_GPLL0_ENABLE),
        bimc_gpu_axi: read(reg::BIMC_GPU_AXI),
        gpu_memnoc_gfx: read(reg::GPU_MEMNOC_GFX),
        gpu_snoc_dvm_gfx: read(reg::GPU_SNOC_DVM_GFX),
    }
}
