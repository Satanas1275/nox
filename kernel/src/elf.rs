//! ELF Binary Loader
//! Load and execute userspace programs from ELF binaries

use alloc::vec::Vec;
use crate::heap;

/// ELF Magic
const ELF_MAGIC: [u8; 4] = [0x7F, b'E', b'L', b'F'];

/// ELF Class
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(u8)]
pub enum ElfClass {
    Elf32 = 1,
    Elf64 = 2,
}

/// ELF Data Encoding
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(u8)]
pub enum ElfData {
    LittleEndian = 1,
    BigEndian = 2,
}

/// ELF Type
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(u16)]
pub enum ElfType {
    None = 0,
    Rel = 1,
    Exec = 2,
    Dyn = 3,
    Core = 4,
}

/// ELF Machine
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(u16)]
pub enum ElfMachine {
    AArch64 = 183,
}

/// ELF Program Header Type
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(u32)]
pub enum PhdrType {
    Null = 0,
    Load = 1,
    Dynamic = 2,
    Interp = 3,
    Note = 4,
    Shlib = 5,
    Phdr = 6,
    Tls = 7,
}

/// ELF64 Header
#[repr(C)]
#[derive(Debug, Clone)]
pub struct Elf64Header {
    pub e_ident: [u8; 16],
    pub e_type: u16,
    pub e_machine: u16,
    pub e_version: u32,
    pub e_entry: u64,
    pub e_phoff: u64,
    pub e_shoff: u64,
    pub e_flags: u32,
    pub e_ehsize: u16,
    pub e_phentsize: u16,
    pub e_phnum: u16,
    pub e_shentsize: u16,
    pub e_shnum: u16,
    pub e_shstrndx: u16,
}

/// ELF64 Program Header
#[repr(C)]
#[derive(Debug, Clone)]
pub struct Elf64Phdr {
    pub p_type: u32,
    pub p_flags: u32,
    pub p_offset: u64,
    pub p_vaddr: u64,
    pub p_paddr: u64,
    pub p_filesz: u64,
    pub p_memsz: u64,
    pub p_align: u64,
}

/// ELF Binary loaded in memory
pub struct ElfBinary {
    pub entry_point: u64,
    pub segments: Vec<ElfSegment>,
}

/// ELF Segment loaded in memory
pub struct ElfSegment {
    pub vaddr: u64,
    pub memsz: u64,
    pub flags: u32,
    pub data: Vec<u8>,
}

impl ElfBinary {
    /// Parse ELF binary from bytes
    pub fn parse(data: &[u8]) -> Result<Self, ElfError> {
        // Check minimum size
        if data.len() < 64 {
            return Err(ElfError::TooSmall);
        }

        // Check magic
        if &data[0..4] != ELF_MAGIC {
            return Err(ElfError::InvalidMagic);
        }

        // Parse header
        let header = unsafe {
            core::ptr::read_unaligned(data.as_ptr() as *const Elf64Header)
        };

        // Verify ELF64
        if header.e_ident[4] != ElfClass::Elf64 as u8 {
            return Err(ElfError::NotElf64);
        }

        // Verify little endian
        if header.e_ident[5] != ElfData::LittleEndian as u8 {
            return Err(ElfError::NotLittleEndian);
        }

        // Verify AArch64
        if header.e_machine != ElfMachine::AArch64 as u16 {
            return Err(ElfError::WrongArch);
        }

        // Parse program headers
        let mut segments = Vec::new();
        let phdr_offset = header.e_phoff as usize;
        let phdr_size = header.e_phentsize as usize;
        let phdr_count = header.e_phnum as usize;

        for i in 0..phdr_count {
            let offset = phdr_offset + i * phdr_size;
            if offset + phdr_size > data.len() {
                return Err(ElfError::InvalidPhdr);
            }

            let phdr = unsafe {
                core::ptr::read_unaligned(
                    data[offset..].as_ptr() as *const Elf64Phdr
                )
            };

            // Only load PT_LOAD segments
            if phdr.p_type == PhdrType::Load as u32 {
                let file_offset = phdr.p_offset as usize;
                let file_size = phdr.p_filesz as usize;

                if file_offset + file_size > data.len() {
                    return Err(ElfError::InvalidSegment);
                }

                // Copy segment data
                let segment_data = data[file_offset..file_offset + file_size].to_vec();

                segments.push(ElfSegment {
                    vaddr: phdr.p_vaddr,
                    memsz: phdr.p_memsz,
                    flags: phdr.p_flags,
                    data: segment_data,
                });
            }
        }

        Ok(ElfBinary {
            entry_point: header.e_entry,
            segments,
        })
    }

    /// Load ELF binary into memory
    pub fn load(&self) -> Result<LoadedElf, ElfError> {
        let mut loaded_segments = Vec::new();

        for segment in &self.segments {
            // Early identity-mapped loading. A later process loader will map
            // these physical pages at segment.vaddr in an EL0 address space.
            let page_offset = segment.vaddr & 4095;
            let mapped_size = page_offset
                .checked_add(segment.memsz)
                .ok_or(ElfError::InvalidSegment)?;
            let pages = mapped_size.checked_add(4095).ok_or(ElfError::InvalidSegment)? / 4096;
            if pages == 0 {
                continue;
            }
            let order = pages.checked_next_power_of_two()
                .ok_or(ElfError::OutOfMemory)?
                .ilog2() as usize;
            let base = heap::alloc_pages(order).ok_or(ElfError::OutOfMemory)?;
            let dest = (base + page_offset) as *mut u8;

            // Copy segment data and zero its BSS tail. alloc_pages already
            // zeroed the complete allocation, including padding pages.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    segment.data.as_ptr(),
                    dest,
                    segment.data.len()
                );

                // Zero BSS (memsz > filesz)
                if segment.memsz > segment.data.len() as u64 {
                    let bss_start = dest.add(segment.data.len());
                    let bss_size = (segment.memsz - segment.data.len() as u64) as usize;
                    core::ptr::write_bytes(bss_start, 0, bss_size);
                }
            }

            loaded_segments.push(LoadedSegment {
                vaddr: segment.vaddr,
                base,
                memsz: segment.memsz,
                flags: segment.flags,
            });
        }

        Ok(LoadedElf {
            entry_point: self.entry_point,
            segments: loaded_segments,
        })
    }
}

/// Loaded ELF binary in memory
pub struct LoadedElf {
    pub entry_point: u64,
    pub segments: Vec<LoadedSegment>,
}

/// Loaded segment in memory
pub struct LoadedSegment {
    pub vaddr: u64,
    pub base: u64,
    pub memsz: u64,
    pub flags: u32,
}

/// ELF Error types
#[derive(Debug)]
pub enum ElfError {
    TooSmall,
    InvalidMagic,
    NotElf64,
    NotLittleEndian,
    WrongArch,
    InvalidPhdr,
    InvalidSegment,
    OutOfMemory,
}

/// Parse and physically load an ELF already present in kernel memory.
pub fn load_bytes(data: &[u8]) -> Result<LoadedElf, ElfError> {
    ElfBinary::parse(data)?.load()
}

/// Load ELF binary from filesystem
pub fn load_elf(path: &str) -> Result<LoadedElf, ElfError> {
    // Read file from filesystem
    let data = crate::fs::ext4::read_file(path)
        .map_err(|_| ElfError::InvalidSegment)?;

    // Parse ELF
    let elf = ElfBinary::parse(&data)?;

    // Load into memory
    elf.load()
}
