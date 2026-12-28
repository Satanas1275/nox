//! Fixed Topaz layout. CPU text and decorations never overlap live A2D fields.
use super::super::{Panel, Rect};
use super::*;
use core::fmt::{self, Write};

const FONT: &[u8; 95 * 4101 + 22 * 4096] = include_bytes!(env!("NOX_DESKTOP_FONT"));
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
    fn prefilled(&mut self, _r: Rect) -> bool {
        false
    }
    fn card(&mut self, x: usize, y: usize, w: usize, h: usize, c: u32) {
        self.rounded(x, y, w, h, c, false);
    }
    // Static, non-overlapping tiles. Offload the inscribed rectangle
    // and only paint the curved margins in software.
    fn tile(&mut self, x: usize, y: usize, w: usize, h: usize, c: u32) {
        self.rounded(x, y, w, h, c, true);
    }
    fn rounded(&mut self, x: usize, y: usize, w: usize, h: usize, c: u32, tile: bool) {
        let r = 86.min(w / 2).min(h / 2);
        let inset = |row: usize| {
            let d = r.saturating_sub(row.min(h - 1 - row));
            r - (r.pow(4) - d.pow(4)).isqrt().isqrt()
        };
        if h < 6 {
            self.rect(x, y, w, h, c);
            return;
        }
        let top = (r / 3 + 1 + y).next_multiple_of(2) - y;
        let bottom = (y + h - r / 3 - 1) & !1;
        let side = inset(top.min(y + h - bottom));
        let gpu = tile
            && self.prefilled(Rect(
                (x + side) as u32,
                (y + top) as u32,
                (w - 2 * side) as u32,
                (bottom - y - top) as u32,
                c,
            ));
        for row in 0..h {
            let pad = inset(row);
            if gpu && (top..bottom - y).contains(&row) {
                if pad < side {
                    self.rect(x + pad, y + row, side - pad, 1, c);
                    self.rect(x + w - side, y + row, side - pad, 1, c);
                }
            } else {
                self.rect(x + pad, y + row, w - 2 * pad, 1, c);
            }
        }
    }
    fn text(&mut self, mut x: usize, y: usize, size: usize, fg: u32, bg: u32, bytes: &[u8]) {
        for &b in bytes {
            let base = (b.clamp(32, 126) - 32) as usize * 4101;
            let width = (FONT[base] as usize * size + 23) / 46;
            let bound = |i: usize| {
                (FONT[base + i] as usize * size)
                    .div_ceil(46)
                    .min(64 * size / 46)
            };
            for j in bound(2)..bound(4) {
                let row = base + 5 + j * 46 / size * 64;
                for i in bound(1)..bound(3) {
                    let a = FONT[row + i * 46 / size] as u32;
                    if a != 0 && x + i < 1080 {
                        self.pixel(x + i, y + j, if a == 255 { fg } else { mix(bg, fg, a) });
                    }
                }
            }
            x += width;
        }
    }
}
// Reuse the desktop clear submission: 1 background + 22 tile slots.
// Empty slots repeat a background pixel pair outside all UI regions.
struct Plan(Panel, usize);
impl Canvas for Plan {
    fn pixel(&mut self, _: usize, _: usize, _: u32) {}
    fn rect(&mut self, _: usize, _: usize, _: usize, _: usize, _: u32) {}
    fn text(&mut self, _: usize, _: usize, _: usize, _: u32, _: u32, _: &[u8]) {}
    fn prefilled(&mut self, r: Rect) -> bool {
        if self.1 < 23 {
            self.0 .0[self.1] = r;
            self.1 += 1;
        }
        true
    }
}
pub(super) fn plan(d: &Desk) -> Panel {
    let mut p = Plan(Panel([Rect(0, 0, 2, 2, BG); 23], false), 1);
    p.0 .0[0] = Rect(0, 0, 1080, 2400, BG);
    layout(&mut p, d);
    p.0
}
#[cfg(not(test))]
pub(super) struct Surface(pub usize, pub usize, pub usize, pub bool);
pub(super) fn arrow(c: &mut impl Canvas, (left, y, delta): (bool, usize, usize)) {
    let at = 24 + delta / 3;
    let x = if left { at } else { 1080 - at };
    let radius = 24 + delta / 8;
    let fg = if delta > 160 { MINT } else { WHITE };
    c.card(x - radius, y - radius, 2 * radius, 2 * radius, CARD);
    for j in 0..39usize {
        let d = j.abs_diff(19);
        c.rect(
            if left { x + d - 13 } else { x + 5 - d },
            y + j - 20,
            9,
            5,
            fg,
        );
    }
}
#[cfg(not(test))]
impl Canvas for Surface {
    fn prefilled(&mut self, _: Rect) -> bool {
        self.0 += 1;
        self.0 <= 22
    }
    // MMU off: aligned paired stores, scalar ends for odd coordinates.
    fn rect(&mut self, x: usize, y: usize, w: usize, h: usize, c: u32) {
        if x >= 1080 || y >= 2400 {
            return;
        }
        self.3 = true;
        let pair = (u64::from(c) << 32) | u64::from(c);
        let end = (x + w).min(1080);
        for row in y..(y + h).min(2400) {
            let mut col = x;
            if col % 2 != 0 && col < end {
                self.pixel(col, row, c);
                col += 1;
            }
            let n = (end - col) / 16;
            if n > 0 {
                let ptr = self.1 + (row * self.2 + col) * 4;
                unsafe {
                    core::arch::asm!(
                        "2:", "stp {v}, {v}, [{ptr}]", "stp {v}, {v}, [{ptr}, #16]",
                        "stp {v}, {v}, [{ptr}, #32]", "stp {v}, {v}, [{ptr}, #48]",
                        "add {ptr}, {ptr}, #64","subs {n}, {n}, #1","b.ne 2b",
                        v=in(reg) pair,ptr=inout(reg) ptr=>_,n=inout(reg) n=>_,options(nostack)
                    );
                }
                col += 16 * n;
            }
            for i in col..end {
                self.pixel(i, row, c);
            }
        }
    }
    #[inline(always)]
    fn pixel(&mut self, x: usize, y: usize, c: u32) {
        if x < 1080 && y < 2400 {
            unsafe {
                self.3 = true;
                core::ptr::write_volatile((self.1 as *mut u32).add(y * self.2 + x), c);
            }
        }
    }
}

