//! Nox PID 1: freestanding Rust userspace, without libc or an operating system.

#![no_std]
#![no_main]

use core::panic::PanicInfo;

mod ui;

const SYS_WRITE: u64 = 0;
const SYS_EXIT: u64 = 1;
const SYS_YIELD: u64 = 2;

#[inline(always)]
fn syscall2(number: u64, argument0: u64, argument1: u64) -> i64 {
    let result: i64;
    unsafe {
        core::arch::asm!(
            "svc #0",
            in("x8") number,
            inlateout("x0") argument0 => result,
            in("x1") argument1,
            options(nostack),
        );
    }
    result
}

fn write(message: &[u8]) -> i64 {
    syscall2(SYS_WRITE, message.as_ptr() as u64, message.len() as u64)
}

#[unsafe(no_mangle)]
#[unsafe(link_section = ".text._start")]
pub extern "C" fn _start() -> ! {
    let message = b"NOX-INIT: Rust userspace running in EL0\n";
    if write(message) != message.len() as i64 {
        syscall2(SYS_EXIT, 1, 0);
    }

    let ready = b"NOX-INIT: SVC write and yield are operational\n";
    write(ready);

    if let Some(framebuffer) = ui::Framebuffer::acquire() {
        let mut taps = 0u32;
        let mut pressed = false;
        let mut touch_available = false;
        ui::draw_home(&framebuffer, taps, pressed, touch_available);
        loop {
            let (status, x, y) = ui::poll_touch();
            let now_pressed = status == 1 && ui::action_contains(x, y);
            let now_available = status >= 0;
            if now_pressed != pressed || now_available != touch_available {
                if pressed && !now_pressed {
                    taps = taps.saturating_add(1);
                }
                pressed = now_pressed;
                touch_available = now_available;
                ui::draw_home(&framebuffer, taps, pressed, touch_available);
            }
            syscall2(SYS_YIELD, 0, 0);
        }
    }

    loop {
        syscall2(SYS_YIELD, 0, 0);
    }
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    syscall2(SYS_EXIT, 101, 0);
    loop {
        core::hint::spin_loop();
    }
}
