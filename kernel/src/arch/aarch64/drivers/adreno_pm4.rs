//! Bounded A6xx PM4 command-stream encoding, with no device or MMIO access.
//!
//! This only prepares commands for a future SQE/ringbuffer implementation. It
//! does not initialize the Adreno GPU, its SMMU, clocks, power or firmware.

pub const CP_NOP: u8 = 0x10;
pub const CP_WAIT_FOR_ME: u8 = 0x13;
pub const CP_WAIT_FOR_IDLE: u8 = 0x26;
pub const CP_MEM_WRITE: u8 = 0x3d;
pub const CP_INDIRECT_BUFFER: u8 = 0x3f;

pub const TYPE4_MAX_PAYLOAD: usize = 127;
pub const TYPE7_MAX_PAYLOAD: usize = 0x7fff;
pub const INDIRECT_MAX_DWORDS: u32 = 0x000f_ffff;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EncodeError {
    Full,
    EmptyPayload,
    PayloadTooLarge,
    InvalidOpcode,
    InvalidRegister,
    InvalidIndirectSize,
    MisalignedAddress,
    AddressOverflow,
}

/// PM4's parity bit is the complement of the input word's population parity.
pub const fn pm4_parity(value: u32) -> u32 {
    1 ^ (value.count_ones() & 1)
}

const fn type7_header(opcode: u8, count: u16) -> u32 {
    0x7000_0000
        | count as u32
        | (pm4_parity(count as u32) << 15)
        | (((opcode as u32) & 0x7f) << 16)
        | (pm4_parity(opcode as u32) << 23)
}

const fn type4_header(register: u32, count: u16) -> u32 {
    0x4000_0000
        | count as u32
        | (pm4_parity(count as u32) << 7)
        | ((register & 0x3ffff) << 8)
        | (pm4_parity(register) << 27)
}

fn validate_address(address: u64, dwords: usize) -> Result<(), EncodeError> {
    if address & 3 != 0 {
        return Err(EncodeError::MisalignedAddress);
    }
    let bytes = (dwords as u64)
        .checked_mul(4)
        .and_then(|bytes| bytes.checked_sub(1))
        .ok_or(EncodeError::AddressOverflow)?;
    address
        .checked_add(bytes)
        .ok_or(EncodeError::AddressOverflow)?;
    Ok(())
}

pub struct Encoder<'a> {
    storage: &'a mut [u32],
    len: usize,
}

