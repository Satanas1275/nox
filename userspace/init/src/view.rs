//! Graphical views for the Nox shell. All hardware claims reflect implemented code.

use crate::shell::{
    Contact, HOME_CARD_COUNT, HOME_CARD_STRIDE, HOME_CARD_TOP, HOME_CONTENT_BOTTOM,
    HOME_CONTENT_TOP, HOME_SCROLL_MAX, Page, Shell, TrailPoint,
};
use crate::ui::{BORDER, CYAN, Framebuffer, GREEN, MUTED, PANEL, PURPLE, TOUCH_SUCCESS, WHITE};

const WIDTH: usize = 1080;

struct HomeCard {
    number: &'static [u8],
    title: &'static [u8],
    subtitle: &'static [u8],
    footer: &'static [u8],
    accent: u32,
}

const HOME_CARDS: [HomeCard; HOME_CARD_COUNT] = [
    HomeCard {
        number: b"01",
        title: b"SYSTEM",
        subtitle: b"RUST KERNEL + RUST USERSPACE",
        footer: b"EL1 KERNEL / EL0 PID 1 / NO LINUX",
        accent: GREEN,
    },
    HomeCard {
        number: b"02",
        title: b"DISPLAY",
        subtitle: b"1080 X 2400 FRAMEBUFFER",
        footer: b"SOFTWARE RENDERING / NO 2D OR 3D",
        accent: CYAN,
    },
    HomeCard {
        number: b"03",
        title: b"STORAGE",
        subtitle: b"MICROSD ROOT / EXT4 READ-ONLY",
        footer: b"INIT LOADED OUTSIDE BOOT.IMG",
        accent: PURPLE,
    },
    HomeCard {
        number: b"04",
        title: b"TOUCH",
        subtitle: b"FOCALTECH MULTI-TOUCH INPUT",
        footer: b"TAP / DRAG / TEN TRACKING SLOTS",
        accent: TOUCH_SUCCESS,
    },
    HomeCard {
        number: b"05",
        title: b"RADIOS",
        subtitle: b"WI-FI / BLUETOOTH / MODEM / GPS",
        footer: b"DRIVERS NOT IMPLEMENTED YET",
        accent: MUTED,
    },
    HomeCard {
        number: b"06",
        title: b"SENSORS",
        subtitle: b"MOTION / LIGHT / PROXIMITY",
        footer: b"DRIVERS NOT IMPLEMENTED YET",
        accent: MUTED,
    },
];

struct DetailRow {
    title: &'static [u8],
    line1: &'static [u8],
    line2: &'static [u8],
}

struct Detail {
    title: &'static [u8],
    subtitle: &'static [u8],
    accent: u32,
    rows: [DetailRow; 3],
}

