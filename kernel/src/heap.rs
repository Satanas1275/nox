//! Kernel heap backed by the physical reservation in `linker.ld`.
//!
//! Early boot runs with the MMU disabled, so heap addresses must be real,
//! identity-mapped physical addresses.  A page-granular buddy allocator is
//! sufficient for the current single-CPU boot and is protected by a spinlock
//! for later SMP use.

use core::alloc::{GlobalAlloc, Layout};
use core::ptr;
use spin::Mutex;

const PAGE_SIZE: usize = 4096;
const PAGE_SHIFT: usize = 12;
const MAX_ORDER: usize = 14; // 16,384 pages = 64 MiB
const NUM_ORDERS: usize = MAX_ORDER + 1;

unsafe extern "C" {
    static __heap_start: u8;
    static __heap_end: u8;
}

struct BuddyHeap {
    free: [*mut u8; NUM_ORDERS],
    start: usize,
    end: usize,
    initialized: bool,
}

// Raw pointers refer to physical memory owned exclusively by this allocator.
unsafe impl Send for BuddyHeap {}

impl BuddyHeap {
    const fn new() -> Self {
        Self {
            free: [ptr::null_mut(); NUM_ORDERS],
            start: 0,
            end: 0,
            initialized: false,
        }
    }

    fn initialize(&mut self) {
        if self.initialized {
            return;
        }

        self.start = unsafe { ptr::addr_of!(__heap_start) as usize };
        self.end = unsafe { ptr::addr_of!(__heap_end) as usize };
        let size = self.end.saturating_sub(self.start);
        assert!(self.start != 0 && self.start % PAGE_SIZE == 0);
        assert!(size >= PAGE_SIZE && size <= 1 << (MAX_ORDER + PAGE_SHIFT));

        self.free = [ptr::null_mut(); NUM_ORDERS];
        let mut address = self.start;
        let mut remaining = size;
        while remaining != 0 {
            let order = (usize::BITS - 1 - (remaining >> PAGE_SHIFT).leading_zeros()) as usize;
            let block_size = PAGE_SIZE << order;
            unsafe {
                ptr::write(address as *mut *mut u8, ptr::null_mut());
            }
            self.free[order] = address as *mut u8;
            address += block_size;
            remaining -= block_size;
        }
        self.initialized = true;
    }

    fn alloc_order(&mut self, order: usize) -> *mut u8 {
        self.initialize();
        if order > MAX_ORDER {
            return ptr::null_mut();
        }

        let available = (order..=MAX_ORDER).find(|&candidate| !self.free[candidate].is_null());
        let Some(mut found_order) = available else {
            return ptr::null_mut();
        };

        let block = self.free[found_order];
        unsafe {
            self.free[found_order] = ptr::read(block as *const *mut u8);
        }

        while found_order > order {
            found_order -= 1;
            let buddy_size = PAGE_SIZE << found_order;
            let buddy = unsafe { block.add(buddy_size) };
            unsafe {
                ptr::write(buddy as *mut *mut u8, self.free[found_order]);
            }
            self.free[found_order] = buddy;
        }

        block
    }

    fn free_order(&mut self, block: *mut u8, mut order: usize) {
        if !self.initialized || block.is_null() || order > MAX_ORDER {
            return;
        }

        let address = block as usize;
        if address < self.start || address >= self.end || (address - self.start) % PAGE_SIZE != 0 {
            return;
        }

        let mut current = address;
        while order < MAX_ORDER {
            let block_size = PAGE_SIZE << order;
            // Buddy calculations are relative to the heap base: the linker only
            // guarantees 4 KiB alignment, not alignment to the whole 64 MiB heap.
            let buddy = self.start + ((current - self.start) ^ block_size);
            if buddy + block_size > self.end || !self.remove_free(order, buddy as *mut u8) {
                break;
            }
            current = current.min(buddy);
            order += 1;
        }

        unsafe {
            ptr::write(current as *mut *mut u8, self.free[order]);
        }
        self.free[order] = current as *mut u8;
    }

    /// Remove a specific block from a free list, not just its head.
    fn remove_free(&mut self, order: usize, wanted: *mut u8) -> bool {
        let mut link = ptr::addr_of_mut!(self.free[order]);
        unsafe {
            while !(*link).is_null() {
                let block = *link;
                if block == wanted {
                    *link = ptr::read(block as *const *mut u8);
                    return true;
                }
                link = block as *mut *mut u8;
            }
        }
        false
    }

    fn layout_order(layout: Layout) -> Option<usize> {
        if layout.size() == 0 {
            return None;
        }
        let size = layout.size().max(layout.align()).max(PAGE_SIZE);
        let pages = size.checked_add(PAGE_SIZE - 1)? >> PAGE_SHIFT;
        let rounded_pages = pages.checked_next_power_of_two()?;
        Some(rounded_pages.ilog2() as usize)
    }

    fn stats(&mut self) -> (usize, usize) {
        self.initialize();
        let mut free = 0;
        for order in 0..=MAX_ORDER {
            let mut block = self.free[order];
            while !block.is_null() {
                free += PAGE_SIZE << order;
                unsafe {
                    block = ptr::read(block as *const *mut u8);
                }
            }
        }
        (free, self.end - self.start)
    }
}

static HEAP: Mutex<BuddyHeap> = Mutex::new(BuddyHeap::new());

pub struct KernelAllocator;

unsafe impl GlobalAlloc for KernelAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let Some(order) = BuddyHeap::layout_order(layout) else {
            return layout.align() as *mut u8;
        };
        HEAP.lock().alloc_order(order)
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        if layout.size() == 0 {
            return;
        }
        if let Some(order) = BuddyHeap::layout_order(layout) {
            HEAP.lock().free_order(block, order);
        }
    }
}

#[global_allocator]
static ALLOCATOR: KernelAllocator = KernelAllocator;

/// Initialize the early heap before the first ext4/ELF allocation.
pub fn init() {
    HEAP.lock().initialize();
}

/// Allocate `2^order` physically contiguous, zeroed pages.
pub fn alloc_pages(order: usize) -> Option<u64> {
    if order > MAX_ORDER {
        return None;
    }
    let block = HEAP.lock().alloc_order(order);
    if block.is_null() {
        return None;
    }
    unsafe {
        ptr::write_bytes(block, 0, PAGE_SIZE << order);
    }
    Some(block as u64)
}

pub fn free_pages(block: u64, order: usize) {
    HEAP.lock().free_order(block as *mut u8, order);
}

pub fn heap_stats() -> (usize, usize) {
    HEAP.lock().stats()
}
