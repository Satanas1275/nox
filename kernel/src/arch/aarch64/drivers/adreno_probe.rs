//! First read-only access to the Adreno 610 core after clock bring-up.
//! The last printed register identifies a stalled MMIO transaction.
use super::super::{registers::mmio::read32, timer};
use super::adreno_hw_plan::{self as plan, CoreRead};
use crate::fb_println;

pub fn probe() {
    fb_println!("[ .. ] Adreno core reads only");
    let result = plan::sample_core(
        |reg| {
            let addr = reg.address();
            #[cfg(feature = "rpm_gpu_cb0_probe")]
            if reg == CoreRead::ReadPointer {
                fb_println!(
                    "RPTR word={:#x} byte offset={}",
                    (addr - 0x05900000) / 4,
                    addr - 0x05900000
                );
            }
            fb_println!("[ RD ] {:?} {:#x}", reg, addr);
            let value = read32(addr);
            unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
            fb_println!("       {:#010x}", value);
            value
        },
        || timer::busy_wait_us(100),
    );
    match result {
        Ok(delta) => {
            fb_println!("[DONE] CP counter advanced by {}", delta);
            #[cfg(feature = "rpm_gpu_smmu_probe")]
            super::adreno_smmu_probe::probe();
        }
        Err(CoreRead::Counter) => fb_println!("[STOP] CP counter inconclusive"),
        Err(reg) => fb_println!("[STOP] Invalid read {:?}", reg),
    }
}
