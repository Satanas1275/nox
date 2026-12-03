//! ARM64 MMU / Page Table Management
//! 4KB pages, 4-level translation (48-bit VA), 2MB block mappings

use super::registers::{
    sctlr_el1_read, sctlr_el1_write, tcr_el1_read, tcr_el1_write,
    ttbr0_el1_write, ttbr1_el1_write, mair_el1_write,
};
use crate::arch::aarch64::isb;
use crate::mm::phys::{init as phys_init, alloc_frame};
use core::sync::atomic::{AtomicU64, Ordering};

// Linker symbols
unsafe extern "C" {
    static __kernel_end: u8;
    static __page_tables_start: u8;
}

/// Get pointer to page tables
pub fn page_tables_ptr() -> *mut u8 {
    unsafe { &__page_tables_start as *const u8 as *mut u8 }
}

// SCTLR_EL1 bitfield constants
const SCTLR_EL1_M: u64 = 1 << 0;
const SCTLR_EL1_C: u64 = 1 << 2;
const SCTLR_EL1_I: u64 = 1 << 12;
const SCTLR_EL1_SA: u64 = 1 << 3;
const SCTLR_EL1_SA0: u64 = 1 << 4;

// TCR_EL1 bitfield constants
const TCR_EL1_T0SZ: u64 = 16 << 0;
const TCR_EL1_T1SZ: u64 = 16 << 16;
const TCR_EL1_TG0: u64 = 0 << 14;
const TCR_EL1_TG1: u64 = 0 << 30;
const TCR_EL1_SH0: u64 = 3 << 12;
const TCR_EL1_SH1: u64 = 3 << 28;
const TCR_EL1_ORGN0: u64 = 1 << 8;
const TCR_EL1_ORGN1: u64 = 1 << 24;
const TCR_EL1_IRGN0: u64 = 1 << 6;
const TCR_EL1_IRGN1: u64 = 1 << 22;
const TCR_EL1_EPD0: u64 = 0 << 7;
const TCR_EL1_EPD1: u64 = 0 << 23;
const TCR_EL1_IPS: u64 = 0b010000 << 32;
const TCR_EL1_AS: u64 = 1 << 36;
const TCR_EL1_TBI0: u64 = 1 << 37;
const TCR_EL1_TBI1: u64 = 1 << 38;

pub const PAGE_SIZE: usize = 4096;
pub const PAGE_SHIFT: usize = 12;
pub const BLOCK_SIZE: usize = 2 * 1024 * 1024; // 2MB
pub const BLOCK_SHIFT: usize = 21;

pub const TABLE_ENTRIES: usize = 512;
pub const TABLE_SIZE: usize = PAGE_SIZE;

pub const USER_SPACE_START: u64 = 0x0000_0000_0000_0000;
pub const USER_SPACE_END: u64 = 0x0000_FFFF_FFFF_FFFF; // 48-bit
pub const KERNEL_SPACE_START: u64 = 0xFFFF_0000_0000_0000;
pub const KERNEL_SPACE_END: u64 = 0xFFFF_FFFF_FFFF_FFFF;

pub const PHYS_MEMORY_START: u64 = 0x4000_0000;
pub const PHYS_MEMORY_END: u64 = 0x8000_0000; // 1GB for QEMU, adjustable

