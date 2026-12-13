//! Pure A6xx ring-register layout and initialization values.
//!
//! Register numbers are dword indices used by PM4 and MSM. Byte MMIO offsets
//! are derived separately so the two address spaces cannot be confused. This
//! module never accesses the GPU and deliberately does not enable the SQE.

pub const CP_RB_BASE: u32 = 0x0800;
pub const CP_RB_BASE_HI: u32 = 0x0801;
pub const CP_RB_CNTL: u32 = 0x0802;
pub const CP_RB_RPTR_ADDR: u32 = 0x0804;
pub const CP_RB_RPTR_ADDR_HI: u32 = 0x0805;
pub const CP_RB_RPTR: u32 = 0x0806;
pub const CP_RB_WPTR: u32 = 0x0807;
pub const CP_SQE_CNTL: u32 = 0x0808;
pub const CP_SQE_INSTR_BASE: u32 = 0x0830;
pub const CP_SQE_INSTR_BASE_HI: u32 = 0x0831;

pub const RING_BYTES: u64 = 32 * 1024;
pub const RING_BLOCK_BYTES: u32 = 32;
pub const RB_CNTL_NO_UPDATE: u32 = 1 << 27;
pub const MAX_REGISTER_WRITES: usize = 5;

pub const fn mmio_offset(register: u32) -> Option<u32> {
    if register > 0x3ffff {
        None
    } else {
        Some(register << 2)
    }
}

