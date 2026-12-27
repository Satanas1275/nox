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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pose {
    offsets: [i32; 3],
    // Extra pixels to the left of the original logo, and position in that space.
    extra: u32,
    x: u32,
    swap: bool,
}

impl Pose {
    fn wave(offsets: [i32; 3]) -> Self {
        Self {
            offsets,
            extra: 0,
            x: 0,
            swap: false,
        }
    }
    fn color(self, c: u32) -> u32 {
        match (self.swap, c) {
            (true, MINT) => GOLD,
            (true, GOLD) => MINT,
            _ => c,
        }
    }
}
const MAX_EXTRA: u32 = 176;
const _: () = assert!((TOP * STRIDE + LEFT - MAX_EXTRA) * 4 / 4096 == vm::FB_FIRST);

pub fn encode(buf: &mut [u32]) -> Result<(), EncodeError> {
    encode_pose(buf, Pose::wave([0; 3]), None)
}

fn encode_pose(buf: &mut [u32], pose: Pose, sequence: Option<u32>) -> Result<(), EncodeError> {
    if pose.extra > MAX_EXTRA || pose.x > pose.extra {
        return Err(EncodeError::InvalidSize2d);
    }
    // Inherit RGBA8 SOLID with ONE/ZERO from the verified direct O.
    let mut e = Encoder::new(buf);
    for (field, target) in [(0, EVEN), (1, END)] {
        let addr =
            vm::FB_IOVA + ((TOP + field) * STRIDE + LEFT - pose.extra) * 4 - vm::FB_FIRST * 4096;
        let offset = (addr & 255) / 4;
        e.write_registers(0x8c17, &[0x30, addr & !255, 0, 135])?;
        let mut rect = |x: u32, y: u32, w: u32, h: u32, color: u32| -> Result<(), EncodeError> {
            let (x, y, w) = if w == WIDTH {
                (0, y, WIDTH + pose.extra)
            } else {
                (
                    pose.x + x,
                    y.checked_add_signed(pose.offsets[(x / 112) as usize])
                        .ok_or(EncodeError::InvalidSize2d)?,
                    w,
                )
            };
            if w == 0
                || h == 0
                || w > WIDTH + pose.extra
                || h > HEIGHT
                || x > WIDTH + pose.extra - w
                || y > HEIGHT - h
                || (y | h) & 1 != 0
            {
                return Err(EncodeError::InvalidSize2d);
            }
            let lo = (offset + x) | ((y / 2) << 16);
            let hi = (offset + x + w - 1) | (((y + h) / 2 - 1) << 16);
            e.write_registers(0x8405, &[lo, hi])?;
            e.write_registers(0x8c2c, &pose.color(color).to_le_bytes().map(u32::from))?;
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
        finish_field(&mut e, sequence, field, target)?;
        if e.len() != (target - resolve::DIRECT_END) as usize {
            return Err(EncodeError::Full);
        }
    }
    Ok(())
}

fn finish_field(
    e: &mut Encoder,
    sequence: Option<u32>,
    field: u32,
    target: u32,
) -> Result<(), EncodeError> {
    let stamp = sequence.map_or(target, |s| s * 2 + field);
    e.wait_for_idle()?;
    e.flush_color(vm::RESULT + 384 * 4, stamp)?;
    e.wait_for_idle()?;
    e.flush_uche(vm::RESULT + 400 * 4, stamp)?;
    e.wait_for_idle()?;
    e.wait_for_me()?;
    if sequence.is_some() && field == 0 {
        for _ in 0..3 {
            e.nop()?;
        }
    } else {
        e.where_am_i(vm::RESULT)?;
    }
    Ok(())
}

pub trait Frame: Copy {
    fn encode(self, buf: &mut [u32], sequence: u32) -> Result<(), EncodeError>;
    fn verify(self, read: &impl Fn(u64) -> u32) -> Result<(), Error>;
}

impl Frame for Pose {
    fn encode(self, buf: &mut [u32], sequence: u32) -> Result<(), EncodeError> {
        encode_pose(buf, self, Some(sequence))
    }
    fn verify(self, read: &impl Fn(u64) -> u32) -> Result<(), Error> {
        verify_pose(2, self, read)
    }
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
    verify_pose(fields, Pose::wave([0; 3]), read)
}

fn verify_pose(fields: u32, pose: Pose, read: &impl Fn(u64) -> u32) -> Result<(), Error> {
    let left = LEFT - pose.extra;
    for y in TOP - 4..TOP + HEIGHT + 4 {
        for x in left - 4..LEFT + WIDTH + 4 {
            let expected = if (left..LEFT + WIDTH).contains(&x)
                && (TOP..TOP + HEIGHT).contains(&y)
                && y % 2 < fields
            {
                let local = x.wrapping_sub(left + pose.x);
                if local >= WIDTH {
                    BG
                } else {
                    let row = (y - TOP) as i32 - pose.offsets[(local / 112) as usize];
                    if (0..HEIGHT as i32).contains(&row) {
                        pose.color(pixel(local, row as u32))
                    } else {
                        BG
                    }
                }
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

#[cfg(feature = "rpm_gpu_motion_probe")]
pub mod motion {
    use super::super::{
        CP_RB_BASE, CP_RB_BASE_HI, CP_RB_CNTL, RING_BYTES, publish_from, ring_control,
    };
    use super::*;
    const CAP: u32 = RING_BYTES as u32 / 4;
    pub const FRAMES: u32 = 192;

    pub fn pose(frame: u32) -> [i32; 3] {
        // Stagger the strokes by a quarter cycle. Keep both row parities aligned.
        const WAVE: [i32; 32] = [
            0, 2, 4, 6, 8, 8, 10, 10, 10, 10, 10, 8, 8, 6, 4, 2, 0, -2, -4, -6, -8, -8, -10, -10,
            -10, -10, -10, -8, -8, -6, -4, -2,
        ];
        core::array::from_fn(|letter| {
            let t = frame.saturating_sub(8 * letter as u32);
            if t >= 160 { 0 } else { WAVE[t as usize % 32] }
        })
    }

    #[cfg(test)]
    pub fn batch(prev: u32, frame: u32, out: &mut [u32; WORDS * 2]) -> Result<(u32, usize), Error> {
        if frame > FRAMES {
            return Err(Error::Context);
        }
        prepare(prev, frame, Pose::wave(pose(frame)), out)
    }
    // Only one batch outstanding. Never split a packet at the physical end.
    // The static LOAD source in the ring has retired before motion starts.
    pub fn prepare(
        prev: u32,
        frame: u32,
        state: impl Frame,
        out: &mut [u32; WORDS * 2],
    ) -> Result<(u32, usize), Error> {
        let extra = if cfg!(feature = "rpm_gpu_desktop_probe") {
            1_000_000
        } else if cfg!(feature = "rpm_gpu_system_probe") {
            5400
        } else {
            2700
        };
        if prev >= CAP || !(1..=FRAMES + extra).contains(&frame) {
            return Err(Error::Context);
        }
        let tail = CAP - prev;
        let pad = if tail <= WORDS as u32 {
            tail as usize
        } else {
            0
        };
        let mut e = Encoder::new(&mut out[..pad]);
        for _ in 0..pad {
            e.nop().map_err(|_| Error::Context)?;
        }
        state
            .encode(&mut out[pad..pad + WORDS], frame)
            .map_err(|_| Error::Context)?;
        let len = pad + WORDS;
        Ok(((prev + len as u32) % CAP, len))
    }

    pub fn step(
        d: &impl Device,
        base: u64,
        prev: u32,
        frame: u32,
        upload: impl FnOnce(u32, &[u32]) -> bool,
        snapshot: impl FnMut(&mut [u32; 1024]),
        read: &impl Fn(u64) -> u32,
    ) -> Result<u32, Error> {
        submit(
            d,
            base,
            prev,
            frame,
            Pose::wave(pose(frame)),
            upload,
            snapshot,
            read,
        )
    }

    pub fn submit(
        d: &impl Device,
        base: u64,
        prev: u32,
        frame: u32,
        state: impl Frame,
        upload: impl FnOnce(u32, &[u32]) -> bool,
        mut snapshot: impl FnMut(&mut [u32; 1024]),
        read: &impl Fn(u64) -> u32,
    ) -> Result<u32, Error> {
        resolve::idle(d, base, prev)?;
        if d.gpu(CP_RB_CNTL) != ring_control(false)
            || d.gpu(CP_RB_BASE) != vm::RING as u32
            || d.gpu(CP_RB_BASE_HI) != 0
        {
            return Err(Error::Context);
        }
        let mut words = [0; WORDS * 2];
        let (target, len) = prepare(prev, frame, state, &mut words)?;
        if !upload(prev, &words[..len]) {
            return Err(Error::Context);
        }
        resolve::idle(d, base, prev)?;
        publish_from(d, base, target, Some(prev))?;
        let mut page = [0; 1024];
        snapshot(&mut page);
        resolve::idle(d, base, target)?;
        for (i, want) in [(0, target), (384, frame * 2 + 1), (400, frame * 2 + 1)] {
            if page[i] != want {
                return Err(Error::ResultWord(i, page[i]));
            }
            page[i] = resolve::DIRECT_END;
        }
        resolve::check(&page, resolve::DIRECT_END)?;
        state.verify(read)?;
        resolve::idle(d, base, target)?;
        Ok(target)
    }

    #[cfg(not(test))]
    pub fn run(
        d: &impl Device,
        base: u64,
        snapshot: impl Fn(&mut [u32; 1024]),
        read: impl Fn(u64) -> u32,
    ) {
        #[cfg(not(feature = "rpm_gpu_desktop_probe"))]
        use crate::{arch::aarch64::timer, fb_println};

        let ring = (base + 0x4000) as *mut u32;
        // CPU owns the pinned 32 KiB ring while the CP is idle. Caches
        // were checked off at ZAP authentication. Publish after DSB only.
        let upload = |prev: u32, words: &[u32]| {
            let at = |i: usize| ring.wrapping_add((prev as usize + i) % CAP as usize);
            for (i, &word) in words.iter().enumerate() {
                unsafe {
                    core::ptr::write_volatile(at(i), word);
                }
            }
            unsafe {
                core::arch::asm!("dsb sy");
            }
            words
                .iter()
                .enumerate()
                .all(|(i, &word)| unsafe { core::ptr::read_volatile(at(i)) } == word)
        };
        let mut prev = END;
        #[cfg(feature = "rpm_gpu_desktop_probe")]
        super::system::desktop::run(|frame, state| {
            prev = submit(d, base, prev, frame, state, upload, &snapshot, &read)?;
            Ok(())
        });
        #[cfg(not(feature = "rpm_gpu_desktop_probe"))]
        {
            fb_println!("[ .. ] V32 motion 192 frames");
            let mut wraps = 0;
            let freq = timer::ticks_per_sec();
            let start = timer::current_ticks();
            for frame in 1..=FRAMES {
                let tick = timer::current_ticks();
                match step(d, base, prev, frame, upload, &snapshot, &read) {
                    Ok(target) => {
                        if target < prev {
                            wraps += 1;
                        }
                        prev = target;
                    }
                    Err(e) => {
                        fb_println!("[STOP] Frame {} prev={} {:x?}", frame, prev, e);
                        return;
                    }
                }
                while timer::current_ticks().wrapping_sub(tick) < freq / 30 {
                    core::hint::spin_loop();
                }
            }
            let elapsed = timer::current_ticks()
                .wrapping_sub(start)
                .saturating_mul(1000)
                / freq.max(1);
            fb_println!("[DONE] V32 motion 192 verified wraps={}", wraps);
            fb_println!("Elapsed {} ms inc checks. WPTR={}", elapsed, prev);
            #[cfg(feature = "rpm_gpu_system_probe")]
            super::system::run(|frame, state| {
                prev = submit(d, base, prev, frame, state, upload, &snapshot, &read)?;
                Ok(())
            });
            #[cfg(all(feature = "rpm_gpu_mixer_probe", not(feature = "rpm_gpu_system_probe")))]
            super::mixer::run(|frame, state| {
                prev = submit(d, base, prev, frame, state, upload, &snapshot, &read)?;
                Ok(())
            });
            #[cfg(all(feature = "rpm_gpu_pad_probe", not(feature = "rpm_gpu_mixer_probe")))]
            super::pad::run(|frame, state| {
                prev = submit(d, base, prev, frame, state, upload, &snapshot, &read)?;
                Ok(())
            });
        }
    }
}

#[cfg(feature = "rpm_gpu_pad_probe")]
#[path = "adreno_pad.rs"]
pub mod pad;

#[cfg(feature = "rpm_gpu_mixer_probe")]
#[path = "adreno_mixer.rs"]
pub mod mixer;

#[cfg(feature = "rpm_gpu_system_probe")]
#[path = "adreno_system.rs"]
pub mod system;
