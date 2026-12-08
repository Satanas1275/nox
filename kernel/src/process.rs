//! Initial single-process EL0 support.
//!
//! The first address space contains EL1-only identity mappings for the kernel
//! and devices, plus a small user range for init and its stack. Keeping kernel
//! mappings in TTBR0 lets SVC handlers run without switching translation roots.

use core::ptr;

use crate::elf::LoadedElf;
use crate::heap;

const PAGE_SIZE: u64 = 4096;
const USER_BASE: u64 = 0x0040_0000;
const USER_LIMIT: u64 = 0x0100_0000;
const USER_STACK_TOP: u64 = USER_LIMIT;
const USER_STACK_ORDER: usize = 3; // Eight pages = 32 KiB.
const USER_STACK_BOTTOM: u64 = USER_STACK_TOP - (PAGE_SIZE << USER_STACK_ORDER);
const MAX_DEBUG_WRITE: usize = 4096;
const USER_FRAMEBUFFER_BASE: u64 = 0x0200_0000;
const USER_FRAMEBUFFER_SIZE: u64 = 0x00f0_0000;
const USER_FRAMEBUFFER_END: u64 = USER_FRAMEBUFFER_BASE + USER_FRAMEBUFFER_SIZE;
const USER_FLIP_FRAMEBUFFER_BASE: u64 = 0x0300_0000;
const USER_FLIP_FRAMEBUFFER_END: u64 = USER_FLIP_FRAMEBUFFER_BASE + USER_FRAMEBUFFER_SIZE;
const USER_CURSOR_BASE: u64 = 0x0400_0000;
const USER_CURSOR_SIZE: u64 = 0x4000;
const USER_CURSOR_END: u64 = USER_CURSOR_BASE + USER_CURSOR_SIZE;
const USER_COMPOSITOR_BASE: u64 = 0x0000_0004_0000_0000;
const USER_COMPOSITOR_FLIP_BASE: u64 = 0x0000_0004_0100_0000;
const USER_COMPOSITOR_END: u64 = USER_COMPOSITOR_BASE + USER_FRAMEBUFFER_SIZE;
const USER_COMPOSITOR_FLIP_END: u64 = USER_COMPOSITOR_FLIP_BASE + USER_FRAMEBUFFER_SIZE;
#[cfg(feature = "sm6225")]
const TOPAZ_FRAMEBUFFER_BASE: u64 = 0x5c00_0000;

const DESC_VALID: u64 = 1 << 0;
const DESC_TABLE_OR_PAGE: u64 = 1 << 1;
const ATTR_DEVICE_NGNRE: u64 = 2 << 2;
const ATTR_NORMAL_WB: u64 = 1 << 2;
// AP[2:1]: 00 = EL1 RW/EL0 none, 01 = EL1/EL0 RW,
//          10 = EL1 RO/EL0 none, 11 = EL1/EL0 RO.
const AP_USER_RW: u64 = 1 << 6;
const AP_USER_RO: u64 = 3 << 6;
const AP_EL1_ONLY: u64 = 0;
const AP_EL1_RO: u64 = 2 << 6;
const AP_MASK: u64 = 3 << 6;
const SH_INNER: u64 = 3 << 8;
const AF: u64 = 1 << 10;
const PXN: u64 = 1 << 53;
const UXN: u64 = 1 << 54;
const ADDRESS_MASK: u64 = 0x0000_ffff_ffff_f000;

const SYS_WRITE: u64 = 0;
const SYS_EXIT: u64 = 1;
const SYS_YIELD: u64 = 2;
const SYS_FB_INFO: u64 = 3;
const SYS_FB_PRESENT: u64 = 4;
const SYS_TOUCH_POLL: u64 = 5;
const SYS_TOUCH_READ: u64 = 6;
const SYS_CURSOR_PRESENT: u64 = 7;
const SYS_COMPOSITOR_PRESENT: u64 = 8;
const TOUCH_REPORT_WORDS: u64 = 1 + 3 * 10;
const TOUCH_REPORT_SIZE: usize = TOUCH_REPORT_WORDS as usize * 8;

#[cfg(feature = "sm6225")]
static EL0_CONFIRMED: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

