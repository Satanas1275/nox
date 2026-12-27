#![allow(dead_code)]
#[path = "../kernel/src/arch/aarch64/drivers/adreno_firmware.rs"]
mod adreno_firmware;
#[path = "../kernel/src/arch/aarch64/drivers/adreno_hw_plan.rs"]
mod adreno_hw_plan;
#[path = "../kernel/src/arch/aarch64/drivers/adreno_mdt.rs"]
mod adreno_mdt;
#[path = "../kernel/src/arch/aarch64/drivers/adreno_pm4.rs"]
mod adreno_pm4;
#[path = "../kernel/src/arch/aarch64/drivers/adreno_preflight.rs"]
mod adreno_preflight;
#[path = "../kernel/src/arch/aarch64/drivers/adreno_vm.rs"]
mod adreno_vm;
#[path = "../kernel/src/arch/aarch64/drivers/adreno_zap_plan.rs"]
mod adreno_zap_plan;

use adreno_hw_plan::*;
use adreno_preflight::*;
use adreno_vm::*;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

const BASE: u64 = 0x700c7000;
const COLD: [u32; 8] = [
    CP_SQE_CNTL,
    CP_RB_RPTR,
    CP_RB_WPTR,
    CP_SQE_INSTR_BASE,
    CP_SQE_INSTR_BASE_HI,
    CP_RB_BASE,
    CP_RB_BASE_HI,
    CP_RB_CNTL,
];

#[test]
fn refuse_live_or_unisolated_cp() {
    for bad in COLD {
        assert_eq!(
            check_registers(|r| u32::from(r == bad), |_, _| panic!(), || true),
            Err(Failure::Busy(bad, 1))
        );
    }
    assert_eq!(
        check_registers(|_| panic!(), |_, _| panic!(), || false),
        Err(Failure::Isolation)
    );
}

#[test]
fn every_cp_readback_and_restore_failure() {
    for bad in 0..=10 {
        let regs = RefCell::new(BTreeMap::new());
        let writes = RefCell::new(Vec::new());
        let res = check_registers(
            |reg| *regs.borrow().get(&reg).unwrap_or(&0),
            |r, v| {
                let mut list = writes.borrow_mut();
                assert!(COLD[3..].contains(&r));
                list.push((r, v));
                regs.borrow_mut()
                    .insert(r, v ^ u32::from(list.len() == bad));
            },
            || true,
        );
        let list = writes.borrow();
        if bad == 0 {
            assert_eq!(res, Ok(()));
            assert_eq!(
                list[..5],
                [
                    (0x830, 0x40030000),
                    (0x831, 0),
                    (0x800, 0x40010000),
                    (0x801, 0),
                    (0x802, 0x0800020c)
                ]
            );
            assert_eq!(list.len(), 10);
            for i in 0..5 {
                assert_eq!(list[9 - i], (list[i].0, 0));
            }
        } else if bad <= 5 {
            assert!(matches!(res, Err(Failure::Readback(..))));
            assert_eq!(list.len(), bad * 2);
        } else {
            assert!(matches!(res, Err(Failure::Restore(..))));
            assert_eq!(list.len(), bad);
        }
        if bad <= 5 {
            assert!(regs.borrow().values().all(|v| *v == 0));
        }
    }
}

#[test]
fn stop_midway_on_loss_of_isolation() {
    let last = Cell::new(0);
    let res = check_registers(
        |r| {
            if r == CP_SQE_INSTR_BASE {
                last.get()
            } else {
                0
            }
        },
        |r, v| {
            assert_eq!(r, CP_SQE_INSTR_BASE);
            last.set(v)
        },
        || last.get() == 0,
    );
    assert_eq!(res, Err(Failure::Isolation));
}

// An independent software walk of exactly the descriptors published by NOX.
fn walk(m: &[u64], va: u64, write: bool) -> Option<usize> {
    if va >> 32 != 0 {
        return None;
    }
    let mut table = BASE;
    for shift in [30, 21, 12] {
        let slot = (table.checked_sub(BASE)? / 8 + ((va >> shift) & 511)) as usize;
        let pte = *m.get(slot)?;
        if pte & 3 != 3 {
            return None;
        }
        table = pte & 0x0000_ffff_ffff_f000;
        if shift == 12 {
            if pte & (1 << 10) == 0 || (write && pte & 128 != 0) {
                return None;
            }
            return Some((table.checked_sub(BASE)? + (va & 4095)) as usize);
        }
    }
    None
}

