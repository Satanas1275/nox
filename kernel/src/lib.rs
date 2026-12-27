//! Nox Kernel - From-scratch Rust kernel for SM6225/Topaz
//!
//! Architecture: ARM64 (AArch64)
//! Targets: QEMU virt (dev), SM6225 (Xiaomi Topaz/Tapas)

#![no_std]
#![no_main]
#![feature(lang_items)]
#![feature(alloc_error_handler)]
#![feature(naked_functions)]
#![feature(asm_const)]
#![feature(const_mut_refs)]
#![feature(ptr_metadata)]
#![feature(slice_ptr_get)]
#![feature(strict_provenance)]
#![feature(sync_unsafe_cell)]

extern crate alloc;

#[cfg(all(
    feature = "overlay_probe",
    any(
        feature = "dpu_shadow_probe",
        feature = "dpu_commit_probe",
        feature = "heap_fb_probe",
        feature = "dpu_flip"
    )
))]
compile_error!("overlay_probe is exclusive with other DPU write diagnostics");

#[cfg(all(feature = "dpu_overlay", feature = "dpu_compositor"))]
compile_error!("DMA0 cannot drive the small cursor and fullscreen UI layer together");

#[cfg(all(
    feature = "rpm_vddcx_enable_probe",
    feature = "rpm_vddcx_low_svs_probe"
))]
compile_error!("VDDCX enable-only and LOW_SVS sequence probes are mutually exclusive");

#[cfg(all(
    feature = "rpm_gpu_bus_vote_probe",
    any(feature = "rpm_vddcx_enable_probe", feature = "rpm_vddcx_low_svs_probe")
))]
compile_error!("the GPU bus-vote probe is exclusive with standalone VDDCX probes");

#[cfg(all(
    feature = "gpucc_probe",
    any(feature = "dpu_probe", feature = "dpu_flip", feature = "overlay_probe")
))]
compile_error!("the read-only GPUCC probe is exclusive with DPU diagnostics");

#[cfg(all(feature = "gpucc_probe", not(feature = "sm6225")))]
compile_error!("gpucc_probe requires the physical sm6225 target");

#[cfg(all(
    feature = "scm_probe",
    any(
        feature = "gpucc_probe",
        feature = "dpu_probe",
        feature = "dpu_flip",
        feature = "overlay_probe"
    )
))]
compile_error!("the query-only SCM probe is exclusive with DPU and GPUCC diagnostics");

#[cfg(all(feature = "scm_probe", not(feature = "sm6225")))]
compile_error!("scm_probe requires the physical sm6225 target");

#[cfg(all(feature = "rpm_probe", not(feature = "sm6225")))]
compile_error!("rpm_probe requires the physical sm6225 target");

#[cfg(all(
    feature = "rpm_probe",
    any(
        feature = "dpu_probe",
        feature = "overlay_probe",
        feature = "gpucc_probe",
        feature = "scm_probe"
    )
))]
compile_error!("RPM diagnostics are exclusive with DPU, GPUCC and SCM diagnostics");

#[cfg(feature = "rpm_gpu_gcc_probe")]
fn probe_gpu_path() {
    use arch::aarch64::drivers::{fb_console, gpu_gcc, gpu_gcc_bus};

    let show_bus = |stage: &str, s: arch::aarch64::drivers::gpu_gcc_plan::Snapshot| {
        fb_println!(
            "{} PLL={:#x} main={:#x} gpu={:#x}",
            stage,
            s.gpll0_mode,
            s.gpll0_enable,
            s.gpu_gpll0_enable
        );
        fb_println!(
            "  BIMC={:#x} MEMNOC={:#x} SNOC={:#x}",
            s.bimc_gpu_axi,
            s.gpu_memnoc_gfx,
            s.gpu_snoc_dvm_gfx
        );
    };
    let before = gpu_gcc::probe();
    show_bus("RPM", before);
    if let Err(error) = before.bus_operations() {
        fb_println!("[STOP] GPLL0 preflight {:?}", error);
        return;
    }

    #[cfg(feature = "rpm_gpu_power_gcc_probe")]
    let before = {
        use arch::aarch64::drivers::gpucc_power;
        fb_println!("[ .. ] Cold CX/GX power");
        match gpucc_power::power_up_cold(gpucc_power::cold_state()) {
            Ok(r) => {
                fb_println!(
                    "[ OK ] CX/GX polls={}/{} clamp={:#x}",
                    r.cx_polls,
                    r.gx_polls,
                    r.after.gx_clamp_io
                );
            }
            Err(error) => {
                let s = gpucc_power::cold_state();
                fb_println!("[STOP] CX/GX {:?}", error);
                fb_println!(
                    "CX={:#x}/{:#x} GX={:#x} clamp={:#x}",
                    s.cx_gdscr,
                    s.cx_gds_hw_ctrl,
                    s.gx_gdscr,
                    s.gx_clamp_io
                );
                fb_println!("No GCC writes. Reboot to fastboot");
                return;
            }
        }
        let powered = gpu_gcc::probe();
        show_bus("PWR", powered);
        powered
    };

    fb_println!("[ .. ] GCC source and bus clocks");
    match gpu_gcc_bus::enable(before) {
        Ok(r) => {
            show_bus("GCC", r.after);
            fb_console::set_color(fb_console::GREEN);
            fb_println!(
                "[DONE] GCC verified MEMNOC/SNOC polls={}/{}",
                r.memnoc_polls,
                r.snoc_polls
            );
            #[cfg(feature = "rpm_gpu_gmu_probe")]
            {
                fb_console::set_color(fb_console::WHITE);
                arch::aarch64::drivers::gpu_gmu_clock::probe();
            }
        }
        Err(error) => {
            fb_console::set_color(fb_console::RED);
            fb_println!("[STOP] GCC {:?}", error);
            show_bus("STOP", gpu_gcc::probe());
        }
    }
    fb_console::set_color(fb_console::WHITE);
    fb_println!("No rollback or 3D render. Reboot to fastboot");
}

pub mod arch;
pub mod mm;
pub mod scheduler;
pub mod drivers;
pub mod fs;
pub mod syscall;
pub mod dtb;
pub mod init;
pub mod heap;
pub mod elf;
pub mod process;
pub mod input;

use core::panic::PanicInfo;

/// Debug visuel tant que l'UART du SM6225 n'est pas initialisé : on dessine dans le
/// framebuffer laissé par le bootloader (simple-framebuffer, 1080x2400, 4 octets/pixel).
#[cfg(feature = "sm6225")]
mod early_fb {
    const FB_BASE: usize = 0x5c00_0000;
    const STRIDE_PX: usize = 1080;

    /// Carré 32x32 numéro `n` (ligne y=64 ; l'assembleur utilise la ligne y=16).
    pub fn block(n: usize, color: u32) {
        let (x0, y0) = (16 + n * 48, 64);
        let fb = FB_BASE as *mut u32;
        for y in 0..32 {
            for x in 0..32 {
                unsafe { core::ptr::write_volatile(fb.add((y0 + y) * STRIDE_PX + x0 + x), color) };
            }
        }
    }
}

