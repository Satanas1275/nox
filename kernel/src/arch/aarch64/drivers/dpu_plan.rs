//! Pure validation for the opt-in DPU shadow-register diagnostic.
//!
//! This file has no MMIO dependencies so the takeover guards can be tested on
//! the host. A matching address alone is insufficient: the source geometry,
//! stride and linear layout must all describe ABL's actual framebuffer.

pub const ABL_FRAMEBUFFER_ADDRESS: u32 = 0x5c00_0000;
pub const ABL_FRAMEBUFFER_STRIDE: u32 = 1080 * 4;
pub const ABL_FRAMEBUFFER_SIZE: u32 = (2400 << 16) | 1080;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Source {
    pub address: u32,
    pub stride: u32,
    pub source_size: u32,
    pub output_size: u32,
    pub operation_mode: u32,
}

impl Source {
    pub const fn is_exact_abl_framebuffer(&self) -> bool {
        self.address == ABL_FRAMEBUFFER_ADDRESS
            && self.stride & 0xffff == ABL_FRAMEBUFFER_STRIDE
            && self.source_size == ABL_FRAMEBUFFER_SIZE
            && self.output_size == ABL_FRAMEBUFFER_SIZE
            // SSPP_SRC_OP_MODE bit 0 enables UBWC compression.
            && self.operation_mode & 1 == 0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Pipe {
    Vig0,
    Dma0,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SelectionError {
    NoMatchingPipe,
    AmbiguousPipes,
}

pub const fn select_framebuffer_pipe(
    vig0: &Source,
    dma0: &Source,
) -> Result<Pipe, SelectionError> {
    match (vig0.is_exact_abl_framebuffer(), dma0.is_exact_abl_framebuffer()) {
        (true, false) => Ok(Pipe::Vig0),
        (false, true) => Ok(Pipe::Dma0),
        (false, false) => Err(SelectionError::NoMatchingPipe),
        (true, true) => Err(SelectionError::AmbiguousPipes),
    }
}

/// CTL_FLUSH assignments used by DPU v5+ (including DPU 6.10 on SM6225).
/// INTF, DSC and other blocks have separate flush registers and are not part
/// of this minimal source-only diagnostic.
pub const fn source_flush_mask(pipe: Pipe) -> u32 {
    match pipe {
        Pipe::Vig0 => 1 << 0,
        Pipe::Dma0 => 1 << 11,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommitError {
    SourceChanged { before: u32, after: u32 },
    FlushPending(u32),
}

/// Validate the live values between the shadow write and the source-only flush.
/// Any outstanding flush, including one for another block, aborts the probe.
pub const fn validate_source_commit(
    pipe: Pipe,
    before: u32,
    after: u32,
    pending_flush: u32,
) -> Result<u32, CommitError> {
    if before != ABL_FRAMEBUFFER_ADDRESS || after != before {
        return Err(CommitError::SourceChanged { before, after });
    }
    if pending_flush != 0 {
        return Err(CommitError::FlushPending(pending_flush));
    }
    Ok(source_flush_mask(pipe))
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn matching() -> Source {
        Source {
            address: ABL_FRAMEBUFFER_ADDRESS,
            stride: ABL_FRAMEBUFFER_STRIDE,
            source_size: ABL_FRAMEBUFFER_SIZE,
            output_size: ABL_FRAMEBUFFER_SIZE,
            operation_mode: 0,
        }
    }

    #[test]
    fn selects_only_the_exact_vig0_framebuffer() {
        assert_eq!(
            select_framebuffer_pipe(&matching(), &Source::default()),
            Ok(Pipe::Vig0)
        );
    }

    #[test]
    fn selects_only_the_exact_dma0_framebuffer() {
        assert_eq!(
            select_framebuffer_pipe(&Source::default(), &matching()),
            Ok(Pipe::Dma0)
        );
    }

    #[test]
    fn rejects_absent_and_ambiguous_pipelines() {
        assert_eq!(
            select_framebuffer_pipe(&Source::default(), &Source::default()),
            Err(SelectionError::NoMatchingPipe)
        );
        assert_eq!(
            select_framebuffer_pipe(&matching(), &matching()),
            Err(SelectionError::AmbiguousPipes)
        );
    }

    #[test]
    fn rejects_an_address_match_with_wrong_geometry_or_stride() {
        for (source_size, output_size, stride) in [
            (0, ABL_FRAMEBUFFER_SIZE, ABL_FRAMEBUFFER_STRIDE),
            (ABL_FRAMEBUFFER_SIZE, 0, ABL_FRAMEBUFFER_STRIDE),
            (ABL_FRAMEBUFFER_SIZE, ABL_FRAMEBUFFER_SIZE, 4096),
            (ABL_FRAMEBUFFER_SIZE, ABL_FRAMEBUFFER_SIZE, 4320 << 16),
        ] {
            let source = Source {
                source_size,
                output_size,
                stride,
                ..matching()
            };
            assert!(!source.is_exact_abl_framebuffer());
            assert_eq!(
                select_framebuffer_pipe(&source, &Source::default()),
                Err(SelectionError::NoMatchingPipe)
            );
        }
    }

    #[test]
    fn rejects_compressed_and_non_framebuffer_addresses() {
        let compressed = Source {
            operation_mode: 1,
            ..matching()
        };
        assert!(!compressed.is_exact_abl_framebuffer());

        let elsewhere = Source {
            address: ABL_FRAMEBUFFER_ADDRESS + 4096,
            ..matching()
        };
        assert!(!elsewhere.is_exact_abl_framebuffer());
    }

    #[test]
    fn ignores_unused_upper_plane_stride_but_not_other_format_bits() {
        let source = Source {
            stride: ABL_FRAMEBUFFER_STRIDE | (0x1234 << 16),
            operation_mode: 1 << 14,
            ..matching()
        };
        assert!(source.is_exact_abl_framebuffer());
    }

    #[test]
    fn source_flush_masks_touch_only_the_selected_pipe() {
        assert_eq!(source_flush_mask(Pipe::Vig0), 0x0000_0001);
        assert_eq!(source_flush_mask(Pipe::Dma0), 0x0000_0800);
        assert_ne!(source_flush_mask(Pipe::Vig0), source_flush_mask(Pipe::Dma0));
        // CTL_START and the CTL/LM0 flush bits must stay out of this probe.
        for pipe in [Pipe::Vig0, Pipe::Dma0] {
            assert_eq!(source_flush_mask(pipe) & ((1 << 6) | (1 << 17)), 0);
        }
    }

    #[test]
    fn commit_requires_an_unchanged_abl_address_and_an_idle_flush_register() {
        assert_eq!(
            validate_source_commit(
                Pipe::Vig0,
                ABL_FRAMEBUFFER_ADDRESS,
                ABL_FRAMEBUFFER_ADDRESS,
                0,
            ),
            Ok(1)
        );
        assert_eq!(
            validate_source_commit(Pipe::Vig0, 0x1234, 0x1234, 0),
            Err(CommitError::SourceChanged {
                before: 0x1234,
                after: 0x1234,
            })
        );
        assert_eq!(
            validate_source_commit(
                Pipe::Vig0,
                ABL_FRAMEBUFFER_ADDRESS,
                ABL_FRAMEBUFFER_ADDRESS + 4,
                0,
            ),
            Err(CommitError::SourceChanged {
                before: ABL_FRAMEBUFFER_ADDRESS,
                after: ABL_FRAMEBUFFER_ADDRESS + 4,
            })
        );
        for pending in [1, 1 << 11, 1 << 31] {
            assert_eq!(
                validate_source_commit(
                    Pipe::Vig0,
                    ABL_FRAMEBUFFER_ADDRESS,
                    ABL_FRAMEBUFFER_ADDRESS,
                    pending,
                ),
                Err(CommitError::FlushPending(pending))
            );
        }
    }
}
