//! System Call Interface

use crate::arch::aarch64::exceptions::ExceptionContext;
use core::arch::asm;

/// Syscall numbers
#[repr(u64)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyscallNum {
    // Process management
    Exit = 1,
    Fork = 2,
    Exec = 3,
    Wait = 4,
    GetPid = 5,
    GetPpid = 6,

    // Memory management
    Mmap = 10,
    Munmap = 11,
    Mprotect = 12,
    Brk = 13,

    // File system
    Open = 20,
    Close = 21,
    Read = 22,
    Write = 23,
    Lseek = 24,
    Stat = 25,
    Fstat = 26,
    Mkdir = 27,
    Rmdir = 28,
    Unlink = 29,

    // Device I/O
    Ioctl = 30,

    // Time
    GetTime = 40,
    Sleep = 41,
    Nanosleep = 42,

    // IPC
    Pipe = 50,
    ShmGet = 51,
    ShmAt = 52,
    MsgGet = 53,
    MsgSend = 54,
    MsgRecv = 55,

    // System info
    SysInfo = 60,
    GetCpuInfo = 61,

    // Debug
    DebugPrint = 100,
}

impl SyscallNum {
    pub fn from_repr(val: u64) -> Option<Self> {
        match val {
            1 => Some(SyscallNum::Exit),
            2 => Some(SyscallNum::Fork),
            3 => Some(SyscallNum::Exec),
            4 => Some(SyscallNum::Wait),
            5 => Some(SyscallNum::GetPid),
            6 => Some(SyscallNum::GetPpid),
            10 => Some(SyscallNum::Mmap),
            11 => Some(SyscallNum::Munmap),
            12 => Some(SyscallNum::Mprotect),
            13 => Some(SyscallNum::Brk),
            20 => Some(SyscallNum::Open),
            21 => Some(SyscallNum::Close),
            22 => Some(SyscallNum::Read),
            23 => Some(SyscallNum::Write),
            24 => Some(SyscallNum::Lseek),
            25 => Some(SyscallNum::Stat),
            26 => Some(SyscallNum::Fstat),
            27 => Some(SyscallNum::Mkdir),
            28 => Some(SyscallNum::Rmdir),
            29 => Some(SyscallNum::Unlink),
            30 => Some(SyscallNum::Ioctl),
            40 => Some(SyscallNum::GetTime),
            41 => Some(SyscallNum::Sleep),
            42 => Some(SyscallNum::Nanosleep),
            50 => Some(SyscallNum::Pipe),
            51 => Some(SyscallNum::ShmGet),
            52 => Some(SyscallNum::ShmAt),
            53 => Some(SyscallNum::MsgGet),
            54 => Some(SyscallNum::MsgSend),
            55 => Some(SyscallNum::MsgRecv),
            60 => Some(SyscallNum::SysInfo),
            61 => Some(SyscallNum::GetCpuInfo),
            100 => Some(SyscallNum::DebugPrint),
            _ => None,
        }
    }
}

/// Syscall return value
pub type SyscallResult = Result<u64, SyscallError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum SyscallError {
    Success = 0,
    InvalidArg = -1,
    PermissionDenied = -2,
    NotFound = -3,
    NoMemory = -4,
    Busy = -5,
    Interrupted = -6,
    InvalidFd = -7,
    NotImplemented = -8,
    IoError = -9,
    Timeout = -10,
}

impl From<SyscallError> for i64 {
    fn from(e: SyscallError) -> Self {
        e as i64
    }
}

/// Handle syscall from exception handler
pub fn handle_syscall(ctx: &mut ExceptionContext) -> u64 {
    // Syscall number in x8 (per AAPCS64)
    let num = ctx.x8;
    let args = [ctx.x0, ctx.x1, ctx.x2, ctx.x3, ctx.x4, ctx.x5];

    let result = dispatch(num, args);

    match result {
        Ok(val) => val,
        Err(e) => e as u64,
    }
}

