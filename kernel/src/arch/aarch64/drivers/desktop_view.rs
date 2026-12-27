//! Fixed Topaz layout. CPU text and decorations never overlap live A2D fields.
use super::*;
use core::fmt::{self, Write};

const FONT: &[u8; 95 * 4097] = include_bytes!(env!("NOX_DESKTOP_FONT"));
const BG: u32 = 0xff0b1018;
const CARD: u32 = 0xff192434;
const WHITE: u32 = 0xfff0f5ff;
const MUTE: u32 = 0xff9aafc9;
const MINT: u32 = 0xff60efc5;
const SUN: u32 = 0xffffc568;
const BLUE: u32 = 0xff95bcff;
const PINK: u32 = 0xffff97ad;

struct Label([u8; 64], usize);
impl Write for Label {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let n = (64 - self.1).min(s.len());
        self.0[self.1..self.1 + n].copy_from_slice(&s.as_bytes()[..n]);
        self.1 += n;
        Ok(())
    }
}
macro_rules! label {
 ($c:expr,$x:expr,$y:expr,$size:expr,$fg:expr,$bg:expr,$($arg:tt)*)=>{
    {let mut s=Label([0;64],0);let _=write!(s,$($arg)*);$c.text($x,$y,$size,$fg,$bg,&s.0[..s.1]);}
 }
}
fn mix(bg: u32, fg: u32, a: u32) -> u32 {
    let mut color = 0xff000000;
    for shift in [0, 8, 16] {
        color |= ((((bg >> shift) & 255) * (255 - a) + ((fg >> shift) & 255) * a) / 255) << shift;
    }
    color
}
pub(super) trait Canvas {
    fn pixel(&mut self, x: usize, y: usize, color: u32);
    fn rect(&mut self, x: usize, y: usize, w: usize, h: usize, c: u32) {
        for j in y..y + h {
            for i in x..x + w {
                self.pixel(i, j, c);
            }
        }
    }
    fn card(&mut self, x: usize, y: usize, w: usize, h: usize, c: u32) {
        let r = 36.min(w / 2).min(h / 2);
        for row in 0..h {
            let d = r.saturating_sub(row.min(h - 1 - row));
            let inset = r - (r * r - d * d).isqrt();
            self.rect(x + inset, y + row, w - 2 * inset, 1, c);
        }
    }
    fn text(&mut self, mut x: usize, y: usize, size: usize, fg: u32, bg: u32, bytes: &[u8]) {
        for &b in bytes {
            let base = (b.clamp(32, 126) - 32) as usize * 4097;
            let width = (FONT[base] as usize * size + 23) / 46;
            for j in 0..64 * size / 46 {
                for i in 0..64 * size / 46 {
                    let a = FONT[base + 1 + (j * 46 / size) * 64 + i * 46 / size] as u32;
                    if a != 0 && x + i < 1080 {
                        self.pixel(x + i, y + j, mix(bg, fg, a));
                    }
                }
            }
            x += width;
        }
    }
}
#[cfg(not(test))]
pub(super) struct Surface;
#[cfg(not(test))]
impl Canvas for Surface {
    #[inline(always)]
    fn pixel(&mut self, x: usize, y: usize, c: u32) {
        if x < 1080 && y < 2400 {
            unsafe {
                core::ptr::write_volatile((0x5c000000 as *mut u32).add(y * 1080 + x), c);
            }
        }
    }
}