#[cfg(feature = "gfx_test")]
static GFX_TOUCH_POLLS: core::sync::atomic::AtomicU32 =
    core::sync::atomic::AtomicU32::new(0);
#[cfg(feature = "gfx_test")]
static GFX_MULTI_TOUCH_POLLS: core::sync::atomic::AtomicU32 =
    core::sync::atomic::AtomicU32::new(0);

unsafe extern "C" {
    static __image_start: u8;
    static __image_end: u8;
    static __text_end: u8;
    static __heap_start: u8;
    static __page_tables_start: u8;
    static __page_tables_end: u8;
    fn enter_el0(entry: u64, stack: u64) -> !;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessError {
    NoEntryPoint,
    InvalidAddress,
    AddressInUse,
    OutOfMemory,
    PageTablesExhausted,
}

struct AddressSpace {
    root: *mut u8,
    next_table: usize,
    tables_end: usize,
}

impl AddressSpace {
    fn new() -> Result<Self, ProcessError> {
        let start = unsafe { ptr::addr_of!(__page_tables_start) as usize };
        let end = unsafe { ptr::addr_of!(__page_tables_end) as usize };
        let mut space = Self {
            root: ptr::null_mut(),
            next_table: start,
            tables_end: end,
        };
        space.root = space.allocate_table()?;
        space.map_kernel_identity()?;
        space.validate_kernel_wx()?;
        Ok(space)
    }

    fn allocate_table(&mut self) -> Result<*mut u8, ProcessError> {
        if self.next_table + PAGE_SIZE as usize > self.tables_end {
            return Err(ProcessError::PageTablesExhausted);
        }
        let table = self.next_table as *mut u8;
        self.next_table += PAGE_SIZE as usize;
        unsafe { ptr::write_bytes(table, 0, PAGE_SIZE as usize) };
        Ok(table)
    }

    fn map_kernel_identity(&mut self) -> Result<(), ProcessError> {
        let l1 = self.allocate_table()?;
        unsafe { write_entry(self.root, 0, l1 as u64 | DESC_VALID | DESC_TABLE_OR_PAGE) };

        let image_start = ptr::addr_of!(__image_start) as u64;
        let image_end = ptr::addr_of!(__image_end) as u64;
        let text_end = ptr::addr_of!(__text_end) as u64;

        // The first four GiB are enough for early MMIO, QEMU/Topaz kernels and
        // their physical heap. Only the two kernel RAM regions are cacheable.
        for region in 0..4usize {
            let l2 = self.allocate_table()?;
            unsafe {
                write_entry(
                    l1,
                    region,
                    l2 as u64 | DESC_VALID | DESC_TABLE_OR_PAGE,
                )
            };
            for block in 0..512usize {
                let physical = ((region << 30) | (block << 21)) as u64;
                let normal_ram = region == 1 || region == 2;
                let contains_image = physical < image_end && physical + (1 << 21) > image_start;
                if normal_ram && contains_image {
                    // Split only image-bearing 2 MiB blocks. Text/rodata is RX;
                    // mutable image data, heap, stacks and page tables are RW+PXN.
                    let l3 = self.allocate_table()?;
                    unsafe {
                        write_entry(
                            l2,
                            block,
                            l3 as u64 | DESC_VALID | DESC_TABLE_OR_PAGE,
                        )
                    };
                    for page in 0..512usize {
                        let address = physical + (page as u64 * PAGE_SIZE);
                        let executable_text = address >= image_start && address < text_end;
                        let access = if executable_text { AP_EL1_RO } else { AP_EL1_ONLY };
                        let mut flags = DESC_VALID
                            | DESC_TABLE_OR_PAGE
                            | ATTR_NORMAL_WB
                            | access
                            | SH_INNER
                            | AF
                            | UXN;
                        if !executable_text {
                            flags |= PXN;
                        }
                        unsafe { write_entry(l3, page, address | flags) };
                    }
                } else {
                    let flags = if normal_ram {
                        DESC_VALID
                            | ATTR_NORMAL_WB
                            | AP_EL1_ONLY
                            | SH_INNER
                            | AF
                            | PXN
                            | UXN
                    } else {
                        DESC_VALID | ATTR_DEVICE_NGNRE | AP_EL1_ONLY | AF | PXN | UXN
                    };
                    unsafe { write_entry(l2, block, physical | flags) };
                }
            }
        }
        Ok(())
    }

    fn kernel_mapping_flags(&self, address: u64) -> Result<u64, ProcessError> {
        let l0_descriptor = unsafe { read_entry(self.root, ((address >> 39) & 0x1ff) as usize) };
        if l0_descriptor & DESC_VALID == 0 {
            return Err(ProcessError::InvalidAddress);
        }
        let l1 = (l0_descriptor & ADDRESS_MASK) as *mut u8;
        let l1_descriptor = unsafe { read_entry(l1, ((address >> 30) & 0x1ff) as usize) };
        if l1_descriptor & DESC_VALID == 0 {
            return Err(ProcessError::InvalidAddress);
        }
        let l2 = (l1_descriptor & ADDRESS_MASK) as *mut u8;
        let l2_descriptor = unsafe { read_entry(l2, ((address >> 21) & 0x1ff) as usize) };
        if l2_descriptor & DESC_VALID == 0 {
            return Err(ProcessError::InvalidAddress);
        }
        if l2_descriptor & DESC_TABLE_OR_PAGE == 0 {
            return Ok(l2_descriptor);
        }
        let l3 = (l2_descriptor & ADDRESS_MASK) as *mut u8;
        let page = unsafe { read_entry(l3, ((address >> 12) & 0x1ff) as usize) };
        if page & (DESC_VALID | DESC_TABLE_OR_PAGE) != (DESC_VALID | DESC_TABLE_OR_PAGE) {
            return Err(ProcessError::InvalidAddress);
        }
        Ok(page)
    }

    fn validate_kernel_wx(&self) -> Result<(), ProcessError> {
        let text = self.kernel_mapping_flags(ptr::addr_of!(__image_start) as u64)?;
        let data = self.kernel_mapping_flags(ptr::addr_of!(__heap_start) as u64)?;
        if text & AP_MASK != AP_EL1_RO || text & (PXN | UXN) != UXN {
            return Err(ProcessError::InvalidAddress);
        }
        if data & AP_MASK != AP_EL1_ONLY || data & (PXN | UXN) != (PXN | UXN) {
            return Err(ProcessError::InvalidAddress);
        }
        Ok(())
    }

    fn map_user_page(
        &mut self,
        virtual_address: u64,
        physical_address: u64,
        writable: bool,
        executable: bool,
    ) -> Result<(), ProcessError> {
        let ordinary_user_page = virtual_address >= USER_BASE && virtual_address < USER_LIMIT;
        let framebuffer_page =
            virtual_address >= USER_FRAMEBUFFER_BASE && virtual_address < USER_FRAMEBUFFER_END;
        let flip_framebuffer_page = virtual_address >= USER_FLIP_FRAMEBUFFER_BASE
            && virtual_address < USER_FLIP_FRAMEBUFFER_END;
        let cursor_page = virtual_address >= USER_CURSOR_BASE && virtual_address < USER_CURSOR_END;
        let compositor_page = (virtual_address >= USER_COMPOSITOR_BASE
            && virtual_address < USER_COMPOSITOR_END)
            || (virtual_address >= USER_COMPOSITOR_FLIP_BASE
                && virtual_address < USER_COMPOSITOR_FLIP_END);
        if virtual_address % PAGE_SIZE != 0
            || physical_address % PAGE_SIZE != 0
            || (!ordinary_user_page
                && !framebuffer_page
                && !flip_framebuffer_page
                && !cursor_page
                && !compositor_page)
        {
            return Err(ProcessError::InvalidAddress);
        }

        let l0_descriptor = unsafe { read_entry(self.root, 0) };
        let l1 = (l0_descriptor & ADDRESS_MASK) as *mut u8;
        let l1_index = ((virtual_address >> 30) & 0x1ff) as usize;
        let l1_descriptor = unsafe { read_entry(l1, l1_index) };
        let l2 = if l1_descriptor & (DESC_VALID | DESC_TABLE_OR_PAGE)
            == (DESC_VALID | DESC_TABLE_OR_PAGE)
        {
            (l1_descriptor & ADDRESS_MASK) as *mut u8
        } else {
            // Kernel identity mappings cover the first 4 GiB. Fullscreen EL0
            // aliases deliberately live above them, so create their L1 entry
            // without splitting or replacing any physical device mapping.
            if l1_descriptor != 0 {
                return Err(ProcessError::InvalidAddress);
            }
            let table = self.allocate_table()?;
            unsafe {
                write_entry(
                    l1,
                    l1_index,
                    table as u64 | DESC_VALID | DESC_TABLE_OR_PAGE,
                )
            };
            table
        };
        let l2_index = ((virtual_address >> 21) & 0x1ff) as usize;
        let l2_descriptor = unsafe { read_entry(l2, l2_index) };

        let l3 = if l2_descriptor & (DESC_VALID | DESC_TABLE_OR_PAGE)
            == (DESC_VALID | DESC_TABLE_OR_PAGE)
        {
            (l2_descriptor & ADDRESS_MASK) as *mut u8
        } else {
            // User memory lives below 16 MiB, away from early UART/SDHCI MMIO.
            // Replacing a 2 MiB device block here cannot disconnect the kernel.
            let table = self.allocate_table()?;
            unsafe {
                write_entry(
                    l2,
                    l2_index,
                    table as u64 | DESC_VALID | DESC_TABLE_OR_PAGE,
                )
            };
            table
        };

        let l3_index = ((virtual_address >> 12) & 0x1ff) as usize;
        if unsafe { read_entry(l3, l3_index) } & DESC_VALID != 0 {
            return Err(ProcessError::AddressInUse);
        }
        let access = if writable { AP_USER_RW } else { AP_USER_RO };
        let mut flags = DESC_VALID
            | DESC_TABLE_OR_PAGE
            | ATTR_NORMAL_WB
            | access
            | SH_INNER
            | AF
            | PXN;
        if !executable {
            flags |= UXN;
        }
        unsafe { write_entry(l3, l3_index, physical_address | flags) };
        Ok(())
    }

    fn enable(&self) {
        let root = self.root as u64;
        // MAIR: attr0 Device-nGnRnE, attr1 Normal WB, attr2 Device-nGnRE.
        let mair = (0xffu64 << 8) | (0x04u64 << 16);
        // 48-bit user VA, 4 KiB granule, 40-bit PA, TTBR1 disabled.
        let tcr = 16u64 | (1 << 6) | (1 << 8) | (3 << 12) | (1 << 23) | (2 << 32);
        unsafe {
            core::arch::asm!(
                "msr mair_el1, {mair}",
                "msr tcr_el1, {tcr}",
                "msr ttbr0_el1, {root}",
                "msr ttbr1_el1, xzr",
                "dsb ishst",
                "tlbi vmalle1",
                "dsb ish",
                "ic iallu",
                "dsb ish",
                "isb",
                mair = in(reg) mair,
                tcr = in(reg) tcr,
                root = in(reg) root,
                options(nostack),
            );
            let mut sctlr: u64;
            core::arch::asm!("mrs {value}, sctlr_el1", value = out(reg) sctlr, options(nostack));
            sctlr |= (1 << 0) | (1 << 2) | (1 << 3) | (1 << 4) | (1 << 12) | (1 << 19);
            core::arch::asm!(
                "msr sctlr_el1, {value}",
                "isb",
                value = in(reg) sctlr,
                options(nostack),
            );
        }
    }
}

unsafe fn read_entry(table: *mut u8, index: usize) -> u64 {
    unsafe { ptr::read((table as *const u64).add(index)) }
}

unsafe fn write_entry(table: *mut u8, index: usize, value: u64) {
    unsafe { ptr::write((table as *mut u64).add(index), value) };
}

/// Map a loaded ELF and its stack, enable the MMU, and enter init at EL0.
/// On success this function never returns.
pub fn start(loaded: &LoadedElf) -> Result<(), ProcessError> {
    if loaded.segments.is_empty() {
        return Err(ProcessError::NoEntryPoint);
    }
    let has_entry = loaded.segments.iter().any(|segment| {
        segment.flags & 1 != 0
            && loaded.entry_point >= segment.vaddr
            && loaded.entry_point < segment.vaddr.saturating_add(segment.memsz)
    });
    if !has_entry {
        return Err(ProcessError::NoEntryPoint);
    }

    let mut space = AddressSpace::new()?;
    for segment in &loaded.segments {
        let page_offset = segment.vaddr & (PAGE_SIZE - 1);
        let first_page = segment.vaddr - page_offset;
        let mapped_size = page_offset
            .checked_add(segment.memsz)
            .ok_or(ProcessError::InvalidAddress)?;
        let end = first_page
            .checked_add(mapped_size)
            .ok_or(ProcessError::InvalidAddress)?;
        if first_page < USER_BASE || end > USER_STACK_BOTTOM {
            return Err(ProcessError::InvalidAddress);
        }

        let mut offset = 0u64;
        while offset < mapped_size {
            space.map_user_page(
                first_page + offset,
                segment.base + offset,
                segment.flags & 2 != 0,
                segment.flags & 1 != 0,
            )?;
            offset += PAGE_SIZE;
        }
    }

    let stack = heap::alloc_pages(USER_STACK_ORDER).ok_or(ProcessError::OutOfMemory)?;
    for page in 0..(PAGE_SIZE << USER_STACK_ORDER) / PAGE_SIZE {
        space.map_user_page(
            USER_STACK_BOTTOM + page * PAGE_SIZE,
            stack + page * PAGE_SIZE,
            true,
            false,
        )?;
    }

    #[cfg(feature = "sm6225")]
    for offset in (0..USER_FRAMEBUFFER_SIZE).step_by(PAGE_SIZE as usize) {
        space.map_user_page(
            USER_FRAMEBUFFER_BASE + offset,
            TOPAZ_FRAMEBUFFER_BASE + offset,
            true,
            false,
        )?;
    }
    #[cfg(feature = "dpu_flip")]
    if let Some(physical) = crate::arch::aarch64::drivers::flip::user_buffer() {
        for offset in (0..USER_FRAMEBUFFER_SIZE).step_by(PAGE_SIZE as usize) {
            space.map_user_page(
                USER_FLIP_FRAMEBUFFER_BASE + offset,
                physical as u64 + offset,
                true,
                false,
            )?;
        }
    }
    #[cfg(feature = "dpu_overlay")]
    if let Some(physical) = crate::arch::aarch64::drivers::shell_overlay::user_buffer() {
        for offset in (0..USER_CURSOR_SIZE).step_by(PAGE_SIZE as usize) {
            space.map_user_page(
                USER_CURSOR_BASE + offset,
                physical as u64 + offset,
                true,
                false,
            )?;
        }
    }
    #[cfg(feature = "dpu_compositor")]
    if let Some(physical) = crate::arch::aarch64::drivers::shell_compositor::user_buffers() {
        for (alias, address) in [
            (USER_COMPOSITOR_BASE, physical[0]),
            (USER_COMPOSITOR_FLIP_BASE, physical[1]),
        ] {
            for offset in (0..USER_FRAMEBUFFER_SIZE).step_by(PAGE_SIZE as usize) {
                space.map_user_page(alias + offset, address as u64 + offset, true, false)?;
            }
        }
    }

    space.enable();
    unsafe { enter_el0(loaded.entry_point, USER_STACK_TOP) }
}

#[repr(C)]
pub struct UserTrapFrame {
    pub registers: [u64; 31],
    // Keep the complete 288-byte frame 16-byte aligned for the Rust call.
    pub _padding: u64,
    pub stack_el0: u64,
    pub esr: u64,
    pub elr: u64,
    pub spsr: u64,
}

/// Entry called by the lower-EL AArch64 synchronous vector.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rust_user_syscall(frame: *mut UserTrapFrame) {
    let frame = unsafe { &mut *frame };
    let exception_class = (frame.esr >> 26) & 0x3f;
    if exception_class != 0x15 {
        console_bytes(b"NOX-KERNEL: unexpected EL0 exception, ESR=");
        console_hex(frame.esr);
        console_bytes(b"\n");
        idle();
    }

    #[cfg(feature = "sm6225")]
    if !EL0_CONFIRMED.swap(true, core::sync::atomic::Ordering::Relaxed) {
        // Unlike the cyan handoff marker, green is set only after a real EL0 trap.
        crate::early_fb::block(4, 0x0000_ff00);
    }

    let number = frame.registers[8];
    match number {
        SYS_WRITE => {
            let address = frame.registers[0] as usize;
            let length = frame.registers[1] as usize;
            frame.registers[0] = match user_bytes(address, length) {
                Ok(bytes) => match core::str::from_utf8(bytes) {
                    Ok(text) => {
                        console_bytes(text.as_bytes());
                        length as u64
                    }
                    Err(_) => (-3i64) as u64,
                },
                Err(error) => error as u64,
            };
        }
        SYS_EXIT => {
            console_bytes(b"NOX-KERNEL: init exited; kernel idle\n");
            idle();
        }
        SYS_YIELD => {
            // Preemptive scheduling is not active yet. A 1 ms counter-based pause
            // bounds touch polling without depending on timer::init() or EL0 WFI.
            crate::arch::aarch64::timer::busy_wait_us(1000);
            frame.registers[0] = 0;
        }
        SYS_FB_INFO => {
            #[cfg(feature = "sm6225")]
            {
                frame.registers[0] = 1080;
                frame.registers[1] = 2400;
                frame.registers[2] = 1080 * 4;
                frame.registers[3] = 1080 * 2400 * 4;
                frame.registers[4] = 0;
                frame.registers[5] = 0;
                frame.registers[6] = 0;
                frame.registers[7] = 0;
                #[cfg(feature = "dpu_flip")]
                if crate::arch::aarch64::drivers::flip::user_buffer().is_some() {
                    frame.registers[4] = USER_FLIP_FRAMEBUFFER_BASE;
                    frame.registers[5] = 1;
                }
                #[cfg(feature = "dpu_overlay")]
                if crate::arch::aarch64::drivers::shell_overlay::user_buffer().is_some() {
                    frame.registers[6] = USER_CURSOR_BASE;
                    frame.registers[7] = 1;
                }
                #[cfg(feature = "dpu_compositor")]
                if crate::arch::aarch64::drivers::shell_compositor::user_buffers().is_some() {
                    frame.registers[6] = USER_COMPOSITOR_BASE;
                    frame.registers[7] = 2;
                }
            }
            #[cfg(not(feature = "sm6225"))]
            {
                frame.registers[0] = (-38i64) as u64;
                frame.registers[4] = 0;
                frame.registers[5] = 0;
                frame.registers[6] = 0;
                frame.registers[7] = 0;
            }
        }
        SYS_FB_PRESENT => {
            #[cfg(feature = "sm6225")]
            {
                #[cfg(feature = "dpu_flip")]
                if frame.registers[0] != 0 {
                    frame.registers[0] = match crate::arch::aarch64::drivers::flip::present(
                        frame.registers[0],
                    ) {
                        Ok(()) => 0,
                        Err(error) => error as u64,
                    };
                } else {
                    clean_abl_framebuffer();
                    frame.registers[0] = 0;
                }
                #[cfg(not(feature = "dpu_flip"))]
                {
                    clean_abl_framebuffer();
                    frame.registers[0] = 0;
                }
            }
            #[cfg(not(feature = "sm6225"))]
            {
                frame.registers[0] = (-38i64) as u64;
            }
        }
        SYS_CURSOR_PRESENT => {
            #[cfg(feature = "dpu_overlay")]
            {
                frame.registers[0] = match crate::arch::aarch64::drivers::shell_overlay::present(
                    frame.registers[0],
                    frame.registers[1],
                ) {
                    Ok(()) => 0,
                    Err(error) => error as u64,
                };
            }
            #[cfg(not(feature = "dpu_overlay"))]
            {
                frame.registers[0] = (-38i64) as u64;
            }
        }
        SYS_COMPOSITOR_PRESENT => {
            #[cfg(feature = "dpu_compositor")]
            {
                frame.registers[0] = match crate::arch::aarch64::drivers::shell_compositor::present(
                    frame.registers[0],
                ) {
                    Ok(()) => 0,
                    Err(error) => error as u64,
                };
            }
            #[cfg(not(feature = "dpu_compositor"))]
            {
                frame.registers[0] = (-38i64) as u64;
            }
        }
        SYS_TOUCH_POLL => {
            #[cfg(feature = "gfx_test")]
            {
                // Exercise down/up handling without pretending QEMU has an FT5452.
                let poll = GFX_TOUCH_POLLS.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
                frame.registers[0] = u64::from(poll == 0);
                frame.registers[1] = if poll == 0 { 540 } else { 0 };
                frame.registers[2] = if poll == 0 { 1950 } else { 0 };
            }
            #[cfg(all(feature = "sm6225", not(feature = "gfx_test")))]
            {
                let mut contacts = [crate::input::focaltech::Contact { id: 0, x: 0, y: 0 };
                    crate::input::focaltech::MAX_CONTACTS];
                match crate::arch::aarch64::drivers::touch::poll(&mut contacts) {
                    Ok(0) => {
                        frame.registers[0] = 0;
                        frame.registers[1] = 0;
                        frame.registers[2] = 0;
                    }
                    Ok(_) => {
                        frame.registers[0] = 1;
                        frame.registers[1] = contacts[0].x as u64;
                        frame.registers[2] = contacts[0].y as u64;
                    }
                    Err(error) => frame.registers[0] = touch_error(error),
                }
            }
            #[cfg(not(feature = "sm6225"))]
            {
                frame.registers[0] = (-38i64) as u64;
            }
        }
        SYS_TOUCH_READ => {
            let address = frame.registers[0] as usize;
            let length = frame.registers[1] as usize;
            if length != TOUCH_REPORT_SIZE || address % core::mem::align_of::<u64>() != 0 {
                frame.registers[0] = (-22i64) as u64; // EINVAL
            } else if let Err(error) = user_range(address, length, true) {
                frame.registers[0] = error as u64;
            } else {
                let report = unsafe {
                    core::slice::from_raw_parts_mut(address as *mut u64, TOUCH_REPORT_WORDS as usize)
                };
                #[cfg(feature = "gfx_test")]
                {
                    let poll = GFX_MULTI_TOUCH_POLLS.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
                    report[0] = 0;
                    match poll {
                        0..=30 => {
                            // Two independently tracked fingers, then a release.
                            let second = if poll == 0 { 1950 } else { 1700 + poll * 12 };
                            report[0] = 2;
                            report[1] = 540;
                            report[2] = second as u64;
                            report[3] = 3;
                            report[4] = 760;
                            report[5] = if poll == 0 { 1900 } else { (1450 + poll * 14) as u64 };
                            report[6] = 7;
                        }
                        121..=130 => synthetic_contact(report, 300, 700, 1),
                        301..=310 => synthetic_contact(report, 200, 100, 2),
                        451..=491 => {
                            let step = poll - 451;
                            synthetic_contact(report, 900, 1700 - step * 15, 4);
                        }
                        _ => {}
                    }
                    frame.registers[0] = report[0];
                }
                #[cfg(all(feature = "sm6225", not(feature = "gfx_test")))]
                {
                    let mut contacts = [crate::input::focaltech::Contact { id: 0, x: 0, y: 0 };
                        crate::input::focaltech::MAX_CONTACTS];
                    match crate::arch::aarch64::drivers::touch::poll(&mut contacts) {
                        Ok(count) => {
                            report[0] = count as u64;
                            for (index, contact) in contacts.iter().take(count).enumerate() {
                                let base = 1 + index * 3;
                                report[base] = contact.x as u64;
                                report[base + 1] = contact.y as u64;
                                report[base + 2] = contact.id as u64;
                            }
                            frame.registers[0] = count as u64;
                        }
                        Err(error) => frame.registers[0] = touch_error(error),
                    }
                }
                #[cfg(not(feature = "sm6225"))]
                {
                    frame.registers[0] = (-38i64) as u64;
                }
            }
        }
        _ => frame.registers[0] = (-38i64) as u64, // ENOSYS
    }
}

