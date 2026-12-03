//! Memory Management - Physical allocator, virtual memory, slab allocator

use crate::arch::aarch64::mmu::{PAGE_SIZE, PAGE_SHIFT, PageTableEntry, MemoryManager, PteFlags, TABLE_ENTRIES};
use crate::heap::{alloc_pages, free_pages, heap_stats};
use core::alloc::Layout;
use core::sync::atomic::{AtomicU64, Ordering};
use spin::Mutex;

/// Physical frame allocator (buddy system)
pub mod phys {
    use super::*;

    static PHYS_ALLOCATOR: Mutex<Option<MemoryManager>> = Mutex::new(None);

    pub fn init(memory_start: u64, memory_end: u64, pt_root: *mut [PageTableEntry; TABLE_ENTRIES], bitmap: &'static mut [AtomicU64]) {
        let mut manager = unsafe { MemoryManager::init(memory_start, memory_end, pt_root, bitmap) };
        *PHYS_ALLOCATOR.lock() = Some(manager);
    }

    pub fn alloc_frame() -> Option<u64> {
        PHYS_ALLOCATOR.lock().as_mut()?.alloc_frame()
    }

    pub fn free_frame(addr: u64) {
        if let Some(mgr) = PHYS_ALLOCATOR.lock().as_mut() {
            mgr.free_frame(addr);
        }
    }

    pub fn with_manager<F, R>(f: F) -> Option<R>
    where
        F: FnOnce(&mut MemoryManager) -> R,
    {
        PHYS_ALLOCATOR.lock().as_mut().map(f)
    }
}

/// Virtual memory allocator for kernel
pub mod virt {
    use super::*;

    static KERNEL_VM_OFFSET: AtomicU64 = AtomicU64::new(0xFFFF_8000_0000_0000);

    pub fn alloc_pages(count: usize) -> Option<u64> {
        let order = (count * PAGE_SIZE).next_power_of_two().ilog2() as usize - PAGE_SHIFT;
        super::phys::with_manager(|mgr| mgr.alloc_pages(order)).flatten()
    }

    pub fn free_pages(addr: u64, count: usize) {
        let order = (count * PAGE_SIZE).next_power_of_two().ilog2() as usize - PAGE_SHIFT;
        super::phys::with_manager(|mgr| mgr.free_pages(addr, order));
    }

    pub fn map(vaddr: u64, paddr: u64, flags: PteFlags) -> Result<(), &'static str> {
        super::phys::with_manager(|mgr| mgr.map_page(vaddr, paddr, flags))
            .ok_or("Memory manager not initialized")?
    }

    pub fn unmap(vaddr: u64) -> Result<u64, &'static str> {
        super::phys::with_manager(|mgr| mgr.unmap_page(vaddr))
            .ok_or("Memory manager not initialized")?
    }
}

/// Slab allocator for kernel objects
pub mod slab {
    use super::*;
    use core::ptr::NonNull;

    #[repr(C)]
    struct Slab {
        next: Option<NonNull<Slab>>,
        free_list: *mut u8,
        partial: u32,
        full: u32,
        obj_size: usize,
        objs_per_slab: usize,
    }

    pub struct SlabCache {
        name: &'static str,
        obj_size: usize,
        align: usize,
        slabs_partial: Option<NonNull<Slab>>,
        slabs_full: Option<NonNull<Slab>>,
        flags: SlabFlags,
    }

    // SlabCache contains NonNull which is not Send/Sync by default
    // but we only access it from single-threaded initialization context
    // and protect with spinlocks in practice
    unsafe impl Send for SlabCache {}
    unsafe impl Sync for SlabCache {}

    bitflags::bitflags! {
        struct SlabFlags: u32 {
            const PANIC_ON_FAIL = 1 << 0;
            const ZERO_ON_ALLOC = 1 << 1;
            const REDZONE = 1 << 2;
        }
    }

    impl SlabCache {
        pub fn new(name: &'static str, obj_size: usize, align: usize) -> Self {
            let size = obj_size.max(align).next_power_of_two();
            let objs_per_slab = (PAGE_SIZE - core::mem::size_of::<Slab>()) / size;

            Self {
                name,
                obj_size: size,
                align,
                slabs_partial: None,
                slabs_full: None,
                flags: SlabFlags::empty(),
            }
        }

        pub fn alloc(&self) -> *mut u8 {
            // Try partial slabs first
            // TODO: Implement
            core::ptr::null_mut()
        }

        pub fn free(&self, _ptr: *mut u8) {
            // TODO: Implement
        }
    }

    // Common caches (using spin::Once for no_std compatibility)
    use spin::once::Once;

    static TASK_CACHE: Once<SlabCache> = Once::new();
    static VM_AREA_CACHE: Once<SlabCache> = Once::new();
    static FILE_CACHE: Once<SlabCache> = Once::new();
    static INODE_CACHE: Once<SlabCache> = Once::new();

    pub fn task_cache() -> &'static SlabCache {
        TASK_CACHE.call_once(|| SlabCache::new("task", 1024, 16))
    }

    pub fn vm_area_cache() -> &'static SlabCache {
        VM_AREA_CACHE.call_once(|| SlabCache::new("vm_area", 64, 8))
    }

    pub fn file_cache() -> &'static SlabCache {
        FILE_CACHE.call_once(|| SlabCache::new("file", 128, 8))
    }

    pub fn inode_cache() -> &'static SlabCache {
        INODE_CACHE.call_once(|| SlabCache::new("inode", 256, 16))
    }
}

/// Memory statistics
pub fn stats() -> MemoryStats {
    let (heap_free, heap_total) = heap_stats();

    MemoryStats {
        heap_free,
        heap_total,
        heap_used: heap_total - heap_free,
        // TODO: Add physical memory stats
        phys_total: 0,
        phys_free: 0,
        phys_used: 0,
    }
}

#[derive(Debug, Clone, Copy)]
pub struct MemoryStats {
    pub heap_free: usize,
    pub heap_total: usize,
    pub heap_used: usize,
    pub phys_total: usize,
    pub phys_free: usize,
    pub phys_used: usize,
}

/// Initialize memory management
pub fn init() {
    // Physical memory map will be set up by arch init
    // using DTB info

    log::info!("Memory management initialized");

    // Print initial stats
    let stats = stats();
    log::info!("Heap: {} KB free / {} KB total",
               stats.heap_free / 1024, stats.heap_total / 1024);
}