// Page Table Entry flags (ARMv8-A VMSAv8-64)
bitflags::bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct PteFlags: u64 {
        const VALID       = 1 << 0;
        const TABLE       = 1 << 1; // Next level table (not block/page)
        const BLOCK       = 0 << 1; // Block/page (not table)

        // Memory attributes (bits 2-5) - index into MAIR_EL1
        const ATTR_IDX_0  = 0 << 2; // Device-nGnRnE
        const ATTR_IDX_1  = 1 << 2; // Normal Write-Back
        const ATTR_IDX_2  = 2 << 2; // Normal Write-Through
        const ATTR_IDX_3  = 3 << 2; // Device-nGnRE

        const NS          = 1 << 5; // Non-secure
        const AP_RW       = 0 << 6; // RW at EL1/EL0
        const AP_RO       = 1 << 6; // RO at EL1/EL0
        const AP_RW_EL1   = 2 << 6; // RW at EL1 only
        const AP_RO_EL1   = 3 << 6; // RO at EL1 only
        const SH_INNER    = 3 << 8; // Inner Shareable
        const SH_OUTER    = 2 << 8; // Outer Shareable
        const SH_NONE     = 0 << 8; // Non-shareable
        const AF          = 1 << 10; // Access Flag
        const NG          = 1 << 11; // Non-Global
        const PXN         = 1 << 53; // Privileged Execute Never
        const UXN         = 1 << 54; // Unprivileged Execute Never
        const HYP         = 1 << 55; // HYP attribute (ARMv8.1)
        const PBHA        = 0xF << 56; // Page-Based Hardware Attributes

        // Common combinations
        const KERNEL_RO   = Self::VALID.bits() | Self::ATTR_IDX_1.bits() | Self::AP_RO.bits() | Self::SH_INNER.bits() | Self::AF.bits() | Self::UXN.bits() | Self::PXN.bits();
        const KERNEL_RW   = Self::VALID.bits() | Self::ATTR_IDX_1.bits() | Self::AP_RW.bits() | Self::SH_INNER.bits() | Self::AF.bits() | Self::UXN.bits() | Self::PXN.bits();
        const DEVICE      = Self::VALID.bits() | Self::ATTR_IDX_0.bits() | Self::AP_RW_EL1.bits() | Self::SH_INNER.bits() | Self::AF.bits() | Self::UXN.bits() | Self::PXN.bits();
        const USER_RO     = Self::VALID.bits() | Self::ATTR_IDX_1.bits() | Self::AP_RO.bits() | Self::SH_INNER.bits() | Self::AF.bits() | Self::NG.bits();
        const USER_RW     = Self::VALID.bits() | Self::ATTR_IDX_1.bits() | Self::AP_RW.bits() | Self::SH_INNER.bits() | Self::AF.bits() | Self::NG.bits();
        const USER_RX     = Self::VALID.bits() | Self::ATTR_IDX_1.bits() | Self::AP_RO.bits() | Self::SH_INNER.bits() | Self::AF.bits() | Self::NG.bits() | Self::UXN.bits();
    }
}

#[derive(Debug, Clone, Copy)]
#[repr(transparent)]
pub struct PageTableEntry(u64);

// PageTableEntry is just a wrapper around u64 - safe to send/share
unsafe impl Send for PageTableEntry {}
unsafe impl Sync for PageTableEntry {}

impl PageTableEntry {
    pub const fn new() -> Self { Self(0) }
    pub const fn from_raw(raw: u64) -> Self { Self(raw) }
    pub const fn raw(&self) -> u64 { self.0 }

    pub fn is_valid(&self) -> bool { (self.0 & PteFlags::VALID.bits()) != 0 }
    pub fn is_table(&self) -> bool { self.is_valid() && (self.0 & PteFlags::TABLE.bits()) != 0 }
    pub fn is_block(&self) -> bool { self.is_valid() && (self.0 & PteFlags::TABLE.bits()) == 0 }

    pub fn next_table_addr(&self) -> Option<u64> {
        if self.is_table() {
            Some(self.0 & 0x0000_FFFF_FFFF_F000)
        } else { None }
    }

    pub fn page_addr(&self) -> Option<u64> {
        if self.is_block() {
            Some(self.0 & 0x0000_FFFF_FFFF_F000)
        } else { None }
    }

    pub fn set_next_table(&mut self, addr: u64, flags: PteFlags) {
        self.0 = (addr & 0x0000_FFFF_FFFF_F000) | flags.bits() | PteFlags::TABLE.bits() | PteFlags::VALID.bits();
    }

