//! Reversible DMA0-over-VIG0 hardware-composition diagnostic for Topaz.
//!
//! ABL's VIG0 source, clocks, timing, interface, SMMU and CTL_START are never
//! written. The probe adds one bounded linear XRGB DMA0 rectangle at LM0 stage
//! 1, above VIG0 stage 0, then attempts to restore every register it changed.
//! Restoration is bounded and best-effort; the heap allocation is deliberately
//! retained because the diagnostic halts afterwards, even if restoration fails.

use super::super::registers::mmio::{read32, write32};
use super::super::registers::sm6225::DPU_BASE;
use super::super::timer;
use super::{dpu, heap_fb_plan, overlay_plan, smmu};
use crate::heap;

/// Select the same guarded commit path with a panel-sized ARGB source.
pub const FULLSCREEN: bool = cfg!(feature = "overlay_fullscreen");

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StartError {
    Dpu(heap_fb_plan::GuardError),
    Smmu(heap_fb_plan::GuardError),
    Compositor(overlay_plan::GuardError),
    Rectangle(overlay_plan::RectangleError),
    OutOfMemory,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Commit {
    pub idle_wait_ms: u32,
    pub pending_before_write: u32,
    pub plane_readback_valid: bool,
    pub address_readback: u32,
    pub layer_readback: u32,
    pub blend_readback: u32,
    pub alpha_readback: u32,
    pub pending_before_flush: u32,
    pub flush_attempted: bool,
    pub flush_immediate: u32,
    pub flush_after_50ms: u32,
    pub frame_before: u32,
    pub frame_after: u32,
}

impl Commit {
    pub const fn succeeded(&self, expected: &overlay_plan::OverlayPlan) -> bool {
        self.pending_before_write == 0
            && self.plane_readback_valid
            && self.address_readback == expected.address
            && self.layer_readback == expected.ctl_layer0
            && self.blend_readback == expected.blend_operation
            && self.alpha_readback == expected.constant_alpha
            && self.pending_before_flush == 0
            && self.flush_attempted
            && self.flush_after_50ms & expected.flush_mask == 0
            && self.frame_after != self.frame_before
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Report {
    pub heap_address: u32,
    pub apply: Commit,
    pub restore: Commit,
    pub visible_window_ms: u64,
    pub smmu_after: smmu::Snapshot,
    expected_apply: overlay_plan::OverlayPlan,
    expected_restore: overlay_plan::OverlayPlan,
}

impl Report {
    pub const fn applied(&self) -> bool {
        self.apply.succeeded(&self.expected_apply)
    }

    pub const fn restored(&self) -> bool {
        self.restore.succeeded(&self.expected_restore)
    }

    pub fn no_new_display_fault(&self) -> bool {
        if self.smmu_after.global_fault != 0 || self.smmu_after.match_count != 1 {
            return false;
        }
        let mut found = false;
        for stream in self
            .smmu_after
            .matches
            .iter()
            .filter(|stream| stream.present)
        {
            if stream.sid == 0x420 {
                if found || stream.context.fault_status & 0xc000_01fe != 0 {
                    return false;
                }
                found = true;
            }
        }
        found
    }
}

fn describe_dpu(snapshot: &dpu::Snapshot) -> heap_fb_plan::DpuDescription {
    let vig0 = snapshot.vig0.source();
    let dma0 = snapshot.dma0.source();
    heap_fb_plan::DpuDescription {
        address: snapshot.vig0.address,
        stride: snapshot.vig0.stride,
        source_size: snapshot.vig0.source_size,
        output_size: snapshot.vig0.output_size,
        operation_mode: snapshot.vig0.operation_mode,
        flush_pending: snapshot.ctl_flush,
        vig0_matches: vig0.is_exact_abl_framebuffer(),
        dma0_matches: dma0.is_exact_abl_framebuffer(),
    }
}

fn describe_smmu(snapshot: &smmu::Snapshot) -> heap_fb_plan::SmmuDescription {
    heap_fb_plan::SmmuDescription {
        client_power_down: snapshot.client_power_down(),
        global_fault: snapshot.global_fault,
        layout_valid: snapshot.layout.is_ok(),
        match_count: snapshot.match_count,
        streams: core::array::from_fn(|index| {
            let stream = &snapshot.matches[index];
            heap_fb_plan::StreamDescription {
                present: stream.present,
                sid: stream.sid,
                translated: stream.translated(),
                context_error: stream.context_error.is_some(),
                cbar: stream.cbar,
                context_control: stream.context.control,
                fault_status: stream.context.fault_status,
            }
        }),
    }
}

fn describe_compositor(snapshot: &dpu::Snapshot) -> overlay_plan::CompositorState {
    overlay_plan::CompositorState {
        dma0: overlay_plan::PipeState {
            address: snapshot.dma0.address,
            stride: snapshot.dma0.stride,
            source_size: snapshot.dma0.source_size,
            source_xy: snapshot.dma0.source_xy,
            output_size: snapshot.dma0.output_size,
            output_xy: snapshot.dma0.output_xy,
            operation_mode: snapshot.dma0.operation_mode,
            ubwc_control: snapshot.dma0.ubwc_control,
            multirect_mode: snapshot.dma0.multirect_mode,
        },
        clock_control0: snapshot.clock_control0,
        clock_control1: snapshot.clock_control1,
        ctl_flush: snapshot.ctl_flush,
        ctl_layer0: snapshot.ctl_layer0,
        ctl_layer0_ext: snapshot.ctl_layer0_ext,
        ctl_layer_active: snapshot.ctl_layer_active,
        ctl_fetch_pipe_active: snapshot.ctl_fetch_pipe_active,
        ctl_pipe_active: snapshot.ctl_pipe_active,
        layer_output_size: snapshot.layer_output_size,
    }
}

fn restoration_plan(snapshot: &dpu::Snapshot) -> overlay_plan::OverlayPlan {
    overlay_plan::OverlayPlan {
        address: snapshot.dma0.address,
        stride: snapshot.dma0.stride,
        source_size: snapshot.dma0.source_size,
        source_xy: snapshot.dma0.source_xy,
        output_size: snapshot.dma0.output_size,
        output_xy: snapshot.dma0.output_xy,
        format: snapshot.dma0.format,
        unpack: snapshot.dma0.unpack,
        operation_mode: snapshot.dma0.operation_mode,
        ctl_layer0: snapshot.ctl_layer0,
        blend_operation: snapshot.layer_blend1_operation,
        constant_alpha: snapshot.layer_blend1_constant_alpha,
        flush_mask: overlay_plan::FLUSH_DMA0_LM0_CTL,
    }
}

fn clean_to_poc(address: u32, bytes: usize) {
    let ctr: u64;
    unsafe {
        core::arch::asm!(
            "mrs {}, ctr_el0",
            out(reg) ctr,
            options(nomem, nostack, preserves_flags)
        )
    };
    let line = 4usize << (ctr & 0xf);
    let start = address as usize & !(line - 1);
    let end = address as usize + bytes;
    let mut current = start;
    while current < end {
        unsafe {
            core::arch::asm!(
                "dc cvac, {address}",
                address = in(reg) current,
                options(nostack, preserves_flags)
            )
        };
        current += line;
    }
    unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
}

fn fill_pattern(plan: &overlay_plan::OverlayPlan) {
    let pixels = plan.address as *mut u32;
    let stride_pixels = plan.stride as usize / 4;
    let (width, height, bytes) = if FULLSCREEN {
        (
            overlay_plan::PANEL_WIDTH as usize,
            overlay_plan::PANEL_HEIGHT as usize,
            overlay_plan::FULLSCREEN_BYTES,
        )
    } else {
        (
            overlay_plan::OVERLAY_WIDTH as usize,
            overlay_plan::OVERLAY_HEIGHT as usize,
            overlay_plan::OVERLAY_BYTES,
        )
    };
    for y in 0..height {
        for x in 0..width {
            let pixel = if FULLSCREEN {
                overlay_plan::fullscreen_test_pixel(x, y)
            } else {
                overlay_plan::test_pixel(x, y)
            };
            unsafe { core::ptr::write_volatile(pixels.add(y * stride_pixels + x), pixel) };
        }
    }
    clean_to_poc(plan.address, bytes);
}

fn write_registers(plan: &overlay_plan::OverlayPlan) {
    let dma0 = DPU_BASE + dpu::regs::DMA0;
    let lm0 = DPU_BASE + dpu::regs::LM0;
    let ctl0 = DPU_BASE + dpu::regs::CTL0;
    unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
    write32(dma0 + dpu::regs::SSPP_SRC_SIZE, plan.source_size);
    write32(dma0 + dpu::regs::SSPP_SRC_XY, plan.source_xy);
    write32(dma0 + dpu::regs::SSPP_OUT_SIZE, plan.output_size);
    write32(dma0 + dpu::regs::SSPP_OUT_XY, plan.output_xy);
    write32(dma0 + dpu::regs::SSPP_SRC_YSTRIDE0, plan.stride);
    write32(dma0 + dpu::regs::SSPP_SRC_FORMAT, plan.format);
    write32(dma0 + dpu::regs::SSPP_SRC_UNPACK_PATTERN, plan.unpack);
    write32(dma0 + dpu::regs::SSPP_SRC_OP_MODE, plan.operation_mode);
    write32(dma0 + dpu::regs::SSPP_SRC0_ADDR, plan.address);
    write32(lm0 + dpu::regs::LM_BLEND1_OP, plan.blend_operation);
    write32(lm0 + dpu::regs::LM_BLEND1_CONST_ALPHA, plan.constant_alpha);
    // DMA0 routes to stage 1. DPU 6.10 uses setup_blendstage, not the newer
    // active-LM, active-fetch or active-pipe registers; those stay read-only.
    write32(ctl0 + dpu::regs::CTL_LAYER0, plan.ctl_layer0);
    unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
}

fn commit(plan: &overlay_plan::OverlayPlan, wait_for_idle: bool) -> Commit {
    let dma0 = DPU_BASE + dpu::regs::DMA0;
    let lm0 = DPU_BASE + dpu::regs::LM0;
    let ctl0 = DPU_BASE + dpu::regs::CTL0;
    let flush = ctl0 + dpu::regs::CTL_FLUSH;
    let frames = DPU_BASE + dpu::regs::INTF1 + dpu::regs::INTF_FRAME_COUNT;
    let mut report = Commit::default();

    while read32(flush) != 0 && wait_for_idle && report.idle_wait_ms < 1000 {
        timer::busy_wait_ms(50);
        report.idle_wait_ms += 50;
    }
    report.pending_before_write = read32(flush);
    if report.pending_before_write != 0 {
        return report;
    }
    report.frame_before = read32(frames);
    write_registers(plan);
    report.plane_readback_valid = read32(dma0 + dpu::regs::SSPP_SRC_SIZE) == plan.source_size
        && read32(dma0 + dpu::regs::SSPP_SRC_XY) == plan.source_xy
        && read32(dma0 + dpu::regs::SSPP_OUT_SIZE) == plan.output_size
        && read32(dma0 + dpu::regs::SSPP_OUT_XY) == plan.output_xy
        && read32(dma0 + dpu::regs::SSPP_SRC_YSTRIDE0) == plan.stride
        && read32(dma0 + dpu::regs::SSPP_SRC_FORMAT) == plan.format
        && read32(dma0 + dpu::regs::SSPP_SRC_UNPACK_PATTERN) == plan.unpack
        && read32(dma0 + dpu::regs::SSPP_SRC_OP_MODE) == plan.operation_mode;
    report.address_readback = read32(dma0 + dpu::regs::SSPP_SRC0_ADDR);
    report.layer_readback = read32(ctl0 + dpu::regs::CTL_LAYER0);
    report.blend_readback = read32(lm0 + dpu::regs::LM_BLEND1_OP);
    report.alpha_readback = read32(lm0 + dpu::regs::LM_BLEND1_CONST_ALPHA);
    if !report.plane_readback_valid
        || report.address_readback != plan.address
        || report.layer_readback != plan.ctl_layer0
        || report.blend_readback != plan.blend_operation
        || report.alpha_readback != plan.constant_alpha
    {
        return report;
    }

    report.pending_before_flush = read32(flush);
    if report.pending_before_flush != 0 {
        return report;
    }
    unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
    write32(flush, plan.flush_mask);
    report.flush_attempted = true;
    unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
    report.flush_immediate = read32(flush);
    timer::busy_wait_ms(50);
    report.flush_after_50ms = read32(flush);
    report.frame_after = read32(frames);
    report
}

/// Run the guarded five-second experiment. Once register writes begin, this
/// function always makes a bounded restoration attempt and returns a report.
pub fn run(dpu: &dpu::Snapshot, smmu: &smmu::Snapshot) -> Result<Report, StartError> {
    heap_fb_plan::validate_dpu(&describe_dpu(dpu)).map_err(StartError::Dpu)?;
    heap_fb_plan::validate_smmu(&describe_smmu(smmu)).map_err(StartError::Smmu)?;
    overlay_plan::validate_abl_compositor(&describe_compositor(dpu))
        .map_err(StartError::Compositor)?;

    let allocation_order = if FULLSCREEN {
        overlay_plan::FULLSCREEN_ALLOCATION_ORDER
    } else {
        overlay_plan::ALLOCATION_ORDER
    };
    let allocation = heap::alloc_pages(allocation_order).ok_or(StartError::OutOfMemory)?;
    let heap_address = u32::try_from(allocation)
        .map_err(|_| StartError::Rectangle(overlay_plan::RectangleError::Address))?;
    let plan = if FULLSCREEN {
        overlay_plan::plan_fullscreen(&describe_compositor(dpu), heap_address)
    } else {
        overlay_plan::plan_overlay(
            &describe_compositor(dpu),
            overlay_plan::Rectangle {
                x: overlay_plan::OVERLAY_X,
                y: overlay_plan::OVERLAY_Y,
                width: overlay_plan::OVERLAY_WIDTH,
                height: overlay_plan::OVERLAY_HEIGHT,
            },
            heap_address,
            overlay_plan::ALLOCATION_BYTES,
        )
    }
    .map_err(StartError::Rectangle)?;
    fill_pattern(&plan);

    // Recheck the live pipeline immediately before the first write. The newest
    // snapshot, not the earlier console inventory, is the restoration source.
    let before = dpu::probe();
    heap_fb_plan::validate_dpu(&describe_dpu(&before)).map_err(StartError::Dpu)?;
    overlay_plan::validate_abl_compositor(&describe_compositor(&before))
        .map_err(StartError::Compositor)?;
    let expected_restore = restoration_plan(&before);
    let apply = commit(&plan, false);
    let visible_window_ms = if apply.succeeded(&plan) { 5000 } else { 0 };
    if visible_window_ms != 0 {
        timer::busy_wait_ms(visible_window_ms);
    }

    // Unconditional after the first write attempt. No SMMU or CTL_START write,
    // no reset, and no attempt to force recovery if the hardware stays busy.
    let restore = commit(&expected_restore, true);
    let smmu_after = smmu::probe();
    Ok(Report {
        heap_address,
        apply,
        restore,
        visible_window_ms,
        smmu_after,
        expected_apply: plan,
        expected_restore,
    })
}
