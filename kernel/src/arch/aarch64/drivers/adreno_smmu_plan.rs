//! Pure SM6225 Adreno SMMU v2 stream and register-window planning.
//!
//! The DT supplies two mapping descriptors covering GPU SIDs 0, 1 and 2. Their
//! runtime SMR/S2CR assignments and context-bank layout must still be measured
//! after the SMMU clocks/power state are known. This module performs no MMIO.

pub const ADRENO_SMMU_BASE: u64 = 0x059a_0000;
pub const ADRENO_SMMU_BYTES: u64 = 0x1_0000;
pub const MAX_MAPPING_GROUPS: u16 = 256;

pub const ID0: u64 = 0x020;
pub const ID1: u64 = 0x024;
pub const ID2: u64 = 0x028;
pub const ID7: u64 = 0x03c;
pub const SCR0: u64 = 0x000;
pub const SGFSR: u64 = 0x048;
pub const SMR: u64 = 0x800;
pub const S2CR: u64 = 0xc00;
pub const CB_SCTLR: u64 = 0x00;
pub const CB_TTBR0: u64 = 0x20;
pub const CB_TTBR1: u64 = 0x28;
pub const CB_TCR: u64 = 0x30;
pub const CB_FSR: u64 = 0x58;
pub const CB_FAR: u64 = 0x60;
pub const CB_FSYNR0: u64 = 0x68;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StreamSpec {
    pub id: u16,
    pub mask: u16,
}

pub const DT_STREAMS: [StreamSpec; 2] = [
    // <&adreno_smmu 0 1>: bit zero is ignored, covering SIDs zero and one.
    StreamSpec { id: 0, mask: 1 },
    // <&adreno_smmu 2 0>: exact SID two, conventionally the secure stream.
    StreamSpec { id: 2, mask: 0 },
];
pub const EXPECTED_SIDS: [u16; 3] = [0, 1, 2];

impl StreamSpec {
    pub const fn matches(&self, sid: u16) -> bool {
        (sid ^ self.id) & !self.mask == 0
    }
}

pub const fn is_expected_gpu_sid(sid: u16) -> bool {
    DT_STREAMS[0].matches(sid) || DT_STREAMS[1].matches(sid)
}

