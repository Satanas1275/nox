//! ELF Binary Loader
//! Load and execute userspace programs from ELF binaries

extern crate alloc;

#[cfg(not(test))]
use crate::heap;
use alloc::vec::Vec;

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
#[derive(Debug)]
pub struct ElfBinary {
    pub entry_point: u64,
    pub segments: Vec<ElfSegment>,
}

/// ELF Segment loaded in memory
#[derive(Debug)]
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
        let header = unsafe { core::ptr::read_unaligned(data.as_ptr() as *const Elf64Header) };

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
        if header.e_type != ElfType::Exec as u16
            || header.e_ident[6] != 1
            || header.e_version != 1
            || header.e_ehsize as usize != core::mem::size_of::<Elf64Header>()
        {
            return Err(ElfError::InvalidHeader);
        }

        // Parse program headers
        let mut segments: Vec<ElfSegment> = Vec::new();
        let phdr_offset = header.e_phoff as usize;
        let phdr_size = header.e_phentsize as usize;
        let phdr_count = header.e_phnum as usize;
        if phdr_count != 0 && phdr_size != core::mem::size_of::<Elf64Phdr>() {
            return Err(ElfError::InvalidPhdr);
        }

        for i in 0..phdr_count {
            let relative = i.checked_mul(phdr_size).ok_or(ElfError::InvalidPhdr)?;
            let offset = phdr_offset
                .checked_add(relative)
                .ok_or(ElfError::InvalidPhdr)?;
            let end = offset.checked_add(phdr_size).ok_or(ElfError::InvalidPhdr)?;
            if end > data.len() {
                return Err(ElfError::InvalidPhdr);
            }

            let phdr =
                unsafe { core::ptr::read_unaligned(data[offset..].as_ptr() as *const Elf64Phdr) };

            // Only load PT_LOAD segments. All integer arithmetic stays checked:
            // a corrupt SD file must never wrap an offset or copy past an
            // allocation sized by p_memsz.
            if phdr.p_type == PhdrType::Load as u32 {
                // Empty PT_LOAD entries have no mapping, address or alignment
                // semantics. Some linkers emit one for an empty data PHDR.
                if phdr.p_memsz == 0 {
                    if phdr.p_filesz != 0 {
                        return Err(ElfError::InvalidSegment);
                    }
                    continue;
                }
                // User code never needs a writable and executable mapping.
                // p_align is either unspecified (0/1) or a power of two, and
                // file/memory offsets must be congruent modulo that alignment.
                let invalid_alignment = phdr.p_align > 1
                    && (!phdr.p_align.is_power_of_two()
                        || phdr.p_vaddr & (phdr.p_align - 1) != phdr.p_offset & (phdr.p_align - 1));
                if phdr.p_flags & 0x3 == 0x3
                    || phdr.p_filesz > phdr.p_memsz
                    || phdr.p_vaddr.checked_add(phdr.p_memsz).is_none()
                    || invalid_alignment
                {
                    return Err(ElfError::InvalidSegment);
                }
                if phdr.p_memsz != 0 {
                    let first_page = phdr.p_vaddr & !4095;
                    let last_page = (phdr.p_vaddr + phdr.p_memsz - 1) & !4095;
                    for other in &segments {
                        if other.memsz == 0 {
                            continue;
                        }
                        let other_first = other.vaddr & !4095;
                        let other_last = (other.vaddr + other.memsz - 1) & !4095;
                        // A 4 KiB mapping has one permission set. Even disjoint
                        // byte ranges cannot safely share it across ELF segments.
                        if first_page <= other_last && other_first <= last_page {
                            return Err(ElfError::OverlappingSegments);
                        }
                    }
                }
                let file_end = phdr
                    .p_offset
                    .checked_add(phdr.p_filesz)
                    .ok_or(ElfError::InvalidSegment)?;
                if file_end > data.len() as u64 {
                    return Err(ElfError::InvalidSegment);
                }
                let file_offset = phdr.p_offset as usize;
                let segment_data = data[file_offset..file_end as usize].to_vec();

                segments.push(ElfSegment {
                    vaddr: phdr.p_vaddr,
                    memsz: phdr.p_memsz,
                    flags: phdr.p_flags,
                    data: segment_data,
                });
            }
        }

        let has_entry = segments.iter().any(|segment| {
            segment.flags & 1 != 0
                && header.e_entry >= segment.vaddr
                && header.e_entry < segment.vaddr + segment.memsz
        });
        if !has_entry {
            return Err(ElfError::NoEntryPoint);
        }

        Ok(ElfBinary {
            entry_point: header.e_entry,
            segments,
        })
    }

    /// Load ELF binary into memory
    #[cfg(not(test))]
    pub fn load(&self) -> Result<LoadedElf, ElfError> {
        let mut loaded_segments = Vec::new();

        for segment in &self.segments {
            if segment.data.len() as u64 > segment.memsz {
                return Err(ElfError::InvalidSegment);
            }
            // Early identity-mapped loading. A later process loader will map
            // these physical pages at segment.vaddr in an EL0 address space.
            let page_offset = segment.vaddr & 4095;
            let mapped_size = page_offset
                .checked_add(segment.memsz)
                .ok_or(ElfError::InvalidSegment)?;
            let pages = mapped_size
                .checked_add(4095)
                .ok_or(ElfError::InvalidSegment)?
                / 4096;
            if pages == 0 {
                continue;
            }
            let order = pages
                .checked_next_power_of_two()
                .ok_or(ElfError::OutOfMemory)?
                .ilog2() as usize;
            let base = heap::alloc_pages(order).ok_or(ElfError::OutOfMemory)?;
            let dest = (base + page_offset) as *mut u8;

            // Copy segment data and zero its BSS tail. alloc_pages already
            // zeroed the complete allocation, including padding pages.
            unsafe {
                core::ptr::copy_nonoverlapping(segment.data.as_ptr(), dest, segment.data.len());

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
#[derive(Debug, PartialEq, Eq)]
pub enum ElfError {
    TooSmall,
    InvalidMagic,
    NotElf64,
    NotLittleEndian,
    WrongArch,
    InvalidHeader,
    InvalidPhdr,
    InvalidSegment,
    OverlappingSegments,
    NoEntryPoint,
    OutOfMemory,
}

/// Parse and physically load an ELF already present in kernel memory.
#[cfg(not(test))]
pub fn load_bytes(data: &[u8]) -> Result<LoadedElf, ElfError> {
    ElfBinary::parse(data)?.load()
}

/// Load ELF binary from filesystem
#[cfg(not(test))]
pub fn load_elf(path: &str) -> Result<LoadedElf, ElfError> {
    // Read file from filesystem
    let data = crate::fs::ext4::read_file(path).map_err(|_| ElfError::InvalidSegment)?;

    // Parse ELF
    let elf = ElfBinary::parse(&data)?;

    // Load into memory
    elf.load()
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn put16(data: &mut [u8], offset: usize, value: u16) {
        data[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn put32(data: &mut [u8], offset: usize, value: u32) {
        data[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn put64(data: &mut [u8], offset: usize, value: u64) {
        data[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }

    fn image() -> Vec<u8> {
        let mut data = vec![0u8; 136];
        data[..4].copy_from_slice(&ELF_MAGIC);
        data[4] = ElfClass::Elf64 as u8;
        data[5] = ElfData::LittleEndian as u8;
        data[6] = 1;
        put16(&mut data, 16, ElfType::Exec as u16);
        put16(&mut data, 18, ElfMachine::AArch64 as u16);
        put32(&mut data, 20, 1);
        put64(&mut data, 24, 0x0040_0000);
        put64(&mut data, 32, 64);
        put16(&mut data, 52, 64);
        put16(&mut data, 54, 56);
        put16(&mut data, 56, 1);
        data
    }

    fn load_segment(data: &mut [u8], file_offset: u64, file_size: u64, memory_size: u64) {
        put32(data, 64, PhdrType::Load as u32);
        put32(data, 68, 5);
        put64(data, 72, file_offset);
        put64(data, 80, 0x0040_0000);
        put64(data, 96, file_size);
        put64(data, 104, memory_size);
        put64(data, 112, 1);
    }

    #[test]
    fn parses_a_bounded_aarch64_load_segment() {
        let mut data = image();
        load_segment(&mut data, 120, 4, 8);
        data[120..124].copy_from_slice(&[1, 2, 3, 4]);
        let elf = ElfBinary::parse(&data).unwrap();
        assert_eq!(elf.entry_point, 0x0040_0000);
        assert_eq!(elf.segments.len(), 1);
        assert_eq!(elf.segments[0].vaddr, 0x0040_0000);
        assert_eq!(elf.segments[0].memsz, 8);
        assert_eq!(elf.segments[0].flags, 5);
        assert_eq!(elf.segments[0].data, [1, 2, 3, 4]);
    }

    #[test]
    fn rejects_non_executable_or_inconsistent_elf_headers() {
        for (offset, value) in [(16, ElfType::Rel as u16), (52, 63)] {
            let mut data = image();
            put16(&mut data, offset, value);
            assert_eq!(
                ElfBinary::parse(&data).unwrap_err(),
                ElfError::InvalidHeader
            );
        }
        for (offset, value) in [(6, 0), (6, 2)] {
            let mut data = image();
            data[offset] = value;
            assert_eq!(
                ElfBinary::parse(&data).unwrap_err(),
                ElfError::InvalidHeader
            );
        }
        let mut data = image();
        put32(&mut data, 20, 0);
        assert_eq!(
            ElfBinary::parse(&data).unwrap_err(),
            ElfError::InvalidHeader
        );
    }

    #[test]
    fn rejects_writable_and_executable_load_segments() {
        let mut data = image();
        load_segment(&mut data, 120, 4, 8);
        put32(&mut data, 68, 7);
        assert_eq!(
            ElfBinary::parse(&data).unwrap_err(),
            ElfError::InvalidSegment
        );
    }

    #[test]
    fn rejects_file_data_larger_than_the_memory_segment() {
        let mut data = image();
        load_segment(&mut data, 120, 9, 8);
        assert_eq!(
            ElfBinary::parse(&data).unwrap_err(),
            ElfError::InvalidSegment
        );
    }

    #[test]
    fn rejects_program_header_offset_overflow() {
        let mut data = image();
        put64(&mut data, 32, u64::MAX - 8);
        assert_eq!(ElfBinary::parse(&data).unwrap_err(), ElfError::InvalidPhdr);
    }

    #[test]
    fn rejects_segment_file_range_overflow() {
        let mut data = image();
        load_segment(&mut data, u64::MAX - 3, 8, 8);
        assert_eq!(
            ElfBinary::parse(&data).unwrap_err(),
            ElfError::InvalidSegment
        );
    }

    #[test]
    fn rejects_an_undersized_program_header_entry() {
        let mut data = image();
        put16(&mut data, 54, 55);
        assert_eq!(ElfBinary::parse(&data).unwrap_err(), ElfError::InvalidPhdr);
    }

    #[test]
    fn rejects_a_truncated_program_header_table() {
        let mut data = image();
        data.truncate(100);
        assert_eq!(ElfBinary::parse(&data).unwrap_err(), ElfError::InvalidPhdr);
    }

    #[test]
    fn rejects_virtual_address_overflow() {
        let mut data = image();
        load_segment(&mut data, 120, 4, 8);
        put64(&mut data, 80, u64::MAX - 3);
        assert_eq!(
            ElfBinary::parse(&data).unwrap_err(),
            ElfError::InvalidSegment
        );
    }

    #[test]
    fn rejects_a_segment_beyond_the_file() {
        let mut data = image();
        load_segment(&mut data, 132, 8, 8);
        assert_eq!(
            ElfBinary::parse(&data).unwrap_err(),
            ElfError::InvalidSegment
        );
    }

    #[test]
    fn validates_load_segment_alignment_and_file_memory_congruence() {
        let mut data = image();
        load_segment(&mut data, 120, 4, 8);
        put64(&mut data, 112, 4096);
        assert_eq!(
            ElfBinary::parse(&data).unwrap_err(),
            ElfError::InvalidSegment
        );

        let mut data = image();
        load_segment(&mut data, 120, 4, 8);
        put64(&mut data, 112, 3);
        assert_eq!(
            ElfBinary::parse(&data).unwrap_err(),
            ElfError::InvalidSegment
        );

        let mut data = vec![0u8; 8192];
        data[..136].copy_from_slice(&image());
        load_segment(&mut data, 4096, 4, 8);
        put64(&mut data, 112, 4096);
        assert!(ElfBinary::parse(&data).is_ok());
    }

    #[test]
    fn ignores_an_empty_data_load_segment() {
        let mut data = vec![0u8; 256];
        data[..136].copy_from_slice(&image());
        put16(&mut data, 56, 2);
        load_segment(&mut data, 192, 4, 4);

        let second = 120;
        put32(&mut data, second, PhdrType::Load as u32);
        put32(&mut data, second + 4, 6);
        put64(&mut data, second + 8, 0xe8);
        put64(&mut data, second + 16, 0);
        put64(&mut data, second + 32, 0);
        put64(&mut data, second + 40, 0);
        put64(&mut data, second + 48, 0x10000);

        let elf = ElfBinary::parse(&data).unwrap();
        assert_eq!(elf.segments.len(), 1);
        assert_eq!(elf.entry_point, 0x0040_0000);
    }

    #[test]
    fn rejects_two_load_segments_sharing_a_permissions_page() {
        let mut data = vec![0u8; 256];
        data[..136].copy_from_slice(&image());
        put16(&mut data, 56, 2);
        load_segment(&mut data, 192, 4, 4);

        let second = 120;
        put32(&mut data, second, PhdrType::Load as u32);
        put32(&mut data, second + 4, 6);
        put64(&mut data, second + 8, 196);
        put64(&mut data, second + 16, 0x0040_0800);
        put64(&mut data, second + 32, 4);
        put64(&mut data, second + 40, 4);
        put64(&mut data, second + 48, 1);
        assert_eq!(
            ElfBinary::parse(&data).unwrap_err(),
            ElfError::OverlappingSegments
        );
    }

    #[test]
    fn accepts_segments_on_distinct_pages() {
        let mut data = vec![0u8; 256];
        data[..136].copy_from_slice(&image());
        put16(&mut data, 56, 2);
        load_segment(&mut data, 192, 4, 4);

        let second = 120;
        put32(&mut data, second, PhdrType::Load as u32);
        put32(&mut data, second + 4, 6);
        put64(&mut data, second + 8, 196);
        put64(&mut data, second + 16, 0x0040_1000);
        put64(&mut data, second + 32, 4);
        put64(&mut data, second + 40, 4);
        put64(&mut data, second + 48, 1);
        assert!(ElfBinary::parse(&data).is_ok());
    }

    #[test]
    fn rejects_an_entry_outside_executable_memory() {
        let mut data = image();
        load_segment(&mut data, 120, 4, 8);
        put64(&mut data, 24, 0x0040_1000);
        assert_eq!(ElfBinary::parse(&data).unwrap_err(), ElfError::NoEntryPoint);

        let mut data = image();
        load_segment(&mut data, 120, 4, 8);
        put32(&mut data, 68, 6);
        assert_eq!(ElfBinary::parse(&data).unwrap_err(), ElfError::NoEntryPoint);

        let mut data = image();
        put16(&mut data, 56, 0);
        assert_eq!(ElfBinary::parse(&data).unwrap_err(), ElfError::NoEntryPoint);
    }
}
