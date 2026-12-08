//! Pure register descriptions and conservative decoding for the SM6225 GPUCC.
//!
//! Offsets come from Linux's read-only hardware reference in
//! `drivers/clk/qcom/gpucc-sm6225.c`. This module deliberately does not infer a
//! clock frequency: PLL configuration, post-dividers and external GCC parents
//! all have to be known before such a calculation would be meaningful.

pub const GPUCC_MAPPING_BYTES: u64 = 0x9000;

pub mod offset {
    pub const PLL0_MODE: u64 = 0x0000;
    pub const PLL0_USER_CTL: u64 = 0x000c;
    pub const PLL0_OPMODE: u64 = 0x0028;
    pub const PLL0_STATUS: u64 = 0x0038;

    pub const PLL1_MODE: u64 = 0x0100;
    pub const PLL1_USER_CTL: u64 = 0x010c;
    pub const PLL1_STATUS: u64 = 0x0130;
    pub const PLL1_OPMODE: u64 = 0x0138;

    pub const GX_GFX3D_RCG_CMD: u64 = 0x101c;
    pub const GX_GFX3D_RCG_CFG: u64 = 0x1020;
    pub const GMU_RCG_CMD: u64 = 0x1120;
    pub const GMU_RCG_CFG: u64 = 0x1124;

    pub const CXO_AON_CBCR: u64 = 0x1004;
    pub const GX_GDSCR: u64 = 0x100c;
    pub const GX_GFX3D_CBCR: u64 = 0x1054;
    pub const CX_GDSCR: u64 = 0x106c;
    pub const AHB_CBCR: u64 = 0x1078;
    pub const CRC_AHB_CBCR: u64 = 0x107c;
    pub const CX_SNOC_DVM_CBCR: u64 = 0x108c;
    pub const SLEEP_CBCR: u64 = 0x1090;
    pub const CX_GMU_CBCR: u64 = 0x1098;
    pub const CXO_CBCR: u64 = 0x109c;
    pub const CX_GFX3D_CBCR: u64 = 0x10a4;
    pub const GX_CLAMP_IO: u64 = 0x1508;
    pub const CX_GDS_HW_CTRL: u64 = 0x1540;
    pub const HLOS1_VOTE_GPU_SMMU: u64 = 0x5000;
}

/// Every register read by the opt-in diagnostic. No other GPUCC address is read.
pub const READ_OFFSETS: [u64; 26] = [
    offset::PLL0_MODE,
    offset::PLL0_USER_CTL,
    offset::PLL0_OPMODE,
    offset::PLL0_STATUS,
    offset::PLL1_MODE,
    offset::PLL1_USER_CTL,
    offset::PLL1_STATUS,
    offset::PLL1_OPMODE,
    offset::GX_GFX3D_RCG_CMD,
    offset::GX_GFX3D_RCG_CFG,
    offset::GMU_RCG_CMD,
    offset::GMU_RCG_CFG,
    offset::CXO_AON_CBCR,
    offset::GX_GDSCR,
    offset::GX_GFX3D_CBCR,
    offset::CX_GDSCR,
    offset::AHB_CBCR,
    offset::CRC_AHB_CBCR,
    offset::CX_SNOC_DVM_CBCR,
    offset::SLEEP_CBCR,
    offset::CX_GMU_CBCR,
    offset::CXO_CBCR,
    offset::CX_GFX3D_CBCR,
    offset::GX_CLAMP_IO,
    offset::CX_GDS_HW_CTRL,
    offset::HLOS1_VOTE_GPU_SMMU,
];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Pll {
    pub mode: u32,
    pub user_control: u32,
    pub opmode: u32,
    pub status: u32,
}

impl Pll {
    /// Linux uses OPMODE.RUN together with MODE.OUTCTRL for these PLL types.
    pub const fn output_enabled(&self) -> bool {
        self.opmode & 1 != 0 && self.mode & 1 != 0
    }

    /// Both GPU PLL0 (Zonda) and PLL1 (Lucid) report status in PLL_MODE.
    /// PLL_STATUS is a separate register and does not carry these flags.
    pub const fn active_flag(&self) -> bool {
        self.mode & (1 << 30) != 0
    }

