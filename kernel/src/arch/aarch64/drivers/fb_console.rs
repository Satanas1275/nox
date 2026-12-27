//! Allocation-free text console for the bootloader-provided framebuffer.
//!
//! The Topaz ABL leaves a 1080x2400, 32-bit simple-framebuffer active.  This
//! module deliberately does not touch the DPU: the panel and display pipeline
//! keep their bootloader configuration while Nox writes pixels into memory.

use core::fmt::{self, Write};
use spin::Mutex;

const FB_BASE: usize = 0x5c00_0000;
const WIDTH: usize = 1080;
const HEIGHT: usize = 2400;
const STRIDE: usize = WIDTH;
const SCALE: usize = 2;
const CELL_W: usize = 8 * SCALE;
const CELL_H: usize = 8 * SCALE;
const MARGIN: usize = 48;
const TEXT_TOP: usize = 344;

pub const WHITE: u32 = 0xffee_f4ff;
pub const MUTED: u32 = 0xff91_a4bd;
pub const GREEN: u32 = 0xff55_d99a;
pub const RED: u32 = 0xffff_647c;
pub const CYAN: u32 = 0xff59_d6e8;
const BACKGROUND: u32 = 0xff0b_1018;
const PANEL: u32 = 0xff13_1c29;

struct Console {
    base: usize,
    width: usize,
    height: usize,
    stride: usize,
    x: usize,
    y: usize,
    foreground: u32,
    background: u32,
    ready: bool,
}

impl Console {
    const fn new(base: usize, width: usize, height: usize, stride: usize) -> Self {
        Self {
            base,
            width,
            height,
            stride,
            x: MARGIN,
            y: TEXT_TOP,
            foreground: WHITE,
            background: BACKGROUND,
            ready: false,
        }
    }

    #[inline]
    fn put_pixel(&mut self, x: usize, y: usize, color: u32) {
        if x >= self.width || y >= self.height {
            return;
        }
        unsafe {
            core::ptr::write_volatile(
                (self.base as *mut u32).add(y * self.stride + x),
                color,
            );
        }
    }

    fn fill_rect(&mut self, x: usize, y: usize, width: usize, height: usize, color: u32) {
        let x_end = x.saturating_add(width).min(self.width);
        let y_end = y.saturating_add(height).min(self.height);
        for row in y..y_end {
            for col in x..x_end {
                self.put_pixel(col, row, color);
            }
        }
    }

    fn glyph(&mut self, byte: u8, x: usize, y: usize, scale: usize, color: u32) {
        let rows = glyph(byte);
        for (row, bits) in rows.iter().copied().enumerate() {
            for col in 0..8 {
                // Bit 7 is the leftmost pixel. Only set foreground pixels so
                // the panel background remains visible behind the text.
                if bits & (0x80 >> col) != 0 {
                    self.fill_rect(
                        x + col * scale,
                        y + row * scale,
                        scale,
                        scale,
                        color,
                    );
                }
            }
        }
    }

    fn newline(&mut self) {
        self.x = MARGIN;
        self.y += CELL_H + 8;
        let bottom = self.y + CELL_H;
        if bottom > self.height - MARGIN {
            self.scroll();
        }
    }

    fn scroll(&mut self) {
        let distance = CELL_H + 8;
        for y in TEXT_TOP..self.height - distance {
            for x in 0..self.width {
                let src = (self.base as *const u32).wrapping_add((y + distance) * self.stride + x);
                let dst = (self.base as *mut u32).wrapping_add(y * self.stride + x);
                unsafe {
                    let pixel = core::ptr::read_volatile(src);
                    core::ptr::write_volatile(dst, pixel);
                }
            }
        }
        self.y = self.height - distance - CELL_H;
        self.fill_rect(0, self.height - distance, self.width, distance, self.background);
    }

