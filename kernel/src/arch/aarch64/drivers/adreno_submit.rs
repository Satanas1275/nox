//! Single A610 CP bootstrap. Only the ZAP profile requests normal mode.
//! Once published, ring and SMMU mappings stay pinned until reboot.
use super::{adreno_hw_plan::*, adreno_vm as vm};
const STATUS: u32 = 0x210;
const IRQ: u32 = 0x201;
const ERRORS: u32 = (1 << 1) | (1 << 7) | (1 << 9) | (1 << 23) | (3 << 24);
const SQE: u32 = 0x40030000;
const SMR: u64 = 0x800;
const S2CR: u64 = 0xc00;
const MATCH: u64 = 0x80010000;
const FIELDS: u64 = 0x030300ff;
const LIMIT: u32 = 10000;
const ROQ2: u32 = 0x8c2;
const ROQ1: u32 = 0x8c1;
const THRESHOLDS: [u32; 2] = [0x00800060, 0x40201b16];
const ROQ_POLLS: usize = 20;
pub const LEN: u32 = 12;

#[path = "adreno_a2d.rs"]
pub mod a2d;
#[cfg(feature = "rpm_gpu_present_probe")]
#[path = "adreno_present.rs"]
pub mod present;
#[path = "adreno_resolve.rs"]
pub mod resolve;
#[cfg(all(feature = "rpm_gpu_resolve_probe", feature = "rpm_gpu_write_probe"))]
compile_error!("resolve and write probes require different memory permissions");
#[path = "adreno_tile.rs"]
mod tile;
// Second publication appends one tile and another WHERE_AM_I.
pub const FINAL: u32 = LEN + tile::EXTRA as u32 + 3;

// Linux a6xx_cp_init followed by update_shadow_rptr.
pub const PACKET: [u32; LEN as usize] = [
    0x70c80008,
    0x2f,
    3,
    0x20000000,
    0,
    0,
    0,
    0,
    0,
    0x70620002,
    vm::RESULT as u32,
    0,
];

pub fn stage(memory: &mut [u64]) -> bool {
    stage_profile(memory, cfg!(feature = "rpm_gpu_resolve_probe"))
}

pub(crate) fn stage_profile(memory: &mut [u64], use_resolve: bool) -> bool {
    if memory.len() != vm::BYTES / 8 || memory[1536..2048].iter().any(|&v| v != 0) {
        return false;
    }
    let mut rows = [0; tile::EXTRA];
    if !tile::encode(&mut rows) {
        return false;
    }
    const CAP: usize = if resolve::WORDS > a2d::WORDS {
        resolve::WORDS
    } else {
        a2d::WORDS
    };
    let mut blits = [0; CAP];
    let result = if use_resolve {
        resolve::encode(&mut blits)
    } else {
        a2d::encode((&mut blits[..a2d::WORDS]).try_into().unwrap())
    };
    if result.is_err() {
        return false;
    }
    #[cfg(feature = "rpm_gpu_present_probe")]
    let mut screen = [0; present::WORDS];
    #[cfg(feature = "rpm_gpu_present_probe")]
    if use_resolve && present::encode(&mut screen).is_err() {
        return false;
    }
    #[cfg(not(feature = "rpm_gpu_present_probe"))]
    let screen: [u32; 0] = [];
    let ring = &mut memory[2048..6144];
    ring.fill(0);
    let stream = || {
        PACKET
            .iter()
            .chain(rows.iter())
            .chain(PACKET[9..].iter())
            .chain(blits.iter())
            .chain(screen.iter())
            .copied()
    };
    for (i, v) in stream().enumerate() {
        ring[i / 2] |= u64::from(v) << ((i % 2) * 32);
    }
    if use_resolve {
        let start = resolve::SOURCE_WORD / 2;
        for (i, pair) in ring[start..start + 256].iter_mut().enumerate() {
            *pair =
                u64::from(resolve::pattern(i * 2)) | (u64::from(resolve::pattern(i * 2 + 1)) << 32);
        }
    }
    stream()
        .enumerate()
        .all(|(i, v)| (ring[i / 2] >> ((i % 2) * 32)) as u32 == v)
}

#[derive(Debug, PartialEq)]
pub enum Error {
    #[cfg(feature = "rpm_gpu_zap_probe")]
    ZapRejected,
    #[cfg(feature = "rpm_gpu_present_probe")]
    Screen(u32, u32, u32, u32),
    Context,
    Busy(u32, u32),
    Register(u32, u32),
    Thresholds([u32; 2]),
    Route,
    Interrupt(u32),
    Timeout,
    UnexpectedShadow(u32),
    ResultWord(usize, u32),
    Aligned(usize, usize),
    Resolve(usize, u32, u32),
    Blit(u32, usize, u32, u32, [u32; 6]),
}