impl<'a> Encoder<'a> {
    pub fn new(storage: &'a mut [u32]) -> Self {
        Self { storage, len: 0 }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn words(&self) -> &[u32] {
        &self.storage[..self.len]
    }

    fn reserve(&self, count: usize) -> Result<usize, EncodeError> {
        let start = self.len;
        let end = start.checked_add(count).ok_or(EncodeError::Full)?;
        if end > self.storage.len() {
            return Err(EncodeError::Full);
        }
        Ok(start)
    }

    fn packet7(&mut self, opcode: u8, payload: &[u32]) -> Result<(), EncodeError> {
        if opcode > 0x7f {
            return Err(EncodeError::InvalidOpcode);
        }
        if payload.len() > TYPE7_MAX_PAYLOAD {
            return Err(EncodeError::PayloadTooLarge);
        }
        let start = self.reserve(payload.len() + 1)?;
        self.storage[start] = type7_header(opcode, payload.len() as u16);
        self.storage[start + 1..start + 1 + payload.len()].copy_from_slice(payload);
        self.len = start + 1 + payload.len();
        Ok(())
    }

    pub fn nop(&mut self) -> Result<(), EncodeError> {
        self.packet7(CP_NOP, &[])
    }

    pub fn wait_for_idle(&mut self) -> Result<(), EncodeError> {
        self.packet7(CP_WAIT_FOR_IDLE, &[])
    }

    pub fn wait_for_me(&mut self) -> Result<(), EncodeError> {
        self.packet7(CP_WAIT_FOR_ME, &[])
    }

    pub fn memory_write(&mut self, address: u64, values: &[u32]) -> Result<(), EncodeError> {
        if values.is_empty() {
            return Err(EncodeError::EmptyPayload);
        }
        validate_address(address, values.len())?;
        let count = values
            .len()
            .checked_add(2)
            .ok_or(EncodeError::PayloadTooLarge)?;
        if count > TYPE7_MAX_PAYLOAD {
            return Err(EncodeError::PayloadTooLarge);
        }
        let start = self.reserve(count + 1)?;
        self.storage[start] = type7_header(CP_MEM_WRITE, count as u16);
        self.storage[start + 1] = address as u32;
        self.storage[start + 2] = (address >> 32) as u32;
        self.storage[start + 3..start + 3 + values.len()].copy_from_slice(values);
        self.len = start + 3 + values.len();
        Ok(())
    }

    pub fn indirect_buffer(&mut self, address: u64, size_dwords: u32) -> Result<(), EncodeError> {
        if size_dwords == 0 || size_dwords > INDIRECT_MAX_DWORDS {
            return Err(EncodeError::InvalidIndirectSize);
        }
        validate_address(address, size_dwords as usize)?;
        self.packet7(
            CP_INDIRECT_BUFFER,
            &[address as u32, (address >> 32) as u32, size_dwords],
        )
    }

    pub fn write_registers(
        &mut self,
        first_register: u32,
        values: &[u32],
    ) -> Result<(), EncodeError> {
        if first_register > 0x3ffff {
            return Err(EncodeError::InvalidRegister);
        }
        if values.is_empty() {
            return Err(EncodeError::EmptyPayload);
        }
        if values.len() > TYPE4_MAX_PAYLOAD {
            return Err(EncodeError::PayloadTooLarge);
        }
        let register_span = (values.len() as u32) - 1;
        if first_register
            .checked_add(register_span)
            .is_none_or(|last| last > 0x3ffff)
        {
            return Err(EncodeError::InvalidRegister);
        }
        let start = self.reserve(values.len() + 1)?;
        self.storage[start] = type4_header(first_register, values.len() as u16);
        self.storage[start + 1..start + 1 + values.len()].copy_from_slice(values);
        self.len = start + 1 + values.len();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parity_and_type7_headers_match_reference_examples() {
        assert_eq!(pm4_parity(0), 1);
        assert_eq!(pm4_parity(1), 0);
        assert_eq!(pm4_parity(3), 1);
        assert_eq!(pm4_parity(0x3d), 0);
        assert_eq!(type7_header(CP_MEM_WRITE, 3), 0x703d_8003);
        assert_eq!(type7_header(CP_INDIRECT_BUFFER, 3), 0x70bf_8003);
        assert_eq!(type7_header(CP_WAIT_FOR_IDLE, 0), 0x7026_8000);
        assert_eq!(type7_header(CP_WAIT_FOR_ME, 0), 0x7013_8000);
    }

    #[test]
    fn memory_write_encodes_a_64_bit_iova_and_payload() {
        let mut storage = [0xa5a5_a5a5; 6];
        let mut encoder = Encoder::new(&mut storage);
        encoder
            .memory_write(0x0000_0001_2345_6000, &[0x1122_3344, 0x5566_7788])
            .unwrap();
        assert_eq!(
            encoder.words(),
            &[0x703d_0004, 0x2345_6000, 1, 0x1122_3344, 0x5566_7788]
        );
        assert_eq!(storage[5], 0xa5a5_a5a5);
    }

    #[test]
    fn indirect_buffer_preserves_address_and_dword_size() {
        let mut storage = [0; 4];
        let mut encoder = Encoder::new(&mut storage);
        encoder.indirect_buffer(0x1234_5000, 0x12345).unwrap();
        assert_eq!(encoder.words(), &[0x70bf_8003, 0x1234_5000, 0, 0x12345]);
    }

    #[test]
    fn register_packet_matches_reference_layout() {
        let mut storage = [0; 4];
        let mut encoder = Encoder::new(&mut storage);
        encoder.write_registers(0x2000, &[0xcafe_babe]).unwrap();
        assert_eq!(encoder.words(), &[0x4020_0001, 0xcafe_babe]);
        assert_eq!(encoder.len(), 2);
    }

    #[test]
    fn waits_and_nop_can_share_one_bounded_stream() {
        let mut storage = [0; 3];
        let mut encoder = Encoder::new(&mut storage);
        encoder.wait_for_idle().unwrap();
        encoder.wait_for_me().unwrap();
        encoder.nop().unwrap();
        assert_eq!(encoder.words(), &[0x7026_8000, 0x7013_8000, 0x7010_8000]);
        assert!(!encoder.is_empty());
    }

    #[test]
    fn capacity_failure_does_not_append_a_partial_packet() {
        let mut storage = [0xa5a5_a5a5; 3];
        let mut encoder = Encoder::new(&mut storage);
        assert_eq!(
            encoder.memory_write(0x1000, &[1, 2]),
            Err(EncodeError::Full)
        );
        assert_eq!(encoder.len(), 0);
        assert!(encoder.words().is_empty());
        assert_eq!(storage, [0xa5a5_a5a5; 3]);
    }

    #[test]
    fn invalid_addresses_sizes_and_register_ranges_are_rejected() {
        let mut storage = [0; 16];
        let mut encoder = Encoder::new(&mut storage);
        assert_eq!(
            encoder.memory_write(0x1002, &[1]),
            Err(EncodeError::MisalignedAddress)
        );
        assert_eq!(
            encoder.memory_write(u64::MAX - 1, &[1]),
            Err(EncodeError::MisalignedAddress)
        );
        assert_eq!(
            encoder.memory_write(u64::MAX - 3, &[1, 2]),
            Err(EncodeError::AddressOverflow)
        );
        assert_eq!(
            encoder.indirect_buffer(0x1000, 0),
            Err(EncodeError::InvalidIndirectSize)
        );
        assert_eq!(
            encoder.indirect_buffer(0x1000, INDIRECT_MAX_DWORDS + 1),
            Err(EncodeError::InvalidIndirectSize)
        );
        assert_eq!(
            encoder.write_registers(0x40000, &[1]),
            Err(EncodeError::InvalidRegister)
        );
        assert_eq!(
            encoder.write_registers(0x3ffff, &[1, 2]),
            Err(EncodeError::InvalidRegister)
        );
        assert_eq!(encoder.len(), 0);
    }

    #[test]
    fn payload_limits_are_checked_before_capacity_writes() {
        let mut storage = [0; 16];
        let mut encoder = Encoder::new(&mut storage);
        assert_eq!(
            encoder.memory_write(0x1000, &[]),
            Err(EncodeError::EmptyPayload)
        );
        assert_eq!(
            encoder.write_registers(0, &[]),
            Err(EncodeError::EmptyPayload)
        );
        assert_eq!(encoder.packet7(0x80, &[]), Err(EncodeError::InvalidOpcode));
        assert_eq!(
            encoder.write_registers(0, &[0; TYPE4_MAX_PAYLOAD + 1]),
            Err(EncodeError::PayloadTooLarge)
        );
        assert_eq!(encoder.len(), 0);
    }
}