    fn byte(&mut self, byte: u8) {
        match byte {
            b'\n' => self.newline(),
            b'\r' => self.x = MARGIN,
            b'\t' => {
                let spaces = 4 - ((self.x - MARGIN) / CELL_W) % 4;
                for _ in 0..spaces {
                    self.byte(b' ');
                }
            }
            0x08 => {
                if self.x >= MARGIN + CELL_W {
                    self.x -= CELL_W;
                    self.fill_rect(self.x, self.y, CELL_W, CELL_H, self.background);
                }
            }
            0x20..=0x7e => {
                if self.x + CELL_W > self.width - MARGIN {
                    self.newline();
                }
                self.glyph(byte, self.x, self.y, SCALE, self.foreground);
                self.x += CELL_W;
            }
            _ => self.byte(b'?'),
        }
    }

    fn set_color(&mut self, color: u32) {
        self.foreground = color;
    }

    fn boot_screen(&mut self, version: &str) {
        self.ready = true;
        self.x = MARGIN;
        self.y = TEXT_TOP;
        self.foreground = WHITE;
        self.background = BACKGROUND;

        // Keep y=0..128 intact: assembly and Rust boot-stage squares live there.
        self.fill_rect(0, 128, self.width, self.height - 128, BACKGROUND);
        self.fill_rect(32, 144, self.width - 64, 164, PANEL);
        self.fill_rect(48, 160, 6, 64, CYAN);

        for (i, byte) in b"NOX".iter().copied().enumerate() {
            self.glyph(byte, 80 + i * 56, 160, 6, WHITE);
        }
        for (i, byte) in b"FROM-SCRATCH ARM64 KERNEL".iter().copied().enumerate() {
            self.glyph(byte, 80 + i * CELL_W, 224, SCALE, MUTED);
        }
        self.x = 80;
        self.y = if cfg!(feature = "rpm_gpu_pad_probe") { 272 } else { 264 };
        self.write_fmt(format_args!("Build {}  |  Xiaomi Topaz / SM6225\n", version))
            .ok();
        self.y = TEXT_TOP;
        self.x = MARGIN;
        self.fill_rect(MARGIN, 320, self.width - 2 * MARGIN, 2, 0xff26_3548);
        unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
    }
}

impl Write for Console {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        if self.ready {
            for byte in s.bytes() {
                self.byte(byte);
            }
        }
        Ok(())
    }
}

static CONSOLE: Mutex<Console> = Mutex::new(Console::new(FB_BASE, WIDTH, HEIGHT, STRIDE));

/// Draw the boot screen without discarding the early debug squares.
pub fn boot_screen(version: &str) {
    CONSOLE.lock().boot_screen(version);
}

/// Write formatted text to the on-screen console.
pub fn print(args: fmt::Arguments) {
    let mut console = CONSOLE.lock();
    let _ = console.write_fmt(args);
    // ABL scans the framebuffer continuously. Make sure all writes become
    // visible before returning; no D-cache maintenance is needed while the
    // early boot runs with caches disabled.
    unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
}

pub fn set_color(color: u32) {
    CONSOLE.lock().set_color(color);
}

#[macro_export]
macro_rules! fb_print {
    ($($arg:tt)*) => {
        $crate::arch::aarch64::drivers::fb_console::print(core::format_args!($($arg)*))
    };
}

#[macro_export]
macro_rules! fb_println {
    () => { $crate::fb_print!("\n") };
    ($($arg:tt)*) => { $crate::fb_print!("{}\n", core::format_args!($($arg)*)) };
}

