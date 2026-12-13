#[path = "../kernel/src/arch/aarch64/drivers/adreno_hw_plan.rs"]
mod adreno_hw_plan;
#[path = "../kernel/src/arch/aarch64/drivers/adreno_pm4.rs"]
mod adreno_pm4;
#[path = "../kernel/src/arch/aarch64/drivers/adreno_vm.rs"]
mod adreno_vm;
use adreno_vm::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
const BASE: u64 = 0x88000000;

#[test]
fn walk_all_pages_and_check_permissions() {
    let mut m = vec![u64::MAX; BYTES / 8];
    assert_eq!(prepare(BASE, &mut m), Some(4));
    let walk = |va: u64| {
        let mut table = BASE;
        for shift in [30, 21, 12] {
            let slot = ((table - BASE) / 8 + ((va >> shift) & 511)) as usize;
            let pte = m[slot];
            if pte & 3 != 3 {
                return None;
            }
            table = pte & 0xfffff000;
            if shift == 12 {
                assert_eq!(pte >> 53, 3);
                return Some((table, pte & 128 == 0));
            }
        }
        None
    };
    for page in 0..(1u64 << 20) {
        let va = page << 12;
        let expected = if (RING..RING + 32768).contains(&va) {
            Some((BASE + 0x4000 + va - RING, false))
        } else if va == RESULT {
            Some((BASE + 0x3000, true))
        } else {
            None
        };
        assert_eq!(walk(va), expected);
    }
    for i in [1, 512, 1025, 1040, 1056, 1536, 2048, 2049] {
        m[i] ^= 1;
        assert!(!verify(BASE, &m));
        m[i] ^= 1;
    }
}

#[test]
fn invalid_allocations() {
    let mut m = vec![0; BYTES / 8];
    for base in [0, BASE + 1, 0xffff1000, u64::MAX - 4095] {
        assert_eq!(prepare(base, &mut m), None);
    }
    assert_eq!(prepare(BASE, &mut m[1..]), None);
}

#[test]
fn exact_write_scope_and_readback_failures() {
    let order = [
        0x1800, 0x1000, 0x8010, 0x8030, 0x8020, 0x8028, 0x8038, 0x803c, 0x8610, 0x87f0, 0x8000,
    ];
    for corrupt in [
        0x1800, 0x1000, 0x8010, 0x8030, 0x8020, 0x8028, 0x8038, 0x803c, 0x8000, 0,
    ] {
        let regs = RefCell::new(HashMap::new());
        let writes = RefCell::new(Vec::new());
        let res = configure(
            BASE,
            |reg| *regs.borrow().get(&reg).unwrap_or(&0),
            |reg, val| {
                writes.borrow_mut().push(reg);
                let diff = if reg == corrupt {
                    if reg == 0x1000 { 1 << 16 } else { 1 }
                } else {
                    0
                };
                regs.borrow_mut().insert(reg, val ^ diff);
            },
            || panic!(),
        );
        if corrupt == 0 {
            assert_eq!(res, Ok(1));
            assert_eq!(*writes.borrow(), order);
            assert_eq!(regs.borrow()[&0x8020], BASE | (1 << 48));
        } else {
            assert!(matches!(res,Err(Error::Readback(r,_)) if r==corrupt));
            assert_eq!(writes.borrow().last(), Some(&corrupt));
        }
    }
}

#[test]
fn reject_busy_and_timeout_before_enable() {
    for bad in [CB, 0x1000, 0x1800, 0x48, CB + 0x58, CB + 0x7f4] {
        assert_eq!(
            configure(BASE, |r| u64::from(r == bad), |_, _| panic!(), || panic!()),
            Err(Error::Busy)
        );
    }
    let regs = RefCell::new(HashMap::new());
    let delays = Cell::new(0);
    let res = configure(
        BASE,
        |r| *regs.borrow().get(&r).unwrap_or(&0),
        |r, v| {
            assert_ne!(r, CB);
            regs.borrow_mut().insert(r, v);
            if r == CB + 0x7f0 {
                regs.borrow_mut().insert(CB + 0x7f4, 1);
            }
        },
        || delays.set(delays.get() + 1),
    );
    assert_eq!(res, Err(Error::SyncTimeout));
    assert_eq!(delays.get(), 499);
}

#[test]
fn topaz_format_transition_and_real_faults() {
    for format in [0, 0x200, 0x400, 0x600] {
        assert!(fsr_clean(format));
        for bit in (1..=8).chain([30, 31]) {
            assert!(!fsr_clean(format | 1 << bit));
        }
    }
    for fsr in [0x400, 0x402, 0x408, 0x40000400] {
        let regs = RefCell::new(HashMap::from([(CB, 0x2041650c)]));
        let result = configure(
            0x700bf000,
            |r| *regs.borrow().get(&r).unwrap_or(&0),
            |r, v| {
                let mut m = regs.borrow_mut();
                m.insert(r, v);
                if r == 0x1800 {
                    m.insert(CB + 0x58, fsr);
                }
            },
            || panic!(),
        );
        if fsr == 0x400 {
            assert_eq!(result, Ok(1));
            assert_eq!(regs.borrow()[&CB], 0x1007);
        } else {
            assert_eq!(result, Err(Error::Fault));
            assert!(!regs.borrow().contains_key(&0x8610));
        }
    }
}

#[test]
fn route_lifecycle_and_dropped_writes() {
    for fail in 0..=6 {
        let regs = RefCell::new(HashMap::from([
            (0, 0x00200406),
            (CB, 0x1007),
            (CB + 0x20, BASE | (1 << 48)),
            (CB + 0x58, 0x400),
            (0x1000, 0x1f300),
            (0x1800, 1),
            (0xc00, 0x002e60ff),
        ]));
        if fail == 6 {
            regs.borrow_mut().insert(0x804, 0x80000002);
        }
        let writes = RefCell::new(Vec::new());
        let res = route_test(
            BASE,
            |r| *regs.borrow().get(&r).unwrap_or(&0),
            |r, v| {
                let mut w = writes.borrow_mut();
                w.push((r, v));
                if w.len() != fail {
                    regs.borrow_mut().insert(r, v);
                }
            },
            || {
                assert_eq!(regs.borrow()[&0x800], 0x80010000);
                if fail == 5 {
                    regs.borrow_mut().insert(CB + 0x58, 0x402);
                }
            },
        );
        let w = writes.borrow();
        match fail {
            0 => {
                assert_eq!(res, Ok(()));
                assert_eq!(
                    *w,
                    [
                        (0xc00, 0x2c6000),
                        (0x800, 0x80010000),
                        (0x800, 0),
                        (0xc00, 0x2e60ff)
                    ]
                );
            }
            1 => {
                assert!(matches!(res, Err(RouteError::Target(_))));
                assert!(w.iter().all(|(r, _)| *r == 0xc00));
            }
            2 => assert_eq!(res, Err(RouteError::Match(0))),
            3 => {
                assert!(matches!(res, Err(RouteError::Detach(_))));
                assert_eq!(w.len(), 3);
            }
            4 => assert!(matches!(res, Err(RouteError::Restore(_)))),
            5 => assert_eq!(res, Err(RouteError::Fault)),
            _ => {
                assert_eq!(res, Err(RouteError::Preconditions));
                assert!(w.is_empty());
            }
        }
        if fail != 3 && fail != 4 {
            assert_eq!(regs.borrow()[&0xc00], 0x2e60ff);
            assert_eq!(*regs.borrow().get(&0x800).unwrap_or(&0), 0);
        }
    }
}
