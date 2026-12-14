//! Topaz preflight before any command submission. Keep all SMRs invalid
//! during CP register testing. Never write SQE control or a ring pointer.
use super::{adreno_hw_plan as hw, adreno_mdt as mdt, adreno_vm as vm, adreno_zap_plan as zap};
use hw::*;

pub const SQE: u64 = 0x4003_0000;

/// Validate both pieces of the Topaz split image and stage them outside
/// GPU mappings. No access to reserved memory and no secure-world calls.
pub fn stage_zap(
    metadata: &[u8],
    segment: &[u8],
    scratch: &mut [u8],
    pa: u64,
) -> Option<zap::ZapPlan> {
    let image = mdt::Image::parse(metadata).ok()?;
    let (header, hash) = image.packed_metadata().ok()?;
    let layout = image
        .load_plan(zap::ZAP_REGION_BASE, zap::ZAP_REGION_BYTES)
        .ok()?;
    if !image.is_split()
        || image.entry() != 0x5000
        || image.headers().len() != 3
        || header.len() != 148
        || hash.len() != 6712
        || metadata.len() != header.len() + hash.len()
        || !layout.relocatable
        || layout.load_size != 4096
        || image.headers().iter().filter(|h| h.is_loadable()).count() != 1
        || layout.destination(&image, 2, zap::ZAP_REGION_BASE) != Some(zap::ZAP_REGION_BASE)
        || image.segment_source(2).ok()?
            != (mdt::SegmentSource::External {
                index: 2,
                size: 2096,
            })
        || segment.len() != 2096
        || scratch.len() < 12288
        || pa & 4095 != 0
        || pa.checked_add(12288)? > 1 << 32
    {
        return None;
    }
    let plan = zap::ZapPlan::new(pa, metadata.len(), layout.load_size).ok()?;
    scratch[..12288].fill(0);
    scratch[..metadata.len()].copy_from_slice(metadata);
    scratch[8192..8192 + segment.len()].copy_from_slice(segment);
    Some(plan)
}

#[derive(Debug, PartialEq)]
pub enum Failure {
    Busy(u32, u32),
    Isolation,
    Readback(u32, u32),
    Restore(u32, u32),
}

fn idle(read: &impl Fn(u32) -> u32, isolated: &impl Fn() -> bool) -> Result<(), Failure> {
    if !isolated() {
        return Err(Failure::Isolation);
    }
    for reg in [CP_SQE_CNTL, CP_RB_RPTR, CP_RB_WPTR] {
        let v = read(reg);
        if v != 0 {
            return Err(Failure::Busy(reg, v));
        }
    }
    Ok(())
}

/// Require cold zero registers, write Linux's address/control sequence,
/// verify each field and undo in reverse order while CP remains idle.
pub fn check_registers(
    read: impl Fn(u32) -> u32,
    write: impl Fn(u32, u32),
    isolated: impl Fn() -> bool,
) -> Result<(), Failure> {
    let plan = RingPlan::new(vm::RING, None, false).unwrap();
    let ring = plan.register_writes();
    let ops = [
        RegisterWrite {
            register: CP_SQE_INSTR_BASE,
            value: SQE as u32,
        },
        RegisterWrite {
            register: CP_SQE_INSTR_BASE_HI,
            value: (SQE >> 32) as u32,
        },
        ring.as_slice()[0],
        ring.as_slice()[1],
        ring.as_slice()[2],
    ];
    idle(&read, &isolated)?;
    for op in ops {
        let v = read(op.register);
        if v != 0 {
            return Err(Failure::Busy(op.register, v));
        }
    }
    let mut done = 0;
    let mut result = Ok(());
    for op in ops {
        idle(&read, &isolated)?;
        write(op.register, op.value);
        done += 1;
        let got = read(op.register);
        if got != op.value {
            result = Err(Failure::Readback(op.register, got));
            break;
        }
    }
    if result.is_ok() {
        for op in ops {
            let got = read(op.register);
            if got != op.value {
                result = Err(Failure::Readback(op.register, got));
                break;
            }
        }
    }
    for op in ops[..done].iter().rev() {
        idle(&read, &isolated)?;
        write(op.register, 0);
        let got = read(op.register);
        if got != 0 {
            return Err(Failure::Restore(op.register, got));
        }
    }
    idle(&read, &isolated)?;
    result
}