// Compact 8x8 bitmap font. Lowercase input intentionally uses uppercase
// glyphs, keeping the early console small and readable on the phone panel.
fn glyph(byte: u8) -> [u8; 8] {
    match byte.to_ascii_uppercase() {
        b' ' => [0, 0, 0, 0, 0, 0, 0, 0],
        b'!' => [0x18, 0x18, 0x18, 0x18, 0x18, 0x00, 0x18, 0x00],
        b'"' => [0x36, 0x36, 0x24, 0x00, 0x00, 0x00, 0x00, 0x00],
        b'#' => [0x36, 0x36, 0x7f, 0x36, 0x7f, 0x36, 0x36, 0x00],
        b'%' => [0x62, 0x66, 0x0c, 0x18, 0x30, 0x66, 0x46, 0x00],
        b'&' => [0x1c, 0x36, 0x1c, 0x38, 0x6f, 0x66, 0x3b, 0x00],
        b'\'' => [0x18, 0x18, 0x30, 0x00, 0x00, 0x00, 0x00, 0x00],
        b'(' => [0x0c, 0x18, 0x30, 0x30, 0x30, 0x18, 0x0c, 0x00],
        b')' => [0x30, 0x18, 0x0c, 0x0c, 0x0c, 0x18, 0x30, 0x00],
        b'*' => [0x00, 0x66, 0x3c, 0xff, 0x3c, 0x66, 0x00, 0x00],
        b'+' => [0x00, 0x18, 0x18, 0x7e, 0x18, 0x18, 0x00, 0x00],
        b',' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x18, 0x30, 0x00],
        b'-' => [0x00, 0x00, 0x00, 0x7e, 0x00, 0x00, 0x00, 0x00],
        b'.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x18, 0x18, 0x00],
        b'/' => [0x06, 0x0c, 0x18, 0x30, 0x60, 0xc0, 0x80, 0x00],
        b'0' => [0x3c, 0x66, 0x6e, 0x76, 0x66, 0x66, 0x3c, 0x00],
        b'1' => [0x18, 0x38, 0x18, 0x18, 0x18, 0x18, 0x7e, 0x00],
        b'2' => [0x3c, 0x66, 0x06, 0x0c, 0x18, 0x30, 0x7e, 0x00],
        b'3' => [0x3c, 0x66, 0x06, 0x1c, 0x06, 0x66, 0x3c, 0x00],
        b'4' => [0x0c, 0x1c, 0x3c, 0x6c, 0x7e, 0x0c, 0x0c, 0x00],
        b'5' => [0x7e, 0x60, 0x7c, 0x06, 0x06, 0x66, 0x3c, 0x00],
        b'6' => [0x1c, 0x30, 0x60, 0x7c, 0x66, 0x66, 0x3c, 0x00],
        b'7' => [0x7e, 0x06, 0x0c, 0x18, 0x30, 0x30, 0x30, 0x00],
        b'8' => [0x3c, 0x66, 0x66, 0x3c, 0x66, 0x66, 0x3c, 0x00],
        b'9' => [0x3c, 0x66, 0x66, 0x3e, 0x06, 0x0c, 0x38, 0x00],
        b':' => [0x00, 0x18, 0x18, 0x00, 0x00, 0x18, 0x18, 0x00],
        b';' => [0x00, 0x18, 0x18, 0x00, 0x00, 0x18, 0x30, 0x00],
        b'<' => [0x0c, 0x18, 0x30, 0x60, 0x30, 0x18, 0x0c, 0x00],
        b'=' => [0x00, 0x00, 0x7e, 0x00, 0x7e, 0x00, 0x00, 0x00],
        b'>' => [0x30, 0x18, 0x0c, 0x06, 0x0c, 0x18, 0x30, 0x00],
        b'?' => [0x3c, 0x66, 0x06, 0x0c, 0x18, 0x00, 0x18, 0x00],
        b'@' => [0x3c, 0x66, 0x6e, 0x6a, 0x6e, 0x60, 0x3c, 0x00],
        b'A' => [0x18, 0x3c, 0x66, 0x66, 0x7e, 0x66, 0x66, 0x00],
        b'B' => [0x7c, 0x66, 0x66, 0x7c, 0x66, 0x66, 0x7c, 0x00],
        b'C' => [0x3c, 0x66, 0x60, 0x60, 0x60, 0x66, 0x3c, 0x00],
        b'D' => [0x78, 0x6c, 0x66, 0x66, 0x66, 0x6c, 0x78, 0x00],
        b'E' => [0x7e, 0x60, 0x60, 0x7c, 0x60, 0x60, 0x7e, 0x00],
        b'F' => [0x7e, 0x60, 0x60, 0x7c, 0x60, 0x60, 0x60, 0x00],
        b'G' => [0x3c, 0x66, 0x60, 0x6e, 0x66, 0x66, 0x3e, 0x00],
        b'H' => [0x66, 0x66, 0x66, 0x7e, 0x66, 0x66, 0x66, 0x00],
        b'I' => [0x7e, 0x18, 0x18, 0x18, 0x18, 0x18, 0x7e, 0x00],
        b'J' => [0x1e, 0x0c, 0x0c, 0x0c, 0x6c, 0x6c, 0x38, 0x00],
        b'K' => [0x66, 0x6c, 0x78, 0x70, 0x78, 0x6c, 0x66, 0x00],
        b'L' => [0x60, 0x60, 0x60, 0x60, 0x60, 0x60, 0x7e, 0x00],
        b'M' => [0x63, 0x77, 0x7f, 0x6b, 0x63, 0x63, 0x63, 0x00],
        b'N' => [0x66, 0x76, 0x7e, 0x7e, 0x6e, 0x66, 0x66, 0x00],
        b'O' => [0x3c, 0x66, 0x66, 0x66, 0x66, 0x66, 0x3c, 0x00],
        b'P' => [0x7c, 0x66, 0x66, 0x7c, 0x60, 0x60, 0x60, 0x00],
        b'Q' => [0x3c, 0x66, 0x66, 0x66, 0x66, 0x6c, 0x36, 0x00],
        b'R' => [0x7c, 0x66, 0x66, 0x7c, 0x78, 0x6c, 0x66, 0x00],
        b'S' => [0x3c, 0x66, 0x60, 0x3c, 0x06, 0x66, 0x3c, 0x00],
        b'T' => [0x7e, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x00],
        b'U' => [0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x3c, 0x00],
        b'V' => [0x66, 0x66, 0x66, 0x66, 0x66, 0x3c, 0x18, 0x00],
        b'W' => [0x63, 0x63, 0x63, 0x6b, 0x7f, 0x77, 0x63, 0x00],
        b'X' => [0x66, 0x66, 0x3c, 0x18, 0x3c, 0x66, 0x66, 0x00],
        b'Y' => [0x66, 0x66, 0x66, 0x3c, 0x18, 0x18, 0x18, 0x00],
        b'Z' => [0x7e, 0x06, 0x0c, 0x18, 0x30, 0x60, 0x7e, 0x00],
        b'[' => [0x3c, 0x30, 0x30, 0x30, 0x30, 0x30, 0x3c, 0x00],
        b'\\' => [0xc0, 0x60, 0x30, 0x18, 0x0c, 0x06, 0x02, 0x00],
        b']' => [0x3c, 0x0c, 0x0c, 0x0c, 0x0c, 0x0c, 0x3c, 0x00],
        b'^' => [0x18, 0x3c, 0x66, 0x00, 0x00, 0x00, 0x00, 0x00],
        b'_' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0x00],
        b'{' => [0x0e, 0x18, 0x18, 0x70, 0x18, 0x18, 0x0e, 0x00],
        b'|' => [0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x00],
        b'}' => [0x70, 0x18, 0x18, 0x0e, 0x18, 0x18, 0x70, 0x00],
        b'~' => [0x32, 0x7e, 0x4c, 0x00, 0x00, 0x00, 0x00, 0x00],
        _ => [0x3c, 0x66, 0x06, 0x0c, 0x18, 0x00, 0x18, 0x00],
    }
}

