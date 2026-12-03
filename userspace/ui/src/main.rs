//! Nox UI - Simple Framebuffer Graphics
//!
//! Renders directly to /dev/fb0 (or kernel framebuffer)
//! Supports basic windowing, widgets, and input

use libc::{c_int, c_void, c_ulong, c_char};
use std::ffi::CString;
use std::os::unix::io::AsRawFd;
use std::fs::OpenOptions;
use std::io::{Read, Write, Seek, SeekFrom};

extern "C" {
    fn open(path: *const c_char, flags: c_int, mode: u32) -> c_int;
    fn close(fd: c_int) -> c_int;
    fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    fn mmap(addr: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, offset: i64) -> *mut c_void;
    fn munmap(addr: *mut c_void, len: usize) -> c_int;
}

const PROT_READ: c_int = 1;
const PROT_WRITE: c_int = 2;
const MAP_SHARED: c_int = 1;
const MAP_PRIVATE: c_int = 2;

const FBIOGET_VSCREENINFO: c_ulong = 0x4600;
const FBIOPUT_VSCREENINFO: c_ulong = 0x4601;
const FBIOGET_FSCREENINFO: c_ulong = 0x4602;

#[repr(C)]
struct FbFixScreeninfo {
    id: [c_char; 16],
    smem_start: u64,
    smem_len: u32,
    type_: u32,
    type_aux: u32,
    visual: u32,
    xpanstep: u16,
    ypanstep: u16,
    ywrapstep: u16,
    line_length: u32,
    mmio_start: u64,
    mmio_len: u32,
    accel: u32,
    capabilities: u16,
    reserved: [u16; 2],
}

#[repr(C)]
struct FbVarScreeninfo {
    xres: u32,
    yres: u32,
    xres_virtual: u32,
    yres_virtual: u32,
    xoffset: u32,
    yoffset: u32,
    bits_per_pixel: u32,
    grayscale: u32,
    red: FbBitfield,
    green: FbBitfield,
    blue: FbBitfield,
    transp: FbBitfield,
    nonstd: u32,
    activate: u32,
    height: u32,
    width: u32,
    accel_flags: u32,
    pixclock: u32,
    left_margin: u32,
    right_margin: u32,
    upper_margin: u32,
    lower_margin: u32,
    hsync_len: u32,
    vsync_len: u32,
    sync: u32,
    vmode: u32,
    rotate: u32,
    colorspace: u32,
    reserved: [u32; 4],
}

#[repr(C)]
struct FbBitfield {
    offset: u32,
    length: u32,
    msb_right: u32,
}

/// Framebuffer device
pub struct Framebuffer {
    fd: c_int,
    fix: FbFixScreeninfo,
    var: FbVarScreeninfo,
    ptr: *mut u8,
    size: usize,
    width: u32,
    height: u32,
    stride: u32,
    bpp: u32,
}

impl Framebuffer {
    pub fn open(device: &str) -> Result<Self, String> {
        let fd = unsafe { open(CString::new(device).unwrap().as_ptr(), libc::O_RDWR, 0) };
        if fd < 0 {
            return Err(format!("Failed to open {}", device));
        }

        let mut fix = FbFixScreeninfo {
            id: [0; 16], smem_start: 0, smem_len: 0, type_: 0, type_aux: 0,
            visual: 0, xpanstep: 0, ypanstep: 0, ywrapstep: 0, line_length: 0,
            mmio_start: 0, mmio_len: 0, accel: 0, capabilities: 0, reserved: [0; 2],
        };

        let mut var = FbVarScreeninfo {
            xres: 0, yres: 0, xres_virtual: 0, yres_virtual: 0, xoffset: 0, yoffset: 0,
            bits_per_pixel: 0, grayscale: 0, red: FbBitfield { offset: 0, length: 0, msb_right: 0 },
            green: FbBitfield { offset: 0, length: 0, msb_right: 0 },
            blue: FbBitfield { offset: 0, length: 0, msb_right: 0 },
            transp: FbBitfield { offset: 0, length: 0, msb_right: 0 },
            nonstd: 0, activate: 0, height: 0, width: 0, accel_flags: 0, pixclock: 0,
            left_margin: 0, right_margin: 0, upper_margin: 0, lower_margin: 0,
            hsync_len: 0, vsync_len: 0, sync: 0, vmode: 0, rotate: 0, colorspace: 0, reserved: [0; 4],
        };

        let res = unsafe { ioctl(fd, FBIOGET_FSCREENINFO, &mut fix as *mut _) };
        if res < 0 {
            return Err("FBIOGET_FSCREENINFO failed".into());
        }

        let res = unsafe { ioctl(fd, FBIOGET_VSCREENINFO, &mut var as *mut _) };
        if res < 0 {
            return Err("FBIOGET_VSCREENINFO failed".into());
        }

        let size = fix.smem_len as usize;
        let ptr = unsafe { mmap(std::ptr::null_mut(), size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0) };
        if ptr == libc::MAP_FAILED as *mut c_void {
            return Err("mmap failed".into());
        }

        Ok(Self {
            fd,
            fix,
            var,
            ptr: ptr as *mut u8,
            size,
            width: var.xres,
            height: var.yres,
            stride: fix.line_length,
            bpp: var.bits_per_pixel,
        })
    }

