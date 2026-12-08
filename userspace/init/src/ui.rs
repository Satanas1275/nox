//! Tiny allocation-free software renderer for the first Nox graphical shell.

const USER_FRAMEBUFFER_BASE: usize = 0x0200_0000;
const USER_FRAMEBUFFER_SIZE: usize = 0x00f0_0000;
const USER_FLIP_FRAMEBUFFER_BASE: usize = 0x0300_0000;
const USER_CURSOR_BASE: usize = 0x0400_0000;
const USER_COMPOSITOR_BASE: usize = 0x0000_0004_0000_0000;
const USER_COMPOSITOR_FLIP_BASE: usize = 0x0000_0004_0100_0000;
const COMPOSITOR_STRIDE: usize = 1088;
const CURSOR_SIZE: usize = 64;
const MAX_FRAMEBUFFER_PIXELS: usize = 1080 * 2400;
const SYS_FB_INFO: u64 = 3;
const SYS_FB_PRESENT: u64 = 4;
const SYS_TOUCH_READ: u64 = 6;
const SYS_CURSOR_PRESENT: u64 = 7;
const SYS_COMPOSITOR_PRESENT: u64 = 8;
pub use crate::shell::{Contact, MAX_CONTACTS, Shell, TouchReport};
const TOUCH_REPORT_WORDS: usize = 1 + 3 * MAX_CONTACTS;

pub(crate) const WHITE: u32 = 0xffee_f4ff;
pub(crate) const MUTED: u32 = 0xff91_a4bd;
pub(crate) const GREEN: u32 = 0xff55_d99a;
pub(crate) const CYAN: u32 = 0xff59_d6e8;
pub(crate) const PURPLE: u32 = 0xffb2_91ff;
pub(crate) const PANEL: u32 = 0xff13_1c29;
pub(crate) const BORDER: u32 = 0xff26_3548;
pub(crate) const INK: u32 = 0xff0b_1018;
pub(crate) const TOUCH_SUCCESS: u32 = 0xffff_c857;

pub struct Framebuffer {
    back_buffer: *mut u32,
    display: *mut u32,
    render_buffer: *mut u32,
    render_stride: usize,
    pixel_count: usize,
    width: usize,
    height: usize,
    stride: usize,
    flipping: bool,
    cursor_available: bool,
    cursor_active: bool,
    compositing: bool,
    dynamic_back: *mut u32,
    dynamic_front: *mut u32,
    base_signature: [u64; 2],
    base_valid: bool,
    clip_top: usize,
    clip_bottom: usize,
}

impl Framebuffer {
    /// Ask the kernel for the one device deliberately shared with EL0.
    /// QEMU has no such mapping and returns ENOSYS.
    pub fn acquire() -> Option<Self> {
        let width: i64;
        let height: u64;
        let stride_bytes: u64;
        let size: u64;
        let flip_base: u64;
        let flip_enabled: u64;
        let cursor_base: u64;
        let cursor_enabled: u64;
        unsafe {
            core::arch::asm!(
                "svc #0",
                in("x8") SYS_FB_INFO,
                inlateout("x0") 0i64 => width,
                lateout("x1") height,
                lateout("x2") stride_bytes,
                lateout("x3") size,
                lateout("x4") flip_base,
                lateout("x5") flip_enabled,
                lateout("x6") cursor_base,
                lateout("x7") cursor_enabled,
                options(nostack),
            );
        }
        if width <= 0 || height == 0 || stride_bytes % 4 != 0 {
            return None;
        }
        let width = width as usize;
        let height = height as usize;
        let stride = stride_bytes as usize / 4;
        let Some(pixel_count) = stride.checked_mul(height) else {
            return None;
        };
        if width > 4096
            || height > 4096
            || stride < width
            || size < stride_bytes.saturating_mul(height as u64)
            || size > USER_FRAMEBUFFER_SIZE as u64
            || pixel_count > MAX_FRAMEBUFFER_PIXELS
        {
            return None;
        }
        let flipping = flip_enabled == 1 && flip_base == USER_FLIP_FRAMEBUFFER_BASE as u64;
        if flip_enabled != 0 && !flipping {
            return None;
        }
        let cursor_available = cursor_enabled == 1 && cursor_base == USER_CURSOR_BASE as u64;
        let compositing = cursor_enabled == 2 && cursor_base == USER_COMPOSITOR_BASE as u64;
        if cursor_enabled > 2 || (cursor_enabled != 0 && !cursor_available && !compositing) {
            return None;
        }
        // The no-flip fallback renders directly into ABL. A second panel-sized
        // NOBITS buffer would consume a 16 MiB ELF allocation even when unused.
        let back_buffer = if flipping {
            USER_FLIP_FRAMEBUFFER_BASE as *mut u32
        } else {
            USER_FRAMEBUFFER_BASE as *mut u32
        };
        Some(Self {
            back_buffer,
            display: USER_FRAMEBUFFER_BASE as *mut u32,
            render_buffer: back_buffer,
            render_stride: stride,
            pixel_count,
            width,
            height,
            stride,
            flipping,
            cursor_available,
            cursor_active: false,
            compositing,
            dynamic_back: USER_COMPOSITOR_BASE as *mut u32,
            dynamic_front: USER_COMPOSITOR_FLIP_BASE as *mut u32,
            base_signature: [0; 2],
            base_valid: false,
            clip_top: 0,
            clip_bottom: height,
        })
    }

