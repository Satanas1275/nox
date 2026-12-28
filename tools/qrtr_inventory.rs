//! Static Linux arm64 binary. One local wildcard lookup, QMI probes only in the separate query_services binary.
#![no_std]
#![no_main]
use core::{
    arch::asm,
    fmt::{self, Write},
};
#[cfg(query_services)]
#[path = "../kernel/src/arch/aarch64/drivers/topaz_clients.rs"]
mod clients;
#[cfg(query_services)]
#[path = "../kernel/src/arch/aarch64/drivers/qmi.rs"]
mod qmi;
#[path = "../kernel/src/arch/aarch64/drivers/qrtr.rs"]
mod qrtr;
use qrtr::{CTRL, Event};
struct Console;
impl Write for Console {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let mut bytes = s.as_bytes();
        while !bytes.is_empty() {
            let n = unsafe { call(64, [1, bytes.as_ptr() as usize, bytes.len(), 0, 0, 0]) };
            if n <= 0 {
                return Err(fmt::Error);
            }
            bytes = &bytes[n as usize..];
        }
        Ok(())
    }
}
// Linux arm64 syscall ABI. No nomem: kernel may update user buffers.
unsafe fn call(n: usize, a: [usize; 6]) -> isize {
    let ret: isize;
    unsafe {
        asm!("svc 0",in("x8") n,inlateout("x0") a[0]=>ret,in("x1") a[1],in("x2") a[2],in("x3") a[3],in("x4") a[4],in("x5") a[5],options(nostack))
    };
    ret
}
fn exit(code: usize) -> ! {
    unsafe { asm!("svc 0",in("x8")93usize,in("x0")code,options(noreturn)) }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    exit(2)
}
#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    match unsafe { inventory() } {
        Ok(()) => exit(0),
        Err((stage, rc)) => {
            let _ = writeln!(Console, "Incomplete QRTR inventory at {} rc={}", stage, rc);
            exit(1)
        }
    }
}
unsafe fn inventory() -> Result<(), (&'static str, isize)> {
    // sockaddr_qrtr = u16 family + padding + node + port, little endian.
    unsafe {
        let fd = call(198, [42, 2, 0, 0, 0, 0]);
        if fd < 0 {
            return Err(("socket", fd));
        }
        let fd = fd as usize;
        let mut addr = [0u32; 3];
        let mut len = 12u32;
        let rc = call(
            204,
            [
                fd,
                addr.as_mut_ptr() as usize,
                &mut len as *mut _ as usize,
                0,
                0,
                0,
            ],
        );
        if rc != 0 || len != 12 || addr[0] & 65535 != 42 {
            return Err(("getsockname", rc));
        }
        addr[0] = 42;
        addr[2] = CTRL;
        let rc = call(
            206,
            [
                fd,
                qrtr::LOOKUP.as_ptr() as usize,
                20,
                0x40,
                addr.as_ptr() as usize,
                12,
            ],
        );
        if rc != 20 {
            return Err(("lookup", rc));
        }
        #[cfg(query_services)]
        let mut services = [None; 2];
        let mut count = 0;
        // Linux raw ppoll updates its timeout in place. Bound both the
        // accumulated sleep and the number of datagrams.
        let mut timeout = [3i64, 0];
        for _ in 0..1024 {
            let mut poll = [fd as i32, 1];
            let rc = call(
                73,
                [
                    poll.as_mut_ptr() as usize,
                    1,
                    timeout.as_mut_ptr() as usize,
                    0,
                    0,
                    0,
                ],
            );
            if rc != 1 {
                return Err(("poll", rc));
            }
            let mut buf = [0u8; 21];
            let mut from = [0u32; 3];
            len = 12;
            let rc = call(
                207,
                [
                    fd,
                    buf.as_mut_ptr() as usize,
                    21,
                    0x40,
                    from.as_mut_ptr() as usize,
                    &mut len as *mut _ as usize,
                ],
            );
            if rc < 0 {
                return Err(("recv", rc));
            }
            if rc != 20 || len != 12 || from[0] & 65535 != 42 || from[1..] != addr[1..] {
                continue;
            }
            let Some(event) = qrtr::parse(&buf[..20]) else {
                return Err(("control", rc));
            };
            match event {
                Event::Complete => {
                    let _ = writeln!(Console, "End of lookup, {} events", count);
                    #[cfg(query_services)]
                    for s in services.into_iter().flatten() {
                        if let Err((stage, rc)) = probe(fd, s) {
                            let _ = writeln!(
                                Console,
                                "{} unavailable at {} rc={}",
                                s.label(),
                                stage,
                                rc
                            );
                        }
                    }
                    return Ok(());
                }
                Event::Add(s) | Event::Remove(s) => {
                    #[cfg(query_services)]
                    if let Some(i) = [3, 69].iter().position(|v| *v == s.service) {
                        if matches!(event, Event::Add(_)) {
                            services[i] = Some(s)
                        } else if services[i] == Some(s) {
                            services[i] = None
                        }
                    }
                    count += 1;
                    writeln!(
                        Console,
                        "{} {} id={} version={} instance={} node={} port={}",
                        if matches!(event, Event::Add(_)) {
                            "+"
                        } else {
                            "-"
                        },
                        s.label(),
                        s.service,
                        s.instance & 255,
                        s.instance >> 8,
                        s.node,
                        s.port
                    )
                    .map_err(|_| ("stdout", -1))?;
                }
            }
        }
        Err(("limit", 1024))
    }
}

#[cfg(query_services)]
unsafe fn probe(fd: usize, s: qrtr::Server) -> Result<(), (&'static str, isize)> {
    use clients::Query;
    let q = if s.service == 3 {
        Query::ServingSystem
    } else {
        Query::WlanCapabilities
    };
    let (pending, req) = q
        .start(s.service, s.node, s.port, s.service as u16)
        .ok_or(("endpoint", 0))?;
    let dst = [42u32, s.node, s.port];
    unsafe {
        let rc = call(
            206,
            [
                fd,
                req.as_ptr() as usize,
                req.len(),
                0x40,
                dst.as_ptr() as usize,
                12,
            ],
        );
        if rc != 7 {
            return Err(("request", rc));
        }
        let mut timeout = [2i64, 0];
        for _ in 0..64 {
            let mut poll = [fd as i32, 1];
            let rc = call(
                73,
                [
                    poll.as_mut_ptr() as usize,
                    1,
                    timeout.as_mut_ptr() as usize,
                    0,
                    0,
                    0,
                ],
            );
            if rc != 1 {
                return Err(("poll", rc));
            }
            let mut b = [0u8; 4096];
            let mut from = [0u32; 3];
            let mut len = 12u32;
            let rc = call(
                207,
                [
                    fd,
                    b.as_mut_ptr() as usize,
                    b.len(),
                    0x60,
                    from.as_mut_ptr() as usize,
                    &mut len as *mut _ as usize,
                ],
            );
            if rc < 0 || rc as usize > b.len() {
                return Err(("receive", rc));
            }
            if len != 12 || from[0] & 65535 != 42 || from[1..] != dst[1..] {
                continue;
            }
            let frame = &b[..rc as usize];
            if frame.first() != Some(&2) {
                continue;
            }
            let reply = pending
                .finish(from[1], from[2], frame)
                .ok_or(("response", rc))?;
            return writeln!(Console, "{} {:?}", s.label(), reply).map_err(|_| ("stdout", -1));
        }
    }
    Err(("limit", 64))
}
