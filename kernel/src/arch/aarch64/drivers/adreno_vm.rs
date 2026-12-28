//! CB0 setup. Only the explicit submit image can publish a CP ring.
//! 64 KiB pinned allocation: three tables, result page, eight ring pages,
//! one submit-only 2D page and three unused pages. SQE mode pins another 64 KiB in the same allocation.
use super::{adreno_hw_plan as hw, adreno_pm4 as pm4};

pub const BYTES: usize = 65536;
pub const RING: u64 = 0x4001_0000;
pub const RESULT: u64 = 0x4002_0000;
// Only the present probe maps scanout pages, with invalid slots on both sides.
pub const FB_FIRST: u32 = 177;
pub const FB_LAST: u32 = 278;
pub const FB_IOVA: u32 = 0x40100000;
const FB_SLOT: usize = 1024 + ((FB_IOVA as usize >> 12) & 511);
const FB_END: usize = FB_SLOT + (FB_LAST - FB_FIRST) as usize;
const _: () = assert!(FB_SLOT > 1089 && FB_END < 1535);
// Mixer strip, x=60..1019 y=1120..1279. Leave invalid slots at both ends.
pub const MIX_FIRST: u32 = 1181;
pub const MIX_LAST: u32 = 1349;
pub const MIX_IOVA: u32 = 0x40050000;
const MIX_SLOT: usize = 1024 + ((MIX_IOVA as usize >> 12) & 511);
const MIX_END: usize = MIX_SLOT + (MIX_LAST - MIX_FIRST) as usize;
const _: () = assert!(MIX_SLOT > 1089 && MIX_END + 1 < FB_SLOT);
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
    verify_layout(base, memory, false, false)
}