/// Only present the verified DMA snapshot. Keep clear of the scrolling log.
#[cfg(feature = "rpm_gpu_submit_probe")]
pub fn show_cp_tile(pixels: &[u32], left:usize) {
    let mut console = CONSOLE.lock();
    for (i, &color) in pixels.iter().enumerate() {
        console.fill_rect(left + (i % 16) * 7, 162 + (i / 16) * 7, 7, 7, color);
    }
    unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
}

#[cfg(feature="rpm_gpu_mixer_probe")]
impl Console {
    fn label(&mut self, x:usize,y:usize,s:usize,color:u32,text:&str){
        for (i,c) in text.bytes().enumerate(){self.glyph(c,x+8*s*i,y,s,color);}
    }
}

#[cfg(feature="rpm_gpu_mixer_probe")]
pub fn mixer_screen(){
    let mut c=CONSOLE.lock();
    c.fill_rect(0,TEXT_TOP,WIDTH,HEIGHT-TEXT_TOP,BACKGROUND);
    c.label(60,490,3,CYAN,"NOX  /  ADRENO 610");
    c.label(60,580,8,WHITE,"Color mixer");
    c.label(60,1060,3,MUTED,"CHANNEL");
    c.label(430,1060,3,MUTED,"LEVEL");
    c.label(878,1060,3,MUTED,"RESET");
    c.label(60,1380,3,WHITE,"Tap a channel and drag the slider.");
    c.label(60,1440,3,MUTED,"Tap the preview to reset.");
    c.label(60,1600,3,CYAN,"60 SECOND TOUCH TEST");
    c.x=MARGIN;c.y=1760;
    unsafe{core::arch::asm!("dsb sy");}
}

