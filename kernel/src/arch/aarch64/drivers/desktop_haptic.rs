//! Topaz GPIO vibrator. sm6225-xiaomi-common.dtsi: PM6125 GPIO8, active high.
//! SPMI arbiter v5 EE0 only. No regulator, IRQ or charger programming.
trait Bus {
    fn read(&self, reg: u8) -> Option<u8>;
    fn write(&self, reg: u8, value: u8) -> bool;
}
pub type Report = (&'static str, u32);
#[derive(Clone, Copy)]
enum Pin {
    Legacy,
    Modern,
}
impl Pin {
    fn level(self, high: bool) -> (u8, u8, u8) {
        match self {
            Self::Modern => (0x44, if high { 128 } else { 0 }, 0x8f),
            Self::Legacy => (0x40, 0x10 | high as u8, 0x7f),
        }
    }
}
fn check(b: &impl Bus, (reg, value, mask): (u8, u8, u8)) -> Result<(), Report> {
    if !b.write(reg, value) {
        return Err(("Ecriture GPIO", reg.into()));
    }
    let got = b.read(reg).ok_or(("Lecture GPIO", reg as u32))?;
    if got & mask != value {
        return Err(("GPIO reg / lu", u32::from(reg) << 8 | u32::from(got)));
    }
    Ok(())
}
fn configure(b: &impl Bus) -> Result<Pin, Report> {
    let kind = b.read(4).ok_or(("Lecture GPIO", 4))?;
    if kind != 16 {
        return Err(("Type GPIO", kind.into()));
    }
    let pin = match b.read(5).ok_or(("Lecture GPIO", 5))? {
        0x10..=0x15 => Pin::Modern,
        1 | 5 | 9 | 13 => Pin::Legacy,
        v => return Err(("Sous-type GPIO", v.into())),
    };
    let strength = (b.read(0x45).ok_or(("Lecture GPIO", 0x45))? & 3).max(1);
    // Establish the inactive level before enabling normal push-pull output.
    check(b, pin.level(false))?;
    for op in [
        (0x41, 0, 7),
        (0x42, 0, 7),
        (0x45, strength, 0x33),
        (0x43, 0, 0x8f),
    ] {
        check(b, op)?;
    }
    if matches!(pin, Pin::Modern) {
        check(b, (0x40, 1, 3))?;
    }
    check(b, (0x46, 128, 128))?;
    Ok(pin)
}
fn pulse(b: &impl Bus, pin: Pin, wait: impl FnOnce()) -> Result<(), Report> {
    let on = check(b, pin.level(true));
    if on.is_ok() {
        wait();
    }
    for _ in 0..3 {
        if check(b, pin.level(false)).is_ok() {
            return on;
        }
    }
    let disabled = check(b, (0x46, 0, 128)).is_ok();
    Err(("Arret GPIO", disabled as u32))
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
        last: Option<u64>,
        pin: Pin,
    }
    // Read-only observation of PM6125 PON and GPIO5 (Topaz volume up).
    pub struct Keys {
        pon: Option<u64>,
        up: Option<u64>,
        last: u8,
        raw: u8,
        since: u64,
    }
    impl Keys {
        fn observer(ppid: u32) -> Option<u64> {
            let core = 0x01c40000;
            if !(0x50000000..0x70000000).contains(&read32(core)) {
                return None;
            }
            let n = u64::from(read32(core + 4) & 0x7ff);
            if !(1..=512).contains(&n) {
                return None;
            }
            // Match Linux arbiter v5 selection. Write ownership only affects
            // preference here. The observer port has no PMIC write operation.
            let mut selected = None;
            for i in 0..n {
                if (read32(core + 0x900 + i * 4) >> 8) & 0xfff == ppid
                    && (selected.is_none() || read32(0x01c0a700 + i * 4) & 7 == 0)
                {
                    selected = Some(i);
                }
            }
            selected
        }
        pub fn new() -> Self {
            Self {
                pon: Self::observer(8),
                up: Self::observer(0xc4).filter(|m| observe(*m, 4) == Some(16)),
                last: 7,
                raw: 7,
                since: 0,
            }
        }
        pub fn poll(&mut self, ms: u64) -> u8 {
            let pon = self
                .pon
                .as_ref()
                .and_then(|b| observe(*b, 0x10))
                .unwrap_or(self.raw)
                & 3;
            let up = self
                .up
                .as_ref()
                .and_then(|b| observe(*b, 0x10))
                .map_or(self.raw & 4, |v| (!v & 1) << 2);
            let bits = pon | up;
            if bits != self.raw {
                self.raw = bits;
                self.since = ms;
            }
            if ms.saturating_sub(self.since) < 15 {
                return 0;
            }
            let pressed = bits & !self.last;
            self.last = bits;
            pressed
        }
    }
    impl Motor {
        pub fn probe() -> Result<Self, Report> {
            // sm6225.dtsi core, cnfg. PPID SID0 + GPIO base c000 + 7*100.
            let core = 0x01c40000;
            let version = read32(core);
            if !(0x50000000..0x70000000).contains(&version) {
                return Err(("Version SPMI", version));
            }
            let n = u64::from(read32(core + 4) & 0x7ff);
            if !(1..=512).contains(&n) {
                return Err(("Taille APID", n as u32));
            }
            let mut error = ("GPIO8 absent", 0xc7);
            let apid = (0..n)
                .rev()
                .find(|i| {
                    if (read32(core + 0x900 + i * 4) >> 8) & 0xfff != 0xc7 {
                        return false;
                    }
                    let ee = read32(0x01c0a700 + i * 4) & 7;
                    error = ("Acces GPIO EE", ee);
                    ee == 0
                })
                .ok_or(error)?;
            let mut m = Self {
                apid,
                last: None,
                pin: Pin::Modern,
            };
            m.pin = configure(&m)?;
            Ok(m)
        }
    }
    fn observe(apid: u64, reg: u8) -> Option<u8> {
        command(0x03e00000 + 0x80 * apid, 1 << 27, reg)
    }
    fn command(base: u64, op: u32, reg: u8) -> Option<u8> {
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
                return Some(if op == 0 {
                    0
                } else {
                    read32(base + 0x18) as u8
                });
            }
        }
        None
    }
    impl Motor {
        pub fn click(&mut self, ms: u64, strong: bool, test: bool) -> Result<Option<u32>, Report> {
            if self.last.is_some_and(|t| ms.saturating_sub(t) < 95) {
                return Ok(None);
            }
            let duration = if test {
                110u32
            } else if strong {
                65
            } else {
                40
            };
            self.last = Some(ms + u64::from(duration));
            pulse(self, self.pin, || {
                let start = timer::current_us();
                while timer::current_us().wrapping_sub(start) < u64::from(duration) * 1000 {
                    core::hint::spin_loop();
                }
            })?;
            Ok(Some(duration))
        }
    }
    impl Bus for Motor {
        fn read(&self, r: u8) -> Option<u8> {
            observe(self.apid, r)
        }
        fn write(&self, r: u8, v: u8) -> bool {
            let base = 0x01e00000 + 0x10000 * self.apid;
            write32(base + 0x10, v.into());
            command(base, 0, r).is_some()
        }
    }
}
#[cfg(not(test))]
pub use hw::{Keys, Motor};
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
                _ => self
                    .0
                    .borrow()
                    .iter()
                    .rev()
                    .find(|e| e.0 == r)
                    .map(|e| e.1)
                    .or((r == 0x45).then_some(0)),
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
        assert!(configure(&b).is_err());
        assert!(b.0.borrow().is_empty());
        for (sub, reg, high, low) in [(0x11, 0x44, 128, 0), (9, 0x40, 17, 16)] {
            b.1 = sub;
            let pin = configure(&b).ok().unwrap();
            assert_eq!(b.read(0x45), Some(1));
            assert!(pulse(&b, pin, || assert_eq!(b.read(reg), Some(high))).is_ok());
            assert_eq!(b.read(reg), Some(low));
            b.2 = false;
            assert!(pulse(&b, pin, || panic!()).is_err());
            assert_eq!(b.read(0x46), Some(0));
            b.2 = true;
        }
    }
}