fn verify_layout(base: u64, memory: &[u64], sqe: bool, fetch: bool) -> bool {
    check_tables(base, memory, sqe, fetch, None)
}
pub fn final_layout(base: u64, memory: &[u64], sqe: bool, fetch: bool) -> bool {
    #[cfg(feature = "rpm_gpu_desktop_probe")]
    let layers = Some(layers::physical(0));
    #[cfg(not(feature = "rpm_gpu_desktop_probe"))]
    let layers = None;
    check_tables(base, memory, sqe, fetch, layers)
}
fn check_tables(base: u64, memory: &[u64], sqe: bool, fetch: bool, layers: Option<u64>) -> bool {
    if memory.len() != BYTES / 8 {
        return false;
    }
    for (index, &entry) in memory[..3 * WORDS].iter().enumerate() {
        let expected = match index {
            1 => base + 0x1003,
            512 => base + 0x2003,
            // Desktop-only scanout at 0x40400000. Four aligned L2 blocks
            // and one L3 for the tail, without extending to a fifth block.
            514..=517 if fetch && cfg!(feature = "rpm_gpu_desktop_probe") => {
                (0x5c000000 + (index - 514) as u64 * 0x200000) | XN | 0xf41
            }
            518 if fetch && cfg!(feature = "rpm_gpu_desktop_probe") => (base + 0xd000) | 3,
            528..=542 if fetch && layers.is_some() => {
                (layers.unwrap() + (((index - 528) as u64) << 21)) | XN | 0xf41
            }
            #[cfg(feature = "rpm_gpu_desktop_probe")]
            544..=553 if fetch && layers.is_some() => {
                let (block, n) = if index < 551 {
                    (0, index - 544)
                } else {
                    (1, index - 551)
                };
                (layers::cards_base(block) + ((n as u64) << 21)) | XN | 0xfc1
            }
            1040..=1047 => (base + 0x4000 + (index - 1040) as u64 * PAGE) | XN | 0xfc3,
            1072..=1079 if sqe => {
                (base + 0x10000 + (index - 1072) as u64 * PAGE) | 0xfc3 | if fetch { 0 } else { XN }
            }
            1088 if fetch => {
                (base + 0xc000)
                    | XN
                    | if cfg!(feature = "rpm_gpu_write_probe") {
                        0xfc3
                    } else {
                        0xf43
                    }
            }
            MIX_SLOT..=MIX_END if fetch && cfg!(feature = "rpm_gpu_mixer_probe") => {
                (0x5c000000 + (MIX_FIRST as u64 + (index - MIX_SLOT) as u64) * PAGE) | LEAF
            }
            FB_SLOT..=FB_END if fetch && cfg!(feature = "rpm_gpu_present_probe") => {
                (0x5c000000 + (FB_FIRST as u64 + (index - FB_SLOT) as u64) * PAGE) | LEAF
            }
            1056 => (base + 0x3000) | XN | 0xf43,
            _ => 0,
        };
        if entry != expected {
            return false;
        }
    }
    #[cfg(feature = "rpm_gpu_desktop_probe")]
    for (i, &leaf) in memory[13 * WORDS..14 * WORDS].iter().enumerate() {
        let expected = if fetch && i < 484 {
            (0x5c800000 + i as u64 * PAGE) | LEAF
        } else {
            0
        };
        if leaf != expected {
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
    verify_layout(base, tables, true, false) && storage.starts_with(fw.payload())
}

// Before enabling CB0, permit instruction fetch only from the pinned
// read-only firmware. Reject any unexpected mapping before touching it.
#[cfg(any(test, feature = "rpm_gpu_submit_probe"))]
pub fn enable_fetch(base: u64, tables: &mut [u64]) -> bool {
    if base == 0
        || base & 4095 != 0
        || base > (1u64 << 32) - 2 * BYTES as u64
        || !verify_layout(base, tables, true, false)
    {
        return false;
    }
    // Dedicated 4 KiB scratch surface at IOVA 0x40040000. The
    // adjacent slots stay invalid and the page cannot execute.
    if tables[6144..6656].iter().any(|&v| v != 0) {
        return false;
    }
    #[cfg(feature = "rpm_gpu_present_probe")]
    for (entry, number) in tables[FB_SLOT..=FB_END].iter_mut().zip(FB_FIRST..=FB_LAST) {
        *entry = (0x5c000000 + u64::from(number) * PAGE) | LEAF;
    }
    #[cfg(feature = "rpm_gpu_mixer_probe")]
    for (entry, number) in tables[MIX_SLOT..=MIX_END]
        .iter_mut()
        .zip(MIX_FIRST..=MIX_LAST)
    {
        *entry = (0x5c000000 + u64::from(number) * PAGE) | LEAF;
    }
    #[cfg(feature = "rpm_gpu_desktop_probe")]
    {
        const _: () = assert!((1080 * 2400 * 4usize).div_ceil(4096) == 4 * 512 + 484);
        for i in 0..4 {
            tables[514 + i] = (0x5c000000 + i as u64 * 0x200000) | (LEAF & !2);
        }
        tables[518] = (base + 13 * PAGE) | 3;
        for i in 0..484 {
            tables[13 * WORDS + i] = (0x5c800000 + i as u64 * PAGE) | LEAF;
        }
    }
    // Only the isolated write probe denies stores to the scratch page.
    tables[1088] = (base + 0xc000)
        | LEAF
        | if cfg!(feature = "rpm_gpu_write_probe") {
            RO
        } else {
            0
        };
    for entry in &mut tables[1072..1080] {
        *entry &= !XN;
    }
    verify_layout(base, tables, true, true)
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
}

#[cfg(any(test, feature = "rpm_gpu_route_probe"))]
#[derive(Debug, PartialEq)]
pub enum Cleanup {
    Untouched,
    StillMatched(u64),
    DetachedPending(u64),
    Restored,
}

#[cfg(any(test, feature = "rpm_gpu_route_probe"))]
#[derive(Debug, PartialEq)]
pub struct RouteReport {
    pub active: Result<(), RouteError>,
    pub cleanup: Cleanup,
    pub clean: bool,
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
) -> RouteReport {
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
        return RouteReport {
            active: Err(RouteError::Preconditions),
            cleanup: Cleanup::Untouched,
            clean: clean(),
        };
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
    // A failed FAULT write must not hide an earlier match failure.
    // Never attempt another destination while the match could be live.
    let detached = read(SMR);
    let cleanup = if detached != 0 {
        Cleanup::StillMatched(detached)
    } else {
        write(S2CR, saved);
        let restored = read(S2CR);
        let final_smr = read(SMR);
        if final_smr != 0 {
            Cleanup::StillMatched(final_smr)
        } else if restored & FIELDS != saved & FIELDS {
            Cleanup::DetachedPending(restored)
        } else {
            Cleanup::Restored
        }
    };
    RouteReport {
        active: result,
        cleanup,
        clean: clean(),
    }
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
        #[cfg(feature = "rpm_gpu_preflight_probe")]
        {
            // Last 32 KiB of the second allocation half are CPU-only.
            let plan = super::adreno_preflight::stage_zap(
                include_bytes!(env!("NOX_ZAP_MDT")),
                include_bytes!(env!("NOX_ZAP_SEGMENT")),
                &mut storage[32768..],
                base + BYTES as u64 + 32768,
            );
            let Some(plan) = plan else {
                fb_println!("[STOP] ZAP layout");
                return;
            };
            fb_println!(
                "[ OK ] ZAP staged CPU only {} + {}",
                plan.metadata_bytes,
                plan.load_bytes
            );
        }
    }
    #[cfg(feature = "rpm_gpu_preflight_probe")]
    let len = {
        if len != 4 || !super::adreno_preflight::pattern(mem) {
            fb_println!("[STOP] PM4 pattern");
            return;
        }
        super::adreno_preflight::PACKET_WORDS
    };
    #[cfg(feature = "rpm_gpu_submit_probe")]
    if !enable_fetch(base, mem) {
        fb_println!("[STOP] SQE permissions");
        return;
    }
    #[cfg(feature = "rpm_gpu_desktop_probe")]
    if !heap::alloc_pages(13).is_some_and(|start| layers::map(mem, start))
        || !heap::alloc_pages(12)
            .zip(heap::alloc_pages(11))
            .is_some_and(|(a, b)| layers::map_cards(mem, [a, b]))
    {
        fb_println!("[STOP] Desktop layers");
        return;
    }
    let ctr: u64;
    unsafe { core::arch::asm!("mrs {}, ctr_el0",out(reg)ctr) };
    let line = 4usize << ((ctr >> 16) & 15);
    for addr in (base..base + BYTES as u64 * if SQE { 2 } else { 1 }).step_by(line) {
        unsafe { core::arch::asm!("dc civac, {}",in(reg)addr) };
    }
    unsafe { core::arch::asm!("dsb sy") };
    fb_println!("[ OK ] VM root={:#x} ring={:#x} RO", base, RING);
    #[cfg(not(feature = "rpm_gpu_submit_probe"))]
    fb_println!("Result={:#x} RW, PM4 staged={} words", RESULT, len);
    #[cfg(feature = "rpm_gpu_submit_probe")]
    fb_println!("Result={:#x} RW. Seed words={}", RESULT, len);
    #[cfg(feature = "rpm_gpu_submit_probe")]
    {
        // CPU readback after clean + invalidate, not evidence of a device walk.
        let descriptor = |i: usize| unsafe { core::ptr::read_volatile(&mem[i]) };
        fb_println!("SQE RX L1={:#x} L2={:#x}", descriptor(1), descriptor(512));
        fb_println!(
            "L3 first={:#x} last={:#x}",
            descriptor(1072),
            descriptor(1079)
        );
        if !final_layout(base, mem, true, true) {
            fb_println!("[STOP] Table readback");
            return;
        }
    }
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
        Ok(n)
            if isolated()
                && final_layout(base, mem, SQE, cfg!(feature = "rpm_gpu_submit_probe")) =>
        {
            fb_println!("[DONE] CB0 enabled, unrouted. Sync polls={}", n);
            #[cfg(feature = "rpm_gpu_submit_probe")]
            {
                if !super::adreno_submit::stage(mem) {
                    fb_println!("[STOP] ME packet");
                    return;
                }
                for addr in (base + 0x4000..base + 0xc000).step_by(line) {
                    unsafe { core::arch::asm!("dc cvac, {}",in(reg)addr) };
                }
                unsafe { core::arch::asm!("dsb sy") };
                super::adreno_submit::probe(base);
                return;
            }
            #[cfg(all(feature = "rpm_gpu_route_probe", not(feature = "rpm_gpu_submit_probe")))]
            {
                #[cfg(feature = "rpm_gpu_preflight_probe")]
                if !super::adreno_preflight::pattern_valid(mem) {
                    fb_println!("[STOP] PM4 changed");
                    return;
                }
                #[cfg(feature = "rpm_gpu_preflight_probe")]
                if !super::adreno_preflight::probe(|| {
                    isolated() && enabled(read(CB)) && read(0x48) == 0 && fsr_clean(read(CB + 0x58))
                }) {
                    return;
                }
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
                fb_println!("SID pair {:?} faults clear={}", result.active, result.clean);
                fb_println!("Cleanup {:?}", result.cleanup);
                match (result.active, result.cleanup, result.clean) {
                    (Ok(()), Cleanup::Restored, true) => {
                        fb_println!("[DONE] SID pair verified and restored")
                    }
                    (Ok(()), Cleanup::DetachedPending(_), true) if isolated() => {
                        fb_println!("[WARN] SID pair verified. Detached only")
                    }
                    _ => fb_println!("[STOP] Check route and cleanup above"),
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
#[cfg(feature = "rpm_gpu_desktop_probe")]
pub mod layers {
    use super::*;
    pub const VA: u32 = 0x42000000;
    pub const SIZE: u32 = 10 << 20;
    pub const PITCH: u32 = 1088;
    const _: () = assert!(PITCH * 2400 * 4 <= SIZE);
    #[cfg(not(test))]
    static mut BASE: u64 = 0;
    pub fn physical(slot: u8) -> u64 {
        #[cfg(not(test))]
        // Boot CPU alone publishes the pinned allocation before starting CP.
        let base = unsafe { BASE };
        #[cfg(test)]
        let base = 0x78000000u64;
        base + u64::from(slot) * u64::from(SIZE)
    }
    pub fn map(mem: &mut [u64], start: u64) -> bool {
        if start == 0
            || start & 4095 != 0
            || start > (1u64 << 32) - (32 << 20)
            || mem.len() != BYTES / 8
        {
            return false;
        }
        let base = start.next_multiple_of(2 << 20);
        let first = 512 + ((VA >> 21) & 511) as usize;
        if mem[first - 1..=first + 15].iter().any(|v| *v != 0) {
            return false;
        }
        for i in 0..15 {
            mem[first + i] = (base + ((i as u64) << 21)) | (LEAF & !2);
        }
        #[cfg(not(test))]
        unsafe {
            BASE = base;
        }
        true
    }
    // Three 768x1568 previews in 14 MiB, one in the next 6 MiB.
    // These are CPU generated, GPU read-only and never executable.
    pub const CARD_BYTES: u32 = 768 * 1568 * 4;
    const _: () = assert!(3 * CARD_BYTES <= 14 << 20 && CARD_BYTES <= 6 << 20);
    #[cfg(not(test))]
    static mut CARDS: [u64; 2] = [0; 2];
    pub fn cards_base(i: usize) -> u64 {
        #[cfg(not(test))]
        unsafe {
            CARDS[i]
        }
        #[cfg(test)]
        {
            [0x74000000, 0x76000000][i]
        }
    }
    pub fn card_pa(i: usize) -> u64 {
        cards_base(i / 3) + (i % 3) as u64 * CARD_BYTES as u64
    }
    pub fn card_va(i: usize) -> u32 {
        0x44000000 + ((i / 3) as u32 * (14 << 20)) + (i % 3) as u32 * CARD_BYTES
    }
    pub fn map_cards(mem: &mut [u64], starts: [u64; 2]) -> bool {
        if mem.len() != BYTES / 8 || mem[543..=554].iter().any(|e| *e != 0) {
            return false;
        }
        for (i, &start) in starts.iter().enumerate() {
            if start == 0 || start & 4095 != 0 || start > (1u64 << 32) - ((16 >> i) << 20) {
                return false;
            }
        }
        let bases = starts.map(|addr| addr.next_multiple_of(2 << 20));
        for n in 0..10 {
            mem[544 + n] = (bases[n / 7] + (((n % 7) as u64) << 21)) | (LEAF & !2) | RO;
        }
        #[cfg(not(test))]
        unsafe {
            CARDS = bases;
        }
        true
    }
    #[test]
    fn bounds() {
        let mut m = [0; BYTES / 8];
        assert!(!map(&mut m, 0xff000000));
        assert!(map(&mut m, 0x74001000));
        assert_eq!(m[527], 0);
        assert_eq!(m[528], 0x74200000 | XN | 0xf41);
        assert_eq!(m[542], 0x75e00000 | XN | 0xf41);
        assert_eq!(m[543], 0);
        assert!(!map(&mut m, 0x74001000));
    }
}
