//! Topaz AP -> ADSP, private SMEM item 429. Construct in local memory only.
//! Publishing needs the SMEM hardware lock, barriers and APCS doorbell 10.
const HEADER: usize = 16;
const PAYLOAD: usize = 20 + 16 * 20;
const ALIGNED: usize = (PAYLOAD + 7) & !7;
pub const BYTES: usize = HEADER + ALIGNED;

/// Prepare the item for a fresh partition slot. No negotiated SSR support yet.
/// A live publisher must publish the version after the other fields.
pub fn master_item(free: usize, peer_version: u8) -> Option<[u8; BYTES]> {
    if free < BYTES || peer_version > 2 {
        return None;
    }
    let mut item = [0; BYTES];
    item[..2].copy_from_slice(&0xa5a5u16.to_le_bytes());
    item[2..4].copy_from_slice(&429u16.to_le_bytes());
    item[4..8].copy_from_slice(&(ALIGNED as u32).to_le_bytes());
    item[8..10].copy_from_slice(&((ALIGNED - PAYLOAD) as u16).to_le_bytes());
    let data = &mut item[HEADER..];
    data[..4].copy_from_slice(b"$SMP");
    data[10..12].copy_from_slice(&2u16.to_le_bytes());
    data[12..14].copy_from_slice(&16u16.to_le_bytes());
    data[20..33].copy_from_slice(b"master-kernel");
    data[14..16].copy_from_slice(&1u16.to_le_bytes());
    data[4] = if peer_version == 0 { 2 } else { peer_version };
    Some(item)
}

/// Report only a new READY edge. A fatal signal always wins.
#[derive(Debug, PartialEq)]
pub enum Startup {
    Waiting,
    Fatal,
    Ready,
    TimedOut,
}
pub struct ReadyWait {
    previous: Option<u32>,
    start: u64,
}
impl ReadyWait {
    pub fn new(start: u64, previous: Option<u32>) -> Self {
        Self { previous, start }
    }
    pub fn sample(&mut self, now: u64, level: Option<u32>) -> Startup {
        if level.is_some_and(|v| v & 1 != 0) {
            return Startup::Fatal;
        }
        if now.wrapping_sub(self.start) >= 5000 {
            return Startup::TimedOut;
        }
        if let Some(v) = level {
            let old = self.previous.replace(v).unwrap_or(0);
            if v & !old & 2 != 0 {
                return Startup::Ready;
            }
        }
        Startup::Waiting
    }
}
#[test]
fn ready_requires_transition_and_respects_deadline() {
    use Startup::*;
    let mut wait = ReadyWait::new(10, Some(2));
    assert_eq!(wait.sample(15, None), Waiting);
    assert_eq!(wait.sample(20, Some(6)), Waiting);
    assert_eq!(wait.sample(21, Some(4)), Waiting);
    assert_eq!(wait.sample(22, Some(6)), Ready);
    assert_eq!(ReadyWait::new(0, None).sample(1, Some(3)), Fatal);
    assert_eq!(ReadyWait::new(0, None).sample(5000, Some(2)), TimedOut);
    assert_eq!(ReadyWait::new(0, None).sample(4999, Some(2)), Ready);
}
