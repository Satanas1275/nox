//! Topaz GPIO vibrator. sm6225-xiaomi-common.dtsi: PM6125 GPIO8, active high.
//! SPMI arbiter v5 EE0 only. No regulator, IRQ or charger programming.
trait Bus {
    fn read(&self, reg: u8) -> Option<u8>;
    fn write(&self, reg: u8, value: u8) -> bool;
}
fn configure(b: &impl Bus) -> bool {
    // LV/MV GPIO only. Set normal source low before enabling output.
    if b.read(4) != Some(0x10) || !matches!(b.read(5), Some(0x10..=0x15)) {
        return false;
    }
    for (reg, value) in [(0x44, 0), (0x41, 0), (0x42, 0), (0x40, 1), (0x46, 0x80)] {
        if !b.write(reg, value) || b.read(reg) != Some(value) {
            return false;
        }
    }
    true
}
fn pulse(b: &impl Bus, wait: impl FnOnce()) -> bool {
    let on = b.write(0x44, 0x80);
    if on {
        wait();
    }
    // Always attempt low even if the enable command timed out.
    for _ in 0..3 {
        if b.write(0x44, 0) && b.read(0x44) == Some(0) {
            return on;
        }
    }
    b.write(0x46, 0);
    false
}
#[cfg(not(test))]
mod hw {
    use super::*;
    use crate::arch::aarch64::{
        registers::mmio::{read32, write32},
        timer,
    };
    pub struct Motor {
        apid: u64,
        last: u64,
    }
    impl Motor {
        pub fn probe() -> Option<Self> {
            // sm6225.dtsi core, cnfg. PPID SID0 + GPIO base c000 + 7*100.
            let core = 0x01c40000;
            if !(0x50000000..0x70000000).contains(&read32(core)) {
                return None;
            }
            let n = u64::from(read32(core + 4) & 0x7ff);
            if !(1..=512).contains(&n) {
                return None;
            }
            let apid = (0..n).rev().find(|i| {
                (read32(core + 0x900 + i * 4) >> 8) & 0xfff == 0xc7
                    && read32(0x01c0a700 + i * 4) & 7 == 0
            })?;
            let m = Self { apid, last: 0 };
            configure(&m).then_some(m)
        }
        fn transfer(&self, reg: u8, value: Option<u8>) -> Option<u8> {
            let (base, op) = if let Some(v) = value {
                let base = 0x01e00000 + 0x10000 * self.apid;
                write32(base + 0x10, v.into());
                (base, 0)
            } else {
                (0x03e00000 + 0x80 * self.apid, 1 << 27)
            };
            unsafe { core::arch::asm!("dsb sy") };
            write32(base, op | (u32::from(reg) << 4));
            unsafe { core::arch::asm!("dsb sy") };
            let t = timer::current_us();
            while timer::current_us().wrapping_sub(t) < 250 {
                let s = read32(base + 8);
                if s & 1 != 0 {
                    if s & 14 != 0 {
                        return None;
                    }
                    return Some(if value.is_some() {
                        0
                    } else {
                        read32(base + 0x18) as u8
                    });
                }
            }
            None
        }
        pub fn click(&mut self, ms: u64, strong: bool) -> bool {
            if ms.saturating_sub(self.last) < 95 {
                return true;
            }
            self.last = ms;
            // Keep the off command independent of the compositor and touch bus.
            pulse(self, || {
                let start = timer::current_us();
                while timer::current_us().wrapping_sub(start) < if strong { 14000 } else { 8000 } {
                    core::hint::spin_loop();
                }
            })
        }
    }
    impl Bus for Motor {
        fn read(&self, r: u8) -> Option<u8> {
            self.transfer(r, None)
        }
        fn write(&self, r: u8, v: u8) -> bool {
            self.transfer(r, Some(v)).is_some()
        }
    }
}
#[cfg(not(test))]
pub use hw::Motor;
#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    struct Fake(RefCell<Vec<(u8, u8)>>, u8, bool);
    impl Bus for Fake {
        fn read(&self, r: u8) -> Option<u8> {
            match r {
                4 => Some(16),
                5 => Some(self.1),
                _ => self.0.borrow().iter().rev().find(|e| e.0 == r).map(|e| e.1),
            }
        }
        fn write(&self, r: u8, v: u8) -> bool {
            self.0.borrow_mut().push((r, v));
            self.2
        }
    }
    #[test]
    fn gate_and_cutoff() {
        let mut b = Fake(Default::default(), 0, true);
        assert!(!configure(&b));
        assert!(b.0.borrow().is_empty());
        b.1 = 0x11;
        assert!(configure(&b));
        assert!(pulse(&b, || assert_eq!(b.read(0x44), Some(128))));
        assert_eq!(b.read(0x44), Some(0));
        b.2 = false;
        assert!(!pulse(&b, || panic!()));
        assert_eq!(b.read(0x46), Some(0));
    }
}
