//! Xiaomi Topaz FocalTech touchscreen over GENI I2C (QUP0 SE2).
//!
//! The ABL must already have loaded the GENI I2C firmware. This driver only
//! votes the SE clock, configures TLMM and performs bounded FIFO transfers.
//! Hardware register information comes from the Topaz DTB and TopazTouch.

use crate::input::focaltech::{self, Contact, FRAME_LEN, MAX_CONTACTS};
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

fn read(address: usize) -> u32 {
    unsafe { core::ptr::read_volatile(address as *const u32) }
}

fn write(address: usize, value: u32) {
    unsafe { core::ptr::write_volatile(address as *mut u32, value) }
}

fn counter() -> u64 {
    let value: u64;
    unsafe {
        core::arch::asm!("mrs {value}, cntpct_el0", value = out(reg) value, options(nostack))
    };
    value
}

fn wait_us(us: u64) {
    let frequency: u64;
    unsafe {
        core::arch::asm!("mrs {value}, cntfrq_el0", value = out(reg) frequency, options(nostack))
    };
    let ticks = us.saturating_mul(frequency.max(1)) / 1_000_000;
    let start = counter();
    while counter().wrapping_sub(start) < ticks {
        core::hint::spin_loop();
    }
}

fn timeout(start: u64) -> bool {
    let frequency: u64;
    unsafe {
        core::arch::asm!("mrs {value}, cntfrq_el0", value = out(reg) frequency, options(nostack))
    };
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
        write(
            config + 4,
            (read(config + 4) & !2) | if high { 2 } else { 0 },
        );
    }
    let value = (read(config) & !0x3ff)
        | (function << 2)
        | pull
        | (drive << 6)
        | if output { 0x200 } else { 0 };
    write(config, value);
}

fn configure_clock(rcg: usize, vote: u32) -> Result<(), TouchError> {
    // Preserve votes belonging to other QUP clients. XO / 1 gives 19.2 MHz.
    write(GCC + GCC_QUP_VOTE, read(GCC + GCC_QUP_VOTE) | vote);
    write(GCC + rcg + 4, 1);
    write(GCC + rcg, read(GCC + rcg) | 1);
    wait_clear(GCC + rcg, 1)?;
    wait_clear(GCC + rcg - 4, 1 << 31)
}

struct Device {
    base: usize,
    address: u8,
}

const TOUCH: Device = Device {
    base: SE,
    address: FT_ADDRESS,
};

impl Device {
    fn clear_irq(&self) {
        write(self.base + SE_GSI_EN, 0);
        write(self.base + SE_IRQ_CLEAR, u32::MAX);
        write(self.base + SE_S_IRQ_CLEAR, u32::MAX);
        write(self.base + SE_DMA_TX_CLR, u32::MAX);
        write(self.base + SE_DMA_RX_CLR, u32::MAX);
    }

    fn configure_packing(&self) {
        let mut entries = [0u32; 4];
        let mut index = 7u32;
        for (number, entry) in entries.iter_mut().enumerate() {
            *entry = (index << 5) | (1 << 4) | (7 << 1);
            index = ((number as u32 + 1) * 8) + 7;
        }
        entries[3] |= 1;
        let pack0 = entries[0] | (entries[1] << 10);
        let pack1 = entries[2] | (entries[3] << 10);
        write(self.base + SE_TX_PACK0, pack0);
        write(self.base + SE_TX_PACK1, pack1);
        write(self.base + SE_RX_PACK0, pack0);
        write(self.base + SE_RX_PACK1, pack1);
        write(self.base + SE_BYTE_GRAN, 0);
    }

    fn configure_geni(&self) -> Result<(), TouchError> {
        if ((read(self.base + SE_FW_REV) >> 8) & 0xff) != 3 {
            return Err(TouchError::WrongProtocol);
        }
        if read(self.base + SE_STATUS) & 0x1001 != 0 {
            return Err(TouchError::ControllerBusy);
        }
        self.clear_irq();
        write(self.base + SE_CGC, read(self.base + SE_CGC) | 0x7f);
        write(self.base + SE_OUTPUT, 0x7f);
        write(self.base + SE_CTRL, 1);
        write(
            self.base + SE_IRQ_EN_ALL,
            read(self.base + SE_IRQ_EN_ALL) | (1 << 2) | (1 << 3),
        );
        write(self.base + SE_DMA_MODE, read(self.base + SE_DMA_MODE) & !1);
        let depth = ((read(self.base + SE_HW_PARAM) >> 16) & 0x3f).max(1);
        write(self.base + SE_RX_WM, depth - 1);
        write(self.base + SE_RX_RFR_WM, depth);
        write(
            self.base + SE_IRQ_EN,
            read(self.base + SE_IRQ_EN) | M_CMD_DONE | M_I2C_ERR | M_RX_FIFO_WM | M_RX_FIFO_LAST,
        );
        self.configure_packing();
        write(self.base + SE_CLK_SEL, 0);
        write(self.base + SE_MCLK, (2 << 4) | 1);
        write(self.base + SE_SCL, (5 << 20) | (11 << 10) | 22); // 400 kHz from 19.2 MHz.
        Ok(())
    }

