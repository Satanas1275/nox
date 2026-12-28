//! ARM64 Linux PCM source for a PipeWire speaker test, sharing NOX's renderer.
#![no_std]
#![no_main]
#[path = "../kernel/src/arch/aarch64/drivers/desktop_pcm.rs"]
mod pcm;
use core::arch::asm;

fn exit(rc: usize) -> ! {
    unsafe { asm!("svc 0",in("x8")93usize,in("x0")rc,options(noreturn)) }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    exit(2)
}
#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    if pcm::LENGTH == 0 {
        exit(1)
    }
    let mut buffer = [[0i16; 2]; 960];
    let mut start = 0;
    loop {
        let n = pcm::render(start, 8, &mut buffer);
        if n == 0 {
            exit(0)
        }
        let mut bytes = buffer[..n].as_flattened();
        while !bytes.is_empty() {
            let rc: isize;
            unsafe {
                asm!("svc 0",in("x8")64usize,inlateout("x0")1usize=>rc,in("x1")bytes.as_ptr(),in("x2")core::mem::size_of_val(bytes),options(nostack))
            }
            if rc == -4 {
                continue;
            }
            if rc <= 0 || rc & 1 != 0 {
                exit(3)
            }
            bytes = &bytes[rc as usize / 2..];
        }
        start += n;
    }
}
