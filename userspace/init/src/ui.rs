//! Tiny allocation-free software renderer for the first Nox graphical shell.

const USER_FRAMEBUFFER_BASE: usize = 0x0200_0000;
const USER_FRAMEBUFFER_SIZE: usize = 0x00f0_0000;
const SYS_FB_INFO: u64 = 3;
const SYS_FB_PRESENT: u64 = 4;
const SYS_TOUCH_POLL: u64 = 5;

const WHITE: u32 = 0xffee_f4ff;
const MUTED: u32 = 0xff91_a4bd;
const GREEN: u32 = 0xff55_d99a;
const CYAN: u32 = 0xff59_d6e8;
const PURPLE: u32 = 0xffb2_91ff;
const PANEL: u32 = 0xff13_1c29;
const BORDER: u32 = 0xff26_3548;
const INK: u32 = 0xff0b_1018;
const TOUCH_SUCCESS: u32 = 0xffff_c857;

pub struct Framebuffer {
    base: *mut u32,
    width: usize,
    height: usize,
    stride: usize,
}

impl Framebuffer {
    /// Ask the kernel for the one device deliberately shared with EL0.
    /// QEMU has no such mapping and returns ENOSYS.
    pub fn acquire() -> Option<Self> {
        let width: i64;
        let height: u64;
        let stride_bytes: u64;
        let size: u64;
        unsafe {
            core::arch::asm!(
                "svc #0",
                in("x8") SYS_FB_INFO,
                inlateout("x0") 0i64 => width,
                lateout("x1") height,
                lateout("x2") stride_bytes,
                lateout("x3") size,
                options(nostack),
            );
        }
        if width <= 0 || height == 0 || stride_bytes % 4 != 0 {
            return None;
        }
        let width = width as usize;
        let height = height as usize;
        let stride = stride_bytes as usize / 4;
        if width > 4096
            || height > 4096
            || stride < width
            || size < stride_bytes.saturating_mul(height as u64)
            || size > USER_FRAMEBUFFER_SIZE as u64
        {
            return None;
        }
        Some(Self {
            base: USER_FRAMEBUFFER_BASE as *mut u32,
            width,
            height,
            stride,
        })
    }

    pub fn present(&self) {
        let mut result: i64;
        unsafe {
            core::arch::asm!(
                "svc #0",
                in("x8") SYS_FB_PRESENT,
                inlateout("x0") 0i64 => result,
                options(nostack),
            );
        }
        let _ = result;
    }

    fn pixel(&self, x: isize, y: isize, color: u32) {
        if x < 0 || y < 0 || x >= self.width as isize || y >= self.height as isize {
            return;
        }
        unsafe {
            core::ptr::write_volatile(
                self.base.add(y as usize * self.stride + x as usize),
                color,
            )
        };
    }

    fn rect(&self, x: usize, y: usize, width: usize, height: usize, color: u32) {
        let x_end = x.saturating_add(width).min(self.width);
        let y_end = y.saturating_add(height).min(self.height);
        for row in y..y_end {
            for column in x..x_end {
                unsafe {
                    core::ptr::write_volatile(self.base.add(row * self.stride + column), color)
                };
            }
        }
    }

    fn circle(&self, center_x: usize, center_y: usize, radius: usize, color: u32) {
        let radius = radius as isize;
        let radius_squared = radius * radius;
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                if dx * dx + dy * dy <= radius_squared {
                    self.pixel(
                        center_x as isize + dx,
                        center_y as isize + dy,
                        color,
                    );
                }
            }
        }
    }

    fn rounded_rect(
        &self,
        x: usize,
        y: usize,
        width: usize,
        height: usize,
        radius: usize,
        color: u32,
    ) {
        let radius = radius.min(width / 2).min(height / 2);
        self.rect(x + radius, y, width - 2 * radius, height, color);
        self.rect(x, y + radius, width, height - 2 * radius, color);
        self.circle(x + radius, y + radius, radius, color);
        self.circle(x + width - radius - 1, y + radius, radius, color);
        self.circle(x + radius, y + height - radius - 1, radius, color);
        self.circle(
            x + width - radius - 1,
            y + height - radius - 1,
            radius,
            color,
        );
    }

    fn background(&self) {
        for y in 0..self.height {
            let red = 7 + y * 10 / self.height;
            let green = 16 + y * 22 / self.height;
            let blue = 26 + y * 34 / self.height;
            let color = 0xff00_0000 | ((red as u32) << 16) | ((green as u32) << 8) | blue as u32;
            self.rect(0, y, self.width, 1, color);
        }
    }

    fn text(&self, x: usize, y: usize, scale: usize, text: &[u8], color: u32) {
        let mut cursor = x;
        for byte in text.iter().copied() {
            let rows = glyph(byte);
            for (row, bits) in rows.iter().copied().enumerate() {
                for column in 0..8 {
                    if bits & (0x80 >> column) != 0 {
                        self.rect(
                            cursor + column * scale,
                            y + row * scale,
                            scale,
                            scale,
                            color,
                        );
                    }
                }
            }
            cursor += 10 * scale;
        }
    }

    fn centered(&self, y: usize, scale: usize, text: &[u8], color: u32) {
        let width = text.len().saturating_mul(10 * scale);
        self.text(self.width.saturating_sub(width) / 2, y, scale, text, color);
    }

    fn card(
        &self,
        y: usize,
        accent: u32,
        number: &[u8],
        title: &[u8],
        subtitle: &[u8],
        footer: &[u8],
    ) {
        self.rounded_rect(64, y, self.width - 128, 300, 28, PANEL);
        self.rect(64, y + 40, 5, 220, accent);
        self.circle(144, y + 80, 52, accent);
        self.text(117, y + 68, 3, number, INK);
        self.text(224, y + 44, 4, title, WHITE);
        self.text(224, y + 108, 2, subtitle, MUTED);
        self.rect(96, y + 184, self.width - 192, 2, BORDER);
        self.text(96, y + 224, 2, footer, accent);
    }
}

