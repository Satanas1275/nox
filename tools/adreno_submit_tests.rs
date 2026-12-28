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
#[cfg(feature = "rpm_gpu_pad_probe")]
#[path = "../kernel/src/input/focaltech.rs"]
mod focaltech;
use adreno_hw_plan::*;
use adreno_submit::*;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
const EXTRA_MODES: usize = if cfg!(feature = "rpm_gpu_write_probe") {
    0
} else {
    5
};
const BASE: u64 = 0x700cc000;

#[derive(Default)]
struct Model {
    beats: Cell<Option<(u32, [u32; 4])>>,
    gpu: RefCell<BTreeMap<u32, u32>>,
    sm: RefCell<BTreeMap<u64, u64>>,
    writes: RefCell<Vec<(u32, u32)>>,
    shadow: Cell<u32>,
    drop: Cell<usize>,
    skip_sm: Cell<u64>,
    delay: Cell<usize>,
    mode: u32,
    client_pf: Option<u32>,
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
    fn report_bus(&self, target: u32, delta: [u32; 4]) {
        self.beats.set(Some((target, delta)));
    }
    fn aligned_stats(&self, active: bool) -> (usize, usize, u32) {
        a2d::check_aligned(active, |i| {
            if active && !cfg!(feature = "rpm_gpu_write_probe") && i % 64 < 16 {
                0xff40e0b0
            } else {
                0
            }
        })
    }
    fn gpu(&self, r: u32) -> u32 {
        assert_ne!(r, 0x534, "Topaz RBBM NC is unreadable");
        if r == 0xe19
            && let Some(v) = self.client_pf
        {
            assert_eq!(self.gpu.borrow().get(&r), Some(&0x81));
            return v;
        }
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
        assert_ne!(r, 0x534, "Topaz RBBM NC is unreadable");
        let mut writes = self.writes.borrow_mut();
        writes.push((r, v));
        if self.drop.get() == writes.len() {
            self.gpu
                .borrow_mut()
                .insert(r, v ^ if matches!(r, 0xe0b | 0xe0d) { 4096 } else { 1 });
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
            assert_eq!(
                v,
                match self.shadow.get() {
                    0 => 12,
                    12 => 323,
                    323 if cfg!(feature = "rpm_gpu_zap_probe") && v == 328 => 328,
                    resolve::START if v == resolve::PRIME => resolve::PRIME,
                    resolve::PRIME => resolve::CONTROL,
                    resolve::CONTROL => resolve::FIRST,
                    resolve::FIRST => resolve::COPY,
                    resolve::COPY => resolve::END,
                    1258 => 1322,
                    1322 => 1368,
                    1368 => 1422,
                    1422 => 1743,
                    1743 => 2064,
                    #[cfg(feature = "rpm_gpu_motion_probe")]
                    prev if prev >= 2064 || (prev > 0 && prev % 642 == 0) =>
                        if prev + 642 >= 8192 {
                            642
                        } else {
                            prev + 642
                        },
                    323 => 585,
                    585 if cfg!(feature = "rpm_gpu_write_probe") => 658,
                    585 => 662,
                    658 if cfg!(feature = "rpm_gpu_write_probe") => 665,
                    662 => 697,
                    697 => 737,
                    737 => 809,
                    809 => 849,
                    849 => 892,
                    892 => 1078,
                    _ => panic!(),
                }
            );
            let mut g = self.gpu.borrow_mut();
            if self.mode != 2 {
                g.insert(CP_RB_RPTR, v);
            }
            if self.mode != 1 {
                self.shadow.set(v);
            }
            match self.mode {
                20 if v == 658 => {
                    self.sm.borrow_mut().insert(0x8058, 0x408);
                }
                21 if v == 665 => {
                    self.sm.borrow_mut().insert(0x8058, 0x408);
                }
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

fn stream_end() -> usize {
    if cfg!(feature = "rpm_gpu_resolve_probe") {
        if cfg!(feature = "rpm_gpu_present_probe") {
            2064
        } else if SHIFT != 0 {
            1422
        } else {
            1253
        }
    } else {
        1078
    }
}
fn data_start() -> usize {
    if cfg!(feature = "rpm_gpu_resolve_probe") {
        7168
    } else {
        8192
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
    assert!(
        m[2048 + (stream_end()).div_ceil(2)..2048 + data_start() / 2]
            .iter()
            .all(|&v| v == 0)
    );
    m[1536] = 12;
    assert!(!stage(&mut m));
}

#[test]
fn submit_good_and_errors() {
    let model = Model::new(0);
    assert_eq!(model.run(), Ok(1));
    assert_eq!(model.writes.borrow().len(), 36 + EXTRA_MODES);
    assert_eq!(
        &model.writes.borrow()[34 + EXTRA_MODES..],
        &[(0x808, 1), (0x807, 12)]
    );
    for mode in [1, 2, 7] {
        let m = Model::new(mode);
        assert_eq!(m.run(), Err(Error::Timeout));
        assert_eq!(m.delay.get(), 10001);
        assert_eq!(m.writes.borrow().len(), 36 + EXTRA_MODES);
    }
    assert_eq!(Model::new(3).run(), Err(Error::Interrupt(1 << 23)));
    assert_eq!(Model::new(4).run(), Err(Error::UnexpectedShadow(13)));
    let m = Model::new(5);
    assert_eq!(m.run(), Err(Error::Context));
    assert_eq!(m.writes.borrow().len(), 35 + EXTRA_MODES);
    assert_eq!(Model::new(6).run(), Err(Error::Route));
}

#[test]
fn submit_gates() {
    for step in 1..=35 + EXTRA_MODES {
        let m = Model::new(0);
        // Trap range programming follows Linux without readback.
        if (14..=19).contains(&step) {
            continue;
        }
        m.drop.set(step);
        if matches!(step, 9 | 10) {
            assert!(matches!(m.run(), Err(Error::Thresholds(_))));
            assert_eq!(m.writes.borrow().len(), 10);
        } else {
            assert!(matches!(m.run(), Err(Error::Register(..))));
            assert_eq!(
                m.writes.borrow().len(),
                step + usize::from(matches!(step, 20 | 22))
            );
        }
    }
    for bad in [0x800, 0xc00] {
        let m = Model::new(0);
        m.skip_sm.set(bad);
        assert_eq!(m.run(), Err(Error::Route));
        assert_eq!(m.writes.borrow().len(), 34 + EXTRA_MODES);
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
        (1088, 0),
        (6144, 0),
    ] {
        let mut bad = m.clone();
        bad[slot] ^= 1 << bit;
        let before = bad.clone();
        assert!(!enable_fetch(base, &mut bad));
        assert_eq!(bad, before);
    }
    let mut expected = m.clone();
    #[cfg(feature = "rpm_gpu_present_probe")]
    for j in 0..102 {
        expected[1280 + j] = (0x5c0b1000 + j as u64 * 4096) | (3 << 53) | 0xf43;
    }
    #[cfg(feature = "rpm_gpu_mixer_probe")]
    for j in 0..169 {
        expected[1104 + j] = (0x5c000000 + (1181 + j as u64) * 4096) | (3 << 53) | 0xf43;
    }
    #[cfg(feature="rpm_gpu_desktop_probe")]
    {
        for j in 0..4 {
            expected[514+j] = (0x5c000000 + ((j as u64)<<21)) | (3<<53) | 0xf41;
        }
        expected[518]=base+0xd003;
        for j in 0..484{
            expected[6656+j]=(0x5c800000+j as u64*4096)|(3<<53)|0xf43;
        }
    }
    expected[1088] = (base + 0xc000)
        | (3 << 53)
        | if cfg!(feature = "rpm_gpu_write_probe") {
            0xfc3
        } else {
            0xf43
        };
    for i in 0..8 {
        expected[1072 + i] = 0x700d9fc3 + 4096 * i as u64;
    }
    assert!(enable_fetch(base, &mut m));
    assert_eq!(m, expected);
    assert!(!enable_fetch(base, &mut m));
    #[cfg(feature="rpm_gpu_desktop_probe")]
    {
        assert!(!final_layout(base, &m, true, true));
        assert!(layers::map(&mut m, layers::physical(0)));
        assert!(layers::map_cards(&mut m,[layers::cards_base(0),layers::cards_base(1)]));
        assert!(final_layout(base, &m, true, true));
        for slot in 527..=554 {
            m[slot] ^= 0x1000;
            assert!(!final_layout(base, &m, true, true));
            m[slot] ^= 0x1000;
        }
    }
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
    assert!(words[stream_end()..data_start()].iter().all(|&v| v == 0));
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
        assert_eq!(d.writes.borrow()[36 + EXTRA_MODES], (CP_RB_WPTR, 323));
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
        assert_eq!(d.writes.borrow().len(), 36 + EXTRA_MODES);
        assert_eq!(pixels, [0; 256]);
    }
}

// Decode actual ring bytes independently of the driver's reference pattern.
fn blit_pages() -> [[u32; 1024]; 3] {
    let mut m = vec![0; adreno_vm::BYTES / 8];
    adreno_vm::prepare(BASE, &mut m).unwrap();
    assert!(stage_profile(&mut m, false));
    let words: Vec<_> = m[2048..6144]
        .iter()
        .flat_map(|&v| [v as u32, (v >> 32) as u32])
        .collect();
    let mut page = emulate_tile();
    let mut pages = [[0; 1024]; 3];
    let mut regs = BTreeMap::<u32, u32>::new();
    assert_eq!(words[323] & 0x7fff, 258);
    assert_eq!((words[323] >> 16) & 127, 0x3d);
    assert_eq!(&words[324..326], &[0x40020800, 0]);
    assert!(words[326..582].iter().all(|&x| x == 0xa55ac33c));
    assert_eq!(&words[582..585], &[0x70620002, 0x40020000, 0]);
    let mut i = 585;
    let mut draws = 0;
    let mut aligned = [0u32; 1024];
    let mut samples = 0;
    for (batch, end) in [849, 892, 1078].into_iter().enumerate() {
        while i < end {
            let h = words[i];
            i += 1;
            let (op, n) = match h >> 28 {
                4 => {
                    assert_eq!((h & 255).count_ones() % 2, 1);
                    assert_eq!(((h >> 8) & 0xfffff).count_ones() % 2, 1);
                    ((h >> 8) & 0x3ffff, (h & 127) as usize)
                }
                7 => {
                    assert_eq!((h & 65535).count_ones() % 2, 1);
                    assert_eq!(((h >> 16) & 255).count_ones() % 2, 1);
                    ((h >> 16) & 127, (h & 32767) as usize)
                }
                _ => panic!(),
            };
            let p = &words[i..i + n];
            i += n;
            let stamp = if batch == 0 && i <= 737 {
                match i {
                    ..=662 => 662,
                    663..=697 => 697,
                    _ => 737,
                }
            } else {
                end as u32
            };
            match op {
                0x26 | 0x13 => assert_eq!(n, 0),
                0x65 => assert_eq!(p, [1]),
                0x46 if n == 1 => assert!(matches!(p[0], 0x18 | 0x19 | 0x31 | 0x3f)),
                0x46 if p[0] == 4 => {
                    assert_eq!(page[384], stamp);
                    assert_eq!(p, [4, 0x40020640, 0, stamp]);
                    page[400] = p[3];
                }
                0x46 => {
                    assert_eq!(p, [0x1d, 0x40020600, 0, stamp]);
                    page[384] = p[3];
                }
                0x73 => {
                    assert_eq!(batch, 0);
                    let src = [
                        0x40020100, 0x40040000, 0x40020c00, 0x40020d00, 0x40020800, 0x40020ffc,
                    ][samples];
                    assert_eq!(p, [0, 0x40020700 + samples as u32 * 4, 0, src, 0]);
                    page[448 + samples] = if src == 0x40040000 {
                        aligned[0]
                    } else {
                        page[((src - 0x40020000) / 4) as usize]
                    };
                    samples += 1;
                }
                0x3e => {
                    assert_eq!(batch, 0);
                    assert_eq!(n, 3);
                    let reg = p[0] & 0x3ffff;
                    let (slot, count) = match reg {
                        0x8c17 => (416, 4),
                        0x8405 => (420, 2),
                        0x8c00 => (422, 2),
                        0x8c2c => (424, 4),
                        0x8e07 => (428, 1),
                        0xacc0 => (429, 1),
                        0x80a1 => (430, 1),
                        0x8800 => (431, 1),
                        _ => panic!(),
                    };
                    assert_eq!(
                        p,
                        [
                            reg | ((count as u32) << 18),
                            0x40020000 + slot as u32 * 4,
                            0
                        ]
                    );
                    for j in 0..count {
                        page[slot + j] = regs[&(reg + j as u32)];
                    }
                }
                0x62 => {
                    assert_eq!(p, [0x40020000, 0]);
                    if i <= 737 {
                        assert_eq!(i, [662, 697, 737][draws]);
                        assert_eq!(page[400], i as u32);
                    } else if i == 809 {
                        assert_eq!((batch, samples), (0, 0));
                        assert_eq!(page[448..454], [0; 6]);
                    } else {
                        assert_eq!(i, end);
                    }
                    page[0] = i as u32;
                }
                0x2c => {
                    assert_eq!(regs[&0x8e07], 0x01000000);
                    for reg in [0x80a1, 0x8800] {
                        assert_eq!(regs[&reg], 0xc00000);
                    }
                    if regs[&0x8c18] == 0x40040000 {
                        assert_eq!((batch, draws), (0, 0));
                        assert_eq!(regs[&0x8400], 0xf03080);
                        assert_eq!(regs[&0x8c00], 0xf03080);
                        assert_eq!(p, [3]);
                        assert_eq!(regs[&0x8c19], 0);
                        assert_eq!(regs[&0x8c1a], 4);
                        assert_eq!(regs[&0x8405], 0);
                        assert_eq!(regs[&0x8406], 0xf000f);
                        let c = u32::from_le_bytes(core::array::from_fn(|j| {
                            regs[&(0x8c2c + j as u32)] as u8
                        }));
                        for row in aligned.chunks_exact_mut(64) {
                            row[..16].fill(c);
                        }
                        continue;
                    }
                    draws += 1;
                    assert_eq!(p, [3]);
                    assert_eq!(regs[&0x8e01], 1);
                    assert_eq!(regs[&0x8e04], 0x04100000);
                    for r in [0x8601, 0x8e05, 0xae01, 0xb601, 0xbe05] {
                        assert_eq!(regs[&r], 1);
                    }
                    assert_eq!(regs[&0x8c17], 0x30);
                    let offset = match draws {
                        1 => 768,
                        2 => 832,
                        _ => 512,
                    };
                    assert_eq!(regs[&0x8c18], 0x40020000 + offset as u32 * 4);
                    let ctl = if draws == 2 { 0xf03000 } else { 0xf03080 };
                    assert_eq!(regs[&0x8c01], if draws <= 2 { 0 } else { 0x80041 });
                    if draws == 2 {
                        for (j, v) in [0x500030, 0x20010, 0x40020100, 0, 512]
                            .into_iter()
                            .enumerate()
                        {
                            assert_eq!(regs[&(0xb4c0 + j as u32)], v);
                        }
                        for (j, v) in [0, 3840, 0, 768].into_iter().enumerate() {
                            assert_eq!(regs[&(0x8401 + j as u32)], v);
                        }
                    }
                    assert_eq!(regs[&0x8c19], 0);
                    assert_eq!(regs[&0x8c1a], 1);
                    assert_eq!(regs[&0x8400], ctl);
                    assert_eq!(regs[&0x8c00], ctl);
                    let color = u32::from_le_bytes(core::array::from_fn(|j| {
                        u8::try_from(regs[&(0x8c2c + j as u32)]).unwrap()
                    }));
                    let (lo, hi) = (regs[&0x8405], regs[&0x8406]);
                    for y in lo >> 16..=hi >> 16 {
                        for x in lo & 65535..=hi & 65535 {
                            assert!(x < 16 && y < 16);
                            let idx = (16 * y + x) as usize;
                            if draws <= 2 {
                                assert!(idx < 64);
                            }
                            page[offset + idx] = if draws == 2 { page[64 + idx] } else { color };
                        }
                    }
                }
                0x80a1 | 0x8800 | 0x8601 | 0x8e05 | 0xae01 | 0xb601 | 0xbe05 | 0x9804 | 0xa0f8
                | 0x8e01 | 0x8e04 | 0xb4c0 | 0x8c18 | 0x8e07 | 0x8c00 | 0x8400 | 0xacc0
                | 0x8c17 | 0x8405 | 0x8c2c => {
                    for (j, &v) in p.iter().enumerate() {
                        regs.insert(op + j as u32, v);
                    }
                }
                _ => panic!(),
            }
        }
        assert_eq!(i, end);
        assert_eq!(samples, 6);
        assert_eq!(
            a2d::check_aligned(true, |j| aligned[j]),
            (256, 0, 0xff40e0b0)
        );
        assert_eq!(draws, [3, 5, 18][batch]);
        pages[batch] = page;
    }
    pages
}

#[test]
#[cfg(not(feature = "rpm_gpu_write_probe"))]
fn submit_a2d_validates_every_batch() {
    let pages = blit_pages();
    for bad in [
        None,
        Some((0, 384)),
        Some((0, 448)),
        Some((1, 453)),
        Some((2, 454)),
        Some((0, 417)),
        Some((1, 421)),
        Some((2, 422)),
        Some((0, 400)),
        Some((1, 400)),
        Some((2, 400)),
        Some((0, 512)),
        Some((1, 64)),
        Some((1, 767)),
        Some((1, 768)),
        Some((0, 832)),
        Some((0, 428)),
        Some((0, 429)),
        Some((0, 430)),
        Some((0, 431)),
        Some((0, 895)),
        Some((0, 896)),
        Some((0, 427)),
        Some((1, 1023)),
        Some((2, 512)),
        Some((2, 648)),
    ] {
        let d = Model::new(0);
        d.run().unwrap();
        transfer(
            &d,
            BASE,
            |p| {
                if d.shadow.get() == 12 {
                    p[0] = 12
                } else {
                    *p = emulate_tile()
                }
            },
            &mut [0; 256],
        )
        .unwrap();
        let mut shown = vec![];
        let r = a2d::draw(
            &d,
            BASE,
            |p| {
                if checkpoint(p, d.shadow.get()) {
                    return;
                }
                if d.shadow.get() == 809 {
                    *p = pages[0];
                    p[0] = 809;
                    p[448..454].fill(0);
                    return;
                }
                if d.shadow.get() == 585 {
                    *p = prime_page();
                    return;
                }
                let b = match d.shadow.get() {
                    849 => 0,
                    892 => 1,
                    1078 => 2,
                    _ => panic!(),
                };
                *p = pages[b];
                if let Some((batch, i)) = bad {
                    if b == batch {
                        p[i] ^= 1;
                    }
                }
            },
            |t, p| {
                shown.push(t);
                assert_eq!(p.len(), 256);
            },
            |_| {},
        );
        if let Some((batch, i)) = bad {
            assert!(matches!(r,Err(Error::Blit(_,j,_,_,_)) if i==j));
            assert_eq!(shown.len(), batch);
            assert_eq!(d.writes.borrow().len(), 43 + EXTRA_MODES + batch);
        } else {
            assert_eq!(r, Ok(()));
            assert_eq!(shown, [849, 892, 1078]);
        }
    }
}

#[test]
#[cfg(not(feature = "rpm_gpu_write_probe"))]
fn submit_a2d_fence_before_pixels() {
    let pages = blit_pages();
    for late in [false, true] {
        let d = Model::new(0);
        d.run().unwrap();
        transfer(
            &d,
            BASE,
            |p| {
                if d.shadow.get() == 12 {
                    p[0] = 12
                } else {
                    *p = emulate_tile()
                }
            },
            &mut [0; 256],
        )
        .unwrap();
        let mut reads = 0;
        let mut shown = 0;
        let result = a2d::draw(
            &d,
            BASE,
            |p| {
                if checkpoint(p, d.shadow.get()) {
                    return;
                }
                if d.shadow.get() == 809 {
                    *p = pages[0];
                    p[0] = 809;
                    p[448..454].fill(0);
                    return;
                }
                if d.shadow.get() == 585 {
                    *p = prime_page();
                    return;
                }
                reads += 1;
                *p = match d.shadow.get() {
                    849 => pages[0],
                    892 => pages[1],
                    1078 => pages[2],
                    _ => panic!(),
                };
                if late && reads == 4 {
                    p[416..422].fill(0);
                }
                if !late || reads <= 3 {
                    p[512..768].fill(0);
                }
            },
            |_, _| shown += 1,
            |_| {},
        );
        if late {
            assert_eq!(result, Ok(()));
            assert_eq!((reads, shown), (7, 3));
        } else {
            assert_eq!(
                result,
                Err(Error::Blit(849, 512, 0xff29172b, 0, [0, 0, 849, 0, 0, 0]))
            );
            assert_eq!((reads, shown), (100, 0));
            assert_eq!(d.writes.borrow().len(), 43 + EXTRA_MODES);
        }
    }
}

fn checkpoint(p: &mut [u32; 1024], target: u32) -> bool {
    if !(cfg!(feature = "rpm_gpu_write_probe") && target == 658)
        && !matches!(target, 662 | 697 | 737)
    {
        return false;
    }
    *p = prime_page();
    for i in [0, 384, 400] {
        p[i] = target;
    }
    true
}

fn prime_page() -> [u32; 1024] {
    let mut page = emulate_tile();
    page[0] = 585;
    page[512..768].fill(0xa55ac33c);
    page
}
#[test]
fn submit_rb_counters() {
    let d = Model::new(0);
    assert!(a2d::setup_counters(&d));
    assert_eq!(
        *d.writes.borrow(),
        [
            (0x500, 1),
            (0x8e10, 23),
            (0x8e11, 28),
            (0x8e12, 39),
            (0x8e13, 40),
            (0x8e14, 41),
            (0x8e15, 15),
            (0x8e16, 35),
            (0x8e17, 24),
            (0x8e18, 0),
            (0x8e19, 5),
            (0x8e1a, 10),
            (0x8e1b, 27),
            (0x8e1c, 28),
            (0xe1c, 9),
            (0xe1d, 4),
            (0xe1e, 39)
        ]
    );
    let d = Model::new(0);
    d.drop.set(2);
    assert!(!a2d::setup_counters(&d));
}

#[test]
#[cfg(not(feature = "rpm_gpu_write_probe"))]
fn submit_a2d_seed_distinguishes_untouched_surface() {
    for prime_fails in [false, true] {
        let d = Model::new(0);
        d.run().unwrap();
        transfer(
            &d,
            BASE,
            |p| {
                if d.shadow.get() == 12 {
                    p[0] = 12
                } else {
                    *p = emulate_tile()
                }
            },
            &mut [0; 256],
        )
        .unwrap();
        let prime = prime_page();
        let result = a2d::draw(
            &d,
            BASE,
            |p| {
                if checkpoint(p, d.shadow.get()) {
                    return;
                }
                *p = prime;
                if prime_fails {
                    p[767] = 0;
                } else if d.shadow.get() == 809 {
                    p[0] = 809;
                } else if d.shadow.get() == 849 {
                    p[0] = 849;
                    p[384] = 849;
                    p[400] = 849;
                    p[448..454].copy_from_slice(&[
                        0xffffffff, 0xff40e0b0, 0xff62d6ff, 0xffffffff, 0xff29172b, 0x4e4f5802,
                    ]);
                    p[428..432].copy_from_slice(&[0x01000000, 0xf180, 0xc00000, 0xc00000]);
                    p[416..428].copy_from_slice(&[
                        0x30, 0x40020800, 0, 1, 0, 0xf000f, 0xf03080, 0x80041, 0x2b, 0x17, 0x29,
                        0xff,
                    ]);
                }
            },
            |_, _| panic!("invalid surface displayed"),
            |_| {},
        );
        if prime_fails {
            assert_eq!(d.shadow.get(), 585);
            assert!(matches!(
                result,
                Err(Error::Blit(585, 767, 0xa55ac33c, 0, _))
            ));
        } else {
            assert_eq!(
                result,
                Err(Error::Blit(
                    849,
                    512,
                    0xff29172b,
                    0xa55ac33c,
                    [256, 0, 849, 0xa55ac33c, 0xa55ac33c, 256]
                ))
            );
        }
    }
}

#[test]
fn submit_topaz_client_pf_readback() {
    for value in [1, 0x81, 0, 2, 0x80, 0x82, 0x101, u32::MAX] {
        let mut d = Model::new(0);
        d.client_pf = Some(value);
        let result = d.run();
        let writes = d.writes.borrow();
        assert_eq!(writes.iter().filter(|&&(r, _)| r == 0xe19).count(), 1);
        if matches!(value, 1 | 0x81) {
            assert_eq!(result, Ok(1));
            assert_eq!(d.shadow.get(), 12);
        } else {
            assert_eq!(result, Err(Error::Register(0xe19, value)));
            assert_eq!(writes.last(), Some(&(0xe19, 0x81)));
            assert_eq!(d.smmu(0x800), 0);
            assert_eq!(d.gpu(CP_SQE_CNTL), 0);
        }
    }
}

#[test]
fn submit_a610_windows() {
    let d = Model::new(0);
    d.run().unwrap();
    assert_eq!(
        &d.writes.borrow()[13..23],
        &[
            (0xe05, 0xffffffc0),
            (0xe06, 0x1ffff),
            (0xe09, 0xfffff000),
            (0xe0a, 0x1ffff),
            (0xe07, 0xfffff000),
            (0xe08, 0x1ffff),
            (0xe0b, 0x100000),
            (0xe0c, 0),
            (0xe0d, 0x120fff),
            (0xe0e, 0)
        ]
    );
}

#[test]
fn submit_aligned_guard_and_last_pixel() {
    let mut page = [0u32; 1024];
    assert_eq!(a2d::check_aligned(false, |i| page[i]), (256, 0, 0));
    for row in page.chunks_exact_mut(64) {
        row[..16].fill(0xff40e0b0);
    }
    page[975] = 0;
    page[16] = 1;
    page[1023] = 1;
    assert_eq!(a2d::check_aligned(true, |i| page[i]), (255, 2, 0xff40e0b0));
}

#[test]
#[cfg(not(feature = "rpm_gpu_write_probe"))]
fn submit_stops_before_readback_on_corrupt_guard() {
    let d = Model::new(0);
    d.run().unwrap();
    transfer(
        &d,
        BASE,
        |p| {
            if d.shadow.get() == 12 {
                p[0] = 12
            } else {
                *p = emulate_tile()
            }
        },
        &mut [0; 256],
    )
    .unwrap();
    let result = a2d::draw(
        &d,
        BASE,
        |p| {
            if checkpoint(p, d.shadow.get()) {
                return;
            }
            *p = prime_page();
            if d.shadow.get() == 809 {
                p[0] = 809;
                p[448] = 1;
            }
        },
        |_, _| panic!(),
        |_| {},
    );
    assert_eq!(result, Err(Error::ResultWord(448, 1)));
    assert_eq!(d.gpu(CP_RB_WPTR), 809);
}

#[test]
#[cfg(not(feature = "rpm_gpu_write_probe"))]
fn v13_unchanged_pixels_and_control_failures() {
    let mut p = prime_page();
    p[448..454].copy_from_slice(&[0xffffffff, 0, 0, 0, 0xa55ac33c, 0x4e4f5802]);
    assert!(a2d::classify_samples(&p).contains("original"));
    p[768] = 1;
    assert!(a2d::classify_samples(&p).contains("differ"));
    p[453] = 0;
    assert!(a2d::classify_samples(&p).contains("failed"));
    assert!(a2d::classify_samples(&blit_pages()[0]).contains("agree"));
}

#[test]
#[cfg(not(feature = "rpm_gpu_write_probe"))]
fn isolated_blits_stop_on_wrong_fence_or_premature_write() {
    for (target, slot) in [
        (662, 768),
        (697, 832),
        (737, 512),
        (662, 384),
        (697, 400),
        (737, 448),
    ] {
        let d = Model::new(0);
        d.run().unwrap();
        transfer(
            &d,
            BASE,
            |p| {
                if d.shadow.get() == 12 {
                    p[0] = 12
                } else {
                    *p = emulate_tile()
                }
            },
            &mut [0; 256],
        )
        .unwrap();
        let r = a2d::draw(
            &d,
            BASE,
            |p| {
                *p = prime_page();
                checkpoint(p, d.shadow.get());
                if d.shadow.get() == target {
                    p[slot] ^= 1;
                }
            },
            |_, _| panic!(),
            |_| {},
        );
        assert!(matches!(r,Err(Error::ResultWord(i,_)) if i==slot));
        assert_eq!(d.gpu(CP_RB_WPTR), target);
    }
}

#[test]
fn write_probe_fault_discrimination() {
    use Evidence::*;
    for (fsr, syn, va, ptr, want) in [
        (0x408, 0x13, 0x40040000, 658, AlignedStore),
        (0x408, 0x13, 0x40040f3c, 665, AlignedStore),
        (0x408, 0x13, 0x40040fc0, 665, ControlStore),
        (0x408, 0x13, 0x40040fc0, 658, Inconclusive),
        (0x408, 0x13, 0x40040040, 658, Inconclusive),
        (0x408, 0x13, 0x40020000, 658, Inconclusive),
        (0x408, 3, 0x40040000, 658, Inconclusive),
        (0x408, 0x413, 0x40040000, 658, Inconclusive),
        (0x400, 0x13, 0x40040000, 658, Inconclusive),
        (0x40a, 0x13, 0x40040000, 658, Inconclusive),
    ] {
        assert_eq!(write_evidence(fsr, syn, va, ptr), want);
    }
}

#[cfg(feature = "rpm_gpu_write_probe")]
#[test]
fn write_probe_bounded_control() {
    let mut m = vec![0; adreno_vm::BYTES / 8];
    adreno_vm::prepare(BASE, &mut m).unwrap();
    assert!(stage(&mut m));
    let words: Vec<_> = m[2048..6144]
        .iter()
        .flat_map(|&v| [v as u32, (v >> 32) as u32])
        .collect();
    assert_eq!(
        &words[658..665],
        &[
            0x703d8003, 0x40040fc0, 0, 0x4e4f5803, 0x70620002, 0x40020000, 0
        ]
    );
    assert!(words[665..].iter().all(|&v| v == 0));
    for mode in [20, 21, 0] {
        let d = Model::new(mode);
        d.run().unwrap();
        transfer(
            &d,
            BASE,
            |p| {
                if d.shadow.get() == 12 {
                    p[0] = 12
                } else {
                    *p = emulate_tile()
                }
            },
            &mut [0; 256],
        )
        .unwrap();
        let r = a2d::draw(
            &d,
            BASE,
            |p| {
                *p = prime_page();
                checkpoint(p, d.shadow.get());
            },
            |_, _| panic!(),
            |_| {},
        );
        assert!(r.is_err());
        assert_eq!(d.gpu(CP_RB_WPTR), if mode == 20 { 658 } else { 665 });
    }
}

#[test]
fn submit_memory_mode_order() {
    let d = Model::new(0);
    d.gpu
        .borrow_mut()
        .extend([(0x8e08, 2), (0xb604, 2), (0xae02, 2), (0xe01, 0x200000)]);
    d.run().unwrap();
    let writes = d.writes.borrow();
    let at = writes.iter().position(|&(r, _)| r == 0xe19).unwrap() + 1;
    if cfg!(feature = "rpm_gpu_write_probe") {
        assert_eq!(writes[at], (0x8c3, 48));
    } else {
        assert_eq!(
            &writes[at..at + EXTRA_MODES],
            &[
                (0x8e08, 11),
                (0xb604, 11),
                (0xae02, 11),
                (0xe01, 0xa00000),
                (0xe12, 0x10000000)
            ]
        );
        for step in at + 1..=at + EXTRA_MODES {
            let broken = Model::new(0);
            broken.drop.set(step);
            assert!(matches!(broken.run(), Err(Error::Register(..))));
            assert_eq!(broken.smmu(0x800), 0);
            assert_eq!(broken.gpu(CP_SQE_CNTL), 0);
        }
    }
}

#[cfg(not(feature = "rpm_gpu_write_probe"))]
#[test]
fn unreadable_uche_mode_stops_before_write() {
    let d = Model::new(0);
    d.gpu.borrow_mut().insert(0xe12, 0xdeafbead);
    assert_eq!(d.run(), Err(Error::Register(0xe12, 0xdeafbead)));
    assert!(!d.writes.borrow().iter().any(|&(reg, _)| reg == 0xe12));
    assert_eq!(d.smmu(0x800), 0);
    assert_eq!(d.gpu(CP_SQE_CNTL), 0);
}

// Decode the actual PM4, keeping GMEM separate until the store event.
#[cfg(not(feature = "rpm_gpu_write_probe"))]
fn resolve_pages() -> Vec<[u32; 1024]> {
    let mut m = vec![0; adreno_vm::BYTES / 8];
    adreno_vm::prepare(BASE, &mut m).unwrap();
    assert!(stage_profile(&mut m, true));
    let words: Vec<_> = m[2048..6144]
        .iter()
        .flat_map(|&v| [v as u32, (v >> 32) as u32])
        .collect();
    let mut page = emulate_tile();
    let mut gmem = [0; 512];
    let mut regs = BTreeMap::new();
    let mut i = 323;
    if SHIFT != 0 {
        assert_eq!(
            &words[i..i + 5],
            &[0x70e60001, 0, 0x70620002, 0x40020000, 0]
        );
        i += SHIFT;
    }
    let mut marker = 0;
    let mut stores = 0;
    let pages = [883, 937, 991, 1045, 1253].map(|original| {
        let end = original + SHIFT;
        let mut clears = 0;
        while i < end {
            let h = words[i];
            i += 1;
            let (op, n) = match h >> 28 {
                4 => ((h >> 8) & 0x3ffff, (h & 127) as usize),
                7 => ((h >> 16) & 127, (h & 32767) as usize),
                _ => panic!(),
            };
            let p = &words[i..i + n];
            i += n;
            match op {
                0x10 => {
                    assert_eq!(original, 937);
                    assert_eq!(n, 0);
                }
                0x26 | 0x13 => assert_eq!(n, 0),
                0x65 => marker = p[0],
                0x8601 | 0x8e05 | 0xae01 | 0xb601 | 0xbe05 | 0x80a1 | 0x8800 | 0x8e07 | 0x88d0
                | 0x88d1 | 0x88d8 | 0x88df | 0x88e3 => {
                    for (j, &v) in p.iter().enumerate() {
                        regs.insert(op + j as u32, v);
                    }
                }
                0x46 if p == [0x1e] => {
                    assert_ne!(original, 937);
                    for r in [0x80a1, 0x8800, 0x88d3] {
                        assert_eq!(regs[&r], 0x101);
                    }
                    assert_eq!(regs[&0x88d6], 0);
                    assert_eq!(regs[&0x88d7], 0x1800);
                    let (lo, hi) = (regs[&0x88d1], regs[&0x88d2]);
                    match regs[&0x88e3] {
                        3 => {
                            assert_eq!(original, 1045);
                            assert_eq!(marker, 4);
                            assert_eq!(
                                (regs[&0x88d8], regs[&0x88d9], regs[&0x88da], regs[&0x88db]),
                                (0x40017000, 0, 2, 32)
                            );
                            gmem.copy_from_slice(&words[7168..7680]);
                        }
                        0xf2 => {
                            assert_eq!(marker, 4);
                            clears += 1;
                            assert!(hi >> 16 < 16 && hi & 65535 < 32);
                            for y in lo >> 16..=hi >> 16 {
                                for x in lo & 65535..=hi & 65535 {
                                    gmem[(32 * y + x) as usize] = regs[&0x88df];
                                }
                            }
                        }
                        0 => {
                            assert_eq!(marker, 6);
                            assert_eq!((lo, hi), (0, 0xf001f));
                            assert_eq!(
                                (regs[&0x88d8], regs[&0x88d9], regs[&0x88da], regs[&0x88db]),
                                (0x40020700, 0, 2, 32)
                            );
                            page[448..960].copy_from_slice(&gmem);
                            stores += 1;
                        }
                        _ => panic!(),
                    }
                }
                0x46 => {
                    let slot = match p[0] {
                        0x1a => 384,
                        4 => 400,
                        _ => panic!(),
                    };
                    assert_eq!(p, [p[0], 0x40020000 + slot * 4, 0, end as u32]);
                    page[slot as usize] = p[3];
                }
                0x3d => {
                    assert_eq!(original, 883);
                    assert_eq!(p.len(), 258);
                    assert_eq!(p[1], 0);
                    assert!(matches!(p[0], 0x40020700 | 0x40020b00));
                    let start = ((p[0] - 0x40020000) / 4) as usize;
                    page[start..start + 256].copy_from_slice(&p[2..]);
                }
                0x3e => {
                    assert_eq!(p[2], 0);
                    let dst = ((p[1] - 0x40020000) / 4) as usize;
                    let count = (p[0] >> 18) as usize;
                    assert!(matches!((dst, count), (320, 12) | (332, 1)));
                    for j in 0..count {
                        page[dst + j] = regs[&((p[0] & 0x3ffff) + j as u32)];
                    }
                }
                0x73 if original == 883 => {
                    assert_eq!(p, [0, 0x400206c0, 0, 0x40017108, 0]);
                    page[432] = words[7168 + 66];
                }
                0x73 => {
                    assert_eq!(p, [0, 0x40020680, 0, 0x40020808, 0]);
                    page[416] = page[514];
                }
                0x62 => {
                    assert_eq!(p, [0x40020000, 0]);
                    assert_eq!(i, end);
                    page[0] = i as u32;
                }
                _ => panic!("unexpected packet {op:x}"),
            }
        }
        assert_eq!(
            clears,
            match original {
                991 => 1,
                1253 => 15,
                _ => 0,
            }
        );
        assert_eq!(i, end);
        resolve::check(&page, end as u32).unwrap();
        page
    });
    assert_eq!(stores, 3);
    let mut pages = pages.to_vec();
    if SHIFT != 0 {
        // Decode the direct stream independently, including destination pitch,
        // source footprint, pixel operation, timestamps and CP samples.
        let mut draws = 0;
        for end in [1322, 1368, 1422] {
            while i < end {
                let h = words[i];
                i += 1;
                let (op, n) = match h >> 28 {
                    4 => ((h >> 8) & 0x3ffff, (h & 127) as usize),
                    7 => ((h >> 16) & 127, (h & 32767) as usize),
                    _ => panic!(),
                };
                let p = &words[i..i + n];
                i += n;
                match op {
                    0x13 | 0x26 => assert_eq!(n, 0),
                    0x65 => assert_eq!(p, [1]),
                    0x46 if n == 1 => assert!(matches!(p[0], 0x31 | 0x18 | 0x19 | 0x3f)),
                    0x46 => {
                        let slot = match p[0] {
                            0x1d => 384,
                            4 => 400,
                            _ => panic!(),
                        };
                        assert_eq!(p, [p[0], 0x40020000 + slot * 4, 0, end as u32]);
                        page[slot as usize] = p[3];
                    }
                    0x73 => {
                        let index = if end == 1368 { 66 } else { 82 };
                        assert_eq!(p, [0, 0x40020680, 0, 0x40020700 + index * 4, 0]);
                        page[416] = page[448 + index as usize];
                    }
                    0x62 => {
                        assert_eq!(p, [0x40020000, 0]);
                        assert_eq!(i, end);
                        page[0] = i as u32;
                    }
                    0x2c => {
                        draws += 1;
                        assert_eq!(p, [3]);
                        let r = |index: u32| regs[&index];
                        assert_eq!(
                            [r(0x8c17), r(0x8c18), r(0x8c19), r(0x8c1a)],
                            [0x30, 0x40020700, 0, 2]
                        );
                        assert_eq!(r(0x8400), r(0x8c00));
                        assert_eq!(r(0x8c01), if end == 1422 { 0x80041 } else { 0 });
                        let copy = r(0x8400) & 128 == 0;
                        if copy {
                            assert_eq!(
                                [r(0xb4c0), r(0xb4c1), r(0xb4c2), r(0xb4c3), r(0xb4c4)],
                                [0x500030, 0x80010, 0x40020100, 0, 512]
                            );
                            assert_eq!(
                                [r(0x8401), r(0x8402), r(0x8403), r(0x8404)],
                                [0, 3840, 0, 3840]
                            );
                        }
                        let lo = r(0x8405);
                        let hi = r(0x8406);
                        assert!(hi >> 16 < 16 && hi & 65535 < 32);
                        for y in lo >> 16..=hi >> 16 {
                            for x in lo & 65535..=hi & 65535 {
                                page[448 + (y * 32 + x) as usize] = if copy {
                                    page[64 + (16 * y + x) as usize]
                                } else {
                                    u32::from_le_bytes(core::array::from_fn(|k| {
                                        r(0x8c2c + k as u32) as u8
                                    }))
                                };
                            }
                        }
                    }
                    0x8000..=0xbfff => {
                        for (k, v) in p.iter().enumerate() {
                            regs.insert(op + k as u32, *v);
                        }
                    }
                    _ => panic!("op {op:x}"),
                }
            }
            resolve::check(&page, end as u32).unwrap();
            pages.push(page);
        }
        assert_eq!(draws, 4);
    }

    #[cfg(feature = "rpm_gpu_present_probe")]
    {
        assert_eq!(i, 1422);
        i = 2064;
    }
    assert!(words[i..7168].iter().chain(&words[7680..]).all(|&v| v == 0));
    for (j, &word) in words[7168..7680].iter().enumerate() {
        assert_eq!(word, 0xff40005a | ((j as u32) << 8));
    }
    pages
}

#[cfg(not(feature = "rpm_gpu_write_probe"))]
#[test]
fn gmem_resolve_all_words_and_publications() {
    let pages = resolve_pages();
    for &p in &pages {
        for i in 0..1024 {
            let mut bad = p;
            bad[i] ^= 1;
            assert!(resolve::check(&bad, p[0]).is_err());
        }
    }
    for (corrupt, untouched) in [
        (None, false),
        (Some(0), false),
        (Some(1), false),
        (Some(2), false),
        (Some(3), false),
        (Some(4), false),
        #[cfg(feature = "rpm_gpu_zap_probe")]
        (Some(5), false),
        #[cfg(feature = "rpm_gpu_zap_probe")]
        (Some(6), false),
        #[cfg(feature = "rpm_gpu_zap_probe")]
        (Some(7), false),
        (None, true),
        (Some(3), true),
        (Some(2), true),
    ] {
        let d = Model::new(0);
        d.run().unwrap();
        transfer(
            &d,
            BASE,
            |p| {
                if d.shadow.get() == 12 {
                    p[0] = 12;
                } else {
                    *p = emulate_tile()
                }
            },
            &mut [0; 256],
        )
        .unwrap();
        #[cfg(feature = "rpm_gpu_zap_probe")]
        resolve::enter_normal(&d, BASE, || true).unwrap();
        let mut shown = vec![];
        let r = resolve::draw(
            &d,
            BASE,
            &resolve::Gbif::setup(&d),
            |p| {
                let index = pages.iter().position(|p| p[0] == d.shadow.get()).unwrap();
                *p = pages[index];
                if untouched && index == 2 {
                    p[416] = 0xa55ac33c;
                    p[448..960].fill(0xa55ac33c);
                }
                if corrupt == Some(index) {
                    p[959] ^= 1;
                }
            },
            |x, p| shown.push((x, p[34])),
            |_| {},
        );
        assert_eq!(r.is_ok(), corrupt.is_none());
        assert_eq!(d.shadow.get(), pages[corrupt.unwrap_or(pages.len() - 1)][0]);
        if corrupt.is_some_and(|i| i < 5) {
            assert!(shown.is_empty());
        } else if SHIFT != 0 && corrupt.is_none() {
            assert_eq!(
                shown,
                [
                    (800, 0xff62d6ff),
                    (920, 0xff40e0b0),
                    (680, 0xff40e0b0),
                    (800, 0xff62d6ff)
                ]
            );
        } else {
            assert_eq!(shown, [(800, 0xff62d6ff), (920, 0xff40e0b0)]);
        }
    }
}

#[test]
fn gbif_selector_preserves_power_and_counts_wrap() {
    let d = Model::new(0);
    d.gpu
        .borrow_mut()
        .extend([(0x3cc0, 0x50000), (0x3cc4, 0xfffffffe)]);
    let bus = resolve::Gbif::setup(&d);
    assert_eq!(
        *d.writes.borrow(),
        [(0x3cc2, 0x2f2e2322), (0x3cc0, 0x5000f)]
    );
    let before = bus.sample(&d);
    d.gpu
        .borrow_mut()
        .extend([(0x3cc4, 3), (0x3cc5, 12), (0x3cc6, 32), (0x3cc7, 64)]);
    assert_eq!(bus.report(&d, 937, before), Some([17, 96]));
    assert_eq!(d.beats.get(), Some((937, [5, 12, 32, 64])));
}

#[test]
fn gbif_does_not_claim_busy_or_unreadable_counters() {
    for (en, sel) in [(1, 0), (0xdeafbead, 0), (0, 0xdeafbead), (0, u32::MAX)] {
        let d = Model::new(0);
        d.gpu.borrow_mut().extend([(0x3cc0, en), (0x3cc2, sel)]);
        assert_eq!(resolve::Gbif::setup(&d).sample(&d), None);
        assert!(d.writes.borrow().is_empty());
    }
    for step in 1..=2 {
        let d = Model::new(0);
        d.drop.set(step);
        assert_eq!(resolve::Gbif::setup(&d).sample(&d), None);
        assert_eq!(d.writes.borrow().len(), step);
    }
}

#[test]
fn gbif_reference_requires_a_positive_control_and_preserves_signed_deltas() {
    assert_eq!(
        resolve::excess([[100, 67], [7, 3], [6, 3], [72, 4]]),
        Some([64, -1, 0, 65, 1])
    );
    assert_eq!(resolve::excess([[100, 3], [7, 3], [7, 3], [72, 3]]), None);
    let d = Model::new(0);
    let bus = resolve::Gbif::setup(&d);
    let before = bus.sample(&d);
    d.gpu.borrow_mut().insert(0x3cc6, 0xdeafbead);
    assert_eq!(bus.report(&d, 937, before), None);
    assert!(d.beats.get().is_none());
}

const SHIFT: usize = 5 * (cfg!(feature = "rpm_gpu_zap_probe") as usize);

#[cfg(feature = "rpm_gpu_zap_probe")]
#[test]
fn no_mode_publish_after_rejection_or_changed_context() {
    for changed in [false, true] {
        let d = Model::new(0);
        d.run().unwrap();
        transfer(
            &d,
            BASE,
            |p| {
                if d.shadow.get() == 12 {
                    p[0] = 12;
                } else {
                    *p = emulate_tile()
                }
            },
            &mut [0; 256],
        )
        .unwrap();

        let r = resolve::enter_normal(&d, BASE, || {
            if changed {
                d.gpu.borrow_mut().insert(CP_SQE_CNTL, 0);
            }
            changed
        });
        assert_eq!(
            r,
            Err(if changed {
                Error::Context
            } else {
                Error::ZapRejected
            })
        );
        assert_eq!(d.gpu(CP_RB_WPTR), 323);
    }
}

#[cfg(feature = "rpm_gpu_present_probe")]
#[test]
fn scanout_from_staged_commands() {
    let mut m = vec![0; adreno_vm::BYTES / 8];
    adreno_vm::prepare(BASE, &mut m).unwrap();
    assert!(stage(&mut m));
    let words: Vec<_> = m[2048..6144]
        .iter()
        .flat_map(|&v| [v as u32, (v >> 32) as u32])
        .collect();
    let mut frame = vec![0xff131c29; 1080 * 268];
    let mut fields = vec![frame.clone()];
    let mut i = 1422;
    for (field, end) in [(0, 1743), (1, 2064)] {
        decode_field(&words[i..end], field, end as u32, &mut frame);
        i = end;
        fields.push(frame.clone());
    }
    let page = *resolve_pages().last().unwrap();
    for bad in [None, Some(0), Some(1), Some(2)] {
        let d = Model::new(0);
        d.run().unwrap();
        d.shadow.set(1422);
        d.gpu
            .borrow_mut()
            .extend([(CP_RB_WPTR, 1422), (CP_RB_RPTR, 1422)]);
        let r = present::draw(
            &d,
            BASE,
            |out| {
                *out = page;
                for k in [0, 384, 400] {
                    out[k] = d.shadow.get();
                }
            },
            |pa| {
                let k = match d.shadow.get() {
                    1422 => 0,
                    1743 => 1,
                    2064 => 2,
                    _ => panic!(),
                };
                let j = ((pa - 0x5c000000) / 4) as usize;
                fields[k][j]
                    ^ u32::from(bad == Some(k) && j == 170 * 1080 + if k == 1 { 702 } else { 720 })
            },
            |_| {},
        );
        assert_eq!(r.is_ok(), bad.is_none(), "{r:?}");
        assert_eq!(d.shadow.get(), [1422, 1743, 2064][bad.unwrap_or(2)]);
    }
}

#[cfg(feature = "rpm_gpu_present_probe")]
fn decode_field(words: &[u32], field: usize, stamp: u32, frame: &mut [u32]) {
    decode_at(words, field, stamp, frame, 704);
}
#[cfg(feature = "rpm_gpu_present_probe")]
fn decode_at(words: &[u32], field: usize, stamp: u32, frame: &mut [u32], left: usize) {
    let mut i = 0;
    let end = words.len();
    let mut addr = 0;
    let mut color = 0;
    let mut rect = [0, 0];
    let mut count = 0;
    let mut fences = vec![];
    while i < end {
        let h = words[i];
        i += 1;
        let (op, n) = match h >> 28 {
            4 => ((h >> 8) & 0x3ffff, (h & 127) as usize),
            7 => ((h >> 16) & 127, (h & 32767) as usize),
            _ => panic!(),
        };
        let p = &words[i..i + n];
        i += n;
        match op {
            0x8c17 => {
                assert_eq!(p, [0x30, p[1], 0, 135]);
                assert_eq!(p[1] & 255, 0);
                addr = if left==0 {(p[1]-0x40400000) as usize} else if left == 60 {
                    1181 * 4096 + (p[1] - 0x40050000) as usize
                } else {
                    177 * 4096 + (p[1] - 0x40100000) as usize
                };
            }
            0x8405 => rect = p.try_into().unwrap(),
            0x8c2c => {
                color = u32::from_le_bytes(core::array::from_fn(|j| p[j].try_into().unwrap()))
            }
            0x2c => {
                assert_eq!(p, [3]);
                for y in rect[0] >> 16..=rect[1] >> 16 {
                    for x in rect[0] & 65535..=rect[1] & 65535 {
                        let j = addr / 4 + y as usize * 2160 + x as usize;
                        if left == 0 {assert!(j<1080*2400);} else if left == 60 {
                            assert!((60..1020).contains(&(j % 1080)));
                            assert!((1120..1280).contains(&(j / 1080)));
                        } else {
                            assert!((left..1024).contains(&(j % 1080)));
                            assert!((168..264).contains(&(j / 1080)));
                        }
                        assert_eq!((j / 1080) % 2, field);
                        frame[j] = color;
                    }
                }
                count += 1;
            }
            0x46 if n == 1 => assert_eq!(p, [0x3f]),
            0x46 => {
                assert_eq!(p[2..], [0, stamp]);
                fences.push((p[0], p[1]));
            }
            0x26 | 0x13 => assert_eq!(n, 0),
            0x10 => {
                assert_eq!(n, 0);
                assert_eq!(field, 0);
            }
            0x62 => {
                assert_eq!(i, end);
                assert_eq!(p, [0x40020000, 0]);
            }
            _ => panic!("op {op:x}"),
        }
    }
    assert_eq!(count, 23);
    assert_eq!(fences, [(0x1d, 0x40020600), (4, 0x40020640)]);
}

#[cfg(feature = "rpm_gpu_motion_probe")]
#[test]
fn animation_ring_and_pixels() {
    use present::motion::*;
    let d = Model::new(0);
    d.run().unwrap();
    let mut prev = 2064;
    d.shadow.set(prev);
    d.gpu
        .borrow_mut()
        .extend([(CP_RB_WPTR, prev), (CP_RB_RPTR, prev)]);
    let page = *resolve_pages().last().unwrap();
    let mut screen = vec![0xff131c29; 1080 * 268];
    let mut ring = [0xdeadbeef; 8192];
    let mut wraps = 0;
    for frame in 1..=FRAMES {
        let mut words = [0; 1284];
        let (target, len) = batch(prev, frame, &mut words).unwrap();
        assert_eq!(target, (prev + len as u32) % 8192);
        if target < prev {
            wraps += 1;
        }
        for (i, &word) in words[..len].iter().enumerate() {
            ring[(prev as usize + i) % 8192] = word;
        }
        if target < prev {
            assert!(ring[prev as usize..].iter().all(|&h| h == 0x70108000));
        }
        let start = target as usize - 642;
        for field in 0..2 {
            let at = start + field * 321;
            decode_field(
                &ring[at..at + 321],
                field,
                frame * 2 + field as u32,
                &mut screen,
            );
        }
        let got = step(
            &d,
            BASE,
            prev,
            frame,
            |from, b| {
                assert_eq!(from, prev);
                b == &words[..len]
            },
            |out| {
                *out = page;
                out[0] = target;
                out[384] = frame * 2 + 1;
                out[400] = frame * 2 + 1;
            },
            &|pa| screen[((pa - 0x5c000000) / 4) as usize],
        )
        .unwrap();
        assert_eq!(got, target);
        prev = got;
    }
    assert_eq!(pose(FRAMES), [0; 3]);
    assert_eq!((wraps, prev), (16, 1926));
    assert!(batch(8192, 1, &mut [0; 1284]).is_err());
    assert!(batch(0, 0, &mut [0; 1284]).is_err());
    assert_eq!(
        step(&d, BASE, prev, 1, |_, _| false, |_| panic!(), &|_| panic!()),
        Err(Error::Context)
    );
    assert_eq!(d.shadow.get(), prev);
    let stale = step(
        &d,
        BASE,
        prev,
        1,
        |_, _| true,
        |out| {
            *out = page;
            out[0] = d.shadow.get();
        },
        &|_| panic!(),
    );
    assert_eq!(stale, Err(Error::ResultWord(384, 1422)));
}

#[cfg(feature = "rpm_gpu_pad_probe")]
#[test]
fn pad_tracks_ids_and_verifies_gpu_edges() {
    use focaltech::Contact;
    use present::{motion, pad::Pad};
    let mut pad = Pad::default();
    let a = Contact { id: 4, x: 0, y: 0 };
    let b = Contact {
        id: 6,
        x: 1079,
        y: 2399,
    };
    assert!(pad.update(&[]).is_none());
    let left = pad.update(&[a]).unwrap();
    assert!(pad.update(&[a]).is_none());
    let swap = pad.update(&[b, a]).unwrap();
    assert!(pad.update(&[a, b]).is_none());
    let right = pad.update(&[b]).unwrap();
    assert!(pad.update(&[]).is_none());
    let middle = pad
        .update(&[Contact {
            id: 9,
            x: 540,
            y: 1200,
        }])
        .unwrap();
    assert_eq!((pad.presses, pad.peak), (2, 2));
    let page = *resolve_pages().last().unwrap();
    let d = Model::new(0);
    d.run().unwrap();
    let mut prev = 1926;
    d.shadow.set(prev);
    d.gpu
        .borrow_mut()
        .extend([(CP_RB_WPTR, prev), (CP_RB_RPTR, prev)]);
    let mut screen = vec![0xff131c29; 1080 * 268];
    for (i, (state, x, y, ink)) in [
        (left, 540, 170, 0xff40e0b0),
        (swap, 540, 170, 0xff62d6ff),
        (right, 716, 190, 0xff40e0b0),
        (middle, 628, 180, 0xff40e0b0),
    ]
    .into_iter()
    .cycle()
    .take(32)
    .enumerate()
    {
        let seq = 193 + i as u32;
        let mut words = [0; 1284];
        let (target, len) = motion::prepare(prev, seq, state, &mut words).unwrap();
        for field in 0..2 {
            let at = len - 642 + field * 321;
            decode_at(
                &words[at..at + 321],
                field,
                seq * 2 + field as u32,
                &mut screen,
                528,
            );
        }
        assert_eq!(screen[y * 1080 + x], ink);
        prev = motion::submit(
            &d,
            BASE,
            prev,
            seq,
            state,
            |_, w| w == &words[..len],
            |out| {
                *out = page;
                out[0] = target;
                out[384] = seq * 2 + 1;
                out[400] = seq * 2 + 1;
            },
            &|pa| screen[((pa - 0x5c000000) / 4) as usize],
        )
        .unwrap();
    }
}

#[cfg(feature = "rpm_gpu_mixer_probe")]
#[test]
fn mixer_contact_capture_clamp_and_reset() {
    use present::mixer::Controls;
    let mut pad = Controls::default();
    let contact = |id, x, y| focaltech::Contact { id, x, y };
    let p = |x| contact(0, x, 1200);
    assert_eq!(pad.state.color(), 0xff40e0b0);
    assert!(!pad.update(&[contact(0, 600, 1119)]));
    assert!(!pad.update(&[p(812)]));
    pad.update(&[]);
    assert!(pad.update(&[p(812)]));
    assert_eq!(pad.state.color(), 0xffffe0b0);
    assert!(!pad.update(&[contact(1, 930, 1200)]));
    assert!(pad.update(&[contact(1, 930, 1200), contact(0, 0, 2399)]));
    assert_eq!(pad.state.color(), 0xff00e0b0);
    pad.update(&[]);
    for (x, want) in [(220, 0xff0080b0), (330, 0xff008080)] {
        assert!(pad.update(&[p(x)]));
        pad.update(&[]);
        assert!(pad.update(&[p(632)]));
        assert_eq!(pad.state.color(), want);
        pad.update(&[]);
    }
    assert!(pad.update(&[p(930)]));
    assert_eq!(pad.state.color(), 0xff40e0b0);
}

#[cfg(feature = "rpm_gpu_mixer_probe")]
#[test]
fn mixer_packets_match_screen_across_wraps() {
    use present::{Frame, mixer::Controls, motion};
    let page = *resolve_pages().last().unwrap();
    let d = Model::new(0);
    d.run().unwrap();
    let mut prev = 1926;
    d.shadow.set(prev);
    d.gpu
        .borrow_mut()
        .extend([(CP_RB_WPTR, prev), (CP_RB_RPTR, prev)]);
    let mut screen = vec![0xff0b1018; 1080 * 1284];
    let mut pad = Controls::default();
    for seq in 193..217 {
        pad.update(&[]);
        pad.update(&[focaltech::Contact {
            id: 5,
            x: [120, 452, 812, 220, 632, 330, 450, 840][(seq % 8) as usize],
            y: 1200,
        }]);
        let mut words = [0; 1284];
        let (target, len) = motion::prepare(prev, seq, pad.state, &mut words).unwrap();
        for field in 0..2 {
            let at = len - 642 + field * 321;
            decode_at(
                &words[at..at + 321],
                field,
                seq * 2 + field as u32,
                &mut screen,
                60,
            );
        }
        assert_eq!(screen[1200 * 1080 + 940], pad.state.color());
        prev = motion::submit(
            &d,
            BASE,
            prev,
            seq,
            pad.state,
            |_, w| w == &words[..len],
            |out| {
                *out = page;
                out[0] = target;
                out[384] = seq * 2 + 1;
                out[400] = seq * 2 + 1;
            },
            &|pa| screen[((pa - 0x5c000000) / 4) as usize],
        )
        .unwrap();
    }
    screen[1200 * 1080 + 59] ^= 1;
    assert!(
        pad.state
            .verify(&|pa| screen[((pa - 0x5c000000) / 4) as usize])
            .is_err()
    );
}

#[cfg(feature = "rpm_gpu_system_probe")]
#[test]
fn system_brightness_and_power_match_scanout() {
    use present::{Frame, motion, system};
    let mut screen = vec![0xff0b1018; 1080 * 1284];
    let mut prev = 1926;
    for step in 1..=16 {
        let percent = [None, Some(0), Some(9), Some(100)][step as usize % 4];
        let panel = system::panel(step, percent, step % 2 == 0);
        let seq = 192 + u32::from(step);
        let mut words = [0; 1284];
        let (target, len) = motion::prepare(prev, seq, panel, &mut words).unwrap();
        for field in 0..2 {
            let at = len - 642 + field * 321;
            decode_at(&words[at..at + 321], field, seq * 2 + field as u32, &mut screen, 60);
        }
        panel.verify(&|pa| screen[((pa - 0x5c000000) / 4) as usize]).unwrap();
        let thumb = 220 + usize::from(step - 1) * 448 / 15;
        assert_eq!(screen[1170 * 1080 + thumb], 0xffffc568);
        prev = target;
    }
}

#[cfg(feature = "rpm_gpu_system_probe")]
#[path = "../kernel/src/arch/aarch64/drivers/system_text.rs"]
mod system_text;

#[cfg(feature="rpm_gpu_desktop_probe")]
#[test]
fn desktop_clear_covers_exact_scanout(){
    use present::Frame;
    let frame=present::system::desktop::test_frame();
    let mut screen=vec![0;1080*2400];
    let mut words=[0;642];
    frame.encode(&mut words,193).unwrap();
    for field in 0..2{
        decode_at(&words[field*321..field*321+321],field,386+field as u32,&mut screen,0);
    }
    assert!(screen.iter().all(|v|matches!(*v,0xff0b1018|0xff192434)));
    assert_eq!(screen[600*1080+204],0xff192434);
    frame.verify(&|pa|screen[((pa-0x5c000000)/4)as usize]).unwrap();
}

#[test]
fn warm_start_fault_slot() {
    let m = Model::new(0);
    m.sm.borrow_mut().insert(0xc00, 0x022e60ff);
    assert_eq!(m.run(), Ok(1));
    assert_eq!(m.smmu(0xc00), 0x002c6000);
    assert_eq!(m.smmu(0x800), 0x80010000);
}

#[test]
fn warm_start_still_requires_detached_fault_route_and_clean_cp() {
    for (offset, value) in [
        (0xc00, 0x022d60ff), (0xc00, 0x022c60ff), (0xc00, 0x022e6000),
        (0xc00, 0x032e60ff), (0x800, 0x80010000), (0x804, 0x80010000),
        (0x8058, 0x406), (0x8020, 0),
    ] {
        let m = Model::new(0);
        m.sm.borrow_mut().insert(0xc00, 0x022e60ff);
        m.sm.borrow_mut().insert(offset, value);
        assert_eq!(m.run(), Err(Error::Context));
        assert!(m.writes.borrow().is_empty());
        assert_eq!(m.smmu(offset), value);
    }
    let m = Model::new(0);
    m.sm.borrow_mut().insert(0xc00, 0x022e60ff);
    m.gpu.borrow_mut().insert(0x201, 2);
    assert_eq!(m.run(), Err(Error::Interrupt(2)));
    assert!(m.writes.borrow().is_empty());
    assert_eq!(m.smmu(0xc00), 0x022e60ff);
}
