//! FocalTech as an absolute pad for the fixed, mapped header area.
use super::{MAX_EXTRA, Pose};
#[cfg(test)]
use crate::focaltech::Contact;
#[cfg(not(test))]
use crate::input::focaltech::Contact;

#[derive(Default)]
pub struct Pad {
    primary: Option<u8>,
    last: Option<Pose>,
    pub presses: u32,
    pub peak: usize,
}

impl Pad {
    // Keep ownership across slot reordering. On release the logo stays put.
    pub fn update(&mut self, contacts: &[Contact]) -> Option<Pose> {
        self.peak = self.peak.max(contacts.len());
        let next = if let Some(first) = contacts.first() {
            if self.primary.is_none() {
                self.presses += 1;
            }
            let point = contacts
                .iter()
                .find(|c| Some(c.id) == self.primary)
                .unwrap_or(first);
            self.primary = Some(point.id);
            let x = (u32::from(point.x.min(1079)) * MAX_EXTRA + 539) / 1079;
            let y = ((u32::from(point.y.min(2399)) * 10 + 1199) / 2399) as i32 * 2 - 10;
            Pose {
                extra: MAX_EXTRA,
                x,
                offsets: [y; 3],
                swap: contacts.len() > 1,
            }
        } else {
            self.primary = None;
            Pose {
                swap: false,
                ..self.last?
            }
        };
        if self.last == Some(next) {
            return None;
        }
        self.last = Some(next);
        Some(next)
    }
}

#[cfg(not(test))]
pub fn run(mut render: impl FnMut(u32, Pose) -> Result<(), super::Error>) {
    use crate::{
        arch::aarch64::{drivers::touch, timer},
        fb_println,
        input::focaltech::MAX_CONTACTS,
    };
    fb_println!("[ .. ] V33 touch init");
    let id = match touch::initialize() {
        Ok(id) => id,
        Err(e) => {
            fb_println!("[STOP] Touch init {:?}", e);
            return;
        }
    };
    fb_println!("[ OK ] FT ID={:#x}. Touch anywhere for 45 s", id);
    fb_println!("Drag to move NOX. Two fingers swap colors");
    let mut pad = Pad::default();
    let mut samples = [Contact { id: 0, x: 0, y: 0 }; MAX_CONTACTS];
    let mut frames = 0;
    let freq = timer::ticks_per_sec();
    let start = timer::current_ticks();
    for _ in 0..2700 {
        let tick = timer::current_ticks();
        if tick.wrapping_sub(start) >= freq * 45 {
            break;
        }
        let count = match touch::poll(&mut samples) {
            Ok(n) => n,
            Err(e) => {
                fb_println!("[STOP] Touch poll {:?}", e);
                return;
            }
        };
        if let Some(state) = pad.update(&samples[..count]) {
            let sequence = super::motion::FRAMES + frames + 1;
            if let Err(e) = render(sequence, state) {
                fb_println!("[STOP] Pad seq={} {:x?}", sequence, e);
                return;
            }
            frames += 1;
        }
        while timer::current_ticks().wrapping_sub(tick) < freq / 60 {
            core::hint::spin_loop();
        }
    }
    if frames == 0 {
        fb_println!("[WARN] No touch observed. Pad untested");
    } else {
        fb_println!("[DONE] V33 touch verified frames={}", frames);
        fb_println!("Presses={} max contacts={}", pad.presses, pad.peak);
    }
}