fn accent(p: Page) -> u32 {
    match p {
        Calc => BLUE,
        Notes => SUN,
        Watch => PINK,
        Power => MINT,
        Focus => 0xffbea5ff,
        Radio => 0xff70deff,
        Countdown => 0xffff956c,
        _ => 0xffd5e0f6,
    }
}

fn icon(c: &mut impl Canvas, p: Page, x: usize, y: usize) {
    let tint = accent(p);
    c.card(x, y, 148, 148, tint);
    let mut r = |dx, dy, w, h, col| c.card(x + dx, y + dy, w, h, col);
    match p {
        Calc => {
            r(32, 28, 84, 20, BG);
            for i in 0..3 {
                for j in 0..2 {
                    r(32 + 32 * i, 64 + 32 * j, 20, 20, BG);
                }
            }
        }
        Notes => {
            r(34, 26, 80, 96, BG);
            for i in 0..3 {
                r(48, 46 + i * 20, if i == 2 { 32 } else { 52 }, 8, tint);
            }
        }
        Power => {
            r(22, 46, 96, 58, BG);
            r(120, 62, 8, 26, BG);
            r(31, 55, 78, 40, tint);
            r(36, 60, 46, 30, BG);
        }
        Focus => {
            r(28, 30, 88, 88, BG);
            r(55, 17, 76, 76, tint);
        }
        Countdown => {
            r(36, 28, 76, 10, BG);
            r(36, 110, 76, 10, BG);
            for j in 0..35 {
                let w = 64 - j - j * 3 / 4;
                r(74 - w / 2, 38 + j, w, 2, BG);
                r(74 - w / 2, 108 - j, w, 2, BG);
            }
        }
        Watch => {
            r(33, 38, 82, 82, BG);
            r(44, 49, 60, 60, tint);
            r(56, 21, 36, 10, BG);
            r(69, 55, 10, 30, BG);
            r(69, 76, 23, 9, BG);
        }
        Radio => {
            for i in 0..4 {
                r(29 + 24 * i, 88 - 20 * i, 16, 24 + i * 20, BG);
            }
        }
        Settings => {
            for i in 0..3 {
                r(27, 39 + 30 * i, 94, 8, BG);
                r(if i == 1 { 80 } else { 43 }, 31 + 30 * i, 24, 24, BG);
            }
        }
        _ => {
            r(62, 27, 24, 24, BG);
            r(65, 62, 18, 56, BG);
        }
    }
}
fn center(c: &mut impl Canvas, x: usize, y: usize, size: usize, col: u32, bg: u32, name: &str) {
    let w: usize = name
        .bytes()
        .map(|b| (FONT[(b.clamp(32, 126) - 32) as usize * 4101] as usize * size + 23) / 46)
        .sum();
    c.text(x.saturating_sub(w / 2), y, size, col, bg, name.as_bytes());
}
fn launcher(c: &mut impl Canvas, d: &Desk) {
    if d.page == Home {
        // Sparse contour lines behind unused icon rows.
        for band in 0..21usize {
            for x in 0..1080usize {
                let u = (x as i32 - 470 + band as i32 * 7).abs();
                let y = 1110 + band * 19 + (u * u / 1420) as usize;
                let col = mix(0xff14345a, 0xff218581, band as u32 * 10);
                c.pixel(x, y, col);
                c.pixel(x, y + 1, col);
            }
        }
        for (i, title) in ["Batterie", "Minuteur"].iter().enumerate() {
            let x = 60 + i * 490;
            c.tile(x, 240, 464, 460, CARD);
            symbol(c, x + 90, 333, [14, 19][i], [MINT, SUN][i], CARD);
            c.text(x + 53, 564, 42, WHITE, CARD, title.as_bytes());
        }
    } else {
        c.tile(60, 204, 960, 180, CARD);
        c.text(118, 256, 43, MUTE, CARD, b"Rechercher une app");
        for (i, title) in [
            "Suggestions",
            "Ajouts recents",
            "Utilitaires",
            "Organisation",
        ]
        .iter()
        .enumerate()
        {
            let x = 60 + i % 2 * 490;
            let y = 430 + i / 2 * 456;
            c.tile(x, y, 470, 423, CARD);
            c.text(x + 38, y + 37, 41, WHITE, CARD, title.as_bytes());
            for (j, p) in d.group(i).iter().enumerate() {
                icon(c, *p, x + 44 + j * 230, y + 129);
                center(c, x + 118 + 230 * j, y + 304, 28, MUTE, CARD, p.name());
            }
        }
    }
    for i in 0..2 {
        c.card(
            502 + i * 50,
            1830,
            24,
            24,
            if (i == 0) == (d.page == Home) {
                MINT
            } else {
                CARD
            },
        );
    }
    c.tile(60, 1930, 960, 260, CARD);
    for (i, p) in DOCK.iter().enumerate() {
        icon(c, *p, 106 + i * 240, 1986);
    }
}