    pub fn width(&self) -> u32 { self.width }
    pub fn height(&self) -> u32 { self.height }
    pub fn stride(&self) -> u32 { self.stride }
    pub fn bpp(&self) -> u32 { self.bpp }

    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.size) }
    }

    pub fn as_slice(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.ptr, self.size) }
    }

    pub fn set_pixel(&mut self, x: u32, y: u32, color: u32) {
        if x >= self.width || y >= self.height { return; }
        let offset = (y * self.stride + x * (self.bpp / 8)) as usize;
        let bytes = color.to_le_bytes();
        let slice = &mut self.as_mut_slice()[offset..offset+4];
        slice.copy_from_slice(&bytes);
    }

    pub fn fill_rect(&mut self, x: u32, y: u32, w: u32, h: u32, color: u32) {
        let bytes = color.to_le_bytes();
        for dy in 0..h {
            let y_pos = y + dy;
            if y_pos >= self.height { break; }
            let offset = (y_pos * self.stride + x * (self.bpp / 8)) as usize;
            let slice = &mut self.as_mut_slice()[offset..offset + (w * (self.bpp / 8)) as usize];
            for chunk in slice.chunks_exact_mut(4) {
                chunk.copy_from_slice(&bytes);
            }
        }
    }

    pub fn clear(&mut self, color: u32) {
        self.fill_rect(0, 0, self.width, self.height, color);
    }

    pub fn draw_line(&mut self, x0: u32, y0: u32, x1: u32, y1: u32, color: u32) {
        // Bresenham's line algorithm
        let mut x0 = x0 as i32;
        let mut y0 = y0 as i32;
        let x1 = x1 as i32;
        let y1 = y1 as i32;

        let dx = (x1 - x0).abs();
        let dy = -(y1 - y0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;

        loop {
            self.set_pixel(x0 as u32, y0 as u32, color);
            if x0 == x1 && y0 == y1 { break; }
            let e2 = 2 * err;
            if e2 >= dy { err += dy; x0 += sx; }
            if e2 <= dx { err += dx; y0 += sy; }
        }
    }
}

impl Drop for Framebuffer {
    fn drop(&mut self) {
        unsafe { munmap(self.ptr as *mut c_void, self.size) };
        unsafe { close(self.fd) };
    }
}

/// Simple color constants (ARGB8888)
pub mod color {
    pub const BLACK: u32 = 0xFF000000;
    pub const WHITE: u32 = 0xFFFFFFFF;
    pub const RED: u32 = 0xFFFF0000;
    pub const GREEN: u32 = 0xFF00FF00;
    pub const BLUE: u32 = 0xFF0000FF;
    pub const YELLOW: u32 = 0xFFFFFF00;
    pub const CYAN: u32 = 0xFF00FFFF;
    pub const MAGENTA: u32 = 0xFFFF00FF;
    pub const GRAY: u32 = 0xFF808080;
    pub const DARK_GRAY: u32 = 0xFF404040;
    pub const LIGHT_GRAY: u32 = 0xFFC0C0C0;
}

/// Simple UI widgets
pub mod widgets {
    use super::{Framebuffer, color};

    pub fn draw_button(fb: &mut Framebuffer, x: u32, y: u32, w: u32, h: u32, label: &str, pressed: bool) {
        let bg = if pressed { color::DARK_GRAY } else { color::LIGHT_GRAY };
        let border = color::BLACK;

        fb.fill_rect(x, y, w, h, bg);
        fb.draw_line(x, y, x + w - 1, y, border);
        fb.draw_line(x, y, x, y + h - 1, border);
        fb.draw_line(x + w - 1, y, x + w - 1, y + h - 1, border);
        fb.draw_line(x, y + h - 1, x + w - 1, y + h - 1, border);

        // Draw text (simplified - just draw label length)
        let text_x = x + (w - label.len() as u32 * 8) / 2;
        let text_y = y + (h - 16) / 2;
        draw_text_simple(fb, text_x, text_y, label, color::BLACK);
    }

    pub fn draw_window(fb: &mut Framebuffer, x: u32, y: u32, w: u32, h: u32, title: &str) {
        fb.fill_rect(x, y, w, h, color::WHITE);
        fb.draw_line(x, y, x + w - 1, y, color::BLACK);
        fb.draw_line(x, y, x, y + h - 1, color::BLACK);
        fb.draw_line(x + w - 1, y, x + w - 1, y + h - 1, color::BLACK);
        fb.draw_line(x, y + h - 1, x + w - 1, y + h - 1, color::BLACK);

        // Title bar
        fb.fill_rect(x + 1, y + 1, w - 2, 20, color::LIGHT_GRAY);
        draw_text_simple(fb, x + 10, y + 5, title, color::BLACK);

        // Close button
        draw_button(fb, x + w - 30, y + 5, 20, 16, "X", false);
    }