    pub fn set_block(&mut self, addr: u64, flags: PteFlags) {
        self.0 = (addr & 0x0000_FFFF_FFFF_F000) | flags.bits() | PteFlags::VALID.bits();
    }

    pub fn set_page(&mut self, addr: u64, flags: PteFlags) {
        self.set_block(addr, flags);
    }

    pub fn clear(&mut self) { self.0 = 0; }
}

pub struct PageTable {
    entries: &'static mut [PageTableEntry; TABLE_ENTRIES],
}

impl PageTable {
    pub fn new(entries: &'static mut [PageTableEntry; TABLE_ENTRIES]) -> Self {
        for e in entries.iter_mut() { e.clear(); }
        Self { entries }
    }

    pub fn entry(&self, index: usize) -> &PageTableEntry { &self.entries[index] }
    pub fn entry_mut(&mut self, index: usize) -> &mut PageTableEntry { &mut self.entries[index] }

    pub fn zero(&mut self) { for e in self.entries.iter_mut() { e.clear(); } }
}

pub struct MemoryManager {
    // Physical frame allocator (bitmap-based)
    frame_bitmap: &'static mut [AtomicU64],
    total_frames: usize,
    next_free_hint: AtomicU64,
    kernel_pt_root: *mut [PageTableEntry; TABLE_ENTRIES],
}

// MemoryManager is only accessed from single-threaded context during init
// and protected by spinlocks later, so we can mark as Send/Sync
unsafe impl Send for MemoryManager {}
unsafe impl Sync for MemoryManager {}

impl MemoryManager {
    pub unsafe fn init(
        phys_start: u64, phys_end: u64,
        kernel_pt_root: *mut [PageTableEntry; TABLE_ENTRIES],
        bitmap_storage: &'static mut [AtomicU64],
    ) -> Self {
        let total_bytes = phys_end - phys_start;
        let total_frames = (total_bytes / PAGE_SIZE as u64) as usize;

        // Clear bitmap
        for word in bitmap_storage.iter_mut() {
            word.store(0, Ordering::Relaxed);
        }

        // Mark kernel frames as used
        let kernel_start = PHYS_MEMORY_START;
        let kernel_end = unsafe { &__kernel_end as *const u8 as u64 };
        for frame in (kernel_start..kernel_end).step_by(PAGE_SIZE) {
            let idx = ((frame - phys_start) / PAGE_SIZE as u64) as usize;
            let word = idx / 64;
            let bit = idx % 64;
            if word < bitmap_storage.len() {
                bitmap_storage[word].fetch_or(1u64 << bit, Ordering::Relaxed);
            }
        }

        Self {
            frame_bitmap: bitmap_storage,
            total_frames,
            next_free_hint: AtomicU64::new(0),
            kernel_pt_root,
        }
    }

    pub fn alloc_frame(&self) -> Option<u64> {
        let start_hint = self.next_free_hint.load(Ordering::Relaxed) as usize;

        for word_idx in start_hint..self.frame_bitmap.len() {
            let word = self.frame_bitmap[word_idx].load(Ordering::Relaxed);
            if word != u64::MAX {
                for bit in 0..64 {
                    if (word & (1u64 << bit)) == 0 {
                        let frame_idx = word_idx * 64 + bit;
                        if frame_idx >= self.total_frames { return None; }

                        // Mark as used
                        self.frame_bitmap[word_idx].fetch_or(1u64 << bit, Ordering::AcqRel);
                        self.next_free_hint.store((word_idx * 64 + bit + 1) as u64, Ordering::Relaxed);

                        return Some(PHYS_MEMORY_START + (frame_idx * PAGE_SIZE) as u64);
                    }
                }
            }
        }
        None
    }