fn search(c: &mut impl Canvas, d: &Desk, old: &mut [Option<Page>; 4]) {
    c.card(60, 188, 750, 142, CARD);
    if d.qlen == 0 {
        c.text(102, 234, 37, MUTE, CARD, b"Rechercher");
    } else {
        c.text(102, 234, 34, WHITE, CARD, &d.query[..d.qlen]);
    }
    c.text(837, 230, 38, MINT, BG, b"Annuler");

    let (list, n) = d.results();
    for (i, slot) in old.iter_mut().enumerate() {
        let next = list[..n].get(d.scroll + i).copied();
        if *slot == next {
            continue;
        }
        let y = 350 + i * 152;
        if let Some(p) = next {
            c.card(66, y, 860, 140, CARD);
            c.card(94, y + 38, 64, 64, accent(p));
            c.text(201, y + 39, 43, WHITE, CARD, p.name().as_bytes());
        } else {
            c.rect(66, y, 860, 140, BG);
        }
        *slot = next;
    }
    if n == 0 {
        c.text(110, 398, 40, MUTE, BG, b"Aucun resultat");
    }
    for (i, ch) in b"ABCDEFGHIJKLMNOPQRSTUVWXYZ#".iter().enumerate() {
        let active = n > d.scroll && section(list[d.scroll].name()) == i as u8;
        c.rect(977, 330 + i * 36, 55, 36, BG);
        c.text(
            986,
            330 + i * 36,
            25,
            if active { MINT } else { MUTE },
            BG,
            &[*ch],
        );
    }
}

