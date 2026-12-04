//! ARM64 Generic Timer Driver
//! Uses CNTFRQ_EL0, CNTPCT_EL0, CNTP_*_EL0 for physical timer

use super::registers::{
    cntfrq_el0_read, cntpct_el0_read, cntp_tval_el0_read, cntp_tval_el0_write,
    cntp_ctl_el0_read, cntp_ctl_el0_write, cnthctl_el2_read, cnthctl_el2_write,
};
use core::sync::atomic::{AtomicU64, Ordering};

static TICKS_PER_SEC: AtomicU64 = AtomicU64::new(0);
static LAST_TICK: AtomicU64 = AtomicU64::new(0);

pub const TIMER_IRQ: u32 = 30; // PPI 30 = physical timer

// CNTHCTL_EL2 bitfield constants
const CNTHCTL_EL2_EL1PCEN: u64 = 1 << 0;
const CNTHCTL_EL2_EL1PCTEN: u64 = 1 << 1;
const CNTHCTL_EL2_EL1VCTEN: u64 = 1 << 2;
const CNTHCTL_EL2_EL1VPTEN: u64 = 1 << 3;
const CNTHCTL_EL2_EL0VCTEN: u64 = 1 << 9;
const CNTHCTL_EL2_EL0PCTEN: u64 = 1 << 10;
const CNTHCTL_EL2_EL0PTEN: u64 = 1 << 11;
const CNTHCTL_EL2_EL0VTEN: u64 = 1 << 12;

// CNTP_CTL_EL0 bitfield constants
const CNTP_CTL_EL0_ENABLE: u64 = 1 << 0;
const CNTP_CTL_EL0_IMASK: u64 = 1 << 1;
const CNTP_CTL_EL0_ISTATUS: u64 = 1 << 2;

/// Initialize the generic timer
pub fn init() {
    // Read counter frequency from firmware (CNTFRQ_EL0)
    let freq = cntfrq_el0_read();
    if freq == 0 {
        // Fallback: typical 19.2MHz or 24MHz on Qualcomm
        TICKS_PER_SEC.store(19_200_000, Ordering::Relaxed);
    } else {
        TICKS_PER_SEC.store(freq, Ordering::Relaxed);
    }

    // Enable counter at EL1 and EL0
    let cntkctl = CNTHCTL_EL2_EL1PCEN
        | CNTHCTL_EL2_EL1PCTEN
        | CNTHCTL_EL2_EL1VCTEN
        | CNTHCTL_EL2_EL1VPTEN
        | CNTHCTL_EL2_EL0PCTEN
        | CNTHCTL_EL2_EL0VCTEN
        | CNTHCTL_EL2_EL0PTEN
        | CNTHCTL_EL2_EL0VTEN;
    cnthctl_el2_write(cntkctl);

    // Enable physical timer at EL1
    let ctl = CNTP_CTL_EL0_ENABLE | CNTP_CTL_EL0_IMASK;
    cntp_ctl_el0_write(ctl);

    // Set first interrupt
    set_next_tick(1000); // 1ms

    log::info!("Timer initialized: {} Hz", ticks_per_sec());
}

/// Get timer frequency in Hz
pub fn ticks_per_sec() -> u64 {
    let configured = TICKS_PER_SEC.load(Ordering::Relaxed);
    if configured != 0 {
        return configured;
    }
    // Early process and driver code runs before timer::init(). CNTFRQ is still
    // readable there, so timed polling must not silently become a zero-length wait.
    cntfrq_el0_read().max(1)
}

/// Read current physical counter value
pub fn current_ticks() -> u64 {
    cntpct_el0_read()
}

/// Read current time in nanoseconds
pub fn current_ns() -> u64 {
    let ticks = current_ticks();
    let freq = ticks_per_sec();
    (ticks * 1_000_000_000) / freq
}

/// Read current time in microseconds
pub fn current_us() -> u64 {
    let ticks = current_ticks();
    let freq = ticks_per_sec();
    (ticks * 1_000_000) / freq
}

/// Read current time in milliseconds
pub fn current_ms() -> u64 {
    let ticks = current_ticks();
    let freq = ticks_per_sec();
    (ticks * 1_000) / freq
}

/// Set next timer interrupt after `ticks` timer ticks
pub fn set_next_tick(ticks: u64) {
    let now = current_ticks();
    let target = now.wrapping_add(ticks);
    cntp_tval_el0_write(ticks);
    LAST_TICK.store(target, Ordering::Relaxed);
}

/// Set next timer interrupt after `us` microseconds
pub fn set_next_tick_us(us: u64) {
    let freq = ticks_per_sec();
    let ticks = (us * freq) / 1_000_000;
    set_next_tick(ticks.max(1));
}

/// Set next timer interrupt after `ms` milliseconds
pub fn set_next_tick_ms(ms: u64) {
    let freq = ticks_per_sec();
    let ticks = (ms * freq) / 1_000;
    set_next_tick(ticks.max(1));
}

/// Timer interrupt handler - call from IRQ handler
pub fn handle_irq() -> bool {
    let ctl = cntp_ctl_el0_read();
    if (ctl & CNTP_CTL_EL0_ISTATUS) == 0 {
        return false; // Not our interrupt
    }

    // Clear interrupt by setting IMASK
    cntp_ctl_el0_write(ctl | CNTP_CTL_EL0_IMASK);

    // Schedule next tick (1ms default for scheduler)
    set_next_tick(ticks_per_sec() / 1000);

    // Unmask
    cntp_ctl_el0_write(ctl & !CNTP_CTL_EL0_IMASK);

    true
}

/// Busy wait for microseconds
pub fn busy_wait_us(us: u64) {
    let start = current_ticks();
    let freq = ticks_per_sec();
    let target_ticks = (us * freq) / 1_000_000;
    while current_ticks().wrapping_sub(start) < target_ticks {
        core::hint::spin_loop();
    }
}

/// Busy wait for milliseconds
pub fn busy_wait_ms(ms: u64) {
    busy_wait_us(ms * 1000);
}

/// Sleep for milliseconds (yields CPU if scheduler available)
pub fn sleep_ms(ms: u64) {
    // For now, busy wait. Later: yield to scheduler.
    busy_wait_ms(ms);
}

/// Get uptime in seconds
pub fn uptime_secs() -> u64 {
    current_ms() / 1000
}

/// Get uptime as (secs, millis)
pub fn uptime() -> (u64, u64) {
    let ms = current_ms();
    (ms / 1000, ms % 1000)
}