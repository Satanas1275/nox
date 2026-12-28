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

// SM6225 SMEM hwlock 3, TCSR stride 4 KiB, AP owner 1.
const LOCK: u64 = 0x0034_3000;
const IPC: u64 = 0x0f11_1008;
trait Port {
    fn read(&self, address: u64) -> u32;
    fn write(&mut self, address: u64, value: u32);
    fn barrier(&self);
}

fn create(io: &mut impl Port) -> Result<(), &'static str> {
    if io.read(LOCK) != 0 {
        return Err("Verrou occupe");
    }
    io.write(LOCK, 1);
    io.barrier();
    if io.read(LOCK) != 1 {
        return Err("Verrou refuse");
    }
    let result = append_locked(io);
    io.barrier();
    if io.read(LOCK) != 1 {
        return Err("Verrou perdu");
    }
    io.write(LOCK, 0);
    io.barrier();
    result?;
    io.write(IPC, 1 << 10);
    io.barrier();
    Ok(())
}

fn append_locked(io: &mut impl Port) -> Result<(), &'static str> {
    let edge = super::link(|a| io.read(a), 2)
        .ok()
        .flatten()
        .ok_or("SMEM invalide")?;
    if edge.smp_out.is_some() {
        return Err("Entree existante");
    }
    // Only the observed cold Topaz layout, without a cached allocation.
    let base = edge.partition;
    if edge.items != 2
        || edge.bytes != [32, 16384, 0]
        || edge.desc.is_none()
        || edge.end != 16480
        || edge.free != 180128
        || io.read(base + 8) != 196608
    {
        return Err("Disposition SMEM inconnue");
    }
    let data = master_item(edge.free as usize, 0).ok_or("Place insuffisante")?;
    let at = base + u64::from(edge.end);
    let unchanged = |p: &dyn Port| {
        p.read(LOCK) == 1
            && p.read(base + 12) == edge.end
            && p.read(base + 16) == edge.end + edge.free
    };
    if !unchanged(io) {
        return Err("SMEM modifiee");
    }
    // Prepare invisible storage. Version word is valid last.
    let version = at + HEADER as u64 + 4;
    io.write(version, 0);
    for (i, word) in data.chunks_exact(4).enumerate() {
        let address = at + 4 * i as u64;
        if address != version {
            io.write(address, u32::from_le_bytes(word.try_into().unwrap()));
        }
    }
    io.barrier();
    io.write(version, 2);
    io.barrier();
    for (i, word) in data.chunks_exact(4).enumerate() {
        if io.read(at + 4 * i as u64).to_le_bytes() != word {
            return Err("Relecture SMP2P KO");
        }
    }
    if !unchanged(io) {
        return Err("SMEM modifiee");
    }
    io.barrier();
    io.write(base + 12, edge.end + BYTES as u32);
    io.barrier();
    let after = super::link(|a| io.read(a), 2)
        .ok()
        .flatten()
        .ok_or("Publication KO")?;
    if after.smp_out != Some(at + HEADER as u64) || after.free + BYTES as u32 != edge.free {
        return Err("Publication KO");
    }
    Ok(())
}

#[cfg(not(test))]
pub fn publish() -> &'static str {
    use crate::arch::aarch64::registers::mmio;
    struct Hardware;
    impl Port for Hardware {
        fn read(&self, a: u64) -> u32 {
            mmio::read32(a)
        }
        fn write(&mut self, a: u64, v: u32) {
            mmio::write32(a, v)
        }
        fn barrier(&self) {
            unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) }
        }
    }
    match create(&mut Hardware) {
        Ok(()) => "SMP2P publie",
        Err(e) => e,
    }
}

#[cfg(test)]
mod tests {
    use super::super::{SMEM, TOC};
    use super::*;
    const BASE: u64 = SMEM + 4096;
    const AT: u64 = BASE + 16480;
    #[derive(Default)]
    struct Fake {
        mem: std::collections::BTreeMap<u64, u32>,
        writes: Vec<(u64, u32)>,
        corrupt: bool,
    }
    impl Port for Fake {
        fn read(&self, a: u64) -> u32 {
            if self.corrupt && a == AT + 40 {
                return 1;
            }
            self.mem.get(&a).copied().unwrap_or(0)
        }
        fn write(&mut self, a: u64, v: u32) {
            if a == IPC {
                assert_eq!(self.read(LOCK), 0);
                assert_eq!(self.read(BASE + 12), 16840);
            } else if a != LOCK {
                assert_eq!(self.read(LOCK), 1);
                assert!(a == BASE + 12 || (AT..AT + 360).contains(&a));
            }
            self.mem.insert(a, v);
            self.writes.push((a, v));
        }
        fn barrier(&self) {}
    }
    fn cold() -> Fake {
        let mut f = Fake::default();
        for (addr, v) in [
            (SMEM + TOC, u32::from_le_bytes(*b"$TOC")),
            (SMEM + TOC + 4, 1),
            (SMEM + TOC + 8, 1),
            (SMEM + TOC + 32, 4096),
            (SMEM + TOC + 36, 196608),
            (SMEM + TOC + 44, 2 << 16),
            (BASE, u32::from_le_bytes(*b"$PRT")),
            (BASE + 4, 2 << 16),
            (BASE + 8, 196608),
            (BASE + 12, 16480),
            (BASE + 16, 196608),
            (BASE + 32, (478 << 16) | 0xa5a5),
            (BASE + 36, 32),
            (BASE + 80, (479 << 16) | 0xa5a5),
            (BASE + 84, 16384),
        ] {
            f.mem.insert(addr, v);
        }
        f
    }
    #[test]
    fn publish_once_and_unlock_before_doorbell() {
        let mut f = cold();
        assert_eq!(create(&mut f), Ok(()));
        assert_eq!(f.writes.last(), Some(&(IPC, 1024)));
        assert_eq!(f.read(BASE + 16) - f.read(BASE + 12), 179768);
        f.writes.clear();
        assert!(create(&mut f).is_err());
        assert_eq!(f.writes, [(LOCK, 1), (LOCK, 0)]);
    }
    #[test]
    fn fail_closed_without_kick() {
        for (a, v) in [
            (LOCK, 1),
            (LOCK, 3),
            (BASE + 16, 16480),
            (BASE + 4, 1),
            (BASE + 84, 16380),
        ] {
            let mut f = cold();
            f.mem.insert(a, v);
            assert!(create(&mut f).is_err());
            assert!(f.writes.iter().all(|(a, _)| *a == LOCK));
            if a == LOCK {
                assert!(f.writes.is_empty())
            } else {
                assert_eq!(f.read(LOCK), 0)
            }
        }
        let mut f = cold();
        f.corrupt = true;
        assert!(create(&mut f).is_err());
        assert_eq!(f.read(BASE + 12), 16480);
        assert_eq!(f.read(LOCK), 0);
        assert_eq!(f.read(IPC), 0);
    }
}