fn dispatch(num: u64, args: [u64; 6]) -> SyscallResult {
    let syscall = SyscallNum::from_repr(num).ok_or(SyscallError::InvalidArg)?;

    match syscall {
        SyscallNum::Exit => sys_exit(args[0] as i32),
        SyscallNum::GetPid => sys_getpid(),
        SyscallNum::GetPpid => sys_getppid(),
        SyscallNum::GetTime => sys_gettime(),
        SyscallNum::Sleep => sys_sleep(args[0]),
        SyscallNum::DebugPrint => sys_debug_print(args[0], args[1]),
        SyscallNum::Mmap => sys_mmap(args[0], args[1], args[2], args[3], args[4], args[5]),
        SyscallNum::Munmap => sys_munmap(args[0], args[1]),
        SyscallNum::Open => sys_open(args[0] as *const u8, args[1] as u32),
        SyscallNum::Close => sys_close(args[0] as i32),
        SyscallNum::Read => sys_read(args[0] as i32, args[1] as *mut u8, args[1] as usize),
        SyscallNum::Write => sys_write(args[0] as i32, args[1] as *const u8, args[2] as usize),
        _ => Err(SyscallError::NotImplemented),
    }
}

// Syscall implementations
fn sys_exit(code: i32) -> SyscallResult {
    // Terminate current task
    crate::scheduler::block_task();
    Err(SyscallError::Interrupted) // Never returns
}

fn sys_getpid() -> SyscallResult {
    Ok(crate::scheduler::current_task_id())
}

fn sys_getppid() -> SyscallResult {
    // TODO: Return parent PID
    Ok(0)
}

fn sys_gettime() -> SyscallResult {
    let ms = crate::arch::aarch64::timer::current_ms();
    Ok(ms)
}

fn sys_sleep(ms: u64) -> SyscallResult {
    crate::scheduler::sleep_ms(ms);
    Ok(0)
}

fn sys_debug_print(ptr: u64, len: u64) -> SyscallResult {
    // Copy string from user space
    // For now, just log
    log::debug!("User debug: ptr={:#x} len={}", ptr, len);
    Ok(0)
}

fn sys_mmap(addr: u64, len: u64, prot: u64, flags: u64, fd: u64, offset: u64) -> SyscallResult {
    // Map memory in user address space
    // TODO: Implement
    Err(SyscallError::NotImplemented)
}

fn sys_munmap(addr: u64, len: u64) -> SyscallResult {
    Err(SyscallError::NotImplemented)
}

fn sys_open(path: *const u8, flags: u32) -> SyscallResult {
    Err(SyscallError::NotImplemented)
}

fn sys_close(fd: i32) -> SyscallResult {
    Err(SyscallError::NotImplemented)
}

fn sys_read(fd: i32, buf: *mut u8, count: usize) -> SyscallResult {
    Err(SyscallError::NotImplemented)
}

fn sys_write(fd: i32, buf: *const u8, count: usize) -> SyscallResult {
    // For stdout/stderr, write to UART
    if fd == 1 || fd == 2 {
        let slice = unsafe { core::slice::from_raw_parts(buf, count) };
        if let Ok(s) = core::str::from_utf8(slice) {
            crate::arch::aarch64::drivers::uart::puts(s);
        }
        Ok(count as u64)
    } else {
        Err(SyscallError::InvalidFd)
    }
}

/// Syscall entry from assembly (SVC handler)
#[unsafe(no_mangle)]
pub unsafe extern "C" fn syscall_entry() {
    // This is called from assembly vector table
    // The actual register saving/restoring is done in the vector table assembly
    // Just call the dispatch function
    let num: u64;
    let a0: u64;
    let a1: u64;
    let a2: u64;
    let a3: u64;
    let a4: u64;
    let a5: u64;

    unsafe {
        core::arch::asm!(
            "mov {}, x8",  // syscall number in x8
            "mov {}, x0",  // arg0
            "mov {}, x1",  // arg1
            "mov {}, x2",  // arg2
            "mov {}, x3",  // arg3
            "mov {}, x4",  // arg4
            "mov {}, x5",  // arg5
            out(reg) num,
            out(reg) a0,
            out(reg) a1,
            out(reg) a2,
            out(reg) a3,
            out(reg) a4,
            out(reg) a5,
        );
    }

    let result = dispatch_asm(num, a0, a1, a2, a3, a4, a5);

    // Return value in x0
    unsafe {
        core::arch::asm!("mov x0, {}", in(reg) result);
    }
}

#[unsafe(no_mangle)]
extern "C" fn dispatch_asm(num: u64, a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64) -> u64 {
    let args = [a0, a1, a2, a3, a4, a5];
    match dispatch(num, args) {
        Ok(v) => v,
        Err(e) => e as u64,
    }
}