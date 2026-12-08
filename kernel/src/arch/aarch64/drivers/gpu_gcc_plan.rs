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
}
