//! Single-session Topaz desktop. All application state stays in RAM.
use super::{Charge, Contact, Gauge, Gesture};
#[path = "desktop_haptic.rs"]
mod haptic;
#[path = "desktop_music.rs"]
mod music;
#[path = "desktop_session.rs"]
mod session;
use session::{DELAYS, Session};
#[path = "desktop_feed.rs"]
mod feed;
#[path = "desktop_motion.rs"]
mod motion;
#[path = "desktop_recent.rs"]
mod recent;
#[path = "desktop_view.rs"]
mod view;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Page {
    #[default]
    Home,
    Second,
    Lab,
    Security,
    Code,
    Locked,
    Calc,
    Notes,
    Watch,
    Music,
    Settings,
    Power,
    Recent,
    Alerts,
    Quick,
    Library,
    Category,
    Search,
    Focus,
    Radio,
    About,
    Countdown,
}
use Page::*;
const APPS: [Page; 6] = [Calc, Notes, Watch, Settings, Lab, Music];
const DOCK: [Page; 4] = [Notes, Calc, Watch, Settings];
const DETAILS: [Page; 4] = [Radio, Power, Focus, About];
const CATEGORIES: [&str; 4] = [
    "Suggestions",
    "Ajouts recents",
    "Utilitaires",
    "Organisation",
];
const MODES: [&str; 4] = ["Normal", "Travail", "Repos", "Ne pas deranger"];
impl Page {
    fn name(self) -> &'static str {
        match self {
            Home | Second => "Accueil",
            Lab => "Tests",
            Security => "Ecran et code",
            Code => "Code PIN",
            Locked => "Verrouille",
            Calc => "Calcul",
            Notes => "Notes",
            Watch => "Horloge",
            Music => "Musique",
            Settings => "Parametres",
            Power => "Energie",
            Recent => "Recents",
            Alerts => "Notifications",
            Quick => "Commandes",
            Library => "Bibliotheque",
            Category => "Categorie",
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

#[derive(Default, Clone, Copy)]
struct Desk {
    feed: feed::Feed,
    ui: Session,
    haptic: bool,
    motor: bool,
    motor_status: haptic::Report,

    direct: bool,
    page: Page,
    under: Page,
    under_origin: Page,
    parent: Page,
    under_parent: Page,
    recent: [Option<Page>; 8],
    deck: recent::Deck,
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
    music: music::Player,
    category: usize,
    xo_result: Option<Result<(), u32>>,
    xo_after: u64,
    dsp_loaded: bool,
    dsp_started: bool,
    dsp_error: Option<(u8, i64, u64)>,
    check_ready: bool,
    check_result: Option<Result<(u32, u32, u32), u32>>,
    audio_status: Option<&'static str>,
    audio: Option<(bool, bool, u32, Option<[u32; 4]>, Option<u32>, bool)>,
    links: Option<[Option<[u32; 3]>; 3]>,
    gauge: Option<Gauge>,
    raw_soc: Option<u16>,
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
            haptic: true,
            ui: Session {
                delay: 4,
                volume: 8,
                dock: DOCK,
                ..Default::default()
            },
            step: 3,
            minutes: 5,
            alerts: 1,
            ..Self::default()
        }
    }
    fn open(&mut self, p: Page) {
        if p == Alerts {
            self.feed = Default::default();
            self.feed.opened = self.ms;
        }
        if matches!(p, Quick | Alerts) && !matches!(self.page, Quick | Alerts) {
            self.under = if self.page == Recent { Home } else { self.page };
            self.under_origin = self.origin;
            self.under_parent = if self.parent == Quick {
                Home
            } else {
                self.parent
            };
            // Do not build cycles by reopening controls from a detail card.
            if self.origin == Quick {
                self.under_origin = Home;
            }
        }
        if p == Recent || APPS.contains(&p) {
            self.deck = Default::default();
        }
        if p == Code || self.page == Code {
            self.ui.reset_entry();
        }
        if p == Search {
            self.qlen = 0;
            self.scroll = 0;
        }
        if DETAILS.contains(&p) || p == Countdown {
            self.parent = self.page;
        }
        if APPS.contains(&p) {
            self.origin = match self.page {
                Quick | Search | Library | Category | Recent => self.page,
                _ => Home,
            };
            let index = self
                .recent
                .iter()
                .position(|v| *v == Some(p))
                .unwrap_or(self.recent.len() - 1);
            self.recent[..=index].rotate_right(1);
            self.recent[0] = Some(p);
            self.recent[4..].fill(None);
        }
        self.entered = self.ms;
        self.page = p;
    }
    fn back(&mut self) {
        let target = match self.page {
            Quick | Alerts => {
                self.origin = self.under_origin;
                self.parent = self.under_parent;
                self.under
            }
            Locked => return,
            Code => {
                self.ui.reset_entry();
                Security
            }
            Security => Settings,
            Search | Category => Library,
            Radio | Power | Focus | About | Countdown => self.parent,
            p if APPS.contains(&p) => self.origin,
            _ => Home,
        };
        self.page = target;
        self.entered = self.ms;
    }
    fn results(&self) -> ([Page; APPS.len()], usize) {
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
        if self.page == Alerts {
            self.feed
                .advance(ms, ms.saturating_sub(self.ms), self.scroll_limit());
        }
        self.advance_music(ms.saturating_sub(self.ms));
        self.animate_cards(ms.saturating_sub(self.ms));
        self.ms = ms;
        if self.deadline.is_some_and(|end| ms >= end) {
            self.deadline = None;
            self.alerts |= 8;
        }
    }
    fn group(&self, i: usize) -> ([Page; APPS.len()], usize) {
        let mut list = APPS;
        let mut n = 0;
        let mut push = |p| {
            if !list[..n].contains(&p) {
                list[n] = p;
                n += 1
            }
        };
        match i {
            0 => {
                for &p in self.recent.iter().flatten() {
                    push(p)
                }
                for p in [Watch, Notes, Music, Calc] {
                    push(p)
                }
            }
            1 => {
                for p in APPS.into_iter().rev() {
                    push(p)
                }
            }
            2 => {
                for p in [Calc, Watch, Settings, Lab] {
                    push(p)
                }
            }
            _ => {
                for p in [Watch, Notes] {
                    push(p)
                }
            }
        }
        (list, n)
    }
    fn expanded(&self) -> ([Page; APPS.len()], usize) {
        let (mut list, n) = self.group(self.category);
        list[..n].sort_unstable_by_key(|p| p.name());
        (list, n)
    }
    fn library_hit(x: usize, y: usize) -> Option<(usize, usize)> {
        let i = grid(x, y, 60, 430, 490, 540, 2, 2)?;
        let col = (x - 60) % 490;
        let row = (y - 430) % 540;
        if col >= 470 || row >= 510 {
            return None;
        }
        Some((
            i,
            if row >= 414 {
                3
            } else {
                usize::from(row >= 210) * 2 + usize::from(col >= 235)
            },
        ))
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
        if matches!(self.page, Locked | Code) {
            self.code_tap(x, y);
            self.invalidate();
            return;
        }
        if y < 107 {
            self.open(if x < 540 { Alerts } else { Quick });
            return;
        }
        if y >= 2300 {
            return;
        }
        match self.page {
            Locked | Code => {}
            Lab => {
                if let Some(i) = grid(x, y, 60, 510, 960, 250, 1, 6) {
                    self.simulate(i);
                    self.invalidate();
                }
            }
            Security => {
                if let Some(i) = grid(x, y, 60, 750, 320, 220, 3, 2) {
                    self.ui.delay = i;
                    self.invalidate();
                } else if (1280..1510).contains(&y) {
                    self.open(Code)
                } else if (1590..1820).contains(&y) {
                    self.ui.sleep = true;
                } else if (60..1020).contains(&x) && (1890..2090).contains(&y) {
                    self.ui.button_only = !self.ui.button_only;
                    self.invalidate();
                }
            }
            Home | Second => {
                if let Some(p) = self.shortcut(x, y) {
                    self.open(p);
                    return;
                }
                if self.page == Second {
                    return;
                }
                if let Some(i) = grid(x, y, 60, 240, 490, 470, 2, 1) {
                    self.open(if i == 0 { Power } else { Countdown });
                } else if (1920..2020).contains(&y)
                    && self.ui.icons[16..].iter().any(Option::is_some)
                {
                    self.open(Second)
                }
            }
            Settings => {
                if (2070..2280).contains(&y) {
                    self.open(Security);
                    return;
                }
                if self.motor && (1480..1710).contains(&y) && (60..1020).contains(&x) {
                    self.haptic = !self.haptic;
                } else if self.motor
                    && self.haptic
                    && (1760..1950).contains(&y)
                    && (60..1020).contains(&x)
                {
                    self.ui.buzz = true;
                }
                if let Some(i) = grid(x, y, 60, 480, 960, 250, 1, 4) {
                    self.open(DETAILS[i]);
                }
            }
            Library => {
                if y < 420 {
                    self.open(Search)
                } else if let Some(p) = self.shortcut(x, y) {
                    self.open(p)
                } else if let Some((i, 3)) = Self::library_hit(x, y) {
                    self.category = i;
                    self.invalidate();
                    self.open(Category);
                }
            }
            Category => {
                if let Some(p) = self.shortcut(x, y) {
                    self.open(p)
                } else {
                    self.back()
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
                } else if let Some(i) = grid(x, y, 40, 1570, 100, 168, 10, 3) {
                    if self.qlen < self.query.len() {
                        self.query[self.qlen] = LETTERS[i];
                        self.qlen += 1;
                        self.scroll = 0;
                    }
                } else if (2080..2280).contains(&y) {
                    if x >= 700 {
                        self.qlen = self.qlen.saturating_sub(1);
                    } else if self.qlen < 20 {
                        self.query[self.qlen] = b' ';
                        self.qlen += 1;
                    }
                    self.scroll = 0;
                }
            }
            Recent => self.pick_card(x, y),
            Focus => {
                if let Some(i) = grid(x, y, 60, 480, 960, 270, 1, 4) {
                    self.focus = i;
                }
            }
            Radio if (60..1020).contains(&x) && (1470..1660).contains(&y) => {
                #[cfg(not(test))]
                let links = crate::arch::aarch64::drivers::topaz::glink_sizes();
                #[cfg(test)]
                let links = [None; 3];
                self.links = Some(links);
                self.invalidate();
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
                if let Some(i) = grid(x, y, 40, 1550, 100, 180, 10, 3) {
                    self.push(LETTERS[i]);
                } else if (2090..2270).contains(&y) && (40..1040).contains(&x) {
                    if x < 740 {
                        self.push(b' ')
                    } else {
                        self.len = self.len.saturating_sub(1);
                    }
                }
            }
            Music if (60..1020).contains(&x) && (1890..2250).contains(&y) => {
                #[cfg(not(test))]
                {
                    use crate::arch::aarch64::drivers::topaz;
                    if y < 1980 && matches!(self.audio, Some((true, true, _, _, _, false))) {
                        let result = topaz::smp2p::publish();
                        self.check_ready = result.is_ok();
                        self.audio_status =
                            Some(result.err().unwrap_or("Verifier RPM sans envoi >"));
                    } else if y < 1980 && self.check_ready && self.check_result.is_none() {
                        self.check_ready = false;
                        if matches!(
                            topaz::audio_probe(),
                            (true, true, 179768, Some([0, 0, 0, 0]), None, true)
                        ) && topaz::cold_adsp()
                        {
                            self.xo_after = self.ms + 1200;
                            self.check_result =
                                Some(crate::arch::aarch64::drivers::rpm_glink::audio_check());
                        } else {
                            self.audio_status = Some("Etat DSP inattendu");
                        }
                    } else if y < 1980 && self.check_result == Some(Ok((112, 7, 7)))
                        && self.xo_result.is_none() && self.ms >= self.xo_after
                    {
                        self.xo_after = crate::arch::aarch64::timer::current_ms() + 1500;
                        self.xo_result = Some(if matches!(
                            topaz::audio_probe(),
                            (true, true, 179768, Some([0, 0, 0, 0]), None, true)
                        ) && topaz::cold_adsp() {
                            crate::arch::aarch64::drivers::rpm_glink::enable_xo_once()
                        } else {
                            Err(0)
                        });
                    } else if y < 1980 && self.xo_result == Some(Ok(()))
                        && !self.dsp_started && self.dsp_error.is_none() && crate::arch::aarch64::timer::current_ms() >= self.xo_after
                    {
                        use crate::arch::aarch64::drivers::topaz_adsp::device;
                        if self.dsp_loaded {
                            self.dsp_error = device::start().err();
                            self.dsp_started = self.dsp_error.is_none();
                        } else {
                            self.dsp_error = device::load().err();
                            self.dsp_loaded = self.dsp_error.is_none();
                            self.xo_after = crate::arch::aarch64::timer::current_ms() + 1500;
                        }
                    }
                    self.audio = Some(topaz::audio_probe());
                }
                self.invalidate();
            }
            Music => self.music_tap(x, y),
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
                    self.dismiss(None)
                } else if (60..1020).contains(&x) && (480..2280).contains(&y) {
                    if let Some(bit) = view::notice_at(self, x, y) {
                        self.dismiss(Some(bit))
                    }
                }
            }
            Quick => match (x, y) {
                (550..=1014, 400..=864) if self.ui.media => {
                    if self.music.selected {
                        self.music_tap(
                            if y < 680 {
                                540
                            } else {
                                60 + (x - 550) * 900 / 464
                            },
                            1740,
                        )
                    } else {
                        self.ui.playing = !self.ui.playing;
                    }
                    self.invalidate();
                }
                (60..=524, 400..=864) => self.open(Radio),
                (60..=524, 1135..=1354) => self.open(Focus),
                (550..=769, 1380..=1599) => self.open(Power),
                (795..=1014, 1380..=1599) => self.open(Countdown),
                (60..=279, 1625..=1844) => self.open(Calc),
                (305..=524, 1625..=1844) => self.open(Notes),
                (550..=769, 1625..=1844) => self.open(Watch),
                (795..=1014, 1625..=1844) => self.open(Settings),
                _ => {}
            },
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
        self.page == Power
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
            if self.track.is_some() {
                d.feed.release(d.ms);
            }
            d.deck.held = false;
            self.slider = Gesture::default();
            self.blocked = false;
            let (a, b) = self.track.take()?;
            let dx = i32::from(b.x) - i32::from(a.x);
            let dy = i32::from(b.y) - i32::from(a.y);
            if d.ui.drag.is_some() {
                d.drop_icon();
                return None;
            }
            if matches!(d.page, Locked | Code) {
                if dx.abs() < 44 && dy.abs() < 44 {
                    d.tap(a.x as usize, a.y as usize)
                } else if d.page == Code && (a.x < 66 || a.x > 1014) && dx.abs() > 160 {
                    d.back()
                }
                return None;
            }
            if d.page == Alerts
                && let Some((bit, x)) = d.feed.swipe
            {
                if x.abs() >= 250 || (x.abs() >= 124 && d.ms.saturating_sub(self.down) < 185) {
                    d.dismiss(Some(bit))
                } else {
                    d.feed.swipe = None;
                    d.feed.rebound = Some((bit, x, d.ms));
                }
                return None;
            }
            let middle = (107..2280).contains(&a.y);
            if d.page == Quick && (550..1015).contains(&a.x) && (890..1355).contains(&a.y) {
                return None;
            }
            if a.y >= 2280 && dy < -150 && dx.abs() < 250 {
                if matches!(d.page, Alerts | Quick) {
                    d.back()
                } else {
                    d.open(if self.recents(d, dy) { Recent } else { Home });
                }
            } else if a.y < 107 && dy > 160 {
                let dest = if a.x < 540 { Alerts } else { Quick };
                d.open(dest);
                if dest == Alerts {
                    d.feed.opened = self.down;
                }
            } else if middle
                && ((a.x < 66 && dx > 160) || (a.x > 1014 && dx < -160))
                && dx.abs() > dy.abs() * 2
            {
                d.back();
            } else if middle && d.page == Recent && (dx.abs() >= 44 || dy.abs() >= 44) {
                d.release_cards(dx, dy);
            } else if middle && d.page == Home && dx < -175 && dx.abs() > dy.abs() {
                d.open(d.next_home());
            } else if middle && d.page == Second && dx.abs() > 175 && dx.abs() > dy.abs() {
                d.open(if dx < 0 { Library } else { Home });
            } else if middle && d.page == Library && dx > 175 && dx.abs() > dy.abs() {
                d.open(d.last_home());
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
            } else if d.page == Alerts
                && middle
                && d.count() > 6
                && dy.abs() > 12
                && dy.abs() > dx.abs()
            {
                // Position and velocity were sampled before release.
                return None;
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
                    if d.page == Alerts && (107..2280).contains(&p.y) {
                        d.feed.begin(d.ms);
                    }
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
                if matches!(d.page, Locked | Code) {
                    return None;
                }
                if let Some((app, _, _)) = d.ui.drag {
                    if p.x > 1030 && d.page == Home {
                        d.open(Second)
                    }
                    if p.x < 50 && d.page == Second {
                        d.open(Home)
                    }
                    d.ui.drag = Some((app, p.x.into(), p.y.into()));
                    return None;
                }
                if d.ms.saturating_sub(self.down) >= 2000
                    && p.x.abs_diff(a.x) < 38
                    && p.y.abs_diff(a.y) < 38
                {
                    if let Some(app) = d.shortcut(a.x.into(), a.y.into()) {
                        if !matches!(d.page, Home | Second) {
                            d.open(Home)
                        }
                        d.ui.drag = Some((app, p.x.into(), p.y.into()));
                        d.invalidate();
                        return None;
                    }
                }
                if d.page == Music && (1330..=1530).contains(&a.y) && (60..=1020).contains(&a.x) {
                    d.scrub(p.x.into());
                    return None;
                }
                if d.page == Quick && (795..1015).contains(&a.x) && (890..1355).contains(&a.y) {
                    d.ui.volume = (((1354 - p.y.clamp(890, 1354)) * 16 + 232) / 464) as u8;
                    return None;
                }
                if d.page == Alerts && (66..=1014).contains(&a.x) && (480..2280).contains(&a.y) {
                    let dx = i32::from(p.x) - i32::from(a.x);
                    if let Some((bit, _)) = d.feed.swipe {
                        d.feed.swipe = Some((bit, dx));
                        return None;
                    }
                    if dx.abs() > 24
                        && dx.abs() > i32::from(p.y.abs_diff(a.y)) * 2
                        && let Some(bit) = view::notice_at(d, a.x.into(), a.y.into())
                    {
                        d.feed.swipe = Some((bit, dx));
                        return None;
                    }
                }
                if d.page == Alerts && d.count() > 6 && (107..2280).contains(&a.y) {
                    let dy = p.y as i32 - a.y as i32;
                    if dy.abs() > 12 && dy.abs() > i32::from(p.x.abs_diff(a.x)) {
                        d.feed.drag(dy, d.ms, d.scroll_limit());
                    }
                }
                if d.page == Recent && (66..=1014).contains(&a.x) && (107..2280).contains(&a.y) {
                    let dx = p.x as i32 - a.x as i32;
                    let dy = p.y as i32 - a.y as i32;
                    if dx.abs().max(dy.abs()) > 12 || d.deck.held {
                        d.move_cards(dx, dy);
                    }
                }
                if d.page == Search && (330..1302).contains(&a.y) && a.x >= 963 {
                    d.jump(p.y as usize);
                }
                if d.page == Quick
                    && (550..770).contains(&a.x)
                    && (890..1355).contains(&a.y)
                    && !d.fault
                {
                    let step = 1 + ((1354 - p.y.clamp(890, 1354)) * 15 + 232) / 464;
                    return (!d.sent || step as u8 != d.step).then_some(step as u8);
                }
                if d.slider() && a.x >= 66 && a.x < 828 && (1120..1280).contains(&a.y) && !d.fault {
                    return self
                        .slider
                        .update(points, d.step)
                        .filter(|v| !d.sent || *v != d.step);
                }
            }
            _ => {
                if d.ui.drag.take().is_some() {
                    d.invalidate();
                }
                d.feed.swipe = None;
                d.feed.release(d.ms);
                d.deck.held = false;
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
    fb_println!("[ .. ] V55 desktop");
    if let Err(e) = touch::initialize() {
        fb_println!("[STOP] FT {:?}", e);
        return;
    }
    let bus = power_bus::initialize().is_ok();
    let mut desk = Desk::new();
    let mut input = Input::default();
    let mut contacts = [Contact { id: 0, x: 0, y: 0 }; MAX_CONTACTS];
    let mut motor = match haptic::Motor::probe() {
        Ok(m) => {
            desk.motor_status = ("GPIO8 pret", 0xc7);
            Some(m)
        }
        Err(report) => {
            desk.motor_status = report;
            None
        }
    };
    desk.motor = motor.is_some();
    let mut layers: [view::Display; 3] = core::array::from_fn(|_| Default::default());
    let mut motion = motion::Motion::default();
    let mut last = [None; 3];
    let mut atlas = view::Atlas::default();
    let mut cached = [None; 4];
    let mut fallback = false;
    let mut frames = 0;
    let freq = timer::ticks_per_sec();
    let start = timer::current_ticks();
    let mut next = 0;
    let mut failures = 0;
    let mut last_touch = 0;
    let mut dimmed = false;
    let mut keys = haptic::Keys::new();
    let mut buzz_due = None;
    let mut buzz_left = 0;
    let mut wake = session::Wake::default();
    let mut blank_at = 0;
    let mut first_poll = None;
    let mut first_contact = None;
    let mut hud_until = 0;
    let mut hud = false;
    loop {
        let tick = timer::current_ticks();
        let ms = tick.wrapping_sub(start).saturating_mul(1000) / freq;
        desk.last_poll_ms = ms - desk.ms;
        let expired = desk.deadline.is_some_and(|t| t <= ms);
        desk.tick(ms);
        if expired {
            desk.ui.buzz = true;
        }
        let buttons = keys.poll(ms);
        let n = match touch::poll(&mut contacts) {
            Ok(n) => {
                failures = 0;
                n
            }
            Err(_) if failures < 3 => {
                failures += 1;
                wake = session::Wake::default();
                desk.feed.swipe = None;
                desk.feed.release(ms);
                // Require a fresh release before accepting another tap.
                if desk.ui.drag.take().is_some() {
                    desk.invalidate();
                }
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
        let mut blank_now = false;
        if desk.ui.blank {
            let since = timer::current_ticks().wrapping_sub(blank_at) * 1000 / freq;
            first_poll.get_or_insert(since);
            if n > 0 {
                first_contact.get_or_insert(since);
            }
            if buttons & 1 != 0 || (!desk.ui.button_only && wake.update(ms, &contacts[..n])) {
                desk.ui.wake_stats = first_contact.map(|t| (first_poll.unwrap_or(0), t, since));
                desk.ui.blank = false;
                last_touch = ms;
                input = Input {
                    blocked: true,
                    ..Default::default()
                };
                if super::backlight::set(desk.step).is_err() {
                    desk.fault = true;
                }
                dimmed = false;
            }
        } else {
            if n > 0 || buttons != 0 {
                last_touch = ms;
                if dimmed {
                    if super::backlight::set(desk.step).is_err() {
                        desk.fault = true;
                    }
                    dimmed = false;
                }
            }
            if buttons & 6 != 0 {
                desk.ui.volume = if buttons & 4 != 0 {
                    (desk.ui.volume + 1).min(16)
                } else {
                    desk.ui.volume.saturating_sub(1)
                };
                hud_until = ms + 1100;
            }
            let (low, off) = desk.ui.idle_state(ms.saturating_sub(last_touch));
            if off || desk.ui.sleep || buttons & 1 != 0 {
                desk.lock();
                blank_now = true;
                wake = session::Wake::at_blank(n);
                input = Input {
                    blocked: true,
                    ..Default::default()
                };
                motion = Default::default();
                layers = core::array::from_fn(|_| Default::default());
                last = [None; 3];
                cached = [None; 4];
                hud_until = 0;
            } else if low && !dimmed && !desk.fault {
                if super::backlight::set(1).is_ok() {
                    dimmed = true
                } else {
                    desk.fault = true;
                }
            }
        }
        let dragging = desk.ui.drag.is_some();
        let old_index = desk.deck.index;
        let removing = desk.deck.removing;
        let before = desk.page;
        let tap = input
            .track
            .is_some_and(|(a, b)| n == 0 && a.x.abs_diff(b.x) < 44 && a.y.abs_diff(b.y) < 44);
        let armed = input.arrow().is_some_and(|a| a.2 > 160);
        let request = if desk.ui.blank {
            None
        } else {
            input.update(&mut desk, &contacts[..n])
        };
        let edge = !armed && input.arrow().is_some_and(|a| a.2 > 160);
        let changed = desk.page != before;
        let feedback = dragging != desk.ui.drag.is_some()
            || old_index != desk.deck.index
            || removing != desk.deck.removing
            || changed
            || edge
            || request.is_some()
            || tap
                && matches!(
                    before,
                    Calc | Notes | Search | Focus | Settings | Countdown | Watch
                );
        if core::mem::take(&mut desk.ui.buzz) && desk.haptic && desk.motor {
            buzz_left = 2;
            buzz_due = Some(ms);
        }
        let test = buzz_due.is_some_and(|t| ms >= t);
        if !desk.haptic {
            buzz_due = None;
        }
        if (test || (feedback && buzz_due.is_none())) && desk.haptic {
            if let Some(m) = motor.as_mut() {
                match m.click(ms, changed || edge, test) {
                    Err(report) => {
                        desk.motor_status = report;
                        desk.motor = false;
                        motor = None;
                        buzz_due = None;
                    }
                    Ok(Some(duration)) if test => {
                        desk.motor_status = ("Commande lue", duration);
                        buzz_left -= 1;
                        buzz_due = if buzz_left > 0 {
                            Some(ms + u64::from(duration) + 100)
                        } else {
                            None
                        };
                    }
                    _ => {}
                }
            }
        }
        if desk.ui.blank && !blank_now {
            let hz = if desk.ui.button_only {
                30
            } else if tick.wrapping_sub(blank_at) < 3 * freq {
                120
            } else {
                wake.hz(ms)
            };
            while timer::current_ticks().wrapping_sub(tick) < freq / hz {
                core::hint::spin_loop();
            }
            continue;
        }
        if desk.ms >= next && (next == 0 || (n == 0 && !changed && motion.idle())) {
            desk.gpu_temp = crate::arch::aarch64::drivers::topaz::gpu_temperature();
            if bus {
                let sample = power_bus::gauge().ok();
                desk.raw_soc = sample.map(|s| s[0]);
                desk.readings(
                    sample.and_then(super::gauge),
                    power_bus::charger().ok().and_then(super::charger),
                );
            }
            next = desk.ms + 1500;
        }
        let old = desk.step;
        if let Some(v) = request {
            desk.step = v;
        }
        let begin = timer::current_ticks();
        let (slot, page, scene) = motion.sample(&desk, &input);
        let warm =
            if !fallback && !changed && n == 0 && desk.page == Home && motion.idle() && ms > 350 {
                motion.warm()
            } else {
                None
            };
        let (slot, page) = warm.unwrap_or((slot, page));
        let mut target = desk;
        target.page = page;
        if page != desk.page {
            target.entered = 0;
            if page == Alerts && input.track.is_some_and(|(a, _)| a.y < 107) {
                target.feed = Default::default();
                target.feed.opened = input.down;
            }
            if page == Search && desk.page == Library {
                target.qlen = 0;
                target.scroll = 0;
            }
        }
        let (index, slot) = if fallback {
            target = desk;
            (0, 0)
        } else {
            (slot as usize, slot)
        };
        let display = &mut layers[index];
        // Recreate views whose layout depends on changing application state.
        if changed && matches!(target.page, Search | Notes) {
            *display = Default::default();
        }
        let mut send = |state| {
            unsafe {
                core::arch::asm!("dsb sy");
            }
            frames += 1;
            render(super::super::motion::FRAMES + frames, state)
        };
        if APPS.contains(&desk.page) {
            cached[0] = None;
        }
        if changed && target.page == Recent {
            *display = Default::default();
        }
        let fresh = display.changed(&target);
        if fresh {
            let plan = view::plan(&target);
            let state = if fallback {
                DesktopFrame::Clear(plan)
            } else {
                DesktopFrame::Paint(slot, plan)
            };
            if let Err(e) = send(state) {
                if !fallback && matches!(e, super::super::Error::Screen(..)) {
                    fallback = true;
                    layers[0] = Default::default();
                    desk.direct = true;
                    if blank_now {
                        desk.ui.blank = false;
                        desk.ui.sleep = true;
                    }
                    continue;
                }
                fb_println!("[STOP] Desktop paint {:x?}", e);
                return;
            }
            last[index] = None;
        }
        let mut surface = if fallback {
            view::Surface(0, 0x5c000000, 1080, false)
        } else {
            view::Surface(
                0,
                super::super::vm::layers::physical(slot) as usize,
                1088,
                false,
            )
        };
        display.paint(&target, &mut surface, !fallback);
        if !fallback && target.page == Alerts && display.feed_changed {
            let batch = atlas.render(&target, slot);
            if batch.1[0].is_some() {
                cached = [None; 4];
                match send(DesktopFrame::Notices(batch)) {
                    Ok(()) => surface.3 = true,
                    Err(super::super::Error::Screen(..)) => {
                        fallback = true;
                        desk.direct = true;
                        layers[0] = Default::default();
                        continue;
                    }
                    Err(e) => {
                        fb_println!("[STOP] Feed {:x?}", e);
                        return;
                    }
                }
            }
        }
        if fresh && target.page == Recent && target.recent_count() > 0 {
            if fallback {
                view::deck_cpu(&mut surface, &target);
            } else {
                atlas = Default::default();
                let stack = target.stack(slot);
                for card in stack.1.iter().flatten() {
                    let id = card.id as usize;
                    if cached[id] != target.recent[id] {
                        let addr = super::super::vm::layers::card_pa(id);
                        view::thumbnail(
                            &mut view::Surface(23, addr as usize, 768, false),
                            &target,
                            target.recent[id].unwrap(),
                        );
                        cached[id] = target.recent[id];
                    }
                }
                match send(DesktopFrame::Cards(stack)) {
                    Ok(()) => {}
                    Err(super::super::Error::Screen(..)) => {
                        fallback = true;
                        layers[0] = Default::default();
                        desk.direct = true;
                        if blank_now {
                            desk.ui.blank = false;
                            desk.ui.sleep = true;
                        }
                        continue;
                    }
                    Err(e) => {
                        fb_println!("[STOP] Recents {:x?}", e);
                        return;
                    }
                }
            }
        }
        if target.slider() {
            let state = (
                target.step,
                target.gauge.map(|g| g.percent),
                target.charge.is_some_and(|c| matches!(c.phase, 1 | 2)),
            );
            if last[index] != Some(state) {
                let mut panel = super::panel(state.0, state.1, state.2);
                if fallback {
                    if let Err(e) = send(DesktopFrame::Controls(panel)) {
                        fb_println!("[STOP] Controls {:x?}", e);
                        return;
                    }
                } else {
                    for rect in &mut panel.0 {
                        rect.0 += 60;
                        rect.1 += 1120;
                    }
                    if let Err(e) = send(DesktopFrame::Bars(slot, panel)) {
                        fb_println!("[STOP] Bars {:x?}", e);
                        return;
                    }
                }
                surface.3 = true;
                last[index] = Some(state);
            }
        }
        let show_volume = ms < hud_until;
        let overlay = hud || show_volume || desk.ui.drag.is_some();
        hud = show_volume;
        if !fallback
            && warm.is_none()
            && motion.redraw(scene, &input, surface.3 || fresh || overlay)
        {
            match send(DesktopFrame::Present(scene)) {
                Ok(()) => {
                    let mut screen = view::Surface(23, 0x5c000000, 1080, false);
                    if let Some(n) = scene.indicator() {
                        view::dots(&mut screen, n);
                    }
                    if let Some((app, x, y)) = desk.ui.drag {
                        view::floating(&mut screen, app, x, y);
                    }
                    if show_volume {
                        view::volume_hud(&mut screen, desk.ui.volume);
                    }
                    if let Some(arrow) = input
                        .arrow()
                        .filter(|_| desk.ui.drag.is_none() && desk.page != Locked)
                    {
                        view::arrow(&mut view::Surface(23, 0x5c000000, 1080, false), arrow);
                    }
                }
                Err(super::super::Error::Screen(..)) => {
                    // Fences retired but texture samples differed. Keep V39 usable.
                    fallback = true;
                    layers[0] = Default::default();
                    desk.direct = true;
                    if blank_now {
                        desk.ui.blank = false;
                        desk.ui.sleep = true;
                    }
                    continue;
                }
                Err(e) => {
                    fb_println!("[STOP] Composition {:x?}", e);
                    return;
                }
            }
        }
        if blank_now && super::backlight::set(0).is_err() {
            desk.fault = true;
            desk.ui.blank = false;
            last_touch = ms;
        }
        if blank_now && desk.ui.blank {
            blank_at = timer::current_ticks();
            first_poll = None;
            first_contact = None;
            // Poll immediately instead of waiting for the last display frame.
            continue;
        }
        if (changed || fresh) && warm.is_none() {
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
        while timer::current_ticks().wrapping_sub(tick) < freq / if dimmed { 30 } else { 60 } {
            core::hint::spin_loop();
        }
    }
}

#[cfg(test)]
pub fn test_frame() -> super::super::mixer::DesktopFrame {
    let mut d = Desk::new();
    d.open(Quick);
    super::super::mixer::DesktopFrame::Clear(view::plan(&d))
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
        assert_eq!(n, 6);
        assert_eq!(results[0], Calc);
        d.jump(330 + 36 * 13);
        assert_eq!(results[d.scroll], Notes);
        assert_eq!(section("#test"), 26);
        d.tap(589, 1950); // N
        d.tap(855, 1610); // O
        let (results, n) = d.results();
        assert_eq!(&results[..n], &[Notes]);
        d.tap(300, 420);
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
            assert!((0..4).any(|i| {
                let (list, n) = d.group(i);
                list[..n].contains(&p)
            }));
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
        d.tick(d.ms + 700);
        d.tap(320, 610);
        assert_eq!(d.alerts, 1);
    }
    #[test]
    fn settings_and_shade_routes() {
        let mut d = Desk::new();
        d.tap(900, 2130);
        assert_eq!(d.page, Settings);
        for (i, p) in DETAILS.iter().enumerate() {
            d.tap(320, 555 + i * 250);
            assert_eq!(d.page, *p);
            d.back();
            assert_eq!(d.page, Settings);
        }
        assert_eq!(d.recent[1], None);
        d.open(Quick);
        for (x, y, page) in [
            (240, 500, Radio),
            (250, 1200, Focus),
            (680, 1440, Power),
            (840, 1500, Countdown),
            (400, 1710, Notes),
        ] {
            d.tap(x, y);
            assert_eq!(d.page, page);
            d.back();
            assert_eq!(d.page, Quick);
        }
        d.back();
        assert_eq!(d.page, Settings);
        for p in [Power, Radio, Focus, About, Quick, Countdown] {
            assert!(!APPS.contains(&p) && !DOCK.contains(&p));
        }
    }
    #[test]
    fn quick_slider_captures_vertical_gesture() {
        let mut d = Desk::new();
        d.open(Quick);
        let mut input = Input::default();
        for (y, n) in [(1300, 3), (1700, 1), (610, 16)] {
            assert_eq!(
                input.update(&mut d, &[Contact { id: 0, x: 650, y }]),
                Some(n)
            );
        }
        input.update(&mut d, &[]);
        assert_eq!(d.page, Quick);
        assert_eq!(
            input.update(
                &mut d,
                &[Contact {
                    id: 0,
                    x: 900,
                    y: 950
                }]
            ),
            None
        );
    }
    #[test]
    fn navigation() {
        let mut d = Desk::new();
        swipe(&mut d, (180, 2030), (180, 2030));
        assert_eq!(d.page, Notes);
        swipe(&mut d, (150, 42), (160, 500));
        assert_eq!(d.page, Alerts);
        swipe(&mut d, (900, 42), (880, 500));
        assert_eq!(d.page, Quick);
        swipe(&mut d, (1060, 670), (600, 680));
        assert_eq!(d.page, Notes);
        swipe(&mut d, (96, 1630), (96, 1630));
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
    struct Screen(Vec<u32>, usize);
    impl view::Canvas for Screen {
        fn prefilled(&mut self, _: super::super::Rect) -> bool {
            self.1 += 1;
            self.1 <= 22
        }
        fn pixel(&mut self, x: usize, y: usize, color: u32) {
            assert!(x < 1080 && y < 2400);
            self.0[y * 1080 + x] = color;
        }
    }
    #[test]
    fn gesture_film() {
        if std::env::var_os("NOX_FILM").is_none() {
            return;
        }
        use std::io::Write;
        let mut d = Desk::new();
        d.motor = true;
        d.motor_status = ("GPIO8 pret", 0xc7);
        d.alerts = 3;
        d.gauge = Some(Gauge {
            percent: 74,
            mv: 3910,
            ma: 482,
        });
        d.step = 10;
        let mut i = Input::default();
        let mut motion = motion::Motion::default();
        let mut displays: [view::Display; 3] = core::array::from_fn(|_| Default::default());
        let mut pages: [Vec<u32>; 3] = core::array::from_fn(|_| vec![0xff0b1018; 1080 * 2400]);
        let mut frame = Screen(vec![0; 1080 * 2400], 23);
        let mut out =
            std::io::BufWriter::new(std::fs::File::create("build-output/gesture.rgb").unwrap());
        for t in 0..300u64 {
            d.tick(t * 1000 / 30);
            let mut point = None;
            for (at, x0, y0, x1, y1) in [
                (12, 290, 15, 298, 1860),
                (50, 480, 1710, 480, 305),
                (82, 887, 40, 887, 1740),
                (118, 660, 1140, 660, 969),
                (149, 303, 1250, 303, 1250),
                (179, 13, 1160, 337, 1145),
                (205, 470, 1760, 461, 450),
                (234, 905, 1200, 156, 1200),
                (270, 163, 940, 920, 940),
            ] {
                if (at..at + 16).contains(&t) {
                    let f = (t - at) as i32;
                    let shift = f * f * (48 - 2 * f);
                    point = Some(Contact {
                        id: 0,
                        x: (x0 + (x1 - x0) * shift / 4096) as u16,
                        y: (y0 + (y1 - y0) * shift / 4096) as u16,
                    });
                }
            }
            if let Some(step) = i.update(&mut d, point.as_slice()) {
                d.step = step;
                d.sent = true;
            }
            let (slot, page, scene) = motion.sample(&d, &i);
            let mut target = d;
            target.page = page;
            if d.page != page {
                target.entered = 0;
                if page == Alerts && i.track.is_some_and(|(a, _)| a.y < 107) {
                    target.feed = Default::default();
                    target.feed.opened = i.down;
                }
            }
            let slot = slot as usize;
            let mut s = Screen(std::mem::take(&mut pages[slot]), 23);
            if displays[slot].changed(&target) {
                s.0.fill(0xff0b1018);
            }
            displays[slot].draw(&target, &mut s);
            pages[slot] = s.0;
            scene.simulate(&pages, &mut frame.0);
            if let Some(arrow) = i.arrow() {
                view::arrow(&mut frame, arrow);
            }
            for row in frame.0.chunks_exact(1080).step_by(2) {
                for px in row.iter().step_by(2) {
                    out.write_all(&px.to_be_bytes()[1..]).unwrap();
                }
            }
        }
    }
    #[test]
    fn desktop_preview() {
        let mut d = Desk::new();
        d.motor = true;
        d.motor_status = ("GPIO8 pret", 0xc7);
        d.ui.icons[0] = Some(Lab);
        d.ui.icons[16] = Some(Notes);
        d.simulate(1);
        d.simulate(2);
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
        let mut s = Screen(vec![0; 1080 * 2400], 0);
        let mut v = view::Display::default();
        d.open(Settings);
        d.open(Watch);
        d.open(Calc);
        d.open(Notes);
        d.push(b"N"[0]);
        d.push(b"O"[0]);
        d.push(b"X"[0]);
        for page in [
            Home, Notes, Calc, Watch, Power, Quick, Alerts, Recent, Library, Category, Search,
            Countdown, About, Radio, Focus, Settings, Lab, Music, Security, Code, Locked, Second,
        ] {
            d.open(page);
            d.ms += 600;
            let mut reference = Screen(vec![0xff0b1018; 1080 * 2400], 23);
            view::Display::default().draw(&d, &mut reference);
            s.1 = 0;
            for super::super::Rect(x, y, w, h, color) in view::plan(&d).0 {
                assert!(x + w <= 1080 && y + h <= 2400 && (y | h) & 1 == 0 && w > 0 && h > 0);
                for j in y..y + h {
                    let a = (j * 1080 + x) as usize;
                    s.0[a..a + w as usize].fill(color);
                }
            }
            v.draw(&d, &mut s);
            assert!(s.0 == reference.0, "GPU layout differs on {page:?}");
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
            if page == Recent {
                view::deck_cpu(&mut s, &d);
            }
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
