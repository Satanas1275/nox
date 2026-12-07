//! SM6225 DPU 6.10 hardware inventory.
//!
//! ABL has already initialized the panel, DSI link, clocks and display timing
//! when Nox starts. The first step toward hardware composition is therefore to
//! inspect that live pipeline without resetting it. Normal builds and the basic
//! inventory contain no MMIO writes. Stronger diagnostic opt-ins can rewrite
//! only an identical, fully validated source address and then flush just that
//! source pipe. They never change the framebuffer, timing or CTL_START state.

use super::super::registers::mmio::read32;
#[cfg(feature = "dpu_shadow_probe")]
use super::super::registers::mmio::write32;
use super::super::registers::sm6225::{DPU_BASE, DPU_VBIF_BASE, MDSS_BASE};
#[cfg(feature = "dpu_commit_probe")]
use super::super::timer;
use super::dpu_plan;

/// Register offsets for the single-display DPU 6.10 configuration on SM6225.
pub mod regs {
    pub const HW_REV: u64 = 0x000;

    pub const CTL0: u64 = 0x01000;
    pub const CTL_LAYER0: u64 = 0x000;
    pub const CTL_LAYER0_EXT: u64 = 0x040;
    pub const CTL_TOP: u64 = 0x014;
    pub const CTL_FLUSH: u64 = 0x018;
    pub const CTL_START: u64 = 0x01c;
    pub const CTL_INTF_ACTIVE: u64 = 0x0f4;
    pub const CTL_FETCH_PIPE_ACTIVE: u64 = 0x0fc;
    pub const CTL_LAYER_ACTIVE: u64 = 0x130;
    pub const CTL_PIPE_ACTIVE: u64 = 0x12c;
    pub const CTL_INTF_MASTER: u64 = 0x134;

    pub const VIG0: u64 = 0x04000;
    pub const DMA0: u64 = 0x24000;
    pub const SSPP_SRC_SIZE: u64 = 0x000;
    pub const SSPP_SRC_XY: u64 = 0x008;
    pub const SSPP_OUT_SIZE: u64 = 0x00c;
    pub const SSPP_OUT_XY: u64 = 0x010;
    pub const SSPP_SRC0_ADDR: u64 = 0x014;
    pub const SSPP_SRC_YSTRIDE0: u64 = 0x024;
    pub const SSPP_SRC_FORMAT: u64 = 0x030;
    pub const SSPP_SRC_UNPACK_PATTERN: u64 = 0x034;
    pub const SSPP_SRC_OP_MODE: u64 = 0x038;
    pub const SSPP_UBWC_STATIC_CTRL: u64 = 0x044;
    pub const SSPP_FETCH_CONFIG: u64 = 0x048;
    pub const SSPP_MULTIRECT_OPMODE: u64 = 0x170;

    pub const LM0: u64 = 0x44000;
    pub const LM_OP_MODE: u64 = 0x000;
    pub const LM_OUT_SIZE: u64 = 0x004;
    pub const LM_BORDER_COLOR0: u64 = 0x008;
    pub const LM_BORDER_COLOR1: u64 = 0x010;
    pub const LM_BLEND0_OP: u64 = 0x020;
    pub const LM_BLEND0_CONST_ALPHA: u64 = 0x024;
    pub const LM_BLEND1_OP: u64 = 0x038;
    pub const LM_BLEND1_CONST_ALPHA: u64 = 0x03c;

    pub const INTF1: u64 = 0x6a800;
    pub const INTF_TIMING_ENGINE_EN: u64 = 0x000;
    pub const INTF_CONFIG: u64 = 0x004;
    pub const INTF_HSYNC_CTL: u64 = 0x008;
    pub const INTF_VSYNC_PERIOD_F0: u64 = 0x00c;
    pub const INTF_VSYNC_PULSE_WIDTH_F0: u64 = 0x014;
    pub const INTF_ACTIVE_V_START_F0: u64 = 0x02c;
    pub const INTF_ACTIVE_V_END_F0: u64 = 0x034;
    pub const INTF_ACTIVE_HCTL: u64 = 0x040;
    pub const INTF_FRAME_LINE_COUNT_EN: u64 = 0x0a8;
    pub const INTF_FRAME_COUNT: u64 = 0x0ac;
    pub const INTF_LINE_COUNT: u64 = 0x0b0;

