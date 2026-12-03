//! Scheduler - Preemptive multitasking with priority-based scheduling

use core::sync::atomic::{AtomicU64, AtomicU32, Ordering};
use core::ptr::NonNull;
use alloc::vec::Vec;
use alloc::collections::VecDeque;
use alloc::boxed::Box;
use crate::arch::aarch64::cpu::this_cpu;
use crate::arch::aarch64::timer::current_ticks;
use crate::mm::virt::alloc_pages;
use crate::arch::aarch64::wfi;

/// Task states
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum TaskState {
    Created = 0,
    Ready = 1,
    Running = 2,
    Blocked = 3,
    Sleeping = 4,
    Zombie = 5,
}

/// Task priority levels (0 = highest)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Priority {
    Realtime = 0,
    High = 1,
    Normal = 32,
    Low = 64,
    Idle = 127,
}

/// Task context (saved registers on context switch)
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct TaskContext {
    // Callee-saved registers (ARM64 AAPCS64)
    pub x19: u64, pub x20: u64, pub x21: u64, pub x22: u64,
    pub x23: u64, pub x24: u64, pub x25: u64, pub x26: u64,
    pub x27: u64, pub x28: u64, pub x29: u64, pub x30: u64,
    pub sp: u64,
    // Thread pointer
    pub tpidr_el0: u64,
    // Caller-saved registers (for syscall entry)
    pub x0: u64, pub x1: u64, pub x2: u64, pub x3: u64,
    pub x4: u64, pub x5: u64, pub x6: u64, pub x7: u64,
    pub x8: u64, pub x9: u64, pub x10: u64, pub x11: u64,
    pub x12: u64, pub x13: u64, pub x14: u64, pub x15: u64,
    pub x16: u64, pub x17: u64, pub x18: u64,
}

/// Task Control Block
pub struct Task {
    pub id: u64,
    pub pid: u32,
    pub ppid: u32,
    pub state: TaskState,
    pub priority: Priority,
    pub name: [u8; 32],
    pub context: TaskContext,
    pub kernel_stack: u64,
    pub user_stack: u64,
    pub entry: extern "C" fn() -> !,
    pub arg: u64,
    pub ticks_used: u64,
    pub ticks_quota: u64,
    pub wake_time: u64,      // For sleeping tasks
    pub next: Option<NonNull<Task>>,
    pub prev: Option<NonNull<Task>>,
}

impl Task {
    pub fn new(id: u64, name: &str, entry: extern "C" fn() -> !, arg: u64, priority: Priority) -> Self {
        let mut task = Self {
            id,
            pid: id as u32,
            ppid: 0,
            state: TaskState::Created,
            priority,
            name: [0; 32],
            context: TaskContext {
                x19: 0, x20: 0, x21: 0, x22: 0,
                x23: 0, x24: 0, x25: 0, x26: 0,
                x27: 0, x28: 0, x29: 0, x30: 0,
                sp: 0,
                tpidr_el0: 0,
                x0: 0, x1: 0, x2: 0, x3: 0,
                x4: 0, x5: 0, x6: 0, x7: 0,
                x8: 0, x9: 0, x10: 0, x11: 0,
                x12: 0, x13: 0, x14: 0, x15: 0,
                x16: 0, x17: 0, x18: 0,
            },
            kernel_stack: 0,
            user_stack: 0,
            entry,
            arg,
            ticks_used: 0,
            ticks_quota: 10, // Default timeslice
            wake_time: 0,
            next: None,
            prev: None,
        };

        // Copy name
        let name_bytes = name.as_bytes();
        let len = name_bytes.len().min(31);
        task.name[..len].copy_from_slice(&name_bytes[..len]);

        task
    }

    pub fn is_ready(&self) -> bool {
        matches!(self.state, TaskState::Ready)
    }

    pub fn is_running(&self) -> bool {
        matches!(self.state, TaskState::Running)
    }
}

/// Run queue per priority level
const NUM_PRIORITIES: usize = 128;
static mut RUN_QUEUES: [VecDeque<NonNull<Task>>; NUM_PRIORITIES] = [const { VecDeque::new() }; NUM_PRIORITIES];
static TASK_COUNT: AtomicU32 = AtomicU32::new(0);
static NEXT_TASK_ID: AtomicU64 = AtomicU64::new(1);
static CURRENT_TASK: AtomicU64 = AtomicU64::new(0);
static SCHEDULER_LOCK: AtomicU32 = AtomicU32::new(0);

/// Initialize scheduler
pub fn init() {
    log::info!("Scheduler initialized");

    // Create idle task for each CPU
    for cpu in 0..8 {
        let idle_task = Box::leak(Box::new(Task::new(
            NEXT_TASK_ID.fetch_add(1, Ordering::Relaxed),
            "idle",
            idle_task_entry,
            cpu as u64,
            Priority::Idle,
        )));

        // Add to idle priority queue
        unsafe {
            RUN_QUEUES[Priority::Idle as usize].push_back(NonNull::new(idle_task).unwrap());
        }
    }

    TASK_COUNT.store(8, Ordering::Relaxed);
}

/// Start scheduler (never returns)
pub fn start() -> ! {
    log::info!("Starting scheduler");

    // Enable interrupts
    crate::arch::aarch64::enable_irqs();

    // Schedule first task
    schedule();

    // Should never reach here
    loop {
        crate::arch::aarch64::wfi();
    }
}

