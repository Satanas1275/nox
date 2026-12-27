//! Topaz A610 direct writes into the existing 1080-wide scanout.
//! Two fields give a representable 135 x 64-byte pitch without rounding.
use super::super::adreno_pm4::{EncodeError, Encoder};
use super::{Device, Error, publish, resolve, vm};

const PANEL: u32 = 0xff131c29;
const BG: u32 = 0xff182034;
const MINT: u32 = 0xff40e0b0;
const GOLD: u32 = 0xff62d6ff;
const STRIDE: u32 = 1080;
const LEFT: u32 = 704;
const TOP: u32 = 168;
const WIDTH: u32 = 320;
const HEIGHT: u32 = 96;
const FIELD: u32 = 5 + 23 * 13 + 17;
pub const EVEN: u32 = resolve::DIRECT_END + FIELD;
pub const END: u32 = EVEN + FIELD;
pub const WORDS: usize = (FIELD * 2) as usize;
const _: () = assert!(
    (END as usize) < resolve::SOURCE_WORD
        && STRIDE * 8 == 135 * 64
        && (TOP * STRIDE + LEFT) * 4 / 4096 == vm::FB_FIRST
        && ((TOP + HEIGHT - 1) * STRIDE + LEFT + WIDTH - 1) * 4 / 4096 == vm::FB_LAST
);

pub fn encode(buf: &mut [u32]) -> Result<(), EncodeError> {
    // Inherit RGBA8 SOLID with ONE/ZERO from the verified direct O.
    let mut e = Encoder::new(buf);
    for (field, target) in [(0, EVEN), (1, END)] {
        let addr = vm::FB_IOVA + ((TOP + field) * STRIDE + LEFT) * 4 - vm::FB_FIRST * 4096;
        let offset = (addr & 255) / 4;
        e.write_registers(0x8c17, &[0x30, addr & !255, 0, 135])?;
        let mut rect = |x: u32, y: u32, w: u32, h: u32, color: u32| -> Result<(), EncodeError> {
            if w == 0
                || h == 0
                || w > WIDTH
                || h > HEIGHT
                || x > WIDTH - w
                || y > HEIGHT - h
                || (y | h) & 1 != 0
            {
                return Err(EncodeError::InvalidSize2d);
            }
            let lo = (offset + x) | ((y / 2) << 16);
            let hi = (offset + x + w - 1) | (((y + h) / 2 - 1) << 16);
            e.write_registers(0x8405, &[lo, hi])?;
            e.write_registers(0x8c2c, &color.to_le_bytes().map(u32::from))?;
            e.wait_for_idle()?;
            e.blit_scale()
        };
        rect(0, 0, WIDTH, HEIGHT, BG)?;
        for x in [12, 72] {
            rect(x, 12, 12, 72, MINT)?;
        }
        rect(124, 12, 72, 72, GOLD)?;
        rect(142, 30, 36, 36, BG)?;
        for j in (12..84).step_by(12) {
            rect(j, j, 12, 12, MINT)?;
            rect(224 + j, j, 12, 12, MINT)?;
            rect(308 - j, j, 12, 12, MINT)?;
        }
        e.wait_for_idle()?;
        e.flush_color(vm::RESULT + 384 * 4, target)?;
        e.wait_for_idle()?;
        e.flush_uche(vm::RESULT + 400 * 4, target)?;
        e.wait_for_idle()?;
        e.wait_for_me()?;
        e.where_am_i(vm::RESULT)?;
        if e.len() != (target - resolve::DIRECT_END) as usize {
            return Err(EncodeError::Full);
        }
    }
    Ok(())
}

fn pixel(x: u32, y: u32) -> u32 {
    let row = y / 12;
    let col = x / 12;
    if (1..=6).contains(&row) {
        if x < 96 && (col == 1 || col == 6 || col == row) {
            return MINT;
        }
        if x >= 224 {
            let k = (x - 224) / 12;
            if k == row || k + row == 7 {
                return MINT;
            }
        }
        if (124..196).contains(&x) && !((142..178).contains(&x) && (30..66).contains(&y)) {
            return GOLD;
        }
    }
    BG
}

// Verify a four-pixel border too. This part of the header is never scrolled.
pub fn verify(fields: u32, read: &impl Fn(u64) -> u32) -> Result<(), Error> {
    for y in TOP - 4..TOP + HEIGHT + 4 {
        for x in LEFT - 4..LEFT + WIDTH + 4 {
            let expected = if (LEFT..LEFT + WIDTH).contains(&x)
                && (TOP..TOP + HEIGHT).contains(&y)
                && y % 2 < fields
            {
                pixel(x - LEFT, y - TOP)
            } else {
                PANEL
            };
            let got = read(0x5c000000 + u64::from((y * STRIDE + x) * 4));
            if got != expected {
                return Err(Error::Screen(x, y, expected, got));
            }
        }
    }
    Ok(())
}

pub fn draw(
    d: &impl Device,
    base: u64,
    mut snapshot: impl FnMut(&mut [u32; 1024]),
    read: impl Fn(u64) -> u32,
    log: impl Fn(&str),
) -> Result<(), Error> {
    let mut page = [0; 1024];
    verify(0, &read)?;
    for (prev, target, fields, label) in [
        (resolve::DIRECT_END, EVEN, 1, "Scanout even"),
        (EVEN, END, 2, "Scanout odd"),
    ] {
        log(label);
        resolve::idle(d, base, prev)?;
        publish(d, base, target)?;
        snapshot(&mut page);
        resolve::idle(d, base, target)?;
        for i in [0, 384, 400] {
            if page[i] != target {
                return Err(Error::ResultWord(i, page[i]));
            }
            page[i] = resolve::DIRECT_END;
        }
        resolve::check(&page, resolve::DIRECT_END)?;
        verify(fields, &read)?;
        resolve::idle(d, base, target)?;
        log("Field and border verified");
    }
    Ok(())
}
