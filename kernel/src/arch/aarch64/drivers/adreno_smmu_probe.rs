//! GPUCC HLOS1 clock vote followed by read-only SMMU stream inventory.
use super::super::{
    registers::{
        mmio::{read32, write32},
        sm6225::GPUCC_BASE,
    },
    timer,
};
use super::{adreno_smmu_plan as plan, gpu_gcc, gpucc_plan::offset};
use crate::fb_println;

pub fn probe() {
    let clk = GPUCC_BASE + offset::HLOS1_VOTE_GPU_SMMU;
    let ready = || {
        gpu_gcc::probe().bus_stage_verified()
            && read32(GPUCC_BASE + offset::AHB_CBCR) & 1 != 0
            && read32(GPUCC_BASE + offset::CX_GDS_HW_CTRL) >> 31 == 1
    };
    if !ready() {
        fb_println!("[STOP] SMMU clock prerequisites");
        return;
    }
    fb_println!("[ .. ] SMMU HLOS1 vote before={:#x}", read32(clk));
    let polls = plan::clock_vote(
        || read32(clk),
        |v| {
            write32(clk, v);
            unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
        },
        || timer::busy_wait_us(1),
    );
    fb_println!("HLOS1 after={:#x} polls={:?}", read32(clk), polls);
    if polls.is_none() || !ready() || read32(clk) & 0x80000001 != 1 {
        fb_println!("[STOP] SMMU clock");
        return;
    }
    let global = |offset| {
        let addr = plan::ADRENO_SMMU_BASE + offset;
        fb_println!("[ RD ] SMMU {:#x}", addr);
        let value = read32(addr);
        fb_println!("       {:#010x}", value);
        value
    };
    let id0 = global(plan::ID0);
    if id0 & (1 << 27) == 0 || matches!(id0, u32::MAX | 0xdeadbeef) {
        fb_println!("[STOP] SMMU ID0");
        return;
    }
    let id1 = global(plan::ID1);
    let cr0 = global(plan::SCR0);
    let Some(info) = plan::inventory(id0, id1, cr0) else {
        fb_println!("[STOP] SMMU layout");
        return;
    };
    fb_println!(
        "Groups={} banks={} EXID={} CLIENTPD={}",
        info.groups,
        info.banks,
        info.extended,
        cr0 & 1
    );
    #[cfg(feature = "rpm_gpu_cb0_probe")]
    let mut groups = plan::Groups::default();
    let mut counts = [0u16; 3];
    for group in 0..info.groups {
        if group % 16 == 0 {
            fb_println!("[ RD ] SMR/S2CR from {}", group);
        }
        let smr = read32(plan::mapping_register(plan::SMR, group).unwrap());
        let route = read32(plan::mapping_register(plan::S2CR, group).unwrap());
        if [smr, route]
            .iter()
            .any(|&v| matches!(v, u32::MAX | 0xdeadbeef))
        {
            fb_println!("[STOP] Invalid group {}", group);
            return;
        }
        #[cfg(feature = "rpm_gpu_cb0_probe")]
        {
            fb_println!("G{} SMR={:#010x} S2CR={:#010x}", group, smr, route);
            if groups.record(smr, route, &info).is_err() {
                fb_println!("[STOP] Invalid context index");
                return;
            }
        }
        for sid in plan::EXPECTED_SIDS {
            if plan::stream_matches(smr, route, info.extended, sid) {
                counts[sid as usize] += 1;
                fb_println!(
                    "SID{} group={} SMR={:#x} S2CR={:#x}",
                    sid,
                    group,
                    smr,
                    route
                );
                fb_println!("       {:?}", plan::decode_route(route, info.banks));
            }
        }
    }
    fb_println!("[DONE] SMMU matches SID0/1/2={:?}", counts);

    #[cfg(feature = "rpm_gpu_cb0_probe")]
    {
        fb_println!(
            "Invalid groups={} CB0 routed={}",
            groups.invalid,
            groups.uses_cb0
        );
        if !plan::cb0_layout(id0, id1, cr0)
            || counts != [0; 3]
            || groups.uses_cb0
            || !ready()
            || read32(clk) & 0x80000001 != 1
        {
            fb_println!("[STOP] Unexpected layout, routing or clocks");
            return;
        }
        fb_println!("Unmatched streams fault. CB0 inventory");
        let mut values = [0; 7];
        for (i, (name, addr)) in plan::cb0_registers().into_iter().enumerate() {
            fb_println!("[ RD ] {} {:#x}", name, addr);
            let value = read32(addr);
            fb_println!("       {:#010x}", value);
            if matches!(value, u32::MAX | 0xdeadbeef) {
                fb_println!("[STOP] Invalid {}", name);
                return;
            }
            values[i] = value;
        }
        let [id2, gfsr, cbar, cba2r, sctlr, _, fsr] = values;
        fb_println!(
            "4K={} TYPE={} VA64={} ENABLE={}",
            (id2 >> 12) & 1,
            (cbar >> 16) & 3,
            cba2r & 1,
            sctlr & 1
        );
        fb_println!("[DONE] CB0 inventory GFSR={:#x} FSR={:#x}", gfsr, fsr);
        #[cfg(feature = "rpm_gpu_vm_probe")]
        if groups.invalid == 4
            && id2 == 0x5511
            && gfsr == 0
            && super::adreno_vm::fsr_clean(fsr as u64)
            && cbar == 0
            && cba2r == 0
            && sctlr & 1 == 0
            && ready()
            && read32(clk) & 0x80000001 == 1
        {
            super::adreno_vm::probe();
        } else {
            fb_println!("[STOP] VM prerequisites");
        }
    }
}
