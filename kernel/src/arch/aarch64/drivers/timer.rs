//! Timer Driver - Generic Timer + SM6225 specific timers

use super::super::super::timer::{init as arch_timer_init, set_next_tick_ms, current_ms};
use super::super::gic;
use crate::scheduler;

/// Initialize timer subsystem
pub fn init() {
    // Initialize architected timer
    arch_timer_init();

    // Register timer interrupt handler
    gic::register_handler(30, timer_irq_handler); // PPI 30 = physical timer
    gic::enable_irq(30);

    // On SM6225, also initialize QUP timers / RPMh timers if needed
    #[cfg(feature = "sm6225")]
    {
        init_sm6225_timers();
    }

    log::info!("Timer subsystem initialized");
}

extern "C" fn timer_irq_handler(_irq: u32) {
    // Handle timer tick
    crate::arch::aarch64::timer::handle_irq();

    // Scheduler tick
    scheduler::tick();
}

#[cfg(feature = "sm6225")]
fn init_sm6225_timers() {
    // SM6225 has:
    // - Generic timer (architected)
    // - QUP timers (in QUP blocks)
    // - RPMh timers (for power management)
    // - GPU timer
    // - Display pixel clock timers

    log::info!("SM6225 timer subsystems: generic timer only (others TODO)");
}

/// High-resolution timer for userspace
pub mod hrtimer {
    use core::sync::atomic::{AtomicU64, Ordering};
    use super::current_ms;

    static NEXT_TIMER_ID: AtomicU64 = AtomicU64::new(1);

    #[derive(Debug, Clone, Copy)]
    pub struct Timer {
        pub id: u64,
        pub expires_ms: u64,
        pub periodic: bool,
        pub callback: u64, // Function pointer
    }

    // Simple timer wheel (for now, just a list)
    // TODO: Proper timer wheel implementation
    pub fn add_timer(expires_ms: u64, periodic: bool, callback: extern "C" fn(u64)) -> u64 {
        let id = NEXT_TIMER_ID.fetch_add(1, Ordering::Relaxed);
        // TODO: Add to timer data structure
        id
    }

    pub fn del_timer(id: u64) -> bool {
        // TODO: Remove from timer data structure
        false
    }
}