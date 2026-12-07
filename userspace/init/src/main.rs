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
    const USER_STACK_BOTTOM: u64 = 0x00ff_8000;
    const USER_LIMIT: u64 = 0x0100_0000;
    const EFAULT: i64 = -14;
    const EINVAL: i64 = -22;
    unsafe extern "C" {
        static __bss_end: u8;
    }

    // A fixed hole is not stable: the large render buffer lives in BSS. Start
    // at the first page after the loaded image, while retaining the stack gap.
    let bss_end = core::ptr::addr_of!(__bss_end) as u64;
    let unmapped = (bss_end + 4095) & !4095;
    if unmapped >= USER_STACK_BOTTOM {
        write(b"NOX-INIT: no unmapped probe page available\n");
        return false;
    }

    if syscall2(SYS_WRITE, unmapped, 16) != EFAULT {
        write(b"NOX-INIT: unmapped write probe failed\n");
        return false;
    }
    if syscall2(SYS_TOUCH_READ, unmapped, 248) != EFAULT {
        write(b"NOX-INIT: unmapped touch probe failed\n");
        return false;
    }
    if syscall2(SYS_TOUCH_READ, USER_LIMIT - 8, 248) != EFAULT {
        write(b"NOX-INIT: user limit crossing probe failed\n");
        return false;
    }
    if syscall2(SYS_TOUCH_READ, u64::MAX - 7, 248) != EFAULT {
        write(b"NOX-INIT: address overflow probe failed\n");
        return false;
    }
    // String literals have byte alignment. The touch ABI rejects a misaligned
    // buffer with EINVAL before it checks page permissions, so align down into
    // the same read-only mapping for the permission probe itself.
    let aligned_read_only = (read_only.as_ptr() as u64) & !7;
    if syscall2(SYS_TOUCH_READ, aligned_read_only, 248) != EFAULT {
        write(b"NOX-INIT: read-only touch probe failed\n");
        return false;
    }
    if syscall2(SYS_TOUCH_READ, aligned_read_only + 1, 248) != EINVAL {
        write(b"NOX-INIT: alignment probe failed\n");
        return false;
    }
    true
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