    pub fn free_frame(&self, phys_addr: u64) {
        if phys_addr < PHYS_MEMORY_START { return; }
        let frame_idx = ((phys_addr - PHYS_MEMORY_START) / PAGE_SIZE as u64) as usize;
        if frame_idx >= self.total_frames { return; }
        let word = frame_idx / 64;
        let bit = frame_idx % 64;
        self.frame_bitmap[word].fetch_and(!(1u64 << bit), Ordering::AcqRel);
        let hint = self.next_free_hint.load(Ordering::Relaxed);
        if (frame_idx as u64) < hint {
            self.next_free_hint.store(frame_idx as u64, Ordering::Relaxed);
        }
    }

    /// Allocate multiple contiguous frames (for page tables, etc.)
    pub fn alloc_pages(&mut self, order: usize) -> Option<u64> {
        if order == 0 {
            return self.alloc_frame();
        }
        let frames_needed = 1 << order;
        // Simple linear scan for contiguous frames
        let mut count = 0;
        let mut start_frame = 0;

        for word_idx in 0..self.frame_bitmap.len() {
            let word = self.frame_bitmap[word_idx].load(Ordering::Relaxed);
            for bit in 0..64 {
                let frame_idx = word_idx * 64 + bit;
                if frame_idx >= self.total_frames { return None; }

                if (word & (1u64 << bit)) == 0 {
                    if count == 0 {
                        start_frame = frame_idx;
                    }
                    count += 1;
                    if count == frames_needed {
                        // Mark all frames as used
                        for i in 0..frames_needed {
                            let f = start_frame + i;
                            let w = f / 64;
                            let b = f % 64;
                            self.frame_bitmap[w].fetch_or(1u64 << b, Ordering::AcqRel);
                        }
                        return Some(PHYS_MEMORY_START + (start_frame * PAGE_SIZE) as u64);
                    }
                } else {
                    count = 0;
                }
            }
        }
        None
    }

    /// Free multiple contiguous frames
    pub fn free_pages(&self, phys_addr: u64, order: usize) {
        if order == 0 {
            self.free_frame(phys_addr);
            return;
        }
        let frames = 1 << order;
        if phys_addr < PHYS_MEMORY_START { return; }
        let start_frame = ((phys_addr - PHYS_MEMORY_START) / PAGE_SIZE as u64) as usize;
        if start_frame + frames > self.total_frames { return; }

        for i in 0..frames {
            let frame_idx = start_frame + i;
            let word = frame_idx / 64;
            let bit = frame_idx % 64;
            self.frame_bitmap[word].fetch_and(!(1u64 << bit), Ordering::AcqRel);
        }

        let hint = self.next_free_hint.load(Ordering::Relaxed);
        if (start_frame as u64) < hint {
            self.next_free_hint.store(start_frame as u64, Ordering::Relaxed);
        }
    }

