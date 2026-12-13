//! Bounded GCC-only GPU GPLL0 source and bus-clock enablement.
//!
//! This does not change GPLL0 MODE/OPMODE, GPUCC, CX/GX, RCGs, Adreno, GMU,
//! SMMU or SCM state. BIMC and the GPLL0 source use delayed enable semantics;
//! only MEMNOC and SNOC have clock-off polls. There is no implicit rollback.

use super::super::registers::mmio::{read32, write32};
use super::super::registers::sm6225::GCC_BASE;
use super::super::timer;
use super::gpu_gcc;
use super::gpu_gcc_plan::{BusOperation, BusPlanError, CBCR_CLOCK_OFF, Snapshot};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BusError {
    InvalidState(BusPlanError),
    PollTimeout { offset: u64, observed: u32 },
    FinalVerification,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BusReport {
    pub before: Snapshot,
    pub after: Snapshot,
    pub memnoc_polls: u16,
    pub snoc_polls: u16,
}

fn read(offset: u64) -> u32 {
    read32(GCC_BASE + offset)
}

fn poll_clock_off(offset: u64, interval_us: u16, limit: u16) -> Result<u16, BusError> {
    let mut observed = 0;
    for attempt in 1..=limit {
        observed = read(offset);
        if observed & CBCR_CLOCK_OFF == 0 {
            return Ok(attempt);
        }
        if attempt != limit {
            timer::busy_wait_us(interval_us as u64);
        }
    }
    Err(BusError::PollTimeout { offset, observed })
}

/// Apply the pure GCC plan. Every hardware wait has a fixed iteration bound.
pub fn enable(before: Snapshot) -> Result<BusReport, BusError> {
    let operations = before.bus_operations().map_err(BusError::InvalidState)?;
    let mut report = BusReport {
        before,
        after: before,
        memnoc_polls: 0,
        snoc_polls: 0,
    };

    for operation in operations {
        match operation {
            BusOperation::ReadModifyWrite {
                offset,
                mask,
                value,
            } => {
                let previous = read(offset);
                write32(GCC_BASE + offset, (previous & !mask) | (value & mask));
                #[cfg(not(test))]
                unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
            }
            BusOperation::DelayUs(microseconds) => {
                timer::busy_wait_us(microseconds as u64);
            }
            BusOperation::PollClockOff {
                offset,
                interval_us,
                limit,
            } => {
                let polls = poll_clock_off(offset, interval_us, limit)?;
                if offset == super::gpu_gcc_plan::offset::GPU_MEMNOC_GFX {
                    report.memnoc_polls = polls;
                } else if offset == super::gpu_gcc_plan::offset::GPU_SNOC_DVM_GFX {
                    report.snoc_polls = polls;
                }
            }
        }
    }

    report.after = gpu_gcc::probe();
    if !report.after.bus_stage_verified() {
        return Err(BusError::FinalVerification);
    }
    Ok(report)
}