/// Schedule next task
pub fn schedule() {
    // Disable preemption during scheduling
    let _guard = PreemptionGuard::new();

    let current_id = CURRENT_TASK.load(Ordering::Relaxed);
    let current_cpu = crate::arch::aarch64::cpu_id() as usize;

    // Find next runnable task
    let next_task = find_next_task();

    if let Some(next) = next_task {
        let next_id = unsafe { next.as_ref().id };

        if current_id != next_id {
            // Context switch
            context_switch(current_id, next_id);
        }
    } else {
        // No tasks ready - run idle
        if current_id != 0 {
            context_switch(current_id, 0);
        }
    }
}

/// Find next runnable task (priority-based round-robin)
fn find_next_task() -> Option<NonNull<Task>> {
    for prio in 0..NUM_PRIORITIES {
        let queue = unsafe { &mut RUN_QUEUES[prio] };
        if let Some(task) = queue.pop_front() {
            queue.push_back(task); // Round-robin
            return Some(task);
        }
    }
    None
}

/// Context switch between tasks
fn context_switch(from_id: u64, to_id: u64) {
    // Save current task context
    if from_id != 0 {
        if let Some(from_task) = get_task(from_id) {
            unsafe {
                // Save context (done in assembly)
                save_context(&mut from_task.context);
            }
        }
    }

    // Update current task
    CURRENT_TASK.store(to_id, Ordering::Relaxed);

    // Restore next task context
    if let Some(to_task) = get_task(to_id) {
        unsafe {
            restore_context(&to_task.context);
        }
    }
}

/// Get task by ID
fn get_task(id: u64) -> Option<&'static mut Task> {
    // TODO: Implement task lookup (hash table or array)
    None
}

/// Assembly context save/restore
unsafe extern "C" {
    fn save_context(ctx: *mut TaskContext);
    fn restore_context(ctx: *const TaskContext);
}

/// Timer tick handler - called from timer IRQ
pub fn tick() {
    let current_id = CURRENT_TASK.load(Ordering::Relaxed);
    if current_id == 0 { return; }

    if let Some(task) = get_task(current_id) {
        task.ticks_used += 1;

        // Check timeslice
        if task.ticks_used >= task.ticks_quota {
            task.ticks_used = 0;
            // Yield to next task of same priority
            yield_task();
        }
    }

    // Check sleeping tasks
    check_sleepers();
}

/// Yield current task
pub fn yield_task() {
    let current_id = CURRENT_TASK.load(Ordering::Relaxed);
    if current_id == 0 { return; }

    if let Some(task) = get_task(current_id) {
        task.state = TaskState::Ready;
        // Re-queue at same priority
        unsafe {
            RUN_QUEUES[task.priority as usize].push_back(NonNull::new(task).unwrap());
        }
    }

    schedule();
}

/// Block current task
pub fn block_task() {
    let current_id = CURRENT_TASK.load(Ordering::Relaxed);
    if current_id == 0 { return; }

    if let Some(task) = get_task(current_id) {
        task.state = TaskState::Blocked;
    }

    schedule();
}

/// Unblock task
pub fn unblock_task(task_id: u64) {
    if let Some(task) = get_task(task_id) {
        task.state = TaskState::Ready;
        unsafe {
            RUN_QUEUES[task.priority as usize].push_back(NonNull::new(task).unwrap());
        }
    }
}

/// Sleep current task for ms milliseconds
pub fn sleep_ms(ms: u64) {
    let current_id = CURRENT_TASK.load(Ordering::Relaxed);
    if current_id == 0 { return; }

    if let Some(task) = get_task(current_id) {
        task.state = TaskState::Sleeping;
        task.wake_time = current_ticks() + (ms * crate::arch::aarch64::timer::ticks_per_sec() / 1000);
    }

    schedule();
}

/// Check and wake sleeping tasks
fn check_sleepers() {
    let now = current_ticks();
    // TODO: Iterate sleeping tasks and wake those with wake_time <= now
}

/// Maybe yield (called from IRQ handler)
pub fn maybe_yield() {
    // Check if current task used its timeslice
    let current_id = CURRENT_TASK.load(Ordering::Relaxed);
    if current_id != 0 {
        if let Some(task) = get_task(current_id) {
            if task.ticks_used >= task.ticks_quota {
                yield_task();
            }
        }
    }
}

/// Create new kernel task
pub fn create_task(name: &str, entry: extern "C" fn() -> !, arg: u64, priority: Priority) -> u64 {
    let id = NEXT_TASK_ID.fetch_add(1, Ordering::Relaxed);
    let task = Box::leak(Box::new(Task::new(id, name, entry, arg, priority)));

    // Allocate kernel stack
    task.kernel_stack = alloc_pages(2).unwrap_or(0); // 8KB
    if task.kernel_stack == 0 {
        panic!("Failed to allocate kernel stack");
    }

    // Setup initial context
    task.context.sp = task.kernel_stack + 8192;
    task.context.x30 = entry as u64;
    task.context.x0 = arg;

    task.state = TaskState::Ready;

    unsafe {
        RUN_QUEUES[priority as usize].push_back(NonNull::new(task).unwrap());
    }

    TASK_COUNT.fetch_add(1, Ordering::Relaxed);
    id
}

/// Idle task entry point
extern "C" fn idle_task_entry() -> ! {
    loop {
        crate::arch::aarch64::wfi();
    }
}

/// Preemption guard
struct PreemptionGuard;

impl PreemptionGuard {
    fn new() -> Self {
        crate::arch::aarch64::disable_irqs();
        Self
    }
}

impl Drop for PreemptionGuard {
    fn drop(&mut self) {
        crate::arch::aarch64::enable_irqs();
    }
}

/// Get current task ID
pub fn current_task_id() -> u64 {
    CURRENT_TASK.load(Ordering::Relaxed)
}

/// Get task count
pub fn task_count() -> u32 {
    TASK_COUNT.load(Ordering::Relaxed)
}