// Linux ubwc_config.c: SM6225 uses UBWC 1.0, highest bank bit 14.
// a6xx_set_ubwc_config encodes the bank relative to bit 13, with
// 64-byte minimum accesses. This does not enable compression on the tiles.
const BANK: u32 = 14 - 13;
const NC: u32 = (1 << 3) | (BANK << 1) | 1;
// Topaz v22 returned 0xDEAFBEAD before and after the RBBM NC write.
// Leave 0x534 untouched. Keep strict readback for the four NC modes below.
const MEMORY_MODES: [(u32, u32); 5] = [
    (0x8e08, NC),                      // RB
    (0xb604, NC),                      // TPL1
    (0xae02, NC),                      // SP
    (0xe01, (1 << 23) | (BANK << 21)), // UCHE
    (0xe12, 0x10000000),               // Mesa a6xx_gen1_low_raw_magic_regs, UCHE_UNKNOWN_0E12
];

pub trait Device {
    fn report_excess(&self, _diff: [i64; 5]) {}
    fn report_bus(&self, _target: u32, _delta: [u32; 4]) {}
    fn report_store(&self, _state: &[u32], _seed: usize, _zero: usize) {}
    fn report_gmem(&self, _delta: [u32; 3]) {}
    fn report_resolve(
        &self,
        _target: u32,
        _resolve: u32,
        _uche: u32,
        _cp: u32,
        _cpu: u32,
        _matched: usize,
    ) {
    }
    fn report_modes(&self, _old: [u32; MEMORY_MODES.len()]) {}
    fn aligned_stats(&self, active: bool) -> (usize, usize, u32);
    fn report_samples(&self, _v: &[u32]) {}
    fn report_rb(&self, _delta: [u32; 16]) {}
    fn report_strip(&self, _matched: usize, _first: u32) {}
    fn report_paths(&self, _solid: usize, _copy: usize, _blend: usize, _a: u32, _b: u32) {}
    fn report_dest(&self, _regs: &[u32]) {}
    fn report_fences(&self, _color: u32, _uche: u32) {}
    fn gpu(&self, word: u32) -> u32;
    fn set_gpu(&self, word: u32, value: u32);
    fn smmu(&self, offset: u64) -> u64;
    fn set_smmu(&self, offset: u64, value: u32);
    fn shadow(&self) -> u32;
    fn delay(&self);
    fn thresholds(&self, _pair: [u32; 2], _poll: usize) {}
}

fn context(d: &impl Device, base: u64) -> bool {
    let r = |o| d.smmu(o);
    r(0) == 0x00200406
        && r(0x48) == 0
        && vm::fsr_clean(r(0x8058))
        && vm::enabled(r(vm::CB))
        && r(0x8020) == ((1 << 48) | base)
        && r(0x1000) & 0x3f300 == 0x1f300
        && r(0x1800) == 1
        && (1..4).all(|i| r(SMR + i * 4) == 0)
}
fn live(d: &impl Device, base: u64) -> Result<(), Error> {
    if !context(d, base) {
        return Err(Error::Context);
    }
    if d.smmu(SMR) != MATCH || d.smmu(S2CR) & FIELDS != 0 {
        return Err(Error::Route);
    }
    let irq = d.gpu(IRQ);
    if irq & ERRORS != 0 {
        return Err(Error::Interrupt(irq));
    }
    Ok(())
}

// Keep the Linux A610 write order. Never insert an MMIO read or a
// framebuffer write between the two threshold writes. A later dump in
// a6xx_gpu_state.c uses ROQ2, so a zero is not proof of a write-only CSR.
fn setup_roq(d: &impl Device, allow_zero: bool, log: &impl Fn(&str)) -> Result<(), Error> {
    log("ROQ pair write");
    d.set_gpu(ROQ2, THRESHOLDS[0]);
    d.set_gpu(ROQ1, THRESHOLDS[1]);
    let mut pair = [0; 2];
    let mut stable_zero = true;
    for poll in 1..=ROQ_POLLS {
        d.delay();
        pair = [d.gpu(ROQ2), d.gpu(ROQ1)];
        let irq = d.gpu(IRQ);
        if irq & ERRORS != 0 {
            return Err(Error::Interrupt(irq));
        }
        if poll == 1 || poll == ROQ_POLLS || pair == THRESHOLDS {
            d.thresholds(pair, poll);
        }
        if pair == THRESHOLDS {
            return Ok(());
        }
        stable_zero &= pair == [0, THRESHOLDS[1]];
        if pair
            .iter()
            .zip(THRESHOLDS)
            .any(|(&v, want)| v != 0 && v != want)
        {
            return Err(Error::Thresholds(pair));
        }
    }
    if allow_zero && stable_zero {
        log("WARN ROQ2 zero. ROQ1 exact. Experimental");
        Ok(())
    } else {
        Err(Error::Thresholds(pair))
    }
}

