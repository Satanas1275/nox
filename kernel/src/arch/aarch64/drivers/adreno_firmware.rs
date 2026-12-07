//! Adreno firmware metadata validation, without device or MMIO access.
//!
//! The A630-family SQE image used by A610 has a four-byte file prefix which is
//! not copied to GPU memory. Version checks apply to the following payload.

pub const A630_SQE_NAME: &str = "a630_sqe.fw";
pub const A610_ZAP_NAME: &str = "qcom/sm6225/XIAOMI/TAPAS/a610_zap.mdt";
pub const A610_ZAP_REGION_BASE: u64 = 0x55b1_5000;
pub const A610_ZAP_REGION_BYTES: u64 = 0x2000;
pub const SQE_FILE_PREFIX_BYTES: usize = 4;
pub const A630_NATIVE_SECURITY_VERSION: u32 = 0x190;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirmwareError {
    TooShort,
    MisalignedPayload,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SqeFirmware<'a> {
    payload: &'a [u8],
    pub raw_version: u32,
    pub version: u32,
    pub patched_whereami: bool,
    pub native_security_fixes: bool,
}

impl<'a> SqeFirmware<'a> {
    /// Bytes to copy into GPU-visible memory, excluding the file prefix.
    pub fn payload(&self) -> &'a [u8] {
        self.payload
    }

    pub fn supported(&self) -> bool {
        self.patched_whereami || self.native_security_fixes
    }

    pub fn has_whereami(&self) -> bool {
        self.supported()
    }
}

fn payload_word(bytes: &[u8], index: usize) -> Option<u32> {
    let start = SQE_FILE_PREFIX_BYTES.checked_add(index.checked_mul(4)?)?;
    let end = start.checked_add(4)?;
    Some(u32::from_le_bytes(bytes.get(start..end)?.try_into().ok()?))
}

/// Apply the A630-family SQE security/WHERE_AM_I checks used for A610.
pub fn parse_a630_sqe(bytes: &[u8]) -> Result<SqeFirmware<'_>, FirmwareError> {
    if bytes.len() < SQE_FILE_PREFIX_BYTES + 12 {
        return Err(FirmwareError::TooShort);
    }
    let payload = &bytes[SQE_FILE_PREFIX_BYTES..];
    if payload.len() & 3 != 0 {
        return Err(FirmwareError::MisalignedPayload);
    }
    let raw_version = payload_word(bytes, 0).ok_or(FirmwareError::TooShort)?;
    let patch_level = payload_word(bytes, 2).ok_or(FirmwareError::TooShort)?;
    let patched_whereami = raw_version & 0xf == 0xa && patch_level & 0xf >= 1;
    let version = raw_version & 0xfff;
    let native_security_fixes = version >= A630_NATIVE_SECURITY_VERSION;
    Ok(SqeFirmware {
        payload,
        raw_version,
        version,
        patched_whereami,
        native_security_fixes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(version: u32, second: u32, third: u32) -> [u8; 16] {
        let mut bytes = [0; 16];
        for (index, value) in [version, second, third].into_iter().enumerate() {
            let start = SQE_FILE_PREFIX_BYTES + index * 4;
            bytes[start..start + 4].copy_from_slice(&value.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn local_firmware_layout_decodes_as_native_version_206() {
        let bytes = image(0x016e_e206, 0x0100_1f3d, 0x0100_0000);
        let firmware = parse_a630_sqe(&bytes).unwrap();
        assert_eq!(firmware.raw_version, 0x016e_e206);
        assert_eq!(firmware.version, 0x206);
        assert!(firmware.native_security_fixes);
        assert!(!firmware.patched_whereami);
        assert!(firmware.supported());
        assert!(firmware.has_whereami());
        assert_eq!(firmware.payload(), &bytes[4..]);
    }

    #[test]
    fn native_security_floor_is_inclusive() {
        assert!(parse_a630_sqe(&image(0x190, 0, 0)).unwrap().supported());
        assert!(!parse_a630_sqe(&image(0x18f, 0, 0)).unwrap().supported());
    }

    #[test]
    fn patched_whereami_requires_marker_and_patch_level() {
        let patched_bytes = image(0x00a, 0, 1);
        let patched = parse_a630_sqe(&patched_bytes).unwrap();
        assert!(patched.patched_whereami);
        assert!(patched.supported());
        assert!(patched.has_whereami());
        assert!(!parse_a630_sqe(&image(0x00a, 0, 0)).unwrap().supported());
        assert!(!parse_a630_sqe(&image(0x009, 0, 1)).unwrap().supported());
    }

    #[test]
    fn prefix_is_not_included_in_gpu_payload() {
        let mut bytes = image(0x206, 0x1122_3344, 0x5566_7788);
        bytes[..4].copy_from_slice(&[0xde, 0xad, 0xbe, 0xef]);
        let firmware = parse_a630_sqe(&bytes).unwrap();
        assert_eq!(firmware.payload().len(), 12);
        assert_eq!(&firmware.payload()[..4], &0x206u32.to_le_bytes());
        assert!(!firmware.payload().starts_with(&[0xde, 0xad, 0xbe, 0xef]));
    }

    #[test]
    fn truncated_or_unaligned_images_are_rejected() {
        assert_eq!(parse_a630_sqe(&[0; 15]), Err(FirmwareError::TooShort));
        assert_eq!(
            parse_a630_sqe(&[0; 17]),
            Err(FirmwareError::MisalignedPayload)
        );
    }

    #[test]
    fn topaz_firmware_names_and_reserved_region_match_the_dts() {
        assert_eq!(A630_SQE_NAME, "a630_sqe.fw");
        assert_eq!(A610_ZAP_NAME, "qcom/sm6225/XIAOMI/TAPAS/a610_zap.mdt");
        assert_eq!(A610_ZAP_REGION_BASE, 0x55b1_5000);
        assert_eq!(A610_ZAP_REGION_BASE + A610_ZAP_REGION_BYTES, 0x55b1_7000);
    }
}
