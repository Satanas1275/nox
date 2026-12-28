use super::super::super::mixer::blit::{Scene, Slide};
use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Drag {
    pub page: Page,
    pub slide: Slide,
    pub amount: u32,
}
fn travel(s: Slide) -> u32 {
    if matches!(
        s,
        Slide::Right | Slide::Left | Slide::HomeLeft | Slide::HomeRight
    ) {
        1080
    } else {
        2400
    }
}
impl Input {
    pub(super) fn preview(&self, d: &Desk) -> Option<Drag> {
        let (a, b) = self.track?;
        let dx = b.x as i32 - a.x as i32;
        if matches!(d.page, Locked | Code) || d.ui.drag.is_some() || d.feed.swipe.is_some() {
            return None;
        }
        let dy = b.y as i32 - a.y as i32;
        let (page, slide, pixels) = if a.y < 107 && dy > 12 {
            (if a.x < 540 { Alerts } else { Quick }, Slide::Down, dy)
        } else if a.y >= 2280 && dy < -20 && dx.abs() < 250 {
            if matches!(d.page, Quick | Alerts) {
                (d.under, Slide::Hide, -dy)
            } else {
                (
                    if self.recents(d, dy) { Recent } else { Home },
                    Slide::Lift,
                    -dy,
                )
            }
        } else if !(66..=1014).contains(&a.x) || a.y < 107 || a.y >= 2280 {
            return None;
        } else if (d.page == Quick || (d.page == Alerts && d.count() <= 6))
            && dy < -16
            && -dy > dx.abs()
            && !slider_origin(d, a)
        {
            (d.under, Slide::Hide, -dy)
        } else if d.page == Home && dx < -12 && -dx > dy.abs() {
            (
                d.next_home(),
                if d.next_home() == Second {
                    Slide::HomeLeft
                } else {
                    Slide::Left
                },
                -dx,
            )
        } else if d.page == Second && dx.abs() > 12 && dx.abs() > dy.abs() {
            if dx > 0 {
                (Home, Slide::HomeRight, dx)
            } else {
                (Library, Slide::Left, -dx)
            }
        } else if d.page == Library && dx > 12 && dx > dy.abs() {
            (d.last_home(), Slide::Right, dx)
        } else if d.page == Library && dy > 24 && dy > dx.abs() {
            (Search, Slide::Down, dy)
        } else {
            return None;
        };
        (page != d.page).then_some(Drag {
            page,
            slide,
            amount: (pixels as u32).min(travel(slide)) & !1,
        })
    }
    pub(super) fn arrow(&self) -> Option<(bool, usize, usize)> {
        let (a, b) = self.track?;
        let dx = b.x as i32 - a.x as i32;
        if !(107..2280).contains(&a.y)
            || dx.abs() < 18
            || dx.abs() <= i32::from(a.y.abs_diff(b.y)) * 2
        {
            return None;
        }
        ((a.x < 66 && dx > 0) || (a.x > 1014 && dx < 0)).then_some((
            dx > 0,
            b.y.clamp(180, 2120) as usize,
            dx.unsigned_abs().min(240) as usize,
        ))
    }
    pub(super) fn recents(&self, d: &Desk, dy: i32) -> bool {
        let duration = d.ms.saturating_sub(self.down);
        d.ms.saturating_sub(self.moved) >= 110
            || (duration >= 380 && (-dy as u64) * 1000 < duration * 1300)
    }
}
pub(super) fn slider_origin(d: &Desk, a: Contact) -> bool {
    d.page == Quick && (550..1015).contains(&a.x) && (890..1355).contains(&a.y)
}
#[derive(Clone, Copy)]
struct Tween {
    start: u64,
    from: u32,
    end: u32,
    scene: Scene,
}
impl Tween {
    fn at(self, ms: u64) -> Scene {
        let duration = if self.end == 0 { 150 } else { 230 };
        let t = duration - ms.saturating_sub(self.start).min(duration);
        let remaining = ((self.from.abs_diff(self.end) as u64 * t * t * t)
            / (duration * duration * duration)) as u32;
        Scene {
            distance: if self.end == 0 {
                remaining
            } else {
                self.end - remaining
            } & !1,
            ..self.scene
        }
    }
}
#[derive(Default)]
pub(super) struct Motion {
    pub active: u8,
    pub pages: [Option<Page>; 3],
    pending: Option<Drag>,
    anim: Option<Tween>,
    last: Option<Scene>,
    last_arrow: Option<(bool, usize, usize)>,
}
impl Motion {
    fn slot(&self, page: Page) -> u8 {
        if let Some(i) = self.pages.iter().position(|p| *p == Some(page)) {
            return i as u8;
        }
        (0..3)
            .filter(|i| *i != self.active)
            .min_by_key(|i| match self.pages[*i as usize] {
                None => 0,
                Some(Home) => 2,
                _ => 1,
            })
            .unwrap()
    }
    // Warm one common destination per idle tick after boot.
    pub fn warm(&mut self) -> Option<(u8, Page)> {
        let slot = self.pages.iter().position(Option::is_none)?;
        let p = [Library, Quick, Home]
            .into_iter()
            .find(|p| !self.pages.contains(&Some(*p)))?;
        self.pages[slot] = Some(p);
        Some((slot as u8, p))
    }
    // Returns a layer to update and the GPU composition for this sample.
    pub fn sample(&mut self, d: &Desk, input: &Input) -> (u8, Page, Scene) {
        let page = d.page;
        let current = self.pages[self.active as usize].unwrap_or(page);
        self.pages[self.active as usize] = Some(current);
        let drag = input.preview(d);
        let mut scene = Scene {
            from: self.active,
            to: self.active,
            slide: Slide::Up,
            distance: 0,
        };
        if let Some(v) = drag {
            self.anim = None;
            self.pending = Some(v);
            let slot = self.slot(v.page);
            self.pages[slot as usize] = Some(v.page);
            return (
                slot,
                v.page,
                Scene {
                    to: slot,
                    slide: v.slide,
                    distance: v.amount,
                    ..scene
                },
            );
        }
        let prev = self.pending.take();
        if current != page || prev.is_some() {
            let dest = if current != page {
                page
            } else {
                prev.unwrap().page
            };
            let slot = self.slot(dest);
            self.pages[slot as usize] = Some(dest);
            let v = prev.filter(|v| v.page == dest);
            let slide = v.map(|v| v.slide).unwrap_or(match (current, page) {
                (_, Quick | Alerts | Search) => Slide::Down,
                (Quick | Alerts | Search, _) => Slide::Hide,
                (Home, Second) => Slide::HomeLeft,
                (Second, Home) => Slide::HomeRight,
                (Home, Library) | (Second, Library) => Slide::Left,
                (Library, Home | Second) => Slide::Right,
                (_, Home | Library | Settings) => Slide::Reveal,
                _ => Slide::Up,
            });
            scene.to = slot;
            scene.slide = slide;
            self.anim = Some(Tween {
                scene,
                start: d.ms,
                from: v.map_or(0, |v| v.amount),
                end: if page == current { 0 } else { travel(slide) },
            });
            if page != current {
                self.active = slot;
            }
        }
        if let Some(anim) = self.anim {
            scene = anim.at(d.ms);
            if scene.distance == anim.end {
                self.anim = None;
                scene = Scene {
                    from: self.active,
                    to: self.active,
                    slide: Slide::Up,
                    distance: 0,
                };
            }
        }
        (self.active, page, scene)
    }
    pub fn redraw(&mut self, scene: Scene, input: &Input, dirty: bool) -> bool {
        let arrow = input.arrow();
        let show = dirty || self.last != Some(scene) || arrow != self.last_arrow;
        self.last = Some(scene);
        self.last_arrow = arrow;
        show
    }
    pub fn idle(&self) -> bool {
        self.anim.is_none() && self.pending.is_none()
    }
}
#[test]
fn drag_cancel_finish() {
    let mut d = Desk::new();
    let mut input = Input::default();
    let mut m = Motion::default();
    let point = |x, y| Contact { id: 0, x, y };
    for (a, b, page) in [
        (point(210, 24), point(210, 124), Alerts),
        (point(812, 32), point(812, 132), Quick),
        (point(605, 710), point(505, 710), Library),
    ] {
        input.update(&mut d, &[a]);
        input.update(&mut d, &[b]);
        let (_, preview, scene) = m.sample(&d, &input);
        assert_eq!(preview, page);
        assert_eq!(scene.distance, 100);
        input.update(&mut d, &[]);
        m.sample(&d, &input);
        d.ms += 300;
        assert_eq!(m.sample(&d, &input).1, Home);
        assert!(m.idle());
    }
    input.update(&mut d, &[point(400, 15)]);
    input.update(&mut d, &[point(400, 615)]);
    assert_eq!(m.sample(&d, &input).2.distance, 600);
    input.update(&mut d, &[]);
    assert_eq!(m.sample(&d, &input).2.distance, 600);
    d.ms += 100;
    assert!(m.sample(&d, &input).2.distance > 600);
    d.ms += 180;
    assert_eq!(m.sample(&d, &input).1, Alerts);
    assert!(m.idle());
}
#[test]
fn panels_capture_bottom_drag_even_after_hold() {
    for shade in [Alerts, Quick] {
        for source in [Home, Notes, Recent] {
            for (end, hold) in [(2200, 400), (1720, 0), (1720, 450)] {
                let mut d = Desk::new();
                d.open(source);
                d.open(shade);
                let mut input = Input::default();
                let point = |y| Contact { id: 0, x: 540, y };
                input.update(&mut d, &[point(2350)]);
                d.tick(90);
                input.update(&mut d, &[point(end)]);
                d.tick(90 + hold);
                let drag = input.preview(&d).unwrap();
                assert_eq!(drag.slide, Slide::Hide);
                let under = if source == Recent { Home } else { source };
                assert_eq!(drag.page, under);
                input.update(&mut d, &[]);
                assert_eq!(d.page, if end == 2200 { shade } else { under });
            }
        }
    }
}
