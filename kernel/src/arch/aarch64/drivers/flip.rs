//! Experimental VIG0 double buffering for the EL0 graphical shell.
//!
//! CPU rendering still draws every pixel. This driver removes the full-frame
//! copy by mapping an ABL buffer and a guarded heap buffer, then alternating
//! VIG0 between them. Initialization performs no DPU writes; only a complete
//! userspace frame passed to present() can trigger a source write and flush.

use crate::heap;
use spin::Mutex;

use super::super::registers::mmio::{read32, write32};
use super::super::registers::sm6225::DPU_BASE;
use super::super::timer;
use super::{dpu, flip_plan, heap_fb_plan, smmu, smmu_plan};

const FLUSH_TIMEOUT_US: u32 = 20_000;
const RESTORE_IDLE_TIMEOUT_US: u32 = 50_000;
const SMMU_GLOBAL_FAULT: u64 = 0x048;
const CONTEXT_FAULT_STATUS: u64 = 0x58;
const ACTIVE_CONTEXT_FAULTS: u32 = 0xc000_01fe;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StartError {
    Dpu(heap_fb_plan::GuardError),
    Smmu(heap_fb_plan::GuardError),
    Allocation(heap_fb_plan::GuardError),
    OutOfMemory,
}

struct State {
    ready: bool,
    heap_address: u32,
    displayed_address: u32,
    context_address: u64,
    presents: u64,
}

static STATE: Mutex<State> = Mutex::new(State {
    ready: false,
    heap_address: 0,
    displayed_address: flip_plan::ABL_FRAMEBUFFER_ADDRESS,
    context_address: 0,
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

/// Validate the exact physical identity path and reserve one framebuffer. No
/// source address is changed here: the boot console remains visible until EL0
/// has composed and presented a complete frame.
pub fn initialize() -> Result<u32, StartError> {
    let dpu = dpu::probe();
    let smmu = smmu::probe();
    heap_fb_plan::validate_dpu(&describe_dpu(&dpu)).map_err(StartError::Dpu)?;
    heap_fb_plan::validate_smmu(&describe_smmu(&smmu)).map_err(StartError::Smmu)?;
    let stream = smmu
        .matches
        .iter()
        .find(|stream| stream.present && stream.sid == 0x420)
        .ok_or(StartError::Smmu(
            heap_fb_plan::GuardError::DisplayStreamMissing,
        ))?;

    let allocation =
        heap::alloc_pages(heap_fb_plan::HEAP_ALLOCATION_ORDER).ok_or(StartError::OutOfMemory)?;
    let heap_address = match heap_fb_plan::allocation_address(allocation) {
        Ok(address) => address,
        Err(error) => {
            heap::free_pages(allocation, heap_fb_plan::HEAP_ALLOCATION_ORDER);
            return Err(StartError::Allocation(error));
        }
    };

    let mut state = STATE.lock();
    state.heap_address = heap_address;
    state.displayed_address = flip_plan::ABL_FRAMEBUFFER_ADDRESS;
    state.context_address = stream.context_address;
    state.presents = 0;
    state.ready = true;
    Ok(heap_address)
}

/// Physical buffer to map at USER_HEAP_FRAMEBUFFER_BASE before entering EL0.
pub fn user_buffer() -> Option<u32> {
    let state = STATE.lock();
    state.ready.then_some(state.heap_address)
}

/// Address reserved by this driver, including after a runtime flip failure.
/// DMA0 uses it only to recognize the other legitimate VIG0 source, never as an
/// EL0 mapping or as permission to accept arbitrary physical addresses.
#[cfg(any(feature = "dpu_overlay", feature = "dpu_compositor"))]
pub fn managed_buffer() -> Option<u32> {
    let state = STATE.lock();
    (state.heap_address != 0).then_some(state.heap_address)
}

fn clean_range_to_poc(address: u64) {
    let ctr: u64;
    unsafe {
        core::arch::asm!(
            "mrs {}, ctr_el0",
            out(reg) ctr,
            options(nomem, nostack, preserves_flags)
        )
    };
    let line = 4u64 << (ctr & 0xf);
    let start = address & !(line - 1);
    let end = address + heap_fb_plan::FRAMEBUFFER_BYTES as u64;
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

fn wait_for_new_frame(frame_before: u32) -> bool {
    let flush = DPU_BASE + dpu::regs::CTL0 + dpu::regs::CTL_FLUSH;
    let frames = DPU_BASE + dpu::regs::INTF1 + dpu::regs::INTF_FRAME_COUNT;
    let mut waited = 0;
    while waited < FLUSH_TIMEOUT_US {
        if read32(flush) & 1 == 0 && read32(frames) != frame_before {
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

fn write_and_flush(target: u32) -> Result<(), ()> {
    let source = DPU_BASE + dpu::regs::VIG0 + dpu::regs::SSPP_SRC0_ADDR;
    let flush = DPU_BASE + dpu::regs::CTL0 + dpu::regs::CTL_FLUSH;
    let frames = DPU_BASE + dpu::regs::INTF1 + dpu::regs::INTF_FRAME_COUNT;
    if read32(flush) != 0 {
        return Err(());
    }
    let frame_before = read32(frames);
    unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
    write32(source, target);
    unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
    if read32(source) != target || read32(flush) != 0 {
        return Err(());
    }
    unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
    write32(flush, 1); // VIG0 only: never CTL_START, LM, INTF, DSC or DMA0.
    unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
    if wait_for_new_frame(frame_before) {
        Ok(())
    } else {
        Err(())
    }
}

fn restore_after_failure(state: &mut State, previous: u32) {
    // A failed flip can leave either address in the shadow register. Make one
    // bounded restoration attempt, then disable further userspace requests.
    state.ready = false;
    let flush = DPU_BASE + dpu::regs::CTL0 + dpu::regs::CTL_FLUSH;
    let mut waited = 0;
    while read32(flush) != 0 && waited < RESTORE_IDLE_TIMEOUT_US {
        timer::busy_wait_us(50);
        waited += 50;
    }
    if write_and_flush(previous).is_ok() {
        state.displayed_address = previous;
    } else {
        state.displayed_address = 0;
    }
}

/// Present one fully rendered off-screen alias. On success userspace swaps its
/// two pointers; on failure it keeps drawing into the same off-screen buffer.
pub fn present(alias: u64) -> Result<(), i64> {
    let mut state = STATE.lock();
    if !state.ready {
        return Err(-19); // ENODEV
    }
    let target = match flip_plan::target_address(alias, state.heap_address, state.displayed_address)
    {
        Ok(target) => target,
        Err(flip_plan::TargetError::AlreadyDisplayed) => return Err(-22),
        Err(_) => return Err(-14),
    };
    clean_range_to_poc(alias);

    let flush = DPU_BASE + dpu::regs::CTL0 + dpu::regs::CTL_FLUSH;
    if read32(flush) != 0 {
        return Err(-16); // EBUSY: no source write and no pointer swap.
    }

    let previous = state.displayed_address;
    let committed = write_and_flush(target).is_ok() && !display_fault(state.context_address);
    if committed {
        state.displayed_address = target;
        state.presents = state.presents.saturating_add(1);
        Ok(())
    } else {
        restore_after_failure(&mut state, previous);
        Err(-5) // EIO
    }
}
