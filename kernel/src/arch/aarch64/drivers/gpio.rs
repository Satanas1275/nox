//! GPIO / TLMM Driver for SM6225

use super::super::registers::mmio::{read32, write32, modify32};
use super::super::registers::sm6225::TLMM_BASE;

/// GPIO pin configuration
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum GpioFunction {
    Gpio = 0,
    Func1 = 1,
    Func2 = 2,
    Func3 = 3,
    Func4 = 4,
    Func5 = 5,
    Func6 = 6,
    Func7 = 7,
    Func8 = 8,
    Func9 = 9,
}

#[derive(Debug, Clone, Copy)]
pub struct GpioConfig {
    pub pin: u32,
    pub function: GpioFunction,
    pub pull: Pull,
    pub drive: DriveStrength,
    pub output_enable: bool,
    pub input_enable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Pull {
    None = 0,
    Down = 1,
    Up = 2,
    Keeper = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum DriveStrength {
    _2mA = 0,
    _4mA = 1,
    _6mA = 2,
    _8mA = 3,
    _10mA = 4,
    _12mA = 5,
    _14mA = 6,
    _16mA = 7,
}

/// TLMM Register Offsets (per-pin, 0x1000 stride)
const GPIO_CFG_REG: u64 = 0x0000;    // Config register
const GPIO_IN_REG: u64 = 0x0004;     // Input register
const GPIO_OUT_REG: u64 = 0x0008;    // Output register
const GPIO_IN_OUT_REG: u64 = 0x000C; // Input/Output status

/// Configure a GPIO pin
pub fn configure(config: GpioConfig) {
    let base = TLMM_BASE + (config.pin as u64 * 0x1000);

    let mut cfg = 0u32;
    cfg |= (config.function as u32) << 0;    // FUNC_SEL[3:0]
    cfg |= (config.pull as u32) << 4;        // PULL[1:0]
    cfg |= (config.drive as u32) << 6;       // DRV_STR[2:0]
    cfg |= (config.output_enable as u32) << 9; // OE
    cfg |= (config.input_enable as u32) << 10; // IE

    write32(base + GPIO_CFG_REG, cfg);
}

/// Set GPIO output value
pub fn set_output(pin: u32, value: bool) {
    let base = TLMM_BASE + (pin as u64 * 0x1000);
    if value {
        modify32(base + GPIO_OUT_REG, 0, 1);
    } else {
        modify32(base + GPIO_OUT_REG, 1, 0);
    }
}

/// Get GPIO input value
pub fn get_input(pin: u32) -> bool {
    let base = TLMM_BASE + (pin as u64 * 0x1000);
    (read32(base + GPIO_IN_REG) & 1) != 0
}

/// Get GPIO output value
pub fn get_output(pin: u32) -> bool {
    let base = TLMM_BASE + (pin as u64 * 0x1000);
    (read32(base + GPIO_OUT_REG) & 1) != 0
}

/// Initialize GPIO subsystem
pub fn init() {
    log::info!("GPIO/TLMM initialized");
}

/// Common pin configurations for SM6225/Topaz
pub mod pins {
    use super::*;

    // Display reset (from DT: reset on TLMM 82)
    pub const DISPLAY_RESET: u32 = 82;

    // Touchscreen AVDD enable (TLMM 36)
    pub const TOUCH_AVDD: u32 = 36;

    // Touchscreen reset (need to check DT)
    pub const TOUCH_RESET: u32 = 0; // TODO

    // Vibration motor (PM6125 GPIO 8)
    pub const VIBRATION: u32 = 0; // TODO: via PMIC

    // Camera enables
    pub const CAM_MAIN_RESET: u32 = 18;   // TLMM 18
    pub const CAM_FRONT_RESET: u32 = 24;  // TLMM 24
    pub const CAM_ULTRA_RESET: u32 = 19;  // TLMM 19
    pub const CAM_MACRO_RESET: u32 = 68;  // TLMM 68

    // Camera PMIC enable (TLMM 26)
    pub const CAM_PMIC_EN: u32 = 26;

    // Battery auth 1-Wire (TLMM 108)
    pub const BATTERY_AUTH: u32 = 108;

    // USB-C PD alert
    pub const USB_PD_ALERT: u32 = 0; // TODO

    // Display TE (tearing effect) signal
    pub const DISPLAY_TE: u32 = 0; // TODO

    pub fn configure_display_pins() {
        configure(GpioConfig {
            pin: DISPLAY_RESET,
            function: GpioFunction::Gpio,
            pull: Pull::None,
            drive: DriveStrength::_4mA,
            output_enable: true,
            input_enable: false,
        });

        configure(GpioConfig {
            pin: TOUCH_AVDD,
            function: GpioFunction::Gpio,
            pull: Pull::None,
            drive: DriveStrength::_4mA,
            output_enable: true,
            input_enable: false,
        });
    }
}