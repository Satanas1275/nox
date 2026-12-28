//! Notification motion in physical pixels. Keep event identities across removals.
use super::*;
pub const ROW: i32 = 278;
#[derive(Clone, Copy, Default)]
pub(super) struct Feed {
    pub pos: i32,
    start: Option<i32>,
    last: u64,
    velocity: i32,
    pub exit: Option<Exit>,
    pub opened: u64,
}
#[derive(Clone, Copy)]
pub(super) struct Exit {
    pub at: u64,
    pub mask: u64,
    pub pos: i32,
    pub item: Option<usize>,
}
impl Feed {
    pub fn first(&self) -> usize {
        (self.pos.max(0) / ROW) as usize
    }
    pub fn begin(&mut self, ms: u64) {
        self.start = Some(self.pos);
        self.velocity = 0;
        self.last = ms;
        self.exit = None;
    }
    pub fn drag(&mut self, dy: i32, ms: u64, max: i32) {
        let Some(start) = self.start else { return };
        let raw = start - dy;
        let edge = raw.clamp(0, max);
        let pos = edge + (raw - edge) / 5;
        let dt = ms.saturating_sub(self.last).max(1) as i32;
        if pos != self.pos {
            let sample = ((pos - self.pos) * 1000 / dt).clamp(-4900, 4900);
            self.velocity = if self.velocity.signum() == sample.signum() {
                (2 * self.velocity + sample) / 3
            } else {
                sample
            };
            self.last = ms;
            self.pos = pos;
        }
    }
    pub fn release(&mut self, ms: u64) {
        if ms.saturating_sub(self.last) > 85 {
            self.velocity = 0
        }
        self.start = None;
    }
    pub fn advance(&mut self, ms: u64, dt: u64, max: i32) {
        if self.exit.is_some_and(|e| ms.saturating_sub(e.at) >= 400) {
            self.exit = None;
        }
        if self.start.is_some() || dt == 0 {
            return;
        }
        let mut left = dt.min(100) as i32;
        while left > 0 {
            let t = left.min(16);
            left -= t;
            let edge = self.pos.clamp(0, max);
            if edge != self.pos {
                self.velocity = 0;
                let dx = edge - self.pos;
                self.pos += dx.signum() * ((dx.abs() * t + 57) / 58);
            } else {
                self.pos += self.velocity * t / 1000;
                self.velocity = self.velocity * (165 - t) / 165;
                if self.velocity.abs() < 80 {
                    self.velocity = 0
                }
            }
        }
    }
}
impl Desk {
    pub fn scroll_limit(&self) -> i32 {
        self.count().saturating_sub(6) as i32 * ROW
    }
    pub fn dismiss(&mut self, item: Option<usize>) {
        let mask = (self.ui.notices << 4) | self.alerts as u64;
        if mask == 0 {
            return;
        }
        self.feed.exit = Some(Exit {
            at: self.ms,
            mask,
            pos: self.feed.pos,
            item,
        });
        self.feed.velocity = 0;
        match item {
            None => {
                self.alerts = 0;
                self.ui.notices = 0;
            }
            Some(bit) if bit < 4 => self.alerts &= !(1 << bit),
            Some(bit) => self.ui.notices &= !(1 << (bit - 4)),
        }
        self.feed.pos = self.feed.pos.clamp(0, self.scroll_limit());
    }
}
// Compress the bottom of the list into a pile. Front cards cover older ones.
pub fn top(y: i32) -> i32 {
    if y <= 1900 {
        y
    } else {
        1900 + (y - 1900).min(1024) / 16
    }
}
pub fn spring(ms: u64) -> i32 {
    let t = ms.min(320) as i32;
    if t < 200 {
        (200 - t).pow(3) / 40000 - 9
    } else {
        -9 * (320 - t).pow(2) / 14400
    }
}
