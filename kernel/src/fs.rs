//! Filesystem - VFS layer and basic filesystems

pub mod ext4;
pub mod extent;
pub mod superblock;

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use alloc::boxed::Box;
use core::sync::atomic::{AtomicU32, Ordering};
use spin::Mutex;

/// File type
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum FileType {
    Unknown = 0,
    Regular = 1,
    Directory = 2,
    Symlink = 3,
    BlockDevice = 4,
    CharDevice = 5,
    Fifo = 6,
    Socket = 7,
}

/// File permissions
#[derive(Debug, Clone, Copy)]
pub struct Permissions {
    pub mode: u16,
    pub uid: u32,
    pub gid: u32,
}

impl Default for Permissions {
    fn default() -> Self {
        Self { mode: 0o644, uid: 0, gid: 0 }
    }
}

/// VFS Inode
pub struct Inode {
    pub ino: u64,
    pub fs_id: u32,
    pub file_type: FileType,
    pub permissions: Permissions,
    pub size: u64,
    pub blocks: u64,
    pub atime: u64,
    pub mtime: u64,
    pub ctime: u64,
    pub links: u32,
    pub data: InodeData,
}

#[derive(Debug)]
pub enum InodeData {
    File(Vec<u8>),
    Directory(Vec<DirEntry>),
    Symlink(String),
    Device { major: u32, minor: u32 },
    None,
}

#[derive(Debug, Clone)]
pub struct DirEntry {
    pub name: String,
    pub ino: u64,
    pub file_type: FileType,
}

/// VFS File handle
pub struct File {
    pub inode: u64,
    pub offset: u64,
    pub flags: u32,
    pub ref_count: AtomicU32,
}

/// Filesystem trait - uses &self for thread-safe access, implementations use interior mutability
pub trait Filesystem: Send + Sync {
    fn name(&self) -> &'static str;
    fn mount(&self, device: &str, options: &str) -> Result<u32, FsError>;
    fn unmount(&self, fs_id: u32) -> Result<(), FsError>;
    fn create_inode(&self, fs_id: u32, parent: u64, name: &str, file_type: FileType, perm: Permissions) -> Result<u64, FsError>;
    fn lookup(&self, fs_id: u32, parent: u64, name: &str) -> Result<u64, FsError>;
    fn read_inode(&self, fs_id: u32, ino: u64) -> Result<Inode, FsError>;
    fn write_inode(&self, fs_id: u32, inode: &Inode) -> Result<(), FsError>;
    fn read_file(&self, fs_id: u32, ino: u64, offset: u64, buf: &mut [u8]) -> Result<usize, FsError>;
    fn write_file(&self, fs_id: u32, ino: u64, offset: u64, buf: &[u8]) -> Result<usize, FsError>;
    fn list_dir(&self, fs_id: u32, ino: u64) -> Result<Vec<DirEntry>, FsError>;
    fn unlink(&self, fs_id: u32, parent: u64, name: &str) -> Result<(), FsError>;
    fn statfs(&self, fs_id: u32) -> Result<StatFs, FsError>;
}

#[derive(Debug, Clone, Copy)]
pub struct StatFs {
    pub blocks: u64,
    pub free_blocks: u64,
    pub available_blocks: u64,
    pub files: u64,
    pub free_files: u64,
    pub block_size: u32,
    pub name_len: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsError {
    NotFound,
    PermissionDenied,
    NoSpace,
    InvalidArg,
    NotDirectory,
    IsDirectory,
    NotEmpty,
    AlreadyExists,
    IoError,
    NotImplemented,
    NotMounted,
}

/// VFS layer
pub struct Vfs {
    filesystems: Vec<Box<dyn Filesystem>>,
    mounts: Vec<MountPoint>,
    next_inode: AtomicU32,
}

#[derive(Debug)]
pub struct MountPoint {
    pub fs_id: u32,
    pub device: String,
    pub mount_point: String,
    pub root_inode: u64,
    pub options: String,
}

impl Vfs {
    pub fn new() -> Self {
        Self {
            filesystems: Vec::new(),
            mounts: Vec::new(),
            next_inode: AtomicU32::new(1),
        }
    }