    pub const PINGPONG0: u64 = 0x70000;
    pub const PP_TEAR_CHECK_EN: u64 = 0x000;
    pub const PP_SYNC_CONFIG_VSYNC: u64 = 0x004;
    pub const PP_SYNC_CONFIG_HEIGHT: u64 = 0x008;
    pub const PP_VSYNC_INIT_VAL: u64 = 0x010;
    pub const PP_INT_COUNT_VAL: u64 = 0x014;
    pub const PP_OUT_LINE_COUNT: u64 = 0x028;
    pub const PP_LINE_COUNT: u64 = 0x02c;
    pub const PP_DSC_MODE: u64 = 0x0a0;
    pub const PP_AUTOREFRESH_CONFIG: u64 = 0x030;

    pub const MDP_CLK_CTRL0: u64 = 0x2ac;
    pub const MDP_CLK_CTRL1: u64 = 0x2b0;
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PipeSnapshot {
    pub address: u32,
    pub stride: u32,
    pub source_size: u32,
    pub source_xy: u32,
    pub output_size: u32,
    pub output_xy: u32,
    pub format: u32,
    pub unpack: u32,
    pub operation_mode: u32,
    pub ubwc_control: u32,
    pub fetch_config: u32,
    pub multirect_mode: u32,
}

impl PipeSnapshot {
    fn read(base: u64) -> Self {
        Self {
            address: read32(base + regs::SSPP_SRC0_ADDR),
            stride: read32(base + regs::SSPP_SRC_YSTRIDE0),
            source_size: read32(base + regs::SSPP_SRC_SIZE),
            source_xy: read32(base + regs::SSPP_SRC_XY),
            output_size: read32(base + regs::SSPP_OUT_SIZE),
            output_xy: read32(base + regs::SSPP_OUT_XY),
            format: read32(base + regs::SSPP_SRC_FORMAT),
            unpack: read32(base + regs::SSPP_SRC_UNPACK_PATTERN),
            operation_mode: read32(base + regs::SSPP_SRC_OP_MODE),
            ubwc_control: read32(base + regs::SSPP_UBWC_STATIC_CTRL),
            fetch_config: read32(base + regs::SSPP_FETCH_CONFIG),
            multirect_mode: read32(base + regs::SSPP_MULTIRECT_OPMODE),
        }
    }

    pub const fn width(&self) -> u16 {
        (self.output_size & 0xffff) as u16
    }

    pub const fn height(&self) -> u16 {
        (self.output_size >> 16) as u16
    }

    /// True only for a linear pipe. UBWC-compressed buffers cannot be written
    /// as an ordinary CPU framebuffer even when their address looks familiar.
    pub const fn is_linear(&self) -> bool {
        self.operation_mode & 1 == 0
    }