    fn cancel(&self) {
        write(self.base + SE_CMD_CTRL, M_CMD_CANCEL);
        let start = counter();
        while read(self.base + SE_IRQ_STATUS) & M_CMD_CANCEL_EN == 0 && !timeout(start) {
            core::hint::spin_loop();
        }
        if read(self.base + SE_STATUS) & M_CMD_ACTIVE != 0 {
            write(self.base + SE_CMD_CTRL, M_CMD_ABORT);
            let start = counter();
            while read(self.base + SE_IRQ_STATUS) & M_CMD_ABORT_EN == 0 && !timeout(start) {
                core::hint::spin_loop();
            }
        }
        self.clear_irq();
    }

    fn wait_done(&self) -> Result<(), TouchError> {
        let start = counter();
        loop {
            let status = read(self.base + SE_IRQ_STATUS);
            if status & M_I2C_ERR != 0 {
                let error = if status & M_GP_IRQ_1 != 0 {
                    TouchError::Nack
                } else {
                    TouchError::BusError
                };
                write(self.base + SE_IRQ_CLEAR, status);
                self.cancel();
                return Err(error);
            }
            if status & M_CMD_DONE != 0 {
                write(self.base + SE_IRQ_CLEAR, status);
                return Ok(());
            }
            if timeout(start) {
                self.cancel();
                return Err(TouchError::TransferTimeout);
            }
            core::hint::spin_loop();
        }
    }

    fn i2c_write(&self, bytes: &[u8], stop: bool) -> Result<(), TouchError> {
        self.clear_irq();
        write(self.base + SE_TX_LEN, bytes.len() as u32);
        write(
            self.base + SE_CMD,
            (1 << 27) | ((self.address as u32) << 9) | if stop { 0 } else { 1 << 2 },
        );
        let mut offset = 0usize;
        while offset < bytes.len() {
            let start = counter();
            while read(self.base + SE_TX_FIFO_STAT) & 0x0fff_ffff >= 16 {
                if timeout(start) {
                    self.cancel();
                    return Err(TouchError::TransferTimeout);
                }
                core::hint::spin_loop();
            }
            let count = (bytes.len() - offset).min(4);
            let mut word = 0u32;
            for index in 0..count {
                word |= (bytes[offset + index] as u32) << (index * 8);
            }
            write(self.base + SE_TX_FIFO, word);
            offset += count;
        }
        self.wait_done()
    }

    fn i2c_read(&self, bytes: &mut [u8]) -> Result<(), TouchError> {
        self.clear_irq();
        write(self.base + SE_RX_LEN, bytes.len() as u32);
        write(self.base + SE_CMD, (2 << 27) | ((self.address as u32) << 9));
        let mut offset = 0usize;
        let start = counter();
        while offset < bytes.len() {
            let irq = read(self.base + SE_IRQ_STATUS);
            if irq & M_I2C_ERR != 0 {
                write(self.base + SE_IRQ_CLEAR, irq);
                self.cancel();
                return Err(if irq & M_GP_IRQ_1 != 0 {
                    TouchError::Nack
                } else {
                    TouchError::BusError
                });
            }
            if timeout(start) {
                self.cancel();
                return Err(TouchError::TransferTimeout);
            }
            let mut words = read(self.base + SE_RX_FIFO_STAT) & 0x01ff_ffff;
            if words == 0 {
                core::hint::spin_loop();
                continue;
            }
            while words != 0 && offset < bytes.len() {
                let word = read(self.base + SE_RX_FIFO);
                let count = (bytes.len() - offset).min(4);
                for index in 0..count {
                    bytes[offset + index] = (word >> (index * 8)) as u8;
                }
                offset += count;
                words -= 1;
            }
        }
        self.wait_done()
    }

