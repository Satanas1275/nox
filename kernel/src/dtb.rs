//! Device Tree Blob (DTB) Parser
//! Parses flattened device tree for hardware configuration

use alloc::vec::Vec;
use alloc::string::String;
use alloc::format;
use core::mem;

/// DTB Header (from Linux include/dtb.h)
// Not packed - we'll read fields manually with read_unaligned
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct FdtHeader {
    pub magic: u32,           // 0xD00DFEED
    pub totalsize: u32,       // Total size of DTB
    pub off_dt_struct: u32,   // Offset to structure block
    pub off_dt_strings: u32,  // Offset to strings block
    pub off_mem_rsvmap: u32,  // Offset to memory reserve map
    pub version: u32,
    pub last_comp_version: u32,
    pub boot_cpuid_phys: u32,
    pub size_dt_strings: u32,
    pub size_dt_struct: u32,
}

impl FdtHeader {
    pub fn from_ptr(ptr: *const u8) -> Option<Self> {
        // Read fields manually with read_unaligned to handle unaligned access
        let magic = unsafe { core::ptr::read_unaligned(ptr as *const u32) };
        if magic.swap_bytes() != 0xD00DFEED {
            return None;
        }

        let totalsize = unsafe { core::ptr::read_unaligned(ptr.add(4) as *const u32) };
        let off_dt_struct = unsafe { core::ptr::read_unaligned(ptr.add(8) as *const u32) };
        let off_dt_strings = unsafe { core::ptr::read_unaligned(ptr.add(12) as *const u32) };
        let off_mem_rsvmap = unsafe { core::ptr::read_unaligned(ptr.add(16) as *const u32) };
        let version = unsafe { core::ptr::read_unaligned(ptr.add(20) as *const u32) };
        let last_comp_version = unsafe { core::ptr::read_unaligned(ptr.add(24) as *const u32) };
        let boot_cpuid_phys = unsafe { core::ptr::read_unaligned(ptr.add(28) as *const u32) };
        let size_dt_strings = unsafe { core::ptr::read_unaligned(ptr.add(32) as *const u32) };
        let size_dt_struct = unsafe { core::ptr::read_unaligned(ptr.add(36) as *const u32) };

        Some(Self {
            magic,
            totalsize,
            off_dt_struct,
            off_dt_strings,
            off_mem_rsvmap,
            version,
            last_comp_version,
            boot_cpuid_phys,
            size_dt_strings,
            size_dt_struct,
        })
    }

    pub fn is_valid(&self) -> bool {
        self.magic.swap_bytes() == 0xD00DFEED
    }
}

/// DTB Structure Block Tokens
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FdtToken {
    BeginNode = 0x00000001,
    EndNode = 0x00000002,
    Prop = 0x00000003,
    Nop = 0x00000004,
    End = 0x00000009,
}

impl FdtToken {
    pub fn from_repr(val: u32) -> Option<Self> {
        match val {
            0x00000001 => Some(FdtToken::BeginNode),
            0x00000002 => Some(FdtToken::EndNode),
            0x00000003 => Some(FdtToken::Prop),
            0x00000004 => Some(FdtToken::Nop),
            0x00000009 => Some(FdtToken::End),
            _ => None,
        }
    }
}

/// DTB Property
#[derive(Debug, Clone)]
pub struct FdtProperty {
    pub name: &'static str,
    pub data: &'static [u8],
}

/// DTB Node
#[derive(Debug, Clone)]
pub struct FdtNode {
    pub name: &'static str,
    pub unit_name: Option<&'static str>,
    pub properties: Vec<FdtProperty>,
    pub children: Vec<FdtNode>,
    pub parent: Option<*const FdtNode>,
    pub phandle: u32,
}

/// DTB Parser
pub struct FdtParser {
    dtb_ptr: *const u8,
    header: FdtHeader,
    struct_ptr: *const u8,
    strings_ptr: *const u8,
    mem_rsvmap_ptr: *const u8,
}

