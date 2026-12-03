//! Nox Init - PID 1 userspace process
//! Mounts filesystems, starts services, spawns shell

use libc::{c_int, c_char, c_void, pid_t, uid_t, gid_t};
use std::ffi::CString;
use std::process::Command;

extern "C" {
    fn mount(source: *const c_char, target: *const c_char, fstype: *const c_char, flags: c_ulong, data: *const c_void) -> c_int;
    fn umount(target: *const c_char) -> c_int;
    fn chdir(path: *const c_char) -> c_int;
    fn mkdir(path: *const c_char, mode: u32) -> c_int;
    fn open(path: *const c_char, flags: c_int, mode: u32) -> c_int;
    fn close(fd: c_int) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
    fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    fn fork() -> pid_t;
    fn execve(path: *const c_char, argv: *const *const c_char, envp: *const *const c_char) -> c_int;
    fn waitpid(pid: pid_t, status: *mut c_int, options: c_int) -> pid_t;
    fn setsid() -> pid_t;
    fn setuid(uid: uid_t) -> c_int;
    fn setgid(gid: gid_t) -> c_int;
    fn getpid() -> pid_t;
    fn signal(sig: c_int, handler: extern "C" fn(c_int)) -> extern "C" fn(c_int);
}

const MS_RDONLY: c_ulong = 1;
const MS_NOSUID: c_ulong = 2;
const MS_NODEV: c_ulong = 4;
const MS_NOEXEC: c_ulong = 8;
const MS_SYNCHRONOUS: c_ulong = 16;
const MS_REMOUNT: c_ulong = 32;
const MS_BIND: c_ulong = 4096;

const O_RDONLY: c_int = 0;
const O_WRONLY: c_int = 1;
const O_RDWR: c_int = 2;
const O_CREAT: c_int = 64;
const O_TRUNC: c_int = 512;

const SIGCHLD: c_int = 17;

fn cstr(s: &str) -> CString {
    CString::new(s).unwrap()
}

fn mount_fs(source: &str, target: &str, fstype: &str, flags: c_ulong) -> Result<(), String> {
    let res = unsafe {
        mount(
            cstr(source).as_ptr(),
            cstr(target).as_ptr(),
            cstr(fstype).as_ptr(),
            flags,
            std::ptr::null(),
        )
    };
    if res < 0 {
        Err(format!("mount {} on {} failed: {}", source, target, res))
    } else {
        Ok(())
    }
}

fn create_dir(path: &str) {
    let _ = unsafe { mkdir(cstr(path).as_ptr(), 0o755) };
}

fn write_file(path: &str, content: &str) {
    let fd = unsafe { open(cstr(path).as_ptr(), O_WRONLY | O_CREAT | O_TRUNC, 0o644) };
    if fd >= 0 {
        unsafe { write(fd, content.as_ptr() as *const c_void, content.len()) };
        unsafe { close(fd) };
    }
}

fn spawn_service(name: &str, args: &[&str]) -> pid_t {
    let pid = unsafe { fork() };
    if pid == 0 {
        // Child
        let c_args: Vec<CString> = args.iter().map(|s| cstr(s)).collect();
        let c_argv: Vec<*const c_char> = c_args.iter().map(|s| s.as_ptr()).chain(std::iter::once(std::ptr::null())).collect();
        let c_env: Vec<*const c_char> = vec![std::ptr::null()];

        unsafe { execve(c_args[0].as_ptr(), c_argv.as_ptr(), c_env.as_ptr()) };
        std::process::exit(1);
    } else if pid > 0 {
        println!("[init] Started {} (pid {})", name, pid);
        pid
    } else {
        eprintln!("[init] Failed to fork for {}", name);
        -1
    }
}

fn reap_children() {
    loop {
        let mut status = 0;
        let pid = unsafe { waitpid(-1, &mut status, libc::WNOHANG) };
        if pid <= 0 { break; }
        println!("[init] Reaped child pid {}", pid);
    }
}

fn main() {
    println!("=== Nox Init Starting ===");
    println!("PID: {}", unsafe { getpid() });

    // Create essential directories
    for dir in &["/proc", "/sys", "/dev", "/tmp", "/run", "/var/log", "/etc", "/mnt"] {
        create_dir(dir);
    }

    // Mount virtual filesystems
    println!("[init] Mounting virtual filesystems...");
    mount_fs("proc", "/proc", "proc", 0).unwrap_or_else(|e| eprintln!("{}", e));
    mount_fs("sysfs", "/sys", "sysfs", 0).unwrap_or_else(|e| eprintln!("{}", e));
    mount_fs("devtmpfs", "/dev", "devtmpfs", 0).unwrap_or_else(|e| eprintln!("{}", e));
    mount_fs("tmpfs", "/tmp", "tmpfs", MS_NOSUID | MS_NODEV).unwrap_or_else(|e| eprintln!("{}", e));
    mount_fs("tmpfs", "/run", "tmpfs", MS_NOSUID | MS_NODEV).unwrap_or_else(|e| eprintln!("{}", e));

    // Create device nodes
    create_dir("/dev/pts");
    create_dir("/dev/shm");

    // Set up basic /etc files
    write_file("/etc/hostname", "nox");
    write_file("/etc/hosts", "127.0.0.1\tlocalhost\n::1\tlocalhost\n");
    write_file("/etc/passwd", "root:x:0:0:root:/root:/bin/sh\n");
    write_file("/etc/group", "root:x:0:\n");

    // Start essential services
    println!("[init] Starting services...");

    // Logger
    spawn_service("logger", &["/bin/logd"]);

    // Network (if available)
    // spawn_service("network", &["/bin/netd"]);

    // Display server (if display available)
    // spawn_service("display", &["/bin/compositor"]);

    // Shell on console
    println!("[init] Starting shell on console...");
    let shell_pid = spawn_service("shell", &["/bin/sh", "-l"]);

    // Main loop: reap children, restart critical services
    println!("[init] Entering main loop...");
    loop {
        reap_children();

        // Restart shell if it died
        // TODO: Track critical services

        // Sleep a bit
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}