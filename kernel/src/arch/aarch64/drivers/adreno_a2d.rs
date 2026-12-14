//! A610 linear RGBA8 solid blits. Register fields from Linux a6xx.xml,
//! operation sequence based on Turnip r2d_setup_common and r2d_run.
//! Coordinates are inclusive. No external addresses or user packets.
use super::super::adreno_pm4::{EncodeError, Encoder};
use super::{
    CP_RB_RPTR, CP_RB_WPTR, CP_SQE_CNTL, Device, Error, FINAL, STATUS, live, publish, tile, vm,
};

const DST: u32 = vm::RESULT as u32 + 0x800;
const FENCE: u32 = vm::RESULT as u32 + 0x600;
const DARK: u32 = 0xff29172b;
const LIGHT: u32 = 0xff62d6ff;
pub const CLEAR: u32 = FINAL + 37;
pub const END: u32 = CLEAR + 31;
pub const WORDS: usize = (END - FINAL) as usize;

fn rect(e: &mut Encoder, lo: u32, hi: u32, color: u32) -> Result<(), EncodeError> {
    // GRAS_A2D_DEST_TL/BR, RB_A2D_CLEAR_COLOR_DW0..3, CP_BLIT SCALE.
    e.write_registers(0x8405, &[lo * 0x10001, hi * 0x10001])?;
    e.write_registers(0x8c2c, &color.to_le_bytes().map(u32::from))?;
    e.wait_for_idle()?;
    e.blit_scale()
}

fn finish(e: &mut Encoder, target: u32) -> Result<(), EncodeError> {
    // PC_CCU_FLUSH_COLOR_TS writes a distinct value to the result page.
    e.flush_color(FENCE as u64, target)?;
    e.wait_for_idle()?;
    e.where_am_i(vm::RESULT)
}

pub fn encode(buf: &mut [u32; WORDS]) -> Result<(), EncodeError> {
    let mut e = Encoder::new(buf);
    e.wait_for_idle()?;
    // One CCU, sysmem layout, color cache at 64 KiB, fast clear off.
    e.write_registers(0x8e07, &[0x08000001])?;
    e.invalidate_color()?; // PC_CCU_INVALIDATE_COLOR
    const SOLID: u32 = (15 << 20) | (0x30 << 8) | (1 << 7);
    e.write_registers(0x8c00, &[SOLID, 0])?;
    e.write_registers(0x8400, &[SOLID])?;
    e.write_registers(0xacc0, &[(15 << 12) | (0x30 << 3)])?;
    e.write_registers(0x8c17, &[0x30, DST, 0, 1])?; // pitch in 64-byte units
    rect(&mut e, 0, 15, DARK)?;
    finish(&mut e, CLEAR)?;
    if e.len() != (CLEAR - FINAL) as usize {
        return Err(EncodeError::Full);
    }
    rect(&mut e, 2, 13, LIGHT)?;
    rect(&mut e, 5, 10, DARK)?;
    finish(&mut e, END)?;
    if e.len() != WORDS {
        return Err(EncodeError::Full);
    }
    Ok(())
}

pub fn expected(i: usize, target: u32) -> u32 {
    match i {
        0 => target,
        64..=319 => tile::pixel((i - 64) % 16, (i - 64) / 16),
        384 if target != FINAL => target,
        512..=767 if target != FINAL => {
            let x = i % 16;
            let y = (i - 512) / 16;
            let edge = x.min(15 - x).min(y.min(15 - y));
            if target == END && (2..5).contains(&edge) {
                LIGHT
            } else {
                DARK
            }
        }
        1023 => tile::END_VALUE,
        _ => 0,
    }
}

pub fn draw(
    d: &impl Device,
    base: u64,
    mut snapshot: impl FnMut(&mut [u32; 1024]),
    mut show: impl FnMut(u32, &[u32]),
    log: impl Fn(&str),
) -> Result<(), Error> {
    let mut page = [0; 1024];
    for (prev, target, label) in [
        (FINAL, CLEAR, "A2D clear"),
        (CLEAR, END, "A2D nested rectangles"),
    ] {
        log(label);
        live(d, base)?;
        if d.shadow() != prev
            || d.gpu(CP_RB_RPTR) != prev
            || d.gpu(CP_RB_WPTR) != prev
            || d.gpu(STATUS) & !1 != 0
            || d.gpu(CP_SQE_CNTL) != 1
        {
            return Err(Error::Context);
        }
        publish(d, base, target)?;
        for attempt in 0..100 {
            snapshot(&mut page);
            live(d, base)?;
            if page[384] == target || attempt == 99 {
                break;
            }
            d.delay();
        }
        for (i, &word) in page.iter().enumerate() {
            let want = expected(i, target);
            if word != want {
                return Err(Error::Blit(target, i, want, word));
            }
        }
        show(target, &page[512..768]);
    }
    Ok(())
}
