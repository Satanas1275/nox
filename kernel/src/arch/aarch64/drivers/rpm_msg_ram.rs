//! Strictly read-only SM6225 RPM message-RAM inventory.
//!
//! No GLINK command, resource request or APCS doorbell write is present here.

use super::super::registers::mmio::read32;
use super::rpm_msg_ram_plan::{self, ProbeError, Snapshot};

pub const MESSAGE_RAM_BASE: u64 = 0x045f_0000;

/// Perform only the bounded reads requested by the pure layout decoder.
pub fn probe() -> Result<Snapshot, ProbeError> {
    rpm_msg_ram_plan::decode(|offset| read32(MESSAGE_RAM_BASE + offset))
}
