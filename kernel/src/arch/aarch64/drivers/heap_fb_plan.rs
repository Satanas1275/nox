//! Pure guards for the reversible physical heap-framebuffer experiment.
//!
//! No MMIO types or access functions are needed here: the small descriptions
//! below mirror the live DPU/SMMU observations and make the safety policy
//! testable on the host.

pub const FRAMEBUFFER_WIDTH: usize = 1080;
pub const FRAMEBUFFER_HEIGHT: usize = 2400;
pub const FRAMEBUFFER_BYTES: usize = FRAMEBUFFER_WIDTH * FRAMEBUFFER_HEIGHT * 4;
pub const HEAP_ALLOCATION_ORDER: usize = 12;
pub const HEAP_ALLOCATION_BYTES: usize = 4096 << HEAP_ALLOCATION_ORDER;
pub const ABL_FRAMEBUFFER_ADDRESS: u32 = 0x5c00_0000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DpuDescription {
    pub address: u32,
    pub stride: u32,
    pub source_size: u32,
    pub output_size: u32,
    pub operation_mode: u32,
    pub flush_pending: u32,
    pub vig0_matches: bool,
    pub dma0_matches: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StreamDescription {
    pub present: bool,
    pub sid: u16,
    pub translated: bool,
    pub context_error: bool,
    pub cbar: u32,
    pub context_control: u32,
    pub fault_status: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SmmuDescription {
    pub client_power_down: bool,
    pub global_fault: u32,
    pub layout_valid: bool,
    pub match_count: u16,
    pub streams: [StreamDescription; 4],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GuardError {
    AllocationAddress(u64),
    DpuSource,
    AmbiguousDpuPipes,
    FlushPending(u32),
    SmmuLayout,
    SmmuClientPowerDown,
    SmmuGlobalFault(u32),
    DisplayStreamCount(u16),
    DisplayStreamMissing,
    DisplayStreamNotTranslated,
    DisplayContextInvalid,
    StageTwoNotBypass(u32),
    StageOneEnabled(u32),
    ContextFault(u32),
}

pub const fn allocation_address(address: u64) -> Result<u32, GuardError> {
    if address == 0
        || address & 0xfff != 0
        || address > u32::MAX as u64
        || address + HEAP_ALLOCATION_BYTES as u64 > u32::MAX as u64 + 1
    {
        return Err(GuardError::AllocationAddress(address));
    }
    if address == ABL_FRAMEBUFFER_ADDRESS as u64 {
        return Err(GuardError::AllocationAddress(address));
    }
    Ok(address as u32)
}

/// Require exactly the already observed ABL VIG0 source, not merely a plausible
/// rectangle. Any concurrent flush blocks the experiment before allocation.
pub const fn validate_dpu(description: &DpuDescription) -> Result<(), GuardError> {
    if description.vig0_matches && description.dma0_matches {
        return Err(GuardError::AmbiguousDpuPipes);
    }
    if !description.vig0_matches
        || description.dma0_matches
        || description.address != ABL_FRAMEBUFFER_ADDRESS
        || description.stride & 0xffff != (FRAMEBUFFER_WIDTH * 4) as u32
        || description.source_size != ((FRAMEBUFFER_HEIGHT as u32) << 16) | FRAMEBUFFER_WIDTH as u32
        || description.output_size != description.source_size
        || description.operation_mode & 1 != 0
    {
        return Err(GuardError::DpuSource);
    }
    if description.flush_pending != 0 {
        return Err(GuardError::FlushPending(description.flush_pending));
    }
    Ok(())
}

/// Validate the same VIG0 geometry while the shell alternates between ABL and
/// its one managed heap buffer. No other source address is accepted.
pub const fn validate_flipping_dpu(
    description: &DpuDescription,
    heap_address: u32,
) -> Result<(), GuardError> {
    if description.address != ABL_FRAMEBUFFER_ADDRESS
        && (heap_address == 0
            || heap_address == ABL_FRAMEBUFFER_ADDRESS
            || description.address != heap_address)
    {
        return Err(GuardError::DpuSource);
    }
    let mut normalized = *description;
    normalized.address = ABL_FRAMEBUFFER_ADDRESS;
    normalized.vig0_matches = true;
    validate_dpu(&normalized)
}

/// S2CR selects a context bank, CBAR selects stage-1 translation with stage-2
/// bypass, and SCTLR.M=0 disables stage-1 translation. Only that exact identity
/// path permits treating a CPU physical heap address as the DPU source address.
pub const fn validate_smmu(description: &SmmuDescription) -> Result<(), GuardError> {
    if !description.layout_valid {
        return Err(GuardError::SmmuLayout);
    }
    if description.client_power_down {
        return Err(GuardError::SmmuClientPowerDown);
    }
    if description.global_fault != 0 {
        return Err(GuardError::SmmuGlobalFault(description.global_fault));
    }
    if description.match_count != 1 {
        return Err(GuardError::DisplayStreamCount(description.match_count));
    }
    let mut found = false;
    let mut index = 0;
    while index < description.streams.len() {
        let stream = &description.streams[index];
        if stream.present && stream.sid == 0x420 {
            if found {
                return Err(GuardError::DisplayStreamCount(description.match_count));
            }
            found = true;
            if !stream.translated {
                return Err(GuardError::DisplayStreamNotTranslated);
            }
            if stream.context_error {
                return Err(GuardError::DisplayContextInvalid);
            }
            // CBAR.TYPE=1: stage-1 translation, stage-2 bypass.
            if (stream.cbar >> 16) & 3 != 1 {
                return Err(GuardError::StageTwoNotBypass(stream.cbar));
            }
            if stream.context_control & 1 != 0 {
                return Err(GuardError::StageOneEnabled(stream.context_control));
            }
            // FORMAT bits 10:9 are not faults; all architected fault bits are.
            if stream.fault_status & 0xc000_01fe != 0 {
                return Err(GuardError::ContextFault(stream.fault_status));
            }
        }
        index += 1;
    }
    if !found {
        return Err(GuardError::DisplayStreamMissing);
    }
    Ok(())
}

/// Deterministic full-screen stripes with high-contrast corner markers. The
/// ABL framebuffer is not read or modified while this buffer is prepared.
pub const fn test_pixel(x: usize, y: usize) -> u32 {
    let mut color = match x * 8 / FRAMEBUFFER_WIDTH {
        0 => 0xffff_4040,
        1 => 0xffff_a040,
        2 => 0xffff_e040,
        3 => 0xff40_d070,
        4 => 0xff40_c0ff,
        5 => 0xff6060_ff,
        6 => 0xffb060_ff,
        _ => 0xff30_3038,
    };
    if y % 300 < 12 {
        color = 0xff00_0000;
    }
    if (x < 160 && y < 160) || (x + 160 >= FRAMEBUFFER_WIDTH && y + 160 >= FRAMEBUFFER_HEIGHT) {
        color = 0xffff_ffff;
    }
    color
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: u32 = (FRAMEBUFFER_HEIGHT as u32) << 16 | FRAMEBUFFER_WIDTH as u32;

    const fn valid_dpu() -> DpuDescription {
        DpuDescription {
            address: ABL_FRAMEBUFFER_ADDRESS,
            stride: 4320,
            source_size: SIZE,
            output_size: SIZE,
            operation_mode: 0x8000_0000,
            flush_pending: 0,
            vig0_matches: true,
            dma0_matches: false,
        }
    }

    const fn valid_smmu() -> SmmuDescription {
        let mut streams = [StreamDescription {
            present: false,
            sid: 0,
            translated: false,
            context_error: false,
            cbar: 0,
            context_control: 0,
            fault_status: 0,
        }; 4];
        streams[0] = StreamDescription {
            present: true,
            sid: 0x420,
            translated: true,
            context_error: false,
            cbar: 1 << 16,
            context_control: 0xe0,
            fault_status: 0x400,
        };
        SmmuDescription {
            client_power_down: false,
            global_fault: 0,
            layout_valid: true,
            match_count: 1,
            streams,
        }
    }

    #[test]
    fn accepts_only_page_aligned_distinct_low_physical_allocations() {
        assert_eq!(allocation_address(0x7100_0000), Ok(0x7100_0000));
        for address in [0, 0x7100_0001, 0x5c00_0000, 0x1_0000_0000, 0xffff_f000] {
            assert_eq!(
                allocation_address(address),
                Err(GuardError::AllocationAddress(address))
            );
        }
        assert_eq!(FRAMEBUFFER_BYTES, 10_368_000);
        assert_eq!(HEAP_ALLOCATION_BYTES, 16 * 1024 * 1024);
        assert!(FRAMEBUFFER_BYTES <= HEAP_ALLOCATION_BYTES);
    }

    #[test]
    fn dpu_guards_reject_changed_or_busy_pipelines() {
        assert_eq!(validate_dpu(&valid_dpu()), Ok(()));
        for field in 0..4 {
            let mut dpu = valid_dpu();
            match field {
                0 => dpu.address = 0x7100_0000,
                1 => dpu.stride = 4096,
                2 => dpu.source_size = 0,
                _ => dpu.output_size = 0,
            }
            assert_eq!(validate_dpu(&dpu), Err(GuardError::DpuSource));
        }
        let compressed = DpuDescription {
            operation_mode: 1,
            ..valid_dpu()
        };
        assert_eq!(validate_dpu(&compressed), Err(GuardError::DpuSource));
        let busy = DpuDescription {
            flush_pending: 1 << 17,
            ..valid_dpu()
        };
        assert_eq!(validate_dpu(&busy), Err(GuardError::FlushPending(1 << 17)));
        let ambiguous = DpuDescription {
            dma0_matches: true,
            ..valid_dpu()
        };
        assert_eq!(validate_dpu(&ambiguous), Err(GuardError::AmbiguousDpuPipes));
    }

    #[test]
    fn flipping_guard_accepts_only_abl_or_the_managed_heap_source() {
        let heap = 0x7100_0000;
        let flipped = DpuDescription {
            address: heap,
            vig0_matches: false,
            ..valid_dpu()
        };
        assert_eq!(validate_flipping_dpu(&flipped, heap), Ok(()));
        assert_eq!(validate_flipping_dpu(&valid_dpu(), heap), Ok(()));
        for (description, managed) in [
            (DpuDescription { address: 0x7200_0000, ..flipped }, heap),
            (flipped, 0),
            (flipped, ABL_FRAMEBUFFER_ADDRESS),
            (DpuDescription { address: 0, vig0_matches: false, ..valid_dpu() }, 0),
        ] {
            assert_eq!(validate_flipping_dpu(&description, managed), Err(GuardError::DpuSource));
        }
        let changed = DpuDescription { stride: 4096, ..flipped };
        assert_eq!(validate_flipping_dpu(&changed, heap), Err(GuardError::DpuSource));
    }

    #[test]
    fn smmu_guard_requires_the_exact_identity_path() {
        assert_eq!(validate_smmu(&valid_smmu()), Ok(()));
        let stage2 = SmmuDescription {
            streams: {
                let mut streams = valid_smmu().streams;
                streams[0].cbar = 0;
                streams
            },
            ..valid_smmu()
        };
        assert_eq!(
            validate_smmu(&stage2),
            Err(GuardError::StageTwoNotBypass(0))
        );
        let stage1 = SmmuDescription {
            streams: {
                let mut streams = valid_smmu().streams;
                streams[0].context_control = 0xe1;
                streams
            },
            ..valid_smmu()
        };
        assert_eq!(
            validate_smmu(&stage1),
            Err(GuardError::StageOneEnabled(0xe1))
        );
        let fault = SmmuDescription {
            streams: {
                let mut streams = valid_smmu().streams;
                streams[0].fault_status = 2;
                streams
            },
            ..valid_smmu()
        };
        assert_eq!(validate_smmu(&fault), Err(GuardError::ContextFault(2)));
    }

    #[test]
    fn smmu_guard_rejects_missing_extra_or_global_faults() {
        for count in [0, 2, 5] {
            let changed = SmmuDescription {
                match_count: count,
                ..valid_smmu()
            };
            assert_eq!(
                validate_smmu(&changed),
                Err(GuardError::DisplayStreamCount(count))
            );
        }
        let missing = SmmuDescription {
            streams: [valid_smmu().streams[1]; 4],
            ..valid_smmu()
        };
        assert_eq!(
            validate_smmu(&missing),
            Err(GuardError::DisplayStreamMissing)
        );
        let global = SmmuDescription {
            global_fault: 2,
            ..valid_smmu()
        };
        assert_eq!(validate_smmu(&global), Err(GuardError::SmmuGlobalFault(2)));
        let bypass = SmmuDescription {
            streams: {
                let mut streams = valid_smmu().streams;
                streams[0].translated = false;
                streams
            },
            ..valid_smmu()
        };
        assert_eq!(
            validate_smmu(&bypass),
            Err(GuardError::DisplayStreamNotTranslated)
        );
    }

    #[test]
    fn pattern_is_opaque_bounded_and_visibly_distinct() {
        let corners = [
            test_pixel(0, 0),
            test_pixel(1079, 0),
            test_pixel(0, 2399),
            test_pixel(1079, 2399),
        ];
        assert_eq!(corners[0], 0xffff_ffff);
        assert_eq!(corners[3], 0xffff_ffff);
        assert_ne!(corners[1], corners[2]);
        for color in corners {
            assert_eq!(color >> 24, 0xff);
        }
        assert_eq!(test_pixel(600, 320), 0xff40_c0ff);
        assert_eq!(test_pixel(600, 300), 0xff00_0000);
    }
}
