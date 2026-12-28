//! Two interleaved destination fields. Texture pitch 1088 px allows
//! 256-byte alignment even for odd scanlines. No CPU scanout copies.
use super::*;
use vm::layers::{PITCH, SIZE, VA, physical};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slide {
    HomeLeft,
    HomeRight,
    Left,
    Right,
    Down,
    Up,
    Reveal,
    Lift,
    Hide,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scene {
    pub from: u8,
    pub to: u8,
    pub slide: Slide,
    pub distance: u32,
}
#[derive(Clone, Copy, Default)]
struct Strip(u8, u32, u32, u32, u32, u32, u32);
impl Scene {
    pub fn indicator(self) -> Option<u32> {
        match self.slide {
            Slide::HomeLeft => Some(self.distance.min(1080)),
            Slide::HomeRight => Some(1080 - self.distance.min(1080)),
            _ => None,
        }
    }
    fn strips(self) -> [Strip; 4] {
        let (a, b) = (self.from, self.to);
        let mut r = [Strip::default(); 4];
        let n = self.distance & !1;
        if n == 0 {
            r[0] = Strip(a, 0, 0, 0, 0, 1080, 2400);
            return r;
        }
        // Only the content between the two persistent bars moves.
        let n = if matches!(
            self.slide,
            Slide::Left | Slide::Right | Slide::HomeLeft | Slide::HomeRight
        ) {
            n
        } else {
            n.min(2400) * 2192 / 2400 & !1
        };
        match self.slide {
            Slide::Left | Slide::Right | Slide::HomeLeft | Slide::HomeRight => {
                let n = n.min(1080);
                let (l, h, cut) = if matches!(self.slide, Slide::Left | Slide::HomeLeft) {
                    (a, b, n)
                } else {
                    (b, a, 1080 - n)
                };
                r[0] = Strip(l, cut, 108, 0, 108, 1080 - cut, 2192);
                r[1] = Strip(h, 0, 108, 1080 - cut, 108, cut, 2192);
            }
            Slide::Lift => {
                let k = n;
                r[0] = Strip(a, 0, k, 0, 0, 1080, 2192 - k);
                r[1] = Strip(b, 0, 2192 - k, 0, 2192 - k, 1080, k);
            }
            Slide::Down | Slide::Hide => {
                let (upper, lower, k) = if self.slide == Slide::Down {
                    (b, a, n.min(2192))
                } else {
                    (a, b, 2192 - n.min(2192))
                };
                r[0] = Strip(upper, 0, 2192 - k, 0, 0, 1080, k);
                r[1] = Strip(lower, 0, k, 0, k, 1080, 2192 - k);
            }
            Slide::Up | Slide::Reveal => {
                let (upper, lower, k) = if self.slide == Slide::Up {
                    (a, b, n.min(2192))
                } else {
                    (b, a, 2192 - n.min(2192))
                };
                r[0] = Strip(upper, 0, 0, 0, 0, 1080, 2192 - k);
                r[1] = Strip(lower, 0, 0, 0, 2192 - k, 1080, k);
            }
        }
        if !matches!(
            self.slide,
            Slide::Left | Slide::Right | Slide::HomeLeft | Slide::HomeRight
        ) {
            for strip in &mut r[..2] {
                strip.2 += 108;
                strip.4 += 108;
            }
        }
        if self.indicator().is_some() {
            r[0].6 = 1792;
            r[1].6 = 1792;
            r[2] = Strip(a, 0, 0, 0, 0, 1080, 108);
            r[3] = Strip(a, 0, 1900, 0, 1900, 1080, 500);
            return r;
        }
        r[2] = Strip(a, 0, 0, 0, 0, 1080, 108);
        r[3] = Strip(a, 0, 2300, 0, 2300, 1080, 100);
        r
    }
    #[cfg(test)]
    pub fn simulate(self, src: &[Vec<u32>; 3], dest: &mut [u32]) {
        for Strip(slot, sx, sy, x, y, w, h) in self.strips() {
            for row in 0..h {
                let start = ((sy + row) * 1080 + sx) as usize;
                let dst = ((y + row) * 1080 + x) as usize;
                dest[dst..dst + w as usize]
                    .copy_from_slice(&src[slot as usize][start..start + w as usize]);
            }
        }
    }
    pub(super) fn encode(self, buf: &mut [u32], seq: u32) -> Result<(), EncodeError> {
        if self.from > 2 || self.to > 2 {
            return Err(EncodeError::InvalidSize2d);
        }
        let mut e = Encoder::new(buf);
        let solid = 0xf03080;
        let tex = solid & !128;
        e.prepare_blit()?;
        e.write_registers(0x8c00, &[tex, 0])?;
        for field in 0..2 {
            let addr = 0x40400000 + field * 1080 * 4;
            let bias = (addr & 255) / 4;
            e.write_registers(0x8c17, &[0x30, addr & !255, 0, 135])?;
            for Strip(slot, sx, sy, x, y, w, h) in self.strips() {
                if w == 0 || h == 0 {
                    continue;
                }
                let src = VA + slot as u32 * SIZE + field * PITCH * 4;
                e.write_registers(
                    0x8400,
                    &[
                        tex,
                        sx << 8,
                        (sx + w - 1) << 8,
                        sy << 7,
                        ((sy + h) / 2 - 1) << 8,
                    ],
                )?;
                e.write_registers(0xb4c0, &[0x500030, 1080 | (1200 << 15), src, 0, 136 << 9])?;
                e.write_registers(
                    0x8405,
                    &[
                        (bias + x) | (y << 15),
                        (bias + x + w - 1) | (((y + h) / 2 - 1) << 16),
                    ],
                )?;
                e.wait_for_idle()?;
                e.blit_scale()?;
            }
            e.wait_for_idle()?;
            if field == 1 {
                e.write_registers(0x8c00, &[solid, 0x80041])?;
                e.write_registers(0x8400, &[solid])?;
            }
            while e.len() < 321 * (field as usize + 1) - 17 {
                e.nop()?;
            }
            finish_field(&mut e, Some(seq), field, 0)?;
        }
        if e.len() != WORDS {
            return Err(EncodeError::Full);
        }
        Ok(())
    }
    pub(super) fn verify(self, read: &impl Fn(u64) -> u32) -> Result<(), Error> {
        for Strip(slot, sx, sy, x, y, w, h) in self.strips() {
            if w == 0 || h == 0 {
                continue;
            }
            for (dx, dy) in [(0, 0), (w - 1, h - 1), (w / 2, h / 2), (w / 3, 1)] {
                let want = read(physical(slot) + u64::from((sy + dy) * PITCH + sx + dx) * 4);
                let got = read(0x5c000000 + u64::from((y + dy) * 1080 + x + dx) * 4);
                if want != got {
                    return Err(Error::Screen(x + dx, y + dy, want, got));
                }
            }
        }
        Ok(())
    }
}
#[test]
fn all_cuts_cover_exactly_one_screen() {
    for slide in [
        Slide::Left,
        Slide::HomeLeft,
        Slide::HomeRight,
        Slide::Right,
        Slide::Up,
        Slide::Down,
        Slide::Lift,
        Slide::Reveal,
        Slide::Hide,
    ] {
        for distance in 0..=2401 {
            let s = Scene {
                from: 0,
                to: 2,
                slide,
                distance,
            };
            let mut area = 0;
            let strips = s.strips();
            for (i, &Strip(_, sx, sy, x, y, w, h)) in strips.iter().enumerate() {
                if w * h == 0 {
                    continue;
                }
                assert!(x + w <= 1080 && sx + w <= 1080 && y + h <= 2400 && sy + h <= 2400);
                assert_eq!((sy | y | h) & 1, 0);
                for &Strip(_, _, _, a, b, c, d) in &strips[..i] {
                    assert!(c * d == 0 || x + w <= a || a + c <= x || y + h <= b || b + d <= y);
                }
                area += w * h;
            }
            assert_eq!(area, 1080 * 2400);
            if distance % 137 == 0 {
                s.encode(&mut [0; WORDS], 200).unwrap();
            }
        }
    }
}

#[test]
fn decode_texture_packets_and_both_fields() {
    // Decode the emitted register payloads independently of the geometry.
    for slide in [
        Slide::Left,
        Slide::HomeLeft,
        Slide::HomeRight,
        Slide::Right,
        Slide::Up,
        Slide::Down,
        Slide::Lift,
        Slide::Reveal,
        Slide::Hide,
    ] {
        for distance in [0, 2, 372, 1078, 1080, 1802, 2398, 2400] {
            let scene = Scene {
                from: 2,
                to: 1,
                slide,
                distance,
            };
            let mut words = [0; WORDS];
            scene.encode(&mut words, 311).unwrap();
            let mut written = 0;
            let mut pos = 0;
            let (mut dst, mut uv, mut src, mut xy) = (&[][..], &[][..], &[][..], &[][..]);
            while pos < WORDS {
                let header = words[pos];
                let n = (header & if header >> 28 == 4 { 127 } else { 0x3fff }) as usize;
                let data = &words[pos + 1..pos + 1 + n];
                pos += 1 + n;
                match header >> 28 {
                    4 => match (header >> 8) & 0x3ffff {
                        0x8c17 => dst = data,
                        0x8400 => uv = data,
                        0xb4c0 => src = data,
                        0x8405 => xy = data,
                        _ => {}
                    },
                    7 if (header >> 16) & 127 == 0x2c => {
                        let field = ((pos - 1) / 321) as u32;
                        assert_eq!(dst[3], 135);
                        assert_eq!(src[4], 136 << 9);
                        assert_eq!(src[1], 1080 | (1200 << 15));
                        let a = (dst[1] - 0x40400000) / 4 + (xy[0] & 65535);
                        let x = a % 1080;
                        let y = a / 1080 + 2 * (xy[0] >> 16);
                        let w = (xy[1] & 65535) - (xy[0] & 65535) + 1;
                        let h = ((xy[1] >> 16) - (xy[0] >> 16) + 1) * 2;
                        let sx = uv[1] >> 8;
                        let sy = uv[3] >> 7;
                        assert_eq!(uv[2], (sx + w - 1) << 8);
                        assert_eq!(uv[4], (sy + h - 2) << 7);
                        assert_eq!(y % 2, field);
                        let slot = (src[2] - VA) / SIZE;
                        assert_eq!(src[2], VA + slot * SIZE + field * PITCH * 4);
                        assert!(scene.strips().iter().any(|&Strip(i, l, t, a, b, c, d)| (
                            i as u32, l, t, a, b, c, d
                        ) == (
                            slot,
                            sx,
                            sy,
                            x,
                            y - field,
                            w,
                            h
                        )));
                        written += w * h / 2;
                    }
                    7 => {}
                    _ => panic!(),
                }
            }
            assert_eq!(written, 1080 * 2400);
        }
    }
}

// Cards are already rasterized at their destination size. Clip at both
// edges before packing unsigned GRAS coordinates, oldest to newest.
#[derive(Clone, Copy, Debug, Default)]
pub struct Card {
    pub id: u8,
    pub x: i32,
    pub y: i32,
}
#[derive(Clone, Copy)]
pub struct Stack(pub u8, pub [Option<Card>; 4]);
impl Card {
    pub fn crop(self) -> Option<(u32, u32, u32, u32, u32, u32)> {
        let x = self.x.max(0);
        let y = self.y.max(0);
        let right = self.x.saturating_add(768).min(1080);
        let bottom = self.y.saturating_add(1568).min(2400);
        if right <= x || bottom <= y {
            return None;
        }
        Some((
            (x - self.x) as u32,
            (y - self.y) as u32,
            x as u32,
            y as u32,
            (right - x) as u32,
            (bottom - y) as u32,
        ))
    }
}
impl Stack {
    pub(super) fn encode(self, buf: &mut [u32], seq: u32) -> Result<(), EncodeError> {
        if self.0 >= 3 || self.1.iter().flatten().any(|c| c.id >= 4 || c.y & 1 != 0) {
            return Err(EncodeError::InvalidSize2d);
        }
        let mut e = Encoder::new(buf);
        e.prepare_blit()?;
        e.write_registers(0x8c00, &[0xf03000, 0])?;
        for field in 0..2 {
            let dst = VA + self.0 as u32 * SIZE + field * PITCH * 4;
            e.write_registers(0x8c17, &[0x30, dst, 0, 136])?;
            for card in self.1.iter().rev().flatten() {
                let Some((sx, sy, x, y, w, h)) = card.crop() else {
                    continue;
                };
                let src = vm::layers::card_va(card.id as usize) + field * 768 * 4;
                e.write_registers(
                    0x8400,
                    &[
                        0xf03000,
                        sx << 8,
                        (sx + w - 1) << 8,
                        sy << 7,
                        ((sy + h) / 2 - 1) << 8,
                    ],
                )?;
                e.write_registers(0xb4c0, &[0x500030, 768 | (784 << 15), src, 0, 96 << 9])?;
                e.write_registers(
                    0x8405,
                    &[x | (y << 15), (x + w - 1) | (((y + h) / 2 - 1) << 16)],
                )?;
                e.wait_for_idle()?;
                e.blit_scale()?;
            }
            e.wait_for_idle()?;
            if field == 1 {
                e.write_registers(0x8c00, &[0xf03080, 0x80041])?;
                e.write_registers(0x8400, &[0xf03080])?;
            }
            while e.len() < 321 * (field as usize + 1) - 17 {
                e.nop()?;
            }
            finish_field(&mut e, Some(seq), field, 0)?;
        }
        Ok(())
    }
    pub(super) fn verify(self, read: &impl Fn(u64) -> u32) -> Result<(), Error> {
        for card in self.1.iter().flatten() {
            if let Some((sx, sy, x, y, w, h)) = card.crop() {
                for row in [0, h / 2, h - 1] {
                    let a = read(
                        vm::layers::card_pa(card.id as usize)
                            + u64::from((sy + row) * 768 + sx + w / 2) * 4,
                    );
                    let b = read(physical(self.0) + u64::from((y + row) * PITCH + x + w / 2) * 4);
                    if a != b {
                        return Err(Error::Screen(x + w / 2, y + row, a, b));
                    }
                }
                break;
            }
        }
        Ok(())
    }
}
#[test]
fn card_edges() {
    for x in [-1200, -768, -767, -80, 0, 156, 1024, 1079, 1080] {
        for y in [-1600, -1566, -4, 372, 2080] {
            let c = Card { id: 3, x, y };
            if let Some((sx, sy, a, b, w, h)) = c.crop() {
                assert!(a + w <= 1080 && b + h <= 2400 && sx + w <= 768 && sy + h <= 1568);
                assert_eq!((b | sy | h) & 1, 0);
            }
            Stack(2, [Some(c); 4]).encode(&mut [0; WORDS], 214).unwrap();
        }
    }
}

// Alert sprites reuse the four recent-preview allocations, five per allocation.
// Both views have separate destination layers and invalidate each other's sources.
pub const TILE_BYTES: u32 = 960 * 198 * 4;
const _: () = assert!(5 * TILE_BYTES <= 768 * 1568 * 4 && TILE_BYTES % 256 == 0);
pub fn tile_pa(i: usize) -> u64 {
    vm::layers::card_pa(i / 5) + (i % 5) as u64 * TILE_BYTES as u64
}
#[derive(Clone, Copy, Default)]
pub struct Tile {
    pub id: u8,
    pub x: i32,
    pub y: u32,
}
#[derive(Clone, Copy)]
pub struct Notices(pub u8, pub [Option<Tile>; 10]);
impl Notices {
    pub(super) fn encode(self, buf: &mut [u32], seq: u32) -> Result<(), EncodeError> {
        if self.0 >= 3
            || self.1.iter().flatten().any(|t| {
                t.id >= 20
                    || t.y & 1 != 0
                    || t.y <= 282
                    || t.y >= 2280
                    || t.x <= -960
                    || t.x >= 1080
            })
        {
            return Err(EncodeError::InvalidSize2d);
        }
        let mut e = Encoder::new(buf);
        e.prepare_blit()?;
        for field in 0..2 {
            let dst = VA + self.0 as u32 * SIZE + field * PITCH * 4;
            e.write_registers(0x8c17, &[0x30, dst, 0, 136])?;
            e.write_registers(0x8405, &[240 << 16, 1079 | (1139 << 16)])?;
            e.write_registers(0x8c2c, &[0x18, 0x10, 0x0b, 255])?;
            e.wait_for_idle()?;
            e.blit_scale()?;
            e.wait_for_idle()?;
            e.write_registers(0x8c00, &[0xf03000, 0])?;
            for t in self.1.iter().rev().flatten() {
                let id = t.id as usize;
                let src =
                    vm::layers::card_va(id / 5) + (id % 5) as u32 * TILE_BYTES + field * 960 * 4;
                let x = t.x.max(0) as u32;
                let sx = (-t.x).max(0) as u32;
                let w = (960 - sx).min(1080 - x);
                let top = t.y.max(480);
                let bottom = (t.y + 198).min(2280);
                e.write_registers(
                    0x8400,
                    &[
                        0xf03000,
                        sx << 8,
                        (sx + w - 1) << 8,
                        (top - t.y) << 7,
                        ((bottom - t.y) / 2 - 1) << 8,
                    ],
                )?;
                e.write_registers(0xb4c0, &[0x500030, 960 | (99 << 15), src, 0, 120 << 9])?;
                e.write_registers(
                    0x8405,
                    &[x | (top << 15), (x + w - 1) | ((bottom / 2 - 1) << 16)],
                )?;
                e.wait_for_idle()?;
                e.blit_scale()?;
            }
            e.wait_for_idle()?;
            e.write_registers(0x8c00, &[0xf03080, 0x80041])?;
            e.write_registers(0x8400, &[0xf03080])?;
            let end = 321 * (field as usize + 1) - 17;
            if e.len() > end {
                return Err(EncodeError::Full);
            }
            while e.len() < end {
                e.nop()?;
            }
            finish_field(&mut e, Some(seq), field, 0)?;
        }
        Ok(())
    }
    pub(super) fn verify(self, read: &impl Fn(u64) -> u32) -> Result<(), Error> {
        if let Some(t) = self.1.iter().flatten().next() {
            let y = (t.y.max(480) + (t.y + 198).min(2280)) / 2;
            let x = ((t.x.max(0) + (t.x + 960).min(1080)) / 2) as u32;
            let a = read(
                tile_pa(t.id as usize) + u64::from((y - t.y) * 960 + (x as i32 - t.x) as u32) * 4,
            );
            let b = read(physical(self.0) + u64::from(y * PITCH + x) * 4);
            if a != b {
                return Err(Error::Screen(x, y, a, b));
            }
        }
        Ok(())
    }
}
#[test]
fn feed_capacity() {
    for y in [284, 480, 1124, 2278] {
        let t = Tile { id: 19, x: 60, y };
        let mut buf = [0; WORDS];
        Notices(2, [Some(t); 10]).encode(&mut buf, 123).unwrap();
        assert!(
            Notices(2, [Some(Tile { id: 20, ..t }); 10])
                .encode(&mut buf, 123)
                .is_err()
        );
    }
}
#[test]
fn notification_clip_both_edges() {
    for x in [-960, -959, -402, -1, 0, 60, 1010, 1079, 1080] {
        let t = Tile { id: 19, x, y: 284 };
        let batch = Notices(2, [Some(t); 10]);
        let encoded = batch.encode(&mut [0; WORDS], 123);
        if !(-959..1080).contains(&x) {
            assert!(encoded.is_err());
            continue;
        }
        encoded.unwrap();
        let col = (x.max(0) + (x + 960).min(1080)) / 2;
        let y = 481;
        let a = tile_pa(19) + ((y - 284) * 960 + (col - x) as u64) * 4;
        let b = physical(2) + (y * PITCH as u64 + col as u64) * 4;
        batch
            .verify(&|addr| {
                assert!(addr == a || addr == b);
                1
            })
            .unwrap();
    }
}