    fn read_register(&self, register: u8, output: &mut [u8]) -> Result<(), TouchError> {
        // A failed read can leave bytes in the FIFO. Never attribute them
        // to the next device on the shared power bus.
        #[cfg(feature = "rpm_gpu_system_probe")]
        if self.base != SE {
            if read(self.base + SE_STATUS) & 0x1001 != 0 {
                return Err(TouchError::ControllerBusy);
            }
            for _ in 0..64 {
                if read(self.base + SE_RX_FIFO_STAT) & 0x01ff_ffff == 0 {
                    break;
                }
                let _ = read(self.base + SE_RX_FIFO);
            }
            if read(self.base + SE_RX_FIFO_STAT) & 0x01ff_ffff != 0
                || read(self.base + SE_TX_FIFO_STAT) & 0x0fff_ffff != 0
            {
                return Err(TouchError::BusError);
            }
        }
        self.i2c_write(&[register], false)?;
        self.i2c_read(output)
    }
}

#[cfg(feature = "rpm_gpu_system_probe")]
pub mod power_bus {
    use super::*;
    const GAUGE: Device = Device {
        base: 0x04a8_4000,
        address: 0x71,
    };
    const CHARGER: Device = Device {
        base: GAUGE.base,
        address: 0x6a,
    };

    pub fn initialize() -> Result<(), TouchError> {
        // SE1 uses the same XO timing as SE2, with a separate GCC branch.
        write(GCC + GCC_QUP_VOTE, read(GCC + GCC_QUP_VOTE) | 0xbc0);
        wait_clear(GCC + 0x1f274, 1 << 31)?;
        if read(GAUGE.base + SE_STATUS) & 0x1001 != 0 {
            return Err(TouchError::ControllerBusy);
        }
        if (read(GAUGE.base + SE_FW_REV) >> 8) & 255 != 3 {
            return Err(TouchError::WrongProtocol);
        }
        configure_clock(0x1f278, 0xbc0)?;
        gpio(TLMM_WEST, 4, 1, 3, 0, false, false);
        gpio(TLMM_WEST, 5, 1, 3, 0, false, false);
        GAUGE.configure_geni()
    }

    pub fn gauge() -> Result<[u16; 3], TouchError> {
        let mut words = [0; 3];
        for (out, reg) in words.iter_mut().zip([5, 7, 8]) {
            let mut bytes = [0; 2];
            GAUGE.read_register(reg, &mut bytes)?;
            *out = u16::from_le_bytes(bytes);
        }
        Ok(words)
    }

    pub fn charger() -> Result<[u8; 2], TouchError> {
        let mut bytes = [0; 2];
        CHARGER.read_register(0x14, &mut bytes[..1])?;
        CHARGER.read_register(0x0b, &mut bytes[1..])?;
        Ok(bytes)
    }
}

/// Reset and identify the FT controller. Failure is non-fatal for the rest of boot.
pub fn initialize() -> Result<u8, TouchError> {
    READY.store(false, Ordering::Release);
    gpio(TLMM_WEST, 6, 1, 0, 0, false, false);
    gpio(TLMM_WEST, 7, 1, 0, 0, false, false);
    gpio(TLMM_WEST, 80, 0, 3, 3, false, false);
    gpio(TLMM_EAST, 36, 0, 3, 3, true, true);
    crate::fb_println!("       touch: voting GCC QUP0 SE2 clock");
    configure_clock(GCC_QUP0_S2_RCG, 0x13c0)?;
    crate::fb_println!("       touch: checking ABL GENI firmware");
    TOUCH.configure_geni()?;
    crate::fb_println!("       touch: reset pulse (20/250 ms)");
    gpio(TLMM_WEST, 86, 0, 3, 3, true, false);
    wait_us(20_000);
    gpio(TLMM_WEST, 86, 0, 3, 3, true, true);
    wait_us(250_000);
    crate::fb_println!("       touch: reading chip ID at I2C 0x38");
    let mut id = [0u8; 1];
    TOUCH.read_register(FT_CHIP_ID, &mut id)?;
    READY.store(true, Ordering::Release);
    Ok(id[0])
}

/// Read all ten slots, including FocalTech tracking IDs for each active contact.
pub fn poll(output: &mut [Contact; MAX_CONTACTS]) -> Result<usize, TouchError> {
    if !READY.load(Ordering::Acquire) {
        return Err(TouchError::NotReady);
    }
    let mut frame = [0u8; FRAME_LEN];
    TOUCH.read_register(0, &mut frame)?;
    Ok(focaltech::contacts(&frame, output))
}