    pub fn uses_dpu_flips(&self) -> bool {
        self.flipping
    }

    pub fn uses_dpu_overlay(&self) -> bool {
        self.cursor_available
    }

    pub fn uses_dpu_compositor(&self) -> bool {
        self.compositing
    }

    pub fn base_is_current(&self, signature: [u64; 2]) -> bool {
        self.base_valid && self.base_signature == signature
    }

    pub fn mark_base_presented(&mut self, signature: [u64; 2]) {
        self.base_signature = signature;
        self.base_valid = true;
    }

    /// Select the VIG0 back buffer for all ordinary renderer primitives.
    pub fn prepare_base(&mut self) {
        self.render_buffer = self.back_buffer;
        self.render_stride = self.stride;
    }

    /// Clear only the off-screen DMA0 surface and select it for UI primitives.
    pub fn begin_dynamic(&mut self) -> bool {
        if !self.compositing {
            return false;
        }
        self.render_buffer = self.dynamic_back;
        self.render_stride = COMPOSITOR_STRIDE;
        unsafe { core::ptr::write_bytes(self.dynamic_back, 0, COMPOSITOR_STRIDE * self.height) };
        self.reset_clip();
        true
    }

    /// Present the completed DMA0 back buffer, then exchange the two aliases.
    pub fn present_dynamic(&mut self) -> bool {
        if !self.compositing {
            return false;
        }
        let result = Self::compositor_present(self.dynamic_back as u64);
        if result == 0 {
            core::mem::swap(&mut self.dynamic_back, &mut self.dynamic_front);
        } else {
            self.compositing = false;
            self.base_valid = false;
        }
        self.prepare_base();
        result == 0
    }

    /// Best-effort hide before returning to a single CPU-composed framebuffer.
    pub fn disable_compositor(&mut self) {
        if self.compositing {
            let _ = Self::compositor_present(0);
        }
        self.compositing = false;
        self.base_valid = false;
        self.prepare_base();
    }

    fn compositor_present(alias: u64) -> i64 {
        let mut result: i64;
        unsafe {
            core::arch::asm!(
                "svc #0",
                in("x8") SYS_COMPOSITOR_PRESENT,
                inlateout("x0") alias as i64 => result,
                options(nostack),
            );
        }
        result
    }

    /// Update the independent DMA0 plane before composing the CPU base frame.
    /// The return value tells the view whether to omit the primary CPU circles.
    pub fn update_cursor(&mut self, shell: &Shell) -> bool {
        if !self.cursor_available {
            return false;
        }
        let Some(contact) = shell.current_primary() else {
            if self.cursor_active {
                let result = Self::cursor_present(0, 0);
                self.cursor_active = false;
                if result != 0 {
                    self.cursor_available = false;
                }
            }
            return false;
        };

        self.draw_cursor(contact.id);
        let left = (contact.x as usize)
            .saturating_sub(CURSOR_SIZE / 2)
            .min(self.width.saturating_sub(CURSOR_SIZE));
        let top = (contact.y as usize)
            .saturating_sub(CURSOR_SIZE / 2)
            .min(self.height.saturating_sub(CURSOR_SIZE));
        let packed = left as u64 | ((top as u64) << 16);
        let result = Self::cursor_present(USER_CURSOR_BASE as u64, packed);
        self.cursor_active = result == 0;
        if result != 0 {
            self.cursor_available = false;
        }
        self.cursor_active
    }

    fn cursor_present(alias: u64, packed_xy: u64) -> i64 {
        let mut result: i64;
        unsafe {
            core::arch::asm!(
                "svc #0",
                in("x8") SYS_CURSOR_PRESENT,
                inlateout("x0") alias as i64 => result,
                in("x1") packed_xy,
                options(nostack),
            );
        }
        result
    }