/// Poll one contact. Errors are negative errno values; zero means no contact.
pub fn poll_touch() -> (i64, u16, u16) {
    let status: i64;
    let x: u64;
    let y: u64;
    unsafe {
        core::arch::asm!(
            "svc #0",
            in("x8") SYS_TOUCH_POLL,
            inlateout("x0") 0i64 => status,
            lateout("x1") x,
            lateout("x2") y,
            options(nostack),
        );
    }
    (status, x as u16, y as u16)
}

pub fn action_contains(x: u16, y: u16) -> bool {
    (64..1016).contains(&x) && (1810..2100).contains(&y)
}

pub fn draw_home(fb: &Framebuffer, taps: u32, pressed: bool, touch_available: bool) {
    fb.background();
    fb.circle(1000, 250, 250, 0xff10_2635);
    fb.circle(40, 1750, 220, 0xff10_2232);

    fb.text(64, 64, 2, b"NOX / EL0", MUTED);
    fb.text(824, 64, 2, b"SM6225", MUTED);
    fb.circle(1016, 72, 8, GREEN);

    fb.centered(230, 12, b"NOX", WHITE);
    fb.centered(380, 3, b"FROM-SCRATCH ARM64", CYAN);
    fb.centered(452, 2, b"RUST KERNEL. RUST USERSPACE.", MUTED);
    fb.rect(80, 540, fb.width - 160, 2, BORDER);

    fb.card(
        620,
        GREEN,
        b"01",
        b"SYSTEM ONLINE",
        b"RUST KERNEL + RUST USERSPACE",
        b"REAL EL0 EXECUTION / NO LINUX",
    );
    fb.card(
        1000,
        CYAN,
        b"02",
        b"FRAMEBUFFER",
        b"DIRECT EL0 PIXEL ACCESS",
        b"1080 X 2400 / 32 BIT SOFTWARE RENDER",
    );
    fb.card(
        1380,
        PURPLE,
        b"03",
        b"MICROSD ROOT",
        b"EXT4 READ-ONLY / INIT LOADED",
        b"USERSPACE LIVES OUTSIDE BOOT.IMG",
    );

    let action_color = if pressed { CYAN } else { PANEL };
    fb.rounded_rect(64, 1810, fb.width - 128, 290, 28, action_color);
    if !touch_available {
        fb.centered(1850, 3, b"TOUCH INPUT UNAVAILABLE", MUTED);
        fb.centered(1928, 2, b"CONTROLLER DID NOT ANSWER THIS BOOT", MUTED);
    } else if pressed {
        fb.centered(1850, 3, b"RELEASE TO CONFIRM", INK);
        fb.centered(1928, 2, b"EL0 TOUCH CONTACT DETECTED", INK);
    } else if taps == 0 {
        fb.centered(1850, 3, b"TAP HERE TO TEST TOUCH", WHITE);
        fb.centered(1928, 2, b"GENI I2C / FOCALTECH INPUT", MUTED);
    } else {
        fb.centered(1850, 3, b"TOUCH EVENT RECEIVED", TOUCH_SUCCESS);
        fb.centered(1928, 2, b"EL0 DOWN / UP CYCLE COMPLETE", MUTED);
    }
    if touch_available {
        fb.text(390, 1990, 2, b"TAPS: ", CYAN);
        let mut digits = [0u8; 10];
        let mut value = taps;
        let mut cursor = digits.len();
        loop {
            cursor -= 1;
            digits[cursor] = b'0' + (value % 10) as u8;
            value /= 10;
            if value == 0 {
                break;
            }
        }
        fb.text(510, 1990, 2, &digits[cursor..], WHITE);
    }
    fb.centered(2044, 2, b"BUILD 0.1.0 / SM6225", CYAN);

    fb.centered(2180, 2, b"GRAPHICAL SHELL", MUTED);
    let indicator = if taps != 0 { TOUCH_SUCCESS } else { MUTED };
    fb.rounded_rect(400, 2260, 280, 12, 6, indicator);
    fb.present();
}

