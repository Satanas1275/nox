//! A610 linear RGBA8 solid blits. Register fields from Linux a6xx.xml,
//! operation sequence based on Turnip r2d_setup_common and r2d_run.
//! Coordinates are inclusive. No external addresses or user packets.
use super::super::adreno_pm4::{EncodeError, Encoder};
use super::{
    CP_RB_RPTR, CP_RB_WPTR, CP_SQE_CNTL, Device, Error, FINAL, STATUS, live, publish, tile, vm,
};

const ALIGNED: u32 = 0x4004_0000;
const DST: u32 = vm::RESULT as u32 + 0x800;
const FENCE: u32 = vm::RESULT as u32 + 0x600;
const DARK: u32 = 0xff29172b;
const LIGHT: u32 = 0xff62d6ff;
const SEED: u32 = 0xa55ac33c;
const PRIME: u32 = FINAL + 259 + 3;
const UCHE_FENCE: u32 = FENCE + 64;
const DRAIN: u32 = 7;
// Each isolated draw retires through two timestamp writes and WHERE_AM_I.
const RETIRE: u32 = 10 + DRAIN;
// Preserve the v20 read-only control stream exactly.
const SET_LOCATION: bool = !cfg!(feature = "rpm_gpu_write_probe");
pub(super) const SYSMEM: u32 = 3 << 22;
const FILL: u32 = PRIME + 56 + RETIRE + 4 * (SET_LOCATION as u32);
const CONTROL: u32 = FILL + 7;
const STRIP: u32 = FILL + 18 + RETIRE;
const COPY_DONE: u32 = STRIP + 23 + RETIRE;
pub const CLEAR: u32 = COPY_DONE + 23 + RETIRE + 32 + 3 + 6 * 6 + 1;
const RENDER: u32 = CLEAR - (6 * 6 + 1 + 3);
pub const OUTLINE: u32 = CLEAR + 36 + DRAIN;
pub const END: u32 = OUTLINE + 13 * 13 + 10 + DRAIN;
pub(super) const REPLACE: u32 = 1 | (1 << 6) | (1 << 19);
// Mesa a6xx_gen1_low uses 8 KiB for depth per CCU. Test color
// immediately after depth on the single-CCU A610, both at FULL.
const PROBE: bool = cfg!(feature = "rpm_gpu_write_probe");
pub const CCU_CTRL: u32 = if PROBE {
    0x08600000
} else {
    (8192 >> 12) << 23
};
// Turnip r2d_setup_common leaves OVERWRITEEN clear.
pub(super) const SOLID: u32 = (15 << 20) | (0x30 << 8) | (1 << 7) | ((PROBE as u32) << 3);
const GREEN: u32 = 0xff40e0b0;
pub const WORDS: usize = (END - FINAL) as usize;

fn rect(e: &mut Encoder, x: u32, y: u32, size: u32, color: u32) -> Result<(), EncodeError> {
    if size == 0 || size > 16 || x > 16 - size || y > 16 - size {
        return Err(EncodeError::InvalidSize2d);
    }
    let lo = x | (y << 16);
    let hi = lo + (size - 1) * 0x10001;
    // GRAS_A2D_DEST_TL/BR, RB_A2D_CLEAR_COLOR_DW0..3, CP_BLIT SCALE.
    e.write_registers(0x8405, &[lo, hi])?;
    e.write_registers(0x8c2c, &color.to_le_bytes().map(u32::from))?;
    e.wait_for_idle()?;
    e.blit_scale()
}

fn finish(e: &mut Encoder, target: u32) -> Result<(), EncodeError> {
    // PC_CCU_FLUSH_COLOR_TS writes a distinct value to the result page.
    e.wait_for_idle()?;
    e.flush_color(FENCE as u64, target)?;
    e.wait_for_idle()?;
    // Distinct cache lines for PC_CCU_FLUSH_COLOR_TS and CACHE_FLUSH_TS.
    // No invalidate here: dirty data must reach RAM before reuse.
    e.flush_uche(UCHE_FENCE as u64, target)?;
    e.wait_for_idle()?;
    e.wait_for_me()?;
    if target == CLEAR {
        e.snapshot_a2d(vm::RESULT + 416 * 4)?;
        e.where_am_i(vm::RESULT)?;
        // Bracket four samples with known CP-written data. Freeze the
        // samples for later batches even when the blend surface changes.
        for (i, src) in [
            tile::PIXELS,
            ALIGNED as u64,
            (DST + 1024) as u64,
            (DST + 1280) as u64,
            DST as u64,
            tile::END,
        ]
        .into_iter()
        .enumerate()
        {
            e.copy_word(src, vm::RESULT + 4 * (448 + i as u64))?;
        }
        e.wait_for_me()?;
    }
    e.where_am_i(vm::RESULT)
}

