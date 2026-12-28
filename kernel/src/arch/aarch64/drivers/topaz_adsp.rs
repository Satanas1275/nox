//! SM6225 PIL image layout. PAS 1 authenticates the result separately.
//! Only a caller-owned RAM slice may be populated here.
use super::adreno_mdt::{BoundedImage, MdtError};
pub const BASE: u64 = 0x53800000;
pub const SIZE: usize = 0x2300000;
pub const COUNT: usize = 37;
pub struct Firmware<'a> {
    segments: [Option<(usize, usize, &'a [u8])>; COUNT],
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
            segments[i] = Some((offset, end, data))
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
        for &(offset, _, data) in self.segments.iter().flatten() {
            out[offset..offset + data.len()].copy_from_slice(data)
        }
        Ok(())
    }
}

// The metadata buffer is kept pinned even when SCM returns an error.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Step {
    Init,
    Memory,
    Authenticate,
}

impl Step {
    pub fn descriptor(self, metadata: u64) -> (u32, u32, [u64; 4]) {
        match self {
            Self::Init => (0x42000201, 0x82, [1, metadata, 0, 0]),
            Self::Memory => (0x42000202, 3, [1, BASE, SIZE as u64, 0]),
            Self::Authenticate => (0x42000205, 1, [1, 0, 0, 0]),
        }
    }
}

type Failure = (u8, i64, u64);
pub(crate) fn prepare(
    fw: &Firmware,
    mut call: impl FnMut(Step) -> (i64, u64),
    mut write: impl FnMut(usize, usize, &[u8]),
) -> Result<(), Failure> {
    for (id, step) in [(1, Step::Init), (2, Step::Memory)] {
        let (scm, pas) = call(step);
        if (scm, pas) != (0, 0) {
            return Err((id, scm, pas));
        }
    }
    // Preserve holes between PT_LOAD ranges just like qcom_mdt_load_no_init.
    for &(offset, end, bytes) in fw.segments.iter().flatten() {
        write(offset, end, bytes);
    }
    Ok(())
}

#[cfg(not(test))]
pub(super) mod device {
    use super::super::{qcom_scm, topaz};
    use super::*;
    use core::sync::atomic::{AtomicU8, Ordering};
    #[repr(align(4096))]
    struct Metadata([u8; 12288]);
    static mut MDT: Metadata = Metadata([0; 12288]);
    static PHASE: AtomicU8 = AtomicU8::new(0);

    fn cold() -> bool {
        let ctl: u64;
        unsafe {
            core::arch::asm!("mrs {},sctlr_el1", out(reg) ctl);
        }
        ctl & 5 == 0
            && matches!(
                topaz::audio_probe(),
                (true, true, 179768, Some([0, 0, 0, 0]), None, true)
            )
            && topaz::cold_adsp()
    }

    pub(in crate::arch::aarch64::drivers) fn load() -> Result<(), Failure> {
        let ptr = unsafe { &raw mut MDT.0 } as *mut u8;
        let pa = ptr as u64;
        if !(0x60000000..=0xffffd000).contains(&pa)
            || pa & 4095 != 0
            || !cold()
            || PHASE
                .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
        {
            return Err((0, 0, 0));
        }
        let fw = Firmware::bundled(include_bytes!(env!("NOX_ADSP"))).map_err(|_| (0, 0, 0))?;
        // MMU and D-cache off. Byte accesses also support unaligned split files.
        unsafe {
            for (i, &byte) in fw.metadata.iter().enumerate() {
                ptr.add(i).write_volatile(byte);
            }
            for i in fw.metadata.len()..12288 {
                ptr.add(i).write_volatile(0);
            }
            core::arch::asm!("dsb sy");
        }
        prepare(
            &fw,
            |step| qcom_scm::adsp_pas(step, pa),
            |start, end, data| {
                let dst = (BASE as *mut u8).wrapping_add(start);
                unsafe {
                    for (i, &byte) in data.iter().enumerate() {
                        dst.add(i).write_volatile(byte);
                    }
                    for i in data.len()..end - start {
                        dst.add(i).write_volatile(0);
                    }
                }
            },
        )?;
        unsafe {
            core::arch::asm!("dsb sy");
        }
        PHASE.store(2, Ordering::Release);
        Ok(())
    }

    pub(in crate::arch::aarch64::drivers) fn start() -> Result<(), Failure> {
        if !cold()
            || PHASE
                .compare_exchange(2, 3, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
        {
            return Err((0, 0, 0));
        }
        let (scm, pas) = qcom_scm::adsp_pas(Step::Authenticate, 0);
        if (scm, pas) != (0, 0) {
            return Err((5, scm, pas));
        }
        Ok(())
    }
}
