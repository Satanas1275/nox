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
}
