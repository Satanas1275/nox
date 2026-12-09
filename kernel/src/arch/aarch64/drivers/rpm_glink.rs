//! Physical SM6225 RPM GLINK handshake-only diagnostic.
//!
//! This path writes GLINK control frames and FIFO indices, then rings only the
//! RPM APCS mailbox. It contains no TX_DATA or RPM resource-request path.

use super::super::registers::mmio::{read32, write32};
use super::super::timer;
use super::rpm_glink_session_plan::{self, Io, Report, SessionError};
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
