#![allow(dead_code)]
#[path = "../kernel/src/arch/aarch64/drivers/adreno_firmware.rs"]
mod adreno_firmware;
#[path = "../kernel/src/arch/aarch64/drivers/adreno_hw_plan.rs"]
mod adreno_hw_plan;
#[path = "../kernel/src/arch/aarch64/drivers/adreno_pm4.rs"]
mod adreno_pm4;
#[path = "../kernel/src/arch/aarch64/drivers/adreno_submit.rs"]
mod adreno_submit;
#[path = "../kernel/src/arch/aarch64/drivers/adreno_vm.rs"]
mod adreno_vm;
use adreno_hw_plan::*;
use adreno_submit::*;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
const BASE: u64 = 0x700cc000;

#[derive(Default)]
struct Model {
    gpu: RefCell<BTreeMap<u32, u32>>,
    sm: RefCell<BTreeMap<u64, u64>>,
    writes: RefCell<Vec<(u32, u32)>>,
    shadow: Cell<u32>,
    drop: Cell<usize>,
    skip_sm: Cell<u64>,
    delay: Cell<usize>,
    mode: u32,
}
impl Model {
    fn new(mode: u32) -> Self {
        Self {
            mode,
            sm: RefCell::new(BTreeMap::from([
                (0, 0x200406),
                (0x8000, 7),
                (0x8020, (1 << 48) | BASE),
                (0x8058, 0x400),
                (0x1000, 0x1f300),
                (0x1800, 1),
                (0xc00, 0x2e60ff),
            ])),
            ..Self::default()
        }
    }
    fn run(&self) -> Result<u32, Error> {
        run(self, BASE, |_| {})
    }
}
impl Device for Model {
    fn gpu(&self, r: u32) -> u32 {
        if r == 0x8c2 {
            assert!(self.writes.borrow().iter().any(|&(reg, _)| reg == 0x8c1));
            if self.mode == 8 && self.delay.get() < 3 {
                return 0;
            }
            if matches!(self.mode, 9..=12) {
                return 0;
            }
        }
        if r == 0x8c1 && self.mode == 10 {
            return 0;
        }
        if r == 0x8c1 && self.mode == 11 && self.delay.get() == 1 {
            return 0;
        }
        if r == 0x201 && self.mode == 12 && self.delay.get() == 2 {
            return 2;
        }
        *self.gpu.borrow().get(&r).unwrap_or(&0)
    }
    fn smmu(&self, r: u64) -> u64 {
        *self.sm.borrow().get(&r).unwrap_or(&0)
    }
    fn set_gpu(&self, r: u32, v: u32) {
        let mut writes = self.writes.borrow_mut();
        writes.push((r, v));
        if self.drop.get() == writes.len() {
            self.gpu.borrow_mut().insert(r, v ^ 1);
            return;
        }
        if r == CP_SQE_CNTL {
            assert_eq!(self.smmu(0x800), 0x80010000);
            assert_eq!(self.gpu(CP_RB_WPTR), 0);
            assert_eq!(self.gpu(CP_RB_RPTR_ADDR), 0x40020000);
            assert_eq!(self.gpu(CP_SQE_INSTR_BASE), 0x40030000);
            if self.mode == 5 {
                self.sm.borrow_mut().insert(0x8058, 0x406);
            }
        }
        if r == CP_RB_WPTR {
            assert_eq!(self.gpu(CP_SQE_CNTL), 1);
            assert_eq!(v, if self.shadow.get() == 12 { FINAL } else { 12 });
            let mut g = self.gpu.borrow_mut();
            if self.mode != 2 {
                g.insert(CP_RB_RPTR, v);
            }
            if self.mode != 1 {
                self.shadow.set(v);
            }
            match self.mode {
                3 => {
                    g.insert(0x201, 1 << 23);
                }
                4 => self.shadow.set(13),
                6 => {
                    self.sm.borrow_mut().insert(0x800, 0);
                }
                7 => {
                    g.insert(0x210, 4);
                }
                _ => {}
            }
        }
        self.gpu.borrow_mut().insert(r, v);
    }
    fn set_smmu(&self, r: u64, v: u32) {
        assert!(r == 0xc00 || r == 0x800);
        if r != self.skip_sm.get() {
            self.sm.borrow_mut().insert(r, v as u64);
        }
    }
    fn shadow(&self) -> u32 {
        self.shadow.get()
    }
    fn delay(&self) {
        self.delay.set(self.delay.get() + 1);
    }
}

