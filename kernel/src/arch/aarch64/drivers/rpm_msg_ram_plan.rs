//! Pure, bounded decoder for the SM6225 RPM GLINK message-RAM layout.
//!
//! The caller supplies aligned word reads. This module performs no MMIO and
//! never starts GLINK, writes a FIFO, requests a resource or kicks a doorbell.
//! A used FIFO is reported, not treated as permission for a second handshake.

pub const MESSAGE_RAM_BYTES: u64 = 0x7000;
pub const TOC_BYTES: u64 = 256;
pub const TOC_OFFSET: u64 = MESSAGE_RAM_BYTES - TOC_BYTES;
pub const TOC_MAGIC: u32 = 0x6772_7430; // "grt0"
pub const FIFO_AP2R: u32 = 0x6170_3272; // "ap2r"
pub const FIFO_R2AP: u32 = 0x7232_6170; // "r2ap"
pub const MAX_TOC_ENTRIES: u32 = (TOC_BYTES as u32 - 8) / 12;
pub const MAX_READS: u32 = 2 + MAX_TOC_ENTRIES * 3 + 4;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FifoKind {
    ApToRpm,
    RpmToAp,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FifoSnapshot {
    pub offset: u64,
    pub size: u64,
    pub tail: u32,
    pub head: u32,
}

impl FifoSnapshot {
    /// A second handshake is only considered on completely untouched FIFOs.
    pub const fn untouched(&self) -> bool {
        self.tail == 0 && self.head == 0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Snapshot {
    pub declared_entries: u32,
    pub tx: FifoSnapshot,
    pub rx: FifoSnapshot,
}

impl Snapshot {
    pub const fn untouched(&self) -> bool {
        self.tx.untouched() && self.rx.untouched()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProbeError {
    BadMagic(u32),
    TooManyEntries(u32),
    InvalidFifo {
        kind: FifoKind,
        offset: u64,
        size: u64,
    },
    DuplicateFifo(FifoKind),
    MissingFifo(FifoKind),
}

/// Decode at most 20 TOC entries and read only the two validated FIFO headers.
/// Successful decoding uses at most 66 supplied reads, all within 0x7000 bytes.
pub fn decode<F>(mut read: F) -> Result<Snapshot, ProbeError>
where
    F: FnMut(u64) -> u32,
{
    let magic = read(TOC_OFFSET);
    if magic != TOC_MAGIC {
        return Err(ProbeError::BadMagic(magic));
    }
    let declared_entries = read(TOC_OFFSET + 4);
    if declared_entries > MAX_TOC_ENTRIES {
        return Err(ProbeError::TooManyEntries(declared_entries));
    }

    let mut tx = None;
    let mut rx = None;
    for index in 0..declared_entries as u64 {
        let entry = TOC_OFFSET + 8 + index * 12;
        let id = read(entry);
        let offset = read(entry + 4) as u64;
        let size = read(entry + 8) as u64;
        let kind = match id {
            FIFO_AP2R => FifoKind::ApToRpm,
            FIFO_R2AP => FifoKind::RpmToAp,
            _ => continue,
        };
        let slot = match kind {
            FifoKind::ApToRpm => &mut tx,
            FifoKind::RpmToAp => &mut rx,
        };
        if slot.is_some() {
            return Err(ProbeError::DuplicateFifo(kind));
        }
        let valid = offset & 3 == 0
            && size >= 8
            && size & 3 == 0
            && offset
                .checked_add(8)
                .and_then(|header_end| header_end.checked_add(size))
                .is_some_and(|end| end <= MESSAGE_RAM_BYTES);
        if !valid {
            return Err(ProbeError::InvalidFifo { kind, offset, size });
        }
        *slot = Some(FifoSnapshot {
            offset,
            size,
            tail: read(offset),
            head: read(offset + 4),
        });
    }

    Ok(Snapshot {
        declared_entries,
        tx: tx.ok_or(ProbeError::MissingFifo(FifoKind::ApToRpm))?,
        rx: rx.ok_or(ProbeError::MissingFifo(FifoKind::RpmToAp))?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORDS: usize = MESSAGE_RAM_BYTES as usize / 4;

    fn put(words: &mut [u32; WORDS], offset: u64, value: u32) {
        words[offset as usize / 4] = value;
    }

    fn entry(words: &mut [u32; WORDS], index: u64, id: u32, offset: u32, size: u32) {
        let at = TOC_OFFSET + 8 + index * 12;
        put(words, at, id);
        put(words, at + 4, offset);
        put(words, at + 8, size);
    }

    fn valid_words() -> [u32; WORDS] {
        let mut words = [0; WORDS];
        put(&mut words, TOC_OFFSET, TOC_MAGIC);
        put(&mut words, TOC_OFFSET + 4, 3);
        entry(&mut words, 0, 0xdead_beef, 0x5000, 0x100);
        entry(&mut words, 1, FIFO_AP2R, 0x1000, 0x1000);
        entry(&mut words, 2, FIFO_R2AP, 0x3000, 0x1000);
        words
    }

    #[test]
    fn layout_constants_match_the_rpm_glink_reference() {
        assert_eq!(TOC_OFFSET, 0x6f00);
        assert_eq!(MAX_TOC_ENTRIES, 20);
        assert_eq!(MAX_READS, 66);
        assert_eq!(FIFO_AP2R, u32::from_be_bytes(*b"ap2r"));
        assert_eq!(FIFO_R2AP, u32::from_be_bytes(*b"r2ap"));
    }

    #[test]
    fn valid_toc_reads_only_bounded_headers() {
        let words = valid_words();
        let mut reads = 0;
        let snapshot = decode(|offset| {
            reads += 1;
            assert!(offset < MESSAGE_RAM_BYTES);
            assert_eq!(offset & 3, 0);
            words[offset as usize / 4]
        })
        .unwrap();
        assert_eq!(reads, 15);
        assert_eq!(snapshot.declared_entries, 3);
        assert_eq!(snapshot.tx.offset, 0x1000);
        assert_eq!(snapshot.rx.offset, 0x3000);
        assert!(snapshot.untouched());
    }

    #[test]
    fn maximum_toc_never_exceeds_66_reads() {
        let mut words = valid_words();
        put(&mut words, TOC_OFFSET + 4, MAX_TOC_ENTRIES);
        let mut reads = 0;
        decode(|offset| {
            reads += 1;
            words[offset as usize / 4]
        })
        .unwrap();
        assert_eq!(reads, MAX_READS);
    }

    #[test]
    fn bad_magic_and_excess_count_stop_before_entry_reads() {
        let mut words = [0; WORDS];
        let mut reads = 0;
        assert_eq!(
            decode(|offset| {
                reads += 1;
                words[offset as usize / 4]
            }),
            Err(ProbeError::BadMagic(0))
        );
        assert_eq!(reads, 1);

        put(&mut words, TOC_OFFSET, TOC_MAGIC);
        put(&mut words, TOC_OFFSET + 4, MAX_TOC_ENTRIES + 1);
        reads = 0;
        assert_eq!(
            decode(|offset| {
                reads += 1;
                words[offset as usize / 4]
            }),
            Err(ProbeError::TooManyEntries(21))
        );
        assert_eq!(reads, 2);
    }

    #[test]
    fn invalid_matching_fifo_is_rejected_before_its_header_is_read() {
        let mut words = valid_words();
        entry(&mut words, 1, FIFO_AP2R, 0x6ff8, 0x100);
        assert_eq!(
            decode(|offset| words[offset as usize / 4]),
            Err(ProbeError::InvalidFifo {
                kind: FifoKind::ApToRpm,
                offset: 0x6ff8,
                size: 0x100,
            })
        );
    }

    #[test]
    fn unrelated_entries_do_not_need_fifo_layouts() {
        let mut words = valid_words();
        entry(&mut words, 0, 0xdead_beef, u32::MAX, u32::MAX);
        assert!(decode(|offset| words[offset as usize / 4]).is_ok());
    }

    #[test]
    fn duplicate_and_missing_fifos_are_explicit_errors() {
        let mut words = valid_words();
        entry(&mut words, 2, FIFO_AP2R, 0x3000, 0x1000);
        assert_eq!(
            decode(|offset| words[offset as usize / 4]),
            Err(ProbeError::DuplicateFifo(FifoKind::ApToRpm))
        );

        let mut words = valid_words();
        entry(&mut words, 2, 0xdead_beef, 0x3000, 0x1000);
        assert_eq!(
            decode(|offset| words[offset as usize / 4]),
            Err(ProbeError::MissingFifo(FifoKind::RpmToAp))
        );
    }

    #[test]
    fn any_used_fifo_blocks_the_untouched_verdict() {
        let mut words = valid_words();
        put(&mut words, 0x1000, 0);
        put(&mut words, 0x1004, 8);
        let snapshot = decode(|offset| words[offset as usize / 4]).unwrap();
        assert!(snapshot.rx.untouched());
        assert!(!snapshot.tx.untouched());
        assert!(!snapshot.untouched());
    }
}
