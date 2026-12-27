//! A610 CCU_RESOLVE (Linux a6xx.xml and adreno_pm4.xml).
//! Prime a linear 32x16 region, compare CLEAR/STORE and LOAD/STORE,
//! then draw O/X only after a fully verified round trip.
use super::super::adreno_pm4::{EncodeError, Encoder};
use super::{
    CP_RB_RPTR, CP_RB_WPTR, CP_SQE_CNTL, Device, Error, FINAL, STATUS, live, publish, tile, vm,
};

const DST: u64 = vm::RESULT + 448 * 4;
const BG: u32 = 0xff182034;
const GOLD: u32 = 0xff62d6ff;
const MINT: u32 = 0xff40e0b0;
const BR: u32 = 31 | (15 << 16);
const BIN: u32 = 1 | (1 << 8); // 32x16
const RECT: u32 = 11;
const STORE: u32 = 33 + 8;
pub const PRIME: u32 = FINAL + 2 * 259 + 6 + 1 + 3;
pub const FIRST: u32 = PRIME + 32 + RECT + STORE;
pub const COPY: u32 = FIRST + 13 + STORE;
pub const END: u32 = COPY + 2 + 15 * RECT + STORE;
pub const WORDS: usize = (END - FINAL) as usize;
const SEED: u32 = 0xa55ac33c;
// Last read-only ring page, outside every published command range.
pub const SOURCE_WORD: usize = 7 * 1024;
const SRC: u64 = vm::RING + SOURCE_WORD as u64 * 4;
const _: () = assert!((END as usize) < SOURCE_WORD && SOURCE_WORD + 512 <= 8192);
const STATE: [u32; 12] = [0, 0, BR, BIN, 0, 0, 0, 0x30 << 7, DST as u32, 0, 2, 32];

pub fn pattern(i: usize) -> u32 {
    0xff400000 | ((i as u32) << 8) | 0x5a
}

fn clear(e: &mut Encoder, x: u32, y: u32, w: u32, h: u32, color: u32) -> Result<(), EncodeError> {
    if w == 0 || h == 0 || w > 32 || h > 16 || x > 32 - w || y > 16 - h {
        return Err(EncodeError::InvalidSize2d);
    }
    e.write_registers(0x88d1, &[x | y << 16, (x + w - 1) | ((y + h - 1) << 16)])?;
    // Packed UNORM8 clear value, all four channels, BLIT_EVENT_CLEAR.
    e.write_registers(0x88df, &[color, 0, 0, 0, 0xf2])?;
    e.ccu_resolve()
}

fn store(e: &mut Encoder, target: u32) -> Result<(), EncodeError> {
    e.wait_for_idle()?;
    e.bin_marker(true)?;
    e.write_registers(0x88d1, &[0, BR])?;
    e.write_registers(0x88e3, &[0])?; // BLIT_EVENT_STORE
    e.ccu_resolve()?;
    e.wait_for_idle()?;
    e.flush_resolve(vm::RESULT + 384 * 4, target)?;
    e.wait_for_idle()?;
    e.flush_uche(vm::RESULT + 400 * 4, target)?;
    e.wait_for_idle()?;
    e.snapshot_resolve(vm::RESULT + 320 * 4)?;
    // Independent CP sample at (2,2), inside the O stroke on pass two.
    e.copy_word(DST + 66 * 4, vm::RESULT + 416 * 4)?;
    e.wait_for_me()?;
    e.where_am_i(vm::RESULT)?;
    if e.len() != (target - FINAL) as usize {
        return Err(EncodeError::Full);
    }
    Ok(())
}

pub fn encode(buf: &mut [u32]) -> Result<(), EncodeError> {
    let mut e = Encoder::new(buf);
    for addr in [DST, DST + 1024] {
        e.memory_write(addr, &[SEED; 256])?;
    }
    e.copy_word(SRC + 66 * 4, vm::RESULT + 432 * 4)?;
    e.wait_for_me()?;
    e.where_am_i(vm::RESULT)?;
    if e.len() != (PRIME - FINAL) as usize {
        return Err(EncodeError::Full);
    }
    e.wait_for_idle()?;
    for reg in [0x8601, 0x8e05, 0xae01, 0xb601, 0xbe05] {
        e.write_registers(reg, &[1])?;
    }
    e.bin_marker(false)?;
    e.write_registers(0x80a1, &[BIN])?;
    e.write_registers(0x8800, &[BIN])?;
    // Color CCU at 128 KiB, half of 8 KiB. GMEM tile occupies [0,2048).
    e.write_registers(0x8e07, &[(32 << 23) | (1 << 21)])?;
    // Resolve window, bin size, GMEM offset 0, RGBA8, linear pitch 128.
    e.write_registers(0x88d0, &STATE)?;
    clear(&mut e, 0, 0, 32, 16, BG)?;
    store(&mut e, FIRST)?;
    // BLIT_EVENT_LOAD. Wait before switching the system buffer back to
    // the writable destination. Both windows have the same size and pitch.
    e.bin_marker(false)?;
    e.write_registers(0x88d8, &[SRC as u32, 0])?;
    e.write_registers(0x88e3, &[3])?;
    e.ccu_resolve()?;
    e.wait_for_idle()?;
    e.write_registers(0x88d8, &[DST as u32, 0])?;
    store(&mut e, COPY)?;
    e.bin_marker(false)?;
    clear(&mut e, 0, 0, 32, 16, BG)?;
    clear(&mut e, 2, 2, 12, 12, GOLD)?;
    clear(&mut e, 5, 5, 6, 6, BG)?;
    for y in (2..14).step_by(2) {
        clear(&mut e, 16 + y, y, 2, 2, MINT)?;
        clear(&mut e, 30 - y, y, 2, 2, MINT)?;
    }
    store(&mut e, END)
}

