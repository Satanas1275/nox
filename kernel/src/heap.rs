//! Kernel Heap Allocator
//! Simple buddy allocator for kernel heap

use core::alloc::{GlobalAlloc, Layout};
use core::sync::atomic::{AtomicU64, Ordering};
use crate::arch::aarch64::mmu::{PAGE_SIZE, PAGE_SHIFT};

const HEAP_START: u64 = 0xFFFF_8000_0000_0000; // Kernel heap virtual address
const HEAP_SIZE: usize = 64 * 1024 * 1024; // 64MB

// Buddy allocator block sizes (powers of 2)
const MIN_ORDER: usize = 0;      // 4KB (PAGE_SIZE)
const MAX_ORDER: usize = 14;     // 64MB (HEAP_SIZE)
const NUM_ORDERS: usize = MAX_ORDER - MIN_ORDER + 1;

#[repr(C, align(8))]
struct FreeList {
    head: AtomicU64,
}

// Initialize FreeList array lazily to avoid const issues
static mut FREE_LISTS: [FreeList; NUM_ORDERS] = unsafe {
    core::mem::zeroed()
};
static HEAP_INITIALIZED: AtomicU64 = AtomicU64::new(0);

pub struct KernelAllocator;

unsafe impl GlobalAlloc for KernelAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if HEAP_INITIALIZED.load(Ordering::Relaxed) == 0 {
            init_heap();
        }

        let size = layout.size().max(layout.align()).next_power_of_two();
        let order = size.ilog2() as usize - PAGE_SHIFT;

        if order > MAX_ORDER {
            return core::ptr::null_mut();
        }

        alloc_order(order) as *mut u8
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        let size = layout.size().max(layout.align()).next_power_of_two();
        let order = size.ilog2() as usize - PAGE_SHIFT;
        free_order(ptr as u64, order);
    }
}

#[global_allocator]
static ALLOCATOR: KernelAllocator = KernelAllocator;

fn init_heap() {
    if HEAP_INITIALIZED.compare_exchange(0, 1, Ordering::AcqRel, Ordering::Relaxed).is_err() {
        return; // Already initialized
    }

    // Initialize all free lists to zero
    for i in 0..=MAX_ORDER {
        unsafe { FREE_LISTS[i].head.store(0, Ordering::Relaxed); }
    }

    // Map heap pages in page tables
    // For now, assume identity mapped or pre-mapped

    // Initialize free lists - all memory in MAX_ORDER block
    let heap_ptr = HEAP_START;
    unsafe { FREE_LISTS[MAX_ORDER].head.store(heap_ptr, Ordering::Relaxed); }

    log::info!("Kernel heap initialized: {:#x} - {:#x} ({} MB)",
               HEAP_START, HEAP_START + HEAP_SIZE as u64, HEAP_SIZE / 1024 / 1024);
}

fn alloc_order(order: usize) -> u64 {
    // Find first non-empty list at or above order
    for o in order..=MAX_ORDER {
        let mut head = unsafe { FREE_LISTS[o].head.load(Ordering::Acquire) };
        while head != 0 {
            let next = unsafe { *(head as *const u64) };
            if unsafe { FREE_LISTS[o].head.compare_exchange(head, next, Ordering::AcqRel, Ordering::Relaxed).is_ok() } {
                // Split down to requested order
                return split_block(head, o, order);
            }
            head = unsafe { FREE_LISTS[o].head.load(Ordering::Acquire) };
        }
    }
    0 // Out of memory
}

fn split_block(block: u64, from_order: usize, to_order: usize) -> u64 {
    let mut current = block;
    let mut current_order = from_order;

    while current_order > to_order {
        current_order -= 1;
        let buddy = current + (1 << (current_order + PAGE_SHIFT));

        // Put buddy in free list
        let mut head = unsafe { FREE_LISTS[current_order].head.load(Ordering::Acquire) };
        loop {
            unsafe { *(buddy as *mut u64) = head; }
            if unsafe { FREE_LISTS[current_order].head.compare_exchange(head, buddy, Ordering::AcqRel, Ordering::Relaxed).is_ok() } {
                break;
            }
            head = unsafe { FREE_LISTS[current_order].head.load(Ordering::Acquire) };
        }

        current = current; // Use lower half
    }

    current
}

fn free_order(ptr: u64, order: usize) {
    let mut current = ptr;
    let mut current_order = order;

    while current_order < MAX_ORDER {
        let buddy = current ^ (1 << (current_order + PAGE_SHIFT));
        let buddy_aligned = buddy & !(1 << (current_order + PAGE_SHIFT));

        // Check if buddy is free
        let mut head = unsafe { FREE_LISTS[current_order].head.load(Ordering::Acquire) };
        let mut found = false;
        while head != 0 {
            if head == buddy_aligned {
                // Remove buddy from free list
                let buddy_next = unsafe { *(head as *const u64) };
                if unsafe { FREE_LISTS[current_order].head.compare_exchange(head, buddy_next, Ordering::AcqRel, Ordering::Relaxed).is_ok() } {
                    found = true;
                    break;
                }
            }
            head = unsafe { FREE_LISTS[current_order].head.load(Ordering::Acquire) };
        }

        if !found {
            break; // Can't merge further
        }

        // Merge with buddy
        current = current.min(buddy);
        current_order += 1;
    }

    // Add merged block to free list
    let mut head = unsafe { FREE_LISTS[current_order].head.load(Ordering::Acquire) };
    loop {
        unsafe { *(current as *mut u64) = head; }
        if unsafe { FREE_LISTS[current_order].head.compare_exchange(head, current, Ordering::AcqRel, Ordering::Relaxed).is_ok() } {
            break;
        }
        head = unsafe { FREE_LISTS[current_order].head.load(Ordering::Acquire) };
    }
}

/// Allocate zeroed pages
pub fn alloc_pages(order: usize) -> Option<u64> {
    if order > MAX_ORDER { return None; }
    let ptr = alloc_order(order);
    if ptr != 0 {
        // Zero the memory
        let size = 1 << (order + PAGE_SHIFT);
        unsafe { core::ptr::write_bytes(ptr as *mut u8, 0, size) };
        Some(ptr)
    } else {
        None
    }
}

/// Free pages
pub fn free_pages(ptr: u64, order: usize) {
    free_order(ptr, order);
}

/// Get heap stats
pub fn heap_stats() -> (usize, usize) {
    let mut free = 0;
    let mut total = 0;
    for o in 0..=MAX_ORDER {
        let mut head = unsafe { FREE_LISTS[o].head.load(Ordering::Relaxed) };
        let block_size = 1 << (o + PAGE_SHIFT);
        while head != 0 {
            free += block_size;
            total += block_size;
            head = unsafe { *(head as *const u64) };
        }
    }
    (free, HEAP_SIZE)
}