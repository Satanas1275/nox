//! Pure planning and guards for SM6225 DMA0-over-VIG0 composition.
//!
//! ABL keeps ownership of clocks, timing, the interface and the VIG0 stage-0
//! layer. This module derives bounded linear DMA0 planes at stage 1 and the
//! minimum LM0/CTL changes needed to place them above VIG0.

pub const PANEL_WIDTH: u16 = 1080;
pub const PANEL_HEIGHT: u16 = 2400;
pub const OVERLAY_WIDTH: u16 = 320;
pub const OVERLAY_HEIGHT: u16 = 320;
pub const OVERLAY_X: u16 = 380;
pub const OVERLAY_Y: u16 = 1040;
pub const OVERLAY_STRIDE: u32 = OVERLAY_WIDTH as u32 * 4;
pub const OVERLAY_BYTES: usize = OVERLAY_STRIDE as usize * OVERLAY_HEIGHT as usize;
pub const ALLOCATION_ORDER: usize = 7;
pub const ALLOCATION_BYTES: usize = 4096 << ALLOCATION_ORDER;
pub const USER_CURSOR_BASE: u64 = 0x0400_0000;
// Fullscreen aliases live above the 4 GiB identity map. The former 64/80 MiB
// aliases covered SDHCI and GENI SE2, disconnecting touch when EL0 enabled MMU.
pub const USER_COMPOSITOR_BASE: u64 = 0x0000_0004_0000_0000;
pub const USER_COMPOSITOR_FLIP_BASE: u64 = 0x0000_0004_0100_0000;
pub const CURSOR_WIDTH: u16 = 64;
pub const CURSOR_HEIGHT: u16 = 64;
pub const CURSOR_STRIDE: u32 = CURSOR_WIDTH as u32 * 4;
pub const CURSOR_BYTES: usize = CURSOR_STRIDE as usize * CURSOR_HEIGHT as usize;
pub const CURSOR_ALLOCATION_ORDER: usize = 2;
pub const CURSOR_ALLOCATION_BYTES: usize = 4096 << CURSOR_ALLOCATION_ORDER;
pub const FULLSCREEN_STRIDE: u32 = ((PANEL_WIDTH as u32 * 4) + 63) & !63;
pub const FULLSCREEN_BYTES: usize = FULLSCREEN_STRIDE as usize * PANEL_HEIGHT as usize;
pub const FULLSCREEN_ALLOCATION_ORDER: usize = 12;
pub const FULLSCREEN_ALLOCATION_BYTES: usize = 4096 << FULLSCREEN_ALLOCATION_ORDER;
pub const MAX_ALLOCATION_BYTES: usize = FULLSCREEN_ALLOCATION_BYTES;
pub const ABL_FRAMEBUFFER_BASE: u64 = 0x5c00_0000;
pub const ABL_FRAMEBUFFER_BYTES: u64 = PANEL_WIDTH as u64 * PANEL_HEIGHT as u64 * 4;

// These are force-on controls, not clock-status bits. ABL leaves both clear
// while VIG0 is displaying, so the probe preserves the measured clock state.
pub const CLOCK_VIG0: u32 = 1 << 0;
pub const CLOCK_DMA0: u32 = 1 << 8;
pub const EXPECTED_CLOCK_CONTROL0: u32 = 0xc000_0ccc;
pub const EXPECTED_CLOCK_CONTROL1: u32 = 1;
pub const EXPECTED_DMA0_UBWC_CONTROL: u32 = 0xc000_0101;
pub const CTL_BORDER_OUT: u32 = 1 << 24;
pub const VIG0_STAGE0: u32 = 2 << 0;
pub const DMA0_STAGE1: u32 = 3 << 18;
pub const EXPECTED_ABL_LAYER: u32 = CTL_BORDER_OUT | VIG0_STAGE0;
pub const FLUSH_DMA0_LM0_CTL: u32 = (1 << 11) | (1 << 6) | (1 << 17);

