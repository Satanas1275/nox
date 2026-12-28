//! ARM64 Drivers

#[cfg(any(feature = "topaz_inventory", feature = "rpm_gpu_submit_probe"))]
pub mod topaz;
#[cfg(feature = "rpm_gpu_desktop_probe")]
pub mod qmi;
#[cfg(feature = "rpm_gpu_desktop_probe")]
pub mod topaz_clients;
#[cfg(feature = "rpm_gpu_desktop_probe")]
pub mod topaz_camera;
#[cfg(feature = "rpm_gpu_desktop_probe")]
pub mod topaz_adsp;
#[cfg(feature = "rpm_gpu_desktop_probe")]
pub mod topaz_audio_power;

pub mod uart;
pub mod gpio;
pub mod i2c;
pub mod timer;
pub mod adreno_firmware;
pub mod adreno_hw_plan;
#[cfg(feature = "rpm_gpu_adreno_probe")]
pub mod adreno_probe;
pub mod adreno_mdt;
pub mod adreno_pm4;
pub mod adreno_smmu_plan;
#[cfg(feature = "rpm_gpu_vm_probe")]
pub mod adreno_vm;
#[cfg(feature = "rpm_gpu_zap_probe")]
pub mod adreno_zap;
#[cfg(any(feature = "rpm_gpu_preflight_probe", feature = "rpm_gpu_zap_probe"))]
pub mod adreno_preflight;
#[cfg(feature = "rpm_gpu_submit_probe")]
pub mod adreno_submit;
#[cfg(feature = "rpm_gpu_smmu_probe")]
pub mod adreno_smmu_probe;
pub mod adreno_zap_plan;
#[cfg(any(feature = "scm_probe", feature = "rpm_gpu_zap_probe"))]
pub mod qcom_scm;
#[cfg(any(feature = "scm_probe", feature = "rpm_gpu_zap_probe"))]
pub mod qcom_scm_plan;
#[cfg(feature = "rpm_probe")]
pub mod rpm_msg_ram;
#[cfg(feature = "rpm_probe")]
pub mod rpm_msg_ram_plan;
#[cfg(feature = "rpm_probe")]
pub mod rpm_gpu_path_plan;
#[cfg(feature = "rpm_probe")]
pub mod rpm_glink_handshake_plan;
#[cfg(feature = "rpm_probe")]
pub mod rpm_glink_transport_plan;
#[cfg(feature = "rpm_probe")]
pub mod rpm_pipeline_plan;
#[cfg(feature = "rpm_handshake_probe")]
pub mod rpm_glink_session_plan;
#[cfg(feature = "rpm_handshake_probe")]
pub mod rpm_glink;
pub mod interrupt;
pub mod dpu;
mod dpu_plan;
#[cfg(any(feature = "gpucc_probe", feature = "rpm_gpu_gcc_probe"))]
pub mod gpu_gcc;
#[cfg(any(feature = "gpucc_probe", feature = "rpm_gpu_gcc_probe"))]
pub mod gpu_gcc_plan;
#[cfg(feature = "gpucc_probe")]
pub mod gpucc;
#[cfg(any(feature = "gpucc_probe", feature = "rpm_gpu_power_gcc_probe"))]
pub mod gpucc_plan;
#[cfg(feature = "rpm_gpu_gmu_probe")]
pub mod gpu_gmu_clock;
#[cfg(any(feature = "gpucc_probe", feature = "rpm_gpu_power_gcc_probe"))]
pub mod gpucc_power_plan;
#[cfg(any(feature = "gpu_power_probe", feature = "rpm_gpu_power_gcc_probe"))]
pub mod gpucc_power;
#[cfg(any(feature = "gpu_bus_probe", feature = "rpm_gpu_gcc_probe"))]
pub mod gpu_gcc_bus;
#[cfg(feature = "smmu_probe")]
pub mod smmu;
#[cfg(feature = "smmu_probe")]
mod smmu_plan;
#[cfg(feature = "heap_fb_probe")]
pub mod heap_fb;
#[cfg(any(
    feature = "heap_fb_probe",
    feature = "dpu_flip",
    feature = "overlay_probe",
    feature = "dpu_overlay",
    feature = "dpu_compositor"
))]
mod heap_fb_plan;
#[cfg(feature = "overlay_probe")]
pub mod overlay;
#[cfg(any(feature = "overlay_probe", feature = "dpu_overlay", feature = "dpu_compositor"))]
mod overlay_plan;
#[cfg(feature = "dpu_overlay")]
pub mod shell_overlay;
#[cfg(feature = "dpu_compositor")]
pub mod shell_compositor;
#[cfg(feature = "dpu_flip")]
pub mod flip;
#[cfg(feature = "dpu_flip")]
mod flip_plan;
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