    pub fn register_fs(&mut self, fs: Box<dyn Filesystem>) -> u32 {
        let id = self.filesystems.len() as u32;
        self.filesystems.push(fs);
        id
    }

    pub fn mount(&mut self, fs_name: &str, device: &str, mount_point: &str, options: &str) -> Result<u32, FsError> {
        let fs_idx = self.filesystems.iter().position(|fs| fs.name() == fs_name)
            .ok_or(FsError::NotFound)?;

        let fs_id = self.next_inode.fetch_add(1, Ordering::Relaxed);
        self.filesystems[fs_idx].mount(device, options)?;

        let mount = MountPoint {
            fs_id,
            device: device.to_string(),
            mount_point: mount_point.to_string(),
            root_inode: 1, // TODO: get from fs
            options: options.to_string(),
        };

        self.mounts.push(mount);
        Ok(fs_id)
    }

    pub fn unmount(&mut self, mount_point: &str) -> Result<(), FsError> {
        let idx = self.mounts.iter().position(|m| m.mount_point == mount_point)
            .ok_or(FsError::NotMounted)?;

        let mount = self.mounts.remove(idx);
        self.filesystems[mount.fs_id as usize].unmount(mount.fs_id)?;
        Ok(())
    }

    pub fn resolve_path(&self, path: &str) -> Result<(u32, u64), FsError> {
        // Split path and traverse
        let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();

        // Find mount point
        let mut current_mount = None;
        let mut current_path = String::new();

        for mount in &self.mounts {
            if path.starts_with(&mount.mount_point) && mount.mount_point.len() > current_path.len() {
                current_mount = Some(mount);
                current_path = mount.mount_point.clone();
            }
        }

        let mount = current_mount.ok_or(FsError::NotFound)?;
        let fs = &self.filesystems[mount.fs_id as usize];

        let mut ino = mount.root_inode;
        for part in &parts[current_path.split('/').filter(|s| !s.is_empty()).count()..] {
            ino = fs.lookup(mount.fs_id, ino, part)?;
        }

        Ok((mount.fs_id, ino))
    }
}

// Global VFS instance - protected by Mutex for thread-safe access
static VFS: Mutex<Option<Vfs>> = Mutex::new(None);

/// Get VFS instance (returns a MutexGuard for safe access)
pub fn vfs() -> spin::MutexGuard<'static, Option<Vfs>> {
    VFS.lock()
}

/// Initialize filesystem subsystem
pub fn init() {
    *VFS.lock() = Some(Vfs::new());

    // Register built-in filesystems
    if let Some(vfs) = vfs().as_mut() {
        vfs.register_fs(Box::new(RamFs::new()));
        vfs.register_fs(Box::new(DevFs::new()));
        vfs.register_fs(Box::new(ProcFs::new()));
        vfs.register_fs(Box::new(SysFs::new()));

        // Mount pseudo filesystems
        vfs.mount("ramfs", "none", "/tmp", "").ok();
        vfs.mount("devfs", "none", "/dev", "").ok();
        vfs.mount("procfs", "none", "/proc", "").ok();
        vfs.mount("sysfs", "none", "/sys", "").ok();
    }

    log::info!("Filesystem initialized");
}

/// Ramfs - in-memory filesystem
pub struct RamFs {
    root: Inode,
    next_ino: u64,
}

impl RamFs {
    pub fn new() -> Self {
        let root = Inode {
            ino: 1,
            fs_id: 0,
            file_type: FileType::Directory,
            permissions: Permissions { mode: 0o755, ..Default::default() },
            size: 0,
            blocks: 0,
            atime: 0,
            mtime: 0,
            ctime: 0,
            links: 2,
            data: InodeData::Directory(Vec::new()),
        };

        Self { root, next_ino: 2 }
    }
}

