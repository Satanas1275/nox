//! Pure descriptions for the GCC-side clocks required by the Adreno wrapper.
//!
//! These are observational decoders only. The GPU's BIMC and MEMNOC interfaces
//! live in GCC rather than GPUCC, so a GPUCC-only inventory cannot establish
//! that the complete Adreno clock set is available.

pub const GCC_MAPPING_BYTES: u64 = 0x1f_0000;

pub mod offset {
    pub const GPLL0_MODE: u64 = 0x0000;
    pub const GPLL0_USER_CTL: u64 = 0x000c;
    pub const GPLL0_STATUS: u64 = 0x0030;
    pub const GPLL0_OPMODE: u64 = 0x0038;
    pub const GPU_MEMNOC_GFX: u64 = 0x3_600c;
    pub const GPU_SNOC_DVM_GFX: u64 = 0x3_6018;
    pub const BIMC_GPU_AXI: u64 = 0x7_1154;
    pub const GPLL0_ENABLE: u64 = 0x7_9000;
    pub const GPU_GPLL0_ENABLE: u64 = 0x7_9004;
}

pub const READ_OFFSETS: [u64; 9] = [
    offset::GPLL0_MODE,
    offset::GPLL0_USER_CTL,
    offset::GPLL0_STATUS,
    offset::GPLL0_OPMODE,
    offset::GPU_MEMNOC_GFX,
    offset::GPU_SNOC_DVM_GFX,
    offset::BIMC_GPU_AXI,
    offset::GPLL0_ENABLE,
    offset::GPU_GPLL0_ENABLE,
];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Snapshot {
    pub gpll0_mode: u32,
    pub gpll0_user_control: u32,
    pub gpll0_status: u32,
    pub gpll0_opmode: u32,
    pub gpll0_enable: u32,
    pub gpu_gpll0_enable: u32,
    pub bimc_gpu_axi: u32,
    pub gpu_memnoc_gfx: u32,
    pub gpu_snoc_dvm_gfx: u32,
}

impl Snapshot {
    pub const fn gpll0_output_enabled(&self) -> bool {
        self.gpll0_opmode & 1 != 0 && self.gpll0_mode & 1 != 0
    }

    /// Lucid/Trion reports ACTIVE and LOCK_DET in PLL_MODE, not PLL_STATUS.
    pub const fn gpll0_active(&self) -> bool {
        self.gpll0_mode & (1 << 30) != 0
    }

    pub const fn gpll0_locked(&self) -> bool {
        self.gpll0_mode & (1 << 31) != 0
    }

    pub const fn gpll0_vote(&self) -> bool {
        self.gpll0_enable & 1 != 0
    }

    pub const fn gpu_gpll0_vote(&self) -> bool {
        self.gpu_gpll0_enable & (1 << 15) != 0
    }

    pub const fn gpu_gpll0_div_vote(&self) -> bool {
        self.gpu_gpll0_enable & (1 << 16) != 0
    }

    pub const fn bimc_gpu_axi_requested(&self) -> bool {
        self.bimc_gpu_axi & 1 != 0
    }

    /// BIMC uses BRANCH_HALT_DELAY, so CBCR bit 31 is not a valid clock verdict.
    pub const fn bimc_gpu_axi_clock_off(&self) -> Option<bool> {
        None
    }

    pub const fn memnoc_vote(&self) -> bool {
        self.gpu_memnoc_gfx & 1 != 0
    }

    pub const fn memnoc_clock_off(&self) -> bool {
        self.gpu_memnoc_gfx & (1 << 31) != 0
    }

    pub const fn snoc_dvm_requested(&self) -> bool {
        self.gpu_snoc_dvm_gfx & 1 != 0
    }

    pub const fn snoc_dvm_clock_off(&self) -> bool {
        self.gpu_snoc_dvm_gfx & (1 << 31) != 0
    }

    /// The GPU source is a votable branch. Its main/div votes do not require
    /// changing GPLL0's global OUTCTRL or OPMODE.RUN bits.
    pub const fn bus_operations(&self) -> Result<[BusOperation; 8], BusPlanError> {
        if !self.gpll0_active() {
            return Err(BusPlanError::Gpll0NotActive);
        }
        if !self.gpll0_locked() {
            return Err(BusPlanError::Gpll0NotLocked);
        }
        if !self.gpll0_vote() {
            return Err(BusPlanError::Gpll0VoteMissing);
        }
        Ok([
            BusOperation::ReadModifyWrite {
                offset: offset::GPU_GPLL0_ENABLE,
                mask: GPU_GPLL0_MAIN_VOTE,
                value: GPU_GPLL0_MAIN_VOTE,
            },
            BusOperation::DelayUs(BRANCH_DELAY_US),
            BusOperation::ReadModifyWrite {
                offset: offset::BIMC_GPU_AXI,
                mask: CBCR_ENABLE,
                value: CBCR_ENABLE,
            },
            BusOperation::DelayUs(BRANCH_DELAY_US),
            BusOperation::ReadModifyWrite {
                offset: offset::GPU_MEMNOC_GFX,
                mask: CBCR_ENABLE,
                value: CBCR_ENABLE,
            },
            BusOperation::PollClockOff {
                offset: offset::GPU_MEMNOC_GFX,
                interval_us: BRANCH_POLL_INTERVAL_US,
                limit: BRANCH_POLL_LIMIT,
            },
            BusOperation::ReadModifyWrite {
                offset: offset::GPU_SNOC_DVM_GFX,
                mask: CBCR_ENABLE,
                value: CBCR_ENABLE,
            },
            BusOperation::PollClockOff {
                offset: offset::GPU_SNOC_DVM_GFX,
                interval_us: BRANCH_POLL_INTERVAL_US,
                limit: BRANCH_POLL_LIMIT,
            },
        ])
    }