fn detail(page: Page, dpu_flips: bool, dpu_overlay: bool, dpu_compositor: bool) -> Detail {
    match page {
        Page::System => Detail {
            title: b"SYSTEM",
            subtitle: b"FROM-SCRATCH ARM64 EXECUTION",
            accent: GREEN,
            rows: [
                DetailRow {
                    title: b"KERNEL",
                    line1: b"RUST NO_STD / AARCH64 EL1",
                    line2: b"NO LINUX OR ANDROID KERNEL",
                },
                DetailRow {
                    title: b"USERSPACE",
                    line1: b"PID 1 RUNS AT EL0",
                    line2: b"SVC SYSTEM CALL INTERFACE",
                },
                DetailRow {
                    title: b"BOOT",
                    line1: b"FASTBOOT BOOT / NO FLASHING",
                    line2: b"NOX BUILD 0.3.0",
                },
            ],
        },
        Page::Display => Detail {
            title: b"DISPLAY",
            subtitle: if dpu_compositor {
                b"VIG0 BASE + DMA0 UI LAYER"
            } else if dpu_overlay {
                b"CPU BASE + DMA0 CURSOR"
            } else if dpu_flips {
                b"CPU RENDER + DPU PAGE FLIPS"
            } else {
                b"DIRECT SOFTWARE FRAMEBUFFER"
            },
            accent: CYAN,
            rows: [
                DetailRow {
                    title: b"PANEL",
                    line1: b"1080 X 2400 / 32 BIT",
                    line2: b"ABL SIMPLE FRAMEBUFFER",
                },
                DetailRow {
                    title: b"RENDERER",
                    line1: if dpu_compositor {
                        b"CPU PIXELS + DPU COMPOSITION"
                    } else {
                        b"CPU SOFTWARE RENDERING"
                    },
                    line2: if dpu_compositor {
                        b"DOUBLE BUFFERED DMA0 UI LAYER"
                    } else if dpu_flips {
                        b"DOUBLE BUFFER / NO FRAME COPY"
                    } else {
                        b"OFFSCREEN FRAME COMPOSITION"
                    },
                },
                DetailRow {
                    title: b"ACCELERATION",
                    line1: if dpu_compositor {
                        b"VIG0 BASE + DMA0 UI / NO 3D"
                    } else if dpu_overlay {
                        b"DPU FLIPS + DMA0 CURSOR"
                    } else if dpu_flips {
                        b"DPU FLIPS / NO 2D OR 3D"
                    } else {
                        b"CPU COPY / NO 2D OR 3D"
                    },
                    line2: b"ADRENO DRIVER NOT IMPLEMENTED",
                },
            ],
        },
        Page::Storage => Detail {
            title: b"STORAGE",
            subtitle: b"REMOVABLE MICROSD ROOT",
            accent: PURPLE,
            rows: [
                DetailRow {
                    title: b"MICROSD",
                    line1: b"32 GB REMOVABLE ROOTFS",
                    line2: b"MBR PARTITION DISCOVERY",
                },
                DetailRow {
                    title: b"FILESYSTEM",
                    line1: b"EXT4 READ-ONLY",
                    line2: b"/SBIN/INIT LOADED FROM SD",
                },
                DetailRow {
                    title: b"WRITES",
                    line1: b"NOT IMPLEMENTED",
                    line2: b"NO DMA / NO WRITE COMMANDS",
                },
            ],
        },
        Page::Touch => Detail {
            title: b"TOUCH",
            subtitle: b"LIVE FOCALTECH INPUT",
            accent: TOUCH_SUCCESS,
            rows: [
                DetailRow {
                    title: b"CONTROLLER",
                    line1: b"FOCALTECH FT5452 / I2C",
                    line2: b"TEN SLOTS + TRACKING IDS",
                },
                DetailRow {
                    title: b"GESTURES",
                    line1: b"TAP / DRAG / MULTI-TOUCH",
                    line2: b"PERSISTENT GESTURE TRAIL",
                },
                DetailRow {
                    title: b"VALIDATION",
                    line1: b"SINGLE CONTACT WORKS ON TOPAZ",
                    line2: b"PHYSICAL MULTI-TOUCH UNCONFIRMED",
                },
            ],
        },
        Page::Radios => Detail {
            title: b"RADIOS",
            subtitle: b"HARDWARE SUPPORT STATUS",
            accent: MUTED,
            rows: [
                DetailRow {
                    title: b"WI-FI + BLUETOOTH",
                    line1: b"DRIVERS NOT IMPLEMENTED",
                    line2: b"NO NETWORK STACK",
                },
                DetailRow {
                    title: b"MODEM + SIM",
                    line1: b"MOBILE DATA NOT IMPLEMENTED",
                    line2: b"NO CALL / SMS SUPPORT",
                },
                DetailRow {
                    title: b"LOCATION",
                    line1: b"GPS NOT IMPLEMENTED",
                    line2: b"NO LOCATION SERVICE",
                },
            ],
        },
        Page::Sensors => Detail {
            title: b"SENSORS",
            subtitle: b"HARDWARE SUPPORT STATUS",
            accent: MUTED,
            rows: [
                DetailRow {
                    title: b"MOTION",
                    line1: b"ACCELEROMETER NOT IMPLEMENTED",
                    line2: b"NO GYROSCOPE DRIVER",
                },
                DetailRow {
                    title: b"AMBIENT LIGHT",
                    line1: b"DRIVER NOT IMPLEMENTED",
                    line2: b"NO AUTOMATIC BRIGHTNESS",
                },
                DetailRow {
                    title: b"PROXIMITY",
                    line1: b"DRIVER NOT IMPLEMENTED",
                    line2: b"NO SENSORHUB CONNECTION",
                },
            ],
        },
        Page::Home => unreachable!(),
    }
}

pub fn draw(fb: &mut Framebuffer, shell: &Shell) {
    if fb.uses_dpu_compositor() {
        let signature = base_signature(shell);
        if !fb.base_is_current(signature) {
            draw_base(fb, shell);
            if fb.present() {
                fb.mark_base_presented(signature);
            } else {
                fb.disable_compositor();
                draw_legacy(fb, shell);
                return;
            }
        }
        if fb.begin_dynamic() {
            draw_trail(fb, shell);
            draw_contacts(fb, shell, false);
            if fb.present_dynamic() {
                return;
            }
        }
        // A failed plane commit restores DMA0 where possible; redraw the
        // combined shell through the retained VIG0/copy fallback immediately.
    }
    draw_legacy(fb, shell);
}

