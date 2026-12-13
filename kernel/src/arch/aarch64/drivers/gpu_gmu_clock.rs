//! SM6225 GMU clock only. The caller has already verified the GCC bus.
//! All offsets passed to the executor are relative to GPUCC.
use super::gpucc_plan::{self as plan, InitialRcg, RcgOperation, offset::*};

#[derive(Debug, PartialEq)]
pub enum Error {
    Power,
    BranchBusy,
    Parent,
    Root(plan::RcgPlanError),
    Timeout(u64, u32),
    Readback,
}

// Fixed Lucid GPLL0, 19.2 MHz XO (sm6225-xiaomi-common.dtsi).
// Require the exact 31.25 multiplier, avoiding rounding a near match.
pub fn parent_hz(l: u32, alpha: u32) -> Result<u32, Error> {
    if (l, alpha) != (31, 0x4000) {
        return Err(Error::Parent);
    }
    Ok(600_000_000)
}

fn wait(
    read: &impl Fn(u64) -> u32,
    delay: &impl Fn(),
    offset: u64,
    ready: impl Fn(u32) -> bool,
) -> Result<u16, Error> {
    for n in 1..=plan::RCG_UPDATE_POLLS {
        let value = read(offset);
        if ready(value) {
            return Ok(n);
        }
        if n == plan::RCG_UPDATE_POLLS {
            return Err(Error::Timeout(offset, value));
        }
        delay();
    }
    unreachable!()
}

pub fn enable(
    hz: u32,
    read: impl Fn(u64) -> u32,
    write: impl Fn(u64, u32),
    delay: impl Fn(),
) -> Result<[u16; 3], Error> {
    let powered = || {
        plan::cx_powered_on(read(CX_GDS_HW_CTRL))
            && plan::gx_powered_on(read(GX_GDSCR))
            && read(GX_CLAMP_IO) & 1 == 0
    };
    if !powered() {
        return Err(Error::Power);
    }
    const OFF: u32 = 1 << 31;
    if read(CX_GMU_CBCR) & (OFF | 1) != OFF {
        return Err(Error::BranchBusy);
    }
    let program = plan::initial_rcg_program(InitialRcg::Gmu200MHz, read(GMU_RCG_CMD), hz)
        .map_err(Error::Root)?;
    let mut polls = [0; 3];
    for op in program.operations() {
        match op {
            RcgOperation::Write {
                offset,
                mask,
                value,
            } => {
                write(offset, (read(offset) & !mask) | (value & mask));
            }
            RcgOperation::WaitUpdateClear { offset } => {
                polls[0] = wait(&read, &delay, offset, plan::rcg_update_complete)?;
                if read(GMU_RCG_CFG) != program.config {
                    return Err(Error::Readback);
                }
            }
            RcgOperation::WaitRootRunning { offset } => {
                polls[1] = wait(&read, &delay, offset, plan::rcg_root_running)?;
            }
        }
    }
    let root_ok = || {
        read(GMU_RCG_CMD) & (plan::RCG_COMMAND_BUSY_MASK | OFF) == plan::RCG_ROOT_ENABLE
            && read(GMU_RCG_CFG) == program.config
    };
    if !powered() || !root_ok() {
        return Err(Error::Readback);
    }
    write(CX_GMU_CBCR, read(CX_GMU_CBCR) | 1);
    polls[2] = wait(&read, &delay, CX_GMU_CBCR, |v| v & OFF == 0)?;
    if !powered() || !root_ok() || read(CX_GMU_CBCR) & (OFF | 1) != 1 {
        return Err(Error::Readback);
    }
    Ok(polls)
}

#[cfg(not(test))]
pub fn probe() {
    use super::super::{
        registers::{
            mmio::{read32, write32},
            sm6225::{GCC_BASE, GPUCC_BASE},
        },
        timer,
    };
    use super::gpu_gcc;
    use crate::fb_println;
    let read = |reg| read32(GPUCC_BASE + reg);
    let dump = || {
        fb_println!(
            "GMU CMD={:#x} CFG={:#x} CX={:#x}",
            read(GMU_RCG_CMD),
            read(GMU_RCG_CFG),
            read(CX_GMU_CBCR)
        )
    };
    let parent = || (read32(GCC_BASE + 4), read32(GCC_BASE + 0x40));
    let (l, alpha) = parent();
    fb_println!("[ .. ] GPLL0 L={:#x} ALPHA={:#x}", l, alpha);
    dump();
    let result = parent_hz(l, alpha).and_then(|hz| {
        if !gpu_gcc::probe().bus_stage_verified() {
            return Err(Error::Parent);
        }
        enable(
            hz,
            read,
            |reg, value| {
                write32(GPUCC_BASE + reg, value);
                unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
            },
            || timer::busy_wait_us(1),
        )
    });
    dump();
    match result {
        Ok(p) if gpu_gcc::probe().bus_stage_verified() && parent() == (l, alpha) => {
            fb_println!("[DONE] GMU clock cfg 200 MHz polls={:?}", p)
        }
        Ok(_) => fb_println!("[STOP] GCC or parent changed"),
        Err(e) => fb_println!("[STOP] GMU clock {:?}", e),
    }
}
