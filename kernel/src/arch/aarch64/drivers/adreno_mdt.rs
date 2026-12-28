//! Bounded Qualcomm ELF32/MDT inspection for signed Adreno ZAP and ADSP images.
//!
//! This describes metadata, external segments and destination ranges only. It
//! neither copies firmware nor performs the required TrustZone/PAS calls.

const ELF32_HEADER_BYTES: usize = 52;
const ELF32_PHDR_BYTES: usize = 32;
const ELF32_SHDR_BYTES: usize = 40;
const MAX_PROGRAM_HEADERS: usize = 8;
const PT_LOAD: u32 = 1;
const TYPE_MASK: u32 = 7 << 24;
const TYPE_HASH: u32 = 2 << 24;
const RELOCATABLE: u32 = 1 << 27;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MdtError {
    Truncated,
    InvalidElf,
    InvalidHeaderTable,
    TooManySegments,
    NoLoadSegment,
    MissingHash,
    MetadataNotPacked,
    InvalidSegment,
    AddressOverflow,
    RegionTooSmall,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProgramHeader {
    pub kind: u32,
    pub file_offset: u32,
    pub physical_address: u32,
    pub file_size: u32,
    pub memory_size: u32,
    pub flags: u32,
}

impl ProgramHeader {
    pub fn is_hash(&self) -> bool {
        self.flags & TYPE_MASK == TYPE_HASH
    }

    pub fn is_relocatable(&self) -> bool {
        self.flags & RELOCATABLE != 0
    }

    pub fn is_loadable(&self) -> bool {
        self.kind == PT_LOAD && !self.is_hash() && self.memory_size != 0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SegmentSource<'a> {
    Inline(&'a [u8]),
    External { index: usize, size: u32 },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LoadPlan {
    pub load_size: u64,
    pub relocatable: bool,
}

impl LoadPlan {
    pub fn destination<const N: usize>(
        &self,
        image: &BoundedImage<'_, N>,
        index: usize,
        region_base: u64,
    ) -> Option<u64> {
        let header = *image.headers.get(index)?;
        if !header.is_loadable() {
            return None;
        }
        let relocation_base = if self.relocatable {
            image.minimum_load_address()? as u64
        } else {
            region_base
        };
        let offset = (header.physical_address as u64).checked_sub(relocation_base)?;
        region_base.checked_add(offset)
    }
}

pub type Image<'a> = BoundedImage<'a, MAX_PROGRAM_HEADERS>;
pub struct BoundedImage<'a, const N: usize> {
    bytes: &'a [u8],
    headers: [ProgramHeader; N],
    count: usize,
    entry: u32,
}

fn u16_at(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        bytes.get(offset..offset + 2)?.try_into().ok()?,
    ))
}

fn u32_at(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

impl<'a, const N: usize> BoundedImage<'a, N> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, MdtError> {
        if bytes.len() < ELF32_HEADER_BYTES {
            return Err(MdtError::Truncated);
        }
        if bytes.get(..4) != Some(b"\x7fELF") || bytes[4] != 1 || bytes[5] != 1 || bytes[6] != 1 {
            return Err(MdtError::InvalidElf);
        }
        if u16_at(bytes, 42) != Some(ELF32_PHDR_BYTES as u16) {
            return Err(MdtError::InvalidHeaderTable);
        }
        let phoff = u32_at(bytes, 28).ok_or(MdtError::Truncated)? as usize;
        let count = u16_at(bytes, 44).ok_or(MdtError::Truncated)? as usize;
        if count == 0 {
            return Err(MdtError::NoLoadSegment);
        }
        if count > N {
            return Err(MdtError::TooManySegments);
        }
        let table_bytes = count
            .checked_mul(ELF32_PHDR_BYTES)
            .and_then(|size| phoff.checked_add(size))
            .ok_or(MdtError::InvalidHeaderTable)?;
        if table_bytes > bytes.len() {
            return Err(MdtError::InvalidHeaderTable);
        }

        let section_size = u16_at(bytes, 46).ok_or(MdtError::Truncated)?;
        let section_count = u16_at(bytes, 48).ok_or(MdtError::Truncated)?;
        if section_size != 0 || section_count != 0 {
            if section_size != ELF32_SHDR_BYTES as u16 {
                return Err(MdtError::InvalidHeaderTable);
            }
            let shoff = u32_at(bytes, 32).ok_or(MdtError::Truncated)? as usize;
            let section_end = (section_count as usize)
                .checked_mul(ELF32_SHDR_BYTES)
                .and_then(|size| shoff.checked_add(size))
                .ok_or(MdtError::InvalidHeaderTable)?;
            if section_end > bytes.len() {
                return Err(MdtError::InvalidHeaderTable);
            }
        }

        let mut headers = [ProgramHeader::default(); N];
        for (index, header) in headers.iter_mut().take(count).enumerate() {
            let offset = phoff + index * ELF32_PHDR_BYTES;
            *header = ProgramHeader {
                kind: u32_at(bytes, offset).ok_or(MdtError::Truncated)?,
                file_offset: u32_at(bytes, offset + 4).ok_or(MdtError::Truncated)?,
                physical_address: u32_at(bytes, offset + 12).ok_or(MdtError::Truncated)?,
                file_size: u32_at(bytes, offset + 16).ok_or(MdtError::Truncated)?,
                memory_size: u32_at(bytes, offset + 20).ok_or(MdtError::Truncated)?,
                flags: u32_at(bytes, offset + 24).ok_or(MdtError::Truncated)?,
            };
        }
        let image = Self {
            bytes,
            headers,
            count,
            entry: u32_at(bytes, 24).ok_or(MdtError::Truncated)?,
        };
        if !image.headers().iter().any(ProgramHeader::is_loadable) {
            return Err(MdtError::NoLoadSegment);
        }
        Ok(image)
    }

    pub fn entry(&self) -> u32 {
        self.entry
    }

    pub fn headers(&self) -> &[ProgramHeader] {
        &self.headers[..self.count]
    }

    pub fn is_split(&self) -> bool {
        self.headers().iter().any(|header| {
            header.file_size != 0
                && (header.file_offset as u64 + header.file_size as u64 > self.bytes.len() as u64)
        })
    }

    /// Resolve a loadable segment only. ELF/hash metadata in a split MDT uses
    /// packed_metadata(); its file offsets do not name external .bXX segments.
    pub fn segment_source(&self, index: usize) -> Result<SegmentSource<'a>, MdtError> {
        let header = *self.headers.get(index).ok_or(MdtError::InvalidSegment)?;
        if !header.is_loadable() {
            return Err(MdtError::InvalidSegment);
        }
        if header.file_size == 0 {
            return Ok(SegmentSource::Inline(&[]));
        }
        if self.is_split() {
            return Ok(SegmentSource::External {
                index,
                size: header.file_size,
            });
        }
        let end = (header.file_offset as usize)
            .checked_add(header.file_size as usize)
            .ok_or(MdtError::AddressOverflow)?;
        Ok(SegmentSource::Inline(
            self.bytes
                .get(header.file_offset as usize..end)
                .ok_or(MdtError::Truncated)?,
        ))
    }

    /// Return the ELF header and hash bytes when packed directly together.
    pub fn packed_metadata(&self) -> Result<(&'a [u8], &'a [u8]), MdtError> {
        if self.count < 2 || self.headers[0].kind == PT_LOAD {
            return Err(MdtError::MissingHash);
        }
        let hash = self
            .headers()
            .iter()
            .skip(1)
            .find(|header| header.is_hash())
            .ok_or(MdtError::MissingHash)?;
        let header_size = self.headers[0].file_size as usize;
        let metadata_size = header_size
            .checked_add(hash.file_size as usize)
            .ok_or(MdtError::AddressOverflow)?;
        if metadata_size != self.bytes.len() {
            return Err(MdtError::MetadataNotPacked);
        }
        Ok((
            &self.bytes[..header_size],
            &self.bytes[header_size..metadata_size],
        ))
    }

    fn minimum_load_address(&self) -> Option<u32> {
        self.headers()
            .iter()
            .filter(|header| header.is_loadable())
            .map(|header| header.physical_address)
            .min()
    }

    pub fn load_size(&self) -> Result<u64, MdtError> {
        let minimum = self.minimum_load_address().ok_or(MdtError::NoLoadSegment)? as u64;
        let mut maximum = 0u64;
        for header in self.headers().iter().filter(|header| header.is_loadable()) {
            let end = (header.physical_address as u64)
                .checked_add(header.memory_size as u64)
                .ok_or(MdtError::AddressOverflow)?;
            let aligned = end.checked_add(4095).ok_or(MdtError::AddressOverflow)? & !4095;
            maximum = maximum.max(aligned);
        }
        maximum.checked_sub(minimum).ok_or(MdtError::InvalidSegment)
    }

    pub fn load_plan(&self, region_base: u64, region_size: u64) -> Result<LoadPlan, MdtError> {
        let plan = LoadPlan {
            load_size: self.load_size()?,
            relocatable: self
                .headers()
                .iter()
                .any(|header| header.is_loadable() && header.is_relocatable()),
        };
        if plan.load_size > region_size {
            return Err(MdtError::RegionTooSmall);
        }
        for (index, header) in self.headers().iter().enumerate() {
            if !header.is_loadable() {
                continue;
            }
            if header.file_size > header.memory_size {
                return Err(MdtError::InvalidSegment);
            }
            let destination = plan
                .destination(self, index, region_base)
                .ok_or(MdtError::InvalidSegment)?;
            let offset = destination
                .checked_sub(region_base)
                .ok_or(MdtError::InvalidSegment)?;
            let end = offset
                .checked_add(header.memory_size as u64)
                .ok_or(MdtError::AddressOverflow)?;
            if end > region_size {
                return Err(MdtError::RegionTooSmall);
            }
        }
        Ok(plan)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put16(bytes: &mut [u8], offset: usize, value: u16) {
        bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn put32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn topaz_image() -> std::vec::Vec<u8> {
        let mut bytes = vec![0; 6860];
        bytes[..7].copy_from_slice(b"\x7fELF\x01\x01\x01");
        put32(&mut bytes, 24, 0x5000);
        put32(&mut bytes, 28, 52);
        put16(&mut bytes, 40, 52);
        put16(&mut bytes, 42, 32);
        put16(&mut bytes, 44, 3);
        for (index, header) in [
            (0, 0, 0, 0x94, 0, 0x0700_0000),
            (0, 0x1000, 0x6000, 0x1a38, 0x2000, 0x0220_0000),
            (1, 0x3000, 0x5000, 0x830, 0x830, 0x0800_0007),
        ]
        .into_iter()
        .enumerate()
        {
            let offset = 52 + index * 32;
            put32(&mut bytes, offset, header.0);
            put32(&mut bytes, offset + 4, header.1);
            put32(&mut bytes, offset + 12, header.2);
            put32(&mut bytes, offset + 16, header.3);
            put32(&mut bytes, offset + 20, header.4);
            put32(&mut bytes, offset + 24, header.5);
        }
        bytes
    }

    #[test]
    fn topaz_split_layout_has_one_external_relocatable_load_segment() {
        let bytes = topaz_image();
        let image = Image::parse(&bytes).unwrap();
        assert_eq!(image.entry(), 0x5000);
        assert_eq!(image.headers().len(), 3);
        assert!(image.is_split());
        assert!(image.headers()[1].is_hash());
        assert!(image.headers()[2].is_loadable());
        assert!(image.headers()[2].is_relocatable());
        assert_eq!(image.load_size().unwrap(), 0x1000);
        assert_eq!(
            image.segment_source(2).unwrap(),
            SegmentSource::External {
                index: 2,
                size: 0x830
            }
        );
    }

    #[test]
    fn split_metadata_is_not_misclassified_as_external_segments() {
        let bytes = topaz_image();
        let image = Image::parse(&bytes).unwrap();
        assert!(image.is_split());
        assert_eq!(image.segment_source(0), Err(MdtError::InvalidSegment));
        assert_eq!(image.segment_source(1), Err(MdtError::InvalidSegment));
        assert!(matches!(
            image.segment_source(2),
            Ok(SegmentSource::External { index: 2, .. })
        ));
    }

    #[test]
    fn packed_metadata_uses_header_prefix_not_hash_file_offset() {
        let bytes = topaz_image();
        let image = Image::parse(&bytes).unwrap();
        let (header, hash) = image.packed_metadata().unwrap();
        assert_eq!(header.len(), 0x94);
        assert_eq!(hash.len(), 0x1a38);
        assert_eq!(header.as_ptr(), bytes.as_ptr());
        assert_eq!(hash.as_ptr(), bytes[0x94..].as_ptr());
    }

    #[test]
    fn topaz_load_plan_fits_its_dts_reserved_region() {
        let bytes = topaz_image();
        let image = Image::parse(&bytes).unwrap();
        let plan = image.load_plan(0x55b1_5000, 0x2000).unwrap();
        assert!(plan.relocatable);
        assert_eq!(plan.load_size, 0x1000);
        assert_eq!(plan.destination(&image, 2, 0x55b1_5000), Some(0x55b1_5000));
        assert_eq!(
            image.load_plan(0x55b1_5000, 0xfff),
            Err(MdtError::RegionTooSmall)
        );
    }

    #[test]
    fn inline_segments_are_sliced_with_checked_bounds() {
        let mut bytes = topaz_image();
        bytes.resize(0x4000, 0);
        put32(&mut bytes, 52 + 32 + 4, 0x1000);
        put32(&mut bytes, 52 + 32 + 16, 0x1000);
        put32(&mut bytes, 52 + 64 + 24, 7);
        let image = Image::parse(&bytes).unwrap();
        assert!(!image.is_split());
        assert_eq!(
            image.segment_source(2).unwrap(),
            SegmentSource::Inline(&bytes[0x3000..0x3830])
        );
        let plan = image.load_plan(0x5000, 0x1000).unwrap();
        assert!(!plan.relocatable);
        assert_eq!(plan.destination(&image, 2, 0x5000), Some(0x5000));
    }

    #[test]
    fn malformed_elf_and_header_tables_are_rejected() {
        assert_eq!(Image::parse(&[0; 51]).err(), Some(MdtError::Truncated));
        let mut bytes = topaz_image();
        bytes[4] = 2;
        assert_eq!(Image::parse(&bytes).err(), Some(MdtError::InvalidElf));
        let mut bytes = topaz_image();
        put16(&mut bytes, 42, 31);
        assert_eq!(
            Image::parse(&bytes).err(),
            Some(MdtError::InvalidHeaderTable)
        );
        let mut bytes = topaz_image();
        put16(&mut bytes, 44, 9);
        assert_eq!(Image::parse(&bytes).err(), Some(MdtError::TooManySegments));
    }

    #[test]
    fn invalid_load_sizes_and_destinations_are_rejected() {
        let mut bytes = topaz_image();
        put32(&mut bytes, 52 + 64 + 16, 0x831);
        assert_eq!(
            Image::parse(&bytes).unwrap().load_plan(0x55b1_5000, 0x2000),
            Err(MdtError::InvalidSegment)
        );
        let mut bytes = topaz_image();
        put32(&mut bytes, 52 + 64 + 20, 0x3000);
        assert_eq!(
            Image::parse(&bytes).unwrap().load_plan(0x55b1_5000, 0x2000),
            Err(MdtError::RegionTooSmall)
        );
    }

    #[test]
    fn missing_hash_or_unpacked_metadata_is_explicit() {
        let mut bytes = topaz_image();
        put32(&mut bytes, 52 + 32 + 24, 0);
        assert_eq!(
            Image::parse(&bytes).unwrap().packed_metadata(),
            Err(MdtError::MissingHash)
        );
        let mut bytes = topaz_image();
        bytes.push(0);
        assert_eq!(
            Image::parse(&bytes).unwrap().packed_metadata(),
            Err(MdtError::MetadataNotPacked)
        );
    }
}
