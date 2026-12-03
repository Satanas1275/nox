//! Kernel Initialization - Early boot, command line, module loading

use crate::arch::aarch64::drivers::uart;
use crate::arch::aarch64::mmu;
use crate::mm;
use crate::scheduler;
use crate::fs;
use crate::dtb;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use alloc::format;
use spin::Mutex;

/// Kernel command line parsed from DTB / bootloader
static CMDLINE: Mutex<Option<String>> = Mutex::new(None);

/// Initialize kernel subsystems in order
pub fn init_subsystems(dtb_ptr: u64, cpu_id: u64) {
    // 1. Early UART for logging
    uart::init_early();
    crate::early_println!("UART init done");

    uart::init_logging();
    crate::early_println!("Logging init done");

    log::info!("=== Nox Kernel v{} ===", env!("CARGO_PKG_VERSION"));
    log::info!("Boot CPU: {}, DTB: {:#x}", cpu_id, dtb_ptr);
    crate::early_println!("Log macros work");

    // 2. Parse command line
    parse_cmdline(dtb_ptr);
    log::info!("Command line: {:?}", cmdline());
    crate::early_println!("Cmdline parsed");

    // 3. Parse DTB for hardware info
    dtb::init(dtb_ptr);
    crate::early_println!("DTB init done");

    // 4. Initialize MMU and memory management
    mmu::init_mmu();
    crate::early_println!("MMU init done");
    mm::init();
    crate::early_println!("MM init done");

    // 5. Initialize architecture-specific drivers
    crate::arch::aarch64::drivers::init();
    crate::early_println!("Drivers init done");

    // 6. Initialize scheduler
    scheduler::init();
    crate::early_println!("Scheduler init done");

    // 7. Initialize filesystem
    fs::init();
    crate::early_println!("FS init done");

    // 8. Start userspace init
    start_userspace();
}

fn parse_cmdline(dtb_ptr: u64) {
    // Try DTB chosen node first
    if let Some(args) = dtb::get_bootargs(dtb_ptr) {
        *CMDLINE.lock() = Some(args.to_string());
        return;
    }

    // Fallback to default
    *CMDLINE.lock() = Some("console=uart0 earlycon=pl011,0x09000000 loglevel=7".to_string());
}

pub fn cmdline() -> String {
    CMDLINE.lock().as_deref().unwrap_or("").to_string()
}

pub fn cmdline_has(opt: &str) -> bool {
    cmdline().split_whitespace().any(|s| s == opt || s.starts_with(&format!("{}=", opt)))
}

pub fn cmdline_get(opt: &str) -> Option<String> {
    for s in cmdline().split_whitespace() {
        if let Some(val) = s.strip_prefix(&format!("{}=", opt)) {
            return Some(val.to_string());
        }
    }
    None
}

/// Start userspace init process
fn start_userspace() {
    log::info!("Starting userspace...");

    // Try to load init from various locations
    let init_paths = ["/sbin/init", "/bin/init", "/init"];

    for path in init_paths {
        if let Some(vfs) = crate::fs::vfs().as_ref() {
            if let Ok(_) = vfs.resolve_path(path) {
                log::info!("Found init at {}", path);
                // TODO: Load and execute ELF
                return;
            }
        }
    }

    // Fallback: start built-in shell
    log::warn!("No init found, starting built-in shell");
    start_shell();
}

fn start_shell() {
    // Create init task that runs shell
    crate::scheduler::create_task(
        "init",
        shell_entry,
        0,
        crate::scheduler::Priority::Normal,
    );

    log::info!("Shell task created, starting scheduler");
    scheduler::start();
}

extern "C" fn shell_entry() -> ! {
    // Simple shell loop
    loop {
        crate::arch::aarch64::drivers::uart::puts("nox> ");
        // TODO: Read command, parse, execute
        crate::arch::aarch64::timer::busy_wait_ms(1000);
    }
}

/// Kernel main loop (after scheduler starts)
pub fn main_loop() -> ! {
    // This runs on the boot CPU after scheduler starts
    // Other CPUs run their idle loops
    loop {
        crate::arch::aarch64::wfi();
    }
}

/// Reboot system
pub fn reboot() -> ! {
    log::info!("Rebooting...");

    #[cfg(feature = "qemu_virt")]
    {
        // QEMU: PSCI SYSTEM_RESET
        unsafe {
            core::arch::asm!(
                "smc #0",
                in("x0") 0x8400_0009u32 as i32, // PSCI_SYSTEM_RESET
            );
        }
    }

    #[cfg(feature = "sm6225")]
    {
        // SM6225: TCSR reset or RPMh
        log::warn!("SM6225 reboot TODO");
    }

    loop { crate::arch::aarch64::wfi(); }
}

/// Power off system
pub fn power_off() -> ! {
    log::info!("Powering off...");

    #[cfg(feature = "qemu_virt")]
    {
        unsafe {
            core::arch::asm!(
                "smc #0",
                in("x0") 0x8400_0008u32 as i32, // PSCI_SYSTEM_OFF
            );
        }
    }

    #[cfg(feature = "sm6225")]
    {
        log::warn!("SM6225 power off TODO");
    }

    loop { crate::arch::aarch64::wfi(); }
}