fn symbol(c: &mut impl Canvas, x: usize, y: usize, id: usize, fg: u32, bg: u32) {
    let start = 95 * 4101 + id * 4096;
    for j in 0..88 {
        for i in 0..88 {
            let a = FONT[start + j * 64 / 88 * 64 + i * 64 / 88] as u32;
            if a != 0 {
                c.pixel(
                    x + i - 44,
                    y + j - 44,
                    if a == 255 { fg } else { mix(bg, fg, a) },
                );
            }
        }
    }
}
fn quick(c: &mut impl Canvas, d: &Desk) {
    const DIM: u32 = 0xff72849a;
    const WELL: u32 = 0xff2b3a50;
    c.tile(60, 400, 464, 464, CARD);
    for id in 0..4 {
        let x = 184 + 216 * (id % 2);
        let y = 524 + 216 * (id / 2);
        for j in 0..170usize {
            let r = (85usize.pow(2) - j.abs_diff(85).pow(2)).isqrt();
            c.rect(x - r, y + j - 85, r * 2, 1, WELL);
        }
        symbol(c, x, y, id, MUTE, WELL);
    }
    c.tile(550, 400, 464, 464, CARD);
    symbol(c, 782, 520, 21, DIM, CARD);
    center(c, 782, 591, 42, WHITE, CARD, "A l'arret");
    for i in 0..3 {
        symbol(c, 646 + i * 136, 746, 4 + i, DIM, CARD);
    }
    for (i, id) in [7, 8, 12, 13, 14, 19, 17, 18, 15, 16]
        .into_iter()
        .enumerate()
    {
        let x = 60 + i % 4 * 245;
        let y = if i < 2 { 890 } else { 1380 + (i - 2) / 4 * 245 };
        let x = if i < 2 { x } else { 60 + (i - 2) % 4 * 245 };
        c.tile(x, y, 220, 220, CARD);
        symbol(
            c,
            x + 110,
            y + 110,
            id,
            if i < 4 {
                DIM
            } else {
                [MINT, SUN, BLUE, SUN, PINK, WHITE][i - 4]
            },
            CARD,
        );
    }
    c.tile(60, 1135, 464, 220, CARD);
    symbol(c, 151, 1245, 9, 0xffbea5ff, CARD);
    c.text(
        218,
        1217,
        32,
        WHITE,
        CARD,
        if d.focus == 0 {
            b"Concentration"
        } else {
            MODES[d.focus].as_bytes()
        },
    );
    c.tile(795, 890, 220, 464, CARD);
    symbol(c, 905, 1254, 11, DIM, CARD);
    center(c, 540, 1960, 31, MUTE, BG, "Commandes grises indisponibles");
}
fn brightness(c: &mut impl Canvas, step: u8, old: Option<u8>, fault: bool) {
    let split = |s: u8| 1354 - 464 * s as usize / 16;
    let cut = split(step);
    let prev = old.map(split);
    for y in 890..1354usize {
        if prev.is_some_and(|last| (y < last) == (y < cut)) {
            continue;
        }
        let d = 86usize.saturating_sub((y - 890).min(1353 - y));
        let inset = 86 - (86usize.pow(4) - d.pow(4)).isqrt().isqrt();
        c.rect(
            550 + inset,
            y,
            220 - 2 * inset,
            1,
            if y < cut { CARD } else { SUN },
        );
    }
    c.card(608, 1202, 104, 104, BG);
    symbol(c, 660, 1254, 10, if fault { PINK } else { SUN }, BG);
}
// Integer keyframes, quantized to avoid redrawing settled cards.
fn spring(ms: u64, delay: u64) -> usize {
    let t = ms.saturating_sub(delay);
    let k = [74, 52, 30, 12, 4, 0, 3, 7, 10, 12, 13, 12];
    k[(t / 22).min(11) as usize]
}
fn notifications(c: &mut impl Canvas, d: &Desk, old: &mut [usize; 4], reset: bool) {
    if reset {
        if *old != [0; 4] {
            c.rect(60, 465, 960, 1270, BG);
        }
        *old = [usize::MAX; 4];
        if d.alerts == 0 {
            c.text(60, 570, 42, MUTE, BG, b"Aucune notification");
        }
    }
    let usb = if d.charge.is_some_and(|v| v.online) {
        "Alimentation detectee"
    } else {
        "Alimentation debranchee"
    };
    let items = [
        ("Systeme", "Bureau NOX pret"),
        ("Energie", usb),
        ("Energie", "Batterie faible"),
        ("Minuteur", "Temps ecoule"),
    ];
    for (row, bit) in (0..4)
        .rev()
        .filter(|b| d.alerts & (1 << b) != 0)
        .enumerate()
    {
        let delay = row as u64 * 72;
        if d.ms - d.entered < delay {
            continue;
        }
        let shift = spring(d.ms - d.entered, delay);
        if old[row] == shift {
            continue;
        }
        let y = 498 + row * 278;
        let top = y + shift;
        if old[row] != usize::MAX {
            // Only erase the exposed edge and curved corners. The new
            // opaque card covers all the previous content in the middle.
            let prev = y + old[row];
            let h = prev.abs_diff(top);
            let start = if top > prev { prev } else { top + 198 };
            c.rect(60, start, 960, h, BG);
            let corner = if top > prev { top } else { top + 198 - 86 };
            for x in [60, 934] {
                c.rect(x, corner, 86, 86, BG);
            }
        }
        old[row] = shift;
        c.card(60, top, 960, 198, CARD);
        let tint = [BLUE, MINT, SUN, PINK][bit];
        c.card(100, top + 53, 90, 90, tint);
        c.text(123, top + 68, 45, BG, tint, &[b"N+!T"[bit]]);
        c.text(226, top + 32, 35, MUTE, CARD, items[bit].0.as_bytes());
        c.text(226, top + 94, 40, WHITE, CARD, items[bit].1.as_bytes());
    }
}

