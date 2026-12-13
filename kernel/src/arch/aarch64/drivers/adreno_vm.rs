//! CB0 setup with optional temporary stream match. No CP submission.
//! 64 KiB pinned allocation: three tables, result page, eight ring pages,
//! four unused pages. SQE mode pins another 64 KiB in the same allocation.
use super::{adreno_hw_plan as hw, adreno_pm4 as pm4};

pub const BYTES: usize = 65536;
pub const RING: u64 = 0x4001_0000;
pub const RESULT: u64 = 0x4002_0000;
const PAGE: u64 = 4096;
const WORDS: usize = 512;
const XN: u64 = 3 << 53;
// AttrIdx 0 (normal NC), nG, AF, inner shareable, unprivileged access.
const LEAF: u64 = XN | 0xf43;
const RO: u64 = 1 << 7;
const MARK: u32 = 0x4e4f5801;

pub fn prepare(base: u64, memory: &mut [u64]) -> Option<usize> {
    if base == 0
        || base & 4095 != 0
        || base.checked_add(BYTES as u64)? > 1 << 32
        || memory.len() != BYTES / 8
    {
        return None;
    }
    memory.fill(0);
    // 32-bit IOVA, 4 KiB granule, L1 -> L2 -> L3.
    memory[1] = (base + PAGE) | 3;
    memory[WORDS] = (base + 2 * PAGE) | 3;
    for i in 0..8 {
        memory[2 * WORDS + 16 + i] = (base + (4 + i as u64) * PAGE) | LEAF | RO;
    }
    memory[2 * WORDS + 32] = (base + 3 * PAGE) | LEAF;
    hw::RingPlan::new(RING, None, false).ok()?;
    let mut packet = [0u32; 4];
    let mut enc = pm4::Encoder::new(&mut packet);
    enc.memory_write(RESULT, &[MARK]).ok()?;
    let len = enc.len();
    for (i, pair) in packet.chunks_exact(2).enumerate() {
        memory[4 * WORDS + i] = pair[0] as u64 | ((pair[1] as u64) << 32);
    }
    if !verify(base, memory) {
        return None;
    }
    Some(len)
}

// Check every table slot, including unused entries and both guard gaps.
pub fn verify(base: u64, memory: &[u64]) -> bool {
    verify_layout(base, memory, false)
}

fn verify_layout(base: u64, memory: &[u64], sqe: bool) -> bool {
    if memory.len() != BYTES / 8 {
        return false;
    }
    for (index, &entry) in memory[..3 * WORDS].iter().enumerate() {
        let expected = match index {
            1 => base + 0x1003,
            512 => base + 0x2003,
            1040..=1047 => (base + 0x4000 + (index - 1040) as u64 * PAGE) | XN | 0xfc3,
            1072..=1079 if sqe => (base + 0x10000 + (index - 1072) as u64 * PAGE) | XN | 0xfc3,
            1056 => (base + 0x3000) | XN | 0xf43,
            _ => 0,
        };
        if entry != expected {
            return false;
        }
    }
    memory[3 * WORDS] == 0
        && memory[4 * WORDS] == (RESULT << 32) | 0x703d8003
        && memory[4 * WORDS + 1] == (MARK as u64) << 32
}

// SQE bytes are data for the command processor. No CPU or CP launch here.
#[cfg(any(test, feature = "rpm_gpu_sqe_probe"))]
pub fn stage_sqe(base: u64, tables: &mut [u64], storage: &mut [u8], file: &[u8]) -> bool {
    let Ok(fw) = super::adreno_firmware::parse_a630_sqe(file) else {
        return false;
    };
    if !fw.supported()
        || fw.version != 0x206
        || fw.payload().len() != 32500
        || storage.len() != BYTES
        || base > (1u64 << 32) - 2 * BYTES as u64
        || !verify(base, tables)
    {
        return false;
    }
    storage.fill(0);
    storage[..fw.payload().len()].copy_from_slice(fw.payload());
    for i in 0..8 {
        tables[2 * WORDS + 48 + i] = (base + (16 + i as u64) * PAGE) | LEAF | RO;
    }
    verify_layout(base, tables, true) && storage.starts_with(fw.payload())
}

// Single ASID, TTBR1 disabled. Never depend on ASIDPNE being retained.
// Accept only the requested value or the exact Topaz readback.
pub fn enabled(value: u64) -> bool {
    matches!(value, 0x7 | 0x1007)
}

// ARM_SMMU_CB_FSR_FORMAT is metadata, including 0x400 observed after
// selecting AArch64. Reject all other nonzero bits, including unknown ones.
pub const fn fsr_clean(raw: u64) -> bool {
    raw & !0x600 == 0
}

pub const CB: u64 = 0x8000;
const ASID: u64 = 1;
#[derive(Debug, PartialEq)]
pub enum Error {
    Busy,
    Readback(u64, u64),
    SyncTimeout,
    Fault,
}

