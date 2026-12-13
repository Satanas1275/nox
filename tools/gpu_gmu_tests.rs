#[path = "../kernel/src/arch/aarch64/drivers/gpu_gmu_clock.rs"]
mod gpu_gmu_clock;
#[path = "../kernel/src/arch/aarch64/drivers/gpucc_plan.rs"]
mod gpucc_plan;

use gpu_gmu_clock::{Error, enable, parent_hz};
use gpucc_plan::offset::*;
use std::cell::{Cell, RefCell};

const OFF: u32 = 1 << 31;

#[test]
fn parent_requires_exact_multiplier() {
    assert_eq!(parent_hz(31, 0x4000), Ok(600_000_000));
    assert_eq!(parent_hz(31, 0x4001), Err(Error::Parent));
    assert_eq!(parent_hz(32, 0x4000), Err(Error::Parent));
}

#[test]
fn reject_busy_or_unpowered_before_writes() {
    for bad in [
        CX_GDS_HW_CTRL,
        GX_GDSCR,
        GX_CLAMP_IO,
        CX_GMU_CBCR,
        GMU_RCG_CMD,
    ] {
        assert!(
            enable(
                600_000_000,
                |r| if r == bad {
                    1
                } else if r == GX_CLAMP_IO {
                    0
                } else {
                    OFF
                },
                |_, _| panic!("unexpected write"),
                || panic!()
            )
            .is_err()
        );
    }
}

#[test]
fn successful_sequence_and_each_timeout() {
    for stall in 0..=3 {
        let cmd = Cell::new(OFF);
        let cfg = Cell::new(0);
        let branch = Cell::new(OFF | 0x200);
        let writes = RefCell::new(Vec::new());
        let delays = Cell::new(0);
        let result = enable(
            600_000_000,
            |r| match r {
                CX_GDS_HW_CTRL | GX_GDSCR => OFF,
                GX_CLAMP_IO => 0,
                CX_GMU_CBCR => branch.get(),
                GMU_RCG_CMD => cmd.get(),
                GMU_RCG_CFG => cfg.get(),
                _ => panic!(),
            },
            |r, v| {
                writes.borrow_mut().push((r, v));
                match r {
                    GMU_RCG_CFG => cfg.set(v),
                    GMU_RCG_CMD if v & 1 != 0 => cmd.set(if stall == 1 { v } else { OFF }),
                    GMU_RCG_CMD => cmd.set(if stall == 2 { v } else { 2 }),
                    CX_GMU_CBCR => branch.set(if stall == 3 { v } else { v & !OFF }),
                    _ => panic!(),
                }
            },
            || delays.set(delays.get() + 1),
        );
        let expected = [
            (GMU_RCG_CFG, 0x505),
            (GMU_RCG_CMD, OFF | 1),
            (GMU_RCG_CMD, OFF | 2),
            (CX_GMU_CBCR, OFF | 0x201),
        ];
        if stall == 0 {
            assert_eq!(result, Ok([1, 1, 1]));
            assert_eq!(*writes.borrow(), expected);
        } else {
            assert_eq!(*writes.borrow(), expected[..=stall]);
            assert_eq!(delays.get(), 499);
            assert_eq!(
                result,
                Err(Error::Timeout(expected[stall].0, expected[stall].1))
            );
        }
    }
}

// Start from the GMU register values observed on Topaz. Model a lost
// write at each step, including an ignored request on a skip-halt branch.
#[test]
fn gfx3d_stops_at_each_failed_write() {
    let expected = [
        (GX_GFX3D_RCG_CFG, 0x503),
        (GX_GFX3D_RCG_CMD, OFF | 1),
        (GX_GFX3D_RCG_CMD, OFF | 2),
        (AHB_CBCR, OFF | 0x421),
        (CXO_CBCR, OFF | 0x201),
        (GX_GFX3D_CBCR, OFF | 0x4221),
    ];
    for fault in 0..=expected.len() {
        let regs = RefCell::new(std::collections::HashMap::from([
            (CX_GDS_HW_CTRL, OFF),
            (GX_GDSCR, OFF),
            (GX_CLAMP_IO, 0),
            (GMU_RCG_CMD, 2),
            (GMU_RCG_CFG, 0x505),
            (CX_GMU_CBCR, 0x4221),
            (GX_GFX3D_RCG_CMD, OFF),
            (GX_GFX3D_RCG_CFG, 0),
            (AHB_CBCR, OFF | 0x420),
            (CXO_CBCR, OFF | 0x200),
            (GX_GFX3D_CBCR, OFF | 0x4220),
        ]));
        let writes = RefCell::new(Vec::new());
        let delays = Cell::new(0);
        let result = gpu_gmu_clock::gfx3d(
            600_000_000,
            |r| regs.borrow()[&r],
            |r, v| {
                let i = writes.borrow().len();
                writes.borrow_mut().push((r, v));
                let value = match (r, i == fault) {
                    (GX_GFX3D_RCG_CMD, true) => v,
                    (_, true) => return,
                    (GX_GFX3D_RCG_CMD, false) if v & 1 != 0 => OFF,
                    (GX_GFX3D_RCG_CMD | CXO_CBCR, false) => v & !OFF,
                    _ => v,
                };
                regs.borrow_mut().insert(r, value);
            },
            || delays.set(delays.get() + 1),
        );
        if fault == expected.len() {
            assert_eq!(result, Ok([1, 1, 1]));
            assert_eq!(delays.get(), 10);
            assert_eq!(*writes.borrow(), expected);
        } else {
            assert!(result.is_err());
            assert_eq!(*writes.borrow(), expected[..=fault.max(1)]);
            if fault == 4 {
                assert_eq!(delays.get(), 509);
            }
        }
    }
}

#[test]
fn gfx3d_requires_live_gmu() {
    let result = gpu_gmu_clock::gfx3d(
        600_000_000,
        |reg| match reg {
            CX_GDS_HW_CTRL | GX_GDSCR => OFF,
            GX_CLAMP_IO => 0,
            GMU_RCG_CMD => 2,
            GMU_RCG_CFG => 0x505,
            CX_GMU_CBCR => OFF | 0x4221,
            _ => panic!(),
        },
        |_, _| panic!(),
        || panic!(),
    );
    assert!(result.is_err());
}
