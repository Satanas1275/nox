//! Single-session Topaz desktop. All application state stays in RAM.
use super::{Charge, Contact, Gauge, Gesture};
#[path = "desktop_view.rs"]
mod view;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Page {
    #[default]
    Home,
    Calc,
    Notes,
    Watch,
    Power,
    Recent,
    Alerts,
    Quick,
    Library,
    Search,
    Focus,
    Radio,
    About,
    Countdown,
}
use Page::*;
const APPS: [Page; 8] = [Calc, Notes, Watch, Power, Focus, Countdown, Radio, About];
const DOCK: [Page; 4] = [Notes, Calc, Watch, Quick];
const GROUPS: [[Page; 2]; 6] = [
    [Watch, Notes],
    [Countdown, About],
    [Calc, Power],
    [Radio, About],
    [Notes, Focus],
    [Watch, Countdown],
];
const MODES: [&str; 4] = ["Normal", "Travail", "Repos", "Ne pas deranger"];
impl Page {
    fn name(self) -> &'static str {
        match self {
            Home => "Accueil",
            Calc => "Calcul",
            Notes => "Notes",
            Watch => "Chrono",
            Power => "Energie",
            Recent => "Recents",
            Alerts => "Notifications",
            Quick => "Commandes",
            Library => "Bibliotheque",
            Search => "Recherche",
            Focus => "Concentration",
            Radio => "Reseaux",
            About => "A propos",
            Countdown => "Minuteur",
        }
    }
}
fn section(name: &str) -> u8 {
    let c = name.bytes().next().unwrap_or(0).to_ascii_uppercase();
    if c.is_ascii_uppercase() { c - b'A' } else { 26 }
}

const KEYS: &[u8] = b"789/456*123-C0=+";
const LETTERS: &[u8] = b"AZERTYUIOPQSDFGHJKLMWXCVBN.,?!";