pub fn run(d: &impl Device, base: u64, log: impl Fn(&str)) -> Result<u32, Error> {
    run_profile(d, base, cfg!(feature = "rpm_gpu_roq_probe"), log)
}

pub fn run_profile(
    d: &impl Device,
    base: u64,
    allow_zero: bool,
    log: impl Fn(&str),
) -> Result<u32, Error> {
    let saved = d.smmu(S2CR);
    // A disconnected FAULT route may retain PRIVCFG=UNPRIV after a
    // warm restart. It has no matching SMR. Require the exact Topaz
    // alternate value, then program and verify the same CB0 target as cold.
    if !context(d, base) || d.smmu(SMR) != 0 || (saved & FIELDS != 0x200ff && saved != 0x022e60ff) {
        return Err(Error::Context);
    }
    for reg in [
        CP_SQE_CNTL,
        CP_RB_RPTR,
        CP_RB_WPTR,
        CP_RB_CNTL,
        CP_RB_BASE,
        CP_RB_BASE_HI,
        CP_SQE_INSTR_BASE,
        CP_SQE_INSTR_BASE_HI,
    ] {
        let v = d.gpu(reg);
        if v != 0 {
            return Err(Error::Busy(reg, v));
        }
    }
    let status = d.gpu(STATUS);
    if status & !1 != 0 {
        return Err(Error::Busy(STATUS, status));
    }
    let shadow = d.shadow();
    if shadow != 0 {
        return Err(Error::UnexpectedShadow(shadow));
    }
    let irq = d.gpu(IRQ);
    if irq & ERRORS != 0 {
        return Err(Error::Interrupt(irq));
    }
    if saved == 0x022e60ff {
        log("G0 warm FAULT slot, SMR empty");
    }
    log("A610 GBIF and CP setup");
    // A6xx hw_init: release both halt requests, select CP address mode
    // and program the four A610 QSB sides and the client QoS.
    for (reg, value) in [
        (0x3c45, 0),
        (0x16, 0),
        (0x842, 1),
        (0x3c03, 0x71620),
        (0x3c04, 0x71620),
        (0x3c05, 0x71620),
        (0x3c06, 0x71620),
        (0x11, 3),
    ] {
        d.set_gpu(reg, value);
        let got = d.gpu(reg);
        if got != value {
            return Err(Error::Register(reg, got));
        }
    }
    setup_roq(d, allow_zero, &log)?;
    // Linux a6xx_hw_init UCHE address mode, filter, ways and client fault reporting.
    // Only while the SQE is stopped and streams are still detached.
    log("UCHE setup");
    for (reg, value) in [(0xe00, 1), (0xe18, 0x804), (0xe17, 4)] {
        d.set_gpu(reg, value);
        let got = d.gpu(reg);
        if got != value {
            return Err(Error::Register(reg, got));
        }
    }
    // Linux a6xx_hw_init and a6xx_catalog.c: A610 has 128+4 KiB
    // of GMEM. Program the UCHE windows before routing any stream.
    log("A610 UCHE ranges");
    const TRAP: u64 = 0x1_ffff_ffff_f000;
    const GMEM: u64 = 0x10_0000;
    for (reg, addr) in [
        (0xe05, TRAP + 0xfc0),
        (0xe09, TRAP),
        (0xe07, TRAP),
        (0xe0b, GMEM),
        (0xe0d, GMEM + 132 * 1024 - 1),
    ] {
        d.set_gpu(reg, addr as u32);
        d.set_gpu(reg + 1, (addr >> 32) as u32);
        // Only require the GMEM page bounds. The upper UCHE windows
        // use implementation-specific address widths.
        if reg >= 0xe0b {
            let lo = d.gpu(reg);
            let hi = d.gpu(reg + 1);
            if lo >> 12 != (addr as u32) >> 12 {
                return Err(Error::Register(reg, lo));
            }
            if hi != 0 {
                return Err(Error::Register(reg + 1, hi));
            }
        }
    }
    // Linux a6xx_gpu.c writes BIT(7)|1 but reads UCHE_CLIENT_PF as a
    // client ID during fault diagnosis. Topaz returned 1 before SQE start.
    // Keep the write and restrict this exception to that single register.
    const CLIENT_PF: u32 = 0xe19;
    d.set_gpu(CLIENT_PF, 0x81);
    match d.gpu(CLIENT_PF) {
        1 => log("UCHE CLIENT PF read 1 (Topaz)"),
        0x81 => log("UCHE CLIENT PF read 0x81"),
        got => return Err(Error::Register(CLIENT_PF, got)),
    }
    if !cfg!(feature = "rpm_gpu_write_probe") {
        log(if cfg!(feature = "rpm_gpu_resolve_probe") {
            "V27 SM6225 memory modes"
        } else {
            "V24 SM6225 memory modes"
        });
        let old = MEMORY_MODES.map(|(reg, _)| d.gpu(reg));
        d.report_modes(old);
        for ((reg, value), prior) in MEMORY_MODES.into_iter().zip(old) {
            if prior == 0xdeafbead {
                return Err(Error::Register(reg, prior));
            }
            d.set_gpu(reg, value);
            let got = d.gpu(reg);
            if got != value {
                return Err(Error::Register(reg, got));
            }
        }
    }
    // A610 address mode, ROQ thresholds, memory pool and AHB error response.
    let ring = RingPlan::new(vm::RING, Some(vm::RESULT), false).unwrap();
    let writes = ring.register_writes();
    for (reg, value) in [
        (0x8c3, 48),
        (0x90e, 47),
        (0x98d, 1),
        (CP_SQE_INSTR_BASE, SQE),
        (CP_SQE_INSTR_BASE_HI, 0),
    ]
    .into_iter()
    .chain(writes.as_slice().iter().map(|w| (w.register, w.value)))
    {
        d.set_gpu(reg, value);
        let got = d.gpu(reg);
        if got != value {
            return Err(Error::Register(reg, got));
        }
    }
    if !context(d, base) || d.smmu(SMR) != 0 || d.smmu(S2CR) != saved {
        return Err(Error::Context);
    }
    let irq = d.gpu(IRQ);
    if irq & ERRORS != 0 {
        return Err(Error::Interrupt(irq));
    }
    log("SID pair to CB0 until reboot");
    d.set_smmu(S2CR, (saved & !FIELDS) as u32);
    if d.smmu(S2CR) & FIELDS != 0 {
        return Err(Error::Route);
    }
    d.set_smmu(SMR, MATCH as u32);
    live(d, base)?;
    if d.gpu(CP_SQE_CNTL) != 0 || d.gpu(CP_RB_WPTR) != 0 || d.gpu(CP_RB_RPTR) != 0 {
        return Err(Error::Context);
    }
    log("Start SQE with empty ring");
    d.set_gpu(CP_SQE_CNTL, 1);
    d.delay();
    live(d, base)?;
    let control = d.gpu(CP_SQE_CNTL);
    if control != 1 {
        return Err(Error::Register(CP_SQE_CNTL, control));
    }
    if d.shadow() != 0 || d.gpu(CP_RB_WPTR) != 0 || d.gpu(CP_RB_RPTR) != 0 {
        return Err(Error::Context);
    }
    log("Publish ME INIT and WHERE AM I");
    publish(d, base, LEN)
}

