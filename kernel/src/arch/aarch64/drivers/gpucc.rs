//! Strictly read-only SM6225 GPUCC inventory.
//!
//! There is intentionally no write import or write helper in this module. In
//! particular, this probe never touches Adreno GPU, GMU-wrapper or Adreno-SMMU
//! registers. It only observes the clock controller while ABL's state is live.

use super::super::registers::mmio::read32;
use super::super::registers::sm6225::GPUCC_BASE;
use super::gpucc_plan::{self as plan, Pll, Rcg};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Snapshot {
    pub pll0: Pll,
    pub pll1: Pll,
    pub gfx3d_rcg: Rcg,
    pub gmu_rcg: Rcg,
    pub branches: [u32; plan::BRANCHES.len()],
    pub cx_gdscr: u32,
    pub cx_gds_hw_ctrl: u32,
    pub gx_gdscr: u32,
    pub gx_clamp_io: u32,
}

impl Snapshot {
    pub const fn cx_powered_on(&self) -> bool {
        plan::cx_powered_on(self.cx_gds_hw_ctrl)
    }

    pub const fn gx_powered_on(&self) -> bool {
        plan::gx_powered_on(self.gx_gdscr)
    }
}

#[inline]
fn read(offset: u64) -> u32 {
    read32(GPUCC_BASE + offset)
}

fn pll(mode: u64, user_control: u64, opmode: u64, status: u64) -> Pll {
    Pll {
        mode: read(mode),
        user_control: read(user_control),
        opmode: read(opmode),
        status: read(status),
    }
}

fn rcg(command: u64, config: u64) -> Rcg {
    Rcg {
        command: read(command),
        config: read(config),
    }
}

/// Capture only the bounded list audited by `gpucc_plan` host tests.
pub fn probe() -> Snapshot {
    use plan::offset as reg;

    Snapshot {
        pll0: pll(
            reg::PLL0_MODE,
            reg::PLL0_USER_CTL,
            reg::PLL0_OPMODE,
            reg::PLL0_STATUS,
        ),
        pll1: pll(
            reg::PLL1_MODE,
            reg::PLL1_USER_CTL,
            reg::PLL1_OPMODE,
            reg::PLL1_STATUS,
        ),
        gfx3d_rcg: rcg(reg::GX_GFX3D_RCG_CMD, reg::GX_GFX3D_RCG_CFG),
        gmu_rcg: rcg(reg::GMU_RCG_CMD, reg::GMU_RCG_CFG),
        branches: plan::BRANCHES.map(|branch| read(branch.offset)),
        cx_gdscr: read(reg::CX_GDSCR),
        cx_gds_hw_ctrl: read(reg::CX_GDS_HW_CTRL),
        gx_gdscr: read(reg::GX_GDSCR),
        gx_clamp_io: read(reg::GX_CLAMP_IO),
    }
}