// dpu_hw_sspp_setup_format(): four 8-bit components, four unpacked elements,
// tight packing and four bytes per pixel. XRGB leaves SRCC3_EN clear.
pub const XRGB8888_FORMAT: u32 =
    (3 << 6) | (3 << 4) | (3 << 2) | 3 | ((4 - 1) << 12) | (1 << 17) | ((4 - 1) << 9);
pub const XRGB8888_UNPACK: u32 = (3 << 24) | (2 << 16) | (1 << 8);
pub const LINEAR_OPMODE: u32 = 1 << 31; // MDSS_MDP_OP_PE_OVERRIDE, no UBWC.

// DRM_MODE_BLEND_PIXEL_NONE / !format->alpha_enable on DPU < v12.
pub const OPAQUE_BLEND_OPERATION: u32 = 1 << 8; // FG const + BG const.
pub const OPAQUE_CONSTANT_ALPHA: u32 = 0x00ff_0000; // FG=0xffff, BG=0.

// ARGB enables the interleaved alpha component (SRCC3_EN). Nox pixels are
// 0xAARRGGBB in little-endian memory, so the unpack pattern is unchanged.
pub const ARGB8888_FORMAT: u32 = XRGB8888_FORMAT | (1 << 8);
pub const ARGB8888_UNPACK: u32 = XRGB8888_UNPACK;