fn layout(c: &mut impl Canvas, d: &Desk) {
    let p = d.page;
    if !matches!(p, Home | Library | Search | Quick | Recent) {
        c.text(60, 210, 29, MINT, BG, b"NOX    /    41");
        c.text(60, 296, 67, WHITE, BG, p.name().as_bytes());
    }
    match p {
        Home | Library => launcher(c, d),
        Search => {
            for (i, &key) in LETTERS.iter().enumerate() {
                let x = 40 + i % 10 * 100;
                let y = 1370 + i / 10 * 168;
                c.tile(x, y, 90, 156, CARD);
                c.text(x + 24, y + 48, 44, WHITE, CARD, &[key]);
            }
            c.tile(40, 1880, 652, 195, CARD);
            c.text(266, 1944, 40, WHITE, CARD, b"Espace");
            c.tile(710, 1880, 330, 195, BLUE);
            c.text(798, 1944, 40, BG, BLUE, b"Effacer");
        }
        Quick => quick(c, d),
        Settings => {
            for (i, p) in DETAILS.iter().enumerate() {
                let y = 480 + i * 250;
                c.tile(60, y, 960, 230, CARD);
                symbol(c, 180, y + 115, [2, 14, 9, 20][i], accent(*p), CARD);
                c.text(275, y + 80, 48, WHITE, CARD, p.name().as_bytes());
                c.text(910, y + 78, 50, MUTE, CARD, b">");
            }
        }
        Focus | Countdown => {}
        About => {
            for (i, t) in [
                "NOX   /   ARM64",
                "Qualcomm   /   SM6225",
                "Adreno 610   /   A2D",
                "1080 x 2400",
                "Session RAM   /   V41",
                if d.direct {
                    "Rendu direct"
                } else {
                    "Composition GPU"
                },
            ]
            .iter()
            .enumerate()
            {
                c.text(65, 506 + i * 128, 46, WHITE, BG, t.as_bytes());
            }
        }
        Radio => {
            for (i, t) in ["Mode avion", "Donnees mobiles", "Wi-Fi", "Bluetooth"]
                .iter()
                .enumerate()
            {
                let x = 60 + i % 2 * 490;
                let y = 470 + i / 2 * 406;
                c.tile(x, y, 464, 380, CARD);
                symbol(c, x + 232, y + 108, i, MUTE, CARD);
                center(c, x + 232, y + 196, 40, WHITE, CARD, t);
                center(c, x + 232, y + 268, 31, MUTE, CARD, "Indisponible");
            }
            c.text(60, 1360, 35, MUTE, BG, b"Pilotes radio non charges");
        }
        Recent => {
            if d.recent[0].is_none() {
                center(c, 540, 1050, 49, WHITE, BG, "Aucune application ouverte");
            } else {
                let n = d.recent_count();
                for i in 0..n {
                    c.card(
                        540 + 48 * i - 24 * n,
                        2020,
                        24,
                        24,
                        if i == d.deck.index { MINT } else { CARD },
                    );
                }
                center(
                    c,
                    540,
                    2110,
                    31,
                    MUTE,
                    BG,
                    "Glisser vers le haut pour retirer",
                );
            }
        }
        Power => {
            c.tile(60, 510, 960, 430, CARD);
            c.text(104, 550, 34, MUTE, CARD, b"Batterie");
            c.text(60, 1560, 36, MUTE, BG, b"SM5602    /    BQ25890");
            c.text(60, 1640, 36, MUTE, BG, b"Charge en lecture seule");
        }
        Alerts => {
            c.text(772, 326, 36, MINT, BG, b"Effacer");
        }
        Calc => {
            c.tile(60, 500, 960, 254, CARD);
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
                c.tile(x, y, 230, 288, col);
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
            c.tile(60, 490, 960, 650, CARD);
            c.text(60, 1190, 34, SUN, BG, b"En RAM   /   Efface au redemarrage");
            for (i, &key) in LETTERS.iter().enumerate() {
                let x = 40 + i % 10 * 100;
                let y = 1300 + i / 10 * 180;
                c.tile(x, y, 90, 168, CARD);
                c.text(x + 24, y + 52, 46, WHITE, CARD, &[key]);
            }
            c.tile(40, 1840, 690, 168, CARD);
            c.text(300, 1890, 43, WHITE, CARD, b"Espace");
            c.tile(740, 1840, 290, 168, SUN);
            c.text(802, 1890, 43, BG, SUN, b"Effacer");
        }
        Watch => {
            c.tile(60, 1600, 960, 210, CARD);
            center(c, 540, 1670, 48, SUN, CARD, "Minuteur");
            c.tile(60, 580, 960, 450, CARD);
            c.text(105, 638, 36, PINK, CARD, b"Temps ecoule");
            c.tile(540, 1220, 470, 228, CARD);
            c.text(680, 1298, 48, WHITE, CARD, b"Reset");
        }
    }
    if p == Power {
        c.text(60, 1010, 38, WHITE, BG, b"Luminosite");
    }
    c.card(386, 2342, 308, 12, WHITE);
}