#[test]
fn submit_packet() {
    let mut m = vec![0; adreno_vm::BYTES / 8];
    adreno_vm::prepare(BASE, &mut m).unwrap();
    assert!(stage(&mut m));
    let words: Vec<_> = m[2048..2054]
        .iter()
        .flat_map(|&v| [v as u32, (v >> 32) as u32])
        .collect();
    for (i, op, count) in [(0, 0x48, 8), (9, 0x62, 2)] {
        let h = words[i];
        assert_eq!((h >> 16) & 127, op);
        assert_eq!(h & 0x7fff, count);
        assert_eq!((h & 65535).count_ones() % 2, 1);
        assert_eq!(((h >> 16) & 255).count_ones() % 2, 1);
    }
    assert_eq!(&words[1..9], &[47, 3, 1 << 29, 0, 0, 0, 0, 0]);
    assert_eq!(&words[10..], &[0x40020000, 0]);
    assert!(m[2210..6144].iter().all(|&v| v == 0));
    m[1536] = 12;
    assert!(!stage(&mut m));
}

#[test]
fn submit_good_and_errors() {
    let model = Model::new(0);
    assert_eq!(model.run(), Ok(1));
    assert_eq!(model.writes.borrow().len(), 22);
    assert_eq!(&model.writes.borrow()[20..], &[(0x808, 1), (0x807, 12)]);
    for mode in [1, 2, 7] {
        let m = Model::new(mode);
        assert_eq!(m.run(), Err(Error::Timeout));
        assert_eq!(m.delay.get(), 10001);
        assert_eq!(m.writes.borrow().len(), 22);
    }
    assert_eq!(Model::new(3).run(), Err(Error::Interrupt(1 << 23)));
    assert_eq!(Model::new(4).run(), Err(Error::UnexpectedShadow(13)));
    let m = Model::new(5);
    assert_eq!(m.run(), Err(Error::Context));
    assert_eq!(m.writes.borrow().len(), 21);
    assert_eq!(Model::new(6).run(), Err(Error::Route));
}

#[test]
fn submit_gates() {
    for step in 1..=21 {
        let m = Model::new(0);
        m.drop.set(step);
        if matches!(step, 9 | 10) {
            assert!(matches!(m.run(), Err(Error::Thresholds(_))));
            assert_eq!(m.writes.borrow().len(), 10);
        } else {
            assert!(matches!(m.run(), Err(Error::Register(..))));
            assert_eq!(m.writes.borrow().len(), step);
        }
    }
    for bad in [0x800, 0xc00] {
        let m = Model::new(0);
        m.skip_sm.set(bad);
        assert_eq!(m.run(), Err(Error::Route));
        assert_eq!(m.writes.borrow().len(), 20);
    }
    for offset in [
        0, 0x48, 0x800, 0x804, 0x808, 0x80c, 0x1000, 0x1800, 0x8000, 0x8020, 0x8058,
    ] {
        let m = Model::new(0);
        m.sm.borrow_mut().insert(offset, u64::MAX);
        assert_eq!(m.run(), Err(Error::Context));
        assert!(m.writes.borrow().is_empty());
    }
}

#[test]
fn submit_pair_order_and_late_readback() {
    let m = Model::new(8);
    assert_eq!(m.run(), Ok(1));
    let writes = m.writes.borrow();
    assert_eq!(
        &writes[..10],
        &[
            (0x3c45, 0),
            (0x16, 0),
            (0x842, 1),
            (0x3c03, 0x71620),
            (0x3c04, 0x71620),
            (0x3c05, 0x71620),
            (0x3c06, 0x71620),
            (0x11, 3),
            (0x8c2, 0x800060),
            (0x8c1, 0x40201b16)
        ]
    );
    assert_eq!(m.delay.get(), 4);
}

#[test]
fn submit_zero_policy() {
    let strict = Model::new(9);
    assert_eq!(strict.run(), Err(Error::Thresholds([0, 0x40201b16])));
    assert_eq!(strict.delay.get(), 20);
    assert_eq!(strict.writes.borrow().len(), 10);
    assert_eq!(strict.smmu(0x800), 0);
    let fallback = Model::new(9);
    assert_eq!(run_profile(&fallback, BASE, true, |_| {}), Ok(1));
    for mode in [10, 11, 12] {
        let m = Model::new(mode);
        assert!(run_profile(&m, BASE, true, |_| {}).is_err());
        assert_eq!(m.writes.borrow().len(), 10);
        assert_eq!(m.smmu(0x800), 0);
    }
    let corrupt = Model::new(9);
    corrupt.drop.set(10);
    assert!(matches!(
        run_profile(&corrupt, BASE, true, |_| {}),
        Err(Error::Thresholds(_))
    ));
}

