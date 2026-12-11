//! Pure circular-FIFO and unfragmented GLINK TX_DATA planning for Topaz RPM.
//!
//! No function reads or writes MMIO, advances a hardware FIFO or kicks a
//! doorbell. A future executor must first pass the read-only inventory and the
//! separate handshake state machine, then apply these offsets with bounded I/O.

pub const CMD_TX_DATA: u16 = 9;
pub const CMD_TX_DATA_CONT: u16 = 12;
pub const RPM_LOCAL_CHANNEL_ID: u16 = 1;
pub const RPM_INTENT_ID: u32 = 0;
pub const MAX_RPM_REQUEST_WORDS: usize = 11;
pub const MAX_TX_DATA_WORDS: usize = 16;
pub const MAX_RX_CHUNK_BYTES: usize = 256;
pub const MAX_RX_DATA_WORDS: usize = ((16 + MAX_RX_CHUNK_BYTES + 7) & !7) / 4;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RingError {
    InvalidSize(u32),
    InvalidOffset(u32),
    InvalidLength(u32),
    Full,
    Incomplete,
}

fn validate_ring(size: u32, tail: u32, head: u32) -> Result<(), RingError> {
    if size < 8 || size & 7 != 0 {
        return Err(RingError::InvalidSize(size));
    }
    if tail >= size || tail & 3 != 0 {
        return Err(RingError::InvalidOffset(tail));
    }
    if head >= size || head & 3 != 0 {
        return Err(RingError::InvalidOffset(head));
    }
    Ok(())
}

/// AP2R free bytes. One empty byte-equivalent slot is reserved by requiring
/// avail > frame_len at reservation time, exactly as the reference transport.
pub fn tx_available(size: u32, tail: u32, head: u32) -> Result<u32, RingError> {
    validate_ring(size, tail, head)?;
    Ok(if tail <= head {
        size - head + tail
    } else {
        tail - head
    })
}

/// R2AP readable bytes, from the local consumer tail to the remote head.
pub fn rx_available(size: u32, tail: u32, head: u32) -> Result<u32, RingError> {
    validate_ring(size, tail, head)?;
    Ok(if head >= tail {
        head - tail
    } else {
        size - tail + head
    })
}

