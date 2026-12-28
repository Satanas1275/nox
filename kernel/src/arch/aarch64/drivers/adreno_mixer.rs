//! A small retained RGB control panel. All geometry is in panel-local pixels.
use super::{EncodeError, Encoder, Error, Frame, STRIDE, WORDS, finish_field, vm};
#[cfg(test)]
use crate::focaltech::Contact;
#[cfg(not(test))]
use crate::input::focaltech::Contact;

const X: u32 = 60;
const Y: u32 = 1120;
const W: u32 = 960;
const H: u32 = 160;
const TRACK: u32 = 392;
const SPAN: u32 = 360;
const SURROUND: u32 = 0xff0b1018;
const BASE: u32 = 0xff131c29;
const WHITE: u32 = 0xffeef4ff;
const COLORS: [u32; 3] = [0xffff526e, 0xff47df95, 0xff508cff];
const _: () = assert!(
    (Y * STRIDE + X) * 4 / 4096 == vm::MIX_FIRST
        && ((Y + H - 1) * STRIDE + X + W - 1) * 4 / 4096 == vm::MIX_LAST
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mixer {
    rgb: [u8; 3],
    selected: usize,
}
impl Default for Mixer {
    fn default() -> Self {
        Self {
            rgb: [64, 224, 176],
            selected: 0,
        }
    }
}

#[derive(Default)]
pub struct Controls {
    pub state: Mixer,
    // Capture even touches outside controls until release, to avoid accidental taps.
    owner: Option<u8>,
    dragging: bool,
}
impl Controls {
    pub fn update(&mut self, contacts: &[Contact]) -> bool {
        let old = self.state;
        let Some(first) = contacts.first() else {
            self.owner = None;
            self.dragging = false;
            return false;
        };
        let p = if let Some(id) = self.owner {
            let Some(point) = contacts.iter().find(|c| c.id == id) else {
                return false;
            };
            point
        } else {
            self.owner = Some(first.id);
            let x = u32::from(first.x).wrapping_sub(X);
            let y = u32::from(first.y).wrapping_sub(Y);
            if x < W && y < H {
                match x {
                    0..=335 => self.state.selected = (x / 112) as usize,
                    352..=791 => self.dragging = true,
                    800..=959 => self.state = Mixer::default(),
                    _ => {}
                }
            }
            first
        };
        if self.dragging {
            let distance = u32::from(p.x).saturating_sub(X + TRACK).min(SPAN);
            self.state.rgb[self.state.selected] = ((distance * 255 + SPAN / 2) / SPAN) as u8;
        }
        self.state != old
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Rect(pub u32, pub u32, pub u32, pub u32, pub u32);
impl Mixer {
    pub fn color(self) -> u32 {
        u32::from_be_bytes([255, self.rgb[0], self.rgb[1], self.rgb[2]])
    }
    fn layout(self) -> [Rect; 23] {
        let mut r = [Rect(0, 0, W, H, BASE); 23];
        for i in 0..3 {
            let x = i as u32 * 112 + 12;
            let w = 2 + u32::from(self.rgb[i]) * 70 / 255;
            r[1 + 4 * i..5 + 4 * i].copy_from_slice(&[
                Rect(
                    x,
                    18,
                    96,
                    124,
                    if i == self.selected {
                        WHITE
                    } else {
                        0xff324153
                    },
                ),
                Rect(x + 4, 22, 88, 116, BASE),
                Rect(x + 12, 30, 72, 76, COLORS[i]),
                Rect(x + 12, 118, w, 8, COLORS[i]),
            ]);
        }
        let accent = COLORS[self.selected];
        let n = (u32::from(self.rgb[self.selected]) * SPAN + 127) / 255;
        let cx = TRACK + n;
        r[13..].copy_from_slice(&[
            Rect(352, 18, 440, 124, 0xff0d1521),
            Rect(TRACK - 4, 72, SPAN + 8, 16, 0xff334558),
            Rect(TRACK - 4, 72, n + 4, 16, accent),
            Rect(cx - 20, 40, 40, 80, WHITE),
            Rect(cx - 14, 46, 28, 68, accent),
            Rect(cx - 2, 64, 4, 32, WHITE),
            Rect(812, 12, 136, 136, WHITE),
            Rect(816, 16, 128, 128, BASE),
            Rect(822, 22, 116, 116, self.color()),
            Rect(830, 30, 20, 4, WHITE),
        ]);
        r
    }
}

impl Frame for Mixer {
    fn encode(self, buf: &mut [u32], sequence: u32) -> Result<(), EncodeError> {
        Panel(self.layout(), true).encode(buf, sequence)
    }
    fn verify(self, read: &impl Fn(u64) -> u32) -> Result<(), Error> {
        Panel(self.layout(), true).verify(read)
    }
}

#[derive(Clone, Copy)]
pub struct Panel(pub(super) [Rect; 23], pub(super) bool);
impl Frame for Panel {
    fn encode(self, buf: &mut [u32], sequence: u32) -> Result<(), EncodeError> {
        encode_rects(
            buf,
            sequence,
            self.0,
            vm::MIX_IOVA + (Y * STRIDE + X) * 4 - vm::MIX_FIRST * 4096,
            W,
            H,
        )
    }
    fn verify(self, read: &impl Fn(u64) -> u32) -> Result<(), Error> {
        let rects = self.0;
        let mut row = [SURROUND; W as usize + 8];
        for y in Y - 4..Y + H + 4 {
            // Interactive updates retain the whole border and two central
            // scan lines (one per field), with full checks on periodic frames.
            let sampled = !self.1 && (Y..Y + H).contains(&y) && ![Y + 80, Y + 81].contains(&y);
            if sampled {
                for x in (X - 4..X).chain(X + W..X + W + 4) {
                    let got = read(0x5c000000 + u64::from((y * STRIDE + x) * 4));
                    if got != SURROUND {
                        return Err(Error::Screen(x, y, SURROUND, got));
                    }
                }
                continue;
            }
            row.fill(SURROUND);
            for Rect(x, top, w, h, color) in rects {
                if (Y + top..Y + top + h).contains(&y) {
                    row[(x + 4) as usize..(x + 4 + w) as usize].fill(color);
                }
            }
            for (j, &want) in row.iter().enumerate() {
                let x = X - 4 + j as u32;
                let got = read(0x5c000000 + u64::from((y * STRIDE + x) * 4));
                if got != want {
                    return Err(Error::Screen(x, y, want, got));
                }
            }
        }
        Ok(())
    }
}

#[cfg(not(any(test, feature = "rpm_gpu_system_probe")))]
pub fn run(mut render: impl FnMut(u32, Mixer) -> Result<(), Error>) {
    use crate::{
        arch::aarch64::{
            drivers::{fb_console, touch},
            timer,
        },
        fb_println,
        input::focaltech::MAX_CONTACTS,
    };
    fb_println!("[ .. ] V34 mixer");
    if let Err(e) = touch::initialize() {
        fb_println!("[STOP] FT {:?}", e);
        return;
    }
    fb_console::mixer_screen();
    let mut pad = Controls::default();
    let mut contacts = [Contact { id: 0, x: 0, y: 0 }; MAX_CONTACTS];
    let mut frames = 0;
    let freq = timer::ticks_per_sec();
    let start = timer::current_ticks();
    for _ in 0..2700 {
        let tick = timer::current_ticks();
        if tick.wrapping_sub(start) >= freq * 60 {
            break;
        }
        let n = match touch::poll(&mut contacts) {
            Ok(n) => n,
            Err(e) => {
                fb_println!("[STOP] Touch {:?}", e);
                return;
            }
        };
        if pad.update(&contacts[..n]) || frames == 0 {
            if let Err(e) = render(super::motion::FRAMES + frames + 1, pad.state) {
                fb_println!("[STOP] Mixer frame {} {:x?}", frames, e);
                return;
            }
            fb_console::mixer_value(pad.state.color(), pad.state.selected);
            frames += 1;
        }
        while timer::current_ticks().wrapping_sub(tick) < freq / 45 {
            core::hint::spin_loop();
        }
    }
    fb_println!(
        "[DONE] V34 mixer frames={} RGB={:06x}",
        frames,
        pad.state.color() & 0xffffff
    );
}

fn encode_rects(
    buf: &mut [u32],
    sequence: u32,
    rects: [Rect; 23],
    base: u32,
    width: u32,
    height: u32,
) -> Result<(), EncodeError> {
    let mut e = Encoder::new(buf);

    let pitch = if base >= 0x42000000 { 1088 } else { STRIDE };
    for field in 0..2 {
        let addr = base + field * pitch * 4;
        let offset = (addr & 255) / 4;
        e.write_registers(0x8c17, &[0x30, addr & !255, 0, pitch / 8])?;
        for Rect(x, y, w, h, color) in rects {
            if w == 0
                || h == 0
                || w > width
                || h > height
                || x > width - w
                || y > height - h
                || (y | h) & 1 != 0
            {
                return Err(EncodeError::InvalidSize2d);
            }
            e.write_registers(
                0x8405,
                &[
                    (offset + x) | ((y / 2) << 16),
                    (offset + x + w - 1) | (((y + h) / 2 - 1) << 16),
                ],
            )?;
            e.write_registers(0x8c2c, &color.to_le_bytes().map(u32::from))?;
            e.wait_for_idle()?;
            e.blit_scale()?;
        }
        finish_field(&mut e, Some(sequence), field, 0)?;
    }
    if e.len() != WORDS {
        return Err(EncodeError::Full);
    }
    Ok(())
}

#[cfg(feature = "rpm_gpu_desktop_probe")]
#[derive(Clone, Copy)]
pub enum DesktopFrame {
    Paint(u8, Panel),
    Bars(u8, Panel),
    Present(blit::Scene),
    Cards(blit::Stack),
    Notices(blit::Notices),
    Clear(Panel),
    Controls(Panel),
}

#[cfg(feature = "rpm_gpu_desktop_probe")]
impl Frame for DesktopFrame {
    fn encode(self, buf: &mut [u32], sequence: u32) -> Result<(), EncodeError> {
        match self {
            Self::Notices(cards) => cards.encode(buf, sequence),
            Self::Cards(cards) => cards.encode(buf, sequence),
            Self::Present(s) => s.encode(buf, sequence),
            Self::Paint(slot, p) | Self::Bars(slot, p) if slot < 3 => encode_rects(
                buf,
                sequence,
                p.0,
                vm::layers::VA + u32::from(slot) * vm::layers::SIZE,
                1080,
                2400,
            ),
            Self::Paint(..) | Self::Bars(..) => Err(EncodeError::InvalidSize2d),
            Self::Controls(p) => p.encode(buf, sequence),
            Self::Clear(p) => encode_rects(buf, sequence, p.0, 0x40400000, 1080, 2400),
        }
    }
    fn verify(self, read: &impl Fn(u64) -> u32) -> Result<(), Error> {
        if let Self::Notices(cards) = self {
            return cards.verify(read);
        }
        if let Self::Cards(cards) = self {
            return cards.verify(read);
        }
        if let Self::Bars(..) = self {
            return Ok(());
        }
        if let Self::Present(s) = self {
            return s.verify(read);
        }
        if let Self::Paint(slot, p) = self {
            for Rect(x, y, w, h, col) in p.0[1..].iter().copied() {
                for row in [y, y + h - 1] {
                    let got =
                        read(vm::layers::physical(slot) + u64::from(row * 1088 + x + w / 2) * 4);
                    if got != col {
                        return Err(Error::Screen(x + w / 2, row, col, got));
                    }
                }
            }
            return Ok(());
        }
        if let Self::Controls(p) = self {
            return p.verify(read);
        }
        if let Self::Clear(panel) = self {
            for Rect(x, y, w, h, expected) in panel.0[1..].iter().copied() {
                for row in [y, y + h - 1] {
                    let col = x + w / 2;
                    let got = read(0x5c000000 + u64::from(row * 1080 + col) * 4);
                    if got != expected {
                        return Err(Error::Screen(col, row, expected, got));
                    }
                }
            }
        }
        for y in 0..2400 {
            for x in [0, 1079] {
                let got = read(0x5c000000 + u64::from(y * 1080u32 + x) * 4);
                if got != SURROUND {
                    return Err(Error::Screen(x, y, SURROUND, got));
                }
            }
        }
        Ok(())
    }
}

#[cfg(feature = "rpm_gpu_desktop_probe")]
#[path = "desktop_blit.rs"]
pub mod blit;
