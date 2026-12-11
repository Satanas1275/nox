//! Physical SM6225 RPM GLINK control session and opt-in VDDCX enable probe.
//!
//! Both paths write FIFO indices and ring only the RPM APCS mailbox. The default
//! entry point stops after OPEN. The separately gated VDDCX entry point sends
//! one active swen=1 request, with no retry or follow-up GPU action.

use super::super::registers::mmio::{read32, write32};
use super::super::timer;
use super::rpm_glink_session_plan::{self, Io, Report, SessionError};
#[cfg(feature = "rpm_vddcx_enable_probe")]
use super::rpm_glink_session_plan::TransactionReport;
#[cfg(feature = "rpm_vddcx_enable_probe")]
use super::rpm_gpu_path_plan::vddcx_enable;
use super::rpm_msg_ram::MESSAGE_RAM_BASE;

pub const APCS_GLOBAL_BASE: u64 = 0x0f11_1000;
pub const APCS_IPC_OFFSET: u64 = 8;
pub const APCS_RPM_MAILBOX: u64 = APCS_GLOBAL_BASE + APCS_IPC_OFFSET;
pub const APCS_RPM_BIT: u32 = 1;

struct Hardware;

impl Io for Hardware {
    fn read32(&mut self, offset: u64) -> u32 {
        read32(MESSAGE_RAM_BASE + offset)
    }

    fn write32(&mut self, offset: u64, value: u32) {
        write32(MESSAGE_RAM_BASE + offset, value);
    }

    fn sync(&mut self) {
        unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
    }

    fn doorbell(&mut self) {
        // SM6225's qcom,msm8994-apcs-kpss-global binding uses IPC at base + 8.
        write32(APCS_RPM_MAILBOX, APCS_RPM_BIT);
    }

    fn wait_1ms(&mut self) {
        timer::busy_wait_ms(1);
    }
}

/// Start only after a fresh all-zero inventory; stop after OPEN or any error.
pub fn handshake_only() -> Result<Report, SessionError> {
    rpm_glink_session_plan::run(&mut Hardware)
}

/// Send active VDDCX rwcx[0] swen=1 once as msg_id=1 and wait for its exact ACK.
/// Linux rpmpd_power_on() performs this enable before any optional corner vote.
#[cfg(feature = "rpm_vddcx_enable_probe")]
pub fn vddcx_enable_only() -> Result<TransactionReport, SessionError> {
    rpm_glink_session_plan::run_single_request(&mut Hardware, 1, vddcx_enable())
}
