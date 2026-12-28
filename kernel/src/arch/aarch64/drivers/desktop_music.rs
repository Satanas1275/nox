//! Mono S16LE, 24 kHz. A clocked preview until the ADSP sink exists.
use super::*;
#[path = "desktop_pcm.rs"]
mod pcm;
pub use pcm::{LENGTH, sample};
#[derive(Default, Copy, Clone)]
pub struct Player {
    pub selected: bool,
    pub ms: u64,
}
// Feed the preview meter with the same frames as the Linux test sink.
pub fn peak(start: u64, end: u64, volume: u8) -> usize {
    let mut buf = [[0; 2]; 96];
    let mut peak = 0;
    let mut pos = start as usize * 48;
    while pos < end as usize * 48 {
        let n = (end as usize * 48 - pos).min(buf.len());
        let frames = pcm::render(pos, volume, &mut buf[..n]);
        if frames == 0 {
            break;
        }
        for pair in &buf[..frames] {
            peak = peak.max(pair[0].unsigned_abs() as usize)
        }
        pos += frames;
    }
    peak
}
// Approximate the mean magnitude using a bounded sample count per bar.
// The kernel has no CPU data cache while painting this desktop.
pub fn bar(i: u64) -> usize {
    let n = LENGTH as usize * 24;
    if n == 0 {
        return 4;
    }
    let sum: usize = (0..128)
        .map(|k| {
            let idx = (i as usize * 128 + k) * n / (96 * 128);
            sample(idx, 16).unwrap_or_default().unsigned_abs() as usize
        })
        .sum();
    (sum / (128 * 48)).min(238) + 4
}
impl Desk {
    pub fn advance_music(&mut self, delta: u64) {
        if self.music.selected && self.ui.playing {
            self.seek_music(self.music.ms.saturating_add(delta));
        }
    }
    fn seek_music(&mut self, ms: u64) {
        self.music.ms = ms.min(LENGTH);
        if self.music.selected && self.music.ms == LENGTH {
            self.ui.playing = false;
        }
    }
    pub fn scrub(&mut self, x: usize) {
        self.seek_music(LENGTH * x.clamp(90, 990).saturating_sub(90) as u64 / 900)
    }
    pub fn music_tap(&mut self, x: usize, y: usize) {
        if LENGTH == 0 {
            return;
        }
        match (x, y) {
            (60..=1020, 1330..=1530) => self.scrub(x),
            (60..=348, 1620..=1870) => self.seek_music(self.music.ms.saturating_sub(10000)),
            (732..=1020, 1620..=1870) => self.seek_music(self.music.ms + 10000),
            (375..=705, 1620..=1870) => {
                if self.music.ms >= LENGTH {
                    self.music.ms = 0
                }
                self.ui.playing = !self.music.selected || !self.ui.playing;
                self.music.selected = true;
                self.ui.media = true;
            }
            _ => {}
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview() {
        let mut d = Desk::new();
        d.open(Music);
        d.tap(540, 1760);
        assert_eq!(d.ui.playing, LENGTH > 0);
        if LENGTH == 0 {
            return;
        }
        assert_eq!(sample(LENGTH as usize * 24 + 24, 16), None);
        assert_eq!(peak(0, 200, 0), 0);
        d.tick(500);
        assert_eq!(d.music.ms, 500);
        d.open(Quick);
        d.tap(770, 700);
        d.tick(800);
        assert_eq!(d.music.ms, 500);
        d.tap(770, 700);
        d.scrub(540);
        assert_eq!(d.music.ms, LENGTH / 2);
        d.tick(LENGTH + 1000);
        assert!(!d.ui.playing);
        d.tap(770, 700);
        assert_eq!(d.music.ms, 0);
    }
}