fn base_signature(shell: &Shell) -> [u64; 2] {
    let pressed = shell
        .pressed_home_card()
        .map_or(0, |index| index as u64 + 1);
    let first = shell.page as u64
        | ((shell.scroll as u64 & 0x7ff) << 3)
        | (pressed << 14)
        | ((shell.available as u64) << 17)
        | ((shell.report.count as u64) << 18);
    [first, shell.taps as u64 | ((shell.drags as u64) << 32)]
}

fn draw_legacy(fb: &mut Framebuffer, shell: &Shell) {
    let hardware_primary = fb.update_cursor(shell);
    draw_base(fb, shell);
    fb.reset_clip();
    draw_trail(fb, shell);
    draw_contacts(fb, shell, hardware_primary);
    let _ = fb.present();
}

fn draw_base(fb: &mut Framebuffer, shell: &Shell) {
    fb.prepare_base();
    fb.reset_clip();
    fb.background();
    fb.circle_at(1000, 250, 250, 0xff10_2635);
    fb.circle_at(40, 1750, 220, 0xff10_2232);
    if shell.page == Page::Home {
        draw_home(fb, shell);
    } else {
        draw_detail(fb, shell);
    }
    fb.reset_clip();
}

fn draw_home(fb: &mut Framebuffer, shell: &Shell) {
    fb.text(64, 64, 2, b"NOX / EL0", MUTED);
    fb.text(824, 64, 2, b"SM6225", MUTED);
    fb.circle_at(1016, 72, 8, GREEN);
    fb.centered(210, 12, b"NOX", WHITE);
    fb.centered(370, 3, b"FROM-SCRATCH ARM64", CYAN);
    fb.centered(442, 2, b"TAP A CARD / DRAG TO SCROLL", MUTED);
    fb.centered(492, 2, b"BUILD 0.3.0 / RUST USERSPACE", MUTED);
    fb.rect_at(80, 540, WIDTH - 160, 2, BORDER);

    fb.set_clip(HOME_CONTENT_TOP as usize, HOME_CONTENT_BOTTOM as usize);
    let pressed = shell.pressed_home_card();
    for (index, card) in HOME_CARDS.iter().enumerate() {
        let y = HOME_CARD_TOP + (index as i32 * HOME_CARD_STRIDE) - shell.scroll;
        let footer: &[u8] = if index == 1 && fb.uses_dpu_compositor() {
            b"VIG0 BASE + DMA0 UI / NO 3D"
        } else if index == 1 && fb.uses_dpu_overlay() {
            b"CPU BASE + DMA0 CURSOR / NO 3D"
        } else {
            card.footer
        };
        fb.card_at(
            y as isize,
            card.accent,
            card.number,
            card.title,
            card.subtitle,
            footer,
            pressed == Some(index),
        );
    }
    fb.reset_clip();

    // A small scroll indicator represents the six-card content, not a fake button.
    fb.rect_at(1040, 600, 6, 1500, BORDER);
    let thumb_y = 600 + 1260 * shell.scroll / HOME_SCROLL_MAX;
    fb.rect_at(1040, thumb_y as isize, 6, 240, CYAN);
    draw_footer(fb, shell);
}

