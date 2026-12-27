//! Interactive system controls over the verified two-field A2D surface.
use super::mixer::{Panel, Rect};
#[cfg(test)]
use crate::focaltech::Contact;
#[cfg(not(test))]
use crate::input::focaltech::Contact;

#[path = "topaz_backlight.rs"]
mod backlight;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Gauge {
    percent: u8,
    mv: i32,
    ma: i32,
}

// sm5602_fg.c, sm6225-xiaomi-common.dtsi: rsns=0 selects 5 milliohms.
fn gauge([soc, v, i]: [u16; 3]) -> Option<Gauge> {
    let signed = |word: u16| if word & 0x8000 != 0 { -1 } else { 1 };
    let mv = 2700 + signed(v) * i32::from(v & 0x7fff) * 1800 / 19622;
    let ma = signed(i) * (i32::from(i & 0x7fff) * 1000 / 4088) * 2;
    // SM5602 SOC is sign-magnitude with eight fractional bits. Allow
    // five percentage points of estimator overshoot at either end.
    let raw = signed(soc) * i32::from(soc & 0x7fff);
    if [soc, v, i] == [0; 3]
        || !(-5 * 256..=105 * 256).contains(&raw)
        || !(2000..=4700).contains(&mv)
        || i == 0xffff
    {
        return None;
    }
    Some(Gauge {
        percent: (raw / 256).clamp(0, 100) as u8,
        mv,
        ma,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Charge {
    online: bool,
    phase: u8,
}
fn charger([id, status]: [u8; 2]) -> Option<Charge> {
    if !matches!((id >> 3) & 7, 1 | 3) || status == 0xff {
        return None;
    }
    Some(Charge {
        online: status & 4 != 0,
        phase: (status >> 3) & 3,
    })
}

#[derive(Default)]
struct Gesture {
    held: bool,
    dragging: Option<u8>,
}
impl Gesture {
    fn update(&mut self, contacts: &[Contact], step: u8) -> Option<u8> {
        let fresh = !self.held;
        self.held = !contacts.is_empty();
        let [p] = contacts else {
            self.dragging = None;
            return None;
        };
        let x = u32::from(p.x).wrapping_sub(60);
        if !(1120..1280).contains(&p.y) || x >= 960 {
            self.dragging = None;
            return None;
        }
        if fresh {
            self.dragging = (128..640).contains(&x).then_some(p.id);
            match x {
                0..=127 => return Some(step.saturating_sub(1).max(1)),
                640..=767 => return Some((step + 1).min(backlight::STEPS)),
                _ => {}
            }
        }
        if self.dragging != Some(p.id) {
            self.dragging = None;
            return None;
        }
        Some((1 + (x.saturating_sub(160).min(448) * 15 + 224) / 448) as u8)
    }
}

pub fn panel(step: u8, percent: Option<u8>, charging: bool) -> Panel {
    const WHITE: u32 = 0xffeef4ff;
    const BASE: u32 = 0xff131c29;
    const DARK: u32 = 0xff0d1521;
    const RAIL: u32 = 0xff334558;
    const SUN: u32 = 0xffffc568;
    let level = percent.unwrap_or(0).min(100) as u32;
    let tint = match percent {
        None => RAIL,
        Some(0..=15) => 0xffff647c,
        _ => 0xff40e0b0,
    };
    let x = 160 + (u32::from(step.clamp(1, 16)) - 1) * 448 / 15;
    Panel(
        [
            Rect(0, 0, 960, 160, BASE),
            Rect(12, 24, 104, 112, DARK),
            Rect(38, 74, 52, 12, WHITE),
            Rect(652, 24, 104, 112, DARK),
            Rect(678, 74, 52, 12, WHITE),
            Rect(698, 54, 12, 52, WHITE),
            Rect(152, 72, 464, 16, RAIL),
            Rect(152, 72, x - 152, 16, SUN),
            Rect(266, 66, 4, 28, BASE),
            Rect(382, 66, 4, 28, BASE),
            Rect(498, 66, 4, 28, BASE),
            Rect(x - 18, 40, 36, 80, WHITE),
            Rect(x - 12, 46, 24, 68, SUN),
            Rect(x - 2, 66, 4, 28, DARK),
            Rect(776, 20, 2, 120, RAIL),
            Rect(806, 46, 120, 68, WHITE),
            Rect(812, 52, 108, 56, DARK),
            Rect(926, 68, 8, 24, WHITE),
            Rect(
                816,
                56,
                level.max(1),
                48,
                if level == 0 { DARK } else { tint },
            ),
            Rect(840, 56, 2, 48, DARK),
            Rect(866, 56, 2, 48, DARK),
            Rect(890, 56, 2, 48, DARK),
            Rect(838, 128, 56, 6, if charging { SUN } else { RAIL }),
        ],
        true,
    )
}

#[cfg(feature = "rpm_gpu_desktop_probe")]
#[path = "desktop.rs"]
pub mod desktop;

#[cfg(not(any(test, feature = "rpm_gpu_desktop_probe")))]
pub fn run(mut render: impl FnMut(u32, Panel) -> Result<(), super::Error>) {
    use crate::{
        arch::aarch64::{
            drivers::{
                fb_console as ui,
                touch::{self, power_bus},
            },
            timer,
        },
        fb_println,
        input::focaltech::MAX_CONTACTS,
    };
    fb_println!("[ .. ] V36 system");
    if let Err(e) = touch::initialize() {
        fb_println!("[STOP] FT {:?}", e);
        return;
    }
    ui::system_screen();
    let mut rows = ui::Rows::new();
    let bus = power_bus::initialize();
    if let Err(e) = bus {
        ui::system_line(&mut rows, 1640, 3, ui::RED, format_args!("SE1 {:?}", e));
    }
    let mut contacts = [Contact { id: 0, x: 0, y: 0 }; MAX_CONTACTS];
    let mut gesture = Gesture::default();
    let mut step = 3; // stock init DBV 307. No command until the first gesture.
    let mut sent = false;
    let mut fault = None;
    let mut gauge_value = None;
    let mut charge = None;
    let mut previous = None;
    let mut frames = 0;
    let freq = timer::ticks_per_sec();
    let start = timer::current_ticks();
    let mut next = 0;
    for _ in 0..5400 {
        let tick = timer::current_ticks();
        let elapsed = tick.wrapping_sub(start);
        if elapsed >= freq * 90 {
            break;
        }
        let count = match touch::poll(&mut contacts) {
            Ok(n) => n,
            Err(e) => {
                fb_println!("[STOP] Touch {:?}", e);
                return;
            }
        };
        if elapsed >= next && (next == 0 || count == 0) {
            next = elapsed + freq;
            if bus.is_ok() {
                let fg = power_bus::gauge();
                let bq = power_bus::charger();
                gauge_value = fg.ok().and_then(gauge);
                charge = bq.ok().and_then(charger);
                ui::system_line(
                    &mut rows,
                    1640,
                    2,
                    ui::MUTED,
                    format_args!("SM5602 {:x?}", fg),
                );
                ui::system_line(
                    &mut rows,
                    1680,
                    2,
                    ui::MUTED,
                    format_args!("BQ25890 {:x?}", bq),
                );
            }
            if let Some(g) = gauge_value {
                ui::system_line(&mut rows, 664, 7, ui::WHITE, format_args!("{}%", g.percent));
                ui::system_line(
                    &mut rows,
                    780,
                    4,
                    ui::CYAN,
                    format_args!("{} MV   {:+} MA", g.mv, g.ma),
                );
            } else {
                ui::system_line(&mut rows, 664, 7, ui::MUTED, format_args!("--%"));
                ui::system_line(
                    &mut rows,
                    780,
                    4,
                    ui::MUTED,
                    format_args!("GAUGE UNAVAILABLE"),
                );
            }
            if let Some(c) = charge {
                let phase = ["IDLE", "PRECHARGE", "CHARGING", "COMPLETE"][c.phase as usize];
                ui::system_line(
                    &mut rows,
                    874,
                    3,
                    ui::WHITE,
                    format_args!(
                        "INPUT {}   /   {}",
                        if c.online { "OK" } else { "OFF" },
                        phase
                    ),
                );
            } else {
                ui::system_line(
                    &mut rows,
                    874,
                    3,
                    ui::MUTED,
                    format_args!("CHARGER UNAVAILABLE"),
                );
            }
            ui::system_line(
                &mut rows,
                1790,
                2,
                ui::CYAN,
                format_args!("{} S LEFT   /   {} GPU FRAMES", 90 - elapsed / freq, frames),
            );
        }
        let request = gesture
            .update(&contacts[..count], step)
            .filter(|&v| fault.is_none() && (!sent || v != step));
        let target = request.unwrap_or(step);
        let view = (
            target,
            gauge_value.map(|g| g.percent),
            charge.is_some_and(|c| matches!(c.phase, 1 | 2)),
            sent || request.is_some(),
        );
        if previous != Some(view) {
            let mut scene = panel(target, view.1, view.2);
            scene.1 = frames % 60 == 0;
            if let Err(e) = render(super::motion::FRAMES + frames + 1, scene) {
                fb_println!("[STOP] System GPU {:x?}", e);
                return;
            }
            frames += 1;
            previous = Some(view);
            // Submit visual feedback before waiting for DSI command completion.
            if let Some(level) = request {
                match backlight::set(level) {
                    Ok(()) => {
                        sent = true;
                        step = level;
                    }
                    Err(e) => {
                        fault = Some(e);
                        previous = None;
                        ui::system_line(
                            &mut rows,
                            1330,
                            3,
                            ui::RED,
                            format_args!("DSI {:?} / LOCKED", e),
                        );
                    }
                }
            }
            if fault.is_none() {
                ui::system_line(
                    &mut rows,
                    1330,
                    3,
                    ui::WHITE,
                    format_args!(
                        "{}%   /   {}",
                        step * 5,
                        if sent { "DSI SENT" } else { "PRESET ONLY" }
                    ),
                );
            }
        }
        while timer::current_ticks().wrapping_sub(tick) < freq / 60 {
            core::hint::spin_loop();
        }
    }
    ui::system_line(
        &mut rows,
        1790,
        2,
        ui::CYAN,
        format_args!("TEST COMPLETE   /   {} GPU FRAMES", frames),
    );
    fb_println!("[DONE] V36 system, reboot to fastboot");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn power_decoding() {
        assert_eq!(
            gauge([0x4b80, 19622, 4088]),
            Some(Gauge {
                percent: 75,
                mv: 4500,
                ma: 2000
            })
        );
        assert_eq!(
            gauge([0, 0x8000 | 2181, 0x8000 | 4088]),
            Some(Gauge {
                percent: 0,
                mv: 2500,
                ma: -2000
            })
        );
        assert_eq!(gauge([0xffff; 3]), None);
        assert_eq!(gauge([0; 3]), None);
        assert_eq!(gauge([106 * 256, 9000, 0]), None);
    }
    #[test]
    fn battery_endpoints() {
        for (soc, percent) in [
            (0x8500, 0),
            (0x8001, 0),
            (0, 0),
            (255, 0),
            (256, 1),
            (0x63ff, 99),
            (0x6400, 100),
            (0x6401, 100),
            (0x64ff, 100),
            (0x6900, 100),
        ] {
            assert_eq!(gauge([soc, 9000, 0]).unwrap().percent, percent);
        }
        for soc in [0x8501, 0x6901, 0xffff, 0x7fff] {
            assert_eq!(gauge([soc, 9000, 0]), None);
        }
        assert_eq!(
            charger([0x18, 0x54]),
            Some(Charge {
                online: true,
                phase: 2
            })
        );
        assert_eq!(
            charger([8, 0]),
            Some(Charge {
                online: false,
                phase: 0
            })
        );
        assert_eq!(charger([0xff; 2]), None);
    }
    #[test]
    fn gestures_require_lift_after_outside_or_second_finger() {
        let mut g = Gesture::default();
        let p = |x| Contact { id: 1, x, y: 1200 };
        assert_eq!(g.update(&[p(790)], 3), Some(4));
        assert_eq!(g.update(&[p(790)], 4), None);
        g.update(&[], 4);
        assert_eq!(g.update(&[p(210)], 4), Some(1));
        assert_eq!(g.update(&[p(668)], 1), Some(16));
        assert_eq!(g.update(&[Contact { id: 2, ..p(444) }], 16), None);
        assert_eq!(g.update(&[p(555)], 16), None);
        g.update(&[], 16);
        assert_eq!(g.update(&[p(668)], 1), Some(16));
        assert_eq!(g.update(&[p(555), p(533)], 16), None);
        assert_eq!(g.update(&[p(330)], 16), None);
        g.update(&[], 16);
        assert_eq!(g.update(&[p(22)], 16), None);
        assert_eq!(g.update(&[p(330)], 16), None);
    }
}

#[cfg(test)]
#[test]
fn interactive_checks_cover_both_fields_and_full_border() {
    use super::Frame;
    use core::cell::Cell;
    let mut scene = panel(3, Some(40), false);
    scene.1 = false;
    let count = Cell::new(0);
    scene
        .verify(&|pa| {
            count.set(count.get() + 1);
            let pixel = (pa - 0x5c000000) / 4;
            let x = (pixel % 1080) as u32;
            let y = (pixel / 1080) as u32;
            let mut result = 0xff0b1018;
            for Rect(left, top, w, h, color) in scene.0 {
                if x.wrapping_sub(60 + left) < w && y.wrapping_sub(1120 + top) < h {
                    assert!(matches!(y, 1200 | 1201));
                    result = color;
                }
            }
            result
        })
        .unwrap();
    assert_eq!(count.get(), 968 * 10 + 158 * 8);
}