fn app(p: Page) -> (&'static str, &'static str, u32) {
    match p {
        Calc => ("Calcul", "+", BLUE),
        Notes => ("Notes", "N", SUN),
        Watch => ("Chrono", "O", PINK),
        Power => ("Energie", "%", MINT),
        Home => ("Accueil", "", MINT),
        Recent => ("Recents", "", BLUE),
        Alerts => ("Notifications", "", PINK),
        Quick => ("Reglages", "", MINT),
    }
}
fn tile(c: &mut impl Canvas, x: usize, y: usize, p: Page) {
    let (name, symbol, color) = app(p);
    c.card(x, y, 456, 274, CARD);
    c.card(x + 34, y + 32, 108, 108, color);
    c.text(x + 63, y + 42, 62, BG, color, symbol.as_bytes());
    c.text(x + 38, y + 175, 48, WHITE, CARD, name.as_bytes());
    c.text(x + 368, y + 40, 40, MUTE, CARD, b"/");
}
fn layout(c: &mut impl Canvas, p: Page) {
    c.rect(0, 0, 1080, 2400, BG);
    c.rect(60, 162, 960, 2, CARD);
    c.text(60, 235, 32, MINT, BG, b"NOX    /    37");
    c.text(60, 318, 76, WHITE, BG, app(p).0.as_bytes());
    match p {
        Home => {
            c.card(60, 500, 960, 410, CARD);
            c.text(108, 556, 34, BLUE, CARD, b"Session en cours");
            // Stacked arcs at the right of the uptime card.
            for i in 0..5 {
                let col = mix(BLUE, MINT, i * 60);
                c.card(
                    708 + i as usize * 51,
                    600 - (i as usize % 3) * 32,
                    34,
                    142 + i as usize * 14,
                    col,
                );
            }
            for (i, p) in APPS.into_iter().enumerate() {
                tile(c, 60 + i % 2 * 480, 1440 + i / 2 * 300, p);
            }
        }
        Recent => {}
        Power | Quick => {
            c.card(60, 510, 960, 430, CARD);
            c.text(104, 550, 34, MUTE, CARD, b"Batterie");
            c.text(60, 1560, 36, MUTE, BG, b"SM5602    /    BQ25890");
            c.text(60, 1640, 36, MUTE, BG, b"Charge en lecture seule");
        }
        Alerts => {}
        Calc => {
            c.card(60, 500, 960, 254, CARD);
            c.text(68, 2070, 30, MUTE, BG, b"Calcul entier");
            for (i, &key) in KEYS.iter().enumerate() {
                let x = 60 + i % 4 * 240;
                let y = 820 + i / 4 * 300;
                let col = if key == b'=' {
                    MINT
                } else if i % 4 == 3 {
                    BLUE
                } else {
                    CARD
                };
                c.card(x, y, 230, 288, col);
                c.text(
                    x + 86,
                    y + 90,
                    72,
                    if col == CARD { WHITE } else { BG },
                    col,
                    &[key],
                );
            }
        }
        Notes => {
            c.card(60, 490, 960, 650, CARD);
            c.text(60, 1190, 34, SUN, BG, b"En RAM   /   Efface au redemarrage");
            for (i, &key) in LETTERS.iter().enumerate() {
                let x = 40 + i % 10 * 100;
                let y = 1300 + i / 10 * 180;
                c.card(x, y, 90, 168, CARD);
                c.text(x + 24, y + 52, 46, WHITE, CARD, &[key]);
            }
            c.card(40, 1840, 690, 168, CARD);
            c.text(300, 1890, 43, WHITE, CARD, b"Espace");
            c.card(740, 1840, 290, 168, SUN);
            c.text(802, 1890, 43, BG, SUN, b"Effacer");
        }
        Watch => {
            c.card(60, 580, 960, 450, CARD);
            c.text(105, 638, 36, PINK, CARD, b"Temps ecoule");
            c.card(540, 1220, 470, 228, CARD);
            c.text(680, 1298, 48, WHITE, CARD, b"Reset");
        }
    }
    if matches!(p, Quick | Power | Home) {
        c.text(60, 1010, 38, WHITE, BG, b"Luminosite");
    }
    c.rect(60, 2160, 960, 2, CARD);
    for (i, title) in ["Retour", "Accueil", "Recents"].iter().enumerate() {
        c.text(
            110 + 350 * i,
            2210,
            38,
            if i == 1 { MINT } else { WHITE },
            BG,
            title.as_bytes(),
        );
    }
    c.card(386, 2342, 308, 12, WHITE);
}