impl Filesystem for RamFs {
    fn name(&self) -> &'static str { "ramfs" }

    fn mount(&self, _device: &str, _options: &str) -> Result<u32, FsError> { Ok(0) }
    fn unmount(&self, _fs_id: u32) -> Result<(), FsError> { Ok(()) }

    fn create_inode(&self, _fs_id: u32, parent: u64, name: &str, file_type: FileType, perm: Permissions) -> Result<u64, FsError> {
        // TODO: Use interior mutability for next_ino
        let ino = 2; // placeholder

        let inode = Inode {
            ino,
            fs_id: 0,
            file_type,
            permissions: perm,
            size: 0,
            blocks: 0,
            atime: 0,
            mtime: 0,
            ctime: 0,
            links: 1,
            data: match file_type {
                FileType::Directory => InodeData::Directory(Vec::new()),
                FileType::Symlink => InodeData::Symlink(String::new()),
                _ => InodeData::File(Vec::new()),
            },
        };

        // Add to parent directory
        // TODO: Implement
        Ok(ino)
    }

    fn lookup(&self, _fs_id: u32, parent: u64, name: &str) -> Result<u64, FsError> {
        // TODO: Implement
        Err(FsError::NotFound)
    }

    fn read_inode(&self, _fs_id: u32, ino: u64) -> Result<Inode, FsError> {
        // TODO: Implement
        Err(FsError::NotFound)
    }

    fn write_inode(&self, _fs_id: u32, _inode: &Inode) -> Result<(), FsError> { Ok(()) }
    fn read_file(&self, _fs_id: u32, _ino: u64, _offset: u64, _buf: &mut [u8]) -> Result<usize, FsError> { Err(FsError::NotImplemented) }
    fn write_file(&self, _fs_id: u32, _ino: u64, _offset: u64, _buf: &[u8]) -> Result<usize, FsError> { Err(FsError::NotImplemented) }
    fn list_dir(&self, _fs_id: u32, _ino: u64) -> Result<Vec<DirEntry>, FsError> { Ok(Vec::new()) }
    fn unlink(&self, _fs_id: u32, _parent: u64, _name: &str) -> Result<(), FsError> { Err(FsError::NotImplemented) }
    fn statfs(&self, _fs_id: u32) -> Result<StatFs, FsError> {
        Ok(StatFs { blocks: 0, free_blocks: 0, available_blocks: 0, files: 0, free_files: 0, block_size: 4096, name_len: 255 })
    }
}

/// Devfs - device filesystem
pub struct DevFs;
impl DevFs { pub fn new() -> Self { Self } }
impl Filesystem for DevFs {
    fn name(&self) -> &'static str { "devfs" }
    fn mount(&self, _: &str, _: &str) -> Result<u32, FsError> { Ok(0) }
    fn unmount(&self, _: u32) -> Result<(), FsError> { Ok(()) }
    fn create_inode(&self, _: u32, _: u64, _: &str, _: FileType, _: Permissions) -> Result<u64, FsError> { Err(FsError::NotImplemented) }
    fn lookup(&self, _: u32, _: u64, _: &str) -> Result<u64, FsError> { Err(FsError::NotFound) }
    fn read_inode(&self, _: u32, _: u64) -> Result<Inode, FsError> { Err(FsError::NotFound) }
    fn write_inode(&self, _: u32, _: &Inode) -> Result<(), FsError> { Ok(()) }
    fn read_file(&self, _: u32, _: u64, _: u64, _: &mut [u8]) -> Result<usize, FsError> { Err(FsError::NotImplemented) }
    fn write_file(&self, _: u32, _: u64, _: u64, _: &[u8]) -> Result<usize, FsError> { Err(FsError::NotImplemented) }
    fn list_dir(&self, _: u32, _: u64) -> Result<Vec<DirEntry>, FsError> { Ok(Vec::new()) }
    fn unlink(&self, _: u32, _: u64, _: &str) -> Result<(), FsError> { Err(FsError::NotImplemented) }
    fn statfs(&self, _: u32) -> Result<StatFs, FsError> { Ok(StatFs { blocks: 0, free_blocks: 0, available_blocks: 0, files: 0, free_files: 0, block_size: 4096, name_len: 255 }) }
}