fn publish(d: &impl Device, base: u64, target: u32) -> Result<u32, Error> {
    publish_from(d, base, target, None)
}

fn publish_from(
    d: &impl Device,
    base: u64,
    target: u32,
    previous: Option<u32>,
) -> Result<u32, Error> {
    d.set_gpu(CP_RB_WPTR, target);
    for n in 1..=LIMIT {
        live(d, base)?;
        let shadow = d.shadow();
        if shadow > target && previous != Some(shadow) {
            return Err(Error::UnexpectedShadow(shadow));
        }
        if shadow == target
            && d.gpu(CP_RB_RPTR) == target
            && d.gpu(CP_RB_WPTR) == target
            && d.gpu(STATUS) & !1 == 0
        {
            live(d, base)?;
            return Ok(n);
        }
        if n < LIMIT {
            d.delay();
        }
    }
    Err(Error::Timeout)
}

// Check the full result page. The aligned scratch page is verified
// separately before and after the A2D work.
pub fn transfer(
    d: &impl Device,
    base: u64,
    mut snapshot: impl FnMut(&mut [u32; 1024]),
    pixels: &mut [u32; 256],
) -> Result<u32, Error> {
    let mut page = [0u32; 1024];
    snapshot(&mut page);
    check_page(&page, false)?;
    live(d, base)?;
    if d.gpu(CP_RB_RPTR) != LEN
        || d.gpu(CP_RB_WPTR) != LEN
        || d.gpu(STATUS) & !1 != 0
        || d.gpu(CP_SQE_CNTL) != 1
    {
        return Err(Error::Context);
    }
    let n = publish(d, base, FINAL)?;
    snapshot(&mut page);
    check_page(&page, true)?;
    live(d, base)?;
    pixels.copy_from_slice(&page[64..320]);
    Ok(n)
}