#[test]
fn submit_topaz_fetch_fault() {
    assert_eq!(
        syndrome(0x406, 0x20043),
        ("FETCH", 3, false, true, true, false)
    );
    assert_eq!(
        syndrome(0x408, 0x412),
        ("WRITE", 2, true, false, false, true)
    );
    assert_eq!(syndrome(0x402, 1), ("READ", 1, false, true, false, false));
    assert!(!adreno_vm::fsr_clean(0x406));
}

#[test]
fn submit_only_sqe_executable() {
    use adreno_vm::*;
    let base = 0x700c9000;
    let mut m = vec![0; BYTES / 8];
    prepare(base, &mut m).unwrap();
    let mut fw = vec![0x55; 32504];
    fw[4..8].copy_from_slice(&0x206u32.to_le_bytes());
    assert!(stage_sqe(base, &mut m, &mut vec![0; BYTES], &fw));
    for (slot, bit) in [
        (1, 12),
        (512, 12),
        (1072, 10),
        (1079, 7),
        (1040, 54),
        (1056, 53),
        (1080, 0),
    ] {
        let mut bad = m.clone();
        bad[slot] ^= 1 << bit;
        let before = bad.clone();
        assert!(!enable_fetch(base, &mut bad));
        assert_eq!(bad, before);
    }
    let mut expected = m.clone();
    for i in 0..8 {
        expected[1072 + i] = 0x700d9fc3 + 4096 * i as u64;
    }
    assert!(enable_fetch(base, &mut m));
    assert_eq!(m, expected);
    assert!(!enable_fetch(base, &mut m));
}

// Interpret the actual staged PM4 as a sequence of bounded writes.
fn emulate_tile() -> [u32; 1024] {
    let mut m = vec![0; adreno_vm::BYTES / 8];
    adreno_vm::prepare(BASE, &mut m).unwrap();
    assert!(stage(&mut m));
    let words: Vec<_> = m[2048..6144]
        .iter()
        .flat_map(|&v| [v as u32, (v >> 32) as u32])
        .collect();
    let mut page = [0; 1024];
    let mut pos = 12;
    for row in 0..17 {
        let n = if row == 16 { 1 } else { 16 };
        assert_eq!(words[pos], if n == 1 { 0x703d8003 } else { 0x703d8012 });
        assert_eq!(words[pos + 2], 0);
        let offset = if row == 16 { 1023 } else { 64 + 16 * row };
        assert_eq!(words[pos + 1], 0x40020000 + 4 * offset as u32);
        page[offset..offset + n].copy_from_slice(&words[pos + 3..pos + 3 + n]);
        pos += 3 + n;
    }
    assert_eq!(&words[pos..pos + 3], &[0x70620002, 0x40020000, 0]);
    assert_eq!(pos + 3, 323);
    assert_eq!(FINAL, 323);
    assert!(words[pos + 3..].iter().all(|&v| v == 0));
    assert_eq!(page[1023], 0x4e4f5802);
    page[0] = FINAL;
    page
}

#[test]
fn submit_tile_complete_and_corrupted() {
    let result = emulate_tile();
    for bad in [
        None,
        Some(0),
        Some(1),
        Some(63),
        Some(64),
        Some(319),
        Some(320),
        Some(1022),
        Some(1023),
    ] {
        let d = Model::new(0);
        d.run().unwrap();
        let mut pixels = [0; 256];
        let r = transfer(
            &d,
            BASE,
            |page| {
                if d.shadow.get() == 12 {
                    page[0] = 12;
                } else {
                    *page = result;
                    if let Some(i) = bad {
                        page[i] ^= 1;
                    }
                }
            },
            &mut pixels,
        );
        assert_eq!(d.writes.borrow()[22], (CP_RB_WPTR, 323));
        if let Some(i) = bad {
            assert_eq!(r, Err(Error::ResultWord(i, result[i] ^ 1)));
            assert_eq!(pixels, [0; 256]);
        } else {
            assert_eq!(r, Ok(1));
            assert_eq!(pixels, result[64..320]);
            assert_eq!(pixels[0], 0xffffffff);
            assert_eq!(pixels[17], 0xff40e0b0);
            assert_eq!(pixels[18], 0xff182034);
        }
    }
}

#[test]
fn submit_tile_refuses_dirty_page_or_fault() {
    for fault in [true, false] {
        let d = Model::new(0);
        d.run().unwrap();
        let mut pixels = [0; 256];
        let r = transfer(
            &d,
            BASE,
            |page| {
                page[0] = 12;
                if fault {
                    d.sm.borrow_mut().insert(0x8058, 0x406);
                } else {
                    page[64] = 1;
                }
            },
            &mut pixels,
        );
        assert!(r.is_err());
        assert_eq!(d.writes.borrow().len(), 22);
        assert_eq!(pixels, [0; 256]);
    }
}
