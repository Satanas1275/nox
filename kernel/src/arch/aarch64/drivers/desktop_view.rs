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
            self.0.0[self.1] = r;
            self.1 += 1;
        }
        true
    }
}
pub(super) fn plan(d: &Desk) -> Panel {
    let mut p = Plan(Panel([Rect(0, 0, 2, 2, BG); 23], false), 1);
    p.0.0[0] = Rect(0, 0, 1080, 2400, BG);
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
impl Surface {
    fn height(&self) -> usize {
        match self.2 {
            960 => 198,
            768 => 1568,
            _ => 2400,
        }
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
        if x >= self.2.min(1080) || y >= self.height() {
            return;
        }
        self.3 = true;
        let pair = (u64::from(c) << 32) | u64::from(c);
        let end = (x + w).min(self.2.min(1080));
        for row in y..(y + h).min(self.height()) {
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
        if x < self.2.min(1080) && y < self.height() {
            unsafe {
                self.3 = true;
                core::ptr::write_volatile((self.1 as *mut u32).add(y * self.2 + x), c);
            }
        }
    }
}

fn accent(p: Page) -> u32 {
    match p {
        Music => 0xffc4a4ff,
        Lab => MINT,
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
        Music => symbol(c, x + 74, y + 74, 21, BG, tint),
        Lab => {
            for (i, h) in [36, 86, 60, 28].into_iter().enumerate() {
                r(24 + i * 27, 74 - h / 2, 18, h, BG);
            }
        }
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
struct Small<'a, C>(&'a mut C, usize, usize);
impl<C: Canvas> Canvas for Small<'_, C> {
    fn pixel(&mut self, x: usize, y: usize, color: u32) {
        if (x | y) & 1 == 0 {
            self.0.pixel(self.1 + x / 2, self.2 + y / 2, color)
        }
    }
}
fn launcher(c: &mut impl Canvas, d: &Desk) {
    if matches!(d.page, Home | Second) {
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
        if d.page == Home {
            for (i, title) in ["Batterie", "Minuteur"].iter().enumerate() {
                let x = 60 + i * 490;
                c.tile(x, 240, 464, 460, CARD);
                symbol(c, x + 90, 333, [14, 19][i], [MINT, SUN][i], CARD);
                c.text(x + 53, 564, 42, WHITE, CARD, title.as_bytes());
            }
        }
        let start = if d.page == Home { 0 } else { 16 };
        for (i, p) in d.ui.icons[start..start + 16].iter().enumerate() {
            if let Some(app) = p {
                let x = 106 + i % 4 * 240;
                let y = 760 + i / 4 * 286;
                icon(c, *app, x, y);
                center(c, x + 74, y + 166, 32, WHITE, BG, app.name());
            }
        }
        if d.ui.drag.is_some() {
            c.card(240, 150, 600, 108, CARD);
            center(
                c,
                540,
                180,
                33,
                MINT,
                CARD,
                if d.ui
                    .drag
                    .is_some_and(|(p, _, _)| d.ui.icons.contains(&Some(p)))
                {
                    "Retirer de la grille"
                } else {
                    "Deposer sur la grille"
                },
            );
        }
    } else {
        c.tile(60, 204, 960, 180, CARD);
        c.text(118, 256, 43, MUTE, CARD, b"Rechercher une app");
        for (i, title) in CATEGORIES.iter().enumerate() {
            let x = 60 + i % 2 * 490;
            let y = 430 + i / 2 * 540;
            c.tile(x, y, 470, 510, CARD);
            let (apps, n) = d.group(i);
            for (j, &app) in apps[..n].iter().take(7).enumerate() {
                if j < 3 {
                    icon(c, app, x + 44 + j % 2 * 230, y + 32 + j / 2 * 200)
                } else {
                    let k = j - 3;
                    icon(
                        &mut Small(c, x + 270 + k % 2 * 84, y + 230 + k / 2 * 84),
                        app,
                        0,
                        0,
                    )
                }
            }
            center(c, x + 235, y + 422, 37, WHITE, CARD, title);
        }
    }
    if d.page == Library {
        return;
    }
    if d.last_home() == Second {
        dots(c, if d.page == Home { 0 } else { 1080 })
    }
    c.tile(60, 2020, 960, 260, CARD);
    for (i, p) in d.ui.dock.iter().enumerate() {
        icon(c, *p, 106 + i * 240, 2076);
    }
}
pub(super) fn dots(c: &mut impl Canvas, n: u32) {
    c.rect(462, 1910, 156, 76, BG);
    for x in [500, 556] {
        c.card(x, 1934, 24, 24, MUTE);
    }
    c.card(500 + (n * 56 / 1080) as usize, 1934, 24, 24, MINT);
}
pub(super) fn floating(c: &mut impl Canvas, app: Page, x: usize, y: usize) {
    icon(
        c,
        app,
        x.saturating_sub(74).min(930),
        y.saturating_sub(168).clamp(110, 2140),
    )
}
fn search(c: &mut impl Canvas, d: &Desk, old: &mut [Option<Page>; 6]) {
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
    symbol(c, 782, 520, 21, if d.ui.media { MINT } else { DIM }, CARD);
    center(
        c,
        782,
        591,
        42,
        WHITE,
        CARD,
        if d.music.selected {
            "Take On Me"
        } else if d.ui.playing {
            "Demo active"
        } else if d.ui.media {
            "En pause"
        } else {
            "A l'arret"
        },
    );
    for i in 0..3 {
        if i == 1 && d.ui.playing {
            for x in [752, 790] {
                c.card(x, 711, 21, 70, MINT);
            }
        } else {
            symbol(
                c,
                646 + i * 136,
                746,
                4 + i,
                if i == 1 && d.ui.media { MINT } else { DIM },
                CARD,
            );
        }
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
    let h = d.ui.volume as usize * 29;
    for y in 1354 - h..1354usize {
        let r = 86usize.saturating_sub((y - 890).min(1353 - y));
        let pad = 86 - (86usize.pow(4) - r.pow(4)).isqrt().isqrt();
        c.rect(795 + pad, y, 220 - 2 * pad, 1, BLUE);
    }
    c.card(853, 1202, 104, 104, BG);
    symbol(c, 905, 1254, 11, BLUE, BG);
    label!(c, 864, 936, 32, WHITE, BG, "{}", d.ui.volume);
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
// Clip to the feed viewport so a card can scroll beneath the header.
struct Notice<'a, C>(&'a mut C, i32, i32);
impl<C: Canvas> Canvas for Notice<'_, C> {
    fn pixel(&mut self, x: usize, y: usize, color: u32) {
        let y = self.2 + y as i32;
        let x = self.1 + x as i32;
        if (480..2280).contains(&y) && (0..1080).contains(&x) {
            self.0.pixel(x as usize, y as usize, color);
        }
    }
    fn rect(&mut self, x: usize, y: usize, w: usize, h: usize, color: u32) {
        let x = x as i32 + self.1;
        let w = (x + w as i32).max(0) as usize - x.max(0) as usize;
        let x = x.max(0) as usize;
        let y = self.2 + y as i32;
        let bottom = (y + h as i32).min(2280);
        let start = y.max(480);
        if bottom > start && x < 1080 {
            self.0.rect(
                x,
                start as usize,
                w.min(1080 - x),
                (bottom - start) as usize,
                color,
            );
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Default)]
struct Placement {
    bit: usize,
    x: i32,
    y: i32,
}
type Cards = [Option<Placement>; 10];
fn placements(d: &Desk) -> Cards {
    let mut list = [None; 10];
    let mut n = 0;
    let age = d.ms.saturating_sub(d.feed.opened);
    let exit = d.feed.exit;
    let mask = exit.map_or((d.ui.notices << 4) | d.alerts as u64, |e| e.mask);
    let pos = exit.map_or(d.feed.pos, |e| e.pos);
    for (i, bit) in (0..54)
        .rev()
        .filter(|b| mask & (1u64 << b) != 0)
        .enumerate()
    {
        let mut y = 510 + i as i32 * feed::ROW - pos;
        if y < 0 {
            continue;
        }
        if y > 2940 {
            break;
        }
        let mut x = d.feed.horizontal(bit, d.ms);
        if let Some(e) = exit {
            let t = d.ms.saturating_sub(e.at);
            if e.item.is_none() || e.item == Some(bit) {
                let delay = if e.item.is_none() {
                    i.saturating_sub(pos.max(0) as usize / 278).min(10) as u64 * 19
                } else {
                    0
                };
                let k = t.saturating_sub(delay).min(170) as i32;
                let end = if e.offset < 0 { -1080 } else { 1080 };
                x = e.offset + (end - e.offset) * k * k / (170 * 170);
            } else {
                let target =
                    510 + (i - usize::from(e.item.unwrap() > bit)) as i32 * feed::ROW - d.feed.pos;
                let k = t.saturating_sub(65).min(300) as i32;
                y = target + (i64::from(y - target) * i64::from(300 - k).pow(3) / 27000000) as i32;
            }
        } else if age < 650 && pos == 0 {
            let delay = i as u64 * 36;
            if age < delay {
                continue;
            }
            y += feed::spring(age - delay);
        }

        y = feed::top(y) & !1;
        if y + 198 <= 480 || x.abs() >= 1020 {
            continue;
        }
        if n == list.len() {
            break;
        }
        list[n] = Some(Placement { bit, x, y });
        n += 1;
    }
    list
}
pub(super) fn notice_at(d: &Desk, x: usize, y: usize) -> Option<usize> {
    placements(d)
        .iter()
        .flatten()
        .find(|p| {
            p.y <= 1900
                && (60 + p.x..1020 + p.x).contains(&(x as i32))
                && (p.y..p.y + 198).contains(&(y as i32))
        })
        .map(|p| p.bit)
}
fn notifications(
    c: &mut impl Canvas,
    d: &Desk,
    old: &mut Option<Cards>,
    range: &mut Option<usize>,
    reset: bool,
    gpu: bool,
) -> bool {
    let cards = placements(d);
    if !reset && *old == Some(cards) {
        return false;
    }
    // Keep settled rows untouched when a lower card enters or leaves.
    let mut dirty = 2280;
    if let Some(prev) = old.as_ref() {
        if reset || prev[0].is_none() {
            dirty = 480
        }
        for (a, b) in prev.iter().zip(cards.iter()) {
            if a != b {
                for p in [a, b].into_iter().flatten() {
                    dirty = dirty.min(p.y);
                }
            }
        }
        for p in cards.iter().rev().flatten() {
            if p.y + 198 > dirty {
                dirty = dirty.min(p.y);
            }
        }
        dirty = dirty.max(480);
        if !gpu || cards[0].is_none() {
            c.rect(0, dirty as usize, 1080, (2280 - dirty) as usize, BG);
        }
    } else {
        dirty = 480;
    }
    *old = Some(cards);
    if reset || *range != Some(d.feed.first()) {
        *range = Some(d.feed.first());
        c.rect(66, 405, 860, 68, BG);
        if d.count() > 6 {
            let first = d.feed.first().min(d.count() - 6);
            label!(
                c,
                70,
                409,
                32,
                MUTE,
                BG,
                "{} - {}   /   {}",
                first + 1,
                first + 6,
                d.count()
            );
        }
    }
    if d.count() == 0 && cards[0].is_none() {
        c.text(60, 570, 42, MUTE, BG, b"Aucune notification");
    }
    if !gpu {
        for &Placement { bit, x, y } in cards.iter().rev().flatten() {
            if y + 198 > dirty {
                draw_notice(&mut Notice(c, 60 + x, y), d, bit);
            }
        }
    }
    true
}
fn draw_notice(c: &mut impl Canvas, d: &Desk, bit: usize) {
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
    let bg = CARD;
    c.rect(0, 0, 960, 198, BG);
    c.card(0, 0, 960, 198, bg);
    let (tint, ch, name) = if bit >= 4 {
        (MINT, b'T', "Tests")
    } else {
        ([BLUE, MINT, SUN, PINK][bit], b"N+!T"[bit], items[bit].0)
    };
    c.card(40, 53, 90, 90, tint);
    c.text(63, 68, 45, BG, tint, &[ch]);
    c.text(166, 32, 35, MUTE, bg, name.as_bytes());
    if bit >= 4 {
        label!(c, 166, 94, 40, WHITE, bg, "Notification  {}", bit - 3);
    } else {
        c.text(166, 94, 40, WHITE, bg, items[bit].1.as_bytes());
    }
}
fn layout(c: &mut impl Canvas, d: &Desk) {
    let p = d.page;
    if !matches!(
        p,
        Home | Second | Library | Category | Search | Quick | Recent
    ) {
        c.text(60, 210, 29, MINT, BG, b"NOX    /    46");
        c.text(60, 296, 67, WHITE, BG, p.name().as_bytes());
    }
    match p {
        Home | Second | Library => launcher(c, d),
        Category => {
            c.text(80, 305, 74, WHITE, BG, CATEGORIES[d.category].as_bytes());
            let (apps, n) = d.expanded();
            for (j, &app) in apps[..n].iter().enumerate() {
                let x = 106 + j % 4 * 240;
                let y = 585 + j / 4 * 290;
                icon(c, app, x, y);
                center(c, x + 74, y + 166, 32, WHITE, BG, app.name());
            }
        }
        Search => {
            for (i, &key) in LETTERS.iter().enumerate() {
                let x = 40 + i % 10 * 100;
                let y = 1570 + i / 10 * 168;
                c.tile(x, y, 90, 156, CARD);
                c.text(x + 24, y + 48, 44, WHITE, CARD, &[key]);
            }
            c.tile(40, 2080, 652, 195, CARD);
            c.text(266, 2144, 40, WHITE, CARD, b"Espace");
            c.tile(710, 2080, 330, 195, BLUE);
            c.text(798, 2144, 40, BG, BLUE, b"Effacer");
        }
        Quick => quick(c, d),
        Security | Locked | Code | Lab => session_view(c, d),
        Settings => {
            c.tile(60, 2070, 960, 206, CARD);
            c.text(125, 2138, 43, MINT, CARD, b"Ecran et code   >");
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
                "Session RAM   /   V55",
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
        Music => {
            c.tile(60, 456, 960, 598, CARD);
            for i in 0..96 {
                let h = music::bar(i);
                c.card(
                    108 + i as usize * 9,
                    755 - h,
                    6,
                    h * 2,
                    mix(MINT, accent(Music), i as u32 * 255 / 95),
                );
            }
            center(
                c,
                540,
                1140,
                68,
                WHITE,
                BG,
                if music::LENGTH > 0 {
                    "Take On Me"
                } else {
                    "Aucun morceau"
                },
            );
            if music::LENGTH > 0 {
                for (x, w, t) in [
                    (60, 288, "- 10 s"),
                    (
                        375,
                        330,
                        if d.music.selected && d.ui.playing {
                            "Pause"
                        } else {
                            "Lecture"
                        },
                    ),
                    (732, 288, "+ 10 s"),
                ] {
                    let bg = if x == 375 { MINT } else { CARD };
                    c.tile(x, 1620, w, 250, bg);
                    center(
                        c,
                        x + w / 2,
                        1712,
                        46,
                        if x == 375 { BG } else { WHITE },
                        bg,
                        t,
                    );
                }
            }
            c.tile(60, 1890, 960, 360, CARD);
            if let Some((id, scm, pas)) = d.dsp_error {
                if id == 0 {
                    center(c, 540, 1920, 34, WHITE, CARD, "DSP bloque avant appel PAS");
                } else {
                    label!(c, 100, 1920, 32, WHITE, CARD, "DSP #{} SCM {} PAS {:#X}", id, scm, pas as u32);
                }
            } else if d.dsp_started {
                let state = d.audio.and_then(|a| a.4).unwrap_or(0);
                let msg = if state & 1 != 0 { "DSP fatal" }
                    else if state & 2 != 0 { "DSP READY" }
                    else { "PAS OK / attente READY" };
                label!(c, 100, 1920, 32, WHITE, CARD, "{}   /   Actualiser", msg);
            } else if d.dsp_loaded {
                center(c, 540, 1920, 34, MINT, CARD, "MDT charge   /   Demarrer DSP  >");
            } else if let Some(result) = d.xo_result {
                match result {
                    Ok(()) => center(c, 540, 1920, 36, MINT, CARD, "XO ACK 2/2   /   Charger DSP  >"),
                    Err(0) => center(c, 540, 1920, 36, WHITE, CARD, "XO bloque avant envoi"),
                    Err(id) => label!(c, 100, 1920, 34, WHITE, CARD, "XO arret #{}   /   ACK non valide", id),
                }
            } else if d.check_result == Some(Ok((112, 7, 7))) {
                center(c, 540, 1920, 34, MINT, CARD, "GPU OK   /   Activer XO seul  >");
            } else if let Some(result) = d.check_result {
                match result {
                    Ok((bytes, sent, replies)) => label!(
                        c,
                        100,
                        1920,
                        34,
                        MINT,
                        CARD,
                        "GPU TX {}/7 ACK {}/7   RAM {} o",
                        sent,
                        replies,
                        bytes
                    ),
                    Err(0) => center(c, 540, 1920, 36, WHITE, CARD, "RPM canal indisponible"),
                    Err(id) => label!(c, 100, 1920, 34, WHITE, CARD, "Trame #{} invalide", id),
                }
            } else {
                center(
                    c,
                    540,
                    1920,
                    38,
                    if d.audio.is_some() { MINT } else { MUTE },
                    CARD,
                    match d.audio {
                        Some((true, true, _, _, _, false)) => {
                            d.audio_status.unwrap_or("Initialiser SMP2P  >")
                        }
                        Some((_, _, _, _, _, true)) => d.audio_status.unwrap_or("SMP2P present"),
                        _ => "Sortie haut-parleur indisponible",
                    },
                );
            }
            if let Some((ram, firmware, free, desc, state, out)) = d.audio {
                label!(
                    c,
                    100,
                    1995,
                    32,
                    WHITE,
                    CARD,
                    "RAM {}   MDT {}   SMEM libre {}",
                    if ram { "OK" } else { "?" },
                    if firmware { "OK" } else { "ERR" },
                    free
                );
                if let Some([a, b, c0, e]) = desc {
                    label!(
                        c,
                        100,
                        2070,
                        32,
                        MINT,
                        CARD,
                        "TX {} / {}     RX {} / {}",
                        a,
                        b,
                        c0,
                        e
                    );
                } else {
                    center(c, 540, 2070, 32, MUTE, CARD, "GLINK indisponible");
                }
                let tx = if out { "OUI" } else { "NON" };
                if let Some(v) = state {
                    label!(
                        c,
                        100,
                        2150,
                        32,
                        MINT,
                        CARD,
                        "SMP2P IN {:#X}   OUT {}",
                        v,
                        tx
                    );
                } else {
                    label!(c, 100, 2150, 32, MUTE, CARD, "SMP2P IN ?   OUT {}", tx);
                }
            } else {
                center(c, 540, 2070, 42, MINT, CARD, "Diagnostic audio   >");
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
            c.tile(60, 1470, 960, 190, CARD);
            center(c, 540, 1530, 42, MINT, CARD, "Diagnostic GLINK");
            if let Some(links) = d.links {
                c.text(
                    70,
                    1720,
                    32,
                    MUTE,
                    BG,
                    b"Memoire partagee    /    desc   TX   RX   (octets)",
                );
                for (i, (name, link)) in
                    ["Modem", "ADSP", "CDSP"].into_iter().zip(links).enumerate()
                {
                    let y = 1820 + i * 118;
                    c.text(70, y, 40, WHITE, BG, name.as_bytes());
                    if let Some([desc, tx, rx]) = link {
                        label!(c, 400, y, 40, BLUE, BG, "{}     {}     {}", desc, tx, rx);
                    } else {
                        c.text(400, y, 40, MUTE, BG, b"Indisponible");
                    }
                }
            }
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
                let y = 1550 + i / 10 * 180;
                c.tile(x, y, 90, 168, CARD);
                c.text(x + 24, y + 52, 46, WHITE, CARD, &[key]);
            }
            c.tile(40, 2090, 690, 168, CARD);
            c.text(300, 2140, 43, WHITE, CARD, b"Espace");
            c.tile(740, 2090, 290, 168, SUN);
            c.text(802, 2140, 43, BG, SUN, b"Effacer");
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
    state: (u64, u64, u8, bool, bool, u64),
    page: Option<Page>,
    recent: [Option<Page>; 8],
    quick_mode: usize,
    position: (i32, i32, usize),
    notifications: Option<Cards>,
    range: Option<usize>,
    pub feed_changed: bool,

    rows: [Option<Page>; 6],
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
    fn state(d: &Desk) -> (u64, u64, u8, bool, bool, u64) {
        (
            d.ui.rev,
            if d.page == Alerts { 0 } else { d.ui.notices },
            d.ui.volume,
            d.ui.media,
            d.ui.playing,
            d.ui.retry.saturating_sub(d.ms).div_ceil(1000),
        )
    }
    pub(super) fn changed(&self, d: &Desk) -> bool {
        self.page != Some(d.page)
            || self.state != Self::state(d)
            || (matches!(d.page, Library | Recent) && self.recent != d.recent)
            || (d.page == Quick && self.quick_mode != d.focus)
            || (d.page == Recent && self.position != (d.deck.x, d.deck.lift, d.deck.index))
    }
    pub(super) fn draw(&mut self, d: &Desk, c: &mut impl Canvas) {
        self.paint(d, c, false)
    }
    pub(super) fn paint(&mut self, d: &Desk, c: &mut impl Canvas, gpu: bool) {
        if self.changed(d) {
            *self = Self {
                page: Some(d.page),
                state: Self::state(d),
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
                b"Tester   /   2 x 110 ms",
            );
            c.rect(60, 1980, 960, 100, BG);
            let (msg, code) = d.motor_status;
            if d.motor && code != 0xc7 {
                label!(c, 100, 1974, 34, MUTE, BG, "{}   {} ms", msg, code);
            } else {
                label!(c, 100, 1974, 34, MUTE, BG, "{}   0x{:X}", msg, code);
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
        let status = (
            d.count() as u8,
            d.gauge.map(|g| g.percent),
            d.charge,
            d.focus,
        );
        if d.page == Alerts {
            self.feed_changed = notifications(
                c,
                d,
                &mut self.notifications,
                &mut self.range,
                self.status != Some(status),
                gpu,
            );
        }
        if self.status != Some(status) {
            self.status = Some(status);
            c.rect(60, 28, 960, 60, BG);
            if d.focus == 0 {
                label!(c, 60, 35, 34, WHITE, BG, "Infos   {}", d.count());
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
        if d.page == Music && music::LENGTH > 0 && self.pulse != Some(d.music.ms / 100) {
            self.pulse = Some(d.music.ms / 100);
            let f = (900 * d.music.ms / music::LENGTH.max(1)) as usize;
            c.rect(66, 1370, 948, 180, BG);
            c.card(90, 1410, 900, 16, CARD);
            if f > 0 {
                c.card(90, 1410, f, 16, MINT);
            }
            c.card(69 + f, 1397, 42, 42, WHITE);
            let t = d.music.ms / 1000;
            let l = music::LENGTH / 1000;
            label!(c, 90, 1480, 36, MUTE, BG, "{}:{:02}", t / 60, t % 60);
            label!(c, 875, 1480, 36, MUTE, BG, "{}:{:02}", l / 60, l % 60);
            let h = music::peak(
                d.music.ms,
                (d.music.ms + 100).min(music::LENGTH),
                d.ui.volume,
            ) / 100;
            c.rect(370, 1490, 340, 26, BG);
            if d.music.selected && d.ui.playing && h > 0 {
                c.card(540 - h / 2, 1490, h, 24, accent(Music));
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
        Music => 21,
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
        thumbnail(
            &mut Clip(c, card.x, card.y),
            d,
            d.recent[card.id as usize].unwrap(),
        );
    }
}
fn session_view(c: &mut impl Canvas, d: &Desk) {
    let s = &d.ui;
    match d.page {
        Lab => {
            let actions = [
                "Envoyer une notification",
                "Envoyer 50 notifications",
                if s.playing {
                    "Mettre la demo en pause"
                } else {
                    "Simuler une lecture"
                },
                "Double vibration",
                "Voir les notifications",
                "Effacer les tests",
            ];
            for (i, text) in actions.iter().enumerate() {
                let y = 510 + i * 250;
                c.tile(60, y, 960, 224, CARD);
                c.card(108, y + 72, 80, 80, if i == 5 { PINK } else { MINT });
                c.text(134, y + 88, 35, BG, CARD, &[b'1' + i as u8]);
                c.text(232, y + 78, 42, WHITE, CARD, text.as_bytes());
            }
            label!(
                c,
                90,
                2070,
                34,
                MUTE,
                BG,
                "{} tests   /   Volume  {}   /   Sans audio",
                s.notices.count_ones(),
                s.volume
            );
        }
        Security => {
            c.text(70, 535, 42, WHITE, BG, b"Veille automatique");
            label!(
                c,
                70,
                615,
                34,
                MUTE,
                BG,
                "Luminosite reduite apres {} s",
                DELAYS[s.delay] * 4 / 5
            );
            for (i, duration) in DELAYS.iter().enumerate() {
                let x = 60 + i % 3 * 320;
                let y = 750 + i / 3 * 220;
                let (fg, bg) = if i == s.delay {
                    (BG, MINT)
                } else {
                    (WHITE, CARD)
                };
                c.tile(x, y, 304, 200, bg);
                label!(c, x + 84, y + 65, 43, fg, bg, "{} s", duration);
            }
            for (i, t) in [
                if s.size == 0 {
                    "Creer un PIN"
                } else {
                    "Retirer le PIN"
                },
                "Verrouiller maintenant",
            ]
            .iter()
            .enumerate()
            {
                let y = 1280 + i * 310;
                c.tile(60, y, 960, 230, CARD);
                c.text(120, y + 75, 46, WHITE, CARD, t.as_bytes());
            }
            c.tile(60, 1890, 960, 200, CARD);
            c.text(120, 1960, 40, WHITE, CARD, b"Reveil par double tap");
            if let Some((poll, touch, wake)) = s.wake_stats {
                label!(
                    c,
                    72,
                    2098,
                    30,
                    MUTE,
                    BG,
                    "Lecture {}  Toucher {}  Reveil {} ms",
                    poll,
                    touch,
                    wake
                );
            }
            c.card(794, 1940, 174, 104, if s.button_only { MUTE } else { MINT });
            c.card(if s.button_only { 804 } else { 874 }, 1950, 84, 84, BG);
            c.text(
                72,
                2160,
                34,
                MUTE,
                BG,
                b"PIN de session efface au redemarrage",
            );
        }
        Locked if s.size == 0 => {
            c.card(410, 700, 260, 260, CARD);
            symbol(c, 540, 830, 7, MINT, CARD);
            center(c, 540, 1060, 48, WHITE, BG, "Session NOX");
            center(c, 540, 1150, 36, MUTE, BG, "Aucun code configure");
            c.tile(90, 1400, 900, 260, MINT);
            center(c, 540, 1480, 55, BG, MINT, "Deverrouiller");
        }
        _ => {
            let wait = s.retry.saturating_sub(d.ms).div_ceil(1000);
            if wait > 0 {
                label!(c, 230, 510, 43, PINK, BG, "Reessayer dans {} s", wait)
            } else {
                center(
                    c,
                    540,
                    510,
                    41,
                    WHITE,
                    BG,
                    if d.page == Locked {
                        "Entrer le PIN"
                    } else if s.size > 0 {
                        "Confirmer le PIN actuel"
                    } else if s.confirming() {
                        "Confirmer le nouveau PIN"
                    } else {
                        "4 a 12 chiffres, 6 ou plus conseilles"
                    },
                );
            }
            for i in 0..s.len {
                c.card(540 - s.len * 27 + i * 54, 660, 32, 32, MINT);
            }
            center(c, 540, 746, 38, PINK, BG, s.message);
            for (i, k) in [
                "1", "2", "3", "4", "5", "6", "7", "8", "9", "Suppr", "0", "OK",
            ]
            .iter()
            .enumerate()
            {
                let x = 120 + i % 3 * 280;
                let y = 890 + i / 3 * 290;
                let (fg, bg) = if i == 11 { (BG, MINT) } else { (WHITE, CARD) };
                c.tile(x, y, 256, 266, bg);
                center(c, x + 128, y + 89, 54, fg, bg, k);
            }
            if d.page == Code {
                center(c, 540, 2130, 36, MUTE, BG, "Glisser du bord pour annuler")
            }
        }
    }
}
pub(super) fn volume_hud(c: &mut impl Canvas, n: u8) {
    c.card(30, 680, 138, 566, CARD);
    c.card(84, 733, 30, 360, BG);
    let h = 360 * n as usize / 16;
    if h > 0 {
        c.card(84, 1093 - h, 30, h, BLUE);
    }
    symbol(c, 99, 1160, 11, WHITE, CARD);
}
#[test]
fn cascade_scroll_and_dismiss() {
    let mut d = Desk::new();
    d.simulate(1);
    d.open(Alerts);
    assert_eq!(placements(&d).iter().flatten().count(), 1);
    d.tick(110);
    assert_eq!(placements(&d).iter().flatten().count(), 4);
    d.tick(850);
    let settled = placements(&d);
    assert_eq!(settled[0].unwrap().y, 510);
    assert!(settled[6].unwrap().y - settled[5].unwrap().y < 198);
    d.feed.begin(850);
    d.feed.drag(-130, 900, d.scroll_limit());
    assert_eq!(placements(&d)[0].unwrap().y, 380);
    d.feed.release(910);
    d.tick(940);
    assert!(d.feed.pos > 130);
    d.feed.begin(940);
    d.feed.drag(1800, 1020, d.scroll_limit());
    d.feed.release(1020);
    assert!(d.feed.pos < 0);
    for t in (1030..1800).step_by(16) {
        d.tick(t);
    }
    assert_eq!(d.feed.pos, 0);
    d.tap(200, 580);
    d.tick(1900);
    assert!(placements(&d)[0].unwrap().x > 0);
    d.tick(2260);
    assert_eq!(placements(&d)[0].unwrap().bit, settled[1].unwrap().bit);
    d.dismiss(None);
    d.tick(2400);
    assert!(placements(&d)[0].unwrap().x > placements(&d)[1].unwrap().x);
    d.tick(2700);
    assert!(placements(&d)[0].is_none());
}

#[derive(Default)]
pub(super) struct Atlas([Option<(usize, bool)>; 20]);
impl Atlas {
    fn batch(
        &mut self,
        d: &Desk,
        slot: u8,
        mut raster: impl FnMut(usize, usize),
    ) -> super::super::super::mixer::blit::Notices {
        use super::super::super::mixer::blit::{Notices, Tile};
        let cards = placements(d);
        let mut tiles = [None; 10];
        for (i, p) in cards.iter().flatten().enumerate() {
            let key = (p.bit, p.bit == 1 && d.charge.is_some_and(|s| s.online));
            let id = if let Some(id) = self.0.iter().position(|k| *k == Some(key)) {
                id
            } else {
                // At most ten distinct events are visible in twenty slots.
                let id = self
                    .0
                    .iter()
                    .position(|k| {
                        k.is_none_or(|(bit, online)| {
                            !cards.iter().flatten().any(|a| a.bit == bit)
                                || bit == 1 && online != d.charge.is_some_and(|s| s.online)
                        })
                    })
                    .unwrap();
                raster(id, p.bit);
                self.0[id] = Some(key);
                id
            };
            tiles[i] = Some(Tile {
                id: id as u8,
                x: 60 + p.x,
                y: p.y as u32,
            });
        }
        Notices(slot, tiles)
    }
    #[cfg(not(test))]
    pub fn render(&mut self, d: &Desk, slot: u8) -> super::super::super::mixer::blit::Notices {
        self.batch(d, slot, |id, bit| {
            draw_notice(
                &mut Surface(
                    23,
                    super::super::super::mixer::blit::tile_pa(id) as usize,
                    960,
                    false,
                ),
                d,
                bit,
            )
        })
    }
}
#[test]
fn atlas_reuses_pixels_and_follows_identity() {
    let mut atlas = Atlas::default();
    let mut d = Desk::new();
    d.simulate(1);
    d.open(Alerts);
    d.tick(800);
    let mut data = [None; 20];
    for y in (0..d.scroll_limit()).step_by(59) {
        d.feed.pos = y;
        let tiles = atlas.batch(&d, 2, |id, bit| data[id] = Some(bit));
        for (p, t) in placements(&d)
            .iter()
            .flatten()
            .zip(tiles.1.iter().flatten())
        {
            assert_eq!(data[t.id as usize], Some(p.bit));
            assert_eq!(p.y as u32, t.y);
        }
        atlas.batch(&d, 2, |_, _| panic!("repainted cached pixels"));
    }
}
