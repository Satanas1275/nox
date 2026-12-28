//! Positions in screen pixels. Newest on top, older tasks fan out to the left.
use super::*;
pub const STEP: i32 = 822;
#[derive(Clone, Copy, Default)]
pub(super) struct Deck {
    pub index: usize,
    pub x: i32,
    pub lift: i32,
    pub held: bool,
    pub removing: bool,
}
impl Deck {
    pub fn left(self, i: usize) -> i32 {
        let d = self.x - i as i32 * STEP;
        156 + if d < 0 {
            d.max(-3 * STEP) * 48 / STEP
        } else {
            d
        }
    }
    pub fn top(self, i: usize) -> i32 {
        372 - if i == self.index { self.lift } else { 0 }
    }
    fn advance(&mut self, dt: u64) -> bool {
        if self.held {
            return false;
        }
        let follow = |x: i32, end: i32| {
            let delta = end - x;
            let n = dt.min(68) as i32;
            if delta.abs() < 5 {
                end
            } else {
                x + delta.signum() * ((delta.abs() * n + 67) / 68)
            }
        };
        self.x = follow(self.x, self.index as i32 * STEP);
        self.lift = follow(self.lift, if self.removing { 1940 } else { 0 });
        self.removing && self.lift == 1940
    }
}
impl Desk {
    pub fn recent_count(&self) -> usize {
        self.recent.iter().flatten().count()
    }
    pub fn move_cards(&mut self, dx: i32, dy: i32) {
        if self.deck.removing || self.recent_count() == 0 {
            return;
        }
        let end = (self.recent_count() as i32 - 1) * STEP;
        let s = &mut self.deck;
        s.held = true;
        let x = s.index as i32 * STEP;
        if dx.abs() > dy.abs() {
            let dest = x + dx;
            let edge = dest.clamp(0, end);
            s.x = edge + (dest - edge) / 6;
            s.lift = 0;
        } else {
            s.x = x;
            s.lift = (-dy).clamp(0, 1940);
        }
    }
    pub fn release_cards(&mut self, dx: i32, dy: i32) {
        self.deck.held = false;
        if self.deck.removing || self.recent_count() == 0 {
            return;
        }
        if dy < -290 && -dy > dx.abs() {
            self.deck.removing = true;
        } else if dx.abs() > 110 && dx.abs() > dy.abs() {
            self.deck.index = self
                .deck
                .index
                .saturating_add_signed(dx.signum() as isize)
                .min(self.recent_count() - 1);
        }
    }
    pub fn animate_cards(&mut self, dt: u64) {
        if self.page == Recent && self.deck.advance(dt) {
            self.recent[self.deck.index..].rotate_left(1);
            *self.recent.last_mut().unwrap() = None;
            let n = self.recent_count();
            self.deck.index = self.deck.index.min(n.saturating_sub(1));
            self.deck.lift = 0;
            self.deck.removing = false;
            if n == 0 {
                self.open(Home);
            }
        }
    }
    pub fn pick_card(&mut self, x: usize, y: usize) {
        if self.deck.removing {
            return;
        }
        for i in 0..self.recent_count() {
            let a = x as i32 - self.deck.left(i);
            let b = y as i32 - self.deck.top(i);
            if (0..768).contains(&a) && (0..1568).contains(&b) {
                self.open(self.recent[i].unwrap());
                return;
            }
        }
        self.open(Home);
    }
}
#[test]
fn swipe_and_dismiss_preserve_data() {
    let mut d = Desk::new();
    d.open(Notes);
    d.push(b'A');
    d.open(Calc);
    d.open(Recent);
    d.move_cards(500, 3);
    d.release_cards(500, 3);
    d.tick(100);
    assert_eq!(d.deck.index, 1);
    assert_eq!(d.deck.left(1), 156);
    d.move_cards(3, -700);
    d.release_cards(3, -700);
    d.tick(200);
    assert_eq!(d.recent[0], Some(Calc));
    assert_eq!(d.recent_count(), 1);
    assert_eq!(d.len, 1);
    d.tick(300);
    d.tap(520, 890);
    assert_eq!(d.page, Calc);
}

use super::super::super::mixer::blit::{Card, Stack};
impl Desk {
    pub fn stack(&self, slot: u8) -> Stack {
        Stack(
            slot,
            core::array::from_fn(|i| {
                let p = self.recent[i]?;
                let id = APPS.iter().position(|v| *v == p)? as u8;
                Some(Card {
                    id,
                    x: self.deck.left(i),
                    y: self.deck.top(i) & !1,
                })
            }),
        )
    }
}