// Compact 8x8 font. Lowercase deliberately uses uppercase glyphs.
fn glyph(byte: u8) -> [u8; 8] {
    match byte.to_ascii_uppercase() {
        b' ' => [0, 0, 0, 0, 0, 0, 0, 0],
        b'!' => [0x18, 0x18, 0x18, 0x18, 0x18, 0, 0x18, 0],
        b'+' => [0, 0x18, 0x18, 0x7e, 0x18, 0x18, 0, 0],
        b'-' => [0, 0, 0, 0x7e, 0, 0, 0, 0],
        b'.' => [0, 0, 0, 0, 0, 0x18, 0x18, 0],
        b'/' => [0x06, 0x0c, 0x18, 0x30, 0x60, 0xc0, 0x80, 0],
        b'0' => [0x3c, 0x66, 0x6e, 0x76, 0x66, 0x66, 0x3c, 0],
        b'1' => [0x18, 0x38, 0x18, 0x18, 0x18, 0x18, 0x7e, 0],
        b'2' => [0x3c, 0x66, 0x06, 0x0c, 0x18, 0x30, 0x7e, 0],
        b'3' => [0x3c, 0x66, 0x06, 0x1c, 0x06, 0x66, 0x3c, 0],
        b'4' => [0x0c, 0x1c, 0x3c, 0x6c, 0x7e, 0x0c, 0x0c, 0],
        b'5' => [0x7e, 0x60, 0x7c, 0x06, 0x06, 0x66, 0x3c, 0],
        b'6' => [0x1c, 0x30, 0x60, 0x7c, 0x66, 0x66, 0x3c, 0],
        b'7' => [0x7e, 0x06, 0x0c, 0x18, 0x30, 0x30, 0x30, 0],
        b'8' => [0x3c, 0x66, 0x66, 0x3c, 0x66, 0x66, 0x3c, 0],
        b'9' => [0x3c, 0x66, 0x66, 0x3e, 0x06, 0x0c, 0x38, 0],
        b':' => [0, 0x18, 0x18, 0, 0, 0x18, 0x18, 0],
        b'A' => [0x18, 0x3c, 0x66, 0x66, 0x7e, 0x66, 0x66, 0],
        b'B' => [0x7c, 0x66, 0x66, 0x7c, 0x66, 0x66, 0x7c, 0],
        b'C' => [0x3c, 0x66, 0x60, 0x60, 0x60, 0x66, 0x3c, 0],
        b'D' => [0x78, 0x6c, 0x66, 0x66, 0x66, 0x6c, 0x78, 0],
        b'E' => [0x7e, 0x60, 0x60, 0x7c, 0x60, 0x60, 0x7e, 0],
        b'F' => [0x7e, 0x60, 0x60, 0x7c, 0x60, 0x60, 0x60, 0],
        b'G' => [0x3c, 0x66, 0x60, 0x6e, 0x66, 0x66, 0x3e, 0],
        b'H' => [0x66, 0x66, 0x66, 0x7e, 0x66, 0x66, 0x66, 0],
        b'I' => [0x7e, 0x18, 0x18, 0x18, 0x18, 0x18, 0x7e, 0],
        b'J' => [0x1e, 0x0c, 0x0c, 0x0c, 0x6c, 0x6c, 0x38, 0],
        b'K' => [0x66, 0x6c, 0x78, 0x70, 0x78, 0x6c, 0x66, 0],
        b'L' => [0x60, 0x60, 0x60, 0x60, 0x60, 0x60, 0x7e, 0],
        b'M' => [0x63, 0x77, 0x7f, 0x6b, 0x63, 0x63, 0x63, 0],
        b'N' => [0x66, 0x76, 0x7e, 0x7e, 0x6e, 0x66, 0x66, 0],
        b'O' => [0x3c, 0x66, 0x66, 0x66, 0x66, 0x66, 0x3c, 0],
        b'P' => [0x7c, 0x66, 0x66, 0x7c, 0x60, 0x60, 0x60, 0],
        b'Q' => [0x3c, 0x66, 0x66, 0x66, 0x66, 0x6c, 0x36, 0],
        b'R' => [0x7c, 0x66, 0x66, 0x7c, 0x78, 0x6c, 0x66, 0],
        b'S' => [0x3c, 0x66, 0x60, 0x3c, 0x06, 0x66, 0x3c, 0],
        b'T' => [0x7e, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0],
        b'U' => [0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x3c, 0],
        b'V' => [0x66, 0x66, 0x66, 0x66, 0x66, 0x3c, 0x18, 0],
        b'W' => [0x63, 0x63, 0x63, 0x6b, 0x7f, 0x77, 0x63, 0],
        b'X' => [0x66, 0x66, 0x3c, 0x18, 0x3c, 0x66, 0x66, 0],
        b'Y' => [0x66, 0x66, 0x66, 0x3c, 0x18, 0x18, 0x18, 0],
        b'Z' => [0x7e, 0x06, 0x0c, 0x18, 0x30, 0x60, 0x7e, 0],
        _ => [0x3c, 0x66, 0x06, 0x0c, 0x18, 0, 0x18, 0],
    }
}