    pub fn map_page(&mut self, vaddr: u64, paddr: u64, flags: PteFlags) -> Result<(), &'static str> {
        let mut table = self.kernel_pt_root;
        for level in 0..4 {
            let shift = 39 - level * 9; // 48-bit VA, 9 bits per level
            let index = ((vaddr >> shift) & 0x1FF) as usize;
            let entries = unsafe { &mut *table };

            if level == 3 {
                // Level 3 = page mapping
                entries[index].set_page(paddr, flags);
                return Ok(());
            } else {
                let mut entry = entries[index];
                let next_table = if entry.is_table() {
                    entry.next_table_addr().unwrap() as *mut [PageTableEntry; TABLE_ENTRIES]
                } else {
                    // Allocate new table
                    let frame = self.alloc_frame().ok_or("OOM: no frame for page table")?;
                    let new_table = unsafe { &mut *(frame as *mut [PageTableEntry; TABLE_ENTRIES]) };
                    for e in new_table.iter_mut() { e.clear(); }
                    entry.set_next_table(frame, PteFlags::KERNEL_RW);
                    entries[index] = entry;
                    frame as *mut [PageTableEntry; TABLE_ENTRIES]
                };
                table = next_table;
            }
        }
        Ok(())
    }

    pub fn unmap_page(&mut self, vaddr: u64) -> Result<u64, &'static str> {
        let mut table = self.kernel_pt_root;
        for level in 0..4 {
            let shift = 39 - level * 9;
            let index = ((vaddr >> shift) & 0x1FF) as usize;
            let entries = unsafe { &mut *table };

            let entry = entries[index];
            if level == 3 {
                let paddr = entry.page_addr().ok_or("Page not mapped")?;
                entries[index].clear();
                return Ok(paddr);
            } else if entry.is_table() {
                let next_table = entry.next_table_addr().unwrap() as *mut [PageTableEntry; TABLE_ENTRIES];
                // Check if table is now empty after unmapping
                let next_table_ref = unsafe { &*next_table };
                let empty = next_table_ref.iter().all(|e| !e.is_valid());
                if empty {
                    self.free_frame(next_table as u64);
                    entries[index].clear();
                }
                table = next_table;
            } else {
                return Err("Page not mapped");
            }
        }
        Err("Page not mapped")
    }

    pub fn translate(&self, vaddr: u64) -> Option<u64> {
        let mut table = self.kernel_pt_root;
        for level in 0..4 {
            let shift = 39 - level * 9;
            let index = ((vaddr >> shift) & 0x1FF) as usize;
            let entries = unsafe { &*table };

            let entry = entries[index];
            if level == 3 {
                return entry.page_addr();
            } else if entry.is_table() {
                table = entry.next_table_addr().unwrap() as *mut [PageTableEntry; TABLE_ENTRIES];
            } else {
                return None;
            }
        }
        None
    }

    fn translate_at_level(
        &self, vaddr: u64, level: usize, table: &[PageTableEntry; TABLE_ENTRIES],
    ) -> Option<u64> {
        let shift = 39 - level * 9;
        let index = ((vaddr >> shift) & 0x1FF) as usize;
        let entry = table[index];

        if !entry.is_valid() { return None; }

        if level == 3 || entry.is_block() {
            let page_addr = entry.page_addr()?;
            let offset = vaddr & ((1u64 << (12 + (3 - level) * 9)) - 1);
            Some(page_addr + offset)
        } else if entry.is_table() {
            let next_table = entry.next_table_addr()? as *const [PageTableEntry; TABLE_ENTRIES];
            unsafe { self.translate_at_level(vaddr, level + 1, &*next_table) }
        } else { None }
    }
}

pub fn init_mmu() {
    // Configure MAIR_EL1
    // Attr0 = Device-nGnRnE (0x00)
    // Attr1 = Normal Write-Back Read-Allocate Write-Allocate (0xFF)
    // Attr2 = Normal Write-Through (0xBB)
    // Attr3 = Device-nGnRE (0x04)
    let mair = (0x00u64) | (0xFFu64 << 8) | (0xBBu64 << 16) | (0x04u64 << 24)
             | (0x00u64 << 32) | (0x00u64 << 40) | (0x00u64 << 48) | (0x00u64 << 56);
    mair_el1_write(mair);

    // Configure TCR_EL1 for 48-bit VA, 4KB pages, 4-level
    let tcr = TCR_EL1_T0SZ | TCR_EL1_T1SZ | TCR_EL1_TG0 | TCR_EL1_TG1
           | TCR_EL1_SH0 | TCR_EL1_SH1 | TCR_EL1_ORGN0 | TCR_EL1_ORGN1
           | TCR_EL1_IRGN0 | TCR_EL1_IRGN1 | TCR_EL1_EPD0 | TCR_EL1_EPD1
           | TCR_EL1_IPS | TCR_EL1_AS | TCR_EL1_TBI0 | TCR_EL1_TBI1;
    tcr_el1_write(tcr);

    // Set TTBR0_EL1 (user) and TTBR1_EL1 (kernel)
    // The page tables are allocated by phys_init, so we get the root from there
    // For now, use 0 for TTBR0 (user) and will set TTBR1 properly after phys_init
    ttbr0_el1_write(0);
    // TTBR1 will be set by the physical allocator init
    // ttbr1_el1_write(phys_get_ttbr1());

    // Enable MMU + Caches at EL1
    let sctlr = SCTLR_EL1_M | SCTLR_EL1_C | SCTLR_EL1_I | SCTLR_EL1_SA | SCTLR_EL1_SA0;
    sctlr_el1_write(sctlr);
    isb();
}

