//! Qualcomm SCM queries over the architectural AArch64 SMC64 convention.
//!
//! ZAP uses PAS 13. Desktop also supports explicit ADSP PAS 1.

use super::qcom_scm_plan::{Call, Query, query_call};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Response {
    pub status: i64,
    pub results: [u64; 3],
}

impl Response {
    /// SCM command availability/support queries return zero on success and a
    /// Boolean in x1. Preserve a transport/firmware error as `None`.
    pub const fn boolean_result(&self) -> Option<bool> {
        if self.status == 0 {
            Some(self.results[0] != 0)
        } else {
            None
        }
    }
}

fn invoke(call: Call) -> Response {
    const QCOM_SCM_INTERRUPTED: u64 = 1;
    const MAX_ATTEMPTS: usize = 4;

    let mut function_id = u64::from(call.function_id);
    let mut x6 = 0_u64;
    for _ in 0..MAX_ATTEMPTS {
        let mut x0 = function_id;
        let mut x1 = u64::from(call.arginfo);
        let mut x2 = call.args[0];
        let mut x3 = call.args[1];
        let mut x4 = call.args[2];
        let mut x5 = call.args[3];
        let mut x7 = 0_u64;
        unsafe {
            // SMCCC64 uses x0-x3 for arguments/results and permits firmware to
            // clobber the remaining caller-saved registers through x17. The
            // Qualcomm A6 quirk starts with x6=0, as in the reference driver.
            core::arch::asm!(
                "smc #0",
                inlateout("x0") x0,
                inlateout("x1") x1,
                inlateout("x2") x2,
                inlateout("x3") x3,
                inlateout("x4") x4,
                inlateout("x5") x5,
                inlateout("x6") x6,
                inlateout("x7") x7,
                lateout("x8") _,
                lateout("x9") _,
                lateout("x10") _,
                lateout("x11") _,
                lateout("x12") _,
                lateout("x13") _,
                lateout("x14") _,
                lateout("x15") _,
                lateout("x16") _,
                lateout("x17") _,
                options(nostack),
            );
        }
        if x0 != QCOM_SCM_INTERRUPTED {
            return Response {
                status: x0 as i64,
                results: [x1, x2, x3],
            };
        }
        function_id = QCOM_SCM_INTERRUPTED;
    }
    Response {
        status: QCOM_SCM_INTERRUPTED as i64,
        results: [0; 3],
    }
}

pub fn query(query: Query) -> Response {
    invoke(query_call(query))
}

#[cfg(test)]
mod tests {
    use super::Response;

    #[test]
    fn boolean_results_do_not_hide_scm_errors() {
        let unavailable = Response {
            status: -1,
            results: [1, 0, 0],
        };
        assert_eq!(unavailable.boolean_result(), None);
        assert_eq!(
            Response {
                status: 0,
                results: [1, 0, 0]
            }
            .boolean_result(),
            Some(true)
        );
    }
}

#[cfg(feature = "rpm_gpu_zap_probe")]
pub(super) fn gpu_pas(
    plan: &super::adreno_zap_plan::ZapPlan,
    kind: super::adreno_zap_plan::PasCallKind,
) -> super::adreno_zap_plan::PasOutcome {
    let desc = plan.call(kind);
    let response = invoke(Call {
        function_id: desc.function_id,
        arginfo: desc.arginfo,
        args: desc.args,
    });
    super::adreno_zap_plan::PasOutcome {
        status: response.status as u64,
        result: response.results[0],
    }
}

#[cfg(feature = "rpm_gpu_desktop_probe")]
pub(super) fn adsp_pas(step: super::topaz_adsp::Step, pa: u64) -> (i64, u64) {
    let (function_id, arginfo, args) = step.descriptor(pa);
    let response = invoke(Call { function_id, arginfo, args });
    (response.status, response.results[0])
}
