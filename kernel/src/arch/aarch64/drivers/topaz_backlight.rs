//! Topaz DSI0. The boot pipeline uses physical addresses below 4 GiB.
//! Linux panel-xiaomi-m7-38-0c-0a uses high-speed DCS 51, MSB first.
//! Controller offsets include the 6G version word (see msm dsi.xml).
const CTRL: usize = 4;
const STATUS: usize = 8;
const DMA: usize = 0x3c;
const BASE: usize = 0x48;
const LEN: usize = 0x4c;
const TRIG: usize = 0x84;
const START: usize = 0x90;
const IRQ: usize = 0x110;
const TPG: usize = 0x15c;
const DONE: u32 = 1;
const ERROR: u32 = 1 << 24;
const W1C: u32 = ERROR | 0x110101;
pub const STEPS: u8 = 16;

// Immutable, cache-line isolated, permanently resident even after timeout.
#[repr(align(64))]
#[derive(Clone, Copy)]
struct Command([u8; 8]);
const fn commands() -> [Command; STEPS as usize] {
    let mut list = [Command([0; 8]); STEPS as usize];
    let mut i = 0;
    while i < list.len() {
        let [hi, lo] = ((((i + 1) * 2047 + 10) / 20) as u16).to_be_bytes();
        list[i] = Command([3, 0, 0x39, 0xc0, 0x51, hi, lo, 0xff]);
        i += 1;
    }
    list
}
static COMMANDS: [Command; STEPS as usize] = commands();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    Range,
    Offline,
    Busy,
    Controller,
    Timeout,
}

trait Port {
    fn read(&self, reg: usize) -> u32;
    fn write(&mut self, reg: usize, value: u32);
    fn us(&self) -> u64;
}

fn transmit(io: &mut impl Port, address: u32) -> Result<(), Fault> {
    let ctrl = io.read(CTRL);
    if ctrl == u32::MAX || ctrl & 0xf1 != 0xf1 {
        return Err(Fault::Offline);
    }
    let dma = io.read(DMA);
    if io.read(STATUS) & 7 != 0 || io.read(TPG) & 7 != 0 || dma >> 31 != 0 {
        return Err(Fault::Busy);
    }
    let irq = io.read(IRQ);
    if irq & ERROR != 0 {
        return Err(Fault::Controller);
    }
    let ack = (irq & !W1C) | DONE;
    io.write(IRQ, ack);
    if io.read(IRQ) & DONE != 0 {
        return Err(Fault::Busy);
    }
    let trig = io.read(TRIG);
    let base = io.read(BASE);
    let len = io.read(LEN);
    io.write(TRIG, (trig & !7) | 4);
    io.write(CTRL, ctrl | 4);
    io.write(BASE, address);
    io.write(LEN, 8);
    io.write(DMA, (dma | 1 << 28) & !(1 << 26));
    io.write(START, 1);
    let start = io.us();
    let result = loop {
        let status = io.read(IRQ);
        if status & ERROR != 0 {
            break Err(Fault::Controller);
        }
        if status & DONE != 0 && io.read(STATUS) & 2 == 0 {
            break Ok(());
        }
        if io.us().wrapping_sub(start) >= 50_000 {
            break Err(Fault::Timeout);
        }
        core::hint::spin_loop();
    };
    // Never redirect a pending transfer. The caller latches any fault.
    if io.read(STATUS) & 2 == 0 {
        io.write(IRQ, ack);
        io.write(DMA, dma);
        io.write(BASE, base);
        io.write(LEN, len);
        io.write(CTRL, ctrl);
        io.write(TRIG, trig);
    }
    result
}

#[cfg(not(test))]
pub fn set(step: u8) -> Result<(), Fault> {
    struct Dsi;
    impl Port for Dsi {
        fn us(&self) -> u64 {
            crate::arch::aarch64::timer::current_us()
        }
        fn read(&self, reg: usize) -> u32 {
            unsafe { core::ptr::read_volatile((0x05e94000 + reg) as *const u32) }
        }
        fn write(&mut self, reg: usize, value: u32) {
            unsafe {
                core::ptr::write_volatile((0x05e94000 + reg) as *mut u32, value);
                core::arch::asm!("dsb sy");
            }
        }
    }
    static OFF: Command = Command([3, 0, 0x39, 0xc0, 0x51, 0, 0, 0xff]);
    let packet = if step == 0 {
        &OFF
    } else {
        COMMANDS
            .get(step.wrapping_sub(1) as usize)
            .ok_or(Fault::Range)?
    };
    let address = u32::try_from(packet.0.as_ptr() as usize).map_err(|_| Fault::Range)?;
    unsafe {
        core::arch::asm!("dc cvac, {0}", "dsb sy", in(reg) u64::from(address));
    }
    transmit(&mut Dsi, address)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;
    struct Fake {
        regs: [u32; 100],
        delay: Cell<u64>,
        stuck: bool,
    }
    impl Port for Fake {
        fn us(&self) -> u64 {
            self.delay.set(self.delay.get() + 1000);
            self.delay.get()
        }
        fn read(&self, r: usize) -> u32 {
            self.regs[r / 4]
        }
        fn write(&mut self, r: usize, v: u32) {
            if r == IRQ {
                self.regs[r / 4] &= !(v & W1C);
            } else if r == START {
                assert_eq!(self.read(IRQ) & DONE, 0);
                assert_eq!(self.read(LEN), 8);
                assert_eq!(self.read(BASE), 0x70100000);
                assert_eq!(self.read(TRIG) & 7, 4);
                assert_eq!(self.read(DMA), 1 << 28);
                assert_ne!(self.read(CTRL) & 4, 0);
                if self.stuck {
                    self.regs[STATUS / 4] = 2
                } else {
                    self.regs[IRQ / 4] |= DONE
                }
            } else {
                self.regs[r / 4] = v;
            }
        }
    }
    #[test]
    fn bounded_brightness_and_msb_first() {
        assert_eq!(COMMANDS[2].0, [3, 0, 57, 192, 81, 1, 51, 255]);
        for (i, c) in COMMANDS.iter().enumerate() {
            let dbv = u16::from_be_bytes([c.0[5], c.0[6]]);
            assert_eq!(dbv, ((i + 1) * 2047 + 10) as u16 / 20);
            assert!((102..=1638).contains(&dbv));
        }
    }
    #[test]
    fn stale_done_is_cleared_restore_idle_only() {
        let mut f = Fake {
            regs: [0; 100],
            delay: Cell::new(0),
            stuck: false,
        };
        let pa = 0x70100000;
        assert_eq!(transmit(&mut f, pa), Err(Fault::Offline));
        f.regs[CTRL / 4] = 0xf3;
        f.regs[IRQ / 4] = 0x10003;
        f.regs[DMA / 4] = 1 << 26;
        let mut expected = f.regs;
        expected[IRQ / 4] &= !DONE;
        assert_eq!(transmit(&mut f, pa), Ok(()));
        assert_eq!(f.regs, expected);
        f.stuck = true;
        assert_eq!(transmit(&mut f, pa), Err(Fault::Timeout));
        assert_eq!(f.read(BASE), pa);
        assert_eq!(transmit(&mut f, pa), Err(Fault::Busy));
    }
}
