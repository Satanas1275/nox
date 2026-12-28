//! Physical SM6225 RPM GLINK control session and opt-in VDDCX probes.
//!
//! Every path writes FIFO indices and rings only the RPM APCS mailbox. The
//! default entry point stops after OPEN. Separately gated VDDCX entries send
//! either active swen=1 alone or enable, active LOW_SVS and sleep LOW_SVS, with
//! strict ACK ordering, no retry and no follow-up GPU action.

use super::super::registers::mmio::{read32, write32};
use super::super::timer;
#[cfg(feature = "rpm_vddcx_enable_probe")]
use super::rpm_glink_session_plan::TransactionReport;
use super::rpm_glink_session_plan::{self, Io, Report, SessionError};
#[cfg(any(
    feature = "rpm_vddcx_low_svs_probe",
    feature = "rpm_gpu_bus_vote_probe"
))]
use super::rpm_glink_session_plan::{SequenceError, SequenceReport};
#[cfg(feature = "rpm_gpu_bus_vote_probe")]
use super::rpm_gpu_path_plan::gpu_lowest_opp_rpm_requests;
#[cfg(feature = "rpm_vddcx_enable_probe")]
use super::rpm_gpu_path_plan::vddcx_enable;
#[cfg(feature = "rpm_vddcx_low_svs_probe")]
use super::rpm_gpu_path_plan::vddcx_low_svs_rpm_requests;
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

/// On one fresh channel, send active swen=1, active LOW_SVS and sleep LOW_SVS.
/// The exact ACK for msg_id 1, 2 and 3 is required before each respective next
/// step. No bus vote, GPUCC access, firmware operation or retry is possible.
#[cfg(feature = "rpm_vddcx_low_svs_probe")]
pub fn vddcx_low_svs_sequence() -> Result<SequenceReport<3>, SequenceError> {
    rpm_glink_session_plan::run_three_requests(&mut Hardware, 1, vddcx_low_svs_rpm_requests())
}

/// Send the three VDDCX votes, zero average-only EBI active/sleep votes, then
/// the lowest-OPP BIMC active/sleep clock votes. Seven exact ACKs are required.
/// Any error stops before the next request; no MEMNOC, GPUCC or firmware access
/// is part of this probe. The fixed BIMC contribution assumes no other Nox client.
#[cfg(feature = "rpm_gpu_bus_vote_probe")]
pub fn gpu_lowest_opp_bus_sequence() -> Result<SequenceReport<7>, SequenceError> {
    #[cfg(feature = "rpm_gpu_desktop_probe")]
    {
        let (report, session) =
            rpm_glink_session_plan::open_and_run(&mut Hardware, 1, gpu_lowest_opp_rpm_requests())?;
        *AUDIO_SESSION.lock() = Some(session);
        return Ok(report);
    }
    #[cfg(not(feature = "rpm_gpu_desktop_probe"))]
    rpm_glink_session_plan::run_seven_requests(&mut Hardware, 1, gpu_lowest_opp_rpm_requests())
}

#[cfg(feature = "rpm_gpu_desktop_probe")]
static AUDIO_SESSION: spin::Mutex<Option<rpm_glink_session_plan::Session>> = spin::Mutex::new(None);

#[cfg(feature = "rpm_gpu_desktop_probe")]
pub fn audio_check() -> Result<(u32, u32, u32), u32> {
    let saved = AUDIO_SESSION.lock();
    let session = saved.as_ref().ok_or(0u32)?;
    session.audio_check(|offset| read32(MESSAGE_RAM_BASE + offset))
}

#[cfg(feature = "rpm_gpu_desktop_probe")]
pub fn enable_xo_once() -> Result<(), u32> {
    let session = AUDIO_SESSION.lock().take().ok_or(0u32)?;
    session.enable_xo(&mut Hardware)
}