    pub const fn source(&self) -> dpu_plan::Source {
        dpu_plan::Source {
            address: self.address,
            stride: self.stride,
            source_size: self.source_size,
            output_size: self.output_size,
            operation_mode: self.operation_mode,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Snapshot {
    pub mdss_revision: u32,
    pub mdp_revision: u32,
    pub vbif_version: u32,
    pub clock_control0: u32,
    pub clock_control1: u32,
    pub ctl_top: u32,
    pub ctl_start: u32,
    pub ctl_flush: u32,
    pub ctl_layer0: u32,
    pub ctl_layer0_ext: u32,
    pub ctl_layer_active: u32,
    pub ctl_fetch_pipe_active: u32,
    pub ctl_pipe_active: u32,
    pub ctl_interface_active: u32,
    pub ctl_interface_master: u32,
    pub layer_operation_mode: u32,
    pub layer_output_size: u32,
    pub layer_border_color0: u32,
    pub layer_border_color1: u32,
    pub layer_blend0_operation: u32,
    pub layer_blend0_constant_alpha: u32,
    pub layer_blend1_operation: u32,
    pub layer_blend1_constant_alpha: u32,
    pub pingpong_tear_check: u32,
    pub pingpong_sync_config_vsync: u32,
    pub pingpong_dsc_mode: u32,
    pub pingpong_autorefresh: u32,
    pub pingpong_sync_height: u32,
    pub pingpong_vsync_initial: u32,
    pub pingpong_interrupt_count: u32,
    pub pingpong_output_line_count: u32,
    pub pingpong_line_count: u32,
    pub interface_config: u32,
    pub interface_timing_enable: u32,
    pub interface_hsync_control: u32,
    pub interface_vsync_period: u32,
    pub interface_vsync_pulse_width: u32,
    pub interface_active_hctl: u32,
    pub interface_active_vertical_start: u32,
    pub interface_active_vertical_end: u32,
    pub interface_frame_line_count_enable: u32,
    pub interface_frame_count: u32,
    pub interface_line_count: u32,
    pub vig0: PipeSnapshot,
    pub dma0: PipeSnapshot,
}

/// Read the live ABL display state. No pipeline, clock, interrupt or reset
/// register is modified.
pub fn probe() -> Snapshot {
    Snapshot {
        mdss_revision: read32(MDSS_BASE + regs::HW_REV),
        mdp_revision: read32(DPU_BASE + regs::HW_REV),
        vbif_version: read32(DPU_VBIF_BASE + regs::HW_REV),
        clock_control0: read32(DPU_BASE + regs::MDP_CLK_CTRL0),
        clock_control1: read32(DPU_BASE + regs::MDP_CLK_CTRL1),
        ctl_top: read32(DPU_BASE + regs::CTL0 + regs::CTL_TOP),
        ctl_start: read32(DPU_BASE + regs::CTL0 + regs::CTL_START),
        ctl_flush: read32(DPU_BASE + regs::CTL0 + regs::CTL_FLUSH),
        ctl_layer0: read32(DPU_BASE + regs::CTL0 + regs::CTL_LAYER0),
        ctl_layer0_ext: read32(DPU_BASE + regs::CTL0 + regs::CTL_LAYER0_EXT),
        ctl_layer_active: read32(DPU_BASE + regs::CTL0 + regs::CTL_LAYER_ACTIVE),
        ctl_fetch_pipe_active: read32(DPU_BASE + regs::CTL0 + regs::CTL_FETCH_PIPE_ACTIVE),
        ctl_pipe_active: read32(DPU_BASE + regs::CTL0 + regs::CTL_PIPE_ACTIVE),
        ctl_interface_active: read32(DPU_BASE + regs::CTL0 + regs::CTL_INTF_ACTIVE),
        ctl_interface_master: read32(DPU_BASE + regs::CTL0 + regs::CTL_INTF_MASTER),
        layer_operation_mode: read32(DPU_BASE + regs::LM0 + regs::LM_OP_MODE),
        layer_output_size: read32(DPU_BASE + regs::LM0 + regs::LM_OUT_SIZE),
        layer_border_color0: read32(DPU_BASE + regs::LM0 + regs::LM_BORDER_COLOR0),
        layer_border_color1: read32(DPU_BASE + regs::LM0 + regs::LM_BORDER_COLOR1),
        layer_blend0_operation: read32(DPU_BASE + regs::LM0 + regs::LM_BLEND0_OP),
        layer_blend0_constant_alpha: read32(DPU_BASE + regs::LM0 + regs::LM_BLEND0_CONST_ALPHA),
        layer_blend1_operation: read32(DPU_BASE + regs::LM0 + regs::LM_BLEND1_OP),
        layer_blend1_constant_alpha: read32(DPU_BASE + regs::LM0 + regs::LM_BLEND1_CONST_ALPHA),
        pingpong_tear_check: read32(DPU_BASE + regs::PINGPONG0 + regs::PP_TEAR_CHECK_EN),
        pingpong_sync_config_vsync: read32(DPU_BASE + regs::PINGPONG0 + regs::PP_SYNC_CONFIG_VSYNC),
        pingpong_dsc_mode: read32(DPU_BASE + regs::PINGPONG0 + regs::PP_DSC_MODE),
        pingpong_autorefresh: read32(DPU_BASE + regs::PINGPONG0 + regs::PP_AUTOREFRESH_CONFIG),
        pingpong_sync_height: read32(DPU_BASE + regs::PINGPONG0 + regs::PP_SYNC_CONFIG_HEIGHT),
        pingpong_vsync_initial: read32(DPU_BASE + regs::PINGPONG0 + regs::PP_VSYNC_INIT_VAL),
        pingpong_interrupt_count: read32(DPU_BASE + regs::PINGPONG0 + regs::PP_INT_COUNT_VAL),
        pingpong_output_line_count: read32(DPU_BASE + regs::PINGPONG0 + regs::PP_OUT_LINE_COUNT),
        pingpong_line_count: read32(DPU_BASE + regs::PINGPONG0 + regs::PP_LINE_COUNT),
        interface_config: read32(DPU_BASE + regs::INTF1 + regs::INTF_CONFIG),
        interface_timing_enable: read32(DPU_BASE + regs::INTF1 + regs::INTF_TIMING_ENGINE_EN),
        interface_hsync_control: read32(DPU_BASE + regs::INTF1 + regs::INTF_HSYNC_CTL),
        interface_vsync_period: read32(DPU_BASE + regs::INTF1 + regs::INTF_VSYNC_PERIOD_F0),
        interface_vsync_pulse_width: read32(
            DPU_BASE + regs::INTF1 + regs::INTF_VSYNC_PULSE_WIDTH_F0,
        ),
        interface_active_hctl: read32(DPU_BASE + regs::INTF1 + regs::INTF_ACTIVE_HCTL),
        interface_active_vertical_start: read32(
            DPU_BASE + regs::INTF1 + regs::INTF_ACTIVE_V_START_F0,
        ),
        interface_active_vertical_end: read32(DPU_BASE + regs::INTF1 + regs::INTF_ACTIVE_V_END_F0),
        interface_frame_line_count_enable: read32(
            DPU_BASE + regs::INTF1 + regs::INTF_FRAME_LINE_COUNT_EN,
        ),
        interface_frame_count: read32(DPU_BASE + regs::INTF1 + regs::INTF_FRAME_COUNT),
        interface_line_count: read32(DPU_BASE + regs::INTF1 + regs::INTF_LINE_COUNT),
        vig0: PipeSnapshot::read(DPU_BASE + regs::VIG0),
        dma0: PipeSnapshot::read(DPU_BASE + regs::DMA0),
    }
}

/// Rewrite an identical framebuffer address into the selected source pipe.
///
/// This diagnostic never writes CTL, clocks, timing, format, strides or resets.
/// Without a CTL flush the DPU cannot commit a new frame; even on hardware
/// without shadowing, the value written is exactly the value already present.
#[cfg(feature = "dpu_shadow_probe")]
pub fn verify_shadow_address(
    snapshot: &Snapshot,
) -> Result<(dpu_plan::Pipe, u32, u32), dpu_plan::SelectionError> {
    let pipe = dpu_plan::select_framebuffer_pipe(&snapshot.vig0.source(), &snapshot.dma0.source())?;
    let base = match pipe {
        dpu_plan::Pipe::Vig0 => DPU_BASE + regs::VIG0,
        dpu_plan::Pipe::Dma0 => DPU_BASE + regs::DMA0,
    };
    let register = base + regs::SSPP_SRC0_ADDR;
    let before = read32(register);
    write32(register, before);
    let after = read32(register);
    Ok((pipe, before, after))
}

#[cfg(feature = "dpu_commit_probe")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommitError {
    Selection(dpu_plan::SelectionError),
    Validation(dpu_plan::CommitError),
}

#[cfg(feature = "dpu_commit_probe")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CommitReport {
    pub pipe: dpu_plan::Pipe,
    pub address: u32,
    pub flush_mask: u32,
    pub flush_immediate: u32,
    pub flush_after_50ms: u32,
    pub source_after: u32,
}

/// Commit an identical source address through the source pipe's flush bit.
///
/// This is the first diagnostic that can cross a real DPU frame boundary. It
/// does not change the address, geometry, pixel format, mixer, interface,
/// DSC, clocks, timing, reset or CTL_START. A failed shadow readback or any
/// already pending DPU flush prevents the CTL write.
#[cfg(feature = "dpu_commit_probe")]
pub fn commit_identical_frame(snapshot: &Snapshot) -> Result<CommitReport, CommitError> {
    let (pipe, before, after) =
        verify_shadow_address(snapshot).map_err(CommitError::Selection)?;
    let flush_register = DPU_BASE + regs::CTL0 + regs::CTL_FLUSH;
    let pending = read32(flush_register);
    let flush_mask = dpu_plan::validate_source_commit(pipe, before, after, pending)
        .map_err(CommitError::Validation)?;

    unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
    write32(flush_register, flush_mask);
    unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
    let flush_immediate = read32(flush_register);
    timer::busy_wait_ms(50);
    let flush_after_50ms = read32(flush_register);
    let source_after = read32(match pipe {
        dpu_plan::Pipe::Vig0 => DPU_BASE + regs::VIG0,
        dpu_plan::Pipe::Dma0 => DPU_BASE + regs::DMA0,
    } + regs::SSPP_SRC0_ADDR);

    Ok(CommitReport {
        pipe,
        address: after,
        flush_mask,
        flush_immediate,
        flush_after_50ms,
        source_after,
    })
}

/// Retained for the generic driver dispatcher. Initialization is intentionally
/// observational until clocks, SMMU mappings and atomic DPU commits are ready.
pub fn init() {
    let snapshot = probe();
    log::info!(
        "DPU inventory: MDSS={:#x} MDP={:#x} VIG0={:#x} DMA0={:#x}",
        snapshot.mdss_revision,
        snapshot.mdp_revision,
        snapshot.vig0.address,
        snapshot.dma0.address
    );
}