#[cfg(feature="rpm_gpu_mixer_probe")]
pub fn mixer_value(color:u32,channel:usize){
    let mut c=CONSOLE.lock();
    c.fill_rect(60,784,960,184,BACKGROUND);
    c.label(60,784,9,WHITE,"#");
    for i in 0..6{
        let digit=b"0123456789ABCDEF"[((color>>(4*(5-i)))&15)as usize];
        c.glyph(digit,132+72*i,784,9,WHITE);
    }
    c.label(60,910,3,MUTED,["RED","GREEN","BLUE"][channel]);
    let v=(color>>(16-channel*8))&255;
    for (i,d) in [100,10,1].into_iter().enumerate(){
        c.glyph(b'0'+((v/d)%10)as u8,236+24*i,910,3,WHITE);
    }
    unsafe{core::arch::asm!("dsb sy");}
}

#[cfg(feature="rpm_gpu_system_probe")]
pub fn system_screen() {
    let mut c = CONSOLE.lock();
    c.fill_rect(0,TEXT_TOP,WIDTH,HEIGHT-TEXT_TOP,BACKGROUND);
    c.label(60,410,3,CYAN,"NOX  /  SYSTEM   +   ADRENO 610");
    c.label(60,492,7,WHITE,"Quick settings");
    c.label(60,604,3,MUTED,"BATTERY");
    c.label(60,1040,3,CYAN,"BRIGHTNESS");
    c.label(854,1040,3,CYAN,"POWER");
    c.label(60,1410,3,MUTED,"Tap - or +  /  Drag from 5% to 80%");
    c.label(60,1550,3,WHITE,"POWER BUS   /   READ ONLY");
    c.x=MARGIN;
    c.y=1910;
    unsafe { core::arch::asm!("dsb sy"); }
}

#[cfg(feature="rpm_gpu_system_probe")]
#[path = "system_text.rs"]
mod system_text;
#[cfg(feature="rpm_gpu_system_probe")]
pub use system_text::Rows;

#[cfg(feature="rpm_gpu_system_probe")]
pub fn system_line(rows:&mut Rows,y:usize,scale:usize,color:u32,args:fmt::Arguments<'_>) {
    let mut c = CONSOLE.lock();
    rows.update(y,color,args,|i,byte| {
        let x=60+i*8*scale;
        if x+8*scale>1020 {return;}
        // Write the final bitmap directly. Never show a blank line between values.
        for (dy,bits) in glyph(byte).into_iter().enumerate() {
            for dx in 0..8 {
                let pixel=if bits&(0x80>>dx)!=0 {color} else {BACKGROUND};
                c.fill_rect(x+dx*scale,y+dy*scale,scale,scale,pixel);
            }
        }
    });
    unsafe { core::arch::asm!("dsb sy"); }
}
