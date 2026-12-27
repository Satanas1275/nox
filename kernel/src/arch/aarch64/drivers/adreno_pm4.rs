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
    InvalidSize2d,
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

    #[cfg(feature = "rpm_gpu_zap_probe")]
    pub fn normal_mode(&mut self) -> Result<(), EncodeError> {
        self.packet7(0x66, &[0])
    }

    pub fn bin_marker(&mut self, resolve: bool) -> Result<(), EncodeError> {
        self.packet7(0x65, &[if resolve { 6 } else { 4 }])
    }

    pub fn ccu_resolve(&mut self) -> Result<(), EncodeError> {
        self.packet7(0x46, &[0x1e])
    }

    pub fn flush_resolve(&mut self, address: u64, value: u32) -> Result<(), EncodeError> {
        validate_address(address, 1)?;
        self.packet7(0x46, &[0x1a, address as u32, (address >> 32) as u32, value])
    }

    // A6xx Gallium fd6_blitter.cc emit_setup / emit_blit_fini.
    pub fn prepare_blit(&mut self) -> Result<(), EncodeError> {
        self.packet7(0x46, &[0x31])?; // CACHE_INVALIDATE
        self.packet7(0x46, &[0x18])?; // PC_CCU_INVALIDATE_DEPTH
        self.invalidate_color()?;
        self.wait_for_idle()?;
        // adreno_pm4.xml describes RM6_BLIT2DSCALE as a possible SQE no-op.
        // Set the direct render marker explicitly before programming CCU.
        self.packet7(0x65, &[1]) // RM6_DIRECT_RENDER
    }

    pub fn blit_scale(&mut self) -> Result<(), EncodeError> {
        self.packet7(0x46, &[0x3f])?; // DEBUG_LABEL
        self.packet7(0x2c, &[3])
    }

    // Linux adreno_pm4.xml CP_BLIT. Unlike SCALE, these carry two
    // explicit inclusive rectangles. Restrict both to the probe surfaces.
    pub fn blit_fill_tile(&mut self) -> Result<(), EncodeError> {
        self.blit_rect(0, 0x000f_000f)
    }

    pub fn blit_copy_strip(&mut self) -> Result<(), EncodeError> {
        self.blit_rect(1, 0x0003_000f)
    }

    fn blit_rect(&mut self, op: u32, br: u32) -> Result<(), EncodeError> {
        self.reserve(8)?;
        self.packet7(0x46, &[0x3f])?;
        self.packet7(0x2c, &[op, 0, br, 0, br])
    }

    pub fn invalidate_color(&mut self) -> Result<(), EncodeError> {
        self.packet7(0x46, &[0x19])
    }

    pub fn flush_color(&mut self, address: u64, value: u32) -> Result<(), EncodeError> {
        validate_address(address, 1)?;
        self.packet7(0x46, &[0x1d, address as u32, (address >> 32) as u32, value])
    }

    /// A6xx CACHE_FLUSH_TS. Write the supplied sequence without an IRQ.
    pub fn flush_uche(&mut self, address: u64, value: u32) -> Result<(), EncodeError> {
        validate_address(address, 1)?;
        self.packet7(0x46, &[4, address as u32, (address >> 32) as u32, value])
    }

    // Window through array pitch, followed by the STORE operation.
    pub fn snapshot_resolve(&mut self, address: u64) -> Result<(), EncodeError> {
        validate_address(address, 13)?;
        self.reserve(8)?;
        for (reg, count, dst) in [(0x88d0, 12, address), (0x88e3, 1, address + 48)] {
            self.packet7(0x3e, &[reg | (count << 18), dst as u32, (dst >> 32) as u32])?;
        }
        Ok(())
    }

    /// CP_REG_TO_MEM, 32-bit words. A2D state plus CCU and SP output settings.
    pub fn snapshot_a2d(&mut self, address: u64) -> Result<(), EncodeError> {
        validate_address(address, 16)?;
        self.reserve(32)?;
        for (reg, count, dst) in [
            (0x8c17, 4, address), (0x8405, 2, address + 16),
            (0x8c00, 2, address + 24), (0x8c2c, 4, address + 32),
            (0x8e07, 1, address + 48), (0xacc0, 1, address + 52),
            (0x80a1, 1, address + 56), (0x8800, 1, address + 60),
        ] {
            self.packet7(0x3e, &[reg | (count << 18), dst as u32, (dst >> 32) as u32])?;
        }
        Ok(())
    }

    /// Single source A6xx CP_MEM_TO_MEM, 32-bit copy without arithmetic.
    pub fn copy_word(&mut self, src: u64, dst: u64) -> Result<(), EncodeError> {
        validate_address(src, 1)?;
        validate_address(dst, 1)?;
        self.packet7(0x73, &[0, dst as u32, (dst >> 32) as u32, src as u32, (src >> 32) as u32])
    }

    pub fn where_am_i(&mut self, address: u64) -> Result<(), EncodeError> {
        validate_address(address, 1)?;
        self.packet7(0x62, &[address as u32, (address >> 32) as u32])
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

pub const RING_MIN_DWORDS: usize = 8;
pub const RING_MAX_DWORDS: usize = 1 << 20;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RingError {
    InvalidSize,
    EmptyStream,
    InvalidReadPosition,
    Full,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Submission {
    pub packet_start: u32,
    pub packet_words: u32,
    pub padding_words: u32,
    /// Value to publish to the hardware write-pointer register after the
    /// commands are visible to the GPU. This software type performs no MMIO.
    pub write_position: u32,
}

/// CPU-side storage for a power-of-two PM4 ring. One slot remains unused so
/// equal read/write positions always mean empty, including after wraparound.
pub struct Ring<'a> {
    storage: &'a mut [u32],
    read: usize,
    write: usize,
}

impl<'a> Ring<'a> {
    pub fn new(storage: &'a mut [u32]) -> Result<Self, RingError> {
        if !(RING_MIN_DWORDS..=RING_MAX_DWORDS).contains(&storage.len())
            || !storage.len().is_power_of_two()
        {
            return Err(RingError::InvalidSize);
        }
        storage.fill(type7_header(CP_NOP, 0));
        Ok(Self {
            storage,
            read: 0,
            write: 0,
        })
    }

    pub fn words(&self) -> &[u32] {
        self.storage
    }

    pub const fn read_position(&self) -> u32 {
        self.read as u32
    }

    pub const fn write_position(&self) -> u32 {
        self.write as u32
    }

    /// Accept the last hardware-completed read position. Advancing this value
    /// can only release space; command publication remains a separate step.
    pub fn update_read_position(&mut self, read: u32) -> Result<(), RingError> {
        if read as usize >= self.storage.len() {
            return Err(RingError::InvalidReadPosition);
        }
        self.read = read as usize;
        Ok(())
    }

    fn free_words(&self) -> usize {
        let used = (self.write + self.storage.len() - self.read) % self.storage.len();
        self.storage.len() - 1 - used
    }

    /// Append an encoder-produced contiguous stream without splitting it across
    /// the ring boundary. A full tail is padded with single-word CP_NOP packets.
    pub fn append(&mut self, encoder: &Encoder<'_>) -> Result<Submission, RingError> {
        let words = encoder.words();
        if words.is_empty() {
            return Err(RingError::EmptyStream);
        }
        let padding = if words.len() > self.storage.len() - self.write {
            self.storage.len() - self.write
        } else {
            0
        };
        let required = words.len().checked_add(padding).ok_or(RingError::Full)?;
        if required > self.free_words() {
            return Err(RingError::Full);
        }

        let start = if padding == 0 {
            let start = self.write;
            let end = start + words.len();
            self.storage[start..end].copy_from_slice(words);
            self.write = end % self.storage.len();
            start
        } else {
            self.storage[self.write..].fill(type7_header(CP_NOP, 0));
            self.storage[..words.len()].copy_from_slice(words);
            self.write = words.len();
            0
        };
        Ok(Submission {
            packet_start: start as u32,
            packet_words: words.len() as u32,
            padding_words: padding as u32,
            write_position: self.write as u32,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_checks_all_sixteen_words_before_encoding() {
        let mut buf = [0; 32];
        let mut e = Encoder::new(&mut buf);
        assert!(e.snapshot_a2d(u64::MAX - 59).is_err());
        assert!(e.is_empty());
        e.snapshot_a2d(0x40020680).unwrap();
        assert_eq!(e.len(), 32);
    }

    #[test]
    fn blit_rect_short_buffer_does_not_leave_a_label() {
        let mut buf = [0; 7];
        let mut e = Encoder::new(&mut buf);
        assert_eq!(e.blit_fill_tile(), Err(EncodeError::Full));
        assert_eq!(e.blit_copy_strip(), Err(EncodeError::Full));
        assert!(e.is_empty());
    }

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

    fn nops(storage: &mut [u32], count: usize) -> Encoder<'_> {
        let mut encoder = Encoder::new(storage);
        for _ in 0..count {
            encoder.nop().unwrap();
        }
        encoder
    }

    #[test]
    fn ring_validates_geometry_and_hardware_read_positions() {
        let mut too_small = [0; RING_MIN_DWORDS - 1];
        assert_eq!(Ring::new(&mut too_small).err(), Some(RingError::InvalidSize));
        let mut not_power_of_two = [0; 12];
        assert_eq!(
            Ring::new(&mut not_power_of_two).err(),
            Some(RingError::InvalidSize)
        );
        let mut too_large = vec![0; RING_MAX_DWORDS + 2];
        assert_eq!(Ring::new(&mut too_large).err(), Some(RingError::InvalidSize));

        let mut storage = [0xa5a5_a5a5; 8];
        let mut ring = Ring::new(&mut storage).unwrap();
        assert!(ring.words().iter().all(|word| *word == 0x7010_8000));
        assert_eq!(ring.read_position(), 0);
        assert_eq!(ring.write_position(), 0);
        assert_eq!(ring.update_read_position(8), Err(RingError::InvalidReadPosition));
        ring.update_read_position(7).unwrap();
        assert_eq!(ring.read_position(), 7);
    }

    #[test]
    fn ring_appends_only_the_encoded_stream_and_returns_publication_state() {
        let mut command = [0; 5];
        let mut encoder = Encoder::new(&mut command);
        encoder.memory_write(0x4000, &[0x1234_5678, 0x9abc_def0]).unwrap();
        let expected = encoder.words().to_vec();
        let mut storage = [0; 16];
        let mut ring = Ring::new(&mut storage).unwrap();
        let submission = ring.append(&encoder).unwrap();
        assert_eq!(
            submission,
            Submission {
                packet_start: 0,
                packet_words: 5,
                padding_words: 0,
                write_position: 5,
            }
        );
        assert_eq!(&ring.words()[..5], expected);
        assert_eq!(ring.write_position(), 5);
    }

    #[test]
    fn ring_rejects_an_empty_encoder_without_mutating_state() {
        let mut command = [0xa5a5_a5a5; 1];
        let encoder = Encoder::new(&mut command);
        let mut storage = [0; 8];
        let mut ring = Ring::new(&mut storage).unwrap();
        let before = ring.words().to_vec();
        assert_eq!(ring.append(&encoder), Err(RingError::EmptyStream));
        assert_eq!(ring.words(), before);
        assert_eq!(ring.write_position(), 0);
        assert_eq!(command, [0xa5a5_a5a5]);
    }

    #[test]
    fn full_ring_does_not_append_or_advance() {
        let mut command = [0; 7];
        let mut encoder = Encoder::new(&mut command);
        encoder.memory_write(0x1000, &[1, 2, 3, 4]).unwrap();
        let mut storage = [0; 8];
        let mut ring = Ring::new(&mut storage).unwrap();
        ring.append(&encoder).unwrap();
        let before = ring.words().to_vec();

        let mut nop_command = [0; 1];
        let nop = nops(&mut nop_command, 1);
        assert_eq!(ring.append(&nop), Err(RingError::Full));
        assert_eq!(ring.words(), before);
        assert_eq!(ring.write_position(), 7);
    }

    #[test]
    fn wrap_padding_preserves_packet_contiguity() {
        let mut first_command = [0; 12];
        let first = nops(&mut first_command, 12);
        let mut storage = [0; 16];
        let mut ring = Ring::new(&mut storage).unwrap();
        ring.append(&first).unwrap();
        ring.update_read_position(8).unwrap();

        let mut second_command = [0; 6];
        let mut second = Encoder::new(&mut second_command);
        second.memory_write(0x8000, &[0x11, 0x22, 0x33]).unwrap();
        let expected = second.words().to_vec();
        let submission = ring.append(&second).unwrap();
        assert_eq!(submission.packet_start, 0);
        assert_eq!(submission.packet_words, 6);
        assert_eq!(submission.padding_words, 4);
        assert_eq!(submission.write_position, 6);
        assert_eq!(&ring.words()[..6], expected);
        assert_eq!(&ring.words()[12..], &[0x7010_8000; 4]);
    }

    #[test]
    fn exact_tail_fit_does_not_add_padding() {
        let mut first_command = [0; 5];
        let first = nops(&mut first_command, 5);
        let mut storage = [0; 8];
        let mut ring = Ring::new(&mut storage).unwrap();
        ring.append(&first).unwrap();
        ring.update_read_position(5).unwrap();

        let mut second_command = [0; 3];
        let mut second = Encoder::new(&mut second_command);
        second.write_registers(0x2000, &[1, 2]).unwrap();
        let submission = ring.append(&second).unwrap();
        assert_eq!(submission.packet_start, 5);
        assert_eq!(submission.padding_words, 0);
        assert_eq!(submission.write_position, 0);
        assert_eq!(&ring.words()[5..], &[0x4020_0002, 1, 2]);
    }

    #[test]
    fn wrap_padding_is_included_in_capacity_checks() {
        let mut first_command = [0; 6];
        let first = nops(&mut first_command, 6);
        let mut storage = [0; 8];
        let mut ring = Ring::new(&mut storage).unwrap();
        ring.append(&first).unwrap();
        ring.update_read_position(4).unwrap();

        let mut second_command = [0; 4];
        let mut second = Encoder::new(&mut second_command);
        second.memory_write(0x1000, &[1]).unwrap();
        assert_eq!(ring.append(&second), Err(RingError::Full));
        assert_eq!(ring.write_position(), 6);
    }

    #[test]
    fn largest_possible_stream_leaves_the_empty_marker_slot() {
        let mut command = [0; 7];
        let stream = nops(&mut command, 7);
        let mut storage = [0; 8];
        let mut ring = Ring::new(&mut storage).unwrap();
        let submission = ring.append(&stream).unwrap();
        assert_eq!(submission.packet_words, 7);
        assert_eq!(submission.write_position, 7);
        ring.update_read_position(7).unwrap();
        assert_eq!(ring.read_position(), ring.write_position());
    }
}