    pub const fn locked(&self) -> bool {
        self.mode & (1 << 31) != 0
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Rcg {
    pub command: u32,
    pub config: u32,
}

impl Rcg {
    pub const fn update_pending(&self) -> bool {
        self.command & 1 != 0
    }

    pub const fn root_enable_requested(&self) -> bool {
        self.command & (1 << 1) != 0
    }

    pub const fn root_off(&self) -> bool {
        self.command & (1 << 31) != 0
    }

    pub const fn source_selection(&self) -> u8 {
        ((self.config >> 8) & 7) as u8
    }

    pub const fn raw_half_integer_divider(&self) -> u8 {
        (self.config & 0xff) as u8
    }

    /// Both RCGs have mnd_width=0. A zero HID bypasses division; otherwise the
    /// parent is multiplied by 2/(HID+1). No parent frequency is assumed here.
    pub const fn parent_scale(&self) -> (u16, u16) {
        let hid = self.raw_half_integer_divider() as u16;
        if hid == 0 {
            (1, 1)
        } else if hid & 1 != 0 {
            (1, (hid + 1) / 2)
        } else {
            (2, hid + 1)
        }
    }

    pub const fn gfx_parent(&self) -> Option<GfxParent> {
        match self.source_selection() {
            0 => Some(GfxParent::Xo),
            1 => Some(GfxParent::Pll0Main),
            2 => Some(GfxParent::Pll0Twice),
            3 => Some(GfxParent::Pll1Even),
            4 => Some(GfxParent::Pll1Odd),
            5 => Some(GfxParent::Gpll0Main),
            _ => None,
        }
    }

    pub const fn gmu_parent(&self) -> Option<GmuParent> {
        match self.source_selection() {
            0 => Some(GmuParent::Xo),
            1 => Some(GmuParent::Pll0Main),
            3 => Some(GmuParent::Pll1Main),
            5 => Some(GmuParent::Gpll0Main),
            6 => Some(GmuParent::Gpll0Div),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GfxParent {
    Xo,
    Pll0Main,
    Pll0Twice,
    Pll1Even,
    Pll1Odd,
    Gpll0Main,
}

impl GfxParent {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Xo => "XO",
            Self::Pll0Main => "PLL0-main",
            Self::Pll0Twice => "PLL0-2x",
            Self::Pll1Even => "PLL1-even",
            Self::Pll1Odd => "PLL1-odd",
            Self::Gpll0Main => "GPLL0-main",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GmuParent {
    Xo,
    Pll0Main,
    Pll1Main,
    Gpll0Main,
    Gpll0Div,
}

impl GmuParent {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Xo => "XO",
            Self::Pll0Main => "PLL0-main",
            Self::Pll1Main => "PLL1-main",
            Self::Gpll0Main => "GPLL0-main",
            Self::Gpll0Div => "GPLL0-div",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HaltStatus {
    /// CBCR bit 31 is meaningful: one means clock off.
    ClockOffBit,
    /// BRANCH_HALT_SKIP or BRANCH_HALT_DELAY: bit 31 is not a valid verdict.
    Unavailable,
}

pub struct Branch {
    pub name: &'static str,
    pub offset: u64,
    pub halt_status: HaltStatus,
    pub voted: bool,
}

pub const BRANCHES: [Branch; 10] = [
    Branch {
        name: "GX_GFX3D",
        offset: offset::GX_GFX3D_CBCR,
        halt_status: HaltStatus::Unavailable,
        voted: false,
    },
    Branch {
        name: "AHB",
        offset: offset::AHB_CBCR,
        halt_status: HaltStatus::Unavailable,
        voted: false,
    },
    Branch {
        name: "CRC_AHB",
        offset: offset::CRC_AHB_CBCR,
        halt_status: HaltStatus::Unavailable,
        voted: false,
    },
    Branch {
        name: "CX_GFX3D",
        offset: offset::CX_GFX3D_CBCR,
        halt_status: HaltStatus::Unavailable,
        voted: false,
    },
    Branch {
        name: "CX_GMU",
        offset: offset::CX_GMU_CBCR,
        halt_status: HaltStatus::ClockOffBit,
        voted: false,
    },
    Branch {
        name: "CX_SNOC_DVM",
        offset: offset::CX_SNOC_DVM_CBCR,
        halt_status: HaltStatus::Unavailable,
        voted: false,
    },
    Branch {
        name: "CXO_AON",
        offset: offset::CXO_AON_CBCR,
        halt_status: HaltStatus::Unavailable,
        voted: false,
    },
    Branch {
        name: "CXO",
        offset: offset::CXO_CBCR,
        halt_status: HaltStatus::ClockOffBit,
        voted: false,
    },
    Branch {
        name: "SLEEP",
        offset: offset::SLEEP_CBCR,
        halt_status: HaltStatus::Unavailable,
        voted: false,
    },
    Branch {
        name: "HLOS1_SMMU_VOTE",
        offset: offset::HLOS1_VOTE_GPU_SMMU,
        halt_status: HaltStatus::ClockOffBit,
        voted: true,
    },
];

impl Branch {
    pub const fn enable_or_vote_requested(&self, value: u32) -> bool {
        value & 1 != 0
    }

    pub const fn clock_off(&self, value: u32) -> Option<bool> {
        match self.halt_status {
            HaltStatus::ClockOffBit => Some(value & (1 << 31) != 0),
            HaltStatus::Unavailable => None,
        }
    }

    pub const fn request_name(&self) -> &'static str {
        if self.voted { "vote" } else { "enable" }
    }
}

/// PWR_ON lives in GDS_HW_CTRL for CX, but directly in GDSCR for GX.
pub const fn cx_powered_on(gds_hw_ctrl: u32) -> bool {
    gds_hw_ctrl & (1 << 31) != 0
}

pub const fn gx_powered_on(gdscr: u32) -> bool {
    gdscr & (1 << 31) != 0
}

pub const RCG_UPDATE_POLLS: u16 = 500;
pub const RCG_UPDATE: u32 = 1;
pub const RCG_ROOT_ENABLE: u32 = 1 << 1;
pub const RCG_COMMAND_BUSY_MASK: u32 = 0xf3;
pub const RCG_ROOT_OFF: u32 = 1 << 31;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InitialRcg {
    Gfx3d320MHz,
    /// Read-only MeowOS Topaz reference: GPLL0 main divided by two.
    Gfx3d300MHzGpll0,
    Gmu200MHz,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RcgPlanError {
    RootAlreadyRunning,
    CommandBusy,
    ParentRateMismatch,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RcgOperation {
    /// A masked register update; CFG uses `u32::MAX` for a complete write.
    Write {
        offset: u64,
        mask: u32,
        value: u32,
    },
    WaitUpdateClear {
        offset: u64,
    },
    WaitRootRunning {
        offset: u64,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RcgProgram {
    pub kind: InitialRcg,
    pub config: u32,
    pub output_hz: u32,
}

impl InitialRcg {
    pub const fn command_offset(self) -> u64 {
        match self {
            Self::Gfx3d320MHz | Self::Gfx3d300MHzGpll0 => offset::GX_GFX3D_RCG_CMD,
            Self::Gmu200MHz => offset::GMU_RCG_CMD,
        }
    }

    pub const fn config_offset(self) -> u64 {
        self.command_offset() + 4
    }

    /// The caller must establish the selected parent's actual rate separately.
    /// Linux GFX uses PLL0_OUT_MAIN (640 MHz VCO / 2). The MeowOS 300 MHz
    /// alternative and GMU instead use GCC GPLL0 main.
    pub const fn required_parent_hz(self) -> u32 {
        match self {
            Self::Gfx3d320MHz => 320_000_000,
            Self::Gfx3d300MHzGpll0 | Self::Gmu200MHz => 600_000_000,
        }
    }

    pub const fn output_hz(self) -> u32 {
        match self {
            Self::Gfx3d320MHz => 320_000_000,
            Self::Gfx3d300MHzGpll0 => 300_000_000,
            Self::Gmu200MHz => 200_000_000,
        }
    }
}

/// Describe initial Linux GFX/GMU rates and the separate MeowOS 300 MHz path
/// without executing register IO. Roots must be idle and parked as in v3.
pub const fn initial_rcg_program(
    kind: InitialRcg,
    command: u32,
    parent_hz: u32,
) -> Result<RcgProgram, RcgPlanError> {
    if command & RCG_ROOT_OFF == 0 {
        return Err(RcgPlanError::RootAlreadyRunning);
    }
    if command & RCG_COMMAND_BUSY_MASK != 0 || command & RCG_ROOT_ENABLE != 0 {
        return Err(RcgPlanError::CommandBusy);
    }
    if parent_hz != kind.required_parent_hz() {
        return Err(RcgPlanError::ParentRateMismatch);
    }
    let (source_selection, half_integer_divider) = match kind {
        // PLL0_OUT_MAIN is already 320 MHz; HID zero bypasses RCG division.
        InitialRcg::Gfx3d320MHz => (1, 0),
        // MeowOS Topaz: GPLL0 main / 2, source 5 and HID = 2 * 2 - 1.
        InitialRcg::Gfx3d300MHzGpll0 => (5, 3),
        // Linux F(200 MHz, GPLL0_OUT_MAIN, 3): HID = 2 * 3 - 1 = 5.
        InitialRcg::Gmu200MHz => (5, 5),
    };
    Ok(RcgProgram {
        kind,
        config: half_integer_divider | (source_selection << 8),
        output_hz: kind.output_hz(),
    })
}

impl RcgProgram {
    /// Each wait must use at most RCG_UPDATE_POLLS reads, one microsecond apart.
    /// No branch, GDSC, PLL, GPU, GMU or SMMU enable operation is included.
    pub const fn operations(&self) -> [RcgOperation; 5] {
        let command = self.kind.command_offset();
        [
            RcgOperation::Write {
                offset: self.kind.config_offset(),
                mask: u32::MAX,
                value: self.config,
            },
            RcgOperation::Write {
                offset: command,
                mask: RCG_UPDATE,
                value: RCG_UPDATE,
            },
            RcgOperation::WaitUpdateClear { offset: command },
            RcgOperation::Write {
                offset: command,
                mask: RCG_ROOT_ENABLE,
                value: RCG_ROOT_ENABLE,
            },
            RcgOperation::WaitRootRunning { offset: command },
        ]
    }
}

pub const fn rcg_update_complete(command: u32) -> bool {
    command & RCG_UPDATE == 0
}

/// Match Linux clk_rcg2_is_enabled: ROOT_OFF is the running verdict.
pub const fn rcg_root_running(command: u32) -> bool {
    command & RCG_ROOT_OFF == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_stay_aligned_unique_and_inside_the_gpucc_mapping() {
        for (index, address) in READ_OFFSETS.iter().enumerate() {
            assert_eq!(address & 3, 0);
            assert!(*address < GPUCC_MAPPING_BYTES);
            assert!(!READ_OFFSETS[..index].contains(address));
        }
    }

    #[test]
    fn pll_output_active_and_lock_are_independent_observations() {
        let pll = Pll {
            mode: 1 | (1 << 30),
            opmode: 1,
            status: 1 << 31,
            ..Pll::default()
        };
        assert!(pll.output_enabled());
        assert!(pll.active_flag());
        assert!(!pll.locked());
        assert!(!Pll { mode: 0, ..pll }.output_enabled());
        assert!(!Pll { opmode: 0, ..pll }.output_enabled());

        // Contradictory MODE/STATUS values pin the Zonda/Lucid source register.
        let locked = Pll {
            mode: 1 << 31,
            status: 0,
            ..Pll::default()
        };
        assert!(locked.locked());
        assert!(!locked.active_flag());
        let stale_status = Pll {
            mode: 0,
            status: (1 << 30) | (1 << 31),
            ..Pll::default()
        };
        assert!(!stale_status.locked());
        assert!(!stale_status.active_flag());
    }

    #[test]
    fn gfx_parent_map_does_not_use_gmu_mapping() {
        let rcg = |selection: u32| Rcg {
            config: selection << 8,
            command: 0,
        };
        assert_eq!(rcg(0).gfx_parent(), Some(GfxParent::Xo));
        assert_eq!(rcg(2).gfx_parent(), Some(GfxParent::Pll0Twice));
        assert_eq!(rcg(3).gfx_parent(), Some(GfxParent::Pll1Even));
        assert_eq!(rcg(4).gfx_parent(), Some(GfxParent::Pll1Odd));
        assert_eq!(rcg(5).gfx_parent(), Some(GfxParent::Gpll0Main));
        assert_eq!(rcg(6).gfx_parent(), None);
    }

    #[test]
    fn gmu_parent_map_accepts_only_its_documented_parents() {
        let rcg = |selection: u32| Rcg {
            config: selection << 8,
            command: 0,
        };
        assert_eq!(rcg(0).gmu_parent(), Some(GmuParent::Xo));
        assert_eq!(rcg(1).gmu_parent(), Some(GmuParent::Pll0Main));
        assert_eq!(rcg(2).gmu_parent(), None);
        assert_eq!(rcg(3).gmu_parent(), Some(GmuParent::Pll1Main));
        assert_eq!(rcg(4).gmu_parent(), None);
        assert_eq!(rcg(5).gmu_parent(), Some(GmuParent::Gpll0Main));
        assert_eq!(rcg(6).gmu_parent(), Some(GmuParent::Gpll0Div));
    }

    #[test]
    fn rcg_status_and_divider_decode_without_inventing_a_frequency() {
        let rcg = Rcg {
            command: 0x8000_0003,
            config: 0x0302,
        };
        assert!(rcg.update_pending());
        assert!(rcg.root_enable_requested());
        assert!(rcg.root_off());
        assert_eq!(rcg.source_selection(), 3);
        assert_eq!(rcg.raw_half_integer_divider(), 2);
        assert_eq!(rcg.parent_scale(), (2, 3));
        assert_eq!(Rcg::default().parent_scale(), (1, 1));
        assert_eq!(
            Rcg {
                config: 1,
                ..Rcg::default()
            }
            .parent_scale(),
            (1, 1)
        );
        assert_eq!(
            Rcg {
                config: 3,
                ..Rcg::default()
            }
            .parent_scale(),
            (1, 2)
        );
    }

    #[test]
    fn branch_halt_status_is_not_fabricated_for_delay_or_skip_modes() {
        let gx = &BRANCHES[0];
        assert_eq!(gx.name, "GX_GFX3D");
        assert!(gx.enable_or_vote_requested(1));
        assert_eq!(gx.clock_off(0x8000_0001), None);

        let gmu = BRANCHES
            .iter()
            .find(|branch| branch.name == "CX_GMU")
            .unwrap();
        assert_eq!(gmu.clock_off(0x8000_0001), Some(true));
        assert_eq!(gmu.clock_off(1), Some(false));
    }

    #[test]
    fn smmu_vote_is_not_reported_as_an_unconditional_enable() {
        let vote = BRANCHES.iter().find(|branch| branch.voted).unwrap();
        assert_eq!(vote.offset, offset::HLOS1_VOTE_GPU_SMMU);
        assert_eq!(vote.request_name(), "vote");
        assert!(vote.enable_or_vote_requested(1));
    }

    #[test]
    fn cx_uses_hardware_status_while_gx_uses_its_gdscr() {
        assert!(!cx_powered_on(0));
        assert!(cx_powered_on(1 << 31));
        assert!(!gx_powered_on(0));
        assert!(gx_powered_on(1 << 31));
        assert_ne!(offset::CX_GDS_HW_CTRL, offset::CX_GDSCR);
        assert_ne!(offset::GX_GDSCR, offset::GX_CLAMP_IO);
    }

    #[test]
    fn initial_rcg_configs_match_the_sm6225_frequency_table() {
        let gfx = initial_rcg_program(InitialRcg::Gfx3d320MHz, 0x8000_0000, 320_000_000).unwrap();
        assert_eq!(gfx.config, 0x100);
        assert_eq!(gfx.output_hz, 320_000_000);
        assert_eq!(gfx.kind.command_offset(), offset::GX_GFX3D_RCG_CMD);

        let gmu = initial_rcg_program(InitialRcg::Gmu200MHz, 0x8000_0000, 600_000_000).unwrap();
        assert_eq!(gmu.config, 0x505);
        assert_eq!(gmu.output_hz, 200_000_000);
        assert_eq!(gmu.kind.command_offset(), offset::GMU_RCG_CMD);
    }

    #[test]
    fn meowos_gpll0_path_models_300mhz_without_gpu_pll0() {
        let program =
            initial_rcg_program(InitialRcg::Gfx3d300MHzGpll0, 0x8000_0000, 600_000_000).unwrap();
        assert_eq!(program.config, 0x503);
        assert_eq!(program.output_hz, 300_000_000);
        let decoded = Rcg {
            command: 0,
            config: program.config,
        };
        assert_eq!(decoded.gfx_parent(), Some(GfxParent::Gpll0Main));
        assert_eq!(decoded.parent_scale(), (1, 2));
        assert_eq!(
            initial_rcg_program(InitialRcg::Gfx3d300MHzGpll0, 0x8000_0000, 320_000_000,),
            Err(RcgPlanError::ParentRateMismatch)
        );
    }

    #[test]
    fn rcg_operations_keep_waits_between_configuration_and_enable() {
        let program = initial_rcg_program(InitialRcg::Gmu200MHz, 0x8000_0000, 600_000_000).unwrap();
        let command = offset::GMU_RCG_CMD;
        assert_eq!(
            program.operations(),
            [
                RcgOperation::Write {
                    offset: offset::GMU_RCG_CFG,
                    mask: u32::MAX,
                    value: 0x505,
                },
                RcgOperation::Write {
                    offset: command,
                    mask: RCG_UPDATE,
                    value: RCG_UPDATE,
                },
                RcgOperation::WaitUpdateClear { offset: command },
                RcgOperation::Write {
                    offset: command,
                    mask: RCG_ROOT_ENABLE,
                    value: RCG_ROOT_ENABLE,
                },
                RcgOperation::WaitRootRunning { offset: command },
            ]
        );
        assert_eq!(RCG_UPDATE_POLLS, 500);
        assert!(rcg_update_complete(0x8000_0002));
        assert!(!rcg_update_complete(0x8000_0003));
        assert!(rcg_root_running(2));
        assert!(!rcg_root_running(0x8000_0002));
    }

    #[test]
    fn rcg_reprogramming_requires_an_idle_parked_root() {
        let physical_v3_command = 0x8000_0000;
        assert!(
            initial_rcg_program(InitialRcg::Gfx3d320MHz, physical_v3_command, 320_000_000,).is_ok()
        );
        for command in [1, 2, 0x10, 0x80, 0] {
            assert!(initial_rcg_program(InitialRcg::Gfx3d320MHz, command, 320_000_000,).is_err());
        }
    }

    #[test]
    fn rcg_parent_rates_are_required_not_inferred() {
        assert_eq!(
            initial_rcg_program(InitialRcg::Gfx3d320MHz, 0x8000_0000, 19_200_000,),
            Err(RcgPlanError::ParentRateMismatch)
        );
        assert_eq!(
            initial_rcg_program(InitialRcg::Gmu200MHz, 0x8000_0000, 320_000_000,),
            Err(RcgPlanError::ParentRateMismatch)
        );
    }

    #[test]
    fn exact_pll_and_rcg_layouts_match_the_sm6225_reference() {
        assert_eq!(offset::PLL0_OPMODE, 0x28);
        assert_eq!(offset::PLL0_STATUS, 0x38);
        assert_eq!(offset::PLL1_STATUS, 0x130);
        assert_eq!(offset::PLL1_OPMODE, 0x138);
        assert_eq!(offset::GX_GFX3D_RCG_CMD, 0x101c);
        assert_eq!(offset::GMU_RCG_CMD, 0x1120);
        assert_eq!(offset::CX_GDS_HW_CTRL, 0x1540);
    }
}