    fn draw_cursor(&self, id: u8) {
        let color = if id % 2 == 0 { CYAN } else { TOUCH_SUCCESS };
        let pixels = USER_CURSOR_BASE as *mut u32;
        for y in 0..CURSOR_SIZE {
            for x in 0..CURSOR_SIZE {
                let dx = x as i32 - CURSOR_SIZE as i32 / 2;
                let dy = y as i32 - CURSOR_SIZE as i32 / 2;
                let distance = dx * dx + dy * dy;
                // Fully transparent outside, opaque premultiplied ARGB inside.
                let pixel = if distance <= 29 * 29 {
                    if distance <= 11 * 11 { WHITE } else { color }
                } else {
                    0
                };
                unsafe { core::ptr::write(pixels.add(y * CURSOR_SIZE + x), pixel) };
            }
        }
    }

    pub fn set_clip(&mut self, top: usize, bottom: usize) {
        self.clip_top = top.min(self.height);
        self.clip_bottom = bottom.min(self.height).max(self.clip_top);
    }

    pub fn reset_clip(&mut self) {
        self.clip_top = 0;
        self.clip_bottom = self.height;
    }

    pub fn present(&mut self) -> bool {
        if self.flipping {
            // The completed off-screen alias becomes the DPU source. Swap only
            // after the kernel has flushed it and observed a new interface frame.
            let mut result: i64;
            unsafe {
                core::arch::asm!(
                    "svc #0",
                    in("x8") SYS_FB_PRESENT,
                    inlateout("x0") self.back_buffer as i64 => result,
                    options(nostack),
                );
            }
            if result == 0 {
                core::mem::swap(&mut self.back_buffer, &mut self.display);
                self.prepare_base();
                return true;
            }
            self.flipping = false;
            self.display = USER_FRAMEBUFFER_BASE as *mut u32;
            self.base_valid = false;
        }

        // Fallback: copy a retained off-screen buffer after a failed flip. The
        // ordinary no-flip path already rendered directly into the ABL display.
        if self.back_buffer != self.display {
            unsafe {
                core::ptr::copy_nonoverlapping(self.back_buffer, self.display, self.pixel_count);
            }
        }
        let mut result: i64;
        unsafe {
            core::arch::asm!(
                "svc #0",
                in("x8") SYS_FB_PRESENT,
                inlateout("x0") 0i64 => result,
                options(nostack),
            );
        }
        self.prepare_base();
        result == 0
    }

    fn pixel(&self, x: isize, y: isize, color: u32) {
        if x < 0
            || y < self.clip_top as isize
            || x >= self.width as isize
            || y >= self.clip_bottom as isize
        {
            return;
        }
        unsafe {
            // The back buffer is ordinary RAM, not MMIO. Plain stores let the
            // optimizer coalesce fills; present() performs the sole display copy.
            core::ptr::write(
                self.render_buffer
                    .add(y as usize * self.render_stride + x as usize),
                color,
            )
        };
    }

    pub(crate) fn rect_at(&self, x: usize, y: isize, width: usize, height: usize, color: u32) {
        let x_end = x.saturating_add(width).min(self.width);
        let y_start = (y.max(0) as usize).max(self.clip_top);
        let y_end = y
            .saturating_add(height as isize)
            .max(0)
            .min(self.height as isize) as usize;
        let y_end = y_end.min(self.clip_bottom);
        for row in y_start..y_end {
            for column in x..x_end {
                unsafe {
                    core::ptr::write(
                        self.render_buffer.add(row * self.render_stride + column),
                        color,
                    )
                };
            }
        }
    }

    fn rect(&self, x: usize, y: usize, width: usize, height: usize, color: u32) {
        self.rect_at(x, y as isize, width, height, color);
    }