// DRM_MODE_BLEND_PREMULTI: FG uses constant alpha; BG uses FG pixel alpha and
// its inverse. The global FG alpha is opaque, BG constant alpha is zero.
pub const PREMULTIPLIED_BLEND_OPERATION: u32 = (2 << 8) | (1 << 10);
pub const PREMULTIPLIED_CONSTANT_ALPHA: u32 = 0x00ff_0000;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PipeState {
    pub address: u32,
    pub stride: u32,
    pub source_size: u32,
    pub source_xy: u32,
    pub output_size: u32,
    pub output_xy: u32,
    pub operation_mode: u32,
    pub ubwc_control: u32,
    pub multirect_mode: u32,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CompositorState {
    pub dma0: PipeState,
    pub clock_control0: u32,
    pub clock_control1: u32,
    pub ctl_flush: u32,
    pub ctl_layer0: u32,
    pub ctl_layer0_ext: u32,
    pub ctl_layer_active: u32,
    pub ctl_fetch_pipe_active: u32,
    pub ctl_pipe_active: u32,
    pub layer_output_size: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GuardError {
    FlushPending(u32),
    UnexpectedClockControl0(u32),
    UnexpectedClockControl1(u32),
    Dma0NotInactive,
    Dma0Multirect(u32),
    UnexpectedLayer(u32),
    UnexpectedLayerExtension(u32),
    UnexpectedLayerActive(u32),
    UnexpectedFetchActive(u32),
    UnexpectedPipeActive(u32),
    UnexpectedMixerSize(u32),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RectangleError {
    Empty,
    OutOfBounds,
    Stride,
    Allocation,
    Address,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rectangle {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct OverlayPlan {
    pub address: u32,
    pub stride: u32,
    pub source_size: u32,
    pub source_xy: u32,
    pub output_size: u32,
    pub output_xy: u32,
    pub format: u32,
    pub unpack: u32,
    pub operation_mode: u32,
    pub ctl_layer0: u32,
    pub blend_operation: u32,
    pub constant_alpha: u32,
    pub flush_mask: u32,
}

pub const fn pack_size(width: u16, height: u16) -> u32 {
    ((height as u32) << 16) | width as u32
}

pub const fn pack_xy(x: u16, y: u16) -> u32 {
    ((y as u32) << 16) | x as u32
}

pub const fn validate_abl_compositor(state: &CompositorState) -> Result<(), GuardError> {
    if state.ctl_flush != 0 {
        return Err(GuardError::FlushPending(state.ctl_flush));
    }
    if state.clock_control0 != EXPECTED_CLOCK_CONTROL0 {
        return Err(GuardError::UnexpectedClockControl0(state.clock_control0));
    }
    if state.clock_control1 != EXPECTED_CLOCK_CONTROL1 {
        return Err(GuardError::UnexpectedClockControl1(state.clock_control1));
    }
    if state.dma0.address != 0
        || state.dma0.stride != 0
        || state.dma0.source_size != 0
        || state.dma0.source_xy != 0
        || state.dma0.output_size != 0
        || state.dma0.output_xy != 0
        || state.dma0.operation_mode != LINEAR_OPMODE
        || state.dma0.ubwc_control != EXPECTED_DMA0_UBWC_CONTROL
    {
        return Err(GuardError::Dma0NotInactive);
    }
    if state.dma0.multirect_mode != 0 {
        return Err(GuardError::Dma0Multirect(state.dma0.multirect_mode));
    }
    if state.ctl_layer0 != EXPECTED_ABL_LAYER {
        return Err(GuardError::UnexpectedLayer(state.ctl_layer0));
    }
    if state.ctl_layer0_ext != 0 {
        return Err(GuardError::UnexpectedLayerExtension(state.ctl_layer0_ext));
    }
    // DPU 6.10 uses CTL_LAYER and LM blend stages. The newer active-LM,
    // active-fetch and active-pipe programming ops are absent; keep all three
    // registers read-only and require their measured zero values.
    if state.ctl_layer_active != 0 {
        return Err(GuardError::UnexpectedLayerActive(state.ctl_layer_active));
    }
    if state.ctl_fetch_pipe_active != 0 {
        return Err(GuardError::UnexpectedFetchActive(
            state.ctl_fetch_pipe_active,
        ));
    }
    if state.ctl_pipe_active != 0 {
        return Err(GuardError::UnexpectedPipeActive(state.ctl_pipe_active));
    }
    if state.layer_output_size != pack_size(PANEL_WIDTH, PANEL_HEIGHT) {
        return Err(GuardError::UnexpectedMixerSize(state.layer_output_size));
    }
    Ok(())
}

pub const fn plan_overlay(
    state: &CompositorState,
    rectangle: Rectangle,
    address: u32,
    allocation_bytes: usize,
) -> Result<OverlayPlan, RectangleError> {
    plan_rectangle(
        state,
        rectangle,
        address,
        allocation_bytes,
        OVERLAY_STRIDE,
        XRGB8888_FORMAT,
        XRGB8888_UNPACK,
        OPAQUE_BLEND_OPERATION,
    )
}

/// Decode and bounds-check the packed top-left position supplied by EL0.
pub const fn cursor_rectangle(packed_xy: u64) -> Result<Rectangle, RectangleError> {
    if packed_xy >> 32 != 0 {
        return Err(RectangleError::OutOfBounds);
    }
    let x = (packed_xy & 0xffff) as u16;
    let y = ((packed_xy >> 16) & 0xffff) as u16;
    let rectangle = Rectangle {
        x,
        y,
        width: CURSOR_WIDTH,
        height: CURSOR_HEIGHT,
    };
    if x > PANEL_WIDTH - CURSOR_WIDTH || y > PANEL_HEIGHT - CURSOR_HEIGHT {
        return Err(RectangleError::OutOfBounds);
    }
    Ok(rectangle)
}

pub const fn plan_cursor(
    state: &CompositorState,
    rectangle: Rectangle,
    address: u32,
) -> Result<OverlayPlan, RectangleError> {
    if rectangle.width != CURSOR_WIDTH || rectangle.height != CURSOR_HEIGHT {
        return Err(RectangleError::OutOfBounds);
    }
    plan_rectangle(
        state,
        rectangle,
        address,
        CURSOR_ALLOCATION_BYTES,
        CURSOR_STRIDE,
        ARGB8888_FORMAT,
        ARGB8888_UNPACK,
        PREMULTIPLIED_BLEND_OPERATION,
    )
}

/// A panel-sized premultiplied ARGB layer for hardware-composed dynamic UI.
/// Only fixed kernel-owned allocations reach this planner; EL0 never supplies
/// its physical address or allocation size.
pub const fn plan_fullscreen(
    state: &CompositorState,
    address: u32,
) -> Result<OverlayPlan, RectangleError> {
    plan_rectangle(
        state,
        Rectangle {
            x: 0,
            y: 0,
            width: PANEL_WIDTH,
            height: PANEL_HEIGHT,
        },
        address,
        FULLSCREEN_ALLOCATION_BYTES,
        FULLSCREEN_STRIDE,
        ARGB8888_FORMAT,
        ARGB8888_UNPACK,
        PREMULTIPLIED_BLEND_OPERATION,
    )
}

const fn plan_rectangle(
    state: &CompositorState,
    rectangle: Rectangle,
    address: u32,
    allocation_bytes: usize,
    stride: u32,
    format: u32,
    unpack: u32,
    blend_operation: u32,
) -> Result<OverlayPlan, RectangleError> {
    if rectangle.width == 0 || rectangle.height == 0 {
        return Err(RectangleError::Empty);
    }
    if rectangle.x > PANEL_WIDTH
        || rectangle.y > PANEL_HEIGHT
        || rectangle.width > PANEL_WIDTH - rectangle.x
        || rectangle.height > PANEL_HEIGHT - rectangle.y
    {
        return Err(RectangleError::OutOfBounds);
    }
    if stride < rectangle.width as u32 * 4 || stride & 63 != 0 {
        return Err(RectangleError::Stride);
    }
    let needed = stride as usize * rectangle.height as usize;
    if needed > allocation_bytes || allocation_bytes > MAX_ALLOCATION_BYTES {
        return Err(RectangleError::Allocation);
    }
    let allocation_start = address as u64;
    let allocation_end = allocation_start + allocation_bytes as u64;
    let abl_end = ABL_FRAMEBUFFER_BASE + ABL_FRAMEBUFFER_BYTES;
    if address == 0
        || address & 0xfff != 0
        || allocation_end > u32::MAX as u64 + 1
        || (allocation_start < abl_end && ABL_FRAMEBUFFER_BASE < allocation_end)
    {
        return Err(RectangleError::Address);
    }
    // The caller must validate_abl_compositor immediately before the first use.
    Ok(OverlayPlan {
        address,
        stride,
        source_size: pack_size(rectangle.width, rectangle.height),
        source_xy: 0,
        output_size: pack_size(rectangle.width, rectangle.height),
        output_xy: pack_xy(rectangle.x, rectangle.y),
        format,
        unpack,
        operation_mode: LINEAR_OPMODE,
        ctl_layer0: state.ctl_layer0 | DMA0_STAGE1,
        blend_operation,
        constant_alpha: PREMULTIPLIED_CONSTANT_ALPHA,
        flush_mask: FLUSH_DMA0_LM0_CTL,
    })
}

/// Full-screen transparency/geometry diagnostic. Most of the surface is clear,
/// leaving the VIG0 console visible. A white panel-edge border proves geometry;
/// the central bands distinguish opaque, premultiplied 50% and transparent ARGB.
pub const fn fullscreen_test_pixel(x: usize, y: usize) -> u32 {
    if x >= PANEL_WIDTH as usize || y >= PANEL_HEIGHT as usize {
        return 0;
    }
    if x < 16 || y < 16 || x + 16 >= PANEL_WIDTH as usize || y + 16 >= PANEL_HEIGHT as usize {
        return 0xffff_ffff;
    }
    if y >= 1000 && y < 1400 {
        if x < 360 {
            return 0xffff_4040;
        }
        if x < 720 {
            // 50% alpha with each 0x40d070 channel premultiplied independently.
            return 0x8020_6838;
        }
    }
    0
}

/// Opaque high-contrast test tile. Its four corners and central quadrants make
/// clipping, channel order and source/destination geometry visible at once.
pub const fn test_pixel(x: usize, y: usize) -> u32 {
    if x >= OVERLAY_WIDTH as usize || y >= OVERLAY_HEIGHT as usize {
        return 0;
    }
    if x < 16 || y < 16 || x + 16 >= OVERLAY_WIDTH as usize || y + 16 >= OVERLAY_HEIGHT as usize {
        return 0xffff_ffff;
    }
    match (
        (x * 2 / OVERLAY_WIDTH as usize),
        (y * 2 / OVERLAY_HEIGHT as usize),
    ) {
        (0, 0) => 0xffff_4040,
        (1, 0) => 0xff40_d070,
        (0, 1) => 0xff40_c0ff,
        _ => 0xffb0_60ff,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn valid_state() -> CompositorState {
        CompositorState {
            dma0: PipeState {
                operation_mode: LINEAR_OPMODE,
                ..PipeState {
                    address: 0,
                    stride: 0,
                    source_size: 0,
                    source_xy: 0,
                    output_size: 0,
                    output_xy: 0,
                    operation_mode: 0,
                    ubwc_control: EXPECTED_DMA0_UBWC_CONTROL,
                    multirect_mode: 0,
                }
            },
            clock_control0: EXPECTED_CLOCK_CONTROL0,
            clock_control1: EXPECTED_CLOCK_CONTROL1,
            ctl_flush: 0,
            ctl_layer0: EXPECTED_ABL_LAYER,
            ctl_layer0_ext: 0,
            ctl_layer_active: 0,
            ctl_fetch_pipe_active: 0,
            ctl_pipe_active: 0,
            layer_output_size: pack_size(PANEL_WIDTH, PANEL_HEIGHT),
        }
    }

    const RECTANGLE: Rectangle = Rectangle {
        x: OVERLAY_X,
        y: OVERLAY_Y,
        width: OVERLAY_WIDTH,
        height: OVERLAY_HEIGHT,
    };

    #[test]
    fn derives_reference_xrgb_and_blend_constants() {
        assert_eq!(XRGB8888_FORMAT, 0x0002_36ff);
        assert_eq!(XRGB8888_UNPACK, 0x0302_0100);
        assert_eq!(LINEAR_OPMODE, 0x8000_0000);
        assert_eq!(OPAQUE_BLEND_OPERATION, 0x0000_0100);
        assert_eq!(OPAQUE_CONSTANT_ALPHA, 0x00ff_0000);
    }

    #[test]
    fn derives_only_the_expected_ctl_and_flush_changes() {
        let plan = plan_overlay(&valid_state(), RECTANGLE, 0x7100_0000, ALLOCATION_BYTES).unwrap();
        assert_eq!(EXPECTED_ABL_LAYER, 0x0100_0002);
        assert_eq!(plan.ctl_layer0, 0x010c_0002);
        assert_eq!(plan.flush_mask, 0x0002_0840);
        assert_eq!(plan.source_size, pack_size(320, 320));
        assert_eq!(plan.output_size, plan.source_size);
        assert_eq!(plan.source_xy, 0);
        assert_eq!(plan.output_xy, pack_xy(380, 1040));
        assert_eq!(plan.stride, 1280);
        assert_eq!(plan.stride & 63, 0);
    }

    #[test]
    fn rejects_busy_or_unexpected_clock_state() {
        let busy = CompositorState {
            ctl_flush: 1 << 11,
            ..valid_state()
        };
        assert_eq!(
            validate_abl_compositor(&busy),
            Err(GuardError::FlushPending(1 << 11))
        );
        for forced in [CLOCK_VIG0, CLOCK_DMA0] {
            let changed = CompositorState {
                clock_control0: EXPECTED_CLOCK_CONTROL0 | forced,
                ..valid_state()
            };
            assert_eq!(
                validate_abl_compositor(&changed),
                Err(GuardError::UnexpectedClockControl0(
                    EXPECTED_CLOCK_CONTROL0 | forced
                ))
            );
        }
        let changed = CompositorState {
            clock_control1: 0,
            ..valid_state()
        };
        assert_eq!(
            validate_abl_compositor(&changed),
            Err(GuardError::UnexpectedClockControl1(0))
        );
    }

    #[test]
    fn rejects_an_active_or_compressed_dma0() {
        let active = CompositorState {
            dma0: PipeState {
                address: 0x7100_0000,
                ..valid_state().dma0
            },
            ..valid_state()
        };
        assert_eq!(
            validate_abl_compositor(&active),
            Err(GuardError::Dma0NotInactive)
        );
        let compressed = CompositorState {
            dma0: PipeState {
                operation_mode: 1,
                ..valid_state().dma0
            },
            ..valid_state()
        };
        assert_eq!(
            validate_abl_compositor(&compressed),
            Err(GuardError::Dma0NotInactive)
        );
        let unexpected_ubwc = CompositorState {
            dma0: PipeState {
                ubwc_control: 0,
                ..valid_state().dma0
            },
            ..valid_state()
        };
        assert_eq!(
            validate_abl_compositor(&unexpected_ubwc),
            Err(GuardError::Dma0NotInactive)
        );
    }

    #[test]
    fn rejects_dma0_multirect_state() {
        for mode in [1, 2, 3, 4, 7] {
            let state = CompositorState {
                dma0: PipeState {
                    multirect_mode: mode,
                    ..valid_state().dma0
                },
                ..valid_state()
            };
            assert_eq!(
                validate_abl_compositor(&state),
                Err(GuardError::Dma0Multirect(mode))
            );
        }
    }

    #[test]
    fn rejects_unexpected_mixer_and_ctl_routing() {
        let layer = CompositorState {
            ctl_layer0: 0,
            ..valid_state()
        };
        assert_eq!(
            validate_abl_compositor(&layer),
            Err(GuardError::UnexpectedLayer(0))
        );
        let active = CompositorState {
            ctl_layer_active: 1,
            ..valid_state()
        };
        assert_eq!(
            validate_abl_compositor(&active),
            Err(GuardError::UnexpectedLayerActive(1))
        );
        let fetch = CompositorState {
            ctl_fetch_pipe_active: 1,
            ..valid_state()
        };
        assert_eq!(
            validate_abl_compositor(&fetch),
            Err(GuardError::UnexpectedFetchActive(1))
        );
        let pipes = CompositorState {
            ctl_pipe_active: 1,
            ..valid_state()
        };
        assert_eq!(
            validate_abl_compositor(&pipes),
            Err(GuardError::UnexpectedPipeActive(1))
        );
        let size = CompositorState {
            layer_output_size: 0,
            ..valid_state()
        };
        assert_eq!(
            validate_abl_compositor(&size),
            Err(GuardError::UnexpectedMixerSize(0))
        );
    }

    #[test]
    fn bounds_rectangles_to_the_panel() {
        for rectangle in [
            Rectangle {
                width: 0,
                ..RECTANGLE
            },
            Rectangle {
                height: 0,
                ..RECTANGLE
            },
            Rectangle {
                x: 1080,
                width: 1,
                ..RECTANGLE
            },
            Rectangle {
                x: 1079,
                width: 2,
                ..RECTANGLE
            },
            Rectangle {
                y: 2399,
                height: 2,
                ..RECTANGLE
            },
        ] {
            assert!(
                plan_overlay(&valid_state(), rectangle, 0x7100_0000, ALLOCATION_BYTES).is_err()
            );
        }
        let corner = Rectangle {
            x: 760,
            y: 2080,
            width: 320,
            height: 320,
        };
        assert!(plan_overlay(&valid_state(), corner, 0x7100_0000, ALLOCATION_BYTES).is_ok());
    }

    #[test]
    fn rejects_unaligned_addresses_and_short_allocations() {
        assert_eq!(OVERLAY_BYTES, 409_600);
        assert_eq!(ALLOCATION_BYTES, 524_288);
        assert!(OVERLAY_BYTES <= ALLOCATION_BYTES);
        for address in [0, 0x7100_0001] {
            assert_eq!(
                plan_overlay(&valid_state(), RECTANGLE, address, ALLOCATION_BYTES),
                Err(RectangleError::Address)
            );
        }
        assert_eq!(
            plan_overlay(&valid_state(), RECTANGLE, 0x7100_0000, OVERLAY_BYTES - 1),
            Err(RectangleError::Allocation)
        );
    }

    #[test]
    fn rejects_every_partial_abl_framebuffer_overlap() {
        let abl_start = ABL_FRAMEBUFFER_BASE as u32;
        let abl_end = (ABL_FRAMEBUFFER_BASE + ABL_FRAMEBUFFER_BYTES) as u32;
        let abl_last_page = abl_end & !0xfff;
        let abl_end_page = (abl_end + 0xfff) & !0xfff;
        assert_eq!(ABL_FRAMEBUFFER_BYTES, 10_368_000);
        for address in [
            abl_start - ALLOCATION_BYTES as u32 + 0x1000,
            abl_start - 0x1000,
            abl_start,
            abl_start + 0x1000,
            abl_last_page - ALLOCATION_BYTES as u32 + 0x1000,
            abl_last_page,
        ] {
            assert_eq!(
                plan_overlay(&valid_state(), RECTANGLE, address, ALLOCATION_BYTES),
                Err(RectangleError::Address)
            );
        }
        assert!(
            plan_overlay(
                &valid_state(),
                RECTANGLE,
                abl_start - ALLOCATION_BYTES as u32,
                ALLOCATION_BYTES
            )
            .is_ok()
        );
        assert_eq!(abl_end & 0xfff, 0x400);
        assert!(plan_overlay(&valid_state(), RECTANGLE, abl_end_page, ALLOCATION_BYTES).is_ok());
    }

    #[test]
    fn rejects_address_space_overflow() {
        for address in [
            u32::MAX & !0xfff,
            u32::MAX - ALLOCATION_BYTES as u32 + 0x1001,
        ] {
            assert_eq!(
                plan_overlay(&valid_state(), RECTANGLE, address, ALLOCATION_BYTES),
                Err(RectangleError::Address)
            );
        }
        assert!(
            plan_overlay(
                &valid_state(),
                RECTANGLE,
                u32::MAX - ALLOCATION_BYTES as u32 + 1,
                ALLOCATION_BYTES
            )
            .is_ok()
        );
    }

    #[test]
    fn derives_argb_premultiplied_cursor_constants() {
        assert_eq!(ARGB8888_FORMAT, 0x0002_37ff);
        assert_eq!(ARGB8888_UNPACK, 0x0302_0100);
        assert_eq!(PREMULTIPLIED_BLEND_OPERATION, 0x0000_0600);
        assert_eq!(PREMULTIPLIED_CONSTANT_ALPHA, 0x00ff_0000);
        assert_eq!(CURSOR_BYTES, 16_384);
        assert_eq!(CURSOR_BYTES, CURSOR_ALLOCATION_BYTES);
    }

    #[test]
    fn cursor_plan_uses_argb_stage_one_and_packed_geometry() {
        let rectangle = cursor_rectangle((1040u64 << 16) | 1008).unwrap();
        let plan = plan_cursor(&valid_state(), rectangle, 0x7100_0000).unwrap();
        assert_eq!(plan.format, ARGB8888_FORMAT);
        assert_eq!(plan.blend_operation, PREMULTIPLIED_BLEND_OPERATION);
        assert_eq!(plan.ctl_layer0, 0x010c_0002);
        assert_eq!(plan.flush_mask, 0x0002_0840);
        assert_eq!(plan.stride, 256);
        assert_eq!(plan.source_size, pack_size(64, 64));
        assert_eq!(plan.output_xy, pack_xy(1008, 1040));
    }

    #[test]
    fn cursor_positions_are_bounded_without_wrapping() {
        assert_eq!(cursor_rectangle(0).unwrap().x, 0);
        let bottom_right = cursor_rectangle((2336u64 << 16) | 1016).unwrap();
        assert_eq!((bottom_right.x, bottom_right.y), (1016, 2336));
        for packed in [1017, 2337u64 << 16, 1u64 << 32, u64::MAX] {
            assert_eq!(cursor_rectangle(packed), Err(RectangleError::OutOfBounds));
        }
        assert!(plan_cursor(&valid_state(), bottom_right, 0x5c00_0000).is_err());
    }

    #[test]
    fn fullscreen_plan_uses_panel_geometry_and_bounded_allocation() {
        assert_eq!(FULLSCREEN_BYTES, 10_444_800);
        assert_eq!(FULLSCREEN_ALLOCATION_BYTES, 16 * 1024 * 1024);
        let plan = plan_fullscreen(&valid_state(), 0x7100_0000).unwrap();
        assert_eq!(plan.source_size, pack_size(1080, 2400));
        assert_eq!(plan.output_size, plan.source_size);
        assert_eq!(plan.output_xy, 0);
        assert_eq!(plan.stride, 4352);
        assert_eq!(plan.format, ARGB8888_FORMAT);
        assert_eq!(plan.blend_operation, PREMULTIPLIED_BLEND_OPERATION);
        assert!(plan_fullscreen(&valid_state(), 0x5b00_1000).is_err());
        assert!(plan_fullscreen(&valid_state(), 0x7100_0001).is_err());
    }

    #[test]
    fn fullscreen_user_aliases_cannot_replace_identity_mapped_devices() {
        const IDENTITY_MAP_END: u64 = 0x1_0000_0000;
        const MAPPED_BYTES: u64 = 0x00f0_0000;
        assert_eq!(USER_CURSOR_BASE, 0x0400_0000);
        for base in [USER_COMPOSITOR_BASE, USER_COMPOSITOR_FLIP_BASE] {
            assert_eq!(base & 0xfff, 0);
            assert!(base >= IDENTITY_MAP_END);
            assert!(base.checked_add(MAPPED_BYTES).is_some());
        }
        assert!(
            USER_COMPOSITOR_BASE + MAPPED_BYTES <= USER_COMPOSITOR_FLIP_BASE
                || USER_COMPOSITOR_FLIP_BASE + MAPPED_BYTES <= USER_COMPOSITOR_BASE
        );
        // Regression fixture: the old first surface covered both live devices.
        assert!(0x0478_4000 >= 0x0400_0000 && 0x0478_4000 < 0x04f0_0000);
        assert!(0x04a8_8000 >= 0x0400_0000 && 0x04a8_8000 < 0x04f0_0000);
    }

    #[test]
    fn fullscreen_pattern_exercises_opaque_half_alpha_and_clear_pixels() {
        assert_eq!(fullscreen_test_pixel(0, 0), 0xffff_ffff);
        assert_eq!(fullscreen_test_pixel(1079, 2399), 0xffff_ffff);
        assert_eq!(fullscreen_test_pixel(100, 1100), 0xffff_4040);
        assert_eq!(fullscreen_test_pixel(500, 1100), 0x8020_6838);
        assert_eq!(fullscreen_test_pixel(800, 1100), 0);
        assert_eq!(fullscreen_test_pixel(500, 900), 0);
        assert_eq!(fullscreen_test_pixel(1080, 0), 0);
    }

    #[test]
    fn pattern_is_opaque_and_distinguishes_channels_and_corners() {
        assert_eq!(test_pixel(0, 0), 0xffff_ffff);
        assert_eq!(test_pixel(319, 319), 0xffff_ffff);
        assert_eq!(test_pixel(80, 80), 0xffff_4040);
        assert_eq!(test_pixel(240, 80), 0xff40_d070);
        assert_eq!(test_pixel(80, 240), 0xff40_c0ff);
        assert_eq!(test_pixel(240, 240), 0xffb0_60ff);
        assert_eq!(test_pixel(320, 0), 0);
        for y in [0, 80, 240, 319] {
            for x in [0, 80, 240, 319] {
                assert_eq!(test_pixel(x, y) >> 24, 0xff);
            }
        }
    }
}
