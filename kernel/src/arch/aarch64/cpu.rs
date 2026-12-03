//! CPU Management - SMP bringup, per-CPU data, power management

use super::registers::*;
use crate::arch::aarch64::{cpu_id, enable_irqs};
use core::sync::atomic::{AtomicU64, AtomicU32, Ordering};

static BOOT_CPU_ID: AtomicU32 = AtomicU32::new(0);
static ONLINE_CPUS: AtomicU32 = AtomicU32::new(1);
static CPU_STACKS: [AtomicU64; 8] = [
    const { AtomicU64::new(0) }; 8
];

/// Per-CPU data structure
#[repr(C, align(64))]
pub struct PerCpuData {
    pub cpu_id: u32,
    pub current_task: u64,      // Task pointer
    pub scheduler_lock: u32,    // Spinlock for scheduler
    pub irq_count: u64,
    pub timer_ticks: u64,
    pub idle_task: u64,
    pub kernel_stack_top: u64,
    pub user_stack_top: u64,
    pub tpidr_el0: u64,         // Thread pointer (user)
    pub tpidrro_el0: u64,       // Read-only thread pointer
}

impl PerCpuData {
    pub const fn new() -> Self {
        Self {
            cpu_id: 0,
            current_task: 0,
            scheduler_lock: 0,
            irq_count: 0,
            timer_ticks: 0,
            idle_task: 0,
            kernel_stack_top: 0,
            user_stack_top: 0,
            tpidr_el0: 0,
            tpidrro_el0: 0,
        }
    }
}

static mut PER_CPU_DATA: [PerCpuData; 8] = unsafe { core::mem::zeroed() };

/// Get current CPU's per-CPU data
pub fn this_cpu() -> &'static mut PerCpuData {
    let cpu = cpu_id() as usize;
    unsafe { &mut PER_CPU_DATA[cpu] }
}

/// Get per-CPU data for specific CPU
pub fn cpu_data(cpu: usize) -> &'static mut PerCpuData {
    unsafe { &mut PER_CPU_DATA[cpu] }
}

/// Initialize primary CPU
pub fn init_primary(cpu: u32) {
    BOOT_CPU_ID.store(cpu, Ordering::Relaxed);
    let percpu = this_cpu();
    percpu.cpu_id = cpu;
    percpu.kernel_stack_top = CPU_STACKS[cpu as usize].load(Ordering::Relaxed);

    // Set TPIDR_EL1 to per-CPU data pointer
    let percpu_ptr = percpu as *mut PerCpuData as u64;
    unsafe { core::arch::asm!("msr tpidr_el1, {}", in(reg) percpu_ptr) };

    log::info!("CPU {} initialized (primary)", cpu);
}

/// Initialize secondary CPU (called from assembly entry)
pub fn init_secondary(cpu: u32) -> ! {
    let percpu = cpu_data(cpu as usize);
    percpu.cpu_id = cpu;
    percpu.kernel_stack_top = CPU_STACKS[cpu as usize].load(Ordering::Relaxed);

    // Set TPIDR_EL1
    let percpu_ptr = percpu as *mut PerCpuData as u64;
    unsafe { core::arch::asm!("msr tpidr_el1, {}", in(reg) percpu_ptr) };

    // Enable interrupts
    enable_irqs();

    ONLINE_CPUS.fetch_add(1, Ordering::Relaxed);

    log::info!("CPU {} initialized (secondary)", cpu);

    // Enter idle loop
    idle_loop();
}

/// Set kernel stack for CPU
pub fn set_kernel_stack(cpu: u32, stack_top: u64) {
    CPU_STACKS[cpu as usize].store(stack_top, Ordering::Relaxed);
}

/// Get online CPU count
pub fn online_cpus() -> u32 {
    ONLINE_CPUS.load(Ordering::Relaxed)
}

/// Get boot CPU ID
pub fn boot_cpu() -> u32 {
    BOOT_CPU_ID.load(Ordering::Relaxed)
}

/// Idle loop for secondary CPUs
fn idle_loop() -> ! {
    loop {
        wfi();
    }
}

/// Per-CPU timer tick accounting
pub fn account_timer_tick() {
    let percpu = this_cpu();
    percpu.timer_ticks += 1;
}

/// SMP bringup - start secondary CPUs
pub fn smp_bringup() {
    // On QEMU virt, CPUs are started via PSCI
    // On SM6225, use RPMh/ PSCI

    #[cfg(feature = "qemu_virt")]
    {
        // QEMU virt uses PSCI 0.2
        for cpu in 1..8 {
            let ret = psci_cpu_on(cpu, secondary_entry as u64, 0);
            if ret == 0 {
                log::info!("CPU {} started", cpu);
            } else {
                log::warn!("CPU {} failed to start: {}", cpu, ret);
                break;
            }
        }
    }

    #[cfg(feature = "sm6225")]
    {
        // SM6225 uses RPMh for CPU bringup
        sm6225_smp_bringup();
    }
}

/// PSCI CPU_ON call
fn psci_cpu_on(cpu: u32, entry: u64, context: u64) -> i32 {
    let ret: i32;
    unsafe {
        core::arch::asm!(
            "smc #0",
            in("x0") 0xC400_0003u32 as i32, // PSCI_CPU_ON_AARCH64
            in("x1") cpu as u64,
            in("x2") entry,
            in("x3") context,
            lateout("x0") ret,
        );
    }
    ret
}

/// Secondary CPU entry point (called from assembly)
#[unsafe(no_mangle)]
pub unsafe extern "C" fn secondary_entry() -> ! {
    let cpu = cpu_id() as u32;
    init_secondary(cpu);
}

#[cfg(feature = "sm6225")]
fn sm6225_smp_bringup() {
    use super::registers::sm6225::*;
    use super::registers::mmio::*;

    // Use RPMh to bring up CPUs
    // This is simplified - real implementation needs RPMh driver
    for cpu in 1..8 {
        // Write to RPMh CMD_DB to power up CPU
        // Then release from reset via TCSR
        log::warn!("SM6225 SMP bringup not fully implemented");
    }
}

/// Power management - CPU idle states
pub fn cpu_idle() {
    wfi();
}

/// Wait For Interrupt - puts CPU in low power state until interrupt
#[inline]
pub fn wfi() {
    unsafe { core::arch::asm!("wfi") };
}

/// CPU hotplug - offline a CPU
pub fn cpu_offline(cpu: u32) {
    // PSCI CPU_OFF
    unsafe {
        core::arch::asm!(
            "smc #0",
            in("x0") 0x8400_0002u32 as i32, // PSCI_CPU_OFF
        );
    }
}

/// CPU suspend (wait for interrupt with power saving)
pub fn cpu_suspend(state: u32, entry: u64, context: u64) -> i32 {
    let ret: i32;
    unsafe {
        core::arch::asm!(
            "smc #0",
            in("x0") 0xC400_0001 | ((state as u64) << 32), // PSCI_CPU_SUSPEND_AARCH64
            in("x1") entry,
            in("x2") context,
            lateout("x0") ret,
        );
    }
    ret
}

/// Get current CPU frequency (placeholder)
pub fn cpu_freq() -> u64 {
    1_800_000_000 // 1.8 GHz typical
}

/// Set CPU frequency (placeholder for cpufreq driver)
pub fn set_cpu_freq(freq: u64) {
    // Would use RPMh/CPPC on SM6225
}