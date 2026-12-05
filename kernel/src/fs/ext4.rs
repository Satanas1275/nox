//! Read-only ext4 driver for the microSD root filesystem.
//!
//! Supports MBR Linux partitions, 1/2/4 KiB blocks, 32/64-byte group
//! descriptors, extent trees and legacy direct/indirect block maps. Journal
//! replay, checksums and writes are intentionally outside this early loader.

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;
#[cfg(not(test))]
use spin::Mutex;

#[cfg(not(test))]
use crate::arch::aarch64::drivers::sdhci;
use super::superblock::Superblock;
#[cfg(not(test))]
use super::superblock::SuperblockError;

const SECTOR_SIZE: u64 = 512;
const INODE_EXTENTS: u32 = 0x0008_0000;
const ROOT_INODE: u32 = 2;
const MAX_FILE_SIZE: usize = 16 * 1024 * 1024;

fn le16(data: &[u8], offset: usize) -> Result<u16, Ext4Error> {
    let end = offset.checked_add(2).ok_or(Ext4Error::Corrupt)?;
    let bytes = data.get(offset..end).ok_or(Ext4Error::Corrupt)?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn le32(data: &[u8], offset: usize) -> Result<u32, Ext4Error> {
    let end = offset.checked_add(4).ok_or(Ext4Error::Corrupt)?;
    let bytes = data.get(offset..end).ok_or(Ext4Error::Corrupt)?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

struct Inode {
    mode: u16,
    size: u64,
    flags: u32,
    block: [u8; 60],
}

impl Inode {
    fn is_directory(&self) -> bool {
        self.mode & 0xf000 == 0x4000
    }

    fn is_regular(&self) -> bool {
        self.mode & 0xf000 == 0x8000
    }
}

type SectorReader = fn(u64, &mut [u8; 512]) -> Result<(), Ext4Error>;

pub struct Ext4Fs {
    superblock: Superblock,
    partition_lba: u64,
    block_size: u32,
    sector_reader: SectorReader,
}

impl Ext4Fs {
    #[cfg(not(test))]
    pub fn mount() -> Result<Self, Ext4Error> {
        let partition_lba = find_linux_partition()?;
        let mut sector = [0u8; 512];
        read_sector(partition_lba + 2, &mut sector)?; // Superblock at byte 1024.
        let superblock = Superblock::parse(&sector).map_err(|error| match error {
            SuperblockError::InvalidMagic => Ext4Error::InvalidMagic,
            SuperblockError::Unsupported => Ext4Error::Unsupported,
            SuperblockError::Corrupt => Ext4Error::Corrupt,
        })?;
        let block_size = superblock.block_size;

        Ok(Self {
            superblock,
            partition_lba,
            block_size,
            sector_reader: read_sector,
        })
    }

    pub fn block_size(&self) -> u32 {
        self.block_size
    }

    pub fn read_file(&self, path: &str) -> Result<Vec<u8>, Ext4Error> {
        let mut inode = self.read_inode(ROOT_INODE)?;
        for component in path.split('/').filter(|part| !part.is_empty()) {
            if !inode.is_directory() {
                return Err(Ext4Error::NotDirectory);
            }
            let next = self.find_dir_entry(&inode, component)?;
            inode = self.read_inode(next)?;
        }
        if !inode.is_regular() {
            return Err(Ext4Error::NotFile);
        }
        self.read_inode_data(&inode)
    }

    fn read_inode(&self, number: u32) -> Result<Inode, Ext4Error> {
        if number == 0 || number > self.superblock.inodes_count {
            return Err(Ext4Error::InvalidInode);
        }
        let group = (number - 1) / self.superblock.inodes_per_group;
        let index = (number - 1) % self.superblock.inodes_per_group;
        let inode_table = self.inode_table_block(group)?;
        let inode_offset = index as u64 * self.superblock.inode_size as u64;
        let block_number = inode_table + inode_offset / self.block_size as u64;
        let offset = (inode_offset % self.block_size as u64) as usize;
        let block = self.read_block_vec(block_number)?;
        let raw = block
            .get(offset..offset + self.superblock.inode_size as usize)
            .ok_or(Ext4Error::Corrupt)?;

        let mut map = [0u8; 60];
        map.copy_from_slice(raw.get(40..100).ok_or(Ext4Error::Corrupt)?);
        let size = le32(raw, 4)? as u64 | ((le32(raw, 108)? as u64) << 32);
        Ok(Inode {
            mode: le16(raw, 0)?,
            size,
            flags: le32(raw, 32)?,
            block: map,
        })
    }

    fn inode_table_block(&self, group: u32) -> Result<u64, Ext4Error> {
        let descriptor_size = self.superblock.descriptor_size as u64;
        let offset = group as u64 * descriptor_size;
        let descriptor_block = if self.block_size == 1024 { 2 } else { 1 };
        let block_number = descriptor_block + offset / self.block_size as u64;
        let block = self.read_block_vec(block_number)?;
        let offset = (offset % self.block_size as u64) as usize;
        let low = le32(&block, offset + 8)? as u64;
        let high = if self.superblock.descriptor_size == 64 {
            le32(&block, offset + 40)? as u64
        } else {
            0
        };
        let table = low | (high << 32);
        if table == 0 {
            Err(Ext4Error::Corrupt)
        } else {
            Ok(table)
        }
    }

    fn find_dir_entry(&self, inode: &Inode, name: &str) -> Result<u32, Ext4Error> {
        let data = self.read_inode_data(inode)?;
        if data.is_empty() || data.len() % self.block_size as usize != 0 {
            return Err(Ext4Error::Corrupt);
        }
        for directory_block in data.chunks_exact(self.block_size as usize) {
            let mut offset = 0usize;
            while offset < directory_block.len() {
                if directory_block.len() - offset < 8 {
                    return Err(Ext4Error::Corrupt);
                }
                let entry_inode = le32(directory_block, offset)?;
                let record_length = le16(directory_block, offset + 4)? as usize;
                let name_length = directory_block[offset + 6] as usize;
                if record_length < 8
                    || record_length % 4 != 0
                    || record_length > directory_block.len() - offset
                    || name_length > record_length - 8
                {
                    return Err(Ext4Error::Corrupt);
                }
                if entry_inode != 0 {
                    let entry_name = &directory_block[offset + 8..offset + 8 + name_length];
                    if entry_name == name.as_bytes() {
                        return Ok(entry_inode);
                    }
                }
                offset += record_length;
            }
        }
        Err(Ext4Error::NotFound)
    }

    fn read_inode_data(&self, inode: &Inode) -> Result<Vec<u8>, Ext4Error> {
        let size = usize::try_from(inode.size).map_err(|_| Ext4Error::FileTooLarge)?;
        if size > MAX_FILE_SIZE {
            return Err(Ext4Error::FileTooLarge);
        }
        if size == 0 {
            return Ok(Vec::new());
        }

        let block_size = self.block_size as usize;
        let block_count = size.div_ceil(block_size);
        let mut data = Vec::with_capacity(block_count * block_size);
        for logical in 0..block_count {
            let physical = self.map_block(inode, logical as u32)?;
            if physical == 0 {
                data.resize(data.len() + block_size, 0);
            } else {
                let block = self.read_block_vec(physical)?;
                data.extend_from_slice(&block);
            }
        }
        data.truncate(size);
        Ok(data)
    }

    fn map_block(&self, inode: &Inode, logical: u32) -> Result<u64, Ext4Error> {
        if inode.flags & INODE_EXTENTS != 0 {
            self.map_extent(&inode.block, logical, 0)
        } else {
            self.map_legacy(inode, logical)
        }
    }

    fn map_extent(&self, node: &[u8], logical: u32, depth: u8) -> Result<u64, Ext4Error> {
        if depth > 5 {
            return Err(Ext4Error::Corrupt);
        }
        match super::extent::lookup(node, logical).map_err(|_| Ext4Error::Corrupt)? {
            super::extent::Lookup::Block(block) => Ok(block),
            super::extent::Lookup::Hole => Ok(0),
            super::extent::Lookup::Index(child) => {
                let child_node = self.read_block_vec(child)?;
                self.map_extent(&child_node, logical, depth + 1)
            }
        }
    }

    fn map_legacy(&self, inode: &Inode, mut logical: u32) -> Result<u64, Ext4Error> {
        if logical < 12 {
            return Ok(le32(&inode.block, logical as usize * 4)? as u64);
        }
        logical -= 12;
        let per_block = self.block_size / 4;
        if logical < per_block {
            let table = le32(&inode.block, 12 * 4)? as u64;
            return self.map_indirect(table, 1, logical);
        }
        logical -= per_block;
        let double_count = per_block.saturating_mul(per_block);
        if logical < double_count {
            let table = le32(&inode.block, 13 * 4)? as u64;
            return self.map_indirect(table, 2, logical);
        }
        logical -= double_count;
        let table = le32(&inode.block, 14 * 4)? as u64;
        self.map_indirect(table, 3, logical)
    }

    fn map_indirect(&self, table: u64, level: u8, logical: u32) -> Result<u64, Ext4Error> {
        if table == 0 {
            return Ok(0);
        }
        if level == 0 {
            return Ok(table);
        }
        let block = self.read_block_vec(table)?;
        let per_block = self.block_size / 4;
        let mut divisor = 1u32;
        for _ in 1..level {
            divisor = divisor.saturating_mul(per_block);
        }
        let index = logical / divisor;
        if index >= per_block {
            return Err(Ext4Error::FileTooLarge);
        }
        let next = le32(&block, index as usize * 4)? as u64;
        self.map_indirect(next, level - 1, logical % divisor)
    }

    fn read_block_vec(&self, block_number: u64) -> Result<Vec<u8>, Ext4Error> {
        let mut data = vec![0u8; self.block_size as usize];
        self.read_block(block_number, &mut data)?;
        Ok(data)
    }

    fn read_block(&self, block_number: u64, buffer: &mut [u8]) -> Result<(), Ext4Error> {
        if buffer.len() != self.block_size as usize
            || block_number >= self.superblock.blocks_count
        {
            return Err(Ext4Error::Corrupt);
        }
        let sectors_per_block = self.block_size as u64 / SECTOR_SIZE;
        let relative = block_number
            .checked_mul(sectors_per_block)
            .ok_or(Ext4Error::Corrupt)?;
        let first_sector = self
            .partition_lba
            .checked_add(relative)
            .ok_or(Ext4Error::Corrupt)?;
        for (index, chunk) in buffer.chunks_exact_mut(512).enumerate() {
            let mut sector = [0u8; 512];
            let lba = first_sector
                .checked_add(index as u64)
                .ok_or(Ext4Error::Corrupt)?;
            (self.sector_reader)(lba, &mut sector)?;
            chunk.copy_from_slice(&sector);
        }
        Ok(())
    }
}

#[cfg(not(test))]
fn find_linux_partition() -> Result<u64, Ext4Error> {
    let mut mbr = [0u8; 512];
    read_sector(0, &mut mbr)?;
    if le16(&mbr, 510)? != 0xaa55 {
        return Err(Ext4Error::NoPartition);
    }
    for entry in 0..4 {
        let offset = 446 + entry * 16;
        let partition_type = mbr[offset + 4];
        let start = le32(&mbr, offset + 8)? as u64;
        let sectors = le32(&mbr, offset + 12)?;
        if partition_type == 0x83 && start != 0 && sectors != 0 {
            return Ok(start);
        }
    }
    Err(Ext4Error::NoPartition)
}

#[cfg(not(test))]
fn read_sector(lba: u64, buffer: &mut [u8; 512]) -> Result<(), Ext4Error> {
    let lba = u32::try_from(lba).map_err(|_| Ext4Error::IoError)?;
    sdhci::read_block(lba, buffer).map_err(Ext4Error::Io)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ext4Error {
    InvalidMagic,
    NoPartition,
    NotFound,
    NotDirectory,
    NotFile,
    NotMounted,
    InvalidInode,
    FileTooLarge,
    Unsupported,
    Corrupt,
    IoError,
    #[cfg(not(test))]
    Io(sdhci::SdError),
}

#[cfg(not(test))]
static EXT4_FS: Mutex<Option<Ext4Fs>> = Mutex::new(None);

#[cfg(not(test))]
pub fn mount_root() -> Result<(), Ext4Error> {
    let filesystem = Ext4Fs::mount()?;
    *EXT4_FS.lock() = Some(filesystem);
    Ok(())
}

#[cfg(not(test))]
pub fn read_file(path: &str) -> Result<Vec<u8>, Ext4Error> {
    let guard = EXT4_FS.lock();
    guard.as_ref().ok_or(Ext4Error::NotMounted)?.read_file(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Mutex, OnceLock};

    const BLOCK_SIZE: usize = 4096;
    const BLOCK_COUNT: usize = 64;
    static DISK: OnceLock<Mutex<Vec<u8>>> = OnceLock::new();
    static MOCK_TEST_LOCK: Mutex<()> = Mutex::new(());

    fn disk() -> &'static Mutex<Vec<u8>> {
        DISK.get_or_init(|| Mutex::new(std::vec![0u8; BLOCK_SIZE * BLOCK_COUNT]))
    }

    fn mock_read_sector(lba: u64, buffer: &mut [u8; 512]) -> Result<(), Ext4Error> {
        let disk = disk().lock().unwrap();
        let offset = usize::try_from(lba)
            .ok()
            .and_then(|value| value.checked_mul(512))
            .ok_or(Ext4Error::IoError)?;
        let end = offset.checked_add(512).ok_or(Ext4Error::IoError)?;
        let source = disk.get(offset..end).ok_or(Ext4Error::IoError)?;
        buffer.copy_from_slice(source);
        Ok(())
    }

    fn put16(data: &mut [u8], offset: usize, value: u16) {
        data[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn put32(data: &mut [u8], offset: usize, value: u32) {
        data[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn write_inode(data: &mut [u8], number: u32, mode: u16, size: u64, extents: &[(u32, u16, u64)]) {
        let offset = 2 * BLOCK_SIZE + (number as usize - 1) * 256;
        put16(data, offset, mode);
        put32(data, offset + 4, size as u32);
        put32(data, offset + 32, INODE_EXTENTS);
        put32(data, offset + 108, (size >> 32) as u32);
        let node = offset + 40;
        put16(data, node, 0xf30a);
        put16(data, node + 2, extents.len() as u16);
        put16(data, node + 4, 4);
        put16(data, node + 6, 0);
        for (index, &(first, length, physical)) in extents.iter().enumerate() {
            let entry = node + 12 + index * 12;
            put32(data, entry, first);
            put16(data, entry + 4, length);
            put16(data, entry + 6, (physical >> 32) as u16);
            put32(data, entry + 8, physical as u32);
        }
    }

    fn write_extent_node(data: &mut [u8], block: usize, extents: &[(u32, u16, u64)]) {
        let node = block * BLOCK_SIZE;
        put16(data, node, 0xf30a);
        put16(data, node + 2, extents.len() as u16);
        put16(data, node + 4, ((BLOCK_SIZE - 12) / 12) as u16);
        put16(data, node + 6, 0);
        for (index, &(first, length, physical)) in extents.iter().enumerate() {
            let entry = node + 12 + index * 12;
            put32(data, entry, first);
            put16(data, entry + 4, length);
            put16(data, entry + 6, (physical >> 32) as u16);
            put32(data, entry + 8, physical as u32);
        }
    }

    fn write_directory(data: &mut [u8], block: usize, entries: &[(u32, &[u8])]) {
        let base = block * BLOCK_SIZE;
        let mut offset = 0usize;
        for (index, &(inode, name)) in entries.iter().enumerate() {
            let record = if index + 1 == entries.len() {
                BLOCK_SIZE - offset
            } else {
                (8 + name.len() + 3) & !3
            };
            put32(data, base + offset, inode);
            put16(data, base + offset + 4, record as u16);
            data[base + offset + 6] = name.len() as u8;
            data[base + offset + 7] = if name == b"." || name == b".." { 2 } else { 1 };
            data[base + offset + 8..base + offset + 8 + name.len()].copy_from_slice(name);
            offset += record;
        }
        assert_eq!(offset, BLOCK_SIZE);
    }

    #[test]
    fn reads_a_sparse_file_through_directories_inodes_and_extents() {
        let _test_guard = MOCK_TEST_LOCK.lock().unwrap();
        {
            let mut data = disk().lock().unwrap();
            data.fill(0);
            // Group zero's descriptor lives in block one; its inode table is
            // block two. This mirrors the 4 KiB layout used on the microSD.
            put32(&mut data, BLOCK_SIZE + 8, 2);
            put32(&mut data, BLOCK_SIZE + 40, 0);
            write_inode(&mut data, 2, 0x41ed, BLOCK_SIZE as u64, &[(0, 1, 5)]);
            write_inode(&mut data, 3, 0x41ed, BLOCK_SIZE as u64, &[(0, 1, 6)]);
            write_inode(
                &mut data,
                4,
                0x81a4,
                (4 * BLOCK_SIZE - 100) as u64,
                &[(0, 1, 10), (2, 2, 12)],
            );
            write_directory(
                &mut data,
                5,
                &[(2, b"."), (2, b".."), (3, b"sbin"), (17, b"bad")],
            );
            write_directory(&mut data, 6, &[(3, b"."), (2, b".."), (4, b"init")]);
            data[10 * BLOCK_SIZE..10 * BLOCK_SIZE + 6].copy_from_slice(b"HEADER");
            data[12 * BLOCK_SIZE..12 * BLOCK_SIZE + 4].copy_from_slice(b"CODE");
            data[13 * BLOCK_SIZE..13 * BLOCK_SIZE + 4].copy_from_slice(b"TAIL");
        }

        let filesystem = Ext4Fs {
            superblock: Superblock {
                blocks_count: BLOCK_COUNT as u64,
                inodes_count: 16,
                blocks_per_group: BLOCK_COUNT as u32,
                inodes_per_group: 16,
                inode_size: 256,
                descriptor_size: 64,
                block_size: BLOCK_SIZE as u32,
            },
            partition_lba: 0,
            block_size: BLOCK_SIZE as u32,
            sector_reader: mock_read_sector,
        };
        let file = filesystem.read_file("/sbin/init").unwrap();
        assert_eq!(file.len(), 4 * BLOCK_SIZE - 100);
        assert_eq!(&file[..6], b"HEADER");
        assert!(file[6..2 * BLOCK_SIZE].iter().all(|byte| *byte == 0));
        assert_eq!(&file[2 * BLOCK_SIZE..2 * BLOCK_SIZE + 4], b"CODE");
        assert_eq!(&file[3 * BLOCK_SIZE..3 * BLOCK_SIZE + 4], b"TAIL");
        assert_eq!(filesystem.read_file("/sbin/missing"), Err(Ext4Error::NotFound));
        assert_eq!(filesystem.read_file("/sbin"), Err(Ext4Error::NotFile));
        assert_eq!(filesystem.read_file("/sbin/init/extra"), Err(Ext4Error::NotDirectory));
        assert_eq!(filesystem.read_file("/bad"), Err(Ext4Error::InvalidInode));
    }

    fn mock_filesystem() -> Ext4Fs {
        Ext4Fs {
            superblock: Superblock {
                blocks_count: BLOCK_COUNT as u64,
                inodes_count: 16,
                blocks_per_group: BLOCK_COUNT as u32,
                inodes_per_group: 16,
                inode_size: 256,
                descriptor_size: 64,
                block_size: BLOCK_SIZE as u32,
            },
            partition_lba: 0,
            block_size: BLOCK_SIZE as u32,
            sector_reader: mock_read_sector,
        }
    }

    #[test]
    fn reads_a_sparse_file_through_an_indexed_extent_tree() {
        let _test_guard = MOCK_TEST_LOCK.lock().unwrap();
        {
            let mut data = disk().lock().unwrap();
            data.fill(0);
            put32(&mut data, BLOCK_SIZE + 8, 2);
            write_inode(&mut data, 2, 0x41ed, BLOCK_SIZE as u64, &[(0, 1, 5)]);
            write_inode(&mut data, 3, 0x41ed, BLOCK_SIZE as u64, &[(0, 1, 6)]);
            write_inode(&mut data, 4, 0x81a4, (14 * BLOCK_SIZE - 17) as u64, &[]);

            // The inode root indexes two leaves. Each leaf has separated extents,
            // exercising child selection and holes at several logical offsets.
            let root = 2 * BLOCK_SIZE + 3 * 256 + 40;
            put16(&mut data, root + 2, 2);
            put16(&mut data, root + 6, 1);
            put32(&mut data, root + 12, 0);
            put32(&mut data, root + 16, 20);
            put32(&mut data, root + 24, 8);
            put32(&mut data, root + 28, 21);
            write_extent_node(&mut data, 20, &[(0, 2, 30), (4, 2, 40)]);
            write_extent_node(&mut data, 21, &[(8, 2, 50), (12, 1, 60)]);

            write_directory(&mut data, 5, &[(2, b"."), (2, b".."), (3, b"sbin")]);
            write_directory(&mut data, 6, &[(3, b"."), (2, b".."), (4, b"init")]);
            for (block, marker) in [
                (30, b"FIRST0" as &[u8]),
                (31, b"FIRST1"),
                (40, b"MIDDLE4"),
                (50, b"SECOND8"),
                (60, b"LAST12"),
            ] {
                data[block * BLOCK_SIZE..block * BLOCK_SIZE + marker.len()]
                    .copy_from_slice(marker);
            }
        }

        let filesystem = mock_filesystem();
        let file = filesystem.read_file("/sbin/init").unwrap();
        assert_eq!(file.len(), 14 * BLOCK_SIZE - 17);
        for (logical, marker) in [
            (0, b"FIRST0" as &[u8]),
            (1, b"FIRST1"),
            (4, b"MIDDLE4"),
            (8, b"SECOND8"),
            (12, b"LAST12"),
        ] {
            let offset = logical * BLOCK_SIZE;
            assert_eq!(&file[offset..offset + marker.len()], marker);
        }
        for logical in [2, 3, 6, 7, 10, 11] {
            let offset = logical * BLOCK_SIZE;
            assert!(file[offset..offset + BLOCK_SIZE]
                .iter()
                .all(|byte| *byte == 0));
        }
        assert_eq!(file[13 * BLOCK_SIZE..13 * BLOCK_SIZE + 6], [0; 6]);
    }

    #[test]
    fn rejects_truncated_directory_records_and_non_block_sized_directories() {
        let _test_guard = MOCK_TEST_LOCK.lock().unwrap();
        {
            let mut data = disk().lock().unwrap();
            data.fill(0);
            put32(&mut data, BLOCK_SIZE + 8, 2);
            write_inode(&mut data, 2, 0x41ed, BLOCK_SIZE as u64, &[(0, 1, 5)]);
            write_inode(&mut data, 3, 0x41ed, BLOCK_SIZE as u64, &[(0, 1, 6)]);
            write_directory(&mut data, 5, &[(2, b"."), (2, b".."), (3, b"sbin")]);
            write_directory(&mut data, 6, &[(3, b"."), (2, b"..")]);
            // Leave a four-byte tail that cannot hold a directory entry header.
            put16(&mut data, 6 * BLOCK_SIZE + 12 + 4, (BLOCK_SIZE - 16) as u16);
        }
        let filesystem = mock_filesystem();
        assert_eq!(filesystem.read_file("/sbin/init"), Err(Ext4Error::Corrupt));

        {
            let mut data = disk().lock().unwrap();
            write_inode(&mut data, 3, 0x41ed, (BLOCK_SIZE - 4) as u64, &[(0, 1, 6)]);
        }
        assert_eq!(filesystem.read_file("/sbin/init"), Err(Ext4Error::Corrupt));
    }

    #[cfg(target_os = "linux")]
    static CARD: OnceLock<std::fs::File> = OnceLock::new();

    #[cfg(target_os = "linux")]
    fn card_read_sector(lba: u64, buffer: &mut [u8; 512]) -> Result<(), Ext4Error> {
        use std::os::unix::fs::FileExt;

        let card = CARD.get_or_init(|| {
            let path = std::env::var("NOX_TEST_EXT4_DEVICE")
                .expect("NOX_TEST_EXT4_DEVICE must name a read-only ext4 block device");
            std::fs::File::open(path).expect("open the test block device read-only")
        });
        let offset = lba.checked_mul(512).ok_or(Ext4Error::IoError)?;
        card.read_exact_at(buffer, offset).map_err(|_| Ext4Error::IoError)
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires an explicit read-only block device and expected init path"]
    fn reads_and_verifies_init_from_a_real_ext4_partition() {
        let mut sector = [0u8; 512];
        card_read_sector(2, &mut sector).unwrap();
        let superblock = Superblock::parse(&sector).unwrap();
        let filesystem = Ext4Fs {
            superblock,
            partition_lba: 0,
            block_size: superblock.block_size,
            sector_reader: card_read_sector,
        };
        let actual = filesystem.read_file("/sbin/init").unwrap();
        let expected_path = std::env::var("NOX_EXPECT_INIT")
            .expect("NOX_EXPECT_INIT must name the expected init binary");
        let expected = std::fs::read(expected_path).unwrap();
        let first_mismatch = actual
            .iter()
            .zip(&expected)
            .position(|(actual, expected)| actual != expected);
        assert!(
            actual == expected,
            "init mismatch: device={} bytes, expected={} bytes, first differing offset={first_mismatch:?}",
            actual.len(),
            expected.len(),
        );
        println!("Verified {} bytes from the real /sbin/init", actual.len());
    }
}
