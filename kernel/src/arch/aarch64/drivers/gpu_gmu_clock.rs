//! SM6225 GMU and optional GFX3D clocks. The caller has already verified the GCC bus.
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

const OFF: u32 = 1 << 31;

fn powered(read: &impl Fn(u64) -> u32) -> bool {
    plan::cx_powered_on(read(CX_GDS_HW_CTRL))
        && plan::gx_powered_on(read(GX_GDSCR))
        && read(GX_CLAMP_IO) & 1 == 0
}

fn root_ok(read: &impl Fn(u64) -> u32, kind: InitialRcg, cfg: u32) -> bool {
    read(kind.command_offset()) & (plan::RCG_COMMAND_BUSY_MASK | OFF) == plan::RCG_ROOT_ENABLE
        && read(kind.config_offset()) == cfg
}

fn start_root(
    kind: InitialRcg,
    hz: u32,
    read: &impl Fn(u64) -> u32,
    write: &impl Fn(u64, u32),
    delay: &impl Fn(),
) -> Result<[u16; 3], Error> {
    let program =
        plan::initial_rcg_program(kind, read(kind.command_offset()), hz).map_err(Error::Root)?;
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
                polls[0] = wait(read, delay, offset, plan::rcg_update_complete)?;
                if read(kind.config_offset()) != program.config {
                    return Err(Error::Readback);
                }
            }
            RcgOperation::WaitRootRunning { offset } => {
                polls[1] = wait(read, delay, offset, plan::rcg_root_running)?;
            }
        }
    }

    if !powered(read) || !root_ok(read, kind, program.config) {
        return Err(Error::Readback);
    }
    Ok(polls)
}

pub fn enable(
    hz: u32,
    read: impl Fn(u64) -> u32,
    write: impl Fn(u64, u32),
    delay: impl Fn(),
) -> Result<[u16; 3], Error> {
    if !powered(&read) {
        return Err(Error::Power);
    }

    if read(CX_GMU_CBCR) & (OFF | 1) != OFF {
        return Err(Error::BranchBusy);
    }
    let mut polls = start_root(InitialRcg::Gmu200MHz, hz, &read, &write, &delay)?;
    write(CX_GMU_CBCR, read(CX_GMU_CBCR) | 1);
    polls[2] = wait(&read, &delay, CX_GMU_CBCR, |v| v & OFF == 0)?;
    if !powered(&read)
        || !root_ok(&read, InitialRcg::Gmu200MHz, 0x505)
        || read(CX_GMU_CBCR) & (OFF | 1) != 1
    {
        return Err(Error::Readback);
    }
    Ok(polls)
}

#[cfg(any(test, feature = "rpm_gpu_gfx3d_probe"))]
pub fn gfx3d(
    hz: u32,
    read: impl Fn(u64) -> u32,
    write: impl Fn(u64, u32),
    delay: impl Fn(),
) -> Result<[u16; 3], Error> {
    let ready = || {
        powered(&read)
            && root_ok(&read, InitialRcg::Gmu200MHz, 0x505)
            && read(CX_GMU_CBCR) & (OFF | 1) == 1
    };
    if !ready() {
        return Err(Error::Power);
    }
    if read(GX_GFX3D_CBCR) & 1 != 0 {
        return Err(Error::BranchBusy);
    }
    let kind = InitialRcg::Gfx3d300MHzGpll0;
    let mut polls = start_root(kind, hz, &read, &write, &delay)?;
    if !ready() {
        return Err(Error::Readback);
    }
    // gcc-sm6225 GPU bus prerequisites are already live. Follow gpucc-sm6225
    // branch semantics: AHB delay, CXO halt poll, GX skip halt check.
    let request = |reg| {
        let old = read(reg);
        if old & 1 == 0 {
            write(reg, old | 1);
        }
    };
    request(AHB_CBCR);
    for _ in 0..10 {
        delay();
    }
    if read(AHB_CBCR) & 1 == 0 {
        return Err(Error::Readback);
    }
    request(CXO_CBCR);
    polls[2] = wait(&read, &delay, CXO_CBCR, |v| v & (OFF | 1) == 1)?;
    let interfaces = || {
        ready()
            && root_ok(&read, kind, 0x503)
            && read(AHB_CBCR) & 1 != 0
            && read(CXO_CBCR) & (OFF | 1) == 1
    };
    if !interfaces() {
        return Err(Error::Readback);
    }
    request(GX_GFX3D_CBCR);
    if !interfaces() || read(GX_GFX3D_CBCR) & 1 == 0 {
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
    let write = |reg, value| {
        write32(GPUCC_BASE + reg, value);
        unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
    };
    let delay = || timer::busy_wait_us(1);
    let valid = || gpu_gcc::probe().bus_stage_verified() && parent() == (l, alpha);
    let result = parent_hz(l, alpha).and_then(|hz| {
        if !valid() {
            return Err(Error::Parent);
        }
        enable(hz, read, write, delay)
    });
    dump();
    match result {
        Ok(p) if valid() => {
            fb_println!("[DONE] GMU clock cfg 200 MHz polls={:?}", p);
            #[cfg(feature = "rpm_gpu_gfx3d_probe")]
            {
                let show = || {
                    fb_println!(
                        "GFX CMD={:#x} CFG={:#x} GX={:#x}",
                        read(GX_GFX3D_RCG_CMD),
                        read(GX_GFX3D_RCG_CFG),
                        read(GX_GFX3D_CBCR)
                    );
                    fb_println!("AHB={:#x} CXO={:#x}", read(AHB_CBCR), read(CXO_CBCR));
                };
                show();
                let result = parent_hz(l, alpha).and_then(|hz| {
                    if !valid() {
                        return Err(Error::Parent);
                    }
                    gfx3d(hz, read, write, delay)
                });
                show();
                match result {
                    Ok(p) if valid() => {
                        fb_println!("[DONE] GFX root 300 MHz cfg, GX requested, polls={:?}", p);
                        #[cfg(feature = "rpm_gpu_adreno_probe")]
                        super::adreno_probe::probe();
                    }
                    Ok(_) => fb_println!("[STOP] GCC or parent changed"),
                    Err(e) => fb_println!("[STOP] GFX {:?}", e),
                }
            }
        }
        Ok(_) => fb_println!("[STOP] GCC or parent changed"),
        Err(e) => fb_println!("[STOP] GMU clock {:?}", e),
    }
}
