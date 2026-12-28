//! SM6225 PIL image layout. PAS 1 authenticates the result separately.
//! Only a caller-owned RAM slice may be populated here.
use super::adreno_mdt::{BoundedImage, MdtError};
pub const BASE: u64 = 0x53800000;
pub const SIZE: usize = 0x2300000;
pub const COUNT: usize = 37;
pub struct Firmware<'a> {
    segments: [Option<(usize, &'a [u8])>; COUNT],
    pub metadata: &'a [u8],
}
impl<'a> Firmware<'a> {
    /// Pinned Topaz MDT followed by file-backed PT_LOAD data in header order.
    /// No bytes for zero-fill segments. The build checks the entire bundle hash.
    pub fn bundled(bytes: &'a [u8]) -> Result<Self, MdtError> {
        let (mdt, mut tail) = bytes.split_at_checked(9580).ok_or(MdtError::Truncated)?;
        let image = BoundedImage::<COUNT>::parse(mdt)?;
        let fw = Self::inspect(mdt, |i| {
            let size = image.headers().get(i)?.file_size as usize;
            let (part, rest) = tail.split_at_checked(size)?;
            tail = rest;
            Some(part)
        })?;
        if !tail.is_empty() {
            return Err(MdtError::InvalidSegment);
        }
        Ok(fw)
    }

    pub fn inspect(
        mdt: &'a [u8],
        mut part: impl FnMut(usize) -> Option<&'a [u8]>,
    ) -> Result<Self, MdtError> {
        let image = BoundedImage::<COUNT>::parse(mdt)?;
        let plan = image.load_plan(BASE, SIZE as u64)?;
        image.packed_metadata()?;
        if image.entry() as u64 != BASE
            || !plan.relocatable
            || plan.load_size != SIZE as u64
            || image.headers().len() != COUNT
            || !image.headers()[1].is_hash()
            || !image.is_split()
        {
            return Err(MdtError::InvalidElf);
        }
        let mut segments = [None; COUNT];
        let mut end = 0;
        for (i, h) in image.headers().iter().enumerate().skip(2) {
            let addr = plan
                .destination(&image, i, BASE)
                .ok_or(MdtError::InvalidSegment)?;
            let offset = (addr - BASE) as usize;
            if offset < end || addr != h.physical_address as u64 {
                return Err(MdtError::InvalidSegment);
            }
            end = offset + h.memory_size as usize;
            let data = if h.file_size == 0 {
                &[][..]
            } else {
                part(i).ok_or(MdtError::Truncated)?
            };
            if data.len() != h.file_size as usize {
                return Err(MdtError::InvalidSegment);
            }
            segments[i] = Some((offset, data))
        }
        Ok(Self {
            segments,
            metadata: mdt,
        })
    }
    pub fn stage(&self, out: &mut [u8]) -> Result<(), MdtError> {
        if out.len() != SIZE {
            return Err(MdtError::RegionTooSmall);
        }
        out.fill(0);
        for &(offset, data) in self.segments.iter().flatten() {
            out[offset..offset + data.len()].copy_from_slice(data)
        }
        Ok(())
    }
}