#[cfg(feature = "qemu_virt")]
pub unsafe fn identity_map_kernel(pt_root: *mut [PageTableEntry; TABLE_ENTRIES]) {
    // Identity map first 1GB for QEMU virt
    let pt = &mut *pt_root;
    for i in 0..(1024 * 1024 * 1024 / BLOCK_SIZE) {
        let addr = (i * BLOCK_SIZE) as u64;
        let level1_idx = (addr >> 30) as usize;
        let level2_idx = ((addr >> 21) & 0x1FF) as usize;

        if pt[level1_idx].is_table() {
            let l2 = pt[level1_idx].next_table_addr().unwrap() as *mut [PageTableEntry; TABLE_ENTRIES];
            unsafe { (*l2)[level2_idx].set_block(addr, PteFlags::KERNEL_RW) };
        } else {
            let frame = alloc_frame().expect("OOM");
            let l2 = frame as *mut [PageTableEntry; TABLE_ENTRIES];
            for e in unsafe { &mut *l2 } { e.clear(); }
            pt[level1_idx].set_next_table(frame, PteFlags::KERNEL_RW);
            unsafe { (*l2)[level2_idx].set_block(addr, PteFlags::KERNEL_RW) };
        }
    }

    // Map UART at 0x09000000
    let uart_paddr = 0x0900_0000u64;
    let uart_vaddr = uart_paddr;
    map_single_page(pt, uart_vaddr, uart_paddr, PteFlags::DEVICE);
}

fn map_single_page(pt: &mut [PageTableEntry; TABLE_ENTRIES], vaddr: u64, paddr: u64, flags: PteFlags) {
    let l1 = ((vaddr >> 39) & 0x1FF) as usize;
    let l2 = ((vaddr >> 30) & 0x1FF) as usize;
    let l3 = ((vaddr >> 21) & 0x1FF) as usize;
    let l4 = ((vaddr >> 12) & 0x1FF) as usize;

    // L1
    let l2_table = if pt[l1].is_table() {
        pt[l1].next_table_addr().unwrap() as *mut [PageTableEntry; TABLE_ENTRIES]
    } else {
        let frame = alloc_frame().expect("OOM");
        let t = frame as *mut [PageTableEntry; TABLE_ENTRIES];
        for e in unsafe { &mut *t } { e.clear(); }
        pt[l1].set_next_table(frame, PteFlags::KERNEL_RW);
        t
    };

    // L2
    let l2_ref = unsafe { &mut *l2_table };
    let l3_table = if l2_ref[l2].is_table() {
        l2_ref[l2].next_table_addr().unwrap() as *mut [PageTableEntry; TABLE_ENTRIES]
    } else {
        let frame = alloc_frame().expect("OOM");
        let t = frame as *mut [PageTableEntry; TABLE_ENTRIES];
        for e in unsafe { &mut *t } { e.clear(); }
        l2_ref[l2].set_next_table(frame, PteFlags::KERNEL_RW);
        t
    };

    // L3
    let l3_ref = unsafe { &mut *l3_table };
    let l4_table = if l3_ref[l3].is_table() {
        l3_ref[l3].next_table_addr().unwrap() as *mut [PageTableEntry; TABLE_ENTRIES]
    } else {
        let frame = alloc_frame().expect("OOM");
        let t = frame as *mut [PageTableEntry; TABLE_ENTRIES];
        for e in unsafe { &mut *t } { e.clear(); }
        l3_ref[l3].set_next_table(frame, PteFlags::KERNEL_RW);
        t
    };

    // L4
    let l4_ref = unsafe { &mut *l4_table };
    l4_ref[l4].set_page(paddr, flags);
}