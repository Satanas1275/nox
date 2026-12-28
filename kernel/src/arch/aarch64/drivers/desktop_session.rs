//! Volatile launcher, test events and session lock. No persistent credentials.
use super::*;
pub(super) const DELAYS: [u64; 6] = [10, 20, 30, 60, 90, 180];
#[derive(Clone, Copy, Default)]
pub(super) struct Session {
    pub pin: [u8; 12],
    pub size: usize,
    pub entry: [u8; 12],
    pub len: usize,
    pub(super) pending: [u8; 12],
    pub(super) confirm: usize,
    pub message: &'static str,
    pub retry: u64,
    pub(super) failures: u8,
    pub delay: usize,
    pub blank: bool,
    pub wake_stats: Option<(u64, u64, u64)>,
    pub button_only: bool,
    pub sleep: bool,
    pub volume: u8,
    pub playing: bool,
    pub media: bool,
    pub notices: u64,

    pub buzz: bool,
    pub icons: [Option<Page>; 32],
    pub drag: Option<(Page, usize, usize)>,
    pub dock: [Page; 4],
    pub rev: u64,
}
impl Desk {
    pub fn invalidate(&mut self) {
        self.ui.rev = self.ui.rev.wrapping_add(1);
    }
    pub fn lock(&mut self) {
        self.ui.reset_entry();
        self.ui.drag = None;
        self.open(Locked);
        self.ui.sleep = false;
        self.ui.blank = true;
        self.invalidate();
    }
    pub fn code_tap(&mut self, x: usize, y: usize) {
        let locked = self.page == Locked;
        let s = &mut self.ui;
        if self.ms < s.retry {
            return;
        }
        if locked && s.size == 0 {
            if (1400..1660).contains(&y) {
                self.open(Home)
            }
            return;
        }
        let Some(i) = grid(x, y, 120, 890, 280, 290, 3, 4) else {
            return;
        };
        s.message = "";
        match i {
            9 => {
                s.len = s.len.saturating_sub(1);
                s.entry[s.len] = 0;
            }
            11 => {
                if s.len < 4 {
                    s.message = "4 chiffres minimum";
                    return;
                }
                if locked || s.size > 0 {
                    if s.len == s.size && s.entry == s.pin {
                        s.reset_entry();
                        s.failures = 0;
                        if locked {
                            self.open(Home)
                        } else {
                            s.pin.fill(0);
                            s.size = 0;
                            self.open(Security)
                        }
                    } else {
                        s.failures += 1;
                        s.entry.fill(0);
                        s.len = 0;
                        s.message = "Code incorrect";
                        if s.failures >= 5 {
                            s.failures = 0;
                            s.retry = self.ms + 30000;
                        }
                    }
                } else if s.confirm == 0 {
                    s.pending = s.entry;
                    s.confirm = s.len;
                    s.entry.fill(0);
                    s.len = 0;
                } else if s.len == s.confirm && s.pending == s.entry {
                    s.pin = s.entry;
                    s.size = s.len;
                    s.reset_entry();
                    self.open(Security)
                } else {
                    s.reset_entry();
                    s.message = "Codes differents"
                }
            }
            _ if s.len < 12 => {
                s.entry[s.len] = if i == 10 { 0 } else { i as u8 + 1 };
                s.len += 1;
            }
            _ => {}
        }
    }
    pub fn shortcut(&self, x: usize, y: usize) -> Option<Page> {
        match self.page {
            Home | Second if y >= 2020 => self
                .ui
                .dock
                .get(grid(x, y, 60, 2020, 240, 260, 4, 1)?)
                .copied(),
            Home | Second => self.ui.icons[self.cell(x, y)?],
            Library => {
                let (i, j) = Self::library_hit(x, y)?;
                let (list, n) = self.group(i);
                (j < n && j < 3).then_some(list[j])
            }
            Category => {
                let (list, n) = self.expanded();
                let j = grid(x, y, 60, 566, 240, 290, 4, 6)?;
                list[..n].get(j).copied()
            }
            Search => {
                let i = grid(x, y, 60, 350, 860, 152, 1, 6)? + self.scroll;
                let (list, n) = self.results();
                list[..n].get(i).copied()
            }
            _ => None,
        }
    }
    fn cell(&self, x: usize, y: usize) -> Option<usize> {
        let i = grid(x, y, 60, 740, 240, 286, 4, 4)?;
        Some(i + if self.page == Second { 16 } else { 0 })
    }
    pub fn drop_icon(&mut self) {
        let Some((app, x, y)) = self.ui.drag.take() else {
            return;
        };
        let old = self.ui.icons.iter().position(|v| *v == Some(app));
        if y >= 2020 {
            let i = x.saturating_sub(60).min(959) / 240;
            if let Some(j) = self.ui.dock.iter().position(|v| *v == app) {
                self.ui.dock.swap(i, j)
            } else {
                let replaced = self.ui.dock[i];
                self.ui.dock[i] = app;
                if let Some(j) = old {
                    self.ui.icons[j] =
                        (!self.ui.icons.contains(&Some(replaced))).then_some(replaced)
                }
            }
        } else if y < 260 && old.is_some() {
            self.ui.icons[old.unwrap()] = None;
        } else {
            let i = if self.page == Second { 16 } else { 0 }
                + x.saturating_sub(60).min(959) / 240
                + 4 * (y.saturating_sub(740) / 286).min(3);
            if let Some(j) = old {
                self.ui.icons.swap(j, i)
            } else if let Some(j) = self.ui.icons.iter().position(Option::is_none) {
                self.ui.icons.swap(i, j);
                self.ui.icons[i] = Some(app)
            }
        }
        self.invalidate();
    }
    pub fn count(&self) -> usize {
        (self.alerts.count_ones() + self.ui.notices.count_ones()) as usize
    }
    pub fn events(&self) -> impl Iterator<Item = usize> + 'static {
        let mask = (self.ui.notices << 4) | self.alerts as u64;
        (0..54).rev().filter(move |i| mask & (1u64 << i) != 0)
    }
    pub fn simulate(&mut self, i: usize) {
        match i {
            0 | 1 => {
                self.ui.notices = if i == 0 {
                    self.ui.notices | self.ui.notices.wrapping_add(1)
                } else {
                    (1 << 50) - 1
                } & ((1 << 50) - 1);
                self.feed = Default::default();
                self.ui.buzz = true;
            }
            2 => {
                if self.music.selected {
                    self.music.selected = false;
                    self.ui.playing = false;
                }
                self.ui.media = true;
                self.ui.playing = !self.ui.playing;
            }
            3 => self.ui.buzz = true,
            4 => self.open(Alerts),
            5 => {
                self.ui.notices = 0;
                self.feed = Default::default();
                self.music.selected = false;
                self.ui.media = false;
                self.ui.playing = false;
            }
            _ => {}
        }
    }
}
impl Session {
    pub fn reset_entry(&mut self) {
        self.entry.fill(0);
        self.pending.fill(0);
        self.len = 0;
        self.confirm = 0;
        self.message = "";
    }
    pub fn confirming(&self) -> bool {
        self.confirm > 0
    }
    pub fn idle_state(&self, ms: u64) -> (bool, bool) {
        let timeout = DELAYS[self.delay] * 1000;
        (ms >= timeout * 4 / 5, ms >= timeout)
    }
}
impl Desk {
    pub fn last_home(&self) -> Page {
        if self.ui.icons[16..].iter().any(Option::is_some) {
            Second
        } else {
            Home
        }
    }
    pub fn next_home(&self) -> Page {
        if self.last_home() == Second {
            Second
        } else {
            Library
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn enter(d: &mut Desk, keys: &[usize]) {
        for &k in keys.iter().chain([11].iter()) {
            d.tap(230 + k % 3 * 280, 990 + k / 3 * 290);
        }
    }
    #[test]
    fn pin_confirm_block_retry_unlock_and_remove() {
        let mut d = Desk::new();
        d.open(Settings);
        d.tap(320, 2170);
        assert_eq!(d.page, Security);
        d.tap(160, 840);
        assert_eq!(d.ui.idle_state(7999), (false, false));
        assert_eq!(d.ui.idle_state(8000), (true, false));
        assert_eq!(d.ui.idle_state(10000), (true, true));
        d.tap(500, 1400);
        enter(&mut d, &[1, 2, 3]);
        assert!(!d.ui.confirming());
        d.back();
        d.open(Code);
        let pin = [10, 1, 2, 3, 4, 5];
        enter(&mut d, &pin);
        enter(&mut d, &[0; 6]);
        assert_eq!(d.ui.size, 0);
        enter(&mut d, &pin);
        enter(&mut d, &pin);
        assert_eq!(d.page, Security);
        assert_eq!(d.ui.size, 6);
        d.lock();
        d.ui.blank = false;
        d.back();
        d.tap(80, 60);
        assert_eq!(d.page, Locked);
        for _ in 0..5 {
            enter(&mut d, &[0; 6]);
        }
        enter(&mut d, &pin);
        assert_eq!(d.page, Locked);
        d.tick(30000);
        enter(&mut d, &pin);
        assert_eq!(d.page, Home);
        d.open(Code);
        enter(&mut d, &pin);
        assert_eq!(d.ui.size, 0);
    }
    #[test]
    fn locked_gestures_never_preview_apps() {
        let mut d = Desk::new();
        d.lock();
        d.ui.blank = false;
        for (y, end) in [(12, 500), (2350, 1400), (600, 900)] {
            let mut input = Input::default();
            for y in [y, end] {
                input.update(&mut d, &[Contact { id: 0, x: 900, y }]);
                assert!(input.preview(&d).is_none());
            }
            input.update(&mut d, &[]);
            assert_eq!(d.page, Locked);
        }
    }
    #[test]
    fn long_press_preserves_catalog_and_dock() {
        let mut d = Desk::new();
        d.open(Search);
        let mut input = Input::default();
        let p = Contact {
            id: 0,
            x: 200,
            y: 1170,
        };
        input.update(&mut d, &[p]);
        d.tick(1999);
        input.update(&mut d, &[p]);
        assert_eq!(d.page, Search);
        d.tick(2000);
        input.update(&mut d, &[p]);
        assert_eq!(d.page, Home);
        let p = Contact { y: 900, ..p };
        input.update(&mut d, &[Contact { x: 1050, ..p }]);
        input.update(&mut d, &[p]);
        input.update(&mut d, &[]);
        assert_eq!(d.page, Second);
        assert_eq!(d.ui.icons[16], Some(Lab));
        assert!(d.results().0.contains(&Lab));
        assert_eq!(d.ui.dock, DOCK);
        d.ui.drag = Some((Lab, 200, 2150));
        d.drop_icon();
        assert_eq!(d.ui.icons[16], Some(Notes));
        assert_eq!(d.ui.dock[0], Lab);
    }
    #[test]
    fn event_batch_scroll_remove_and_clear() {
        let mut d = Desk::new();
        d.open(Lab);
        d.tap(200, 850);
        assert_eq!(d.count(), 51);
        assert!(d.ui.buzz);
        d.tap(300, 1100);
        assert!(d.ui.playing);
        d.open(Alerts);
        d.tick(700);
        d.tap(400, 545);
        assert_eq!(d.count(), 50);
        let mut input = Input::default();
        for y in [1300, 700] {
            input.update(&mut d, &[Contact { id: 0, x: 540, y }]);
        }
        input.update(&mut d, &[]);
        assert_eq!(d.feed.first(), 2);
        d.tap(820, 390);
        assert_eq!(d.count(), 0);
        assert_eq!(d.feed.first(), 0);
    }
    #[test]
    fn volume_independent_of_brightness() {
        let mut d = Desk::new();
        d.open(Quick);
        let mut i = Input::default();
        for y in [1240, 880] {
            assert_eq!(i.update(&mut d, &[Contact { id: 0, x: 910, y }]), None);
            assert!(i.preview(&d).is_none());
        }
        i.update(&mut d, &[]);
        assert_eq!((d.page, d.ui.volume, d.step), (Quick, 16, 3));
    }
}

// Contacts held across blanking must lift before the first tap.
#[derive(Default)]
pub(super) struct Wake {
    ready: bool,
    down: Option<(u64, u16, u16)>,
    first: Option<(u64, u16, u16)>,
}
impl Wake {
    const MAX_TAP: u64 = 360;
    const MAX_GAP: u64 = 650;
    pub fn at_blank(contacts: usize) -> Self {
        Self {
            ready: contacts == 0,
            ..Self::default()
        }
    }
    pub fn hz(&self, ms: u64) -> u64 {
        if self.down.is_some()
            || self
                .first
                .is_some_and(|(t, _, _)| ms.saturating_sub(t) <= Self::MAX_GAP)
        {
            90
        } else {
            60
        }
    }
    pub fn update(&mut self, ms: u64, points: &[Contact]) -> bool {
        match points {
            [] => {
                self.ready = true;
                if let Some((start, x, y)) = self.down.take() {
                    if ms.saturating_sub(start) > Self::MAX_TAP {
                        self.first = None;
                    } else if let Some((at, a, b)) = self.first.take()
                        && (25..=Self::MAX_GAP).contains(&start.saturating_sub(at))
                        && x.abs_diff(a) <= 240
                        && y.abs_diff(b) <= 240
                    {
                        *self = Self::default();
                        return true;
                    } else {
                        self.first = Some((ms, x, y))
                    }
                }
            }
            [p] if self.ready => {
                let (start, x, y) = *self.down.get_or_insert((ms, p.x, p.y));
                if ms.saturating_sub(start) > Self::MAX_TAP
                    || x.abs_diff(p.x) > 100
                    || y.abs_diff(p.y) > 100
                {
                    *self = Self::default()
                }
            }
            _ => *self = Self::default(),
        }
        false
    }
}
#[test]
fn first_poll_after_blank_can_start_a_tap() {
    let p = Contact {
        id: 0,
        x: 450,
        y: 1200,
    };
    for held in [0, 1, 2] {
        let mut w = Wake::at_blank(held);
        assert!(!w.update(1, &[p]));
        assert!(!w.update(70, &[]));
        assert!(!w.update(260, &[p]));
        assert_eq!(w.update(330, &[]), held == 0);
    }
}
#[test]
fn relaxed_double_tap() {
    let p = Contact {
        id: 0,
        x: 500,
        y: 500,
    };
    for gap in [12, 25, 90, 350, 480, 600, 650, 651, 900] {
        let mut w = Wake::default();
        assert_eq!(w.hz(0), 60);
        assert!(!w.update(0, &[p]));
        assert!(!w.update(40, &[]));
        assert!(!w.update(100, &[p]));
        assert!(!w.update(400, &[]));
        assert_eq!(w.hz(410), 90);
        assert!(!w.update(400 + gap, &[Contact { x: 680, ..p }]));
        assert_eq!(w.update(700 + gap, &[]), (25..=650).contains(&gap));
        assert_eq!(w.hz(700 + gap + 651), 60);
    }
}
#[test]
fn reject_hold_swipe_multitouch_and_distant_taps() {
    let p = Contact {
        id: 0,
        x: 500,
        y: 500,
    };
    for (t, points) in [
        (180, &[p, p][..]),
        (170, &[Contact { x: 720, ..p }]),
        (560, &[p]),
    ] {
        let mut w = Wake::default();
        assert!(!w.update(0, &[]));
        assert!(!w.update(100, &[p]));
        assert!(!w.update(t, points));
        assert!(!w.update(t + 30, &[]));
        assert!(!w.update(t + 140, &[p]));
        assert!(!w.update(t + 220, &[]));
    }
    let mut w = Wake::default();
    for x in [500, 950] {
        assert!(!w.update(x, &[]));
        assert!(!w.update(x + 50, &[Contact { x: x as u16, ..p }]));
        assert!(!w.update(x + 130, &[]));
    }
}
#[test]
fn category_and_wake_setting() {
    let mut d = Desk::new();
    d.open(Library);
    d.tap(410, 1250);
    assert_eq!(d.page, Category);
    let (a, n) = d.expanded();
    assert_eq!(&a[..n], &[Calc, Watch, Settings, Lab]);
    d.tap(167, 600);
    assert_eq!(d.page, Calc);
    d.back();
    assert_eq!(d.page, Category);
    d.back();
    assert_eq!(d.page, Library);
    d.open(Security);
    d.tap(700, 1980);
    assert!(d.ui.button_only);
    d.tap(700, 1980);
    assert!(!d.ui.button_only);
}
