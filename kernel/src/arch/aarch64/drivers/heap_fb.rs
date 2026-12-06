//! Reversible, opt-in heap framebuffer diagnostic for the physical Topaz DPU.
//!
//! Only VIG0's source address and VIG0's CTL_FLUSH bit are written. The SMMU,
//! pixel format, geometry, mixer, interface, clocks, timing and CTL_START are
//! never modified. The allocation remains reserved after the test: the probe
//! halts immediately afterwards, and retaining it avoids a use-after-DMA if a
//! restoration register check is incomplete or misleading.

use super::super::registers::mmio::{read32, write32};
use super::super::registers::sm6225::DPU_BASE;
use super::super::timer;
use super::{dpu, dpu_plan, heap_fb_plan, smmu};
use crate::heap;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StartError {
    Dpu(heap_fb_plan::GuardError),
    Smmu(heap_fb_plan::GuardError),
    Allocation(heap_fb_plan::GuardError),
    OutOfMemory,
    FlushPending(u32),
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SourceCommit {
    pub idle_wait_ms: u32,
    pub pending_before_write: u32,
    pub address_readback: u32,
    pub pending_before_flush: u32,
    pub flush_attempted: bool,
    pub flush_immediate: u32,
    pub flush_after_50ms: u32,
}

impl SourceCommit {
    pub const fn succeeded(&self, address: u32) -> bool {
        self.pending_before_write == 0
            && self.address_readback == address
            && self.pending_before_flush == 0
            && self.flush_attempted
            && self.flush_after_50ms & dpu_plan::source_flush_mask(dpu_plan::Pipe::Vig0) == 0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Report {
    pub heap_address: u32,
    pub heap: SourceCommit,
    pub heap_visible_window_ms: u64,
    pub restore: SourceCommit,
    pub smmu_after: smmu::Snapshot,
}

impl Report {
    pub const fn heap_succeeded(&self) -> bool {
        self.heap.succeeded(self.heap_address)
    }

    pub const fn restored(&self) -> bool {
        self.restore
            .succeeded(heap_fb_plan::ABL_FRAMEBUFFER_ADDRESS)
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

/// Clean CPU writes to the point of coherency without invalidating the buffer.
/// At this boot stage kernel addresses are physical identity addresses.
fn clean_framebuffer_to_poc(address: u32) {
    let ctr: u64;
    unsafe {
        core::arch::asm!("mrs {}, ctr_el0", out(reg) ctr, options(nomem, nostack, preserves_flags))
    };
    let line = 4usize << (ctr & 0xf);
    let start = address as usize & !(line - 1);
    let end = address as usize + heap_fb_plan::FRAMEBUFFER_BYTES;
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

fn fill_pattern(address: u32) {
    let pixels = address as *mut u32;
    for y in 0..heap_fb_plan::FRAMEBUFFER_HEIGHT {
        for x in 0..heap_fb_plan::FRAMEBUFFER_WIDTH {
            let color = heap_fb_plan::test_pixel(x, y);
            unsafe {
                core::ptr::write_volatile(
                    pixels.add(y * heap_fb_plan::FRAMEBUFFER_WIDTH + x),
                    color,
                )
            };
        }
    }
    clean_framebuffer_to_poc(address);
}

/// Write one already validated address, then flush only VIG0. No flush is
/// attempted after a failed address readback. Restoration waits at most one
/// second for a prior flush to become idle before trying the same sequence.
fn commit_vig0_address(address: u32, wait_for_idle: bool) -> SourceCommit {
    let source = DPU_BASE + dpu::regs::VIG0 + dpu::regs::SSPP_SRC0_ADDR;
    let flush = DPU_BASE + dpu::regs::CTL0 + dpu::regs::CTL_FLUSH;
    let flush_mask = dpu_plan::source_flush_mask(dpu_plan::Pipe::Vig0);
    let mut report = SourceCommit {
        address_readback: read32(source),
        ..SourceCommit::default()
    };

    while read32(flush) != 0 && wait_for_idle && report.idle_wait_ms < 1000 {
        timer::busy_wait_ms(50);
        report.idle_wait_ms += 50;
    }
    report.pending_before_write = read32(flush);
    if report.pending_before_write != 0 {
        return report;
    }

    unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
    write32(source, address);
    unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
    report.address_readback = read32(source);
    if report.address_readback != address {
        return report;
    }

    report.pending_before_flush = read32(flush);
    if report.pending_before_flush != 0 {
        return report;
    }
    unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
    write32(flush, flush_mask);
    report.flush_attempted = true;
    unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
    report.flush_immediate = read32(flush);
    timer::busy_wait_ms(50);
    report.flush_after_50ms = read32(flush);
    report
}

/// Run the guarded experiment. Errors returned before the first source write
/// leave the DPU untouched. Once a heap write has occurred, this function
/// always attempts ABL restoration and returns a complete report instead.
pub fn run(dpu: &dpu::Snapshot, smmu: &smmu::Snapshot) -> Result<Report, StartError> {
    heap_fb_plan::validate_dpu(&describe_dpu(dpu)).map_err(StartError::Dpu)?;
    heap_fb_plan::validate_smmu(&describe_smmu(smmu)).map_err(StartError::Smmu)?;

    let allocation =
        heap::alloc_pages(heap_fb_plan::HEAP_ALLOCATION_ORDER).ok_or(StartError::OutOfMemory)?;
    let heap_address =
        heap_fb_plan::allocation_address(allocation).map_err(StartError::Allocation)?;
    fill_pattern(heap_address);

    let flush = DPU_BASE + dpu::regs::CTL0 + dpu::regs::CTL_FLUSH;
    let pending = read32(flush);
    if pending != 0 {
        return Err(StartError::FlushPending(pending));
    }

    let heap_commit = commit_vig0_address(heap_address, false);
    let visible_window = if heap_commit.succeeded(heap_address) {
        5000
    } else {
        0
    };
    if visible_window != 0 {
        timer::busy_wait_ms(visible_window);
    }

    // This call is unconditional after the first source-address write attempt.
    // It does not depend on heap success and never writes CTL_START or the SMMU.
    let restore = commit_vig0_address(heap_fb_plan::ABL_FRAMEBUFFER_ADDRESS, true);
    let smmu_after = smmu::probe();
    Ok(Report {
        heap_address,
        heap: heap_commit,
        heap_visible_window_ms: visible_window,
        restore,
        smmu_after,
    })
}