fn advance(size: u32, offset: u32, length: u32) -> u32 {
    ((offset as u64 + length as u64) % size as u64) as u32
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TxReservation {
    pub available: u32,
    pub new_head: u32,
}

/// Reserve one complete, aligned frame without changing any hardware head.
pub fn reserve_tx(
    size: u32,
    tail: u32,
    head: u32,
    frame_len: u32,
) -> Result<TxReservation, RingError> {
    let available = tx_available(size, tail, head)?;
    if frame_len == 0 || frame_len & 7 != 0 || frame_len > size {
        return Err(RingError::InvalidLength(frame_len));
    }
    if available <= frame_len {
        return Err(RingError::Full);
    }
    Ok(TxReservation {
        available,
        new_head: advance(size, head, frame_len),
    })
}

/// Validate consumption of exactly one complete frame and compute the new RX
/// tail. Unknown or malformed frames must not be passed here to be purged.
pub fn consume_rx(
    size: u32,
    tail: u32,
    head: u32,
    frame_len: u32,
) -> Result<u32, RingError> {
    let available = rx_available(size, tail, head)?;
    if frame_len == 0 || frame_len & 7 != 0 || frame_len > size {
        return Err(RingError::InvalidLength(frame_len));
    }
    if frame_len > available {
        return Err(RingError::Incomplete);
    }
    Ok(advance(size, tail, frame_len))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Segments {
    pub first_offset: u32,
    pub first_len: u32,
    pub second_offset: u32,
    pub second_len: u32,
}

/// Split a word-copy into at most two contiguous FIFO data-area segments.
pub fn segments(size: u32, offset: u32, length: u32) -> Result<Segments, RingError> {
    if size < 8 || size & 7 != 0 {
        return Err(RingError::InvalidSize(size));
    }
    if offset >= size || offset & 3 != 0 {
        return Err(RingError::InvalidOffset(offset));
    }
    if length == 0 || length & 3 != 0 || length > size {
        return Err(RingError::InvalidLength(length));
    }
    let first_len = length.min(size - offset);
    Ok(Segments {
        first_offset: offset,
        first_len,
        second_offset: 0,
        second_len: length - first_len,
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DataError {
    WrongCommand(u16),
    ContinuationUnsupported,
    WrongRemoteChannel { expected: u16, observed: u16 },
    InvalidRequestWords(usize),
    EmptyChunk,
    ChunkTooLarge(usize),
    UnalignedChunk(u32),
    Fragmented(u32),
    WrongLength { expected: usize, observed: usize },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TxDataFrame {
    words: [u32; MAX_TX_DATA_WORDS],
    word_count: usize,
}

impl TxDataFrame {
    pub fn as_words(&self) -> &[u32] {
        &self.words[..self.word_count]
    }

    pub const fn fifo_byte_len(&self) -> usize {
        self.word_count * 4
    }
}

/// Wrap one already encoded 40/44-byte RPM request in the single-fragment
/// intent-zero TX_DATA form used by the Topaz reference. The 44-byte request
/// gets four zero padding bytes outside its chunk, making its FIFO frame 64 bytes.
pub fn encode_tx_data(rpm_request: &[u32]) -> Result<TxDataFrame, DataError> {
    if rpm_request.len() != 10 && rpm_request.len() != MAX_RPM_REQUEST_WORDS {
        return Err(DataError::InvalidRequestWords(rpm_request.len()));
    }
    let chunk_bytes = rpm_request.len() * 4;
    let fifo_bytes = (16 + chunk_bytes + 7) & !7;
    let mut words = [0; MAX_TX_DATA_WORDS];
    words[0] = CMD_TX_DATA as u32 | ((RPM_LOCAL_CHANNEL_ID as u32) << 16);
    words[1] = RPM_INTENT_ID;
    words[2] = chunk_bytes as u32;
    words[3] = 0;
    words[4..4 + rpm_request.len()].copy_from_slice(rpm_request);
    Ok(TxDataFrame {
        words,
        word_count: fifo_bytes / 4,
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RxDataFrame {
    remote_channel_id: u16,
    intent_id: u32,
    chunk: [u8; MAX_RX_CHUNK_BYTES],
    chunk_len: usize,
    fifo_byte_len: usize,
}

impl RxDataFrame {
    pub const fn remote_channel_id(&self) -> u16 {
        self.remote_channel_id
    }

    pub const fn intent_id(&self) -> u32 {
        self.intent_id
    }

    pub fn chunk(&self) -> &[u8] {
        &self.chunk[..self.chunk_len]
    }

    pub const fn fifo_byte_len(&self) -> usize {
        self.fifo_byte_len
    }
}

/// Validate a four-word data header and return its complete aligned FIFO size.
/// This bounded length check lets an executor size its read before copying the
/// chunk; it does not consume RX or validate the remote channel or RPM payload.
pub fn tx_data_frame_len(header: &[u32; 4]) -> Result<usize, DataError> {
    let command = header[0] as u16;
    if command == CMD_TX_DATA_CONT {
        return Err(DataError::ContinuationUnsupported);
    }
    if command != CMD_TX_DATA {
        return Err(DataError::WrongCommand(command));
    }
    let chunk_len = header[2] as usize;
    if chunk_len == 0 {
        return Err(DataError::EmptyChunk);
    }
    if chunk_len > MAX_RX_CHUNK_BYTES {
        return Err(DataError::ChunkTooLarge(chunk_len));
    }
    if chunk_len & 3 != 0 {
        return Err(DataError::UnalignedChunk(header[2]));
    }
    if header[3] != 0 {
        return Err(DataError::Fragmented(header[3]));
    }
    Ok((16 + chunk_len + 7) & !7)
}

/// Decode exactly one unfragmented RX data frame. The returned chunk excludes
/// FIFO alignment padding. Fragmentation is rejected rather than partially
/// acknowledged; no RX tail advancement is implied by this pure decode.
pub fn decode_tx_data(
    words: &[u32],
    expected_remote_channel_id: u16,
) -> Result<RxDataFrame, DataError> {
    if words.len() < 4 {
        return Err(DataError::WrongLength {
            expected: 16,
            observed: words.len() * 4,
        });
    }
    let fifo_byte_len = tx_data_frame_len(&[words[0], words[1], words[2], words[3]])?;
    if words.len() * 4 != fifo_byte_len {
        return Err(DataError::WrongLength {
            expected: fifo_byte_len,
            observed: words.len() * 4,
        });
    }
    let remote_channel_id = (words[0] >> 16) as u16;
    if remote_channel_id != expected_remote_channel_id {
        return Err(DataError::WrongRemoteChannel {
            expected: expected_remote_channel_id,
            observed: remote_channel_id,
        });
    }
    let chunk_len = words[2] as usize;
    let mut chunk = [0; MAX_RX_CHUNK_BYTES];
    for (index, byte) in chunk.iter_mut().take(chunk_len).enumerate() {
        *byte = (words[4 + index / 4] >> ((index % 4) * 8)) as u8;
    }
    Ok(RxDataFrame {
        remote_channel_id,
        intent_id: words[1],
        chunk,
        chunk_len,
        fifo_byte_len,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tx_and_rx_available_handle_empty_full_and_wrapped_rings() {
        assert_eq!(tx_available(64, 0, 0), Ok(64));
        assert_eq!(tx_available(64, 16, 48), Ok(32));
        assert_eq!(tx_available(64, 48, 16), Ok(32));
        assert_eq!(rx_available(64, 0, 0), Ok(0));
        assert_eq!(rx_available(64, 48, 16), Ok(32));
        assert_eq!(rx_available(64, 16, 48), Ok(32));
    }

    #[test]
    fn invalid_ring_sizes_offsets_and_lengths_are_rejected() {
        assert_eq!(tx_available(12, 0, 0), Err(RingError::InvalidSize(12)));
        assert_eq!(tx_available(64, 64, 0), Err(RingError::InvalidOffset(64)));
        assert_eq!(rx_available(64, 0, 2), Err(RingError::InvalidOffset(2)));
        assert_eq!(reserve_tx(64, 0, 0, 4), Err(RingError::InvalidLength(4)));
        assert_eq!(consume_rx(64, 0, 0, 72), Err(RingError::InvalidLength(72)));
    }

    #[test]
    fn tx_requires_one_free_slot_and_wraps_the_new_head() {
        assert_eq!(reserve_tx(64, 0, 0, 64), Err(RingError::Full));
        assert_eq!(
            reserve_tx(64, 0, 0, 56),
            Ok(TxReservation {
                available: 64,
                new_head: 56,
            })
        );
        assert_eq!(
            reserve_tx(64, 32, 56, 16),
            Ok(TxReservation {
                available: 40,
                new_head: 8,
            })
        );
    }

    #[test]
    fn rx_consumes_only_complete_aligned_frames() {
        assert_eq!(consume_rx(64, 0, 8, 16), Err(RingError::Incomplete));
        assert_eq!(consume_rx(64, 56, 16, 24), Ok(16));
        assert_eq!(consume_rx(64, 16, 48, 8), Ok(24));
    }

    #[test]
    fn copy_segments_describe_wrap_without_touching_memory() {
        assert_eq!(
            segments(64, 48, 24),
            Ok(Segments {
                first_offset: 48,
                first_len: 16,
                second_offset: 0,
                second_len: 8,
            })
        );
        assert_eq!(
            segments(64, 8, 16),
            Ok(Segments {
                first_offset: 8,
                first_len: 16,
                second_offset: 0,
                second_len: 0,
            })
        );
    }

    fn request(word_count: usize) -> [u32; MAX_RPM_REQUEST_WORDS] {
        let mut request = [0; MAX_RPM_REQUEST_WORDS];
        for (index, word) in request.iter_mut().enumerate() {
            *word = 0x100 + index as u32;
        }
        request[10] = 0x10a;
        assert!(word_count == 10 || word_count == 11);
        request
    }

    #[test]
    fn u32_request_tx_data_is_exactly_56_fifo_bytes() {
        let request = request(10);
        let frame = encode_tx_data(&request[..10]).unwrap();
        assert_eq!(frame.fifo_byte_len(), 56);
        assert_eq!(&frame.as_words()[..4], &[0x0001_0009, 0, 40, 0]);
        assert_eq!(&frame.as_words()[4..], &request[..10]);
    }

    #[test]
    fn u64_request_chunk_and_fifo_padding_lengths_stay_distinct() {
        let request = request(11);
        let frame = encode_tx_data(&request[..11]).unwrap();
        assert_eq!(frame.fifo_byte_len(), 64);
        assert_eq!(&frame.as_words()[..4], &[0x0001_0009, 0, 44, 0]);
        assert_eq!(&frame.as_words()[4..15], &request[..11]);
        assert_eq!(frame.as_words()[15], 0);
    }

    #[test]
    fn tx_data_wrap_round_trip_excludes_padding() {
        let request = request(11);
        let tx = encode_tx_data(&request[..11]).unwrap();
        let rx = decode_tx_data(tx.as_words(), RPM_LOCAL_CHANNEL_ID).unwrap();
        assert_eq!(rx.remote_channel_id(), RPM_LOCAL_CHANNEL_ID);
        assert_eq!(rx.intent_id(), 0);
        assert_eq!(rx.fifo_byte_len(), 64);
        assert_eq!(rx.chunk().len(), 44);
        for (index, word) in request.iter().enumerate() {
            let offset = index * 4;
            assert_eq!(&rx.chunk()[offset..offset + 4], &word.to_le_bytes());
        }
    }

    #[test]
    fn rx_rejects_continuations_wrong_channels_and_fragments() {
        let request = request(10);
        let frame = encode_tx_data(&request[..10]).unwrap();
        let mut continuation = frame;
        continuation.words[0] =
            (continuation.words[0] & !0xffff) | CMD_TX_DATA_CONT as u32;
        assert_eq!(
            decode_tx_data(continuation.as_words(), 1),
            Err(DataError::ContinuationUnsupported)
        );
        assert_eq!(
            decode_tx_data(frame.as_words(), 7),
            Err(DataError::WrongRemoteChannel {
                expected: 7,
                observed: 1,
            })
        );
        let mut fragmented = frame;
        fragmented.words[3] = 4;
        assert_eq!(
            decode_tx_data(fragmented.as_words(), 1),
            Err(DataError::Fragmented(4))
        );
    }

    #[test]
    fn rx_rejects_bad_chunk_sizes_and_frame_lengths() {
        let request = request(10);
        let frame = encode_tx_data(&request[..10]).unwrap();
        assert_eq!(
            decode_tx_data(&frame.as_words()[..3], 1),
            Err(DataError::WrongLength {
                expected: 16,
                observed: 12,
            })
        );
        let mut empty = frame;
        empty.words[2] = 0;
        assert_eq!(decode_tx_data(empty.as_words(), 1), Err(DataError::EmptyChunk));
        let mut large = frame;
        large.words[2] = 260;
        assert_eq!(decode_tx_data(large.as_words(), 1), Err(DataError::ChunkTooLarge(260)));
        let mut unaligned = frame;
        unaligned.words[2] = 41;
        assert_eq!(
            decode_tx_data(unaligned.as_words(), 1),
            Err(DataError::UnalignedChunk(41))
        );
        assert_eq!(
            decode_tx_data(&frame.as_words()[..13], 1),
            Err(DataError::WrongLength {
                expected: 56,
                observed: 52,
            })
        );
    }

    #[test]
    fn rx_header_length_is_bounded_before_a_chunk_copy() {
        let request = request(11);
        let frame = encode_tx_data(&request[..11]).unwrap();
        assert_eq!(
            tx_data_frame_len(&[
                frame.words[0],
                frame.words[1],
                frame.words[2],
                frame.words[3],
            ]),
            Ok(64)
        );
        let maximum = [CMD_TX_DATA as u32, 0, MAX_RX_CHUNK_BYTES as u32, 0];
        assert_eq!(tx_data_frame_len(&maximum), Ok(MAX_RX_DATA_WORDS * 4));
        assert_eq!(
            tx_data_frame_len(&[CMD_TX_DATA as u32, 0, u32::MAX, 0]),
            Err(DataError::ChunkTooLarge(u32::MAX as usize))
        );
    }

    #[test]
    fn tx_only_accepts_the_two_known_rpm_request_sizes() {
        let request = request(11);
        assert_eq!(
            encode_tx_data(&request[..9]),
            Err(DataError::InvalidRequestWords(9))
        );
        assert_eq!(
            encode_tx_data(&request[..11]),
            Ok(encode_tx_data(&request[..11]).unwrap())
        );
    }
}
