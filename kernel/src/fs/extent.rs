//! Bounds-checked ext4 extent node decoding, independent of block devices.

const MAGIC: u16 = 0xf30a;
const HEADER_SIZE: usize = 12;
const ENTRY_SIZE: usize = 12;
const MAX_DEPTH: u16 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lookup {
    Block(u64),
    Index(u64),
    Hole,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExtentError;

fn le16(node: &[u8], offset: usize) -> Result<u16, ExtentError> {
    let end = offset.checked_add(2).ok_or(ExtentError)?;
    let bytes = node.get(offset..end).ok_or(ExtentError)?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn le32(node: &[u8], offset: usize) -> Result<u32, ExtentError> {
    let end = offset.checked_add(4).ok_or(ExtentError)?;
    let bytes = node.get(offset..end).ok_or(ExtentError)?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn header(node: &[u8]) -> Result<(usize, u16), ExtentError> {
    if node.len() < HEADER_SIZE || le16(node, 0)? != MAGIC {
        return Err(ExtentError);
    }
    let entries = le16(node, 2)? as usize;
    let maximum = le16(node, 4)? as usize;
    let depth = le16(node, 6)?;
    let capacity = (node.len() - HEADER_SIZE) / ENTRY_SIZE;
    if entries == 0 || entries > maximum || maximum > capacity || depth > MAX_DEPTH {
        return Err(ExtentError);
    }
    Ok((entries, depth))
}

/// Resolve one node. Index lookups return a child block; the caller performs
/// device I/O and repeats this operation with a bounded recursion depth.
pub fn lookup(node: &[u8], logical: u32) -> Result<Lookup, ExtentError> {
    let (entries, depth) = header(node)?;
    if depth == 0 {
        lookup_leaf(node, entries, logical)
    } else {
        select_index(node, entries, logical)
    }
}

fn lookup_leaf(node: &[u8], entries: usize, logical: u32) -> Result<Lookup, ExtentError> {
    let mut previous_end = 0u32;
    for index in 0..entries {
        let offset = HEADER_SIZE + index * ENTRY_SIZE;
        let first = le32(node, offset)?;
        let raw_length = le16(node, offset + 4)?;
        let length = (raw_length & 0x7fff) as u32;
        if length == 0 {
            return Err(ExtentError);
        }
        let end = first.checked_add(length).ok_or(ExtentError)?;
        if index != 0 && first < previous_end {
            return Err(ExtentError);
        }
        previous_end = end;
        if logical < first || logical >= end {
            continue;
        }
        if raw_length & 0x8000 != 0 {
            // Reading an unwritten extent returns zeroes, not stale block data.
            return Ok(Lookup::Hole);
        }
        let start = ((le16(node, offset + 6)? as u64) << 32)
            | le32(node, offset + 8)? as u64;
        let physical = start
            .checked_add((logical - first) as u64)
            .ok_or(ExtentError)?;
        return Ok(Lookup::Block(physical));
    }
    Ok(Lookup::Hole)
}

fn select_index(node: &[u8], entries: usize, logical: u32) -> Result<Lookup, ExtentError> {
    let mut selected = None;
    let mut previous_first = 0u32;
    for index in 0..entries {
        let offset = HEADER_SIZE + index * ENTRY_SIZE;
        let first = le32(node, offset)?;
        if index != 0 && first <= previous_first {
            return Err(ExtentError);
        }
        if first > logical {
            break;
        }
        selected = Some(offset);
        previous_first = first;
    }

    let Some(offset) = selected else {
        // There is no child covering a logical block before the first index.
        return Ok(Lookup::Hole);
    };
    let child = ((le16(node, offset + 8)? as u64) << 32)
        | le32(node, offset + 4)? as u64;
    if child == 0 {
        return Err(ExtentError);
    }
    Ok(Lookup::Index(child))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put16(node: &mut [u8], offset: usize, value: u16) {
        node[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn put32(node: &mut [u8], offset: usize, value: u32) {
        node[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn node(entries: u16, depth: u16) -> [u8; 60] {
        let mut node = [0u8; 60];
        put16(&mut node, 0, MAGIC);
        put16(&mut node, 2, entries);
        put16(&mut node, 4, 4);
        put16(&mut node, 6, depth);
        node
    }

    fn leaf(node: &mut [u8], index: usize, first: u32, length: u16, start: u64) {
        let offset = HEADER_SIZE + index * ENTRY_SIZE;
        put32(node, offset, first);
        put16(node, offset + 4, length);
        put16(node, offset + 6, (start >> 32) as u16);
        put32(node, offset + 8, start as u32);
    }

    fn index(node: &mut [u8], index: usize, first: u32, child: u64) {
        let offset = HEADER_SIZE + index * ENTRY_SIZE;
        put32(node, offset, first);
        put32(node, offset + 4, child as u32);
        put16(node, offset + 8, (child >> 32) as u16);
    }

    #[test]
    fn maps_initialized_leaf_extents_with_48_bit_block_addresses() {
        let mut node = node(2, 0);
        leaf(&mut node, 0, 0, 4, 100);
        leaf(&mut node, 1, 10, 4, 0x0001_0000_1000);
        assert_eq!(lookup(&node, 2), Ok(Lookup::Block(102)));
        assert_eq!(lookup(&node, 12), Ok(Lookup::Block(0x0001_0000_1002)));
    }

    #[test]
    fn returns_holes_between_extents_and_for_unwritten_blocks() {
        let mut node = node(2, 0);
        leaf(&mut node, 0, 0, 2, 100);
        leaf(&mut node, 1, 10, 0x8002, 200);
        assert_eq!(lookup(&node, 5), Ok(Lookup::Hole));
        assert_eq!(lookup(&node, 11), Ok(Lookup::Hole));
        assert_eq!(lookup(&node, 20), Ok(Lookup::Hole));
    }

    #[test]
    fn selects_the_covering_index_without_inventing_an_early_child() {
        let mut node = node(2, 1);
        index(&mut node, 0, 10, 0x0001_0000_0002);
        index(&mut node, 1, 20, 300);
        assert_eq!(lookup(&node, 9), Ok(Lookup::Hole));
        assert_eq!(lookup(&node, 10), Ok(Lookup::Index(0x0001_0000_0002)));
        assert_eq!(lookup(&node, 19), Ok(Lookup::Index(0x0001_0000_0002)));
        assert_eq!(lookup(&node, 20), Ok(Lookup::Index(300)));
    }

    #[test]
    fn rejects_invalid_headers_and_truncated_nodes() {
        assert_eq!(lookup(&[0u8; 11], 0), Err(ExtentError));
        let mut invalid = node(1, 0);
        put16(&mut invalid, 0, 0);
        assert_eq!(lookup(&invalid, 0), Err(ExtentError));
        let mut empty = node(0, 0);
        assert_eq!(lookup(&empty, 0), Err(ExtentError));
        put16(&mut empty, 2, 5);
        assert_eq!(lookup(&empty, 0), Err(ExtentError));
        let mut excessive_maximum = node(1, 0);
        put16(&mut excessive_maximum, 4, 5);
        assert_eq!(lookup(&excessive_maximum, 0), Err(ExtentError));
    }

    #[test]
    fn rejects_zero_lengths_overflow_and_overlapping_extents() {
        let mut zero = node(1, 0);
        leaf(&mut zero, 0, 0, 0, 100);
        assert_eq!(lookup(&zero, 0), Err(ExtentError));
        let mut overflow = node(1, 0);
        leaf(&mut overflow, 0, u32::MAX - 1, 4, 100);
        assert_eq!(lookup(&overflow, 0), Err(ExtentError));
        let mut overlap = node(2, 0);
        leaf(&mut overlap, 0, 0, 4, 100);
        leaf(&mut overlap, 1, 3, 4, 200);
        assert_eq!(lookup(&overlap, 10), Err(ExtentError));
    }

    #[test]
    fn rejects_excessive_depth_unsorted_indices_and_null_children() {
        let deep = node(1, 6);
        assert_eq!(lookup(&deep, 0), Err(ExtentError));
        let mut unsorted = node(2, 1);
        index(&mut unsorted, 0, 20, 100);
        index(&mut unsorted, 1, 10, 200);
        assert_eq!(lookup(&unsorted, 30), Err(ExtentError));
        let mut null = node(1, 1);
        index(&mut null, 0, 0, 0);
        assert_eq!(lookup(&null, 0), Err(ExtentError));
    }
}
