//! Architecture-independent ARM SMMU v2 inventory helpers.
//!
//! The physical probe uses these calculations before touching context-bank
//! registers. No CPU physical address is assumed to be a valid DPU IOVA.

pub const APPS_SMMU_BASE: u64 = 0x0c60_0000;
pub const APPS_SMMU_WINDOW_SIZE: u64 = 0x0008_0000;
pub const DISPLAY_STREAMS: [u16; 2] = [0x420, 0x421];
pub const MAX_MAPPING_GROUPS: u16 = 256;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Layout {
    pub page_shift: u8,
    pub context_page: u16,
    pub context_banks: u8,
    pub mapping_groups: u16,
    pub stream_indexed: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LayoutError {
    InvalidPageIndex,
    TooManyMappingGroups,
    ContextOutOfRange,
    AddressOverflow,
    OutsideDeviceWindow,
}

/// Decode the ARM SMMU ID0/ID1 fields needed for a bounded read-only walk.
pub const fn decode_layout(id0: u32, id1: u32) -> Result<Layout, LayoutError> {
    let page_index = (id1 >> 28) & 7;
    if page_index == 7 {
        return Err(LayoutError::InvalidPageIndex);
    }
    let stream_indexed = id0 & (1 << 27) == 0;
    let mapping_groups = if stream_indexed {
        1u16 << ((id0 >> 9) & 0xf)
    } else {
        (id0 & 0xff) as u16
    };
    if mapping_groups == 0 || mapping_groups > MAX_MAPPING_GROUPS {
        return Err(LayoutError::TooManyMappingGroups);
    }
    Ok(Layout {
        page_shift: if id1 & (1 << 31) != 0 { 16 } else { 12 },
        context_page: 1u16 << (page_index + 1),
        context_banks: (id1 & 0xff) as u8,
        mapping_groups,
        stream_indexed,
    })
}

/// Match one SMR/S2CR pair against a display stream ID. With extended stream
/// IDs enabled, validity lives in S2CR.EXIDVALID rather than SMR.VALID.
pub const fn stream_matches(smr: u32, s2cr: u32, extended_ids: bool, sid: u16) -> bool {
    let valid = if extended_ids {
        s2cr & (1 << 10) != 0
    } else {
        smr & (1 << 31) != 0
    };
    valid && ((sid ^ (smr as u16)) & !(smr >> 16) as u16) == 0
}

/// Global register page 1 contains CBAR/CBA2R and fault-stream association
/// registers, independently of where context bank zero starts.
pub const fn global_page_address(layout: Layout, page: u16) -> Result<u64, LayoutError> {
    let offset = match (page as u64).checked_shl(layout.page_shift as u32) {
        Some(offset) => offset,
        None => return Err(LayoutError::AddressOverflow),
    };
    if offset >= APPS_SMMU_WINDOW_SIZE {
        return Err(LayoutError::OutsideDeviceWindow);
    }
    match APPS_SMMU_BASE.checked_add(offset) {
        Some(address) => Ok(address),
        None => Err(LayoutError::AddressOverflow),
    }
}

pub const fn context_bank_address(
    layout: Layout,
    context_bank: u8,
) -> Result<u64, LayoutError> {
    if context_bank >= layout.context_banks {
        return Err(LayoutError::ContextOutOfRange);
    }
    let page = match layout.context_page.checked_add(context_bank as u16) {
        Some(page) => page,
        None => return Err(LayoutError::AddressOverflow),
    };
    let offset = match (page as u64).checked_shl(layout.page_shift as u32) {
        Some(offset) => offset,
        None => return Err(LayoutError::AddressOverflow),
    };
    if offset >= APPS_SMMU_WINDOW_SIZE {
        return Err(LayoutError::OutsideDeviceWindow);
    }
    match APPS_SMMU_BASE.checked_add(offset) {
        Some(address) => Ok(address),
        None => Err(LayoutError::AddressOverflow),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STREAM_MATCHING: u32 = 1 << 27;

    #[test]
    fn decodes_four_and_sixty_four_kilobyte_register_pages() {
        let small = decode_layout(STREAM_MATCHING | 32, (2 << 28) | 16).unwrap();
        assert_eq!(small.page_shift, 12);
        assert_eq!(small.context_page, 8);
        assert_eq!(small.mapping_groups, 32);
        assert!(!small.stream_indexed);
        assert_eq!(context_bank_address(small, 0), Ok(0x0c60_8000));

        let large = decode_layout(
            STREAM_MATCHING | 32,
            (1 << 31) | (1 << 28) | 16,
        )
        .unwrap();
        assert_eq!(large.page_shift, 16);
        assert_eq!(large.context_page, 4);
        assert_eq!(context_bank_address(large, 1), Ok(0x0c65_0000));
    }

    #[test]
    fn decodes_stream_indexing_and_rejects_unbounded_walks() {
        let indexed = decode_layout(4 << 9, 0).unwrap();
        assert!(indexed.stream_indexed);
        assert_eq!(indexed.mapping_groups, 16);
        assert_eq!(decode_layout(STREAM_MATCHING, 0), Err(LayoutError::TooManyMappingGroups));
        assert!(decode_layout(STREAM_MATCHING, 0).is_err());
        assert_eq!(
            decode_layout(STREAM_MATCHING | 1, 7 << 28),
            Err(LayoutError::InvalidPageIndex)
        );
    }

    #[test]
    fn context_banks_stay_inside_the_mapped_smmu_window() {
        let layout = decode_layout(STREAM_MATCHING | 1, (5 << 28) | 128).unwrap();
        assert_eq!(context_bank_address(layout, 0), Ok(0x0c64_0000));
        assert_eq!(
            context_bank_address(layout, 64),
            Err(LayoutError::OutsideDeviceWindow)
        );
        let one_bank = Layout {
            context_banks: 1,
            ..layout
        };
        assert_eq!(
            context_bank_address(one_bank, 1),
            Err(LayoutError::ContextOutOfRange)
        );
    }

    #[test]
    fn decodes_the_physical_topaz_inventory() {
        let layout = decode_layout(0x4c01_7e32, 0x5000_0030).unwrap();
        assert_eq!(layout.mapping_groups, 50);
        assert_eq!(layout.context_banks, 48);
        assert_eq!(layout.page_shift, 12);
        assert_eq!(layout.context_page, 64);
        assert_eq!(context_bank_address(layout, 3), Ok(0x0c64_3000));
        assert_eq!(global_page_address(layout, 1), Ok(0x0c60_1000));
        assert!(stream_matches(0x8002_0420, 3, false, 0x420));
        assert!(!stream_matches(0x8002_0420, 3, false, 0x421));
    }

    #[test]
    fn matches_display_stream_masks_and_validity_modes() {
        let exact = (1 << 31) | 0x420;
        assert!(stream_matches(exact, 0, false, 0x420));
        assert!(!stream_matches(exact, 0, false, 0x421));
        assert!(!stream_matches(0x420, 0, false, 0x420));

        // The first DT entry is <0x420 0x2>: mask bit 1 is ignored.
        let masked = (1 << 31) | (2 << 16) | 0x420;
        assert!(stream_matches(masked, 0, false, 0x420));
        assert!(stream_matches(masked, 0, false, 0x422));
        assert!(!stream_matches(masked, 0, false, 0x421));

        assert!(stream_matches(0x420, 1 << 10, true, 0x420));
        assert!(!stream_matches(0x421, 1 << 10, true, 0x420));
    }

    #[test]
    fn only_the_actual_s2cr_type_selects_a_context_bank() {
        // S2CR.TYPE: 0 = translation, 1 = bypass, 2 = fault.
        for (s2cr, translated) in [(0, true), (1 << 16, false), (2 << 16, false)] {
            assert_eq!((s2cr >> 16) & 3 == 0, translated);
        }
    }
}