#[derive(Default)]
pub(super) struct Display {
    page: Option<Page>,
    recent: [Option<Page>; 8],
    quick_mode: usize,
    position: (i32, i32, usize),
    notifications: [usize; 4],

    rows: [Option<Page>; 4],
    query: Option<(usize, usize)>,
    motor: Option<(bool, bool, super::haptic::Report)>,
    mode: Option<usize>,
    countdown: Option<(u64, bool)>,
    status: Option<(u8, Option<u8>, Option<Charge>, usize)>,
    pulse: Option<u64>,
    digits: [u8; 12],
    thermal: Option<Option<i16>>,
    raw_soc: Option<Option<u16>>,
    power: Option<(Option<Gauge>, Option<Charge>)>,
    level: Option<(u8, bool, bool)>,
    calc: Option<Calculator>,
    note: Option<usize>,
    running: Option<bool>,
}
impl Display {
    pub(super) fn changed(&self, d: &Desk) -> bool {
        self.page != Some(d.page)
            || (matches!(d.page, Library | Recent) && self.recent != d.recent)
            || (d.page == Quick && self.quick_mode != d.focus)
            || (d.page == Recent && self.position != (d.deck.x, d.deck.lift, d.deck.index))
    }
    pub(super) fn draw(&mut self, d: &Desk, c: &mut impl Canvas) {
        if self.changed(d) {
            *self = Self {
                page: Some(d.page),
                recent: d.recent,
                quick_mode: d.focus,
                position: (d.deck.x, d.deck.lift, d.deck.index),
                ..Self::default()
            };

            layout(c, d);
        }
        if d.page == Search && self.query != Some((d.qlen, d.scroll)) {
            search(c, d, &mut self.rows);
            self.query = Some((d.qlen, d.scroll));
        }
        if d.page == Settings && self.motor != Some((d.haptic, d.motor, d.motor_status)) {
            self.motor = Some((d.haptic, d.motor, d.motor_status));
            c.card(60, 1480, 960, 230, CARD);
            c.text(125, 1550, 44, WHITE, CARD, b"Vibrations");
            c.card(60, 1760, 960, 190, CARD);
            c.text(
                125,
                1820,
                42,
                if d.motor && d.haptic { MINT } else { MUTE },
                CARD,
                b"Tester   /   110 ms",
            );
            c.rect(60, 1980, 960, 100, BG);
            let (msg, code) = d.motor_status;
            if d.motor && code != 0xc7 {
                label!(c, 100, 2000, 34, MUTE, BG, "{}   {} ms", msg, code);
            } else {
                label!(c, 100, 2000, 34, MUTE, BG, "{}   0x{:X}", msg, code);
            }
            if d.motor {
                c.card(795, 1540, 174, 104, if d.haptic { MINT } else { MUTE });
                c.card(if d.haptic { 875 } else { 805 }, 1550, 84, 84, BG);
            } else {
                c.text(634, 1554, 34, MUTE, CARD, b"Indisponibles");
            }
        }
        if d.page == Focus && self.mode != Some(d.focus) {
            self.mode = Some(d.focus);
            for (i, title) in MODES.iter().enumerate() {
                let y = 480 + i * 270;
                let (bg, fg) = if i == d.focus {
                    (MINT, BG)
                } else {
                    (CARD, WHITE)
                };
                c.card(60, y, 960, 246, bg);
                c.text(126, y + 88, 48, fg, bg, title.as_bytes());
            }
            c.text(
                60,
                1710,
                33,
                MUTE,
                BG,
                b"Hors mode normal, le badge est masque.",
            );
        }
        if d.page == Countdown {
            let time = d.deadline.map_or(d.minutes as u64 * 60, |end| {
                end.saturating_sub(d.ms).div_ceil(1000)
            });
            let running = d.deadline.is_some();
            if self.countdown != Some((time, running)) {
                c.rect(60, 550, 960, 320, BG);
                label!(
                    c,
                    195,
                    598,
                    172,
                    WHITE,
                    BG,
                    "{:02}:{:02}",
                    time / 60,
                    time % 60
                );
                if self.countdown.map(|v| v.1) != Some(running) {
                    c.rect(60, 1030, 960, 245, BG);
                    if !running {
                        for (i, title) in ["- 1 min", "+ 1 min"].iter().enumerate() {
                            c.card(60 + i * 490, 1040, 470, 230, CARD);
                            c.text(204 + i * 490, 1112, 48, WHITE, CARD, title.as_bytes());
                        }
                    }
                    c.card(60, 1390, 960, 240, MINT);
                    center(
                        c,
                        540,
                        1464,
                        57,
                        BG,
                        MINT,
                        if running { "Annuler" } else { "Demarrer" },
                    );
                }
                self.countdown = Some((time, running));
            }
        }
        if d.page == Quick && self.level != Some((d.step, d.sent, d.fault)) {
            brightness(c, d.step, self.level.map(|l| l.0), d.fault);
            self.level = Some((d.step, d.sent, d.fault));
        }
        if d.page == Home {
            let time = d.deadline.map_or(d.minutes as u64 * 60, |end| {
                end.saturating_sub(d.ms).div_ceil(1000)
            });
            if self.countdown != Some((time, d.deadline.is_some())) {
                self.countdown = Some((time, d.deadline.is_some()));
                c.rect(593, 397, 382, 142, CARD);
                label!(
                    c,
                    598,
                    415,
                    96,
                    SUN,
                    CARD,
                    "{:02}:{:02}",
                    time / 60,
                    time % 60
                );
            }
            if self
                .status
                .is_none_or(|s| s.1 != d.gauge.map(|g| g.percent))
            {
                c.rect(105, 397, 382, 142, CARD);
                if let Some(g) = d.gauge {
                    label!(c, 110, 415, 96, MINT, CARD, "{}%", g.percent);
                } else {
                    c.text(110, 415, 96, MUTE, CARD, b"--%");
                }
            }
        }
        if d.page == About && self.pulse != Some(d.ms / 1000) {
            c.rect(60, 1250, 960, 286, BG);
            label!(
                c,
                60,
                1260,
                40,
                MINT,
                BG,
                "Derniere page   {} ms",
                d.last_draw_ms
            );
            label!(
                c,
                60,
                1380,
                40,
                MINT,
                BG,
                "Boucle tactile   {} ms",
                d.last_poll_ms
            );
            self.pulse = Some(d.ms / 1000);
        }
        let status = (d.alerts, d.gauge.map(|g| g.percent), d.charge, d.focus);
        if d.page == Alerts {
            notifications(c, d, &mut self.notifications, self.status != Some(status));
        }
        if self.status != Some(status) {
            self.status = Some(status);
            c.rect(60, 28, 960, 60, BG);
            if d.focus == 0 {
                label!(
                    c,
                    60,
                    35,
                    34,
                    WHITE,
                    BG,
                    "Infos   {}",
                    d.alerts.count_ones()
                );
            } else {
                c.text(60, 35, 32, MINT, BG, MODES[d.focus].as_bytes());
            }
            if d.charge.is_some_and(|v| v.online) {
                c.text(680, 35, 34, MINT, BG, b"USB");
            }
            if let Some(g) = d.gauge {
                label!(c, 845, 35, 34, WHITE, BG, "{}%", g.percent);
            } else {
                c.text(845, 35, 34, MUTE, BG, b"--%");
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
        if d.page == Power && self.raw_soc != Some(d.raw_soc) {
            self.raw_soc = Some(d.raw_soc);
            c.rect(60, 1910, 960, 85, BG);
            if let Some(raw) = d.raw_soc {
                label!(c, 60, 1920, 34, MUTE, BG, "SOC brut   0x{:04X}", raw);
            } else if d.gauge.is_none() {
                c.text(60, 1920, 34, MUTE, BG, b"Lecture I2C indisponible");
            }
        }
        if d.page == Power && self.power != Some((d.gauge, d.charge)) {
            self.power = Some((d.gauge, d.charge));
            c.rect(105, 622, 870, 285, CARD);
            if let Some(g) = d.gauge {
                label!(c, 105, 635, 72, WHITE, CARD, "{}%", g.percent);
                label!(c, 105, 790, 38, MINT, CARD, "{} mV   {:+} mA", g.mv, g.ma);
            } else {
                c.text(105, 650, 40, MUTE, CARD, b"Mesure indisponible");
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
        if d.page == Power && self.thermal != Some(d.gpu_temp) {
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
        if d.page == Watch {
            let time = d.watch.time(d.ms);
            let stamp = time / 100;
            if self.pulse != Some(stamp) {
                self.pulse = Some(stamp);
                let mut line = Label([0; 64], 0);
                let _ = write!(
                    line,
                    "{:02}:{:02}.{}",
                    time / 60000,
                    time / 1000 % 60,
                    time / 100 % 10
                );
                let (y, size) = (735, 100);
                // Fixed-width cells avoid moving adjacent digits or flashing
                // the whole timer when only its low digit has changed.
                let mut x = 104;
                for (i, &ch) in line.0[..line.1.min(12)].iter().enumerate() {
                    let width = if ch.is_ascii_digit() { 72 } else { 36 };
                    if self.digits[i] != ch {
                        let base = (ch - 32) as usize * 4101;
                        for j in 0..size * 64 / 46 {
                            for k in 0..width {
                                let alpha = FONT[base + 5 + j * 46 / size * 64 + k * 46 / size];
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

// Draw the same application layout at 2/3 scale. Crop system chrome
// and replace it with an icon and a title above the preview.
struct Mini<'a, C>(&'a mut C);
impl<C: Canvas> Canvas for Mini<'_, C> {
    fn pixel(&mut self, x: usize, y: usize, color: u32) {
        if x < 1080 && (156..2190).contains(&y) {
            self.0.pixel(24 + x * 2 / 3, 68 + y * 2 / 3, color);
        }
    }
    fn rect(&mut self, x: usize, y: usize, w: usize, h: usize, c: u32) {
        let x1 = x * 2 / 3;
        let x2 = (x + w).min(1080) * 2 / 3;
        let y1 = y.max(156) * 2 / 3;
        let y2 = (y + h).min(2190) * 2 / 3;
        if x2 > x1 && y2 > y1 {
            self.0.rect(24 + x1, 68 + y1, x2 - x1, y2 - y1, c);
        }
    }
}
pub(super) fn thumbnail(c: &mut impl Canvas, d: &Desk, page: Page) {
    let mut app = *d;
    app.page = page;
    c.rect(0, 0, 768, 1568, BG);
    c.card(0, 114, 768, 1454, 0xff3d5067);
    c.card(3, 117, 762, 1448, 0xff101927);
    c.card(18, 10, 88, 88, accent(page));
    let glyph = match page {
        Notes => 18,
        Calc => 17,
        Watch => 15,
        _ => 16,
    };
    symbol(c, 62, 54, glyph, BG, accent(page));
    c.text(136, 23, 46, WHITE, BG, page.name().as_bytes());
    Display::default().draw(&app, &mut Mini(c));
}
// Software path used by host previews and the direct-mode fallback.
pub(super) fn deck_cpu(c: &mut impl Canvas, d: &Desk) {
    struct Clip<'a, C>(&'a mut C, i32, i32);
    impl<C: Canvas> Canvas for Clip<'_, C> {
        fn pixel(&mut self, x: usize, y: usize, col: u32) {
            assert!(x < 768 && y < 1568);
            let x = x as i32 + self.1;
            let y = y as i32 + self.2;
            if (0..1080).contains(&x) && (0..2400).contains(&y) {
                self.0.pixel(x as usize, y as usize, col);
            }
        }
        fn rect(&mut self, x: usize, y: usize, w: usize, h: usize, col: u32) {
            assert!(x + w <= 768 && y + h <= 1568);
            let x = x as i32 + self.1;
            let y = y as i32 + self.2;
            let w = (x + w as i32).min(1080) - x.max(0);
            let h = (y + h as i32).min(2400) - y.max(0);
            if w > 0 && h > 0 {
                self.0.rect(
                    x.max(0) as usize,
                    y.max(0) as usize,
                    w as usize,
                    h as usize,
                    col,
                );
            }
        }
    }
    for card in d.stack(0).1.iter().rev().flatten() {
        thumbnail(&mut Clip(c, card.x, card.y), d, APPS[card.id as usize]);
    }
}
