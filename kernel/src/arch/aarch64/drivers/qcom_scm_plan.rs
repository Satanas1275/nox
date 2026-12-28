//! Pure SMCCC64 descriptors for read-only Qualcomm SCM capability queries.
//!
//! No PAS initialization, memory setup, authentication, reset or aperture
//! command is represented as an executable operation in this module.

pub const GPU_PAS_ID: u64 = 13;
pub const OWNER_SIP: u32 = 2 << 24;
// ARM SMCCC: bit 31 is FAST, bit 30 is SMC64.
pub const SMC64_STD_CALL: u32 = 1 << 30;
pub const SMC64_FAST_CALL: u32 = 0xc000_0000;

pub const SVC_INFO: u32 = 0x06;
pub const INFO_IS_CALL_AVAIL: u32 = 0x01;
pub const SVC_PIL: u32 = 0x02;
pub const PIL_PAS_IS_SUPPORTED: u32 = 0x07;
pub const PIL_PAS_AUTH_AND_RESET: u32 = 0x05;
pub const SVC_MP: u32 = 0x0c;
pub const MP_CP_SMMU_APERTURE_ID: u32 = 0x1b;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Call {
    pub function_id: u32,
    pub arginfo: u32,
    pub args: [u64; 4],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Query {
    Smc64Convention,
    PasAuthAndResetAvailability,
    PasIsSupportedAvailability,
    GpuSmmuApertureAvailability,
    GpuPasSupport,
    AdspPasSupport,
}

pub const fn service_function(service: u32, command: u32) -> u32 {
    ((service & 0xff) << 8) | (command & 0xff)
}

pub const fn availability_argument(service: u32, command: u32) -> u64 {
    (OWNER_SIP | service_function(service, command)) as u64
}

pub const fn query_call(query: Query) -> Call {
    let (call_type, service, command, argument) = match query {
        Query::Smc64Convention => (
            SMC64_FAST_CALL,
            SVC_INFO,
            INFO_IS_CALL_AVAIL,
            availability_argument(SVC_INFO, INFO_IS_CALL_AVAIL),
        ),
        Query::PasAuthAndResetAvailability => (
            SMC64_STD_CALL,
            SVC_INFO,
            INFO_IS_CALL_AVAIL,
            availability_argument(SVC_PIL, PIL_PAS_AUTH_AND_RESET),
        ),
        Query::PasIsSupportedAvailability => (
            SMC64_STD_CALL,
            SVC_INFO,
            INFO_IS_CALL_AVAIL,
            availability_argument(SVC_PIL, PIL_PAS_IS_SUPPORTED),
        ),
        Query::GpuSmmuApertureAvailability => (
            SMC64_STD_CALL,
            SVC_INFO,
            INFO_IS_CALL_AVAIL,
            availability_argument(SVC_MP, MP_CP_SMMU_APERTURE_ID),
        ),
        Query::AdspPasSupport => (SMC64_STD_CALL, SVC_PIL, PIL_PAS_IS_SUPPORTED, 1),
        Query::GpuPasSupport => (SMC64_STD_CALL, SVC_PIL, PIL_PAS_IS_SUPPORTED, GPU_PAS_ID),
    };
    Call {
        function_id: call_type | OWNER_SIP | service_function(service, command),
        arginfo: 1,
        args: [argument, 0, 0, 0],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smc64_convention_probe_matches_the_linux_fast_call() {
        let call = query_call(Query::Smc64Convention);
        assert_eq!(call.function_id, 0xc200_0601);
        assert_eq!(call.arginfo, 1);
        assert_eq!(call.args, [0x0200_0601, 0, 0, 0]);
    }

    #[test]
    fn capability_queries_use_standard_smc64_info_calls() {
        for (query, argument) in [
            (Query::PasAuthAndResetAvailability, 0x0200_0205),
            (Query::PasIsSupportedAvailability, 0x0200_0207),
            (Query::GpuSmmuApertureAvailability, 0x0200_0c1b),
        ] {
            let call = query_call(query);
            assert_eq!(call.function_id, 0x4200_0601);
            assert_eq!(call.arginfo, 1);
            assert_eq!(call.args, [argument, 0, 0, 0]);
        }
    }

    #[test]
    fn gpu_pas_support_is_a_query_not_authentication() {
        let call = query_call(Query::GpuPasSupport);
        assert_eq!(query_call(Query::AdspPasSupport).args, [1, 0, 0, 0]);
        assert_eq!(call.function_id, 0x4200_0207);
        assert_eq!(call.args, [13, 0, 0, 0]);
        assert_ne!(call.function_id & 0xffff, 0x0205);
    }

    #[test]
    fn service_encoding_masks_ids_to_their_documented_bytes() {
        assert_eq!(service_function(0x102, 0x207), 0x0207);
        assert_eq!(service_function(SVC_PIL, PIL_PAS_AUTH_AND_RESET), 0x0205);
        assert_eq!(service_function(SVC_MP, MP_CP_SMMU_APERTURE_ID), 0x0c1b);
    }

    #[test]
    fn every_query_has_one_value_argument_and_no_memory_pointer() {
        for query in [
            Query::Smc64Convention,
            Query::PasAuthAndResetAvailability,
            Query::PasIsSupportedAvailability,
            Query::GpuSmmuApertureAvailability,
            Query::GpuPasSupport,
            Query::AdspPasSupport,
        ] {
            let call = query_call(query);
            assert_eq!(call.arginfo & 0xf, 1);
            assert_eq!(call.arginfo & !0xf, 0);
            assert_eq!(call.args[1..], [0, 0, 0]);
        }
    }
}