fn check_page(page: &[u32; 1024], done: bool) -> Result<(), Error> {
    for (i, &word) in page.iter().enumerate() {
        let expected = match i {
            0 => {
                if done {
                    FINAL
                } else {
                    LEN
                }
            }
            64..=319 if done => tile::pixel((i - 64) % 16, (i - 64) / 16),
            1023 if done => tile::END_VALUE,
            _ => 0,
        };
        if word != expected {
            return Err(Error::ResultWord(i, word));
        }
    }
    Ok(())
}

// ARM SMMUv2 CB_FSR and CB_FSYNR0. Diagnostic only, never masks faults.
pub fn syndrome(fsr: u64, syn: u64) -> (&'static str, u64, bool, bool, bool, bool) {
    let access = match (syn & 0x40 != 0, syn & 0x10 != 0) {
        (true, false) => "FETCH",
        (false, false) => "READ",
        (false, true) => "WRITE",
        (true, true) => "UNKNOWN",
    };
    (
        access,
        syn & 3,
        syn & 0x400 != 0,
        fsr & 2 != 0,
        fsr & 4 != 0,
        fsr & 8 != 0,
    )
}

#[cfg(not(test))]
pub fn probe(base: u64) {
    use super::super::{
        registers::mmio::{read32, read64, write32},
        timer,
    };
    use super::adreno_smmu_plan::ADRENO_SMMU_BASE;
    use crate::fb_println;
    struct Hardware(u64, core::cell::Cell<[u32; MEMORY_MODES.len()]>);
    fn barrier() {
        unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
    }
    impl Device for Hardware {
        fn report_excess(&self, [seed, cr, cw, lr, lw]: [i64; 5]) {
            fb_println!("GBIF minus ref. Seed WR={}", seed);
            fb_println!("Clear RD={} WR={} Load RD={} WR={}", cr, cw, lr, lw);
        }
        fn report_bus(&self, target: u32, [r0, r1, w0, w1]: [u32; 4]) {
            fb_println!("GBIF {} RD={}/{} WR={}/{}", target, r0, r1, w0, w1);
            if matches!(target, FINAL | resolve::PRIME) && w0 == 0 && w1 == 0 {
                fb_println!("[WARN] No CP write beats. GBIF inconclusive");
            }
        }
        fn report_store(&self, s: &[u32], seed: usize, zero: usize) {
            fb_println!(
                "Store base={:#x} pitch={} op={} seed={} zero={}",
                s[8],
                s[10],
                s[12],
                seed,
                zero
            );
        }
        fn report_gmem(&self, [busy, reads, writes]: [u32; 3]) {
            fb_println!("CCU cycles={} GMEM reads={} writes={}", busy, reads, writes);
        }
        fn report_resolve(
            &self,
            target: u32,
            resolve: u32,
            uche: u32,
            cp: u32,
            cpu: u32,
            matched: usize,
        ) {
            fb_println!("Resolve WPTR={} fences={} / {}", target, resolve, uche);
            fb_println!("CP={:#x} CPU={:#x} match={}/512", cp, cpu, matched);
        }
        fn report_modes(&self, old: [u32; MEMORY_MODES.len()]) {
            self.1.set(old);
            fb_println!("NC before {:x?}", old);
        }
        fn aligned_stats(&self, active: bool) -> (usize, usize, u32) {
            let addr = self.0 + 0x9000; // allocation + 0xc000
            let ctr: u64;
            unsafe { core::arch::asm!("mrs {}, ctr_el0",out(reg)ctr) };
            for line in (addr..addr + 4096).step_by(4 << ((ctr >> 16) & 15)) {
                unsafe { core::arch::asm!("dc ivac, {}",in(reg)line) };
            }
            barrier();
            let stats = a2d::check_aligned(active, |i| read32(addr + 4 * i as u64));
            if active {
                fb_println!(
                    "Aligned={}/256 guards={} first={:#x}",
                    stats.0,
                    stats.1,
                    stats.2
                );
            }
            stats
        }
        fn report_samples(&self, v: &[u32]) {
            fb_println!("CP controls={:#x}/{:#x}", v[0], v[5]);
            fb_println!("CP aligned={:#x} solid={:#x}", v[1], v[2]);
            fb_println!("CP copy={:#x} blend={:#x}", v[3], v[4]);
        }
        fn report_strip(&self, matched: usize, first: u32) {
            fb_println!("Strip match={}/64 first={:#x}", matched, first);
        }
        fn report_paths(&self, solid: usize, copy: usize, blend: usize, a: u32, b: u32) {
            fb_println!("Solid={}/64 copy={}/64 blend={}/256", solid, copy, blend);
            fb_println!("Solid first={:#x} copy first={:#x}", a, b);
        }
        fn report_dest(&self, r: &[u32]) {
            fb_println!(
                "Location GRAS={} RB={} expect 3/3",
                (r[14] >> 22) & 3,
                (r[15] >> 22) & 3
            );
            fb_println!("Bin raw {:#010x} / {:#010x}", r[14], r[15]);
            fb_println!(
                "CCU xor={:#010x} fast clear disable={}",
                r[12] ^ a2d::CCU_CTRL,
                r[12] & 1
            );
            fb_println!("CCU ctrl={:#x} SP output={:#x}", r[12], r[13]);
            fb_println!("BLT={:#x} pixel={:#x}", r[6], r[7]);
            fb_println!("Clear RGBA={:x} {:x} {:x} {:x}", r[8], r[9], r[10], r[11]);
            fb_println!("A2D info={:#x} base={:#x}/{:#x}", r[0], r[2], r[1]);
            fb_println!("Pitch={} TL={:#x} BR={:#x}", r[3], r[4], r[5]);
        }
        fn report_fences(&self, color: u32, uche: u32) {
            fb_println!("Fences color={} UCHE={}", color, uche);
        }
        fn report_rb(
            &self,
            [
                alive,
                pixels,
                input,
                dst,
                busy,
                blocks,
                gmem,
                rd,
                wr,
                tp,
                beats,
                ram,
                src,
                color,
                ccu_stall,
                a2d_stall,
            ]: [u32; 16],
        ) {
            fb_println!("UCHE TP req={} beats={} RAM wr={}", tp, beats, ram);
            fb_println!("CCU cycles={} blocks={} GMEM={}", busy, blocks, gmem);
            fb_println!(
                "RB src={} color={} stalls CCU={} A2D={}",
                src,
                color,
                ccu_stall,
                a2d_stall
            );
            fb_println!("CCU 2D reads={} writes={}", rd, wr);
            fb_println!(
                "RB cycles={} pixels={} in={} dst={}",
                alive,
                pixels,
                input,
                dst
            );
        }
        fn gpu(&self, word: u32) -> u32 {
            read32(0x05900000 + u64::from(mmio_offset(word).unwrap()))
        }
        fn set_gpu(&self, word: u32, value: u32) {
            if !matches!(word, ROQ1 | ROQ2)
                && !(cfg!(feature = "rpm_gpu_motion_probe") && word == CP_RB_WPTR)
            {
                fb_println!("GPU {:#x} = {:#x}", word, value);
            }
            barrier();
            write32(0x05900000 + u64::from(mmio_offset(word).unwrap()), value);
            barrier();
        }
        fn thresholds(&self, pair: [u32; 2], poll: usize) {
            fb_println!("ROQ poll {} TWO={:#x} ONE={:#x}", poll, pair[0], pair[1]);
        }
        fn smmu(&self, offset: u64) -> u64 {
            let addr = ADRENO_SMMU_BASE + offset;
            if offset == 0x8020 {
                read64(addr)
            } else {
                u64::from(read32(addr))
            }
        }
        fn set_smmu(&self, offset: u64, value: u32) {
            write32(ADRENO_SMMU_BASE + offset, value);
            barrier();
        }
        fn delay(&self) {
            timer::busy_wait_us(10);
        }
        fn shadow(&self) -> u32 {
            // Dedicated, previously cleaned result page. Never written by
            // the CPU again after publishing the ring.
            unsafe { core::arch::asm!("dc ivac, {}",in(reg) self.0) };
            barrier();
            read32(self.0)
        }
    }
    super::topaz::thermal_summary("before");
    let d = Hardware(
        base + 0x3000,
        core::cell::Cell::new([0; MEMORY_MODES.len()]),
    );
    let result = run(&d, base, |stage| fb_println!("[ .. ] {}", stage));
    match result {
        Ok(n) => {
            fb_println!("[DONE] CP shadow confirmed. Polls={}", n);
            fb_println!("[ .. ] CP MEM WRITE 16x16 plus marker");
            let mut pixels = [0; 256];
            let snapshot = |page: &mut [u32; 1024]| {
                let ctr: u64;
                unsafe { core::arch::asm!("mrs {}, ctr_el0",out(reg)ctr) };
                for addr in (d.0..d.0 + 4096).step_by(4 << ((ctr >> 16) & 15)) {
                    unsafe { core::arch::asm!("dc ivac, {}",in(reg)addr) };
                }
                barrier();
                for (i, v) in page.iter_mut().enumerate() {
                    *v = read32(d.0 + 4 * i as u64);
                }
            };
            let bus = cfg!(feature = "rpm_gpu_resolve_probe").then(|| {
                fb_println!("[ .. ] GBIF AXI counters");
                resolve::Gbif::setup(&d)
            });
            let before = bus.as_ref().and_then(|b| b.sample(&d));
            if bus.is_some() && before.is_none() {
                fb_println!("[WARN] GBIF counters unavailable");
            }
            match transfer(&d, base, snapshot, &mut pixels) {
                Ok(polls) => {
                    if let Some(b) = &bus {
                        let _ = b.report(&d, FINAL, before);
                    }
                    #[cfg(not(feature = "rpm_gpu_present_probe"))]
                    super::fb_console::show_cp_tile(&pixels, 680);
                    fb_println!("[DONE] CP tile 256 pixels verified polls={}", polls);
                    #[cfg(not(feature = "rpm_gpu_present_probe"))]
                    fb_println!("Marker and guards OK. CPU display copy");
                    #[cfg(feature = "rpm_gpu_present_probe")]
                    fb_println!("V31 GPU scanout. CPU logo copy off");
                    if let Some(bus) = &bus {
                        #[cfg(feature = "rpm_gpu_zap_probe")]
                        let ready = resolve::enter_normal(&d, base, || {
                            super::adreno_zap::authenticate(base)
                        });
                        #[cfg(not(feature = "rpm_gpu_zap_probe"))]
                        let ready: Result<(), Error> = Ok(());
                        match ready.and_then(|()| {
                            #[cfg(feature = "rpm_gpu_zap_probe")]
                            fb_println!("[ .. ] V30 ZAP GMEM RESOLVE");
                            #[cfg(not(feature = "rpm_gpu_zap_probe"))]
                            fb_println!("[ .. ] V27 GMEM RESOLVE");
                            resolve::draw(
                                &d,
                                base,
                                bus,
                                snapshot,
                                #[cfg(not(feature = "rpm_gpu_present_probe"))]
                                |x, p| super::fb_console::show_cp_tile(p, x as usize),
                                #[cfg(feature = "rpm_gpu_present_probe")]
                                |_, _| {},
                                |s| fb_println!("[ .. ] {}", s),
                            )
                        }) {
                            #[cfg(feature = "rpm_gpu_present_probe")]
                            Ok(()) => {
                                fb_println!("[DONE] GMEM and A2D verified");
                                match present::draw(&d, base, snapshot, read32, |s| {
                                    fb_println!("[ .. ] {}", s)
                                }) {
                                    Ok(()) => {
                                        fb_println!("[DONE] V31 GPU scanout 30720 pixels verified");
                                        #[cfg(feature = "rpm_gpu_motion_probe")]
                                        present::motion::run(&d, base, snapshot, read32);
                                    }
                                    Err(e) => fb_println!("[STOP] Scanout {:x?}", e),
                                }
                            }
                            #[cfg(all(
                                feature = "rpm_gpu_zap_probe",
                                not(feature = "rpm_gpu_present_probe")
                            ))]
                            Ok(()) => fb_println!("[DONE] GMEM and A2D verified. CPU display copy"),
                            #[cfg(not(feature = "rpm_gpu_zap_probe"))]
                            Ok(()) => fb_println!("[DONE] GMEM O X verified. CPU display copy"),
                            Err(Error::Resolve(i, w, v)) => {
                                fb_println!("[STOP] Resolve word {} want {:#x} got {:#x}", i, w, v)
                            }
                            Err(e) => fb_println!("[STOP] GMEM {:?}", e),
                        }
                    } else {
                        let show = |target, p: &[u32]| {
                            super::fb_console::show_cp_tile(
                                p,
                                if target == a2d::END { 920 } else { 800 },
                            );
                            fb_println!("[DONE] A2D verified WPTR={} fence OK", target);
                        };
                        if cfg!(feature = "rpm_gpu_write_probe") {
                            fb_println!("[ .. ] V20 RO write probe page 0x40040000");
                            fb_println!("Expected SMMU stop. No retry");
                        } else {
                            fb_println!("[ .. ] V24 SYSMEM SCALE");
                        }
                        if !a2d::setup_counters(&d) {
                            fb_println!("[WARN] RB CCU or UCHE counters unconfirmed");
                        }
                        let draw =
                            a2d::draw(&d, base, snapshot, show, |s| fb_println!("[ .. ] {}", s));
                        if !cfg!(feature = "rpm_gpu_write_probe") {
                            fb_println!("NC RB TP SP UCHE E12 old {:x?}", d.1.get());
                            if live(&d, base).is_ok() && d.gpu(STATUS) & !1 == 0 {
                                fb_println!(
                                    "NC final {:x?}",
                                    MEMORY_MODES.map(|(reg, _)| d.gpu(reg))
                                );
                            }
                        }
                        match draw {
                            Ok(()) => fb_println!("[DONE] A2D O and X verified. CPU display copy"),
                            Err(Error::Blit(
                                t,
                                i,
                                w,
                                v,
                                [nz, matched, fence, center, last, seed],
                            )) => {
                                fb_println!("A2D nonzero={} match={} fence={}", nz, matched, fence);
                                fb_println!("Seed={} center={:#x} last={:#x}", seed, center, last);
                                fb_println!(
                                    "[STOP] A2D {} word {} want {:#x} got {:#x}",
                                    t,
                                    i,
                                    w,
                                    v
                                )
                            }
                            Err(e) => fb_println!("[STOP] A2D {:?}", e),
                        }
                    }
                }
                Err(Error::ResultWord(i, v)) => {
                    fb_println!("[STOP] Result word {} got {:#x}", i, v)
                }
                Err(e) => fb_println!("[STOP] Tile {:?}", e),
            }
        }
        Err(Error::Thresholds(pair)) => {
            fb_println!("[STOP] ROQ TWO={:#x} ONE={:#x}", pair[0], pair[1])
        }
        Err(Error::Register(r, v)) => fb_println!("[STOP] GPU word={:#x} got={:#x}", r, v),
        Err(Error::Context) => {
            fb_println!("[STOP] Submit context CB0={}", context(&d, base));
            fb_println!("G0 SMR={:#x} S2CR={:#x}", d.smmu(SMR), d.smmu(S2CR));
            fb_println!("SCTLR={:#x} TTBR0={:#x}", d.smmu(vm::CB), d.smmu(0x8020));
            fb_println!("CBAR={:#x} CBA2R={:#x}", d.smmu(0x1000), d.smmu(0x1800));
        }
        Err(e) => fb_println!("[STOP] Submit {:?}", e),
    }
    fb_println!(
        "RPTR={} WPTR={} SHADOW={}",
        d.gpu(CP_RB_RPTR),
        d.gpu(CP_RB_WPTR),
        d.shadow()
    );
    fb_println!(
        "STATUS={:#x} IRQ={:#x} CP INT={:#x}",
        d.gpu(STATUS),
        d.gpu(IRQ),
        d.gpu(0x823)
    );
    let fsr = d.smmu(0x8058);
    let syn = d.smmu(0x8068);
    fb_println!("GFSR={:#x} FSR={:#x} FSYNR={:#x}", d.smmu(0x48), fsr, syn);
    if !vm::fsr_clean(fsr) {
        fb_println!(
            "FSYNR1={:#x} UCHE CLIENT={:#x}",
            d.smmu(0x806c),
            d.gpu(0xe19)
        );
        let va = (d.smmu(0x8064) << 32) | d.smmu(0x8060);
        let (access, level, walk, tf, aff, pf) = syndrome(fsr, syn);
        if cfg!(feature = "rpm_gpu_write_probe") {
            fb_println!(
                "RO probe {:?}",
                write_evidence(fsr, syn, va, d.gpu(CP_RB_WPTR))
            );
        }
        fb_println!("Fault VA={:#x} {} L{} PTW={}", va, access, level, walk);
        fb_println!("TF={} AFF={} PF={}", tf, aff, pf);
        if va >> 21 == u64::from(SQE) >> 21 {
            // Fixed L3 allocation only. Never dereference a fault address.
            let slot = (va >> 12) & 511;
            let pte = unsafe { core::ptr::read_volatile((base + 0x2000 + 8 * slot) as *const u64) };
            fb_println!("CPU L3 slot={} PTE={:#x}", slot, pte);
        }
    }
    super::topaz::thermal_summary("after");
    #[cfg(not(feature = "rpm_gpu_zap_probe"))]
    fb_println!("No ZAP or 3D draw");
    #[cfg(feature = "rpm_gpu_zap_probe")]
    fb_println!("ZAP probe ended. No 3D draw");
}

#[derive(Debug, PartialEq)]
pub enum Evidence {
    AlignedStore,
    ControlStore,
    Inconclusive,
}
pub fn write_evidence(fsr: u64, syn: u64, va: u64, wptr: u32) -> Evidence {
    let (access, level, walk, _, _, pf) = syndrome(fsr, syn);
    if !pf || fsr & !0x600 != 8 || access != "WRITE" || walk || level != 3 {
        return Evidence::Inconclusive;
    }
    match (va.checked_sub(0x40040000), wptr) {
        (Some(off @ 0..=4095), 658 | 665) if off % 256 < 64 => Evidence::AlignedStore,
        (Some(0xfc0), 665) => Evidence::ControlStore,
        _ => Evidence::Inconclusive,
    }
}