fn user_range(address: usize, length: usize, writable: bool) -> Result<(), i64> {
    // Never turn an unchecked EL0 integer into a kernel slice. Besides keeping
    // pointers inside the user VA window, walk every page so an unmapped hole or
    // read-only ELF page cannot cause an EL1 data abort or a permission bypass.
    let end = address.checked_add(length).ok_or(-14)?;
    if address < USER_BASE as usize || end > USER_LIMIT as usize {
        return Err(-14); // EFAULT
    }
    if length == 0 {
        return Ok(());
    }

    let root: u64;
    unsafe { core::arch::asm!("mrs {root}, ttbr0_el1", root = out(reg) root, options(nostack)) };
    let root = (root & ADDRESS_MASK) as *mut u8;
    let mut page = address as u64 & !(PAGE_SIZE - 1);
    let last = (end as u64 - 1) & !(PAGE_SIZE - 1);
    loop {
        if !user_page_accessible(root, page, writable) {
            return Err(-14); // EFAULT
        }
        if page == last {
            return Ok(());
        }
        page += PAGE_SIZE;
    }
}

fn user_page_accessible(root: *mut u8, address: u64, writable: bool) -> bool {
    let indices = [
        ((address >> 39) & 0x1ff) as usize,
        ((address >> 30) & 0x1ff) as usize,
        ((address >> 21) & 0x1ff) as usize,
        ((address >> 12) & 0x1ff) as usize,
    ];
    let mut table = root;
    for index in &indices[..3] {
        let descriptor = unsafe { read_entry(table, *index) };
        if descriptor & (DESC_VALID | DESC_TABLE_OR_PAGE) != (DESC_VALID | DESC_TABLE_OR_PAGE) {
            return false;
        }
        table = (descriptor & ADDRESS_MASK) as *mut u8;
    }

    let descriptor = unsafe { read_entry(table, indices[3]) };
    if descriptor & (DESC_VALID | DESC_TABLE_OR_PAGE | AF) != (DESC_VALID | DESC_TABLE_OR_PAGE | AF) {
        return false;
    }
    let access = descriptor & (3 << 6);
    if writable {
        access == AP_USER_RW
    } else {
        // AP 01 and 11 both permit EL0 reads; EL1-only mappings do not.
        access & AP_USER_RW != 0
    }
}