    /// BIMC and the GPLL0 source use delayed enable semantics: request readback
    /// is all that can be verified without inventing a halt-bit verdict.
    pub const fn bus_stage_verified(&self) -> bool {
        self.gpll0_active()
            && self.gpll0_locked()
            && self.gpll0_vote()
            && self.gpu_gpll0_vote()
            && self.bimc_gpu_axi_requested()
            && self.memnoc_vote()
            && !self.memnoc_clock_off()
            && self.snoc_dvm_requested()
            && !self.snoc_dvm_clock_off()
    }
}

pub const CBCR_ENABLE: u32 = 1;
pub const CBCR_CLOCK_OFF: u32 = 1 << 31;
pub const GPU_GPLL0_MAIN_VOTE: u32 = 1 << 15;
pub const BRANCH_DELAY_US: u16 = 10;
pub const BRANCH_POLL_INTERVAL_US: u16 = 1;
pub const BRANCH_POLL_LIMIT: u16 = 200;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BusPlanError {
    Gpll0NotActive,
    Gpll0NotLocked,
    Gpll0VoteMissing,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BusOperation {
    ReadModifyWrite {
        offset: u64,
        mask: u32,
        value: u32,
    },
    DelayUs(u16),
    PollClockOff {
        offset: u64,
        interval_us: u16,
        limit: u16,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gcc_reads_are_aligned_unique_and_bounded() {
        for (index, address) in READ_OFFSETS.iter().enumerate() {
            assert_eq!(address & 3, 0);
            assert!(*address < GCC_MAPPING_BYTES);
            assert!(!READ_OFFSETS[..index].contains(address));
        }
    }

    #[test]
    fn exact_gcc_layout_matches_the_sm6225_reference() {
        assert_eq!(offset::GPU_MEMNOC_GFX, 0x3600c);
        assert_eq!(offset::GPU_SNOC_DVM_GFX, 0x36018);
        assert_eq!(offset::BIMC_GPU_AXI, 0x71154);
        assert_eq!(offset::GPLL0_ENABLE, 0x79000);
        assert_eq!(offset::GPU_GPLL0_ENABLE, 0x79004);
    }

    #[test]
    fn gpll0_run_lock_and_vote_are_separate_observations() {
        let snapshot = Snapshot {
            gpll0_mode: 1 | (1 << 30),
            gpll0_opmode: 1,
            gpll0_enable: 1,
            ..Snapshot::default()
        };
        assert!(snapshot.gpll0_output_enabled());
        assert!(!snapshot.gpll0_locked());
        assert!(snapshot.gpll0_active());
        assert!(snapshot.gpll0_vote());
        assert!(
            !Snapshot {
                gpll0_mode: 0,
                ..snapshot
            }
            .gpll0_output_enabled()
        );
    }

    #[test]
    fn physical_lucid_fixture_reads_status_bits_from_mode() {
        // v2 and v3 differed in bit 27, but both physical MODE values have
        // ACTIVE and LOCK_DET set while OPMODE.RUN and MODE.OUTCTRL are clear.
        for mode in [0xd811_8005, 0xd011_8005] {
            let snapshot = Snapshot {
                gpll0_mode: mode,
                gpll0_user_control: 0x0000_0103,
                gpll0_status: 0,
                gpll0_opmode: 0,
                gpll0_enable: 1,
                ..Snapshot::default()
            };
            assert!(snapshot.gpll0_active());
            assert!(snapshot.gpll0_locked());
            assert!(snapshot.gpll0_vote());
            assert!(!snapshot.gpll0_output_enabled());
        }
    }

    #[test]
    fn gpu_gpll0_main_and_even_votes_use_distinct_bits() {
        let snapshot = Snapshot {
            gpu_gpll0_enable: (1 << 15) | (1 << 16),
            ..Snapshot::default()
        };
        assert!(snapshot.gpu_gpll0_vote());
        assert!(snapshot.gpu_gpll0_div_vote());
        assert!(
            !Snapshot {
                gpu_gpll0_enable: 1,
                ..Snapshot::default()
            }
            .gpu_gpll0_vote()
        );
    }

    #[test]
    fn bimc_halt_status_is_not_fabricated() {
        let snapshot = Snapshot {
            bimc_gpu_axi: 0x8000_0001,
            ..Snapshot::default()
        };
        assert!(snapshot.bimc_gpu_axi_requested());
        assert_eq!(snapshot.bimc_gpu_axi_clock_off(), None);
    }

    #[test]
    fn memnoc_vote_and_snoc_clock_status_use_the_reference_bits() {
        let snapshot = Snapshot {
            gpu_memnoc_gfx: 1,
            gpu_snoc_dvm_gfx: 0x8000_0001,
            ..Snapshot::default()
        };
        assert!(snapshot.memnoc_vote());
        assert!(!snapshot.memnoc_clock_off());
        assert!(snapshot.snoc_dvm_requested());
        assert!(snapshot.snoc_dvm_clock_off());
    }

    const PHYSICAL_BUS_START: Snapshot = Snapshot {
        gpll0_mode: 0xd011_8005,
        gpll0_user_control: 0x0000_0103,
        gpll0_status: 0,
        gpll0_opmode: 0,
        gpll0_enable: 1,
        gpu_gpll0_enable: 0,
        bimc_gpu_axi: 0x8000_0000,
        gpu_memnoc_gfx: 0x8000_4221,
        gpu_snoc_dvm_gfx: 0x8000_0000,
    };

    #[test]
    fn bus_plan_uses_the_gpu_vote_without_changing_global_pll_controls() {
        let operations = PHYSICAL_BUS_START.bus_operations().unwrap();
        assert!(!PHYSICAL_BUS_START.gpll0_output_enabled());
        assert_eq!(operations.len(), 8);
        assert_eq!(
            operations[0],
            BusOperation::ReadModifyWrite {
                offset: offset::GPU_GPLL0_ENABLE,
                mask: 1 << 15,
                value: 1 << 15,
            }
        );
        assert_eq!(operations[1], BusOperation::DelayUs(10));
        assert_eq!(operations[3], BusOperation::DelayUs(10));
        for operation in operations {
            if let BusOperation::ReadModifyWrite { offset, mask, .. } = operation {
                assert_ne!(offset, offset::GPLL0_MODE);
                assert_ne!(offset, offset::GPLL0_OPMODE);
                assert_eq!(
                    mask,
                    if offset == offset::GPU_GPLL0_ENABLE {
                        1 << 15
                    } else {
                        1
                    }
                );
            }
        }
    }

    #[test]
    fn bus_plan_rejects_missing_pll_prerequisites_before_writing() {
        assert_eq!(
            Snapshot {
                gpll0_mode: 1 << 31,
                gpll0_enable: 1,
                ..PHYSICAL_BUS_START
            }
            .bus_operations(),
            Err(BusPlanError::Gpll0NotActive)
        );
        assert_eq!(
            Snapshot {
                gpll0_mode: 1 << 30,
                ..PHYSICAL_BUS_START
            }
            .bus_operations(),
            Err(BusPlanError::Gpll0NotLocked)
        );
        assert_eq!(
            Snapshot {
                gpll0_enable: 0,
                ..PHYSICAL_BUS_START
            }
            .bus_operations(),
            Err(BusPlanError::Gpll0VoteMissing)
        );
    }

    #[test]
    fn only_memnoc_and_snoc_have_bounded_clock_off_polls() {
        let operations = PHYSICAL_BUS_START.bus_operations().unwrap();
        for (index, offset) in [(5, offset::GPU_MEMNOC_GFX), (7, offset::GPU_SNOC_DVM_GFX)] {
            assert_eq!(
                operations[index],
                BusOperation::PollClockOff {
                    offset,
                    interval_us: 1,
                    limit: 200,
                }
            );
        }
        assert!(operations.iter().all(|operation| !matches!(
            operation,
            BusOperation::PollClockOff {
                offset: offset::BIMC_GPU_AXI | offset::GPU_GPLL0_ENABLE,
                ..
            }
        )));
    }

    #[test]
    fn bus_verification_does_not_invent_a_bimc_halt_verdict() {
        let enabled = Snapshot {
            gpu_gpll0_enable: 1 << 15,
            bimc_gpu_axi: 0x8000_0001,
            gpu_memnoc_gfx: 1,
            gpu_snoc_dvm_gfx: 1,
            ..PHYSICAL_BUS_START
        };
        assert!(enabled.bus_stage_verified());
        for lost in [1 << 30, 1 << 31] {
            let mut unstable = enabled;
            unstable.gpll0_mode &= !lost;
            assert!(!unstable.bus_stage_verified());
        }
        let mut unvoted = enabled;
        unvoted.gpll0_enable = 0;
        assert!(!unvoted.bus_stage_verified());
        assert!(enabled.bimc_gpu_axi_clock_off().is_none());
        assert!(
            !Snapshot {
                gpu_memnoc_gfx: 0x8000_0001,
                ..enabled
            }
            .bus_stage_verified()
        );
        assert!(
            !Snapshot {
                gpu_snoc_dvm_gfx: 0x8000_0001,
                ..enabled
            }
            .bus_stage_verified()
        );
    }
}