impl FdtParser {
    pub fn new(dtb_ptr: u64) -> Option<Self> {
        let ptr = dtb_ptr as *const u8;
        let header = FdtHeader::from_ptr(ptr)?;

        if !header.is_valid() {
            return None;
        }

        let struct_ptr = unsafe { ptr.add(header.off_dt_struct as usize) };
        let strings_ptr = unsafe { ptr.add(header.off_dt_strings as usize) };
        let mem_rsvmap_ptr = if header.off_mem_rsvmap != 0 {
            unsafe { ptr.add(header.off_mem_rsvmap as usize) }
        } else {
            core::ptr::null()
        };

        Some(Self {
            dtb_ptr: ptr,
            header,
            struct_ptr,
            strings_ptr,
            mem_rsvmap_ptr,
        })
    }

    pub fn parse(&self) -> Option<FdtNode> {
        let mut offset = 0;
        self.parse_node(&mut offset)
    }

    fn parse_node(&self, offset: &mut usize) -> Option<FdtNode> {
        let token = self.read_token(offset)?;

        match token {
            FdtToken::BeginNode => {
                let name = self.read_string(offset)?;

                // Split name@unit
                let (name, unit_name) = if let Some(idx) = name.find('@') {
                    (&name[..idx], Some(&name[idx+1..]))
                } else {
                    (name, None)
                };

                let mut node = FdtNode {
                    name,
                    unit_name,
                    properties: Vec::new(),
                    children: Vec::new(),
                    parent: None,
                    phandle: 0,
                };

                // Parse properties and children
                loop {
                    let token = self.peek_token(*offset)?;
                    match token {
                        FdtToken::Prop => {
                            *offset += 4; // Skip token
                            if let Some(prop) = self.parse_property(offset) {
                                // Check for phandle
                                if prop.name == "phandle" || prop.name == "linux,phandle" {
                                    if prop.data.len() == 4 {
                                        node.phandle = u32::from_be_bytes([
                                            prop.data[0], prop.data[1], prop.data[2], prop.data[3]
                                        ]);
                                    }
                                }
                                node.properties.push(prop);
                            }
                        }
                        FdtToken::BeginNode => {
                            if let Some(child) = self.parse_node(offset) {
                                node.children.push(child);
                            }
                        }
                        FdtToken::EndNode => {
                            *offset += 4;
                            return Some(node);
                        }
                        FdtToken::Nop => {
                            *offset += 4;
                        }
                        _ => return None,
                    }
                }
            }
            _ => None,
        }
    }

    fn parse_property(&self, offset: &mut usize) -> Option<FdtProperty> {
        // Property format: len (4), nameoff (4), data (len), padding
        let len = self.read_u32(offset)?;
        let nameoff = self.read_u32(offset)?;
        let name = self.get_string(nameoff as usize)?;

        let data_start = *offset;
        *offset += len as usize;
        // Align to 4 bytes
        *offset = (*offset + 3) & !3;

        let data = unsafe { core::slice::from_raw_parts(
            self.struct_ptr.add(data_start), len as usize
        ) };

        Some(FdtProperty { name, data })
    }

    fn read_token(&self, offset: &mut usize) -> Option<FdtToken> {
        let val = self.read_u32(offset)?;
        FdtToken::from_repr(val.swap_bytes())
    }

    fn peek_token(&self, offset: usize) -> Option<FdtToken> {
        let val = self.read_u32_at(offset)?;
        FdtToken::from_repr(val.swap_bytes())
    }

    fn read_u32(&self, offset: &mut usize) -> Option<u32> {
        let val = self.read_u32_at(*offset)?;
        *offset += 4;
        Some(val)
    }

    fn read_u32_at(&self, offset: usize) -> Option<u32> {
        if offset + 4 > self.header.size_dt_struct as usize {
            return None;
        }
        unsafe { Some(core::ptr::read_unaligned(self.struct_ptr.add(offset) as *const u32)) }
    }

    fn read_string(&self, offset: &mut usize) -> Option<&'static str> {
        let start = *offset;
        loop {
            let byte = unsafe { *self.struct_ptr.add(*offset) };
            if byte == 0 { break; }
            *offset += 1;
        }
        *offset += 1; // Skip null terminator
        // Align to 4 bytes
        *offset = (*offset + 3) & !3;