pub const fn ring_control(extended_apriv: bool) -> u32 {
    // Reference layout: BUFSZ=ilog2(32768/8)=12 at bits 0..5,
    // BLKSZ=ilog2(32/8)=2 at bits 8..13. Without extended APRIV,
    // hardware RPTR-shadow updates are disabled and CP_RB_RPTR is read instead.
    let default = 12 | (2 << 8);
    if extended_apriv {
        default
    } else {
        default | RB_CNTL_NO_UPDATE
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlanError {
    MisalignedRing,
    MisalignedReadPointer,
    AddressOverflow,
    ReadPointerOverlapsRing,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RegisterWrite {
    pub register: u32,
    pub value: u32,
}

impl RegisterWrite {
    pub const fn byte_offset(&self) -> Option<u32> {
        mmio_offset(self.register)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RegisterWrites {
    entries: [RegisterWrite; MAX_REGISTER_WRITES],
    len: usize,
}

impl RegisterWrites {
    pub fn as_slice(&self) -> &[RegisterWrite] {
        &self.entries[..self.len]
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RingPlan {
    ring_iova: u64,
    read_pointer_iova: Option<u64>,
    control: u32,
}

impl RingPlan {
    pub fn new(
        ring_iova: u64,
        read_pointer_iova: Option<u64>,
        extended_apriv: bool,
    ) -> Result<Self, PlanError> {
        if ring_iova & 63 != 0 {
            return Err(PlanError::MisalignedRing);
        }
        let ring_end = ring_iova
            .checked_add(RING_BYTES - 1)
            .ok_or(PlanError::AddressOverflow)?;
        if let Some(shadow) = read_pointer_iova {
            if shadow & 3 != 0 {
                return Err(PlanError::MisalignedReadPointer);
            }
            let shadow_end = shadow.checked_add(3).ok_or(PlanError::AddressOverflow)?;
            if shadow <= ring_end && ring_iova <= shadow_end {
                return Err(PlanError::ReadPointerOverlapsRing);
            }
        }
        Ok(Self {
            ring_iova,
            read_pointer_iova,
            control: ring_control(extended_apriv),
        })
    }

    pub const fn ring_iova(&self) -> u64 {
        self.ring_iova
    }

    pub const fn control(&self) -> u32 {
        self.control
    }

    pub const fn read_pointer_iova(&self) -> Option<u64> {
        self.read_pointer_iova
    }

    /// Register writes are ordered but not executed. CP_SQE_CNTL is excluded:
    /// firmware, protection, memory mapping and all other initialization must
    /// complete before the command processor can safely consume this ring.
    pub fn register_writes(&self) -> RegisterWrites {
        let mut entries = [RegisterWrite {
            register: 0,
            value: 0,
        }; MAX_REGISTER_WRITES];
        entries[0] = RegisterWrite {
            register: CP_RB_BASE,
            value: self.ring_iova as u32,
        };
        entries[1] = RegisterWrite {
            register: CP_RB_BASE_HI,
            value: (self.ring_iova >> 32) as u32,
        };
        entries[2] = RegisterWrite {
            register: CP_RB_CNTL,
            value: self.control,
        };
        let mut len = 3;
        if let Some(shadow) = self.read_pointer_iova {
            entries[3] = RegisterWrite {
                register: CP_RB_RPTR_ADDR,
                value: shadow as u32,
            };
            entries[4] = RegisterWrite {
                register: CP_RB_RPTR_ADDR_HI,
                value: (shadow >> 32) as u32,
            };
            len = 5;
        }
        RegisterWrites { entries, len }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a6xx_register_numbers_and_byte_offsets_match_the_xml() {
        for (register, offset) in [
            (CP_RB_BASE, 0x2000),
            (CP_RB_BASE_HI, 0x2004),
            (CP_RB_CNTL, 0x2008),
            (CP_RB_RPTR_ADDR, 0x2010),
            (CP_RB_RPTR_ADDR_HI, 0x2014),
            (CP_RB_RPTR, 0x2018),
            (CP_RB_WPTR, 0x201c),
            (CP_SQE_CNTL, 0x2020),
            (CP_SQE_INSTR_BASE, 0x20c0),
            (CP_SQE_INSTR_BASE_HI, 0x20c4),
        ] {
            assert_eq!(mmio_offset(register), Some(offset));
        }
        assert_eq!(mmio_offset(0x40000), None);
    }

    #[test]
    fn ring_control_matches_the_reference_default_and_no_update_mode() {
        assert_eq!(ring_control(true), 0x20c);
        assert_eq!(ring_control(false), 0x0800_020c);
    }

    #[test]
    fn base_and_control_writes_split_a_64_bit_iova() {
        let plan = RingPlan::new(0x0000_0001_2345_6000, None, true).unwrap();
        assert_eq!(
            plan.register_writes().as_slice(),
            &[
                RegisterWrite {
                    register: CP_RB_BASE,
                    value: 0x2345_6000,
                },
                RegisterWrite {
                    register: CP_RB_BASE_HI,
                    value: 1,
                },
                RegisterWrite {
                    register: CP_RB_CNTL,
                    value: 0x20c,
                },
            ]
        );
    }

    #[test]
    fn optional_read_pointer_shadow_adds_only_its_two_address_writes() {
        let plan = RingPlan::new(0x4000_0000, Some(0x0000_0001_5000_0000), false).unwrap();
        let writes = plan.register_writes();
        assert_eq!(writes.as_slice().len(), 5);
        assert_eq!(writes.as_slice()[2].value, 0x0800_020c);
        assert_eq!(writes.as_slice()[3].register, CP_RB_RPTR_ADDR);
        assert_eq!(writes.as_slice()[3].value, 0x5000_0000);
        assert_eq!(writes.as_slice()[4].register, CP_RB_RPTR_ADDR_HI);
        assert_eq!(writes.as_slice()[4].value, 1);
        assert!(
            writes
                .as_slice()
                .iter()
                .all(|write| write.register != CP_SQE_CNTL)
        );
    }

    #[test]
    fn unaligned_or_overflowing_addresses_are_rejected() {
        assert_eq!(
            RingPlan::new(0x1004, None, true),
            Err(PlanError::MisalignedRing)
        );
        assert_eq!(
            RingPlan::new(0x8000, Some(0x9002), true),
            Err(PlanError::MisalignedReadPointer)
        );
        assert_eq!(
            RingPlan::new(u64::MAX - 63, None, true),
            Err(PlanError::AddressOverflow)
        );
        assert_eq!(
            RingPlan::new(0x8000, Some(u64::MAX - 3), true),
            Ok(RingPlan {
                ring_iova: 0x8000,
                read_pointer_iova: Some(u64::MAX - 3),
                control: 0x20c,
            })
        );
    }

    #[test]
    fn read_pointer_shadow_cannot_live_inside_the_ring() {
        assert_eq!(
            RingPlan::new(0x8000, Some(0x8000), true),
            Err(PlanError::ReadPointerOverlapsRing)
        );
        assert_eq!(
            RingPlan::new(0x8000, Some(0xfff0), true),
            Err(PlanError::ReadPointerOverlapsRing)
        );
        assert!(RingPlan::new(0x8000, Some(0x1_0000), true).is_ok());
    }
}

// SM6225 DT kgsl_3d0_reg_memory. A6xx XML register indices are words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoreRead {
    Status,
    Counter,
    SqeControl,
    RingControl,
    ReadPointer,
    WritePointer,
}

impl CoreRead {
    pub const fn address(self) -> u64 {
        let word = match self {
            Self::Status => 0x210,
            // Only the low half is needed for a short progress sample.
            Self::Counter => 0x980,
            Self::SqeControl => CP_SQE_CNTL,
            Self::RingControl => CP_RB_CNTL,
            Self::ReadPointer => CP_RB_RPTR,
            Self::WritePointer => CP_RB_WPTR,
        };
        assert!(word < 0x40000 / 4);
        0x0590_0000 + word as u64 * 4
    }
}

pub fn sample_core(read: impl Fn(CoreRead) -> u32, delay: impl FnOnce()) -> Result<u32, CoreRead> {
    use CoreRead::*;
    let checked = |reg| {
        let v = read(reg);
        if v == u32::MAX || v == 0xdead_beef {
            Err(reg)
        } else {
            Ok(v)
        }
    };
    checked(Status)?;
    let first = checked(Counter)?;
    delay();
    let delta = checked(Counter)?.wrapping_sub(first);
    if delta == 0 || delta > i32::MAX as u32 {
        return Err(Counter);
    }
    for reg in [SqeControl, RingControl, ReadPointer, WritePointer] {
        checked(reg)?;
    }
    Ok(delta)
}

#[cfg(test)]
mod core_tests {
    use super::{CoreRead::*, sample_core};
    use std::cell::Cell;

    #[test]
    fn exact_addresses_and_low_word_wrap() {
        let index = Cell::new(0);
        let addresses = [
            0x5900840, 0x5902600, 0x5902600, 0x5902020, 0x5902008, 0x5902018, 0x590201c,
        ];
        let result = sample_core(
            |reg| {
                let i = index.get();
                assert_eq!(reg.address(), addresses[i]);
                index.set(i + 1);
                [0, 0xfffffff0, 16, 1, 0, 0, 0][i]
            },
            || assert_eq!(index.get(), 2),
        );
        assert_eq!(index.get(), 7);
        assert_eq!(result, Ok(32));
    }

    #[test]
    fn invalid_or_static_reads_block_cp_inventory() {
        assert_eq!(
            sample_core(
                |reg| {
                    assert_eq!(reg, Status);
                    u32::MAX
                },
                || panic!()
            ),
            Err(Status)
        );
        for second in [0, 9, 10, 0xdeadbeef, u32::MAX] {
            let count = Cell::new(0);
            let result = sample_core(
                |reg| {
                    assert!(matches!(reg, Status | Counter));
                    count.set(count.get() + 1);
                    [0, 10, second][count.get() - 1]
                },
                || {},
            );
            assert_eq!(result, Err(Counter));
        }
    }
}
