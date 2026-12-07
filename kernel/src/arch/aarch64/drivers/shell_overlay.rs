//! Persistent DMA0 touch cursor above the VIG0 shell framebuffer.
//!
//! The CPU still renders the shell and cursor pixels. DMA0 only composites one
//! fixed 64x64 premultiplied ARGB surface at LM0 stage 1. Initialization writes
//! no display registers. EL0 can name only the fixed cursor alias and a bounded
//! top-left position; physical addresses never cross the syscall boundary.

use spin::Mutex;

use super::super::registers::mmio::{read32, write32};
use super::super::registers::sm6225::DPU_BASE;
use super::super::timer;
use super::{dpu, flip, heap_fb_plan, overlay_plan, smmu, smmu_plan};
use crate::heap;

const FLUSH_TIMEOUT_US: u32 = 20_000;
const RESTORE_IDLE_TIMEOUT_US: u32 = 50_000;
const SMMU_GLOBAL_FAULT: u64 = 0x048;
const CONTEXT_FAULT_STATUS: u64 = 0x58;
const ACTIVE_CONTEXT_FAULTS: u32 = 0xc000_01fe;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StartError {
    Dpu(heap_fb_plan::GuardError),
    Smmu(heap_fb_plan::GuardError),
    Compositor(overlay_plan::GuardError),
    Cursor(overlay_plan::RectangleError),
    OutOfMemory,
}

#[derive(Clone, Copy)]
struct State {
    ready: bool,
    active: bool,
    context_address: u64,
    heap_address: u32,
    template: overlay_plan::OverlayPlan,
    baseline: overlay_plan::OverlayPlan,
    presents: u64,
}

static STATE: Mutex<State> = Mutex::new(State {
    ready: false,
    active: false,
    context_address: 0,
    heap_address: 0,
    template: overlay_plan::OverlayPlan {
        address: 0,
        stride: 0,
        source_size: 0,
        source_xy: 0,
        output_size: 0,
        output_xy: 0,
        format: 0,
        unpack: 0,
        operation_mode: 0,
        ctl_layer0: 0,
        blend_operation: 0,
        constant_alpha: 0,
        flush_mask: 0,
    },
    baseline: overlay_plan::OverlayPlan {
        address: 0,
        stride: 0,
        source_size: 0,
        source_xy: 0,
        output_size: 0,
        output_xy: 0,
        format: 0,
        unpack: 0,
        operation_mode: 0,
        ctl_layer0: 0,
        blend_operation: 0,
        constant_alpha: 0,
        flush_mask: 0,
    },
    presents: 0,
});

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

/// Reserve the fixed-size surface and capture the exact ABL DMA0/LM0 state.
/// No display register is written until the first visible cursor request.
pub fn initialize() -> Result<u32, StartError> {
    let dpu = dpu::probe();
    let smmu = smmu::probe();
    heap_fb_plan::validate_dpu(&describe_dpu(&dpu)).map_err(StartError::Dpu)?;
    heap_fb_plan::validate_smmu(&describe_smmu(&smmu)).map_err(StartError::Smmu)?;
    overlay_plan::validate_abl_compositor(&describe_compositor(&dpu))
        .map_err(StartError::Compositor)?;
    let stream = smmu
        .matches
        .iter()
        .find(|stream| stream.present && stream.sid == 0x420)
        .ok_or(StartError::Smmu(
            heap_fb_plan::GuardError::DisplayStreamMissing,
        ))?;

    let allocation = heap::alloc_pages(overlay_plan::CURSOR_ALLOCATION_ORDER)
        .ok_or(StartError::OutOfMemory)?;
    let heap_address = match u32::try_from(allocation) {
        Ok(address) => address,
        Err(_) => {
            heap::free_pages(allocation, overlay_plan::CURSOR_ALLOCATION_ORDER);
            return Err(StartError::Cursor(overlay_plan::RectangleError::Address));
        }
    };
    let template = match overlay_plan::plan_cursor(
        &describe_compositor(&dpu),
        overlay_plan::Rectangle {
            x: 0,
            y: 0,
            width: overlay_plan::CURSOR_WIDTH,
            height: overlay_plan::CURSOR_HEIGHT,
        },
        heap_address,
    ) {
        Ok(plan) => plan,
        Err(error) => {
            heap::free_pages(allocation, overlay_plan::CURSOR_ALLOCATION_ORDER);
            return Err(StartError::Cursor(error));
        }
    };
    unsafe {
        core::ptr::write_bytes(allocation as *mut u8, 0, overlay_plan::CURSOR_BYTES);
    }

    let mut state = STATE.lock();
    state.heap_address = heap_address;
    state.context_address = stream.context_address;
    state.template = template;
    state.baseline = restoration_plan(&dpu);
    state.active = false;
    state.presents = 0;
    state.ready = true;
    Ok(heap_address)
}

