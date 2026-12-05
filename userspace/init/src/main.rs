//! Nox PID 1: freestanding Rust userspace, without libc or an operating system.

#![no_std]
#![no_main]

use core::panic::PanicInfo;

mod shell;
mod ui;
mod view;

const SYS_WRITE: u64 = 0;
const SYS_EXIT: u64 = 1;
const SYS_YIELD: u64 = 2;
const SYS_TOUCH_READ: u64 = 6;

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

fn check_user_pointer_rejection(read_only: &[u8]) -> bool {
    const UNMAPPED_USER_ADDRESS: u64 = 0x0080_0000;
    const EFAULT: i64 = -14;
    const EINVAL: i64 = -22;

    syscall2(SYS_WRITE, UNMAPPED_USER_ADDRESS, 16) == EFAULT
        && syscall2(SYS_TOUCH_READ, UNMAPPED_USER_ADDRESS, 248) == EFAULT
        && syscall2(SYS_TOUCH_READ, read_only.as_ptr() as u64, 248) == EFAULT
        && syscall2(SYS_TOUCH_READ, read_only.as_ptr() as u64 + 1, 248) == EINVAL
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
    if !check_user_pointer_rejection(ready) {
        syscall2(SYS_EXIT, 1, 0);
    }
    write(b"NOX-INIT: user pointer validation passed\n");

    if let Some(mut framebuffer) = ui::Framebuffer::acquire() {
        let mut shell = shell::Shell::new();
        view::draw(&mut framebuffer, &shell);
        loop {
            if ui::update_shell(&mut shell) {
                view::draw(&mut framebuffer, &shell);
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
