//! ext4 superblock geometry validation, independent of partition I/O.

const MAGIC: u16 = 0xef53;
const INCOMPAT_64BIT: u32 = 0x0000_0080;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Superblock {
    pub blocks_count: u64,
    pub inodes_count: u32,
    pub blocks_per_group: u32,
    pub inodes_per_group: u32,
    pub inode_size: u16,
    pub descriptor_size: u16,
    pub block_size: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuperblockError {
    InvalidMagic,
    Unsupported,
    Corrupt,
}

fn le16(data: &[u8], offset: usize) -> Result<u16, SuperblockError> {
    let end = offset.checked_add(2).ok_or(SuperblockError::Corrupt)?;
    let bytes = data.get(offset..end).ok_or(SuperblockError::Corrupt)?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn le32(data: &[u8], offset: usize) -> Result<u32, SuperblockError> {
    let end = offset.checked_add(4).ok_or(SuperblockError::Corrupt)?;
    let bytes = data.get(offset..end).ok_or(SuperblockError::Corrupt)?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

impl Superblock {
    /// Parse the 512-byte second half of the 1024-byte ext4 superblock.
    pub fn parse(sector: &[u8]) -> Result<Self, SuperblockError> {
        if le16(sector, 56)? != MAGIC {
            return Err(SuperblockError::InvalidMagic);
        }
        let log_block_size = le32(sector, 24)?;
        if log_block_size > 2 {
            return Err(SuperblockError::Unsupported);
        }
        let block_size = 1024u32 << log_block_size;
        let first_data_block = le32(sector, 20)?;
        if (block_size == 1024 && first_data_block != 1)
            || (block_size != 1024 && first_data_block != 0)
        {
            return Err(SuperblockError::Corrupt);
        }

        let blocks_per_group = le32(sector, 32)?;
        let inodes_per_group = le32(sector, 40)?;
        let inode_size = le16(sector, 88)?;
        if blocks_per_group == 0
            || blocks_per_group > block_size * 8
            || inodes_per_group == 0
            || inode_size < 128
            || inode_size as u32 > block_size
            || !inode_size.is_power_of_two()
        {
            return Err(SuperblockError::Corrupt);
        }

        let incompat = le32(sector, 96)?;
        let has_64bit = incompat & INCOMPAT_64BIT != 0;
        let descriptor_size = if has_64bit { le16(sector, 254)? } else { 32 };
        if descriptor_size != 32 && descriptor_size != 64 {
            return Err(SuperblockError::Unsupported);
        }
        if descriptor_size as u32 > block_size {
            return Err(SuperblockError::Unsupported);
        }

        let blocks_count = le32(sector, 4)? as u64
            | if has_64bit { (le32(sector, 336)? as u64) << 32 } else { 0 };
        let inodes_count = le32(sector, 0)?;
        if blocks_count <= first_data_block as u64
            || inodes_count == 0
            || inodes_per_group > inodes_count
        {
            return Err(SuperblockError::Corrupt);
        }
        let block_groups = blocks_count.div_ceil(blocks_per_group as u64);
        let inode_groups = (inodes_count as u64).div_ceil(inodes_per_group as u64);
        if block_groups != inode_groups {
            return Err(SuperblockError::Corrupt);
        }

        Ok(Self {
            blocks_count,
            inodes_count,
            blocks_per_group,
            inodes_per_group,
            inode_size,
            descriptor_size,
            block_size,
        })
    }

    pub fn group_count(&self) -> u64 {
        self.blocks_count.div_ceil(self.blocks_per_group as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put16(data: &mut [u8], offset: usize, value: u16) {
        data[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn put32(data: &mut [u8], offset: usize, value: u32) {
        data[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn sector() -> [u8; 512] {
        let mut data = [0u8; 512];
        put32(&mut data, 0, 32768); // Four groups of 8192 inodes.
        put32(&mut data, 4, 32768 * 4);
        put32(&mut data, 20, 0);
        put32(&mut data, 24, 2); // 4 KiB blocks.
        put32(&mut data, 32, 32768);
        put32(&mut data, 40, 8192);
        put16(&mut data, 56, MAGIC);
        put16(&mut data, 88, 256);
        put32(&mut data, 96, INCOMPAT_64BIT);
        put16(&mut data, 254, 64);
        data
    }

    #[test]
    fn parses_supported_64_bit_geometry() {
        let parsed = Superblock::parse(&sector()).unwrap();
        assert_eq!(parsed.block_size, 4096);
        assert_eq!(parsed.blocks_count, 131072);
        assert_eq!(parsed.inodes_count, 32768);
        assert_eq!(parsed.descriptor_size, 64);
        assert_eq!(parsed.group_count(), 4);
    }

    #[test]
    fn parses_32_bit_geometry_and_combines_high_block_count() {
        let mut data = sector();
        put32(&mut data, 96, 0);
        let parsed = Superblock::parse(&data).unwrap();
        assert_eq!(parsed.descriptor_size, 32);
        assert_eq!(parsed.blocks_count, 131072);

        let mut high = sector();
        put32(&mut high, 336, 1);
        put32(&mut high, 0, 8192 * 131076);
        let parsed = Superblock::parse(&high).unwrap();
        assert_eq!(parsed.blocks_count, (1u64 << 32) + 131072);
        assert_eq!(parsed.group_count(), 131076);
    }

    #[test]
    fn rejects_bad_magic_and_unsupported_block_or_descriptor_sizes() {
        let mut bad_magic = sector();
        put16(&mut bad_magic, 56, 0);
        assert_eq!(Superblock::parse(&bad_magic), Err(SuperblockError::InvalidMagic));
        let mut large_blocks = sector();
        put32(&mut large_blocks, 24, 3);
        assert_eq!(Superblock::parse(&large_blocks), Err(SuperblockError::Unsupported));
        let mut descriptors = sector();
        put16(&mut descriptors, 254, 0);
        assert_eq!(Superblock::parse(&descriptors), Err(SuperblockError::Unsupported));
    }

    #[test]
    fn rejects_invalid_inode_geometry_and_group_mismatches() {
        let mut small_inode = sector();
        put16(&mut small_inode, 88, 127);
        assert_eq!(Superblock::parse(&small_inode), Err(SuperblockError::Corrupt));
        let mut crossing_inode = sector();
        put16(&mut crossing_inode, 88, 512);
        put32(&mut crossing_inode, 24, 0);
        put32(&mut crossing_inode, 20, 1);
        put32(&mut crossing_inode, 32, 8192);
        assert_eq!(Superblock::parse(&crossing_inode), Err(SuperblockError::Corrupt));
        let mut mismatched = sector();
        put32(&mut mismatched, 0, 8192);
        assert_eq!(Superblock::parse(&mismatched), Err(SuperblockError::Corrupt));
    }

    #[test]
    fn rejects_invalid_first_data_block_and_empty_filesystems() {
        let mut first = sector();
        put32(&mut first, 20, 1);
        assert_eq!(Superblock::parse(&first), Err(SuperblockError::Corrupt));
        let mut empty = sector();
        put32(&mut empty, 4, 0);
        assert_eq!(Superblock::parse(&empty), Err(SuperblockError::Corrupt));
        let mut no_inodes = sector();
        put32(&mut no_inodes, 0, 0);
        assert_eq!(Superblock::parse(&no_inodes), Err(SuperblockError::Corrupt));
    }
}
