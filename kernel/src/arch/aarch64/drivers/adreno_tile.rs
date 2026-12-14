//! Fixed CP memory writes shared by cold preflight and live submission.
use super::vm;
pub const SIDE: usize = 16;
pub const PIXELS: u64 = vm::RESULT + 256;
pub const END: u64 = vm::RESULT + 4092;
pub const END_VALUE: u32 = 0x4e4f5802;
pub const EXTRA: usize = SIDE * (3 + SIDE) + 4;
pub fn pixel(x: usize, y: usize) -> u32 {
    if x == 0 || y == 0 || x == SIDE - 1 || y == SIDE - 1 {
        0xffffffff
    } else if x == 3 || x == 12 || x == y {
        0xff40e0b0
    } else {
        0xff182034
    }
}

pub fn encode(packet: &mut [u32; EXTRA]) -> bool {
    let mut encoder = super::super::adreno_pm4::Encoder::new(packet);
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
    true
}
