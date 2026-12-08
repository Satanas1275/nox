//! Bounded SM6225 GPU CX/GX cold power-up, without GPU/GMU/SMMU access.
//!
//! This is deliberately a separate opt-in diagnostic. It executes only the
//! audited `gpucc_power_plan` operations against GPUCC. It does not enable bus
//! clocks, RCGs or branches, authenticate firmware, or access an Adreno register.
//! A partially transitioned state is rejected and there is no implicit power-off
//! fallback; a subsequent fastboot boot returns through ABL's initial state.

use super::super::registers::mmio::{read32, write32};
use super::super::registers::sm6225::GPUCC_BASE;
use super::super::timer;
use super::gpucc_plan::offset as gpucc_offset;
use super::gpucc_power_plan::{
    self as plan, CLAMP_ASSERT, ColdState, ColdStateError, GDSC_POWER_ON, PowerOperation,
    RESET_ASSERT,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerError {
    InvalidState(ColdStateError),
    PollTimeout { offset: u64, observed: u32 },
    FinalVerification,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PowerReport {
    pub before: ColdState,
    pub after: ColdState,
    pub gx_reset_before: u32,
    pub gx_reset_after: u32,
    pub cx_polls: u16,
    pub gx_polls: u16,
}

fn read(offset: u64) -> u32 {
    read32(GPUCC_BASE + offset)
}

pub fn cold_state() -> ColdState {
    ColdState {
        cx_gdscr: read(plan::offset::CX_GDSCR),
        cx_gds_hw_ctrl: read(plan::offset::CX_GDS_HW_CTRL),
        gx_gdscr: read(plan::offset::GX_GDSCR),
        gx_clamp_io: read(plan::offset::GX_CLAMP_IO),
    }
}

fn poll(
    offset: u64,
    mask: u32,
    expected: u32,
    interval_us: u16,
    limit: u16,
) -> Result<u16, PowerError> {
    let mut observed = 0;
    for attempt in 1..=limit {
        observed = read(offset);
        if observed & mask == expected {
            return Ok(attempt);
        }
        if attempt != limit {
            timer::busy_wait_us(interval_us as u64);
        }
    }
    Err(PowerError::PollTimeout { offset, observed })
}

/// Apply the pure cold plan to GPUCC only. Every wait has a fixed poll bound.
pub fn power_up_cold(before: ColdState) -> Result<PowerReport, PowerError> {
    let operations = before
        .power_up_operations()
        .map_err(PowerError::InvalidState)?;
    let gx_reset_before = read(plan::offset::GX_BCR);
    let mut report = PowerReport {
        before,
        after: before,
        gx_reset_before,
        gx_reset_after: gx_reset_before,
        cx_polls: 0,
        gx_polls: 0,
    };

    for operation in operations {
        match operation {
            PowerOperation::ReadModifyWrite {
                offset,
                mask,
                value,
            } => {
                let previous = read(offset);
                write32(GPUCC_BASE + offset, (previous & !mask) | (value & mask));
                unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
            }
            PowerOperation::DelayUs(microseconds) => {
                timer::busy_wait_us(microseconds as u64);
            }
            PowerOperation::Poll {
                offset,
                mask,
                expected,
                interval_us,
                limit,
            } => {
                let polls = poll(offset, mask, expected, interval_us, limit)?;
                if offset == plan::offset::CX_GDS_HW_CTRL {
                    report.cx_polls = polls;
                } else if offset == plan::offset::GX_GDSCR {
                    report.gx_polls = polls;
                }
            }
        }
    }

    report.after = cold_state();
    report.gx_reset_after = read(plan::offset::GX_BCR);
    if report.after.cx_gds_hw_ctrl & GDSC_POWER_ON == 0
        || report.after.gx_gdscr & GDSC_POWER_ON == 0
        || report.after.gx_clamp_io & CLAMP_ASSERT != 0
        || report.gx_reset_after & RESET_ASSERT != 0
    {
        return Err(PowerError::FinalVerification);
    }
    Ok(report)
}

// Keep the power-plan and read-only inventory register layouts in lockstep.
const _: () = {
    assert!(plan::offset::CX_GDSCR == gpucc_offset::CX_GDSCR);
    assert!(plan::offset::CX_GDS_HW_CTRL == gpucc_offset::CX_GDS_HW_CTRL);
    assert!(plan::offset::GX_GDSCR == gpucc_offset::GX_GDSCR);
    assert!(plan::offset::GX_CLAMP_IO == gpucc_offset::GX_CLAMP_IO);
};