pub fn user_buffer() -> Option<u32> {
    let state = STATE.lock();
    state.ready.then_some(state.heap_address)
}

fn clean_to_poc(address: u32) {
    let ctr: u64;
    unsafe {
        core::arch::asm!(
            "mrs {}, ctr_el0",
            out(reg) ctr,
            options(nomem, nostack, preserves_flags)
        )
    };
    let line = 4u64 << (ctr & 0xf);
    let start = address as u64 & !(line - 1);
    let end = address as u64 + overlay_plan::CURSOR_BYTES as u64;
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

fn write_registers(plan: &overlay_plan::OverlayPlan, full: bool) {
    let dma0 = DPU_BASE + dpu::regs::DMA0;
    let lm0 = DPU_BASE + dpu::regs::LM0;
    let ctl0 = DPU_BASE + dpu::regs::CTL0;
    unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
    if full {
        write32(dma0 + dpu::regs::SSPP_SRC_SIZE, plan.source_size);
        write32(dma0 + dpu::regs::SSPP_SRC_XY, plan.source_xy);
        write32(dma0 + dpu::regs::SSPP_OUT_SIZE, plan.output_size);
        write32(dma0 + dpu::regs::SSPP_SRC_YSTRIDE0, plan.stride);
        write32(dma0 + dpu::regs::SSPP_SRC_FORMAT, plan.format);
        write32(dma0 + dpu::regs::SSPP_SRC_UNPACK_PATTERN, plan.unpack);
        write32(dma0 + dpu::regs::SSPP_SRC_OP_MODE, plan.operation_mode);
        write32(dma0 + dpu::regs::SSPP_SRC0_ADDR, plan.address);
        write32(lm0 + dpu::regs::LM_BLEND1_OP, plan.blend_operation);
        write32(lm0 + dpu::regs::LM_BLEND1_CONST_ALPHA, plan.constant_alpha);
        // DPU 6.10 uses setup_blendstage, not newer active-pipe registers.
        write32(ctl0 + dpu::regs::CTL_LAYER0, plan.ctl_layer0);
    }
    write32(dma0 + dpu::regs::SSPP_OUT_XY, plan.output_xy);
    unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
}

fn registers_match(plan: &overlay_plan::OverlayPlan) -> bool {
    let dma0 = DPU_BASE + dpu::regs::DMA0;
    let lm0 = DPU_BASE + dpu::regs::LM0;
    let ctl0 = DPU_BASE + dpu::regs::CTL0;
    read32(dma0 + dpu::regs::SSPP_SRC_SIZE) == plan.source_size
        && read32(dma0 + dpu::regs::SSPP_SRC_XY) == plan.source_xy
        && read32(dma0 + dpu::regs::SSPP_OUT_SIZE) == plan.output_size
        && read32(dma0 + dpu::regs::SSPP_OUT_XY) == plan.output_xy
        && read32(dma0 + dpu::regs::SSPP_SRC_YSTRIDE0) == plan.stride
        && read32(dma0 + dpu::regs::SSPP_SRC_FORMAT) == plan.format
        && read32(dma0 + dpu::regs::SSPP_SRC_UNPACK_PATTERN) == plan.unpack
        && read32(dma0 + dpu::regs::SSPP_SRC_OP_MODE) == plan.operation_mode
        && read32(dma0 + dpu::regs::SSPP_SRC0_ADDR) == plan.address
        && read32(lm0 + dpu::regs::LM_BLEND1_OP) == plan.blend_operation
        && read32(lm0 + dpu::regs::LM_BLEND1_CONST_ALPHA) == plan.constant_alpha
        && read32(ctl0 + dpu::regs::CTL_LAYER0) == plan.ctl_layer0
}

fn commit(plan: &overlay_plan::OverlayPlan, full: bool, wait_for_idle: bool) -> bool {
    let flush = DPU_BASE + dpu::regs::CTL0 + dpu::regs::CTL_FLUSH;
    let frames = DPU_BASE + dpu::regs::INTF1 + dpu::regs::INTF_FRAME_COUNT;
    let mut waited = 0;
    while read32(flush) != 0 {
        if !wait_for_idle || waited >= RESTORE_IDLE_TIMEOUT_US {
            return false;
        }
        timer::busy_wait_us(50);
        waited += 50;
    }
    let frame_before = read32(frames);
    write_registers(plan, full);
    if !registers_match(plan) || read32(flush) != 0 {
        return false;
    }
    unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
    write32(flush, plan.flush_mask);
    unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
    waited = 0;
    while waited < FLUSH_TIMEOUT_US {
        if read32(flush) & plan.flush_mask == 0 && read32(frames) != frame_before {
            return true;
        }
        timer::busy_wait_us(50);
        waited += 50;
    }
    false
}

fn display_fault(context_address: u64) -> bool {
    read32(smmu_plan::APPS_SMMU_BASE + SMMU_GLOBAL_FAULT) != 0
        || read32(context_address + CONTEXT_FAULT_STATUS) & ACTIVE_CONTEXT_FAULTS != 0
}

fn disable_and_restore(state: &mut State) {
    state.ready = false;
    state.active = false;
    // Best-effort and bounded. Never reset the DPU, write clocks/SMMU or CTL_START.
    let _ = commit(&state.baseline, true, true);
}

/// Show, move or hide the DMA0 cursor. A zero alias hides it; the only visible
/// alias accepted is the fixed mapping installed by process::start().
pub fn present(alias: u64, packed_xy: u64) -> Result<(), i64> {
    let mut state = STATE.lock();
    if !state.ready {
        return Err(-19); // ENODEV
    }
    if alias == 0 {
        if !state.active {
            return Ok(());
        }
        let restored = commit(&state.baseline, true, true)
            && !display_fault(state.context_address);
        if restored {
            state.active = false;
            return Ok(());
        }
        disable_and_restore(&mut state);
        return Err(-5); // EIO
    }
    if alias != overlay_plan::USER_CURSOR_BASE {
        return Err(-14); // EFAULT
    }
    let rectangle = match overlay_plan::cursor_rectangle(packed_xy) {
        Ok(rectangle) => rectangle,
        Err(_) => return Err(-22), // EINVAL
    };
    let mut plan = state.template;
    plan.output_xy = overlay_plan::pack_xy(rectangle.x, rectangle.y);

    if !state.active {
        let live = dpu::probe();
        let vig0_valid = heap_fb_plan::validate_flipping_dpu(
            &describe_dpu(&live),
            flip::managed_buffer().unwrap_or(0),
        )
        .is_ok();
        if !vig0_valid
            || overlay_plan::validate_abl_compositor(&describe_compositor(&live)).is_err()
        {
            // Guard failure happens before any cursor register write.
            state.ready = false;
            return Err(-5);
        }
    }
    clean_to_poc(state.heap_address);
    let full = !state.active;
    let committed = commit(&plan, full, false) && !display_fault(state.context_address);
    if committed {
        state.active = true;
        state.presents = state.presents.saturating_add(1);
        Ok(())
    } else {
        disable_and_restore(&mut state);
        Err(-5)
    }
}
