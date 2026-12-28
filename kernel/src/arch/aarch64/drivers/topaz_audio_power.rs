//! SM6225 uses the SM6115 rpmpd and RPMCC bindings. The ADSP proxy
//! domains are transient votes for PAS startup, not steady-state settings.
//! V51 desktop encodes these requests locally only. V50 reset on hardware.
use super::rpm_gpu_path_plan::{
    RPMPD_KEY_ENABLE, RPMPD_KEY_LEVEL, Request,
    State::{Active, Sleep},
    Value::U32,
    gpu_lowest_opp_rpm_requests,
};
const LPI_CX: u32 = u32::from_le_bytes(*b"rwlc");
const LPI_MX: u32 = u32::from_le_bytes(*b"rwlm");
const MISC_CLK: u32 = u32::from_le_bytes(*b"clk0");
const XO_ENABLE: u32 = u32::from_le_bytes(*b"Enab");
// qcom_pas_pds_enable uses INT_MAX, clamped in sm6115_desc.
const TURBO_NO_CPR: u32 = 416;
fn domain(resource_type: u32) -> [Request; 3] {
    let enable = Request {
        state: Active,
        resource_type,
        resource_id: 0,
        key: RPMPD_KEY_ENABLE,
        value: U32(1),
    };
    let level = Request {
        key: RPMPD_KEY_LEVEL,
        value: U32(TURBO_NO_CPR),
        ..enable
    };
    [
        enable,
        level,
        Request {
            state: Sleep,
            ..level
        },
    ]
}
pub fn startup() -> [Request; 15] {
    // One session: opening GLINK again after the seven GPU votes would
    // discard the negotiated remote channel and restart message numbers.
    let xo = Request {
        state: Active,
        resource_type: MISC_CLK,
        resource_id: 0,
        key: XO_ENABLE,
        value: U32(1),
    };
    let mut list = [xo; 15];
    list[..7].copy_from_slice(&gpu_lowest_opp_rpm_requests());
    list[7..10].copy_from_slice(&domain(LPI_CX));
    list[10..13].copy_from_slice(&domain(LPI_MX));
    list[14].state = Sleep;
    list
}

/// qcom_pas_pds_disable drops the performance votes before power-off.
/// Keep the critical shared XO running. No ADSP reset or firmware load here.
pub fn pulse() -> [Request; 14] {
    let list = startup();
    let mut votes = [list[7]; 14];
    votes[..8].copy_from_slice(&list[7..]);
    for (dst, src) in votes[8..].iter_mut().zip([8, 9, 7, 11, 12, 10]) {
        *dst = Request {
            value: U32(0),
            ..list[src]
        };
    }
    votes
}