    fn draw_text_simple(fb: &mut Framebuffer, x: u32, y: u32, text: &str, color: u32) {
        // Very simple 8x16 font rendering (placeholder)
        for (i, ch) in text.chars().enumerate() {
            draw_char(fb, x + i as u32 * 8, y, ch, color);
        }
    }

    fn draw_char(fb: &mut Framebuffer, x: u32, y: u32, ch: char, color: u32) {
        // 8x16 bitmap font (simplified - just draw a block)
        fb.fill_rect(x, y, 8, 16, color);
    }
}

/// Input handling
pub mod input {
    use libc::{c_int, c_void, c_ulong, c_char, input_event};
    use std::ffi::CString;

    extern "C" {
        fn open(path: *const c_char, flags: c_int, mode: u32) -> c_int;
        fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
        fn close(fd: c_int) -> c_int;
    }

    const EV_KEY: u16 = 1;
    const EV_REL: u16 = 2;
    const EV_ABS: u16 = 3;
    const EV_SYN: u16 = 0;

    #[derive(Debug, Clone, Copy)]
    pub struct KeyEvent {
        pub code: u16,
        pub value: i32, // 0=release, 1=press, 2=repeat
    }

    #[derive(Debug, Clone, Copy)]
    pub struct MouseEvent {
        pub dx: i32,
        pub dy: i32,
        pub buttons: u32,
    }

    pub struct InputDevice {
        fd: c_int,
    }

    impl InputDevice {
        pub fn open(device: &str) -> Result<Self, String> {
            let fd = unsafe { open(CString::new(device).unwrap().as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK, 0) };
            if fd < 0 {
                return Err(format!("Failed to open {}", device));
            }
            Ok(Self { fd })
        }

        pub fn poll(&self) -> Vec<InputEvent> {
            let mut events = Vec::new();
            let mut buf = [0u8; 64 * std::mem::size_of::<input_event>()];

            let n = unsafe { read(self.fd, buf.as_mut_ptr() as *mut c_void, buf.len()) };
            if n > 0 {
                let count = n as usize / std::mem::size_of::<input_event>();
                for i in 0..count {
                    let ev = unsafe { *(buf.as_ptr().add(i * std::mem::size_of::<input_event>()) as *const input_event) };
                    events.push(InputEvent::from_linux(ev));
                }
            }
            events
        }
    }

    #[derive(Debug, Clone, Copy)]
    pub enum InputEvent {
        Key(KeyEvent),
        Mouse(MouseEvent),
        Touch { x: u32, y: u32, pressure: u32 },
        None,
    }

    impl InputEvent {
        fn from_linux(ev: input_event) -> Self {
            match ev.type_ {
                EV_KEY => InputEvent::Key(KeyEvent { code: ev.code, value: ev.value }),
                EV_REL => InputEvent::Mouse(MouseEvent {
                    dx: if ev.code == 0 { ev.value } else { 0 },
                    dy: if ev.code == 1 { ev.value } else { 0 },
                    buttons: 0,
                }),
                EV_ABS => InputEvent::Touch {
                    x: if ev.code == 0 { ev.value as u32 } else { 0 },
                    y: if ev.code == 1 { ev.value as u32 } else { 0 },
                    pressure: if ev.code == 24 { ev.value as u32 } else { 0 },
                },
                _ => InputEvent::None,
            }
        }
    }

    impl Drop for InputDevice {
        fn drop(&mut self) {
            unsafe { close(self.fd) };
        }
    }
}

/// Main UI loop
pub fn run_ui() -> Result<(), String> {
    // Open framebuffer
    let mut fb = Framebuffer::open("/dev/fb0")?;
    println!("Framebuffer: {}x{} @ {}bpp, stride {}", fb.width(), fb.height(), fb.bpp(), fb.stride());

    // Open input devices
    let _keyboard = input::InputDevice::open("/dev/input/event0").ok();
    let _mouse = input::InputDevice::open("/dev/input/event1").ok();
    let _touch = input::InputDevice::open("/dev/input/event2").ok();

    // Clear screen
    fb.clear(color::BLUE);

    // Draw a simple UI
    widgets::draw_window(&mut fb, 50, 50, 400, 300, "Nox OS");
    widgets::draw_button(&mut fb, 100, 150, 100, 40, "Click Me", false);
    widgets::draw_button(&mut fb, 250, 150, 100, 40, "Exit", false);

    // Draw some graphics
    for i in 0..10 {
        fb.draw_line(50 + i * 20, 250, 50 + i * 20, 300, color::YELLOW);
    }

    fb.fill_rect(100, 300, 300, 2, color::WHITE);

    println!("UI rendered. Press Ctrl+C to exit.");

    // Event loop
    loop {
        std::thread::sleep(std::time::Duration::from_millis(16));

        // Poll input
        // TODO: Handle input events
    }
}

fn main() {
    if let Err(e) = run_ui() {
        eprintln!("UI error: {}", e);
        std::process::exit(1);
    }
}