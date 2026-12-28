//! Topaz CCI peripheral layer. Caller owns camera rails, reset, MCLK and
//! the exclusive bus lease. Addresses are seven-bit on both controllers.
#[derive(Debug, PartialEq)]
pub enum Error {
    Bus,
    Identity,
    Busy,
    Fault,
    Cutoff,
}
pub trait Cci {
    fn read(&mut self, bus: u8, addr: u8, reg: &[u8], out: &mut [u8]) -> Result<(), Error>;
    fn write(&mut self, bus: u8, addr: u8, data: &[u8]) -> Result<(), Error>;
}
#[derive(Clone, Copy)]
pub enum Camera {
    Main,
    Front,
    Wide,
}
impl Camera {
    pub fn identify(self, io: &mut impl Cci) -> Result<u16, Error> {
        let mut id = [0; 2];
        let expected = match self {
            Self::Main | Self::Front => {
                let front = matches!(self, Self::Front);
                io.read(front as u8, 0x10, &[0, 0], &mut id)?;
                if front { 0x30c6 } else { 0x38e1 }
            }
            Self::Wide => {
                io.write(1, 0x36, &[0xfd, 0])?;
                io.read(1, 0x36, &[0], &mut id[..1])?;
                io.read(1, 0x36, &[1], &mut id[1..])?;
                0x5608
            }
        };
        if u16::from_be_bytes(id) != expected {
            return Err(Error::Identity);
        }
        Ok(expected)
    }
}

// KTD2691, torch only. Wait for 100 ms using the platform timer.
// Always attempt standby on an ambiguous enable, even on a bus error.
pub fn torch_test(io: &mut impl Cci, wait_100ms: impl FnOnce()) -> Result<(), Error> {
    let mut reg = [0];
    io.read(1, 0x64, &[6], &mut reg)?;
    if reg[0] & 0x38 != 8 {
        return Err(Error::Identity);
    }
    io.read(1, 0x64, &[1], &mut reg)?;
    if reg[0] != 0 {
        return Err(Error::Busy);
    }
    io.read(1, 0x64, &[5], &mut reg)?;
    if reg[0] != 0 {
        return Err(Error::Fault);
    }
    const CODE: u8 = ((30000 * 127 + 188000) / 376000) as u8;
    io.write(1, 0x64, &[4, CODE])?;
    let result = io.write(1, 0x64, &[1, 2]);
    if result.is_ok() {
        wait_100ms()
    }
    if io.write(1, 0x64, &[1, 0]).is_err()
        || io.read(1, 0x64, &[1], &mut reg).is_err()
        || reg[0] != 0
    {
        return Err(Error::Cutoff);
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)]
    struct Mock {
        writes: Vec<[u8; 2]>,
        fail: Option<[u8; 2]>,
        id: u8,
    }
    impl Cci for Mock {
        fn read(&mut self, bus: u8, addr: u8, reg: &[u8], out: &mut [u8]) -> Result<(), Error> {
            out.copy_from_slice(match (bus, addr, reg) {
                (0, 16, [0, 0]) => &[0x38, 0xe1],
                (1, 16, [0, 0]) => &[0x30, 0xc6],
                (1, 54, [0]) => &[0x56],
                (1, 54, [1]) => &[8],
                (1, 100, [6]) => core::slice::from_ref(&self.id),
                (1, 100, [1] | [5]) => &[0],
                _ => return Err(Error::Bus),
            });
            Ok(())
        }
        fn write(&mut self, bus: u8, addr: u8, b: &[u8]) -> Result<(), Error> {
            assert_eq!(bus, 1);
            assert!(matches!(addr, 54 | 100));
            let v = b.try_into().unwrap();
            self.writes.push(v);
            if Some(v) == self.fail {
                Err(Error::Bus)
            } else {
                Ok(())
            }
        }
    }
    #[test]
    fn cameras() {
        let mut m = Mock::default();
        for c in [Camera::Main, Camera::Front, Camera::Wide] {
            c.identify(&mut m).unwrap();
        }
        assert_eq!(m.writes, [[253, 0]])
    }
    #[test]
    fn torch() {
        let mut m = Mock::default();
        assert_eq!(torch_test(&mut m, || panic!()), Err(Error::Identity));
        assert!(m.writes.is_empty());
        m.id = 8;
        torch_test(&mut m, || {}).unwrap();
        assert_eq!(m.writes, [[4, 10], [1, 2], [1, 0]]);
        m.fail = Some([1, 2]);
        assert_eq!(torch_test(&mut m, || panic!()), Err(Error::Bus));
        assert_eq!(m.writes.last(), Some(&[1, 0]));
        m.fail = Some([1, 0]);
        assert_eq!(torch_test(&mut m, || {}), Err(Error::Cutoff))
    }
}