// A small, bounded memory-write workload for future submission. A leading
// marker is already installed by vm::prepare. Keep the end marker separate
// from the pixels so partial writes cannot be mistaken for completion.
pub const SIDE: usize = 16;
pub const PIXELS: u64 = vm::RESULT + 256;
pub const END: u64 = vm::RESULT + 4092;
pub const END_VALUE: u32 = 0x4e4f5802;
const EXTRA: usize = SIDE * (3 + SIDE) + 4;
pub const PACKET_WORDS: usize = 4 + EXTRA;

fn pixel(x: usize, y: usize) -> u32 {
    if x == 0 || y == 0 || x == SIDE - 1 || y == SIDE - 1 {
        0xffffffff
    } else if x == 3 || x == 12 || x == y {
        0xff40e0b0
    } else {
        0xff182034
    }
}

/// Append row writes using the normal PM4 encoder, then validate the exact
/// stream in its final location. Never touch the output page on the CPU.
pub fn pattern(memory: &mut [u64]) -> bool {
    let mut packet = [0u32; EXTRA];
    let mut encoder = super::adreno_pm4::Encoder::new(&mut packet);
    for y in 0..SIDE {
        let row: [u32; SIDE] = core::array::from_fn(|x| pixel(x, y));
        if encoder
            .memory_write(PIXELS + (4 * SIDE * y) as u64, &row)
            .is_err()
        {
            return false;
        }
    }
    if encoder.memory_write(END, &[END_VALUE]).is_err() || encoder.len() != EXTRA {
        return false;
    }
    let Some(ring) = memory.get_mut(2048..2048 + PACKET_WORDS / 2) else {
        return false;
    };
    for (dst, pair) in ring[2..].iter_mut().zip(packet.chunks_exact(2)) {
        *dst = u64::from(pair[0]) | (u64::from(pair[1]) << 32);
    }
    pattern_valid(memory)
}

pub fn pattern_valid(memory: &[u64]) -> bool {
    let Some(ring) = memory.get(2048..2048 + PACKET_WORDS / 2) else {
        return false;
    };
    let word = |i: usize| (ring[i / 2] >> ((i % 2) * 32)) as u32;
    if memory[1536..2048].iter().any(|&v| v != 0)
        || ring[0] != (vm::RESULT << 32) | 0x703d8003
        || ring[1] != 0x4e4f580100000000
    {
        return false;
    }
    for y in 0..SIDE {
        let i = 4 + y * (3 + SIDE);
        if word(i) != 0x703d8012
            || word(i + 1) != PIXELS as u32 + (4 * SIDE * y) as u32
            || word(i + 2) != 0
            || (0..SIDE).any(|x| word(i + 3 + x) != pixel(x, y))
        {
            return false;
        }
    }
    let i = PACKET_WORDS - 4;
    word(i) == 0x703d8003
        && word(i + 1) == END as u32
        && word(i + 2) == 0
        && word(i + 3) == END_VALUE
}

#[cfg(not(test))]
pub fn probe(isolated: impl Fn() -> bool) -> bool {
    use super::super::registers::mmio::{read32, write32};
    use crate::fb_println;
    let addr = |word| 0x0590_0000u64 + hw::mmio_offset(word).unwrap() as u64;
    fb_println!("[ .. ] CP cold register test. No start");
    let result = check_registers(
        |r| read32(addr(r)),
        |r, v| {
            fb_println!("CP word {:#x} write {:#x}", r, v);
            write32(addr(r), v);
            unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
        },
        isolated,
    );
    match result {
        Ok(()) => {
            fb_println!("[ OK ] CP bases and control restored");
            true
        }
        Err(e) => {
            fb_println!("[STOP] CP {:?}", e);
            false
        }
    }
}
