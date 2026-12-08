//! Double-buffered, panel-sized DMA0 ARGB layer above the VIG0 shell base.
//!
//! VIG0 retains the relatively static shell while DMA0 composites contacts and
//! trails. EL0 can present only the two fixed aliases installed by process::start;
//! physical addresses, geometry and blending never cross the syscall boundary.
//! VIG0 and DMA0 commits remain separate, non-atomic and not proven tear-free.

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
    Plane(overlay_plan::RectangleError),
    OutOfMemory,
}

#[derive(Clone, Copy)]
struct State {
    ready: bool,
    active: bool,
    context_address: u64,
    heap_addresses: [u32; 2],
    front_alias: u64,
    template: overlay_plan::OverlayPlan,
    baseline: overlay_plan::OverlayPlan,
    presents: u64,
}

static STATE: Mutex<State> = Mutex::new(State {
    ready: false,
    active: false,
    context_address: 0,
    heap_addresses: [0; 2],
    front_alias: 0,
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

fn release_allocations(allocations: &[u64; 2]) {
    for &allocation in allocations {
        if allocation != 0 {
            heap::free_pages(allocation, overlay_plan::FULLSCREEN_ALLOCATION_ORDER);
        }
    }
}

/// Reserve two surfaces and capture ABL state without any display register write.
pub fn initialize() -> Result<[u32; 2], StartError> {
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

    let mut allocations = [0u64; 2];
    let mut heap_addresses = [0u32; 2];
    for index in 0..2 {
        let Some(allocation) = heap::alloc_pages(overlay_plan::FULLSCREEN_ALLOCATION_ORDER) else {
            release_allocations(&allocations);
            return Err(StartError::OutOfMemory);
        };
        allocations[index] = allocation;
        let Ok(address) = u32::try_from(allocation) else {
            release_allocations(&allocations);
            return Err(StartError::Plane(overlay_plan::RectangleError::Address));
        };
        if let Err(error) = overlay_plan::plan_fullscreen(&describe_compositor(&dpu), address) {
            release_allocations(&allocations);
            return Err(StartError::Plane(error));
        }
        heap_addresses[index] = address;
    }

    let template =
        match overlay_plan::plan_fullscreen(&describe_compositor(&dpu), heap_addresses[0]) {
            Ok(plan) => plan,
            Err(error) => {
                release_allocations(&allocations);
                return Err(StartError::Plane(error));
            }
        };
    let mut state = STATE.lock();
    state.heap_addresses = heap_addresses;
    state.context_address = stream.context_address;
    state.template = template;
    state.baseline = restoration_plan(&dpu);
    state.active = false;
    state.front_alias = 0;
    state.presents = 0;
    state.ready = true;
    Ok(heap_addresses)
}

pub fn user_buffers() -> Option<[u32; 2]> {
    let state = STATE.lock();
    state.ready.then_some(state.heap_addresses)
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
    let end = address as u64 + overlay_plan::FULLSCREEN_BYTES as u64;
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
        write32(dma0 + dpu::regs::SSPP_OUT_SIZE, plan.source_size);
        write32(dma0 + dpu::regs::SSPP_OUT_XY, 0);
        write32(dma0 + dpu::regs::SSPP_SRC_YSTRIDE0, plan.stride);
        write32(dma0 + dpu::regs::SSPP_SRC_FORMAT, plan.format);
        write32(dma0 + dpu::regs::SSPP_SRC_UNPACK_PATTERN, plan.unpack);
        write32(dma0 + dpu::regs::SSPP_SRC_OP_MODE, plan.operation_mode);
        write32(lm0 + dpu::regs::LM_BLEND1_OP, plan.blend_operation);
        write32(lm0 + dpu::regs::LM_BLEND1_CONST_ALPHA, plan.constant_alpha);
        // DPU 6.10 uses setup_blendstage, not newer active-pipe registers.
        write32(ctl0 + dpu::regs::CTL_LAYER0, plan.ctl_layer0);
    }
    write32(dma0 + dpu::regs::SSPP_SRC0_ADDR, plan.address);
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
    state.front_alias = 0;
    // Bounded best effort only: no reset, clocks, SMMU or CTL_START writes.
    let _ = commit(&state.baseline, true, true);
}

/// Flip DMA0 to one fixed off-screen alias, or restore ABL's inactive DMA0 state.
pub fn present(alias: u64) -> Result<(), i64> {
    let mut state = STATE.lock();
    if !state.ready {
        return Err(-19); // ENODEV
    }
    if alias == 0 {
        if !state.active {
            return Ok(());
        }
        let restored = commit(&state.baseline, true, true) && !display_fault(state.context_address);
        if restored {
            state.active = false;
            state.front_alias = 0;
            return Ok(());
        }
        disable_and_restore(&mut state);
        return Err(-5); // EIO
    }
    let index = match alias {
        overlay_plan::USER_COMPOSITOR_BASE => 0,
        overlay_plan::USER_COMPOSITOR_FLIP_BASE => 1,
        _ => return Err(-14), // EFAULT
    };
    if state.active && state.front_alias == alias {
        return Err(-16); // EBUSY: the displayed surface must not be rewritten.
    }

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
            state.ready = false;
            return Err(-5);
        }
    }
    let mut plan = state.template;
    plan.address = state.heap_addresses[index];
    clean_to_poc(plan.address);
    let full = !state.active;
    let committed = commit(&plan, full, false) && !display_fault(state.context_address);
    if committed {
        state.active = true;
        state.front_alias = alias;
        state.presents = state.presents.saturating_add(1);
        Ok(())
    } else {
        disable_and_restore(&mut state);
        Err(-5)
    }
}
