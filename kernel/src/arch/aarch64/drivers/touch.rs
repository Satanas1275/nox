//! Xiaomi Topaz FocalTech touchscreen over GENI I2C (QUP0 SE2).
//!
//! The ABL must already have loaded the GENI I2C firmware. This driver only
//! votes the SE clock, configures TLMM and performs bounded FIFO transfers.
//! Hardware register information comes from the Topaz DTB and TopazTouch.

use core::sync::atomic::{AtomicBool, Ordering};

const SE: usize = 0x04a8_8000;
const GCC: usize = 0x0140_0000;
const TLMM_WEST: usize = 0x0050_0000;
const TLMM_EAST: usize = 0x00d0_0000;
const GCC_QUP_VOTE: usize = 0x7900c;
const GCC_QUP0_S2_RCG: usize = 0x1f3a8;

const SE_CTRL: usize = 0x20;
const SE_OUTPUT: usize = 0x24;
const SE_CGC: usize = 0x28;
const SE_STATUS: usize = 0x40;
const SE_MCLK: usize = 0x48;
const SE_FW_REV: usize = 0x68;
const SE_CLK_SEL: usize = 0x7c;
const SE_BYTE_GRAN: usize = 0x254;
const SE_DMA_MODE: usize = 0x258;
const SE_TX_PACK0: usize = 0x260;
const SE_TX_PACK1: usize = 0x264;
const SE_TX_LEN: usize = 0x26c;
const SE_RX_LEN: usize = 0x270;
const SE_SCL: usize = 0x278;
const SE_RX_PACK0: usize = 0x284;
const SE_RX_PACK1: usize = 0x288;
const SE_CMD: usize = 0x600;
const SE_CMD_CTRL: usize = 0x604;
const SE_IRQ_STATUS: usize = 0x610;
const SE_IRQ_EN: usize = 0x614;
const SE_IRQ_CLEAR: usize = 0x618;
const SE_S_IRQ_CLEAR: usize = 0x648;
const SE_TX_FIFO: usize = 0x700;
const SE_RX_FIFO: usize = 0x780;
const SE_TX_FIFO_STAT: usize = 0x800;
const SE_RX_FIFO_STAT: usize = 0x804;
const SE_RX_WM: usize = 0x810;
const SE_RX_RFR_WM: usize = 0x814;
const SE_DMA_TX_CLR: usize = 0xc44;
const SE_DMA_RX_CLR: usize = 0xd44;
const SE_GSI_EN: usize = 0xe18;
const SE_IRQ_EN_ALL: usize = 0xe1c;
const SE_HW_PARAM: usize = 0xe24;

const M_CMD_ACTIVE: u32 = 1 << 0;
const M_CMD_ABORT: u32 = 1 << 1;
const M_CMD_CANCEL: u32 = 1 << 2;
const M_CMD_DONE: u32 = 1 << 0;
const M_CMD_OVERRUN: u32 = 1 << 1;
const M_ILLEGAL_CMD: u32 = 1 << 2;
const M_CMD_FAILURE: u32 = 1 << 3;
const M_CMD_CANCEL_EN: u32 = 1 << 4;
const M_CMD_ABORT_EN: u32 = 1 << 5;
const M_GP_IRQ_1: u32 = 1 << 10;
const M_GP_IRQ_3: u32 = 1 << 12;
const M_GP_IRQ_4: u32 = 1 << 13;
const M_RX_FIFO_WM: u32 = 1 << 26;
const M_RX_FIFO_LAST: u32 = 1 << 27;
const M_I2C_ERR: u32 = M_CMD_OVERRUN
    | M_ILLEGAL_CMD
    | M_CMD_FAILURE
    | M_CMD_ABORT_EN
    | M_GP_IRQ_1
    | M_GP_IRQ_3
    | M_GP_IRQ_4;

const FT_ADDRESS: u8 = 0x38;
const FT_CHIP_ID: u8 = 0xa3;
const FRAME_LEN: usize = 3 + 6 * 10;
const TIMEOUT_US: u64 = 25_000;

