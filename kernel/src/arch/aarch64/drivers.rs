//! ARM64 Drivers

pub mod uart;
pub mod gpio;
pub mod i2c;
pub mod timer;
pub mod interrupt;
pub mod dpu;
mod dpu_plan;
#[cfg(feature = "smmu_probe")]
pub mod smmu;
#[cfg(feature = "smmu_probe")]
mod smmu_plan;
#[cfg(feature = "heap_fb_probe")]
pub mod heap_fb;
#[cfg(feature = "heap_fb_probe")]
mod heap_fb_plan;
pub mod ufs;
pub mod sdhci;
#[cfg(feature = "sm6225")]
pub mod fb_console;
#[cfg(feature = "sm6225")]
pub mod touch;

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

        // Initialize SD card driver
        match sdhci::init() {
            Ok(_) => log::info!("SD card initialized"),
            Err(e) => log::warn!("SD card init failed: {}", e),
        }
    }

    log::info!("All drivers initialized");
}