// Offsets relative to the Adreno SMMU. Only GR1 bank zero and CB0.
// Linux arm_smmu_write_context_bank order, no IRQ or stall enable.
pub fn configure(
    base: u64,
    read: impl Fn(u64) -> u64,
    write: impl Fn(u64, u64),
    delay: impl Fn(),
) -> Result<u16, Error> {
    let clean = || read(0x48) == 0 && fsr_clean(read(CB + 0x58));
    if base == 0
        || base & 4095 != 0
        || base > (1u64 << 32) - BYTES as u64
        || read(CB) & 1 != 0
        || read(0x1000) != 0
        || read(0x1800) != 0
        || !clean()
        || read(CB + 0x7f4) & 1 != 0
    {
        return Err(Error::Busy);
    }
    let set = |reg, value, mask| {
        write(reg, value);
        let got = read(reg);
        if (got ^ value) & mask != 0 {
            Err(Error::Readback(reg, got))
        } else {
            Ok(())
        }
    };
    // AArch64, stage 1 only. 36-bit output, 32-bit input, TTBR1 disabled.
    set(0x1800, 1, 1)?;
    set(0x1000, 0x1f300, 0x3f300)?;
    set(CB + 0x10, 0x38011, 0x3801f)?;
    set(CB + 0x30, 0x803020, 0x80ffff)?;
    set(CB + 0x20, (ASID << 48) | base, u64::MAX)?;
    set(CB + 0x28, ASID << 48, u64::MAX)?;
    set(CB + 0x38, 0x44, 0xffffffff)?;
    set(CB + 0x3c, 0, 0xffffffff)?;
    if !clean() {
        return Err(Error::Fault);
    }
    write(CB + 0x610, ASID);
    write(CB + 0x7f0, 0);
    for n in 1..=500 {
        if read(CB + 0x7f4) & 1 == 0 {
            if !clean() {
                return Err(Error::Fault);
            }
            write(CB, 0x1007);
            let got = read(CB);
            if !enabled(got) {
                return Err(Error::Readback(CB, got));
            }
            let root = read(CB + 0x20);
            if root != ((ASID << 48) | base) {
                return Err(Error::Readback(CB + 0x20, root));
            }
            if !clean() {
                return Err(Error::Fault);
            }
            return Ok(n);
        }
        if n < 500 {
            delay();
        }
    }
    Err(Error::SyncTimeout)
}

#[cfg(any(test, feature = "rpm_gpu_route_probe"))]
#[derive(Debug, PartialEq)]
pub enum RouteError {
    Preconditions,
    Target(u64),
    Match(u64),
    Fault,
    Detach(u64),
    Restore(u64),
}

/// Group 0 only, legacy SMR mode. The Topaz DT masks SID bit 0.
/// Prepare the destination before setting VALID. On every exit after
/// publication, invalidate and verify the match before restoring S2CR.
#[cfg(any(test, feature = "rpm_gpu_route_probe"))]
pub fn route_test(
    base: u64,
    read: impl Fn(u64) -> u64,
    write: impl Fn(u64, u64),
    settle: impl FnOnce(),
) -> Result<(), RouteError> {
    const SMR: u64 = 0x800;
    const S2CR: u64 = 0xc00;
    const FIELDS: u64 = 0x030300ff; // PRIVCFG, TYPE, CBNDX
    const MATCH: u64 = 0x80010000;
    let clean = || read(0x48) == 0 && fsr_clean(read(CB + 0x58));
    let ready = || {
        read(0) == 0x00200406
            && enabled(read(CB))
            && read(CB + 0x20) == ((ASID << 48) | base)
            && read(0x1000) & 0x3f300 == 0x1f300
            && read(0x1800) & 1 == 1
            && (1..4).all(|i| read(SMR + i * 4) == 0)
            && clean()
    };
    let saved = read(S2CR);
    if saved & FIELDS != 0x200ff || read(SMR) != 0 || !ready() {
        return Err(RouteError::Preconditions);
    }
    write(S2CR, saved & !FIELDS);
    let target = read(S2CR);
    let result = if target & FIELDS != 0 {
        Err(RouteError::Target(target))
    } else if !ready() || read(SMR) != 0 {
        Err(RouteError::Preconditions)
    } else {
        write(SMR, MATCH);
        let got = read(SMR);
        let result = if got != MATCH {
            Err(RouteError::Match(got))
        } else {
            settle();
            if !ready() || read(S2CR) & FIELDS != 0 || read(SMR) != MATCH {
                Err(RouteError::Fault)
            } else {
                Ok(())
            }
        };
        write(SMR, 0);
        result
    };
    let detached = read(SMR);
    if detached != 0 {
        return Err(RouteError::Detach(detached));
    }
    write(S2CR, saved);
    let restored = read(S2CR);
    if restored & FIELDS != saved & FIELDS {
        return Err(RouteError::Restore(restored));
    }
    if !clean() {
        return Err(RouteError::Fault);
    }
    result
}

