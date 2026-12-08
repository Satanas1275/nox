//! Executor-independent CX/GX cold-power-up operations for SM6225.
//!
//! This module contains no MMIO accessor and no GPU, GMU, SMMU or SCM address.
//! It accepts only the fully off state observed by the read-only v3 inventory;
//! recovering an already-running or partially transitioned domain is a separate
//! problem and deliberately has no implicit power-cycle fallback here.

pub const GDSC_COLLAPSE: u32 = 1;
pub const GDSC_POWER_ON: u32 = 1 << 31;
pub const RESET_ASSERT: u32 = 1;
pub const CLAMP_ASSERT: u32 = 1;
pub const RESET_DELAY_US: u16 = 1;
pub const CX_STATUS_DELAY_US: u16 = 1;
pub const POST_POWER_DELAY_US: u16 = 1;
pub const GDSC_POLL_INTERVAL_US: u16 = 1;
pub const GDSC_POLL_LIMIT: u16 = 2_000;

pub mod offset {
    pub const GX_BCR: u64 = 0x1008;
    pub const GX_GDSCR: u64 = 0x100c;
    pub const CX_GDSCR: u64 = 0x106c;
    pub const GX_CLAMP_IO: u64 = 0x1508;
    pub const CX_GDS_HW_CTRL: u64 = 0x1540;
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ColdState {
    pub cx_gdscr: u32,
    pub cx_gds_hw_ctrl: u32,
    pub gx_gdscr: u32,
    pub gx_clamp_io: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ColdStateError {
    CxNotCollapsed,
    CxAlreadyPowered,
    GxNotCollapsed,
    GxAlreadyPowered,
    GxClampAlreadyReleased,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerOperation {
    /// The executor must preserve every bit outside `mask`.
    ReadModifyWrite {
        offset: u64,
        mask: u32,
        value: u32,
    },
    DelayUs(u16),
    Poll {
        offset: u64,
        mask: u32,
        expected: u32,
        interval_us: u16,
        limit: u16,
    },
}

impl ColdState {
    pub const fn validate(&self) -> Result<(), ColdStateError> {
        if self.cx_gdscr & GDSC_COLLAPSE == 0 {
            return Err(ColdStateError::CxNotCollapsed);
        }
        if self.cx_gds_hw_ctrl & GDSC_POWER_ON != 0 {
            return Err(ColdStateError::CxAlreadyPowered);
        }
        if self.gx_gdscr & GDSC_COLLAPSE == 0 {
            return Err(ColdStateError::GxNotCollapsed);
        }
        if self.gx_gdscr & GDSC_POWER_ON != 0 {
            return Err(ColdStateError::GxAlreadyPowered);
        }
        if self.gx_clamp_io & CLAMP_ASSERT == 0 {
            return Err(ColdStateError::GxClampAlreadyReleased);
        }
        Ok(())
    }

    /// Return operations only; nothing in this function touches hardware.
    /// CX precedes its child GX. The GX reset/clamp sequence follows the
    /// SM6115-family reset layout and the read-only MeowOS Topaz reference.
    pub const fn power_up_operations(&self) -> Result<[PowerOperation; 11], ColdStateError> {
        if let Err(error) = self.validate() {
            return Err(error);
        }
        Ok([
            PowerOperation::ReadModifyWrite {
                offset: offset::CX_GDSCR,
                mask: GDSC_COLLAPSE,
                value: 0,
            },
            // CX has GDS_HW_CTRL: its status is transient just after collapse
            // is cleared, so Linux waits before polling the real power state.
            PowerOperation::DelayUs(CX_STATUS_DELAY_US),
            PowerOperation::Poll {
                offset: offset::CX_GDS_HW_CTRL,
                mask: GDSC_POWER_ON,
                expected: GDSC_POWER_ON,
                interval_us: GDSC_POLL_INTERVAL_US,
                limit: GDSC_POLL_LIMIT,
            },
            PowerOperation::DelayUs(POST_POWER_DELAY_US),
            PowerOperation::ReadModifyWrite {
                offset: offset::GX_BCR,
                mask: RESET_ASSERT,
                value: RESET_ASSERT,
            },
            PowerOperation::DelayUs(RESET_DELAY_US),
            PowerOperation::ReadModifyWrite {
                offset: offset::GX_BCR,
                mask: RESET_ASSERT,
                value: 0,
            },
            PowerOperation::ReadModifyWrite {
                offset: offset::GX_CLAMP_IO,
                mask: CLAMP_ASSERT,
                value: 0,
            },
            PowerOperation::ReadModifyWrite {
                offset: offset::GX_GDSCR,
                mask: GDSC_COLLAPSE,
                value: 0,
            },
            // GX has no GDS_HW_CTRL: PWR_ON is read directly from its GDSCR.
            PowerOperation::Poll {
                offset: offset::GX_GDSCR,
                mask: GDSC_POWER_ON,
                expected: GDSC_POWER_ON,
                interval_us: GDSC_POLL_INTERVAL_US,
                limit: GDSC_POLL_LIMIT,
            },
            PowerOperation::DelayUs(POST_POWER_DELAY_US),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHYSICAL_V3: ColdState = ColdState {
        cx_gdscr: 0x0022_2001,
        cx_gds_hw_ctrl: 0x0000_5ff4,
        gx_gdscr: 0x0022_2001,
        gx_clamp_io: 1,
    };

    #[test]
    fn physical_v3_state_produces_cx_before_gx_operations() {
        let operations = PHYSICAL_V3.power_up_operations().unwrap();
        assert_eq!(operations.len(), 11);
        assert_eq!(
            operations[0],
            PowerOperation::ReadModifyWrite {
                offset: offset::CX_GDSCR,
                mask: 1,
                value: 0,
            }
        );
        assert!(matches!(
            operations[2],
            PowerOperation::Poll {
                offset: offset::CX_GDS_HW_CTRL,
                ..
            }
        ));
        assert!(matches!(
            operations[9],
            PowerOperation::Poll {
                offset: offset::GX_GDSCR,
                ..
            }
        ));
    }

    #[test]
    fn gx_reset_pulse_and_clamp_release_precede_collapse_clear() {
        let operations = PHYSICAL_V3.power_up_operations().unwrap();
        assert_eq!(
            operations[4],
            PowerOperation::ReadModifyWrite {
                offset: offset::GX_BCR,
                mask: 1,
                value: 1,
            }
        );
        assert_eq!(operations[5], PowerOperation::DelayUs(1));
        assert_eq!(
            operations[6],
            PowerOperation::ReadModifyWrite {
                offset: offset::GX_BCR,
                mask: 1,
                value: 0,
            }
        );
        assert_eq!(
            operations[7],
            PowerOperation::ReadModifyWrite {
                offset: offset::GX_CLAMP_IO,
                mask: 1,
                value: 0,
            }
        );
        assert_eq!(
            operations[8],
            PowerOperation::ReadModifyWrite {
                offset: offset::GX_GDSCR,
                mask: 1,
                value: 0,
            }
        );
    }

    #[test]
    fn polls_use_the_distinct_status_registers_and_are_bounded() {
        let operations = PHYSICAL_V3.power_up_operations().unwrap();
        for index in [2, 9] {
            match operations[index] {
                PowerOperation::Poll {
                    mask,
                    expected,
                    interval_us,
                    limit,
                    ..
                } => {
                    assert_eq!(mask, GDSC_POWER_ON);
                    assert_eq!(expected, GDSC_POWER_ON);
                    assert_eq!(interval_us, 1);
                    assert_eq!(limit, 2_000);
                }
                _ => panic!("missing bounded power poll"),
            }
        }
        assert_eq!(operations[1], PowerOperation::DelayUs(1));
        assert_ne!(offset::CX_GDS_HW_CTRL, offset::CX_GDSCR);
    }

    #[test]
    fn partially_transitioned_or_powered_states_are_rejected() {
        let cases = [
            (
                ColdState {
                    cx_gdscr: 0,
                    ..PHYSICAL_V3
                },
                ColdStateError::CxNotCollapsed,
            ),
            (
                ColdState {
                    cx_gds_hw_ctrl: GDSC_POWER_ON,
                    ..PHYSICAL_V3
                },
                ColdStateError::CxAlreadyPowered,
            ),
            (
                ColdState {
                    gx_gdscr: 0,
                    ..PHYSICAL_V3
                },
                ColdStateError::GxNotCollapsed,
            ),
            (
                ColdState {
                    gx_gdscr: GDSC_POWER_ON | GDSC_COLLAPSE,
                    ..PHYSICAL_V3
                },
                ColdStateError::GxAlreadyPowered,
            ),
            (
                ColdState {
                    gx_clamp_io: 0,
                    ..PHYSICAL_V3
                },
                ColdStateError::GxClampAlreadyReleased,
            ),
        ];
        for (state, expected) in cases {
            assert_eq!(state.power_up_operations(), Err(expected));
        }
    }

    #[test]
    fn all_described_writes_stay_inside_the_small_gpucc_power_block() {
        for operation in PHYSICAL_V3.power_up_operations().unwrap() {
            if let PowerOperation::ReadModifyWrite {
                offset,
                mask,
                value,
            } = operation
            {
                assert!(offset >= 0x1008 && offset <= 0x1540);
                assert_eq!(offset & 3, 0);
                assert_ne!(mask, 0);
                assert_eq!(value & !mask, 0);
                assert!((1..=2).contains(&mask.count_ones()));
            }
        }
    }
}