#[test]
fn real_topaz_firmware_and_pm4_walk() {
    let fw =
        std::path::Path::new("../tapas-mainline-project/staging/firmware/usr/lib/firmware/qcom");
    let zap = fw.join("sm6225/XIAOMI/TAPAS");
    let file = std::fs::read(fw.join("a630_sqe.fw")).unwrap();
    let mdt = std::fs::read(zap.join("a610_zap.mdt")).unwrap();
    let code = std::fs::read(zap.join("a610_zap.b02")).unwrap();
    let mut m = vec![0; BYTES / 8];
    let mut storage = vec![0; BYTES];
    assert_eq!(prepare(BASE, &mut m), Some(4));
    assert!(stage_sqe(BASE, &mut m, &mut storage, &file));
    let scratch = &mut storage[32768..];
    let pa = BASE + 0x18000;
    let plan = stage_zap(&mdt, &code, scratch, pa).unwrap();
    assert_eq!(plan.metadata_bytes, 6860);
    assert_eq!(&scratch[..6860], mdt);
    assert_eq!(&scratch[8192..8192 + 2096], code);
    assert!(scratch[8192 + 2096..12288].iter().all(|v| *v == 0));
    assert!(stage_zap(&mdt, &code[..2095], scratch, pa).is_none());
    assert!(stage_zap(&mdt[..147], &code, scratch, pa).is_none());
    assert!(stage_zap(&mdt, &code, scratch, pa + 1).is_none());
    assert!(stage_zap(&mdt, &code, &mut scratch[..12287], pa).is_none());
    for i in 0..1 << 20 {
        let va = i << 12;
        let expected = if (SQE..SQE + 32768).contains(&va) {
            Some((65536 + va - SQE) as usize)
        } else if (RING..RING + 32768).contains(&va) {
            Some((16384 + va - RING) as usize)
        } else if va == RESULT {
            Some(12288)
        } else {
            None
        };
        assert_eq!(walk(&m, va, false), expected);
        assert_eq!(
            walk(&m, va, true),
            if va == RESULT { expected } else { None }
        );
    }
    let sqe = walk(&m, SQE, false).unwrap() - BYTES;
    assert_eq!(&storage[sqe..sqe + 32500], &file[4..]);
    let ring = walk(&m, RING, false).unwrap() / 8;
    assert_eq!(m[ring] as u32, 0x703d8003);
    let dst = (m[ring] >> 32) | ((m[ring + 1] & 0xffff_ffff) << 32);
    let word = walk(&m, dst, true).unwrap() / 8;
    assert_eq!(m[word], 0);
    m[word] = m[ring + 1] >> 32;
    assert_eq!(m[0x3000 / 8], 0x4e4f5801);
}

#[test]
fn pm4_pattern_round_trip_and_mutations() {
    let mut m = vec![0; BYTES / 8];
    prepare(BASE, &mut m).unwrap();
    assert!(pattern(&mut m));
    for i in 0..PACKET_WORDS {
        let k = 2048 + i / 2;
        let bit = 1 << ((i % 2) * 32);
        m[k] ^= bit;
        assert!(!pattern_valid(&m));
        m[k] ^= bit;
    }
    let mut output = [0u32; 1024];
    let word = |i: usize| {
        let offset = walk(&m, RING + 4 * i as u64, false).unwrap();
        (m[offset / 8] >> ((offset % 8) * 8)) as u32
    };
    let mut i = 0;
    while i < PACKET_WORDS {
        let h = word(i);
        assert_eq!(h >> 28, 7);
        assert_eq!((h >> 16) & 127, 0x3d);
        assert_eq!((h & 0xffff).count_ones() % 2, 1);
        assert_eq!(((h >> 16) & 255).count_ones() % 2, 1);
        let count = (h & 0x7fff) as usize;
        let dst = u64::from(word(i + 1)) | (u64::from(word(i + 2)) << 32);
        for j in 0..count - 2 {
            let addr = walk(&m, dst + 4 * j as u64, true).unwrap();
            let slot = (addr - 12288) / 4;
            assert_eq!(output[slot], 0);
            output[slot] = word(i + 3 + j);
        }
        i += count + 1;
    }
    assert_eq!(i, PACKET_WORDS);
    assert_eq!(output[0], 0x4e4f5801);
    assert_eq!(output[1023], END_VALUE);
    assert!(
        output[1..64]
            .iter()
            .chain(&output[320..1023])
            .all(|&x| x == 0)
    );
    assert_eq!(output[64], 0xffffffff);
    assert_eq!(output[64 + 5 * 16 + 5], 0xff40e0b0);
    assert_eq!(output[64 + 5 * 16 + 6], 0xff182034);
    assert!(output[64..320].iter().all(|v| v >> 24 == 255));
    assert_eq!(m[1536], 0);
}

#[path = "../kernel/src/arch/aarch64/drivers/adreno_zap.rs"]
mod adreno_zap;
#[path = "../kernel/src/arch/aarch64/drivers/qcom_scm_plan.rs"]
mod qcom_scm_plan;