#[cfg(not(test))]
pub fn probe() {
    use super::super::{
        registers::mmio::{read32, read64, write32, write64},
        timer,
    };
    use super::adreno_smmu_plan as sm;
    use crate::{fb_println, heap};
    const SQE: bool = cfg!(feature = "rpm_gpu_sqe_probe");
    let Some(base) = heap::alloc_pages(if SQE { 5 } else { 4 }) else {
        fb_println!("[STOP] VM allocation");
        return;
    };
    // Early heap is identity mapped. Keep allocation pinned until reboot,
    // including on failure after TTBR0 has been programmed.
    let mem = unsafe { core::slice::from_raw_parts_mut(base as *mut u64, BYTES / 8) };
    let Some(len) = prepare(base, mem) else {
        fb_println!("[STOP] VM layout");
        return;
    };
    #[cfg(feature = "rpm_gpu_sqe_probe")]
    {
        let storage =
            unsafe { core::slice::from_raw_parts_mut((base + BYTES as u64) as *mut u8, BYTES) };
        if !stage_sqe(base, mem, storage, include_bytes!(env!("NOX_SQE_FILE"))) {
            fb_println!("[STOP] SQE staging");
            return;
        }
        fb_println!("[ OK ] SQE 206 staged RO at 0x40030000");
    }
    let ctr: u64;
    unsafe { core::arch::asm!("mrs {}, ctr_el0",out(reg)ctr) };
    let line = 4usize << ((ctr >> 16) & 15);
    for addr in (base..base + BYTES as u64 * if SQE { 2 } else { 1 }).step_by(line) {
        unsafe { core::arch::asm!("dc cvac, {}",in(reg)addr) };
    }
    unsafe { core::arch::asm!("dsb sy") };
    fb_println!("[ OK ] VM root={:#x} ring={:#x} RO", base, RING);
    fb_println!("Result={:#x} RW, PM4 staged={} words", RESULT, len);
    let addr = |off| sm::ADRENO_SMMU_BASE + off;
    let wide = |off| matches!(off, 0x8020 | 0x8028);
    let read = |off| {
        if wide(off) {
            read64(addr(off))
        } else {
            read32(addr(off)) as u64
        }
    };
    let isolated = || read(sm::SCR0) == 0x00200406 && (0..4).all(|i| read(sm::SMR + i * 4) == 0);
    if !isolated() {
        fb_println!("[STOP] Routing changed");
        return;
    }
    let write = |off, v| {
        if off == CB {
            fb_println!("[ .. ] Enabling CB0");
        }
        if wide(off) {
            unsafe { write64(addr(off), v) };
        } else {
            write32(addr(off), v as u32);
        }
        unsafe { core::arch::asm!("dsb sy") };
    };
    match configure(base, read, write, || timer::busy_wait_us(1)) {
        Ok(n) if isolated() && verify_layout(base, mem, SQE) => {
            fb_println!("[DONE] CB0 enabled, unrouted. Sync polls={}", n);
            #[cfg(feature = "rpm_gpu_route_probe")]
            {
                fb_println!("[ .. ] Group 0 SID0/1 to CB0 then detach");
                // No framebuffer logging while the stream match is live.
                let result = route_test(
                    base,
                    read,
                    |off, v| {
                        write32(addr(off), v as u32);
                        unsafe { core::arch::asm!("dsb sy") };
                    },
                    || timer::busy_wait_us(100),
                );
                fb_println!(
                    "G0 final SMR={:#x} S2CR={:#x}",
                    read(sm::SMR),
                    read(sm::S2CR)
                );
                match result {
                    Ok(()) => fb_println!("[DONE] SID0/1 route read back and detached"),
                    Err(e) => fb_println!("[STOP] Route {:?}", e),
                }
            }
        }
        Ok(_) => fb_println!("[STOP] VM or routing changed"),
        Err(e) => fb_println!("[STOP] CB0 {:?}", e),
    }
    fb_println!(
        "SCTLR={:#x} GFSR={:#x} FSR={:#x}",
        read(CB),
        read(0x48),
        read(CB + 0x58)
    );
    fb_println!(
        "FSR format={} other bits={:#x}",
        (read(CB + 0x58) >> 9) & 3,
        read(CB + 0x58) & !0x600
    );
    let control = read(CB);
    fb_println!(
        "CB0 {} ASIDPNE {}",
        if enabled(control) { "ON" } else { "CHECK" },
        if control & 0x1000 == 0 {
            "CLEAR"
        } else {
            "SET"
        }
    );
    fb_println!("No GPU submission or hardware walk tested");
}