#[derive(Default)]
pub(super) struct Display {
    page: Option<Page>,
    status: Option<(u8, Option<u8>, Option<Charge>)>,
    pulse: Option<u64>,
    digits: [u8; 12],
    thermal: Option<Option<i16>>,
    power: Option<(Option<Gauge>, Option<Charge>)>,
    level: Option<(u8, bool, bool)>,
    calc: Option<Calculator>,
    note: Option<usize>,
    running: Option<bool>,
}
impl Display {
    pub(super) fn draw(&mut self, d: &Desk, c: &mut impl Canvas) {
        if self.page != Some(d.page) {
            *self = Self {
                page: Some(d.page),
                ..Self::default()
            };
            layout(c, d.page);
            if d.page == Recent {
                if d.recent[0].is_none() {
                    c.text(60, 540, 40, MUTE, BG, b"Aucune application ouverte");
                }
                for (i, p) in d.recent.iter().enumerate() {
                    if let Some(p) = p {
                        tile(c, 60, 480 + i * 300, *p);
                        c.text(580, 585 + i * 300, 40, MUTE, BG, b"Reprendre");
                    }
                }
            }
        }
        let status = (d.alerts, d.gauge.map(|g| g.percent), d.charge);
        if self.status != Some(status) {
            self.status = Some(status);
            c.rect(60, 52, 960, 82, BG);
            label!(
                c,
                60,
                68,
                34,
                WHITE,
                BG,
                "Infos   {}",
                d.alerts.count_ones()
            );
            if d.charge.is_some_and(|v| v.online) {
                c.text(680, 68, 34, MINT, BG, b"USB");
            }
            if let Some(g) = d.gauge {
                label!(c, 845, 68, 34, WHITE, BG, "{}%", g.percent);
            } else {
                c.text(845, 68, 34, MUTE, BG, b"--%");
            }
            if d.page == Alerts {
                c.rect(60, 476, 960, 1010, BG);
                if d.alerts == 0 {
                    c.text(60, 550, 44, MUTE, BG, b"Aucune notification");
                } else {
                    let mut y = 480;
                    let usb = if d.charge.is_some_and(|v| v.online) {
                        "Alimentation detectee"
                    } else {
                        "Alimentation debranchee"
                    };
                    for (i, msg) in ["Bureau NOX pret", usb, "Batterie faible"]
                        .iter()
                        .enumerate()
                    {
                        if d.alerts & (1 << i) != 0 {
                            c.card(60, y, 960, 208, CARD);
                            c.text(110, y + 68, 42, WHITE, CARD, msg.as_bytes());
                            y += 234;
                        }
                    }
                    c.text(60, 1340, 42, MINT, BG, b"Tout effacer");
                }
            }
        }
        if d.slider() && self.level != Some((d.step, d.sent, d.fault)) {
            self.level = Some((d.step, d.sent, d.fault));
            c.rect(60, 1300, 960, 95, BG);
            if d.fault {
                c.text(60, 1310, 36, PINK, BG, b"DSI indisponible");
            } else {
                label!(
                    c,
                    60,
                    1310,
                    36,
                    MUTE,
                    BG,
                    "{}%    /    {}",
                    d.step * 5,
                    if d.sent { "DSI" } else { "Prereglage" }
                );
            }
        }
        if matches!(d.page, Quick | Power) && self.power != Some((d.gauge, d.charge)) {
            self.power = Some((d.gauge, d.charge));
            c.rect(105, 622, 870, 285, CARD);
            if let Some(g) = d.gauge {
                label!(c, 105, 635, 72, WHITE, CARD, "{}%", g.percent);
                label!(c, 105, 790, 38, MINT, CARD, "{} mV   {:+} mA", g.mv, g.ma);
            } else {
                c.text(105, 650, 40, MUTE, CARD, b"Jauge absente");
            }
            if let Some(v) = d.charge {
                c.text(
                    590,
                    665,
                    40,
                    BLUE,
                    CARD,
                    [b"Repos".as_slice(), b"Precharge", b"En charge", b"Termine"][v.phase as usize],
                );
            }
        }
        if matches!(d.page, Power | Quick) && self.thermal != Some(d.gpu_temp) {
            self.thermal = Some(d.gpu_temp);
            c.rect(60, 1780, 960, 90, BG);
            if let Some(t) = d.gpu_temp {
                label!(
                    c,
                    60,
                    1780,
                    38,
                    BLUE,
                    BG,
                    "Adreno 610     {}{}.{} C",
                    if t < 0 { "-" } else { "" },
                    t.unsigned_abs() / 10,
                    t.unsigned_abs() % 10
                );
            } else {
                c.text(60, 1780, 38, MUTE, BG, b"Temperature GPU indisponible");
            }
        }
        if matches!(d.page, Home | Watch) {
            let time = if d.page == Watch {
                d.watch.time(d.ms)
            } else {
                d.ms
            };
            let stamp = if d.page == Watch {
                time / 100
            } else {
                time / 1000
            };
            if self.pulse != Some(stamp) {
                self.pulse = Some(stamp);
                let mut line = Label([0; 64], 0);
                let (y, size) = if d.page == Home {
                    let _ = write!(
                        line,
                        "{:02}:{:02}:{:02}",
                        time / 3600000,
                        time / 60000 % 60,
                        time / 1000 % 60
                    );
                    (642, 94)
                } else {
                    let _ = write!(
                        line,
                        "{:02}:{:02}.{}",
                        time / 60000,
                        time / 1000 % 60,
                        time / 100 % 10
                    );
                    (735, 100)
                };
                // Fixed-width cells avoid moving adjacent digits or flashing
                // the whole timer when only its low digit has changed.
                let mut x = 104;
                for (i, &ch) in line.0[..line.1.min(12)].iter().enumerate() {
                    let width = if ch.is_ascii_digit() { 72 } else { 36 };
                    if self.digits[i] != ch {
                        let base = (ch - 32) as usize * 4097;
                        for j in 0..size * 64 / 46 {
                            for k in 0..width {
                                let alpha = FONT[base + 1 + j * 46 / size * 64 + k * 46 / size];
                                c.pixel(x + k, y + j, mix(CARD, WHITE, alpha.into()));
                            }
                        }
                        self.digits[i] = ch;
                    }
                    x += width;
                }
            }
            if d.page == Watch && self.running != Some(d.watch.start.is_some()) {
                self.running = Some(d.watch.start.is_some());
                c.card(60, 1220, 470, 228, MINT);
                c.text(
                    190,
                    1298,
                    48,
                    BG,
                    MINT,
                    if d.watch.start.is_some() {
                        b"Pause"
                    } else {
                        b"Depart"
                    },
                );
            }
        }
        if d.page == Calc && self.calc != Some(d.calc) {
            self.calc = Some(d.calc);
            c.rect(102, 540, 880, 176, CARD);
            if d.calc.error {
                c.text(110, 572, 58, PINK, CARD, b"Erreur");
            } else {
                label!(
                    c,
                    110,
                    572,
                    75,
                    WHITE,
                    CARD,
                    "{} {}",
                    d.calc.value,
                    if d.calc.op == 0 {
                        ' '
                    } else {
                        d.calc.op as char
                    }
                );
            }
        }
        if d.page == Notes && self.note != Some(d.len) {
            let old = self.note.unwrap_or(0);
            self.note = Some(d.len);
            for i in old.min(d.len)..old.max(d.len) {
                let x = 98 + i % 24 * 36;
                let y = 540 + i / 24 * 90;
                c.rect(x, y, 36, 64, CARD);
                if i < d.len {
                    c.text(x, y, 30, WHITE, CARD, &[d.note[i / 24][i % 24]]);
                }
            }
        }
    }
}