fn draw_detail(fb: &mut Framebuffer, shell: &Shell) {
    let detail = detail(
        shell.page,
        fb.uses_dpu_flips(),
        fb.uses_dpu_overlay(),
        fb.uses_dpu_compositor(),
    );
    fb.rounded_rect(64, 64, 300, 96, 24, PANEL);
    fb.text(104, 96, 3, b"BACK", detail.accent);
    fb.rect_at(64, 210, 240, 8, detail.accent);
    fb.text(64, 278, 8, detail.title, WHITE);
    fb.text(64, 382, 2, detail.subtitle, detail.accent);
    fb.text(64, 442, 2, b"TAP BACK TO RETURN TO THE SHELL", MUTED);

    for (index, row) in detail.rows.iter().enumerate() {
        detail_row(fb, 560 + index as isize * 380, detail.accent, row);
    }

    fb.rounded_rect(64, 1750, WIDTH - 128, 280, 28, PANEL);
    if shell.page == Page::Touch {
        fb.text(104, 1800, 3, b"LIVE INPUT", TOUCH_SUCCESS);
        fb.text(104, 1870, 2, b"TAPS:", CYAN);
        fb.number(230, 1870, 2, shell.taps, WHITE);
        fb.text(400, 1870, 2, b"DRAGS:", PURPLE);
        fb.number(550, 1870, 2, shell.drags, WHITE);
        fb.text(700, 1870, 2, b"CONTACTS:", MUTED);
        fb.number(910, 1870, 2, shell.report.count as u32, WHITE);
        if shell.available {
            fb.text(
                104,
                1940,
                2,
                b"CONTROLLER RESPONDING / POLLING ACTIVE",
                GREEN,
            );
        } else {
            fb.text(104, 1940, 2, b"CONTROLLER UNAVAILABLE THIS BOOT", MUTED);
        }
    } else {
        fb.text(104, 1810, 3, b"NOX / FACTUAL STATUS", detail.accent);
        fb.text(
            104,
            1880,
            2,
            b"ONLY IMPLEMENTED FEATURES ARE REPORTED ACTIVE",
            MUTED,
        );
        fb.text(
            104,
            1940,
            2,
            b"NO EMULATED LINUX OR ANDROID SERVICES",
            MUTED,
        );
    }
    draw_footer(fb, shell);
}

fn detail_row(fb: &Framebuffer, y: isize, accent: u32, row: &DetailRow) {
    fb.rounded_rect_at(64, y, WIDTH - 128, 300, 28, PANEL);
    fb.rect_at(64, y + 40, 5, 220, accent);
    fb.text_at(104, y + 44, 3, row.title, accent);
    fb.rect_at(104, y + 112, WIDTH - 208, 2, BORDER);
    fb.text_at(104, y + 154, 2, row.line1, WHITE);
    fb.text_at(104, y + 210, 2, row.line2, MUTED);
}

fn draw_footer(fb: &Framebuffer, shell: &Shell) {
    // Keep this counter position stable for automated framebuffer assertions.
    fb.text(64, 2180, 2, b"CONTACTS:", MUTED);
    fb.number(274, 2180, 2, shell.report.count as u32, WHITE);
    fb.text(480, 2180, 2, b"TAPS:", CYAN);
    fb.number(620, 2180, 2, shell.taps, WHITE);
    fb.text(760, 2180, 2, b"DRAGS:", PURPLE);
    fb.number(920, 2180, 2, shell.drags, WHITE);
    let indicator = if shell.available { GREEN } else { MUTED };
    fb.rounded_rect(400, 2260, 280, 12, 6, indicator);
}

fn contact_color(id: u8) -> u32 {
    if id % 2 == 0 { CYAN } else { TOUCH_SUCCESS }
}

fn contact_from_trail(point: TrailPoint) -> Contact {
    Contact {
        x: point.x,
        y: point.y,
        id: point.id,
    }
}

fn draw_trail(fb: &Framebuffer, shell: &Shell) {
    let mut previous = None;
    for index in 0..shell.trail_len() {
        let Some(point) = shell.trail_point(index) else {
            continue;
        };
        let current = contact_from_trail(point);
        let color = contact_color(point.id);
        if previous.is_some_and(|last: TrailPoint| last.id == point.id) {
            fb.line(contact_from_trail(previous.unwrap()), current, 3, color);
        }
        fb.circle_at(point.x as usize, point.y as isize, 3, color);
        previous = Some(point);
    }
}

fn draw_contacts(fb: &Framebuffer, shell: &Shell, hardware_primary: bool) {
    let primary = shell.current_primary().map(|contact| contact.id);
    for index in 0..shell.report.count {
        let current = shell.report.contact(index);
        let color = contact_color(current.id);
        if !hardware_primary || primary != Some(current.id) {
            fb.circle_at(current.x as usize, current.y as isize, 22, color);
            fb.circle_at(current.x as usize, current.y as isize, 9, WHITE);
        }
        fb.text_at(
            current.x as usize + 28,
            current.y as isize + 20,
            2,
            b"ID:",
            color,
        );
        fb.number_at(
            current.x as usize + 88,
            current.y as isize + 20,
            2,
            current.id as u32,
            color,
        );
        fb.number_at(
            current.x as usize + 28,
            current.y as isize + 44,
            1,
            current.x as u32,
            color,
        );
        fb.text_at(
            current.x as usize + 68,
            current.y as isize + 44,
            1,
            b",",
            color,
        );
        fb.number_at(
            current.x as usize + 88,
            current.y as isize + 44,
            1,
            current.y as u32,
            color,
        );
    }
}