        let slice = unsafe { core::slice::from_raw_parts(self.struct_ptr.add(start), *offset - start - 1) };
        core::str::from_utf8(slice).ok()
    }

    fn get_string(&self, offset: usize) -> Option<&'static str> {
        let mut i = offset;
        loop {
            let byte = unsafe { *self.strings_ptr.add(i) };
            if byte == 0 { break; }
            i += 1;
        }
        let slice = unsafe { core::slice::from_raw_parts(self.strings_ptr.add(offset), i - offset) };
        core::str::from_utf8(slice).ok()
    }
}

/// Memory reserve map entry
#[repr(C, packed)]
#[derive(Debug, Clone, Copy)]
pub struct MemReserve {
    pub address: u64,
    pub size: u64,
}

/// Get memory regions from DTB
pub fn get_memory_regions(dtb_ptr: u64) -> Vec<(u64, u64)> {
    let parser = FdtParser::new(dtb_ptr);
    let mut regions = Vec::new();

    if let Some(parser) = parser {
        if let Some(root) = parser.parse() {
            find_memory_nodes(&root, &mut regions);
        }
    }

    regions
}

fn find_memory_nodes(node: &FdtNode, regions: &mut Vec<(u64, u64)>) {
    if node.name == "memory" || node.name.starts_with("memory@") {
        for prop in &node.properties {
            if prop.name == "reg" {
                parse_reg_property(prop.data, regions);
            }
        }
    }
    for child in &node.children {
        find_memory_nodes(child, regions);
    }
}

fn parse_reg_property(data: &[u8], regions: &mut Vec<(u64, u64)>) {
    // reg property: (address, size) pairs, each cell is 4 or 8 bytes depending on #address-cells/#size-cells
    // For ARM64, typically 2 address cells + 1 size cell = 24 bytes per entry
    let mut i = 0;
    while i + 23 < data.len() {
        let addr = u64::from_be_bytes([
            data[i], data[i+1], data[i+2], data[i+3],
            data[i+4], data[i+5], data[i+6], data[i+7],
        ]);
        let size = u64::from_be_bytes([
            data[i+16], data[i+17], data[i+18], data[i+19],
            data[i+20], data[i+21], data[i+22], data[i+23],
        ]);
        regions.push((addr, size));
        i += 24;
    }
}

/// Get chosen node bootargs
pub fn get_bootargs(dtb_ptr: u64) -> Option<&'static str> {
    let parser = FdtParser::new(dtb_ptr)?;
    let root = parser.parse()?;
    find_chosen_bootargs(&root)
}

fn find_chosen_bootargs(node: &FdtNode) -> Option<&'static str> {
    if node.name == "chosen" {
        for prop in &node.properties {
            if prop.name == "bootargs" {
                return core::str::from_utf8(prop.data).ok();
            }
        }
    }
    for child in &node.children {
        if let Some(args) = find_chosen_bootargs(child) {
            return Some(args);
        }
    }
    None
}

/// Find node by path
pub fn find_node<'a>(root: &'a FdtNode, path: &str) -> Option<&'a FdtNode> {
    let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    find_node_recursive(root, &parts)
}

fn find_node_recursive<'a>(node: &'a FdtNode, parts: &[&str]) -> Option<&'a FdtNode> {
    if parts.is_empty() {
        return Some(node);
    }
    for child in &node.children {
        if child.name == parts[0] || child.name.starts_with(&format!("{}@", parts[0])) {
            return find_node_recursive(child, &parts[1..]);
        }
    }
    None
}

/// Initialize DTB subsystem
pub fn init(dtb_ptr: u64) {
    log::info!("Parsing DTB at {:#x}", dtb_ptr);

    if let Some(parser) = FdtParser::new(dtb_ptr) {
        log::info!("DTB version: {}, size: {} bytes",
                   parser.header.version, parser.header.totalsize);

        if let Some(root) = parser.parse() {
            log::info!("DTB parsed: root node '{}'", root.name);

            // Print memory regions
            let mut regions = Vec::new();
            find_memory_nodes(&root, &mut regions);
            for (addr, size) in regions {
                log::info!("Memory region: {:#x} - {:#x} ({} MB)", addr, addr + size, size / 1024 / 1024);
            }

            // Print bootargs
            if let Some(args) = get_bootargs(dtb_ptr) {
                log::info!("Boot args: {}", args);
            }
        }
    } else {
        log::error!("Failed to parse DTB");
    }
}