/// Procfs - process filesystem
pub struct ProcFs;
impl ProcFs { pub fn new() -> Self { Self } }
impl Filesystem for ProcFs {
    fn name(&self) -> &'static str { "procfs" }
    fn mount(&self, _: &str, _: &str) -> Result<u32, FsError> { Ok(0) }
    fn unmount(&self, _: u32) -> Result<(), FsError> { Ok(()) }
    fn create_inode(&self, _: u32, _: u64, _: &str, _: FileType, _: Permissions) -> Result<u64, FsError> { Err(FsError::NotImplemented) }
    fn lookup(&self, _: u32, _: u64, _: &str) -> Result<u64, FsError> { Err(FsError::NotFound) }
    fn read_inode(&self, _: u32, _: u64) -> Result<Inode, FsError> { Err(FsError::NotFound) }
    fn write_inode(&self, _: u32, _: &Inode) -> Result<(), FsError> { Ok(()) }
    fn read_file(&self, _: u32, _: u64, _: u64, _: &mut [u8]) -> Result<usize, FsError> { Err(FsError::NotImplemented) }
    fn write_file(&self, _: u32, _: u64, _: u64, _: &[u8]) -> Result<usize, FsError> { Err(FsError::NotImplemented) }
    fn list_dir(&self, _: u32, _: u64) -> Result<Vec<DirEntry>, FsError> { Ok(Vec::new()) }
    fn unlink(&self, _: u32, _: u64, _: &str) -> Result<(), FsError> { Err(FsError::NotImplemented) }
    fn statfs(&self, _: u32) -> Result<StatFs, FsError> { Ok(StatFs { blocks: 0, free_blocks: 0, available_blocks: 0, files: 0, free_files: 0, block_size: 4096, name_len: 255 }) }
}

/// Sysfs - system filesystem
pub struct SysFs;
impl SysFs { pub fn new() -> Self { Self } }
impl Filesystem for SysFs {
    fn name(&self) -> &'static str { "sysfs" }
    fn mount(&self, _: &str, _: &str) -> Result<u32, FsError> { Ok(0) }
    fn unmount(&self, _: u32) -> Result<(), FsError> { Ok(()) }
    fn create_inode(&self, _: u32, _: u64, _: &str, _: FileType, _: Permissions) -> Result<u64, FsError> { Err(FsError::NotImplemented) }
    fn lookup(&self, _: u32, _: u64, _: &str) -> Result<u64, FsError> { Err(FsError::NotFound) }
    fn read_inode(&self, _: u32, _: u64) -> Result<Inode, FsError> { Err(FsError::NotFound) }
    fn write_inode(&self, _: u32, _: &Inode) -> Result<(), FsError> { Ok(()) }
    fn read_file(&self, _: u32, _: u64, _: u64, _: &mut [u8]) -> Result<usize, FsError> { Err(FsError::NotImplemented) }
    fn write_file(&self, _: u32, _: u64, _: u64, _: &[u8]) -> Result<usize, FsError> { Err(FsError::NotImplemented) }
    fn list_dir(&self, _: u32, _: u64) -> Result<Vec<DirEntry>, FsError> { Ok(Vec::new()) }
    fn unlink(&self, _: u32, _: u64, _: &str) -> Result<(), FsError> { Err(FsError::NotImplemented) }
    fn statfs(&self, _: u32) -> Result<StatFs, FsError> { Ok(StatFs { blocks: 0, free_blocks: 0, available_blocks: 0, files: 0, free_files: 0, block_size: 4096, name_len: 255 }) }
}