#[derive(Default, Clone, Copy, PartialEq, Eq)]
struct Calculator {
    value: i64,
    lhs: i64,
    op: u8,
    replace: bool,
    error: bool,
}
impl Calculator {
    fn key(&mut self, k: u8) {
        if k == b'C' || self.error {
            *self = Self::default();
            if !k.is_ascii_digit() {
                return;
            }
        }
        if k.is_ascii_digit() {
            let n = if self.replace { 0 } else { self.value };
            self.replace = false;
            if n < 1_000_000_000 {
                self.value = n * 10 + i64::from(k - b'0');
            }
            return;
        }
        if !self.replace && self.op != 0 {
            let v = self.value;
            let result = match self.op {
                b'+' => self.lhs.checked_add(v),
                b'-' => self.lhs.checked_sub(v),
                b'*' => self.lhs.checked_mul(v),
                _ => self.lhs.checked_div(v),
            };
            match result {
                Some(n) if n.unsigned_abs() < 10_000_000_000 => self.value = n,
                _ => {
                    self.error = true;
                    return;
                }
            }
        }
        self.lhs = self.value;
        self.replace = true;
        self.op = if k == b'=' { 0 } else { k };
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
struct WatchState {
    start: Option<u64>,
    accumulated: u64,
}
impl WatchState {
    fn time(self, ms: u64) -> u64 {
        self.accumulated + self.start.map_or(0, |t| ms.saturating_sub(t))
    }
    fn toggle(&mut self, ms: u64) {
        if self.start.is_some() {
            self.accumulated = self.time(ms);
            self.start = None;
        } else {
            self.start = Some(ms);
        }
    }
}

#[derive(Default)]
struct Desk {
    page: Page,
    under: Page,
    under_origin: Page,
    recent: [Option<Page>; 8],
    origin: Page,
    entered: u64,
    query: [u8; 20],
    qlen: usize,
    scroll: usize,
    focus: usize,
    deadline: Option<u64>,
    minutes: u8,
    last_draw_ms: u64,
    last_poll_ms: u64,
    calc: Calculator,
    note: [[u8; 24]; 6],
    len: usize,
    watch: WatchState,
    gauge: Option<Gauge>,
    charge: Option<Charge>,
    alerts: u8,
    step: u8,
    sent: bool,
    fault: bool,
    ms: u64,
    gpu_temp: Option<i16>,
}
impl Desk {
    fn new() -> Self {
        Self {
            step: 3,
            minutes: 5,
            alerts: 1,
            ..Self::default()
        }
    }
    fn open(&mut self, p: Page) {
        if matches!(p, Quick | Alerts) && !matches!(self.page, Quick | Alerts) {
            self.under = self.page;
            self.under_origin = self.origin;
            // Do not build cycles by reopening controls from a detail card.
            if self.origin == Quick && APPS.contains(&self.page) {
                self.under_origin = Home;
            }
        }
        if p == Search {
            self.qlen = 0;
            self.scroll = 0;
        }
        if APPS.contains(&p) {
            self.origin = match self.page {
                Quick | Search | Library | Recent => self.page,
                _ => Home,
            };
            let index = self
                .recent
                .iter()
                .position(|v| *v == Some(p))
                .unwrap_or(self.recent.len() - 1);
            self.recent[..=index].rotate_right(1);
            self.recent[0] = Some(p);
        }
        self.entered = self.ms;
        self.page = p;
    }
    fn back(&mut self) {
        let target = match self.page {
            Quick | Alerts => {
                self.origin = self.under_origin;
                self.under
            }
            Search => Library,
            p if APPS.contains(&p) => self.origin,
            _ => Home,
        };
        self.page = target;
        self.entered = self.ms;
    }
    fn results(&self) -> ([Page; 8], usize) {
        let mut list = APPS;
        list.sort_unstable_by_key(|p| (section(p.name()), p.name()));
        let mut count = 0;
        for app in list {
            if self.qlen == 0
                || app
                    .name()
                    .as_bytes()
                    .windows(self.qlen)
                    .any(|s| s.eq_ignore_ascii_case(&self.query[..self.qlen]))
            {
                list[count] = app;
                count += 1;
            }
        }
        (list, count)
    }
    fn jump(&mut self, y: usize) {
        let (list, n) = self.results();
        let k = ((y.saturating_sub(330) / 36).min(26)) as u8;
        self.scroll = list[..n]
            .iter()
            .position(|p| section(p.name()) >= k)
            .unwrap_or(n.saturating_sub(1));
    }
    fn tick(&mut self, ms: u64) {
        self.ms = ms;
        if self.deadline.is_some_and(|end| ms >= end) {
            self.deadline = None;
            self.alerts |= 8;
        }
    }
    fn group(&self, i: usize) -> [Page; 2] {
        if i != 0 {
            return GROUPS[i];
        }
        let first = self.recent[0].unwrap_or(Watch);
        [
            first,
            self.recent[1].unwrap_or(if first == Notes { Watch } else { Notes }),
        ]
    }
    fn readings(&mut self, g: Option<Gauge>, c: Option<Charge>) {
        if self.charge.is_none() && c.is_some_and(|s| s.online) {
            self.alerts |= 2;
        }
        if let (Some(a), Some(b)) = (self.charge, c) {
            if a.online != b.online {
                self.alerts |= 2;
            }
        }
        if g.is_some_and(|v| v.percent <= 15) && !self.gauge.is_some_and(|v| v.percent <= 15) {
            self.alerts |= 4;
        }
        self.gauge = g;
        self.charge = c;
    }
    fn tap(&mut self, x: usize, y: usize) {
        if y < 160 {
            self.open(if x < 540 { Alerts } else { Quick });
            return;
        }
        if y >= 2190 {
            return;
        }
        if matches!(self.page, Home | Library) && y >= 1930 {
            if let Some(i) = grid(x, y, 60, 1930, 240, 260, 4, 1) {
                self.open(DOCK[i]);
            }
            return;
        }
        match self.page {
            Home => {
                if let Some(p) = grid(x, y, 40, 208, 250, 264, 4, 6).and_then(|i| APPS.get(i)) {
                    self.open(*p)
                } else if y >= 1770 {
                    self.open(Library)
                }
            }
            Library => {
                if y < 420 {
                    self.open(Search)
                } else if let Some(i) = grid(x, y, 60, 430, 490, 456, 2, 3) {
                    self.open(self.group(i)[usize::from((x - 60) % 490 >= 235)]);
                }
            }
            Search => {
                if y < 325 && x >= 825 {
                    self.open(Library)
                } else if y < 1302 && x >= 963 {
                    self.jump(y)
                } else if let Some(i) = grid(x, y, 60, 350, 860, 152, 1, 6) {
                    let (list, n) = self.results();
                    if self.scroll + i < n {
                        self.open(list[self.scroll + i])
                    }
                } else if let Some(i) = grid(x, y, 40, 1370, 100, 168, 10, 3) {
                    if self.qlen < self.query.len() {
                        self.query[self.qlen] = LETTERS[i];
                        self.qlen += 1;
                        self.scroll = 0;
                    }
                } else if (1880..2080).contains(&y) {
                    if x >= 700 {
                        self.qlen = self.qlen.saturating_sub(1);
                    } else if self.qlen < 20 {
                        self.query[self.qlen] = b' ';
                        self.qlen += 1;
                    }
                    self.scroll = 0;
                }
            }
            Recent => {
                if let Some(i) = grid(x, y, 60, 440, 488, 398, 2, 4) {
                    if let Some(p) = self.recent[i] {
                        self.open(p)
                    }
                }
            }
            Focus => {
                if let Some(i) = grid(x, y, 60, 480, 960, 270, 1, 4) {
                    self.focus = i;
                }
            }
            Radio | About => {}
            Countdown => {
                if (1040..1270).contains(&y) && self.deadline.is_none() {
                    if x < 540 {
                        self.minutes = self.minutes.saturating_sub(1).max(1)
                    } else {
                        self.minutes = (self.minutes + 1).min(99)
                    }
                }
                if (1390..1630).contains(&y) {
                    self.deadline = if self.deadline.is_some() {
                        None
                    } else {
                        self.alerts &= !8;
                        Some(self.ms + 60000 * self.minutes as u64)
                    };
                }
            }
            Calc => {
                if let Some(i) = grid(x, y, 60, 820, 240, 300, 4, 4) {
                    self.calc.key(KEYS[i]);
                }
            }
            Notes => {
                if let Some(i) = grid(x, y, 40, 1300, 100, 180, 10, 3) {
                    self.push(LETTERS[i]);
                } else if (1840..2020).contains(&y) && (40..1040).contains(&x) {
                    if x < 740 {
                        self.push(b' ')
                    } else {
                        self.len = self.len.saturating_sub(1);
                    }
                }
            }
            Watch => {
                if let Some(i) = grid(x, y, 60, 1220, 480, 240, 2, 1) {
                    if i == 0 {
                        self.watch.toggle(self.ms)
                    } else {
                        self.watch = WatchState::default()
                    }
                }
            }
            Alerts => {
                if (322..485).contains(&y) && x > 735 {
                    self.alerts = 0;
                } else if let Some(i) = grid(x, y, 60, 510, 960, 278, 1, 4) {
                    if let Some(bit) = (0..4).rev().filter(|b| self.alerts & (1 << b) != 0).nth(i) {
                        self.alerts &= !(1 << bit);
                    }
                }
            }
            Quick => {
                if let Some(i) = grid(x, y, 60, 420, 490, 460, 2, 1) {
                    self.open([Radio, Power][i]);
                } else if let Some(i) = grid(x, y, 60, 1480, 490, 374, 2, 1) {
                    self.open([Focus, Countdown][i]);
                }
            }
            Power => {}
        }
    }
    fn push(&mut self, c: u8) {
        if self.len < 144 {
            self.note[self.len / 24][self.len % 24] = c;
            self.len += 1;
        }
    }
    fn slider(&self) -> bool {
        matches!(self.page, Quick | Power)
    }
}

fn grid(
    x: usize,
    y: usize,
    left: usize,
    top: usize,
    w: usize,
    h: usize,
    cols: usize,
    rows: usize,
) -> Option<usize> {
    let x = x.checked_sub(left)?;
    let y = y.checked_sub(top)?;
    if x >= cols * w || y >= rows * h || x % w >= w - 10 || y % h >= h - 12 {
        return None;
    }
    Some(y / h * cols + x / w)
}

#[derive(Default)]
struct Input {
    track: Option<(Contact, Contact)>,
    blocked: bool,
    slider: Gesture,
    down: u64,
    moved: u64,
    anchor: u16,
}
impl Input {
    fn update(&mut self, d: &mut Desk, points: &[Contact]) -> Option<u8> {
        if points.is_empty() {
            self.slider = Gesture::default();
            self.blocked = false;
            let (a, b) = self.track.take()?;
            let dx = i32::from(b.x) - i32::from(a.x);
            let dy = i32::from(b.y) - i32::from(a.y);
            let middle = (160..2190).contains(&a.y);
            if a.y >= 2190 && dy < -150 && dx.abs() < 250 {
                let duration = d.ms.saturating_sub(self.down);
                let paused = d.ms.saturating_sub(self.moved) >= 110;
                let slow = duration >= 380 && (-dy as u64) * 1000 < duration * 1300;
                d.open(if paused || slow { Recent } else { Home });
            } else if a.y < 160 && dy > 160 {
                d.open(if a.x < 540 { Alerts } else { Quick });
            } else if middle
                && ((a.x < 66 && dx > 160) || (a.x > 1014 && dx < -160))
                && dx.abs() > dy.abs() * 2
            {
                d.back();
            } else if middle && d.page == Home && dx < -175 && dx.abs() > dy.abs() {
                d.open(Library);
            } else if middle && d.page == Library && dx > 175 && dx.abs() > dy.abs() {
                d.open(Home);
            } else if middle && d.page == Library && dy > 150 && dy > dx.abs() {
                d.open(Search);
            } else if d.page == Search && a.y < 1300 && a.x < 963 && dy.abs() > 70 {
                let max = d.results().1.saturating_sub(1);
                let lines = (dy.unsigned_abs() as usize / 152).max(1);
                d.scroll = if dy < 0 {
                    (d.scroll + lines).min(max)
                } else {
                    d.scroll.saturating_sub(lines)
                };
            } else if matches!(d.page, Quick | Alerts) && dy < -170 && -dy > dx.abs() {
                d.back();
            } else if dx.abs() < 44 && dy.abs() < 44 {
                d.tap(a.x as usize, a.y as usize);
            }
            return None;
        }
        if self.blocked {
            return None;
        }
        match points {
            [p] if self.track.is_none_or(|(a, _)| a.id == p.id) => {
                if self.track.is_none() {
                    self.down = d.ms;
                    self.moved = d.ms;
                    self.anchor = p.y;
                }
                if self.anchor.abs_diff(p.y) > 14 {
                    self.anchor = p.y;
                    self.moved = d.ms;
                }
                let (a, last) = self.track.get_or_insert((*p, *p));
                *last = *p;
                if d.page == Search && (330..1302).contains(&a.y) && a.x >= 963 {
                    d.jump(p.y as usize);
                }
                if d.slider() && a.x >= 66 && a.x < 828 && (1120..1280).contains(&a.y) && !d.fault {
                    return self
                        .slider
                        .update(points, d.step)
                        .filter(|v| !d.sent || *v != d.step);
                }
            }
            _ => {
                self.track = None;
                self.blocked = true;
            }
        }
        None
    }
}

#[cfg(not(test))]
use super::super::mixer::DesktopFrame;
#[cfg(not(test))]
pub fn run(mut render: impl FnMut(u32, DesktopFrame) -> Result<(), super::super::Error>) {
    use crate::{
        arch::aarch64::{
            drivers::touch::{self, power_bus},
            timer,
        },
        fb_println,
        input::focaltech::MAX_CONTACTS,
    };
    fb_println!("[ .. ] V38 desktop");
    if let Err(e) = touch::initialize() {
        fb_println!("[STOP] FT {:?}", e);
        return;
    }
    let bus = power_bus::initialize().is_ok();
    let mut desk = Desk::new();
    let mut input = Input::default();
    let mut contacts = [Contact { id: 0, x: 0, y: 0 }; MAX_CONTACTS];
    let mut display = view::Display::default();
    let mut last = None;
    let mut frames = 0;
    let freq = timer::ticks_per_sec();
    let start = timer::current_ticks();
    let mut next = 0;
    let mut failures = 0;
    loop {
        let tick = timer::current_ticks();
        let ms = tick.wrapping_sub(start).saturating_mul(1000) / freq;
        desk.last_poll_ms = ms - desk.ms;
        desk.tick(ms);
        let n = match touch::poll(&mut contacts) {
            Ok(n) => {
                failures = 0;
                n
            }
            Err(_) if failures < 3 => {
                failures += 1;
                // Require a fresh release before accepting another tap.
                input = Input {
                    blocked: true,
                    ..Input::default()
                };
                continue;
            }
            Err(e) => {
                fb_println!("[STOP] Touch {:?}", e);
                return;
            }
        };
        let request = input.update(&mut desk, &contacts[..n]);
        if desk.ms >= next && (next == 0 || n == 0) {
            desk.gpu_temp = crate::arch::aarch64::drivers::topaz::gpu_temperature();
            if bus {
                desk.readings(
                    power_bus::gauge().ok().and_then(super::gauge),
                    power_bus::charger().ok().and_then(super::charger),
                );
            }
            next = desk.ms + 1500;
        }
        let old = desk.step;
        if let Some(v) = request {
            desk.step = v;
        }
        let changed = display.changed(&desk);
        let begin = timer::current_ticks();
        if changed {
            unsafe {
                core::arch::asm!("dsb sy");
            }
            if let Err(e) = render(
                super::super::motion::FRAMES + 1 + frames,
                DesktopFrame::Clear,
            ) {
                fb_println!("[STOP] Desktop clear {:x?}", e);
                return;
            }
            frames += 1;
            last = None;
        }
        let mut surface = view::Surface;
        display.draw(&desk, &mut surface);
        if desk.slider() {
            let state = (
                desk.page,
                desk.step,
                desk.gauge.map(|g| g.percent),
                desk.charge.is_some_and(|c| matches!(c.phase, 1 | 2)),
            );
            if last != Some(state) {
                unsafe {
                    core::arch::asm!("dsb sy");
                }
                let mut scene = super::panel(state.1, state.2, state.3);
                scene.1 = frames % 60 == 0;
                if let Err(e) = render(
                    super::super::motion::FRAMES + 1 + frames,
                    DesktopFrame::Controls(scene),
                ) {
                    fb_println!("[STOP] Desktop GPU {:x?}", e);
                    return;
                }
                frames += 1;
                last = Some(state);
            }
        } else {
            last = None;
        }
        if changed {
            desk.last_draw_ms = timer::current_ticks().wrapping_sub(begin) * 1000 / freq;
        }
        if let Some(v) = request {
            if super::backlight::set(v).is_ok() {
                desk.sent = true;
            } else {
                desk.fault = true;
                desk.step = old;
            }
        }
        while timer::current_ticks().wrapping_sub(tick) < freq / 60 {
            core::hint::spin_loop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn swipe(d: &mut Desk, a: (u16, u16), b: (u16, u16)) {
        let mut input = Input::default();
        for (x, y) in [a, b] {
            input.update(d, &[Contact { id: 2, x, y }]);
        }
        input.update(d, &[]);
    }
    #[test]
    fn velocity_and_pause() {
        for (duration, hold, expect) in [(165, 16, Home), (180, 140, Recent), (560, 18, Recent)] {
            let mut d = Desk::new();
            d.open(Notes);
            let mut i = Input::default();
            let p = |y| Contact { id: 0, x: 540, y };
            i.update(&mut d, &[p(2330)]);
            d.tick(duration);
            i.update(&mut d, &[p(1870)]);
            d.tick(duration + hold);
            i.update(&mut d, &[p(1865)]);
            i.update(&mut d, &[]);
            assert_eq!(d.page, expect);
        }
    }
    #[test]
    fn library_filter_jump_and_back() {
        let mut d = Desk::new();
        swipe(&mut d, (860, 1100), (300, 1120));
        assert_eq!(d.page, Library);
        swipe(&mut d, (540, 450), (532, 720));
        assert_eq!(d.page, Search);
        let (results, n) = d.results();
        assert_eq!(n, 8);
        assert_eq!(results[0], About);
        d.jump(330 + 36 * 13);
        assert_eq!(results[d.scroll], Notes);
        assert_eq!(section("#test"), 26);
        d.tap(589, 1750); // N
        d.tap(855, 1410); // O
        let (results, n) = d.results();
        assert_eq!(&results[..n], &[Watch, Notes]);
        d.tap(300, 520);
        assert_eq!(d.page, Notes);
        d.open(Quick);
        d.open(Power);
        d.back();
        assert_eq!(d.page, Quick);
        d.back();
        assert_eq!(d.page, Notes);
        d.back();
        assert_eq!(d.page, Search);
        d.tap(957, 250);
        assert_eq!(d.page, Library);
        swipe(&mut d, (150, 900), (600, 900));
        assert_eq!(d.page, Home);
        for p in APPS {
            assert!((0..6).any(|i| d.group(i).contains(&p)));
        }
    }
    #[test]
    fn edge_exclusions_and_background_timer() {
        let mut d = Desk::new();
        d.open(Countdown);
        swipe(&mut d, (15, 70), (430, 78));
        swipe(&mut d, (1070, 2300), (345, 2300));
        assert_eq!(d.page, Countdown);
        d.tap(400, 1500);
        d.open(Home);
        d.tick(299999);
        assert_eq!(d.alerts, 1);
        d.tick(300000);
        assert_eq!(d.alerts, 9);
        d.open(Alerts);
        d.tap(320, 610);
        assert_eq!(d.alerts, 1);
    }
    #[test]
    fn navigation() {
        let mut d = Desk::new();
        swipe(&mut d, (401, 275), (401, 275));
        assert_eq!(d.page, Notes);
        swipe(&mut d, (150, 42), (160, 500));
        assert_eq!(d.page, Alerts);
        swipe(&mut d, (900, 42), (880, 500));
        assert_eq!(d.page, Quick);
        swipe(&mut d, (1060, 670), (600, 680));
        assert_eq!(d.page, Notes);
        swipe(&mut d, (96, 1380), (96, 1380));
        assert_eq!(d.len, 1);
        swipe(&mut d, (550, 2340), (542, 1710));
        assert_eq!(d.page, Home);
        d.open(Calc);
        d.open(Notes);
        d.open(Recent);
        assert_eq!(
            d.recent,
            [Some(Notes), Some(Calc), None, None, None, None, None, None]
        );
        d.tap(342, 540);
        assert_eq!(d.page, Notes);
        assert_eq!(d.note[0][0], b'A');
        swipe(&mut d, (30, 750), (410, 730));
        assert_eq!(d.page, Recent);
    }
    #[test]
    fn apps_and_events() {
        let mut d = Desk::new();
        for k in b"12+34*2=" {
            d.calc.key(*k);
        }
        assert_eq!(d.calc.value, 92);
        for k in b"/0=" {
            d.calc.key(*k);
        }
        assert!(d.calc.error);
        d.calc.key(b'1');
        assert_eq!(d.calc.value, 1);
        for _ in 0..200 {
            d.push(b'Z');
        }
        assert_eq!(d.len, 144);
        d.open(Watch);
        d.tap(150, 1290);
        d.open(Home);
        d.ms = 5123;
        d.open(Watch);
        d.tap(140, 1260);
        assert_eq!(d.watch.time(9911), 5123);
        d.readings(
            None,
            Some(Charge {
                online: false,
                phase: 0,
            }),
        );
        d.readings(
            None,
            Some(Charge {
                online: true,
                phase: 2,
            }),
        );
        assert_eq!(d.alerts, 3);
        d.open(Alerts);
        d.tap(820, 390);
        assert_eq!(d.alerts, 0);
    }
    #[test]
    fn no_multitouch_ghosts() {
        let mut d = Desk::new();
        let mut i = Input::default();
        let p = Contact {
            id: 0,
            x: 160,
            y: 1500,
        };
        i.update(&mut d, &[p]);
        i.update(&mut d, &[p, p]);
        i.update(&mut d, &[p]);
        i.update(&mut d, &[]);
        assert_eq!(d.page, Home);
    }
    struct Screen(Vec<u32>);
    impl view::Canvas for Screen {
        fn pixel(&mut self, x: usize, y: usize, color: u32) {
            assert!(x < 1080 && y < 2400);
            self.0[y * 1080 + x] = color;
        }
    }
    #[test]
    fn desktop_preview() {
        let mut d = Desk::new();
        d.ms = 147000;
        d.readings(
            Some(Gauge {
                percent: 74,
                mv: 3910,
                ma: 482,
            }),
            Some(Charge {
                online: true,
                phase: 2,
            }),
        );
        let mut s = Screen(vec![0; 1080 * 2400]);
        let mut v = view::Display::default();
        for page in [
            Home, Notes, Calc, Watch, Power, Quick, Alerts, Recent, Library, Search, Countdown,
            About, Radio, Focus,
        ] {
            d.open(page);
            d.ms += 600;
            v.draw(&d, &mut s);
            if d.slider() {
                for row in 1116..1284 {
                    assert!(
                        s.0[row * 1080 + 56..row * 1080 + 1024]
                            .iter()
                            .all(|&p| p == 0xff0b1018)
                    );
                }
                for super::super::Rect(x, y, w, h, color) in
                    super::super::panel(d.step, Some(74), true).0
                {
                    for j in y..y + h {
                        let a = ((1120 + j) * 1080 + x + 60) as usize;
                        s.0[a..a + w as usize].fill(color);
                    }
                }
            }
            let before = s.0.clone();
            v.draw(&d, &mut s);
            assert!(s.0 == before);
            if std::env::var_os("NOX_PREVIEW").is_some() {
                let mut out = b"P6\n1080 2400\n255\n".to_vec();
                for pixel in &s.0 {
                    out.extend_from_slice(&pixel.to_be_bytes()[1..]);
                }
                std::fs::write(format!("build-output/{page:?}.ppm"), out).unwrap();
            }
        }
    }
}
