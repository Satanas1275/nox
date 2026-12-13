//! Exercise the real bus executor against a per-test GCC register bank.
mod registers {
    pub mod sm6225 {
        pub const GCC_BASE: u64 = 0x0140_0000;
    }
    pub mod mmio {
        use super::sm6225::GCC_BASE;
        use crate::drivers::gpu_gcc_plan::offset::*;
        use std::{cell::RefCell, collections::HashMap};

        #[derive(Default)]
        pub struct Bank {
            pub values: HashMap<u64, u32>,
            pub writes: Vec<u64>,
            pub waits: Vec<u64>,
            pub lose_lock: bool,
        }

        thread_local! {
            pub static BANK: RefCell<Bank> = RefCell::new(Bank {
                values: HashMap::from([(GPLL0_MODE, 0xd0118005), (GPLL0_ENABLE, 1),
                    (BIMC_GPU_AXI, 0x80000000), (GPU_MEMNOC_GFX, 0x80004221)]),
                ..Bank::default()
            });
        }

        pub fn read32(address: u64) -> u32 {
            BANK.with_borrow(|b| b.values.get(&(address - GCC_BASE)).copied().unwrap_or(0))
        }

        pub fn write32(address: u64, value: u32) {
            BANK.with_borrow_mut(|b| {
                let offset = address - GCC_BASE;
                b.writes.push(offset);
                b.values.insert(offset, value);
                if b.lose_lock && offset == GPU_SNOC_DVM_GFX {
                    b.values.insert(GPLL0_MODE, 0x50118005);
                }
            });
        }
    }
}

mod timer {
    pub fn busy_wait_us(us: u64) {
        crate::registers::mmio::BANK.with_borrow_mut(|b| b.waits.push(us));
    }
}

#[path = "../kernel/src/arch/aarch64/drivers"]
mod drivers {
    pub mod gpu_gcc;
    pub mod gpu_gcc_bus;
    pub mod gpu_gcc_plan;
}

use drivers::{
    gpu_gcc::probe,
    gpu_gcc_bus::{BusError, enable},
    gpu_gcc_plan::offset::*,
};
use registers::mmio::BANK;

#[test]
fn physical_memnoc_timeout_skips_snoc() {
    assert_eq!(
        enable(probe()),
        Err(BusError::PollTimeout {
            offset: GPU_MEMNOC_GFX,
            observed: 0x80004221
        })
    );
    BANK.with_borrow(|b| {
        assert_eq!(b.writes, [GPU_GPLL0_ENABLE, BIMC_GPU_AXI, GPU_MEMNOC_GFX]);
        assert_eq!(&b.waits[..2], &[10, 10]);
        assert_eq!(b.waits[2..], [1; 199]);
    });
}

#[test]
fn both_branches_running_preserves_other_bits() {
    BANK.with_borrow_mut(|b| {
        b.values.insert(GPU_MEMNOC_GFX, 0x4220);
    });
    let r = enable(probe()).unwrap();
    assert_eq!((r.memnoc_polls, r.snoc_polls), (1, 1));
    assert_eq!(r.after.gpu_memnoc_gfx, 0x4221);
    assert_eq!(r.after.bimc_gpu_axi, 0x80000001);
}

#[test]
fn pll_lock_lost_during_snoc_fails_final_check() {
    BANK.with_borrow_mut(|b| {
        b.values.insert(GPU_MEMNOC_GFX, 1);
        b.lose_lock = true;
    });
    assert_eq!(enable(probe()), Err(BusError::FinalVerification));
}