    pub(crate) fn circle_at(&self, center_x: usize, center_y: isize, radius: usize, color: u32) {
        let radius = radius as isize;
        let radius_squared = radius * radius;
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                if dx * dx + dy * dy <= radius_squared {
                    self.pixel(center_x as isize + dx, center_y + dy, color);
                }
            }
        }
    }

    fn circle(&self, center_x: usize, center_y: usize, radius: usize, color: u32) {
        self.circle_at(center_x, center_y as isize, radius, color);
    }

    pub(crate) fn rounded_rect_at(
        &self,
        x: usize,
        y: isize,
        width: usize,
        height: usize,
        radius: usize,
        color: u32,
    ) {
        let radius = radius.min(width / 2).min(height / 2);
        let radius_signed = radius as isize;
        self.rect_at(x + radius, y, width - 2 * radius, height, color);
        self.rect_at(x, y + radius_signed, width, height - 2 * radius, color);
        self.circle_at(x + radius, y + radius_signed, radius, color);
        self.circle_at(x + width - radius - 1, y + radius_signed, radius, color);
        self.circle_at(
            x + radius,
            y + height as isize - radius_signed - 1,
            radius,
            color,
        );
        self.circle_at(
            x + width - radius - 1,
            y + height as isize - radius_signed - 1,
            radius,
            color,
        );
    }

    pub(crate) fn rounded_rect(
        &self,
        x: usize,
        y: usize,
        width: usize,
        height: usize,
        radius: usize,
        color: u32,
    ) {
        self.rounded_rect_at(x, y as isize, width, height, radius, color);
    }

    pub(crate) fn line(&self, from: Contact, to: Contact, radius: usize, color: u32) {
        let dx = (to.x as i32 - from.x as i32).abs();
        let dy = (to.y as i32 - from.y as i32).abs();
        let steps = dx.max(dy).max(1) as usize;
        for step in 0..=steps {
            let x = from.x as i32 + (to.x as i32 - from.x as i32) * step as i32 / steps as i32;
            let y = from.y as i32 + (to.y as i32 - from.y as i32) * step as i32 / steps as i32;
            self.circle(x.max(0) as usize, y.max(0) as usize, radius, color);
        }
    }

    pub(crate) fn background(&self) {
        for y in 0..self.height {
            let red = 7 + y * 10 / self.height;
            let green = 16 + y * 22 / self.height;
            let blue = 26 + y * 34 / self.height;
            let color = 0xff00_0000 | ((red as u32) << 16) | ((green as u32) << 8) | blue as u32;
            self.rect(0, y, self.width, 1, color);
        }
    }

    pub(crate) fn text_at(&self, x: usize, y: isize, scale: usize, text: &[u8], color: u32) {
        let mut cursor = x;
        for byte in text.iter().copied() {
            let rows = glyph(byte);
            for (row, bits) in rows.iter().copied().enumerate() {
                for column in 0..8 {
                    if bits & (0x80 >> column) != 0 {
                        self.rect_at(
                            cursor + column * scale,
                            y + (row * scale) as isize,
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

    pub(crate) fn text(&self, x: usize, y: usize, scale: usize, text: &[u8], color: u32) {
        self.text_at(x, y as isize, scale, text, color);
    }

    pub(crate) fn number_at(&self, x: usize, y: isize, scale: usize, mut value: u32, color: u32) {
        let mut digits = [0u8; 10];
        let mut cursor = digits.len();
        loop {
            cursor -= 1;
            digits[cursor] = b'0' + (value % 10) as u8;
            value /= 10;
            if value == 0 {
                break;
            }
        }
        self.text_at(x, y, scale, &digits[cursor..], color);
    }

    pub(crate) fn number(&self, x: usize, y: usize, scale: usize, value: u32, color: u32) {
        self.number_at(x, y as isize, scale, value, color);
    }

    pub(crate) fn centered(&self, y: usize, scale: usize, text: &[u8], color: u32) {
        let width = text.len().saturating_mul(10 * scale);
        self.text(self.width.saturating_sub(width) / 2, y, scale, text, color);
    }

    pub(crate) fn card_at(
        &self,
        y: isize,
        accent: u32,
        number: &[u8],
        title: &[u8],
        subtitle: &[u8],
        footer: &[u8],
        pressed: bool,
    ) {
        let panel = if pressed { 0xff1c_3142 } else { PANEL };
        self.rounded_rect_at(64, y, self.width - 128, 300, 28, panel);
        self.rect_at(64, y + 40, 5, 220, accent);
        self.circle_at(144, y + 80, 52, accent);
        self.text_at(117, y + 68, 3, number, INK);
        self.text_at(224, y + 44, 4, title, WHITE);
        self.text_at(224, y + 108, 2, subtitle, MUTED);
        self.rect_at(96, y + 184, self.width - 192, 2, BORDER);
        self.text_at(96, y + 224, 2, footer, accent);
    }
}

/// Syscall 6 uses a fixed array of u64 words: count, then x/y/tracking-ID per
/// slot. The original single-contact syscall 5 remains available for other apps.
pub fn poll_touch(report: &mut TouchReport) -> i64 {
    let mut words = [0u64; TOUCH_REPORT_WORDS];
    let status: i64;
    unsafe {
        core::arch::asm!(
            "svc #0",
            in("x8") SYS_TOUCH_READ,
            inlateout("x0") words.as_mut_ptr() as i64 => status,
            in("x1") words.len() * 8,
            options(nostack),
        );
    }
    if status < 0 {
        return status;
    }
    report.count = (status as usize).min(MAX_CONTACTS);
    for index in 0..report.count {
        let base = 1 + index * 3;
        report.set(
            index,
            Contact {
                x: words[base] as u16,
                y: words[base + 1] as u16,
                id: words[base + 2] as u8,
            },
        );
    }
    status
}

pub fn update_shell(shell: &mut Shell) -> bool {
    let mut report = TouchReport::new();
    let status = poll_touch(&mut report);
    shell.update(report, status >= 0)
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
        b'_' => [0, 0, 0, 0, 0, 0, 0, 0xff],
        b',' => [0, 0, 0, 0, 0, 0x18, 0x18, 0x30],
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
