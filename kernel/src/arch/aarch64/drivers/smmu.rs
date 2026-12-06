//! Read-only ARM SMMU v2 inventory for the SM6225 display streams.
//!
//! ABL may leave the DPU in translation or bypass mode. Record the distinction
//! before considering a source address outside ABL's framebuffer reservation.
//! This module deliberately has no MMIO write path and never resets the SMMU.

use super::super::registers::mmio::{read32, read64};
use super::smmu_plan::{self, APPS_SMMU_BASE, DISPLAY_STREAMS};

mod regs {
    pub const SCR0: u64 = 0x000;
    pub const ID0: u64 = 0x020;
    pub const ID1: u64 = 0x024;
    pub const ID2: u64 = 0x028;
    pub const ID7: u64 = 0x03c;
    pub const SGFSR: u64 = 0x048;
    pub const SGFSYNR0: u64 = 0x050;
    pub const SGFSYNR1: u64 = 0x054;
    pub const SMR: u64 = 0x800;
    pub const S2CR: u64 = 0xc00;

    pub const CB_SCTLR: u64 = 0x00;
    pub const CB_TTBR0: u64 = 0x20;
    pub const CB_TTBR1: u64 = 0x28;
    pub const CB_TCR: u64 = 0x30;
    pub const CB_FSR: u64 = 0x58;
    pub const CB_FAR: u64 = 0x60;
    pub const CB_FSYNR0: u64 = 0x68;
}

const MAX_MATCHES: usize = 4;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ContextSnapshot {
    pub control: u32,
    pub translation_control: u32,
    pub ttbr0: u64,
    pub ttbr1: u64,
    pub fault_status: u32,
    pub fault_address: u64,
    pub fault_syndrome: u32,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct StreamSnapshot {
    pub present: bool,
    pub sid: u16,
    pub group: u16,
    pub smr: u32,
    pub s2cr: u32,
    pub context_address: u64,
    pub context_error: Option<smmu_plan::LayoutError>,
    pub cbar: u32,
    pub cba2r: u32,
    pub fault_stream: u32,
    pub context: ContextSnapshot,
}

impl StreamSnapshot {
    /// S2CR.TYPE == 0 selects translation; 1 is bypass and 2 is fault.
    pub const fn translated(&self) -> bool {
        (self.s2cr >> 16) & 3 == 0
    }

    pub const fn context_bank(&self) -> u8 {
        (self.s2cr & 0xff) as u8
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Snapshot {
    pub control: u32,
    pub id0: u32,
    pub id1: u32,
    pub id2: u32,
    pub id7: u32,
    pub global_fault: u32,
    pub global_fault_syndrome0: u32,
    pub global_fault_syndrome1: u32,
    pub layout: Result<smmu_plan::Layout, smmu_plan::LayoutError>,
    pub matches: [StreamSnapshot; MAX_MATCHES],
    pub match_count: u16,
}

impl Snapshot {
    pub const fn client_power_down(&self) -> bool {
        self.control & 1 != 0
    }

    pub const fn extended_ids(&self) -> bool {
        self.control & (1 << 3) != 0
    }
}

/// Read global registers, scan at most 256 stream mapping groups, then inspect
/// only context banks explicitly selected by a matching translated stream.
pub fn probe() -> Snapshot {
    let control = read32(APPS_SMMU_BASE + regs::SCR0);
    let id0 = read32(APPS_SMMU_BASE + regs::ID0);
    let id1 = read32(APPS_SMMU_BASE + regs::ID1);
    let mut snapshot = Snapshot {
        control,
        id0,
        id1,
        id2: read32(APPS_SMMU_BASE + regs::ID2),
        id7: read32(APPS_SMMU_BASE + regs::ID7),
        global_fault: read32(APPS_SMMU_BASE + regs::SGFSR),
        global_fault_syndrome0: read32(APPS_SMMU_BASE + regs::SGFSYNR0),
        global_fault_syndrome1: read32(APPS_SMMU_BASE + regs::SGFSYNR1),
        layout: smmu_plan::decode_layout(id0, id1),
        matches: [StreamSnapshot::default(); MAX_MATCHES],
        match_count: 0,
    };

    let Ok(layout) = snapshot.layout else {
        return snapshot;
    };
    for group in 0..layout.mapping_groups {
        let offset = (group as u64) * 4;
        let smr = read32(APPS_SMMU_BASE + regs::SMR + offset);
        let s2cr = read32(APPS_SMMU_BASE + regs::S2CR + offset);
        for sid in DISPLAY_STREAMS {
            if !smmu_plan::stream_matches(smr, s2cr, snapshot.extended_ids(), sid) {
                continue;
            }
            let slot = snapshot.match_count as usize;
            snapshot.match_count += 1;
            if slot >= MAX_MATCHES {
                continue;
            }
            let mut stream = StreamSnapshot {
                present: true,
                sid,
                group,
                smr,
                s2cr,
                ..StreamSnapshot::default()
            };
            if stream.translated() {
                match smmu_plan::context_bank_address(layout, stream.context_bank()) {
                    Ok(address) => {
                        stream.context_address = address;
                        match smmu_plan::global_page_address(layout, 1) {
                            Ok(global1) => {
                                let bank = stream.context_bank() as u64;
                                stream.cbar = read32(global1 + bank * 4);
                                stream.fault_stream = read32(global1 + 0x400 + bank * 4);
                                stream.cba2r = read32(global1 + 0x800 + bank * 4);
                            }
                            Err(error) => stream.context_error = Some(error),
                        }
                        stream.context = ContextSnapshot {
                            control: read32(address + regs::CB_SCTLR),
                            ttbr0: read64(address + regs::CB_TTBR0),
                            ttbr1: read64(address + regs::CB_TTBR1),
                            translation_control: read32(address + regs::CB_TCR),
                            fault_status: read32(address + regs::CB_FSR),
                            fault_address: read64(address + regs::CB_FAR),
                            fault_syndrome: read32(address + regs::CB_FSYNR0),
                        };
                    }
                    Err(error) => stream.context_error = Some(error),
                }
            }
            snapshot.matches[slot] = stream;
        }
    }
    snapshot
}
