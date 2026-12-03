//! ARM64 Drivers

pub mod uart;
pub mod gpio;
pub mod i2c;
pub mod timer;
pub mod interrupt;
pub mod dpu;
pub mod ufs;

/// Initialize all drivers
pub fn init() {
    uart::init();
    gpio::init();
    i2c::init();
    timer::init();
    interrupt::init();

    #[cfg(feature = "sm6225")]
    {
        dpu::init();
        ufs::init();
    }

    log::info!("All drivers initialized");
}