static READY: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TouchError {
    NotReady,
    ClockTimeout,
    WrongProtocol,
    ControllerBusy,
    TransferTimeout,
    Nack,
    BusError,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Contact {
    pub x: u16,
    pub y: u16,
}

fn read(address: usize) -> u32 {
    unsafe { core::ptr::read_volatile(address as *const u32) }
}

fn write(address: usize, value: u32) {
    unsafe { core::ptr::write_volatile(address as *mut u32, value) }
}

fn counter() -> u64 {
    let value: u64;
    unsafe { core::arch::asm!("mrs {value}, cntpct_el0", value = out(reg) value, options(nostack)) };
    value
}

fn wait_us(us: u64) {
    let frequency: u64;
    unsafe { core::arch::asm!("mrs {value}, cntfrq_el0", value = out(reg) frequency, options(nostack)) };
    let ticks = us.saturating_mul(frequency.max(1)) / 1_000_000;
    let start = counter();
    while counter().wrapping_sub(start) < ticks {
        core::hint::spin_loop();
    }
}

fn timeout(start: u64) -> bool {
    let frequency: u64;
    unsafe { core::arch::asm!("mrs {value}, cntfrq_el0", value = out(reg) frequency, options(nostack)) };
    counter().wrapping_sub(start) >= TIMEOUT_US.saturating_mul(frequency.max(1)) / 1_000_000
}

fn wait_clear(address: usize, mask: u32) -> Result<(), TouchError> {
    let start = counter();
    while read(address) & mask != 0 {
        if timeout(start) {
            return Err(TouchError::ClockTimeout);
        }
        core::hint::spin_loop();
    }
    Ok(())
}

fn gpio(tile: usize, pin: u32, function: u32, pull: u32, drive: u32, output: bool, high: bool) {
    let config = tile + pin as usize * 0x1000;
    if output {
        write(config + 4, (read(config + 4) & !2) | if high { 2 } else { 0 });
    }
    let value = (read(config) & !0x3ff)
        | (function << 2)
        | pull
        | (drive << 6)
        | if output { 0x200 } else { 0 };
    write(config, value);
}

fn configure_clock() -> Result<(), TouchError> {
    // Preserve votes belonging to other QUP clients. XO / 1 gives 19.2 MHz.
    write(GCC + GCC_QUP_VOTE, read(GCC + GCC_QUP_VOTE) | 0x13c0);
    write(GCC + GCC_QUP0_S2_RCG + 4, 1);
    write(
        GCC + GCC_QUP0_S2_RCG,
        read(GCC + GCC_QUP0_S2_RCG) | 1,
    );
    wait_clear(GCC + GCC_QUP0_S2_RCG, 1)?;
    wait_clear(GCC + GCC_QUP0_S2_RCG - 4, 1 << 31)
}

fn clear_irq() {
    write(SE + SE_GSI_EN, 0);
    write(SE + SE_IRQ_CLEAR, u32::MAX);
    write(SE + SE_S_IRQ_CLEAR, u32::MAX);
    write(SE + SE_DMA_TX_CLR, u32::MAX);
    write(SE + SE_DMA_RX_CLR, u32::MAX);
}

fn configure_packing() {
    let mut entries = [0u32; 4];
    let mut index = 7u32;
    for (number, entry) in entries.iter_mut().enumerate() {
        *entry = (index << 5) | (1 << 4) | (7 << 1);
        index = ((number as u32 + 1) * 8) + 7;
    }
    entries[3] |= 1;
    let pack0 = entries[0] | (entries[1] << 10);
    let pack1 = entries[2] | (entries[3] << 10);
    write(SE + SE_TX_PACK0, pack0);
    write(SE + SE_TX_PACK1, pack1);
    write(SE + SE_RX_PACK0, pack0);
    write(SE + SE_RX_PACK1, pack1);
    write(SE + SE_BYTE_GRAN, 0);
}

fn configure_geni() -> Result<(), TouchError> {
    if ((read(SE + SE_FW_REV) >> 8) & 0xff) != 3 {
        return Err(TouchError::WrongProtocol);
    }
    if read(SE + SE_STATUS) & 0x1001 != 0 {
        return Err(TouchError::ControllerBusy);
    }
    clear_irq();
    write(SE + SE_CGC, read(SE + SE_CGC) | 0x7f);
    write(SE + SE_OUTPUT, 0x7f);
    write(SE + SE_CTRL, 1);
    write(SE + SE_IRQ_EN_ALL, read(SE + SE_IRQ_EN_ALL) | (1 << 2) | (1 << 3));
    write(SE + SE_DMA_MODE, read(SE + SE_DMA_MODE) & !1);
    let depth = ((read(SE + SE_HW_PARAM) >> 16) & 0x3f).max(1);
    write(SE + SE_RX_WM, depth - 1);
    write(SE + SE_RX_RFR_WM, depth);
    write(
        SE + SE_IRQ_EN,
        read(SE + SE_IRQ_EN) | M_CMD_DONE | M_I2C_ERR | M_RX_FIFO_WM | M_RX_FIFO_LAST,
    );
    configure_packing();
    write(SE + SE_CLK_SEL, 0);
    write(SE + SE_MCLK, (2 << 4) | 1);
    write(SE + SE_SCL, (5 << 20) | (11 << 10) | 22); // 400 kHz from 19.2 MHz.
    Ok(())
}

fn cancel() {
    write(SE + SE_CMD_CTRL, M_CMD_CANCEL);
    let start = counter();
    while read(SE + SE_IRQ_STATUS) & M_CMD_CANCEL_EN == 0 && !timeout(start) {
        core::hint::spin_loop();
    }
    if read(SE + SE_STATUS) & M_CMD_ACTIVE != 0 {
        write(SE + SE_CMD_CTRL, M_CMD_ABORT);
        let start = counter();
        while read(SE + SE_IRQ_STATUS) & M_CMD_ABORT_EN == 0 && !timeout(start) {
            core::hint::spin_loop();
        }
    }
    clear_irq();
}

fn wait_done() -> Result<(), TouchError> {
    let start = counter();
    loop {
        let status = read(SE + SE_IRQ_STATUS);
        if status & M_I2C_ERR != 0 {
            let error = if status & M_GP_IRQ_1 != 0 {
                TouchError::Nack
            } else {
                TouchError::BusError
            };
            write(SE + SE_IRQ_CLEAR, status);
            cancel();
            return Err(error);
        }
        if status & M_CMD_DONE != 0 {
            write(SE + SE_IRQ_CLEAR, status);
            return Ok(());
        }
        if timeout(start) {
            cancel();
            return Err(TouchError::TransferTimeout);
        }
        core::hint::spin_loop();
    }
}

fn i2c_write(bytes: &[u8], stop: bool) -> Result<(), TouchError> {
    clear_irq();
    write(SE + SE_TX_LEN, bytes.len() as u32);
    write(
        SE + SE_CMD,
        (1 << 27) | ((FT_ADDRESS as u32) << 9) | if stop { 0 } else { 1 << 2 },
    );
    let mut offset = 0usize;
    while offset < bytes.len() {
        let start = counter();
        while read(SE + SE_TX_FIFO_STAT) & 0x0fff_ffff >= 16 {
            if timeout(start) {
                cancel();
                return Err(TouchError::TransferTimeout);
            }
            core::hint::spin_loop();
        }
        let count = (bytes.len() - offset).min(4);
        let mut word = 0u32;
        for index in 0..count {
            word |= (bytes[offset + index] as u32) << (index * 8);
        }
        write(SE + SE_TX_FIFO, word);
        offset += count;
    }
    wait_done()
}

fn i2c_read(bytes: &mut [u8]) -> Result<(), TouchError> {
    clear_irq();
    write(SE + SE_RX_LEN, bytes.len() as u32);
    write(SE + SE_CMD, (2 << 27) | ((FT_ADDRESS as u32) << 9));
    let mut offset = 0usize;
    let start = counter();
    while offset < bytes.len() {
        let irq = read(SE + SE_IRQ_STATUS);
        if irq & M_I2C_ERR != 0 {
            write(SE + SE_IRQ_CLEAR, irq);
            cancel();
            return Err(if irq & M_GP_IRQ_1 != 0 {
                TouchError::Nack
            } else {
                TouchError::BusError
            });
        }
        if timeout(start) {
            cancel();
            return Err(TouchError::TransferTimeout);
        }
        let mut words = read(SE + SE_RX_FIFO_STAT) & 0x01ff_ffff;
        if words == 0 {
            core::hint::spin_loop();
            continue;
        }
        while words != 0 && offset < bytes.len() {
            let word = read(SE + SE_RX_FIFO);
            let count = (bytes.len() - offset).min(4);
            for index in 0..count {
                bytes[offset + index] = (word >> (index * 8)) as u8;
            }
            offset += count;
            words -= 1;
        }
    }
    wait_done()
}

fn read_register(register: u8, output: &mut [u8]) -> Result<(), TouchError> {
    i2c_write(&[register], false)?;
    i2c_read(output)
}

/// Reset and identify the FT controller. Failure is non-fatal for the rest of boot.
pub fn initialize() -> Result<u8, TouchError> {
    READY.store(false, Ordering::Release);
    gpio(TLMM_WEST, 6, 1, 0, 0, false, false);
    gpio(TLMM_WEST, 7, 1, 0, 0, false, false);
    gpio(TLMM_WEST, 80, 0, 3, 3, false, false);
    gpio(TLMM_EAST, 36, 0, 3, 3, true, true);
    configure_clock()?;
    configure_geni()?;
    gpio(TLMM_WEST, 86, 0, 3, 3, true, false);
    wait_us(20_000);
    gpio(TLMM_WEST, 86, 0, 3, 3, true, true);
    wait_us(250_000);
    let mut id = [0u8; 1];
    read_register(FT_CHIP_ID, &mut id)?;
    READY.store(true, Ordering::Release);
    Ok(id[0])
}

/// Read one report and return its first contact. All ten slots are drained.
pub fn poll() -> Result<Option<Contact>, TouchError> {
    if !READY.load(Ordering::Acquire) {
        return Err(TouchError::NotReady);
    }
    let mut frame = [0u8; FRAME_LEN];
    read_register(0, &mut frame)?;
    let contacts = frame[2] & 0x0f;
    if contacts == 0 || contacts > 10 {
        return Ok(None);
    }
    parse_contact(&frame)
}

fn parse_contact(frame: &[u8; FRAME_LEN]) -> Result<Option<Contact>, TouchError> {
    for slot in 0..10 {
        let point = &frame[3 + slot * 6..9 + slot * 6];
        let event = point[0] >> 6;
        if event == 1 || event == 3 {
            continue; // Lifted contact or unused slot; never resurrect stale data.
        }
        let raw_x = (((point[0] & 0x0f) as u32) << 8) | point[1] as u32;
        let raw_y = (((point[2] & 0x0f) as u32) << 8) | point[3] as u32;
        if raw_x > 1349 || raw_y > 2999 {
            continue;
        }
        let x = (raw_x * 4 + (point[4] >> 6) as u32) / 5;
        let y = (raw_y * 4 + ((point[4] >> 4) as u32 & 3)) / 5;
        return Ok(Some(Contact {
            x: x.min(1079) as u16,
            y: y.min(2399) as u16,
        }));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_and_clamps_focaltech_coordinates() {
        let mut frame = [0u8; FRAME_LEN];
        frame[2] = 1;
        frame[3] = 0x05;
        frame[4] = 0x45;
        frame[5] = 0x0b;
        frame[6] = 0xb7;
        frame[7] = 0xc0;
        assert_eq!(parse_contact(&frame), Ok(Some(Contact { x: 1079, y: 2399 })));
    }

    #[test]
    fn rejects_out_of_range_coordinates() {
        let mut frame = [0u8; FRAME_LEN];
        frame[3] = 0x0f;
        frame[4] = 0xff;
        frame[5] = 0x0f;
        frame[6] = 0xff;
        assert_eq!(parse_contact(&frame), Ok(None));
    }
}