fn pixel(i: usize, target: u32) -> u32 {
    let (x, y) = (i % 32, i / 32);
    if target == PRIME {
        return SEED;
    }
    if target == COPY {
        return pattern(i);
    }
    if target == FIRST {
        return BG;
    }
    if x < 16 {
        if (2..5).contains(&x.min(15 - x).min(y).min(15 - y)) {
            return GOLD;
        }
    } else if (2..14).contains(&y) && ((x - 16) / 2 == y / 2 || (x - 16) / 2 == 7 - y / 2) {
        return MINT;
    }
    BG
}

pub fn check(page: &[u32; 1024], target: u32) -> Result<(), Error> {
    check_pixels(page, target, false)
}

// Only the exact untouched v25 outcome may proceed to the independent
// LOAD control. It never counts as a successful clear.
fn check_pixels(page: &[u32; 1024], target: u32, untouched: bool) -> Result<(), Error> {
    if !matches!(target, PRIME | FIRST | COPY | END) || (untouched && target != FIRST) {
        return Err(Error::Context);
    }
    for (i, &word) in page.iter().enumerate() {
        let want = match i {
            0 => target,
            384 | 400 if target != PRIME => target,
            320..=331 if target != PRIME => STATE[i - 320],
            432 => pattern(66),
            64..=319 => tile::pixel((i - 64) % 16, (i - 64) / 16),
            416 | 448..=959 if untouched => SEED,
            416 if target != PRIME => pixel(66, target),
            448..=959 => pixel(i - 448, target),
            1023 => tile::END_VALUE,
            _ => 0,
        };
        if word != want {
            return Err(Error::Resolve(i, want, word));
        }
    }
    Ok(())
}

pub fn draw(
    d: &impl Device,
    base: u64,
    mut snapshot: impl FnMut(&mut [u32; 1024]),
    mut show: impl FnMut(u32, &[u32]),
    log: impl Fn(&str),
) -> Result<(), Error> {
    let mut page = [0; 1024];
    // A6xx PERF_CCU_BUSY_CYCLES, GMEM_READ, GMEM_WRITE. Diagnostic only.
    live(d, base)?;
    let enabled = [(0x500, 1), (0x8e18, 0), (0x8e19, 9), (0x8e1a, 10)]
        .into_iter()
        .all(|(reg, value)| {
            d.set_gpu(reg, value);
            d.gpu(reg) == value
        });
    if !enabled {
        log("CCU counters unavailable");
    }
    let counters = || [0x45c, 0x45e, 0x460].map(|reg| d.gpu(reg));
    for (prev, target, label) in [
        (FINAL, PRIME, "Seed destination and sample source"),
        (PRIME, FIRST, "GMEM clear and store"),
        (FIRST, COPY, "GMEM load and store"),
        (COPY, END, "GMEM O X and store"),
    ] {
        live(d, base)?;
        if d.shadow() != prev
            || d.gpu(CP_RB_RPTR) != prev
            || d.gpu(CP_RB_WPTR) != prev
            || d.gpu(STATUS) & !1 != 0
            || d.gpu(CP_SQE_CNTL) != 1
        {
            return Err(Error::Context);
        }
        log(label);
        let before = enabled.then(counters);
        let done = publish(d, base, target);
        if (done.is_ok() || done == Err(Error::Timeout))
            && let Some(start) = before
        {
            let after = counters();
            d.report_gmem(core::array::from_fn(|i| after[i].wrapping_sub(start[i])));
        }
        done?;
        snapshot(&mut page);
        live(d, base)?;
        if target != PRIME {
            d.report_store(
                &page[320..333],
                page[448..960].iter().filter(|&&v| v == SEED).count(),
                page[448..960].iter().filter(|&&v| v == 0).count(),
            );
            d.report_resolve(
                target,
                page[384],
                page[400],
                page[416],
                page[514],
                (0..512)
                    .filter(|&i| page[448 + i] == pixel(i, target))
                    .count(),
            );
        }
        if let Err(err) = check(&page, target) {
            if target != FIRST || check_pixels(&page, target, true).is_err() {
                return Err(err);
            }
            log("Clear untouched. Testing LOAD only");
        } else if target == PRIME {
            log("Seed and source sample verified");
        }
        let (zeros, guards, _) = d.aligned_stats(false);
        if zeros != 256 || guards != 0 {
            return Err(Error::Aligned(zeros, guards));
        }
    }
    let mut pixels = [0; 256];
    for x in [0, 16] {
        for y in 0..16 {
            let start = 448 + x + y * 32;
            pixels[y * 16..y * 16 + 16].copy_from_slice(&page[start..start + 16]);
        }
        show(if x == 0 { 800 } else { 920 }, &pixels);
    }
    Ok(())
}