/// Kernel entry point from assembly
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kernel_init(dtb_ptr: u64, cpu_id: u64) -> ! {
    let _ = (dtb_ptr, cpu_id);

    // SM6225 : pas d'UART PL011 (adresse QEMU) -> debug visuel uniquement
    #[cfg(feature = "sm6225")]
    {
        use arch::aarch64::drivers::fb_console;

        early_fb::block(0, 0xffff_ffff); // Rust atteint
        fb_console::boot_screen(VERSION);

        fb_console::set_color(fb_console::GREEN);
        fb_println!("[ OK ] Rust kernel entry");
        fb_console::set_color(fb_console::WHITE);
        fb_println!("       CPU: {}  DTB: {:#010x}", cpu_id, dtb_ptr);
        fb_println!("       FB: 1080x2400, 32 bpp, bootloader pipeline");
        fb_println!("[ .. ] Initializing kernel heap");
        heap::init();
        let (heap_free, heap_total) = heap::heap_stats();
        fb_console::set_color(fb_console::GREEN);
        fb_println!("[ OK ] Heap: {} / {} MiB free", heap_free >> 20, heap_total >> 20);
        fb_console::set_color(fb_console::WHITE);

        #[cfg(feature = "rpm_gpu_zap_probe")]
        if !unsafe { arch::aarch64::drivers::adreno_zap::inspect_boot_dtb(dtb_ptr) } {
            fb_println!("No RPM, GPU or PAS start. Reboot to fastboot");
            loop {
                unsafe { core::arch::asm!("wfi", options(nomem, nostack, preserves_flags)) };
            }
        }

        #[cfg(feature = "topaz_inventory")]
        if cfg!(feature = "topaz_inventory") {
            arch::aarch64::drivers::topaz::probe();
        }

        #[cfg(feature = "gfx_test")]
        {
            const INIT_ELF: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/nox-init.elf"));
            match elf::load_bytes(INIT_ELF) {
                Ok(loaded) => {
                    fb_println!("[TEST] Starting embedded graphical init");
                    if let Err(error) = process::start(&loaded) {
                        fb_println!("[FAIL] graphics test init: {:?}", error);
                    }
                }
                Err(error) => fb_println!("[FAIL] embedded init: {:?}", error),
            }
        }

        #[cfg(not(feature = "gfx_test"))]
        {
        #[cfg(feature = "rpm_gpu_bus_vote_probe")]
        {
            use arch::aarch64::drivers::rpm_glink;

            fb_println!("[ .. ] RPM VDDCX + EBI + BIMC lowest-OPP votes; seven ACKs maximum");
            fb_println!("       MSG#1-3 VDDCX; MSG#4-5 EBI avg=0; MSG#6-7 BIMC=1068359 kHz");
            fb_println!("       Exact ACK before every next vote; 1000 ms bound; no retry");
            #[cfg(feature = "rpm_gpu_gcc_probe")]
            fb_println!("       After ACKs: cold power={} then GCC", cfg!(feature = "rpm_gpu_power_gcc_probe"));
            #[cfg(not(feature = "rpm_gpu_gcc_probe"))]
            fb_println!("       No MEMNOC/GPUCC access, SMMU, zap or PM4");
            match rpm_glink::gpu_lowest_opp_bus_sequence() {
                Ok(report) => {
                    fb_console::set_color(fb_console::GREEN);
                    fb_println!("[DONE] RPM VDDCX + EBI + BIMC LOWEST-OPP VOTES ACKNOWLEDGED");
                    fb_console::set_color(fb_console::WHITE);
                    fb_println!("       RCID={} LCID=1; seven exact RPM ACKs", report.remote_channel_id);
                    #[cfg(not(feature = "rpm_gpu_gcc_probe"))]
                    for index in 0..7 {
                        fb_println!(
                            "       MSG#{}: {} FIFO bytes, polls={}",
                            report.message_ids[index],
                            report.response_fifo_bytes[index],
                            report.request_polls[index]
                        );
                    }
                    fb_println!(
                        "       Polls version={} open={}; frames TX={} RX={}",
                        report.version_polls, report.open_polls, report.tx_frames, report.rx_frames
                    );
                    fb_println!(
                        "       Final AP2R head={:#x} R2AP tail={:#x}; no further vote sent",
                        report.final_tx_head, report.final_rx_tail
                    );
                    #[cfg(feature = "rpm_gpu_gcc_probe")]
                    probe_gpu_path();
                    #[cfg(not(feature = "rpm_gpu_gcc_probe"))]
                    fb_println!("       RPM ACKs only; MEMNOC, GPU clocks and rendering unproven");
                }
                Err(error) => {
                    fb_console::set_color(fb_console::RED);
                    fb_println!(
                        "[STOP] GPU bus sequence stage={} MSG#={} after {} ACKs",
                        error.request_index + 1, error.message_id, error.completed
                    );
                    fb_println!("       {:?}", error.source);
                    fb_console::set_color(fb_console::WHITE);
                    fb_println!("       No later vote, retry or FIFO purge followed");
                    fb_println!("       No MEMNOC/GPUCC access, SMMU, zap or PM4");
                    fb_println!("       Reboot to fastboot before any new handshake attempt");
                }
            }
            #[cfg(feature = "rpm_gpu_pad_probe")]
            fb_println!("       GPU pad ended. No microSD access");
            #[cfg(all(feature = "rpm_gpu_gcc_probe", not(feature = "rpm_gpu_pad_probe")))]
            fb_println!("       GPU path halts before DPU, touch and microSD");
            #[cfg(not(feature = "rpm_gpu_gcc_probe"))]
            fb_println!("       GPU bus-vote probe halts before DPU, touch and microSD");
            loop {
                unsafe { core::arch::asm!("wfi", options(nomem, nostack, preserves_flags)) };
            }
        }
        #[cfg(feature = "rpm_vddcx_low_svs_probe")]
        {
            use arch::aarch64::drivers::rpm_glink;

            fb_println!("[ .. ] RPM VDDCX enable + LOW_SVS active/sleep; three ACKs maximum");
            fb_println!("       MSG#1 enable, MSG#2 active LOW_SVS, MSG#3 sleep LOW_SVS");
            fb_println!("       Exact ACK before every next step; 1000 ms bound; no retry");
            fb_println!("       No EBI/BIMC vote, GPU clock, SMMU, zap or PM4");
            match rpm_glink::vddcx_low_svs_sequence() {
                Ok(report) => {
                    fb_console::set_color(fb_console::GREEN);
                    fb_println!("[DONE] RPM VDDCX LOW_SVS ACTIVE+SLEEP ACKNOWLEDGED");
                    fb_console::set_color(fb_console::WHITE);
                    fb_println!("       RCID={} LCID=1; three exact RPM ACKs", report.remote_channel_id);
                    fb_println!(
                        "       MSG#{} enable: {} FIFO bytes, polls={}",
                        report.message_ids[0], report.response_fifo_bytes[0], report.request_polls[0]
                    );
                    fb_println!(
                        "       MSG#{} active LOW_SVS: {} FIFO bytes, polls={}",
                        report.message_ids[1], report.response_fifo_bytes[1], report.request_polls[1]
                    );
                    fb_println!(
                        "       MSG#{} sleep LOW_SVS: {} FIFO bytes, polls={}",
                        report.message_ids[2], report.response_fifo_bytes[2], report.request_polls[2]
                    );
                    fb_println!(
                        "       Polls version={} open={}; frames TX={} RX={}",
                        report.version_polls, report.open_polls, report.tx_frames, report.rx_frames
                    );
                    fb_println!(
                        "       Final AP2R head={:#x} R2AP tail={:#x}; no further vote sent",
                        report.final_tx_head, report.final_rx_tail
                    );
                    fb_println!("       RPM ACKs only; MEMNOC, GPU clocks and rendering unproven");
                }
                Err(error) => {
                    fb_console::set_color(fb_console::RED);
                    fb_println!(
                        "[STOP] VDDCX sequence request={} MSG#={} after {} ACKs",
                        error.request_index, error.message_id, error.completed
                    );
                    fb_println!("       {:?}", error.source);
                    fb_console::set_color(fb_console::WHITE);
                    fb_println!("       No later request, retry or FIFO purge followed");
                    fb_println!("       No EBI/BIMC vote, GPU clock, SMMU, zap or PM4");
                    fb_println!("       Reboot to fastboot before any new handshake attempt");
                }
            }
            fb_println!("       VDDCX LOW_SVS probe halts before DPU, touch and microSD");
            loop {
                unsafe { core::arch::asm!("wfi", options(nomem, nostack, preserves_flags)) };
            }
        }
        #[cfg(all(
            feature = "rpm_vddcx_enable_probe",
            not(any(feature = "rpm_vddcx_low_svs_probe", feature = "rpm_gpu_bus_vote_probe"))
        ))]
        {
            use arch::aarch64::drivers::rpm_glink;

            fb_println!("[ .. ] RPM VDDCX active enable only; msg_id=1; 1000 ms ACK bound");
            fb_println!("       One rwcx[0] swen=1 request; no LOW_SVS, EBI or BIMC vote");
            fb_println!("       No GPU clock, SMMU, zap or PM4; no retry");
            match rpm_glink::vddcx_enable_only() {
                Ok(report) => {
                    fb_console::set_color(fb_console::GREEN);
                    fb_println!("[DONE] RPM VDDCX ACTIVE ENABLE ACKNOWLEDGED");
                    fb_console::set_color(fb_console::WHITE);
                    fb_println!(
                        "       RCID={} LCID=1 MSG#={}; response={} FIFO bytes",
                        report.remote_channel_id,
                        report.message_id,
                        report.response_fifo_bytes
                    );
                    fb_println!(
                        "       Polls version={} open={} request={}; frames TX={} RX={}",
                        report.version_polls,
                        report.open_polls,
                        report.request_polls,
                        report.tx_frames,
                        report.rx_frames
                    );
                    fb_println!(
                        "       Final AP2R head={:#x} R2AP tail={:#x}; no further vote sent",
                        report.final_tx_head,
                        report.final_rx_tail
                    );
                    fb_println!("       One RPM ACK only; GPU power, clocks and rendering unproven");
                }
                Err(error) => {
                    fb_console::set_color(fb_console::RED);
                    fb_println!("[STOP] RPM VDDCX ACTIVE ENABLE: {:?}", error);
                    fb_console::set_color(fb_console::WHITE);
                    fb_println!("       Request may have been sent; no retry or FIFO purge followed");
                    fb_println!("       No LOW_SVS/EBI/BIMC vote, GPU clock, SMMU, zap or PM4");
                    fb_println!("       Reboot to fastboot before any new handshake attempt");
                }
            }
            fb_println!("       VDDCX enable probe halts before DPU, touch and microSD");
            loop {
                unsafe { core::arch::asm!("wfi", options(nomem, nostack, preserves_flags)) };
            }
        }
        #[cfg(all(
            feature = "rpm_handshake_probe",
            not(any(
                feature = "rpm_vddcx_enable_probe",
                feature = "rpm_vddcx_low_svs_probe",
                feature = "rpm_gpu_bus_vote_probe"
            ))
        ))]
        {
            use arch::aarch64::drivers::rpm_glink;

            fb_println!("[ .. ] RPM GLINK handshake only; 1000 polls per phase");
            fb_println!("       Fresh guard; unrelated OPEN no-ACK; RPM RCID retained; no TX_DATA");
            fb_println!("       No VDDCX/EBI/BIMC vote, GPU clock, SMMU or zap");
            match rpm_glink::handshake_only() {
                Ok(report) => {
                    fb_console::set_color(fb_console::GREEN);
                    fb_println!("[DONE] RPM GLINK rpm_requests channel open");
                    fb_console::set_color(fb_console::WHITE);
                    fb_println!(
                        "       RCID={} LCID=1; entries={} AP2R={:#x}/{:#x} R2AP={:#x}/{:#x}",
                        report.remote_channel_id,
                        report.initial.declared_entries,
                        report.initial.tx.offset,
                        report.initial.tx.size,
                        report.initial.rx.offset,
                        report.initial.rx.size
                    );
                    fb_println!(
                        "       Polls version={} open={}; frames TX={} RX={}",
                        report.version_polls,
                        report.open_polls,
                        report.tx_frames,
                        report.rx_frames
                    );
                    fb_println!(
                        "       Final AP2R head={:#x} R2AP tail={:#x}; no resource request sent",
                        report.final_tx_head,
                        report.final_rx_tail
                    );
                }
                Err(error) => {
                    fb_console::set_color(fb_console::RED);
                    fb_println!("[STOP] RPM GLINK handshake-only: {:?}", error);
                    fb_console::set_color(fb_console::WHITE);
                    fb_println!("       No retry, FIFO purge or resource vote followed");
                    fb_println!("       Reboot to fastboot before any new handshake attempt");
                }
            }
            fb_println!("       Handshake probe halts before DPU, touch and microSD");
            loop {
                unsafe { core::arch::asm!("wfi", options(nomem, nostack, preserves_flags)) };
            }
        }
        #[cfg(all(feature = "rpm_probe", not(feature = "rpm_handshake_probe")))]
        {
            use arch::aarch64::drivers::rpm_msg_ram;

            fb_println!("[ .. ] RPM message-RAM inventory; 66 reads maximum");
            fb_println!("       No GLINK handshake, resource vote or APCS doorbell");
            match rpm_msg_ram::probe() {
                Ok(snapshot) => {
                    fb_console::set_color(fb_console::GREEN);
                    fb_println!("[DONE] RPM message-RAM TOC decoded; no writes");
                    fb_console::set_color(fb_console::WHITE);
                    fb_println!(
                        "       Entries={} AP2R off={:#x} size={:#x} tail/head={:#x}/{:#x}",
                        snapshot.declared_entries,
                        snapshot.tx.offset,
                        snapshot.tx.size,
                        snapshot.tx.tail,
                        snapshot.tx.head
                    );
                    fb_println!(
                        "       R2AP off={:#x} size={:#x} tail/head={:#x}/{:#x}",
                        snapshot.rx.offset,
                        snapshot.rx.size,
                        snapshot.rx.tail,
                        snapshot.rx.head
                    );
                    fb_println!(
                        "       Both FIFOs untouched={}; no handshake attempted",
                        snapshot.untouched()
                    );
                }
                Err(error) => {
                    fb_console::set_color(fb_console::RED);
                    fb_println!("[STOP] RPM message-RAM inventory: {:?}", error);
                    fb_console::set_color(fb_console::WHITE);
                    fb_println!("       Read-only failure; no handshake or doorbell followed");
                }
            }
            fb_println!("       RPM probe halts before DPU writes, touch and microSD");
            loop {
                unsafe { core::arch::asm!("wfi", options(nomem, nostack, preserves_flags)) };
            }
        }
        #[cfg(feature = "scm_probe")]
        {
            use arch::aarch64::drivers::qcom_scm::{self, Response};
            use arch::aarch64::drivers::qcom_scm_plan::Query;

            fb_println!("[ .. ] Querying SCM64 capabilities; no secure-state changes");
            fb_println!("       No PAS init/auth/reset, memory setup or aperture command");
            let report = |name: &str, response: Response| {
                fb_println!(
                    "       {:<30} status={:#x} result={:#x}",
                    name,
                    response.status as u64,
                    response.results[0]
                );
                response.boolean_result() == Some(true)
            };
            let smc64 = report(
                "SMC64 convention",
                qcom_scm::query(Query::Smc64Convention),
            );
            if !smc64 {
                fb_println!("       SCM64 self-query failed or is unavailable; stopping");
            } else {
                report(
                    "PAS auth/reset available",
                    qcom_scm::query(Query::PasAuthAndResetAvailability),
                );
                let support_query = report(
                    "PAS support query available",
                    qcom_scm::query(Query::PasIsSupportedAvailability),
                );
                report(
                    "GPU SMMU aperture available",
                    qcom_scm::query(Query::GpuSmmuApertureAvailability),
                );
                if support_query {
                    report(
                        "GPU PAS 13 supported",
                        qcom_scm::query(Query::GpuPasSupport),
                    );
                } else {
                    fb_println!("       GPU PAS 13 support not queried: command unavailable");
                }
            }
            fb_console::set_color(fb_console::GREEN);
            fb_println!("[DONE] SCM query inventory complete; no secure state changed");
            fb_console::set_color(fb_console::WHITE);
            fb_println!("       SCM probe halts before DPU writes, touch and microSD");
            loop {
                unsafe { core::arch::asm!("wfi", options(nomem, nostack, preserves_flags)) };
            }
        }
        #[cfg(feature = "gpu_bus_probe")]
        {
            use arch::aarch64::drivers::{gpu_gcc, gpu_gcc_bus};

            fb_println!("[ .. ] GPU GPLL0/GCC bus stage; GCC writes only");
            fb_println!("       No GPUCC/RCG/GDSC/GPU/GMU/SMMU or SCM changes");
            let before = gpu_gcc::probe();
            fb_println!(
                "       BEFORE GPLL0 mode={:#010x} op={:#010x} votes={:#010x}/{:#010x}",
                before.gpll0_mode,
                before.gpll0_opmode,
                before.gpll0_enable,
                before.gpu_gpll0_enable
            );
            fb_println!(
                "       BEFORE BIMC={:#010x} MEMNOC={:#010x} SNOC={:#010x}",
                before.bimc_gpu_axi,
                before.gpu_memnoc_gfx,
                before.gpu_snoc_dvm_gfx
            );
            match gpu_gcc_bus::enable(before) {
                Ok(report) => {
                    fb_console::set_color(fb_console::GREEN);
                    fb_println!("[DONE] GPU GPLL0/GCC bus stage complete");
                    fb_console::set_color(fb_console::WHITE);
                    fb_println!(
                        "       AFTER GPLL0 mode={:#010x} op={:#010x} votes={:#010x}/{:#010x}",
                        report.after.gpll0_mode,
                        report.after.gpll0_opmode,
                        report.after.gpll0_enable,
                        report.after.gpu_gpll0_enable
                    );
                    fb_println!(
                        "       AFTER BIMC={:#010x} MEMNOC={:#010x} SNOC={:#010x}",
                        report.after.bimc_gpu_axi,
                        report.after.gpu_memnoc_gfx,
                        report.after.gpu_snoc_dvm_gfx
                    );
                    fb_println!(
                        "       Polls MEMNOC={} SNOC={}; GPUCC/CX/GX unchanged",
                        report.memnoc_polls, report.snoc_polls
                    );
                }
                Err(error) => {
                    let after = gpu_gcc::probe();
                    fb_console::set_color(fb_console::RED);
                    fb_println!("[STOP] GPU GPLL0/GCC bus stage: {:?}", error);
                    fb_console::set_color(fb_console::WHITE);
                    fb_println!(
                        "       STOP BIMC={:#010x} MEMNOC={:#010x} SNOC={:#010x}",
                        after.bimc_gpu_axi,
                        after.gpu_memnoc_gfx,
                        after.gpu_snoc_dvm_gfx
                    );
                    fb_println!("       No implicit rollback; reboot to fastboot");
                }
            }
            fb_println!("       Bus probe halts before CX/GX, DPU, touch and microSD");
            loop {
                unsafe { core::arch::asm!("wfi", options(nomem, nostack, preserves_flags)) };
            }
        }
        #[cfg(feature = "gpu_power_probe")]
        {
            use arch::aarch64::drivers::{gpucc_power, gpucc_power_plan};

            fb_println!("[ .. ] GPU CX/GX cold power-up; GPUCC writes only");
            fb_println!("       No bus/PLL/RCG/branch, GPU/GMU/SMMU or SCM changes");
            let before = gpucc_power::cold_state();
            fb_println!(
                "       BEFORE CX={:#010x}/{:#010x} GX={:#010x} clamp={:#010x}",
                before.cx_gdscr,
                before.cx_gds_hw_ctrl,
                before.gx_gdscr,
                before.gx_clamp_io
            );
            match gpucc_power::power_up_cold(before) {
                Ok(report) => {
                    fb_console::set_color(fb_console::GREEN);
                    fb_println!("[DONE] GPU CX/GX cold power-up complete");
                    fb_console::set_color(fb_console::WHITE);
                    fb_println!(
                        "       AFTER CX={:#010x}/{:#010x} GX={:#010x} clamp={:#010x}",
                        report.after.cx_gdscr,
                        report.after.cx_gds_hw_ctrl,
                        report.after.gx_gdscr,
                        report.after.gx_clamp_io
                    );
                    fb_println!(
                        "       GX reset={:#010x}->{:#010x}; polls CX={} GX={}",
                        report.gx_reset_before,
                        report.gx_reset_after,
                        report.cx_polls,
                        report.gx_polls
                    );
                    fb_println!(
                        "       CX powered={} GX powered={}; clocks remain unchanged",
                        report.after.cx_gds_hw_ctrl & gpucc_power_plan::GDSC_POWER_ON != 0,
                        report.after.gx_gdscr & gpucc_power_plan::GDSC_POWER_ON != 0
                    );
                }
                Err(error) => {
                    let after = gpucc_power::cold_state();
                    fb_console::set_color(fb_console::RED);
                    fb_println!("[STOP] GPU CX/GX cold power-up: {:?}", error);
                    fb_console::set_color(fb_console::WHITE);
                    fb_println!(
                        "       STOP CX={:#010x}/{:#010x} GX={:#010x} clamp={:#010x}",
                        after.cx_gdscr,
                        after.cx_gds_hw_ctrl,
                        after.gx_gdscr,
                        after.gx_clamp_io
                    );
                    fb_println!("       No implicit power-off or retry; reboot to fastboot");
                }
            }
            fb_println!("       Power probe halts before DPU writes, touch and microSD");
            loop {
                unsafe { core::arch::asm!("wfi", options(nomem, nostack, preserves_flags)) };
            }
        }
        #[cfg(all(
            feature = "gpucc_probe",
            not(any(feature = "gpu_power_probe", feature = "gpu_bus_probe"))
        ))]
        {
            use arch::aarch64::drivers::{gpu_gcc, gpucc, gpucc_plan};

            fb_println!("[ .. ] Reading GPU clocks only; no GPU/GMU/SMMU access");
            fb_println!("       GPUCC+GCC: 35 bounded reads; no writes");
            let gpucc = gpucc::probe();
            for (name, pll) in [("PLL0", gpucc.pll0), ("PLL1", gpucc.pll1)] {
                fb_println!(
                    "       {}: mode={:#010x} user={:#010x}",
                    name,
                    pll.mode,
                    pll.user_control
                );
                fb_println!(
                    "       {}: op={:#010x} status={:#010x} output={} active={} lock={}",
                    name,
                    pll.opmode,
                    pll.status,
                    pll.output_enabled(),
                    pll.active_flag(),
                    pll.locked()
                );
            }
            let gfx_parent = gpucc.gfx3d_rcg.gfx_parent();
            let gfx_scale = gpucc.gfx3d_rcg.parent_scale();
            fb_println!(
                "       GFX3D RCG: cmd={:#010x} cfg={:#010x}",
                gpucc.gfx3d_rcg.command,
                gpucc.gfx3d_rcg.config
            );
            fb_println!(
                "       GFX3D: parent={} scale={}/{} root-en={} root-off={} update={}",
                match gfx_parent {
                    Some(parent) => parent.name(),
                    None => "UNKNOWN",
                },
                gfx_scale.0,
                gfx_scale.1,
                gpucc.gfx3d_rcg.root_enable_requested(),
                gpucc.gfx3d_rcg.root_off(),
                gpucc.gfx3d_rcg.update_pending()
            );
            let gmu_parent = gpucc.gmu_rcg.gmu_parent();
            let gmu_scale = gpucc.gmu_rcg.parent_scale();
            fb_println!(
                "       GMU RCG: cmd={:#010x} cfg={:#010x}",
                gpucc.gmu_rcg.command,
                gpucc.gmu_rcg.config
            );
            fb_println!(
                "       GMU: parent={} scale={}/{} root-en={} root-off={} update={}",
                match gmu_parent {
                    Some(parent) => parent.name(),
                    None => "UNKNOWN",
                },
                gmu_scale.0,
                gmu_scale.1,
                gpucc.gmu_rcg.root_enable_requested(),
                gpucc.gmu_rcg.root_off(),
                gpucc.gmu_rcg.update_pending()
            );
            for (branch, value) in gpucc_plan::BRANCHES.iter().zip(gpucc.branches) {
                fb_println!(
                    "       {:<15} raw={:#010x} {}={}",
                    branch.name,
                    value,
                    branch.request_name(),
                    branch.enable_or_vote_requested(value)
                );
                if let Some(clock_off) = branch.clock_off(value) {
                    fb_println!("       {:<15} clock-off={}", branch.name, clock_off);
                }
            }
            fb_println!(
                "       CX: gdscr={:#010x} hw-status={:#010x} powered={}",
                gpucc.cx_gdscr,
                gpucc.cx_gds_hw_ctrl,
                gpucc.cx_powered_on()
            );
            fb_println!(
                "       GX: gdscr={:#010x} clamp={:#010x} powered={}",
                gpucc.gx_gdscr,
                gpucc.gx_clamp_io,
                gpucc.gx_powered_on()
            );
            let gcc = gpu_gcc::probe();
            fb_println!(
                "       GCC GPLL0: mode={:#010x} user={:#010x} op={:#010x} status={:#010x}",
                gcc.gpll0_mode,
                gcc.gpll0_user_control,
                gcc.gpll0_opmode,
                gcc.gpll0_status
            );
            fb_println!(
                "       GPLL0: output={} active={} lock={} vote={}",
                gcc.gpll0_output_enabled(),
                gcc.gpll0_active(),
                gcc.gpll0_locked(),
                gcc.gpll0_vote()
            );
            fb_println!(
                "       GCC GPLL0 votes: raw={:#010x} gpu-main={} gpu-even={}",
                gcc.gpu_gpll0_enable,
                gcc.gpu_gpll0_vote(),
                gcc.gpu_gpll0_div_vote()
            );
            fb_println!(
                "       GCC BIMC_GPU_AXI={:#010x} enable={} clock-off=n/a",
                gcc.bimc_gpu_axi,
                gcc.bimc_gpu_axi_requested()
            );
            fb_println!(
                "       GCC MEMNOC={:#010x} vote={} clock-off={}",
                gcc.gpu_memnoc_gfx,
                gcc.memnoc_vote(),
                gcc.memnoc_clock_off()
            );
            fb_println!(
                "       GCC SNOC_DVM={:#010x} enable={} clock-off={}",
                gcc.gpu_snoc_dvm_gfx,
                gcc.snoc_dvm_requested(),
                gcc.snoc_dvm_clock_off()
            );
            fb_println!("       No frequency inferred; PLL/post-divider evidence is incomplete");
            fb_console::set_color(fb_console::GREEN);
            fb_println!("[DONE] GPUCC inventory complete; no clocks or domains changed");
            fb_console::set_color(fb_console::WHITE);
            fb_println!("       GPUCC probe halts before DPU writes, touch and microSD");
            loop {
                unsafe { core::arch::asm!("wfi", options(nomem, nostack, preserves_flags)) };
            }
        }
        #[cfg(feature = "dpu_flip")]
        {
            fb_println!("[ .. ] Preparing guarded EL0 DPU double buffering");
            match arch::aarch64::drivers::flip::initialize() {
                Ok(address) => {
                    fb_console::set_color(fb_console::GREEN);
                    fb_println!("[ OK ] DPU flip heap={:#x}; ABL remains front until EL0", address);
                    fb_console::set_color(fb_console::WHITE);
                }
                Err(error) => {
                    fb_console::set_color(fb_console::MUTED);
                    fb_println!("[WARN] DPU flip unavailable: {:?}; copy fallback", error);
                    fb_console::set_color(fb_console::WHITE);
                }
            }
        }
        #[cfg(feature = "dpu_overlay")]
        {
            fb_println!("[ .. ] Preparing guarded DMA0 touch cursor");
            match arch::aarch64::drivers::shell_overlay::initialize() {
                Ok(address) => {
                    fb_console::set_color(fb_console::GREEN);
                    fb_println!("[ OK ] DMA0 cursor heap={:#x}; no write until EL0 touch", address);
                    fb_console::set_color(fb_console::WHITE);
                }
                Err(error) => {
                    fb_console::set_color(fb_console::MUTED);
                    fb_println!("[WARN] DMA0 cursor unavailable: {:?}; software fallback", error);
                    fb_console::set_color(fb_console::WHITE);
                }
            }
        }
        #[cfg(feature = "dpu_compositor")]
        {
            fb_println!("[ .. ] Preparing guarded double-buffered DMA0 UI layer");
            match arch::aarch64::drivers::shell_compositor::initialize() {
                Ok(addresses) => {
                    fb_console::set_color(fb_console::GREEN);
                    fb_println!("[ OK ] DMA0 UI heap={:#x}/{:#x}; no write until EL0", addresses[0], addresses[1]);
                    fb_console::set_color(fb_console::WHITE);
                }
                Err(error) => {
                    fb_console::set_color(fb_console::MUTED);
                    fb_println!("[WARN] DMA0 UI unavailable: {:?}; software fallback", error);
                    fb_console::set_color(fb_console::WHITE);
                }
            }
        }
        let (heap_free, _) = heap::heap_stats();
        fb_println!("[MEM] DPU setup complete: {} KiB heap free", heap_free >> 10);
        #[cfg(all(feature = "dpu_probe", not(feature = "dpu_flip")))]
        {
        // ABL owns the live panel/DSI pipeline. Inspect it without a reset so a
        // future DPU commit can reuse the working timing and source format.
        fb_println!("[ .. ] Reading DPU registers; no writes or reset");
        let dpu = arch::aarch64::drivers::dpu::probe();
        fb_println!(
            "       DPU: MDSS={:#x} MDP={:#x} VBIF={:#x}",
            dpu.mdss_revision,
            dpu.mdp_revision,
            dpu.vbif_version
        );
        fb_println!(
            "       DPU: VIG0 addr={:#x} stride={} out={}x{} linear={}",
            dpu.vig0.address,
            dpu.vig0.stride,
            dpu.vig0.width(),
            dpu.vig0.height(),
            dpu.vig0.is_linear()
        );
        fb_println!(
            "       DPU: DMA0 addr={:#x} stride={} out={}x{} linear={}",
            dpu.dma0.address,
            dpu.dma0.stride,
            dpu.dma0.width(),
            dpu.dma0.height(),
            dpu.dma0.is_linear()
        );
        fb_println!(
            "       VIG0: src={:#x} out={:#x} fmt={:#x} unpack={:#x}",
            dpu.vig0.source_size,
            dpu.vig0.output_size,
            dpu.vig0.format,
            dpu.vig0.unpack
        );
        fb_println!(
            "       VIG0: xy={:#x}/{:#x} op={:#x} ubwc={:#x} fetch={:#x} mrect={:#x}",
            dpu.vig0.source_xy,
            dpu.vig0.output_xy,
            dpu.vig0.operation_mode,
            dpu.vig0.ubwc_control,
            dpu.vig0.fetch_config,
            dpu.vig0.multirect_mode
        );
        fb_println!(
            "       DMA0: src={:#x} out={:#x} xy={:#x}/{:#x}",
            dpu.dma0.source_size,
            dpu.dma0.output_size,
            dpu.dma0.source_xy,
            dpu.dma0.output_xy
        );
        fb_println!(
            "       DMA0: fmt={:#x} unpack={:#x} op={:#x} ubwc={:#x} fetch={:#x} mrect={:#x}",
            dpu.dma0.format,
            dpu.dma0.unpack,
            dpu.dma0.operation_mode,
            dpu.dma0.ubwc_control,
            dpu.dma0.fetch_config,
            dpu.dma0.multirect_mode
        );
        fb_println!(
            "       CLK: ctrl0={:#x} ctrl1={:#x}",
            dpu.clock_control0,
            dpu.clock_control1
        );
        fb_println!(
            "       CTL: top={:#x} start={:#x} flush={:#x}",
            dpu.ctl_top,
            dpu.ctl_start,
            dpu.ctl_flush
        );
        fb_println!(
            "       CTL: layer0={:#x} ext={:#x} active={:#x}",
            dpu.ctl_layer0,
            dpu.ctl_layer0_ext,
            dpu.ctl_layer_active
        );
        fb_println!(
            "       CTL: fetch={:#x} pipe-active={:#x}",
            dpu.ctl_fetch_pipe_active,
            dpu.ctl_pipe_active
        );
        fb_println!(
            "       CTL: intf={:#x} master={:#x}",
            dpu.ctl_interface_active,
            dpu.ctl_interface_master
        );
        fb_println!(
            "       LM0: op={:#x} out={:#x} blend0={:#x} alpha0={:#x}",
            dpu.layer_operation_mode,
            dpu.layer_output_size,
            dpu.layer_blend0_operation,
            dpu.layer_blend0_constant_alpha
        );
        fb_println!(
            "       LM0: blend1={:#x} alpha1={:#x}",
            dpu.layer_blend1_operation,
            dpu.layer_blend1_constant_alpha
        );
        fb_println!(
            "       LM0: border0={:#x} border1={:#x}",
            dpu.layer_border_color0,
            dpu.layer_border_color1
        );
        fb_println!(
            "       PP0: tear={:#x} sync={:#x} dsc={:#x} refresh={:#x}",
            dpu.pingpong_tear_check,
            dpu.pingpong_sync_config_vsync,
            dpu.pingpong_dsc_mode,
            dpu.pingpong_autorefresh
        );
        fb_println!(
            "       PP0: height={:#x} init={:#x} int={:#x}",
            dpu.pingpong_sync_height,
            dpu.pingpong_vsync_initial,
            dpu.pingpong_interrupt_count
        );
        fb_println!(
            "       PP0: output-line={} write-line={}",
            dpu.pingpong_output_line_count,
            dpu.pingpong_line_count
        );
        fb_println!(
            "       INTF1: cfg={:#x} enable={:#x} hsync={:#x}",
            dpu.interface_config,
            dpu.interface_timing_enable,
            dpu.interface_hsync_control
        );
        fb_println!(
            "       INTF1: vsync={:#x} pulse={:#x} lines={:#x}",
            dpu.interface_vsync_period,
            dpu.interface_vsync_pulse_width,
            dpu.interface_frame_line_count_enable
        );
        fb_println!(
            "       INTF1: hact={:#x} vstart={:#x} vend={:#x}",
            dpu.interface_active_hctl,
            dpu.interface_active_vertical_start,
            dpu.interface_active_vertical_end
        );
        fb_println!(
            "       INTF1: frames={} current-line={}",
            dpu.interface_frame_count,
            dpu.interface_line_count
        );
        #[cfg(feature = "smmu_probe")]
        let smmu = arch::aarch64::drivers::smmu::probe();
        #[cfg(feature = "smmu_probe")]
        {
            fb_println!("[ .. ] Reading display SMMU streams; no writes");
            fb_println!(
                "       SMMU: ctrl={:#x} id0={:#x} id1={:#x} id2={:#x} id7={:#x}",
                smmu.control,
                smmu.id0,
                smmu.id1,
                smmu.id2,
                smmu.id7
            );
            fb_println!(
                "       SMMU: client-pd={} exids={} global-fault={:#x} syn={:#x}/{:#x}",
                smmu.client_power_down(),
                smmu.extended_ids(),
                smmu.global_fault,
                smmu.global_fault_syndrome0,
                smmu.global_fault_syndrome1
            );
            match smmu.layout {
                Ok(layout) => fb_println!(
                    "       SMMU: groups={} banks={} pgshift={} cbpage={} matches={}",
                    layout.mapping_groups,
                    layout.context_banks,
                    layout.page_shift,
                    layout.context_page,
                    smmu.match_count
                ),
                Err(error) => fb_println!("[WARN] SMMU layout rejected: {:?}", error),
            }
            for stream in smmu.matches.iter().filter(|stream| stream.present) {
                fb_println!(
                    "       SID={:#x} group={} SMR={:#x} S2CR={:#x}",
                    stream.sid,
                    stream.group,
                    stream.smr,
                    stream.s2cr
                );
                if !stream.translated() {
                    fb_println!("       SID={:#x}: bypass/fault; no context read", stream.sid);
                } else if let Some(error) = stream.context_error {
                    fb_println!("       SID={:#x}: invalid context: {:?}", stream.sid, error);
                } else {
                    fb_println!(
                        "       CB{} @{:#x}: ctl={:#x} tcr={:#x}",
                        stream.context_bank(),
                        stream.context_address,
                        stream.context.control,
                        stream.context.translation_control
                    );
                    fb_println!(
                        "       CB{}: ttbr0={:#x} ttbr1={:#x}",
                        stream.context_bank(),
                        stream.context.ttbr0,
                        stream.context.ttbr1
                    );
                    fb_println!(
                        "       CB{}: cbar={:#x} cba2r={:#x} fault-sid={:#x}",
                        stream.context_bank(),
                        stream.cbar,
                        stream.cba2r,
                        stream.fault_stream
                    );
                    fb_println!(
                        "       CB{}: fsr={:#x} far={:#x} fsyn={:#x}",
                        stream.context_bank(),
                        stream.context.fault_status,
                        stream.context.fault_address,
                        stream.context.fault_syndrome
                    );
                }
            }
            if smmu.match_count == 0 && smmu.layout.is_ok() {
                fb_println!("       SMMU: no display SMR match; global bypass may apply");
            }
        }
        #[cfg(feature = "heap_fb_probe")]
        {
            fb_println!("[ .. ] Guarded heap framebuffer; VIG0 only, auto-restore");
            fb_println!("       Expected for 5s: 8 stripes, black lines, white corners");
            match arch::aarch64::drivers::heap_fb::run(&dpu, &smmu) {
                Ok(report) => {
                    fb_println!(
                        "       HEAP={:#x}: readback={:#x} flush={}/{:#x}/{:#x}",
                        report.heap_address,
                        report.heap.address_readback,
                        report.heap.flush_attempted,
                        report.heap.flush_immediate,
                        report.heap.flush_after_50ms
                    );
                    fb_println!(
                        "       RESTORE: readback={:#x} flush={}/{:#x}/{:#x} wait={}ms",
                        report.restore.address_readback,
                        report.restore.flush_attempted,
                        report.restore.flush_immediate,
                        report.restore.flush_after_50ms,
                        report.restore.idle_wait_ms
                    );
                    fb_println!(
                        "       SMMU after: global={:#x} matches={}",
                        report.smmu_after.global_fault,
                        report.smmu_after.match_count
                    );
                    for stream in report.smmu_after.matches.iter().filter(|stream| stream.present) {
                        fb_println!(
                            "       SID={:#x} after: fsr={:#x} far={:#x}",
                            stream.sid,
                            stream.context.fault_status,
                            stream.context.fault_address
                        );
                    }
                    if report.heap_succeeded() && report.restored() && report.no_new_display_fault() {
                        fb_console::set_color(fb_console::GREEN);
                        fb_println!("[DONE] Heap commit and ABL restore passed register checks");
                        fb_println!("       Visual heap pattern still requires user confirmation");
                    } else {
                        fb_console::set_color(fb_console::RED);
                        fb_println!(
                            "[WARN] Heap={} restore={} no-new-fault={}; inspect values above",
                            report.heap_succeeded(),
                            report.restored(),
                            report.no_new_display_fault()
                        );
                    }
                    fb_console::set_color(fb_console::WHITE);
                }
                Err(error) => {
                    fb_console::set_color(fb_console::RED);
                    fb_println!("[SKIP] Heap framebuffer: {:?}; no source-address write", error);
                    fb_console::set_color(fb_console::WHITE);
                }
            }
        }
        #[cfg(feature = "overlay_probe")]
        {
            fb_println!("[ .. ] Guarded DMA0 overlay; VIG0/clocks/timing unchanged");
            if arch::aarch64::drivers::overlay::FULLSCREEN {
                fb_println!("       FULLSCREEN ARGB 1080x2400; transparent VIG0 window");
                fb_println!("       Expected 5s: white edge; red / 50% green / clear bands");
            } else {
                fb_println!("       Expected for 5s: centered 320px tile, 4 colors, white border");
            }
            match arch::aarch64::drivers::overlay::run(&dpu, &smmu) {
                Ok(report) => {
                    fb_println!(
                        "       APPLY @{:#x}: plane={} addr={:#x} layer={:#x}",
                        report.heap_address,
                        report.apply.plane_readback_valid,
                        report.apply.address_readback,
                        report.apply.layer_readback
                    );
                    fb_println!(
                        "       APPLY: blend={:#x} alpha={:#x} flush={}/{:#x}/{:#x}",
                        report.apply.blend_readback,
                        report.apply.alpha_readback,
                        report.apply.flush_attempted,
                        report.apply.flush_immediate,
                        report.apply.flush_after_50ms
                    );
                    fb_println!(
                        "       APPLY: frames={}->{} visible-window={}ms",
                        report.apply.frame_before,
                        report.apply.frame_after,
                        report.visible_window_ms
                    );
                    fb_println!(
                        "       RESTORE: plane={} addr={:#x} layer={:#x}",
                        report.restore.plane_readback_valid,
                        report.restore.address_readback,
                        report.restore.layer_readback
                    );
                    fb_println!(
                        "       RESTORE: blend={:#x} alpha={:#x} flush={}/{:#x}/{:#x}",
                        report.restore.blend_readback,
                        report.restore.alpha_readback,
                        report.restore.flush_attempted,
                        report.restore.flush_immediate,
                        report.restore.flush_after_50ms
                    );
                    fb_println!(
                        "       RESTORE: frames={}->{} idle-wait={}ms",
                        report.restore.frame_before,
                        report.restore.frame_after,
                        report.restore.idle_wait_ms
                    );
                    fb_println!(
                        "       SMMU after: global={:#x} matches={}",
                        report.smmu_after.global_fault,
                        report.smmu_after.match_count
                    );
                    for stream in report.smmu_after.matches.iter().filter(|stream| stream.present) {
                        fb_println!(
                            "       SID={:#x} after: fsr={:#x} far={:#x}",
                            stream.sid,
                            stream.context.fault_status,
                            stream.context.fault_address
                        );
                    }
                    if report.applied() && report.restored() && report.no_new_display_fault() {
                        fb_console::set_color(fb_console::GREEN);
                        fb_println!("[DONE] DMA0/LM0 commit and ABL restore passed register checks");
                        fb_println!("       Visual hardware composition still requires user confirmation");
                    } else {
                        fb_console::set_color(fb_console::RED);
                        fb_println!(
                            "[WARN] Overlay={} restore={} no-new-fault={}; inspect values above",
                            report.applied(),
                            report.restored(),
                            report.no_new_display_fault()
                        );
                    }
                    fb_console::set_color(fb_console::WHITE);
                }
                Err(error) => {
                    fb_console::set_color(fb_console::RED);
                    fb_println!("[SKIP] DMA0 overlay: {:?}; no composition write", error);
                    fb_console::set_color(fb_console::WHITE);
                }
            }
        }
        #[cfg(all(
            feature = "dpu_shadow_probe",
            not(any(
                feature = "dpu_commit_probe",
                feature = "heap_fb_probe",
                feature = "overlay_probe"
            ))
        ))]
        {
            fb_println!("[ .. ] Shadow test: identical source address only");
            match arch::aarch64::drivers::dpu::verify_shadow_address(&dpu) {
                Ok((pipe, before, after)) if before == after => {
                    fb_console::set_color(fb_console::GREEN);
                    fb_println!(
                        "[DONE] {:?} source readback={:#x}; no CTL flush",
                        pipe,
                        after
                    );
                    fb_console::set_color(fb_console::WHITE);
                }
                Ok((pipe, before, after)) => {
                    fb_console::set_color(fb_console::RED);
                    fb_println!(
                        "[WARN] {:?} source readback {:#x} != {:#x}",
                        pipe,
                        after,
                        before
                    );
                    fb_console::set_color(fb_console::WHITE);
                }
                Err(error) => {
                    fb_println!("[SKIP] Shadow test: {:?}; no MMIO writes", error);
                }
            }
        }
        #[cfg(all(
            feature = "dpu_commit_probe",
            not(any(feature = "heap_fb_probe", feature = "overlay_probe"))
        ))]
        {
            fb_println!("[ .. ] Identical commit: selected source flush only");
            match arch::aarch64::drivers::dpu::commit_identical_frame(&dpu) {
                Ok(report) => {
                    fb_println!(
                        "       {:?}: mask={:#x} flush now={:#x} after50ms={:#x}",
                        report.pipe,
                        report.flush_mask,
                        report.flush_immediate,
                        report.flush_after_50ms
                    );
                    if report.flush_after_50ms & report.flush_mask == 0
                        && report.source_after == report.address
                    {
                        fb_console::set_color(fb_console::GREEN);
                        fb_println!(
                            "[DONE] {:?} identical commit; addr={:#x}; no CTL_START",
                            report.pipe,
                            report.source_after
                        );
                    } else {
                        fb_console::set_color(fb_console::RED);
                        fb_println!(
                            "[WARN] {:?} commit: addr={:#x} flush={:#x}",
                            report.pipe,
                            report.source_after,
                            report.flush_after_50ms
                        );
                    }
                    fb_console::set_color(fb_console::WHITE);
                }
                Err(error) => {
                    fb_console::set_color(fb_console::RED);
                    fb_println!("[SKIP] Identical commit: {:?}; no CTL flush", error);
                    fb_console::set_color(fb_console::WHITE);
                }
            }
        }
        #[cfg(not(any(feature = "dpu_shadow_probe", feature = "overlay_probe")))]
        {
            fb_console::set_color(fb_console::GREEN);
            fb_println!("[DONE] DPU probe complete; all registers unchanged");
            fb_console::set_color(fb_console::WHITE);
        }
        fb_println!("       Diagnostic halts before touch and microSD");
        loop {
            unsafe { core::arch::asm!("wfi", options(nomem, nostack, preserves_flags)) };
        }
        }

        fb_println!("[ .. ] Probing FocalTech touch on GENI SE2");
        early_fb::block(5, 0x00ff_ffff);
        match arch::aarch64::drivers::touch::initialize() {
            Ok(id) => {
                early_fb::block(5, 0x0000_ff00);
                fb_console::set_color(fb_console::GREEN);
                fb_println!("[ OK ] Touch controller chip ID: {:#04x}", id);
            }
            Err(error) => {
                early_fb::block(5, 0x00ff_0000);
                fb_console::set_color(fb_console::MUTED);
                fb_println!("[WARN] Touch unavailable: {:?}", error);
            }
        }
        fb_console::set_color(fb_console::WHITE);

        // Physical Topaz with real touch and DMA0. Skip the entire SD path,
        // including host setup, even when the embedded image is invalid.
        #[cfg(feature = "ram_shell")]
        {
            const INIT: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/nox-init.elf"));
            const _: () = assert!(!INIT.is_empty());
            fb_println!("[LOAD] RAM shell V1 embedded init {} bytes", INIT.len());
            match elf::load_bytes(INIT) {
                Ok(loaded) => {
                    fb_println!("[ .. ] RAM shell entering EL0 at {:#x}", loaded.entry_point);
                    if let Err(error) = process::start(&loaded) {
                        fb_println!("[FAIL] RAM shell EL0 {:?}", error);
                    }
                }
                Err(error) => fb_println!("[FAIL] RAM shell ELF {:?}", error),
            }
        }
        #[cfg(not(feature = "ram_shell"))]
        {
        // Initialize SDHCI driver
        fb_println!("[ .. ] Probing microSD host at 0x04784000");
        match arch::aarch64::drivers::sdhci::init() {
            Ok(_) => {
                early_fb::block(1, 0x0000_ff00); // Green = SD OK
                fb_console::set_color(fb_console::GREEN);
                fb_println!("[ OK ] microSD card initialized");
                fb_console::set_color(fb_console::WHITE);

                // Mount root filesystem from microSD
                fb_println!("[ .. ] Mounting ext4 root filesystem");
                match fs::ext4::mount_root() {
                    Ok(_) => {
                        early_fb::block(2, 0x0000_ff00); // Green = ext4 OK
                        fb_console::set_color(fb_console::GREEN);
                        fb_println!("[ OK ] ext4 root mounted");
                        fb_console::set_color(fb_console::WHITE);

                        // Load init from microSD
                        let (heap_free, _) = heap::heap_stats();
                        fb_println!("[MEM] Before init load: {} KiB heap free", heap_free >> 10);
                        fb_println!("[ .. ] Loading /sbin/init");
                        match elf::load_elf("/sbin/init") {
                            Ok(loaded) => {
                                early_fb::block(3, 0x0000_ff00); // Green = init loaded
                                fb_console::set_color(fb_console::CYAN);
                                fb_println!("[LOAD] init ELF entry: {:#x}", loaded.entry_point);
                                let (heap_free, _) = heap::heap_stats();
                                fb_println!("[MEM] Init segments loaded: {} KiB heap free", heap_free >> 10);
                                fb_println!("[ .. ] Enabling MMU and entering EL0");
                                early_fb::block(4, 0x00ff_ffff); // Cyan = entering EL0
                                match process::start(&loaded) {
                                    Ok(()) => unreachable!(),
                                    Err(error) => {
                                        fb_console::set_color(fb_console::RED);
                                        fb_println!("[FAIL] EL0 init: {:?}", error);
                                        fb_console::set_color(fb_console::WHITE);
                                        early_fb::block(4, 0x00ff_0000);
                                    }
                                }
                            }
                            Err(error) => {
                                early_fb::block(3, 0x00ff_0000); // Red = init load failed
                                fb_console::set_color(fb_console::RED);
                                fb_println!("[FAIL] /sbin/init: {:?}", error);
                                fb_console::set_color(fb_console::WHITE);
                            }
                        }
                    }
                    Err(error) => {
                        early_fb::block(2, 0x00ff_0000); // Red = ext4 mount failed
                        fb_console::set_color(fb_console::RED);
                        fb_println!("[FAIL] ext4 mount: {:?}", error);
                        fb_console::set_color(fb_console::WHITE);
                    }
                }
            }
            Err(error) => {
                early_fb::block(1, 0x00ff_0000); // Red = SD init failed
                fb_console::set_color(fb_console::RED);
                fb_println!("[FAIL] SDHCI: {:?}", error);
                fb_console::set_color(fb_console::WHITE);
            }
        }
        }

        }
        fb_println!("[ .. ] Kernel idle; waiting for interrupts");
    }

    // QEMU virt : UART PL011 à 0x0900_0000
    #[cfg(not(feature = "sm6225"))]
    {
        const UART_BASE: u64 = 0x0900_0000;
        let ptr = UART_BASE as *mut u8;
        unsafe {
            core::ptr::write_volatile(ptr, b'K');
            core::ptr::write_volatile(ptr, b'R');
            core::ptr::write_volatile(ptr, b'S');
            core::ptr::write_volatile(ptr, b'\n');
        }

        arch::aarch64::drivers::uart::init_early();
        arch::aarch64::drivers::uart::puts("RUST: kernel_init entered\n");
        arch::aarch64::drivers::uart::puts("=== Nox Kernel Starting ===\n");
        heap::init();
        let mut heap_test = alloc::vec::Vec::new();
        heap_test.push(0x4e4f_585f_4845_4150u64);
        if heap_test.as_slice() == [0x4e4f_585f_4845_4150] {
            arch::aarch64::drivers::uart::puts("RUST: physical heap allocation OK\n");
        } else {
            arch::aarch64::drivers::uart::puts("RUST: physical heap allocation FAILED\n");
        }
        arch::aarch64::drivers::uart::puts("Kernel initialized successfully (minimal mode)\n");
        const INIT_ELF: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/nox-init.elf"));
        if INIT_ELF.is_empty() {
            arch::aarch64::drivers::uart::puts("RUST: embedded init is missing\n");
        } else {
            match elf::load_bytes(INIT_ELF) {
                Ok(loaded) => {
                    arch::aarch64::drivers::uart::puts("RUST: entering embedded init at EL0\n");
                    if process::start(&loaded).is_err() {
                        arch::aarch64::drivers::uart::puts("RUST: EL0 process startup failed\n");
                    }
                }
                Err(_) => arch::aarch64::drivers::uart::puts("RUST: embedded init ELF invalid\n"),
            }
        }
    }

    // Simple loop with WFI
    loop {
        unsafe { core::arch::asm!("wfi") };
    }
}

/// Panic handler
#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    log::error!("KERNEL PANIC: {}", info);
    loop {
        unsafe { core::arch::asm!("wfi") };
    }
}

/// Allocation error handler
#[alloc_error_handler]
fn alloc_error(layout: core::alloc::Layout) -> ! {
    panic!("Allocation failed: {:?}", layout);
}

/// Kernel version
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Kernel build info
pub fn build_info() -> &'static str {
    concat!(
        "Nox Kernel ", env!("CARGO_PKG_VERSION"), "\n",
        "Target: aarch64-unknown-none-softfloat"
    )
}