/// Match one SMR/S2CR pair using the SMMU's selected validity mode. In EXID
/// mode, S2CR.EXIDVALID replaces SMR.VALID; the ID/mask rule is unchanged.
pub const fn stream_matches(smr: u32, s2cr: u32, extended_ids: bool, sid: u16) -> bool {
    let valid = if extended_ids {
        s2cr & (1 << 10) != 0
    } else {
        smr & (1 << 31) != 0
    };
    valid && ((sid ^ (smr as u16)) & !(smr >> 16) as u16) == 0
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Route {
    Translation { context_bank: u8 },
    Bypass,
    Fault,
    Reserved,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlanError {
    ContextOutOfRange,
    MappingGroupOutOfRange,
    InvalidPageShift,
    AddressOverflow,
    OutsideDeviceWindow,
}

pub const fn decode_route(s2cr: u32, context_banks: u8) -> Result<Route, PlanError> {
    match (s2cr >> 16) & 3 {
        0 => {
            let context_bank = (s2cr & 0xff) as u8;
            if context_bank >= context_banks {
                Err(PlanError::ContextOutOfRange)
            } else {
                Ok(Route::Translation { context_bank })
            }
        }
        1 => Ok(Route::Bypass),
        2 => Ok(Route::Fault),
        _ => Ok(Route::Reserved),
    }
}

pub const fn register_address(offset: u64) -> Result<u64, PlanError> {
    if offset > ADRENO_SMMU_BYTES - 4 {
        return Err(PlanError::OutsideDeviceWindow);
    }
    match ADRENO_SMMU_BASE.checked_add(offset) {
        Some(address) => Ok(address),
        None => Err(PlanError::AddressOverflow),
    }
}

pub const fn mapping_register(
    table_base: u64,
    group: u16,
) -> Result<u64, PlanError> {
    if group >= MAX_MAPPING_GROUPS {
        return Err(PlanError::MappingGroupOutOfRange);
    }
    if table_base != SMR && table_base != S2CR {
        return Err(PlanError::OutsideDeviceWindow);
    }
    register_address(table_base + (group as u64) * 4)
}

/// Compute a context-bank register address only after decoding ID0/ID1. Both
/// the bank count and the 64-KiB device window are enforced before any read.
pub const fn context_register_address(
    page_shift: u8,
    context_page: u16,
    context_banks: u8,
    context_bank: u8,
    register: u64,
) -> Result<u64, PlanError> {
    if page_shift != 12 && page_shift != 16 {
        return Err(PlanError::InvalidPageShift);
    }
    if context_bank >= context_banks {
        return Err(PlanError::ContextOutOfRange);
    }
    let page = match context_page.checked_add(context_bank as u16) {
        Some(page) => page,
        None => return Err(PlanError::AddressOverflow),
    };
    let page_offset = match (page as u64).checked_shl(page_shift as u32) {
        Some(offset) => offset,
        None => return Err(PlanError::AddressOverflow),
    };
    let offset = match page_offset.checked_add(register) {
        Some(offset) => offset,
        None => return Err(PlanError::AddressOverflow),
    };
    register_address(offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dt_descriptors_expand_to_exactly_the_three_gpu_streams() {
        for sid in EXPECTED_SIDS {
            assert!(is_expected_gpu_sid(sid));
        }
        for sid in [3, 4, 0x420, u16::MAX] {
            assert!(!is_expected_gpu_sid(sid));
        }
        assert!(DT_STREAMS[0].matches(0));
        assert!(DT_STREAMS[0].matches(1));
        assert!(!DT_STREAMS[0].matches(2));
        assert!(DT_STREAMS[1].matches(2));
    }

    #[test]
    fn smr_masks_and_validity_modes_match_smmuv2_rules() {
        let masked = (1 << 31) | 0;
        assert!(stream_matches(masked, 0, false, 0));
        assert!(!stream_matches(masked, 0, false, 1));
        let masked = (1 << 31) | (1 << 16) | 0;
        assert!(stream_matches(masked, 0, false, 0));
        assert!(stream_matches(masked, 0, false, 1));
        assert!(!stream_matches(masked, 0, false, 2));
        assert!(stream_matches(0, 1 << 10, true, 0));
        assert!(!stream_matches(1 << 31, 0, true, 0));
    }

    #[test]
    fn s2cr_routing_distinguishes_translation_bypass_fault_and_reserved() {
        assert_eq!(
            decode_route(3, 4),
            Ok(Route::Translation { context_bank: 3 })
        );
        assert_eq!(decode_route(1 << 16, 4), Ok(Route::Bypass));
        assert_eq!(decode_route(2 << 16, 4), Ok(Route::Fault));
        assert_eq!(decode_route(3 << 16, 4), Ok(Route::Reserved));
        assert_eq!(decode_route(4, 4), Err(PlanError::ContextOutOfRange));
        // A bypass/fault route does not interpret its low byte as a bank.
        assert_eq!(decode_route((1 << 16) | 0xff, 0), Ok(Route::Bypass));
    }

    #[test]
    fn mapping_tables_are_bounded_to_256_groups_and_the_device_window() {
        assert_eq!(mapping_register(SMR, 0), Ok(0x059a_0800));
        assert_eq!(mapping_register(S2CR, 0), Ok(0x059a_0c00));
        assert_eq!(mapping_register(SMR, 255), Ok(0x059a_0bfc));
        assert_eq!(mapping_register(S2CR, 255), Ok(0x059a_0ffc));
        assert_eq!(
            mapping_register(SMR, 256),
            Err(PlanError::MappingGroupOutOfRange)
        );
        assert_eq!(
            mapping_register(CB_FAR, 0),
            Err(PlanError::OutsideDeviceWindow)
        );
        assert_eq!(
            register_address(ADRENO_SMMU_BYTES - 3),
            Err(PlanError::OutsideDeviceWindow)
        );
    }

    #[test]
    fn context_addresses_follow_the_decoded_page_layout() {
        assert_eq!(
            context_register_address(12, 8, 4, 0, CB_TTBR0),
            Ok(0x059a_8020)
        );
        assert_eq!(
            context_register_address(16, 2, 4, 1, CB_FAR),
            Err(PlanError::OutsideDeviceWindow)
        );
        assert_eq!(
            context_register_address(12, 8, 4, 4, CB_TTBR0),
            Err(PlanError::ContextOutOfRange)
        );
        assert_eq!(
            context_register_address(13, 8, 4, 0, CB_TTBR0),
            Err(PlanError::InvalidPageShift)
        );
    }

    #[test]
    fn context_reads_cannot_escape_the_adreno_smmu_mapping() {
        assert_eq!(
            context_register_address(12, 8, 32, 8, CB_TTBR0),
            Err(PlanError::OutsideDeviceWindow)
        );
        assert_eq!(
            context_register_address(12, u16::MAX, 1, 0, CB_FAR),
            Err(PlanError::OutsideDeviceWindow)
        );
        assert_eq!(
            context_register_address(16, u16::MAX, 1, 0, u64::MAX),
            Err(PlanError::AddressOverflow)
        );
    }
}