fn user_bytes(address: usize, length: usize) -> Result<&'static [u8], i64> {
    if length > MAX_DEBUG_WRITE {
        return Err(-1);
    }
    user_range(address, length, false)?;
    Ok(unsafe { core::slice::from_raw_parts(address as *const u8, length) })
}

#[cfg(feature = "gfx_test")]
fn synthetic_contact(report: &mut [u64], x: u32, y: u32, id: u32) {
    report[0] = 1;
    report[1] = x as u64;
    report[2] = y as u64;
    report[3] = id as u64;
}

#[cfg(feature = "sm6225")]
fn clean_abl_framebuffer() {
    // Userspace draws through Normal-WB mappings at a fixed alias. Clean that
    // range for display DMA. CIVAC also discards stale clean cache lines.
    for address in (USER_FRAMEBUFFER_BASE..USER_FRAMEBUFFER_END).step_by(64) {
        unsafe {
            core::arch::asm!(
                "dc civac, {address}",
                address = in(reg) address,
                options(nostack),
            )
        };
    }
    unsafe { core::arch::asm!("dsb sy", options(nostack)) };
}

#[cfg(all(feature = "sm6225", not(feature = "gfx_test")))]
fn touch_error(error: crate::arch::aarch64::drivers::touch::TouchError) -> u64 {
    match error {
        crate::arch::aarch64::drivers::touch::TouchError::NotReady => (-19i64) as u64,
        _ => (-5i64) as u64,
    }
}

fn console_bytes(bytes: &[u8]) {
    #[cfg(feature = "sm6225")]
    if let Ok(text) = core::str::from_utf8(bytes) {
        crate::arch::aarch64::drivers::fb_console::print(core::format_args!("{}", text));
    }

    #[cfg(not(feature = "sm6225"))]
    for byte in bytes {
        crate::arch::aarch64::drivers::uart::putc(*byte);
    }
}

fn console_hex(value: u64) {
    let mut output = [0u8; 18];
    output[0] = b'0';
    output[1] = b'x';
    for (index, byte) in output[2..].iter_mut().enumerate() {
        let nibble = ((value >> ((15 - index) * 4)) & 0xf) as u8;
        *byte = match nibble {
            0..=9 => b'0' + nibble,
            _ => b'a' + nibble - 10,
        };
    }
    console_bytes(&output);
}

fn idle() -> ! {
    loop {
        unsafe { core::arch::asm!("wfe", options(nostack)) };
    }
}