pub fn encode(buf: &mut [u32; WORDS]) -> Result<(), EncodeError> {
    let mut e = Encoder::new(buf);
    // Establish a known nonzero baseline on the exact blit destination.
    e.memory_write(DST as u64, &[SEED; 256])?;
    e.where_am_i(vm::RESULT)?;
    if e.len() != (PRIME - FINAL) as usize {
        return Err(EncodeError::Full);
    }
    e.wait_for_idle()?;
    // Linux a6xx_hw_init address modes for the 2D pipeline.
    for reg in [0x8601, 0x8e05, 0xae01, 0xb601, 0xbe05] {
        e.write_registers(reg, &[1])?;
    }
    // Mesa freedreno_devices.py a6xx_gen1_low_raw_magic_regs (GPUId 610).
    // PC_MODE/POWER, VFD_POWER, RB_RBP and RB_DBG_ECO.
    e.write_registers(0x9804, &[15, 0])?;
    e.write_registers(0xa0f8, &[0])?;
    e.write_registers(0x8e01, &[1])?;
    e.write_registers(0x8e04, &[0x04100000])?;
    e.prepare_blit()?;
    // Linux a6xx.xml a6xx_bin_cntl: RENDERING_PASS, BUFFERS_IN_SYSMEM.
    // CP_SET_MARKER alone does not explicitly program these fields.
    if SET_LOCATION {
        e.write_registers(0x80a1, &[SYSMEM])?; // GRAS_SC_BIN_CNTL
        e.write_registers(0x8800, &[SYSMEM])?; // RB_CNTL
    }
    e.write_registers(0x8e07, &[CCU_CTRL])?;
    e.write_registers(0x8c00, &[SOLID, 0])?;
    e.write_registers(0x8400, &[SOLID])?;
    e.write_registers(0xacc0, &[(15 << 12) | (0x30 << 3)])?;
    // Independent aligned control. 16 active words, then 48 guard
    // words on every row. Use the same solid state as the small strip.
    e.write_registers(0x8c17, &[0x30, ALIGNED, 0, 4])?;
    // The five-word FILL on Topaz v17 timed out without producing pixels.
    rect(&mut e, 0, 0, 16, GREEN)?;
    finish(&mut e, FILL)?;
    if cfg!(feature = "rpm_gpu_write_probe") {
        // Row 15 ends at +0xf3f. The control writes a separate cache
        // line in its padding, distinguishable from any active pixel.
        if e.len() != (FILL - FINAL) as usize {
            return Err(EncodeError::Full);
        }
        e.memory_write(ALIGNED as u64 + 0xfc0, &[0x4e4f5803])?;
        e.where_am_i(vm::RESULT)?;
        return if e.len() == (CONTROL - FINAL) as usize {
            Ok(())
        } else {
            Err(EncodeError::Full)
        };
    }
    // Two disjoint 16x4 controls. Keep the final 512 bytes as guards
    // and marker. All addresses are within the existing result page.
    e.write_registers(0x8c17, &[0x30, DST + 1024, 0, 1])?;
    e.write_registers(0x8405, &[0, 0x3000f])?;
    e.write_registers(0x8c2c, &LIGHT.to_le_bytes().map(u32::from))?;
    e.wait_for_idle()?;
    e.blit_scale()?;
    finish(&mut e, STRIP)?;

    // Linear nearest copy of the first four rows of the verified N.
    // TPL1_A2D_SRC_TEXTURE_PITCH uses 64-byte units in bits 9..23.
    const COPY: u32 = SOLID & !(1 << 7);
    e.write_registers(0x8c00, &[COPY, 0])?;
    e.write_registers(0x8400, &[COPY, 0, 15 << 8, 0, 3 << 8])?;
    e.write_registers(
        0xb4c0,
        &[0x500030, 16 | (4 << 15), tile::PIXELS as u32, 0, 1 << 9],
    )?;
    e.write_registers(0x8c18, &[DST + 1280, 0])?;
    e.wait_for_idle()?;
    e.blit_scale()?;
    finish(&mut e, COPY_DONE)?;

    // Pixel operation BLENDING, source ONE and destination ZERO for
    // both RGB and alpha. Keep this state for the outline and X.
    e.write_registers(0x8c00, &[SOLID, REPLACE])?;
    e.write_registers(0x8400, &[SOLID])?;
    e.write_registers(0x8c17, &[0x30, DST, 0, 1])?; // pitch in 64-byte units
    rect(&mut e, 0, 0, 16, DARK)?;
    finish(&mut e, CLEAR)?;
    if e.len() != (CLEAR - FINAL) as usize {
        return Err(EncodeError::Full);
    }
    rect(&mut e, 2, 2, 12, LIGHT)?;
    rect(&mut e, 5, 5, 6, DARK)?;
    finish(&mut e, OUTLINE)?;
    if e.len() != (OUTLINE - FINAL) as usize {
        return Err(EncodeError::Full);
    }
    rect(&mut e, 0, 0, 16, DARK)?;
    for y in (2..14).step_by(2) {
        rect(&mut e, y, y, 2, GREEN)?;
        rect(&mut e, 14 - y, y, 2, GREEN)?;
    }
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
        384 | 400 if target > PRIME => target,
        // Preserve the first clear snapshot across both later batches.
        416..=421 if target >= CLEAR => [0x30, DST, 0, 1, 0, 0x000f000f][i - 416],
        422..=427 if target >= CLEAR => [SOLID, REPLACE, 0x2b, 0x17, 0x29, 0xff][i - 422],
        428 if target >= CLEAR => CCU_CTRL, // RB_CCU_CNTL
        429 if target >= CLEAR => 0xf180,   // SP_A2D_OUTPUT_INFO
        430..=431 if target >= CLEAR => SYSMEM,
        448..=453 if target >= CLEAR => [
            tile::pixel(0, 0),
            GREEN,
            LIGHT,
            tile::pixel(0, 0),
            DARK,
            tile::END_VALUE,
        ][i - 448],
        768..=831 if target >= CLEAR => LIGHT,
        832..=895 if target >= CLEAR => tile::pixel(i % 16, (i - 832) / 16),
        512..=767 if target == PRIME => SEED,
        512..=767 if target != FINAL => {
            let x = i % 16;
            let y = (i - 512) / 16;
            let edge = x.min(15 - x).min(y.min(15 - y));
            if target == END && edge >= 2 && (x / 2 == y / 2 || x / 2 + y / 2 == 7) {
                GREEN
            } else if target == OUTLINE && (2..5).contains(&edge) {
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
        (FINAL, PRIME, "Prime A2D destination"),
        (PRIME, FILL, "SCALE aligned"),
        (FILL, STRIP, "SCALE solid"),
        (STRIP, COPY_DONE, "SCALE texture strip"),
        (COPY_DONE, CLEAR, "SCALE blend"),
        (CLEAR, OUTLINE, "A2D nested rectangles"),
        (OUTLINE, END, "A2D X blocks"),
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
        let before = counters(d);
        if matches!(target, FILL | STRIP | COPY_DONE) {
            let retired = publish(d, base, target);
            if retired == Err(Error::Timeout) {
                log("Timeout partial counters");
            } else if let Err(e) = retired {
                return Err(e);
            }
            let after = counters(d);
            d.report_rb(core::array::from_fn(|i| after[i].wrapping_sub(before[i])));
            retired?;
            snapshot(&mut page);
            live(d, base)?;
            d.report_fences(page[384], page[400]);
            let aligned = d.aligned_stats(true);
            if aligned.1 != 0 {
                return Err(Error::Aligned(aligned.0, aligned.1));
            }
            // Accept missing pixels for diagnosis, never writes to future
            // surfaces, the seed, the N, or any of the guard slots.
            for (i, &word) in page.iter().enumerate() {
                if ((768..832).contains(&i) && target >= STRIP)
                    || ((832..896).contains(&i) && target == COPY_DONE)
                {
                    continue;
                }
                let want = if matches!(i, 0 | 384 | 400) {
                    target
                } else {
                    expected(i, PRIME)
                };
                if word != want {
                    return Err(Error::ResultWord(i, word));
                }
            }
            if target >= STRIP {
                let start = if target == STRIP { 768 } else { 832 };
                let matched = (start..start + 64)
                    .filter(|&i| page[i] == expected(i, CLEAR))
                    .count();
                d.report_strip(matched, page[start]);
            }
            log("Checkpoint guards and fences OK");
            if cfg!(feature = "rpm_gpu_write_probe") && target == FILL {
                if aligned.0 != 0 || aligned.2 != 0 {
                    return Err(Error::Context);
                }
                // Allow delayed fault reporting before the positive control.
                for _ in 0..100 {
                    d.delay();
                    live(d, base)?;
                }
                if d.shadow() != FILL
                    || d.gpu(CP_RB_RPTR) != FILL
                    || d.gpu(CP_RB_WPTR) != FILL
                    || d.gpu(STATUS) & !1 != 0
                    || d.gpu(CP_SQE_CNTL) != 1
                {
                    return Err(Error::Context);
                }
                log("No A2D fault yet. CP control +FC0");
                publish(d, base, CONTROL)?;
                for _ in 0..100 {
                    d.delay();
                    live(d, base)?;
                }
                log("No control fault. Inconclusive");
                return Err(Error::Context);
            }
            continue;
        }
        if target == CLEAR {
            // Retire draws before testing CP_MEM_TO_MEM. The two event
            // timestamps carry CLEAR even at the earlier shadow boundary.
            publish(d, base, RENDER)?;
            // Exclude the CP sample packets from the texture-read deltas.
            let rendered = counters(d);
            d.report_rb(core::array::from_fn(|i| {
                rendered[i].wrapping_sub(before[i])
            }));
            snapshot(&mut page);
            live(d, base)?;
            log("Render before CP samples");
            d.report_fences(page[384], page[400]);
            d.report_paths(
                (768..832)
                    .filter(|&i| page[i] == expected(i, CLEAR))
                    .count(),
                (832..896)
                    .filter(|&i| page[i] == expected(i, CLEAR))
                    .count(),
                (512..768)
                    .filter(|&i| page[i] == expected(i, CLEAR))
                    .count(),
                page[768],
                page[832],
            );
            let aligned = d.aligned_stats(true);
            if aligned.1 != 0 {
                return Err(Error::Aligned(aligned.0, aligned.1));
            }
            // Guard words, the N, marker and future sample slots must be
            // intact. Pixel mismatches are diagnostic until final readback.
            for (i, &word) in page.iter().enumerate() {
                if matches!(i,384|400|416..=431|512..=895) {
                    continue;
                }
                let want = if i == 0 { RENDER } else { expected(i, PRIME) };
                if word != want {
                    return Err(Error::ResultWord(i, word));
                }
            }
            live(d, base)?;
            if d.shadow() != RENDER
                || d.gpu(CP_RB_RPTR) != RENDER
                || d.gpu(CP_RB_WPTR) != RENDER
                || d.gpu(STATUS) & !1 != 0
                || d.gpu(CP_SQE_CNTL) != 1
            {
                return Err(Error::Context);
            }
            log("CP readback only");
        }
        publish(d, base, target)?;
        if target != PRIME && target != CLEAR {
            let after = counters(d);
            d.report_rb(core::array::from_fn(|i| after[i].wrapping_sub(before[i])));
        }
        for attempt in 0..100 {
            snapshot(&mut page);
            live(d, base)?;
            // Allow delayed color writeback after a visible fence. Never
            // retry a submission or tolerate changes outside the surface.
            if attempt == 99
                || page.iter().enumerate().any(|(i, &v)| {
                    !matches!(i, 384 | 400)
                        && !(target == CLEAR
                            && ((416..432).contains(&i)
                                || (448..454).contains(&i)
                                || (768..896).contains(&i)))
                        && !(512..768).contains(&i)
                        && v != expected(i, target)
                })
                || (page[384] == expected(384, target)
                    && page[400] == expected(400, target)
                    && (416..432)
                        .chain(448..454)
                        .chain(768..896)
                        .all(|i| page[i] == expected(i, target))
                    && (512..768).all(|i| page[i] == expected(i, target)))
            {
                break;
            }
            d.delay();
        }
        if target == CLEAR {
            d.report_dest(&page[416..432]);
            d.report_samples(&page[448..454]);
            log(classify_samples(&page));
            let count = |start: usize, size: usize| {
                (start..start + size)
                    .filter(|&i| page[i] == expected(i, CLEAR))
                    .count()
            };
            d.report_paths(
                count(768, 64),
                count(832, 64),
                count(512, 256),
                page[768],
                page[832],
            );
        }
        if target != PRIME {
            d.report_fences(page[384], page[400]);
        }
        let aligned = d.aligned_stats(target != PRIME);
        live(d, base)?;
        for (i, &word) in page.iter().enumerate() {
            let want = expected(i, target);
            if word != want {
                let values = &page[512..768];
                let nonzero = values.iter().filter(|&&v| v != 0).count();
                let matched = (512..768)
                    .filter(|&j| page[j] == expected(j, target))
                    .count();
                return Err(Error::Blit(
                    target,
                    i,
                    want,
                    word,
                    [
                        nonzero as u32,
                        matched as u32,
                        page[384],
                        page[648],
                        page[767],
                        values.iter().filter(|&&v| v == SEED).count() as u32,
                    ],
                ));
            }
        }
        if aligned.0 != 256 || aligned.1 != 0 {
            return Err(Error::Aligned(aligned.0, aligned.1));
        }
        if target == PRIME {
            log("Destination seed verified");
        } else {
            show(target, &page[512..768]);
        }
    }
    Ok(())
}

// Linux a6xx_perfcntrs.xml RB 2D alive, valid pixels, input and
// destination transactions. Diagnostics only, sampled as low 32-bit deltas.
pub fn setup_counters(d: &impl Device) -> bool {
    d.set_gpu(0x500, 1);
    if d.gpu(0x500) & 1 == 0 {
        return false;
    }
    // Also count 2D source output, color writes, CCU color write stalls
    // and A2D stalls (Linux a6xx PERF_RB events 41, 15, 35, 24).
    for (i, event) in [23, 28, 39, 40, 41, 15, 35, 24].into_iter().enumerate() {
        let reg = 0x8e10 + i as u32;
        d.set_gpu(reg, event);
        if d.gpu(reg) != event {
            return false;
        }
    }
    // CCU busy cycles, color blocks, GMEM writes, 2D reads and writes.
    for (i, event) in [0, 5, 10, 27, 28].into_iter().enumerate() {
        let reg = 0x8e18 + i as u32;
        d.set_gpu(reg, event);
        if d.gpu(reg) != event {
            return false;
        }
    }
    // UCHE TP read requests, TP bus beats and RAM write requests.
    for (i, event) in [9, 4, 39].into_iter().enumerate() {
        let reg = 0xe1c + i as u32;
        d.set_gpu(reg, event);
        if d.gpu(reg) != event {
            return false;
        }
    }
    true
}

fn counters(d: &impl Device) -> [u32; 16] {
    [
        0x4d6, 0x4d8, 0x4da, 0x4dc, 0x45c, 0x45e, 0x460, 0x462, 0x464, 0x476, 0x478, 0x47a, 0x4de,
        0x4e0, 0x4e2, 0x4e4,
    ]
    .map(|reg| d.gpu(reg))
}

pub fn check_aligned(active: bool, read: impl Fn(usize) -> u32) -> (usize, usize, u32) {
    let mut matched = 0;
    let mut guards = 0;
    let mut first = 0;
    for i in 0..1024 {
        let v = read(i);
        if i == 0 {
            first = v;
        }
        if i % 64 < 16 {
            matched += usize::from(v == if active { GREEN } else { 0 });
        } else {
            guards += usize::from(v != 0);
        }
    }
    (matched, guards, first)
}

// Compare independent CP and CPU reads. A single correct sample is never
// sufficient to accept a draw. The full-page checks below still decide.
pub fn classify_samples(page: &[u32; 1024]) -> &'static str {
    if [448, 453].iter().any(|&i| page[i] != expected(i, CLEAR)) {
        return "CP sample controls failed";
    }
    if [(450, 768), (451, 832), (452, 512)]
        .iter()
        .any(|&(a, b)| page[a] != page[b])
    {
        return "CP and CPU first pixels differ";
    }
    if page[449..453] == [0, 0, 0, SEED]
        && page[512..768].iter().all(|&v| v == SEED)
        && page[768..896].iter().all(|&v| v == 0)
    {
        return "CP and CPU see original strips and seed";
    }
    "CP and CPU agree on strip and blend samples"
}
