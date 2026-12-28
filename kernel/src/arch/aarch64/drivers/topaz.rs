//! SM6225 inventory. Layouts from Linux sm6225.dtsi, tsens-v2.c,
//! soc/qcom/smem.c and rpmsg/qcom_glink_smem.c. Only the explicit desktop SMP2P action takes the SMEM lock.
const SROT: u64 = 0x04410000;
const TM: u64 = SROT + 4096;
const SMEM: u64 = 0x46000000;
const TOC: u64 = 0x200000 - 4096;
const ZONES: [&str; 16] = [
    "MAPSS", "CDSP-HVX", "WLAN", "CAMERA", "VIDEO", "MODEM1", "CPU4", "CPU5", "CPU6", "CPU7",
    "CPU45", "CPU67", "CPU0123", "MODEM0", "DISPLAY", "GPU",
];

#[derive(Debug, PartialEq)]
enum Error {
    Version,
    Disabled,
    RawCode,
    Changed,
    Table,
    Bounds,
    Header,
    Entry,
    Duplicate,
}
fn temperatures(read: impl Fn(u64) -> u32) -> Result<[Option<i16>; 16], Error> {
    if read(SROT) >> 28 != 2 {
        return Err(Error::Version);
    }
    let ctrl = read(SROT + 4);
    if ctrl & 3 != 1 {
        return Err(Error::Disabled);
    }
    if ctrl & (1 << 21) == 0 {
        return Err(Error::RawCode);
    }
    // Linux tsens_read_temp uses per-channel VALID on v2. TRDY gates v0 only.
    let values = core::array::from_fn(|i| {
        if ctrl & (8 << i) == 0 {
            return None;
        }
        let mut v = 0;
        for _ in 0..3 {
            v = read(TM + 0xa0 + 4 * i as u64);
            if v & (1 << 21) != 0 {
                break;
            }
        }
        // Keep invalid readings out of telemetry even if the raw code repeats.
        let t = ((v << 20) as i32 >> 20) as i16;
        (v & (1 << 21) != 0 && (-400..=1500).contains(&t)).then_some(t)
    });
    if read(SROT + 4) != ctrl {
        return Err(Error::Changed);
    }
    Ok(values)
}

#[derive(Default, Debug, PartialEq)]
struct Link {
    desc: Option<u64>,
    smp_in: Option<u64>,
    smp_out: Option<u64>,
    partition: u64,
    end: u32,
    free: u32,
    items: u32,
    bytes: [u32; 3],
}
fn link(read: impl Fn(u64) -> u32, pid: u16) -> Result<Option<Link>, Error> {
    let table = |i| read(SMEM + TOC + i);
    if table(0) != u32::from_le_bytes(*b"$TOC") || table(4) != 1 {
        return Err(Error::Table);
    }
    let n = table(8) as u64;
    if n > (4096 - 32) / 48 {
        return Err(Error::Bounds);
    }
    let mut found = None;
    for i in 0..n {
        let p = 32 + 48 * i;
        let hosts = table(p + 12);
        if hosts != pid as u32 && hosts != (pid as u32) << 16 {
            continue;
        }
        let base = table(p) as u64;
        let len = table(p + 4) as u64;
        if len == 0 {
            continue;
        }
        if base < 4096 || base % 4096 != 0 || len < 32 || base + len > TOC {
            return Err(Error::Bounds);
        }
        if found.replace((base, len, hosts)).is_some() {
            return Err(Error::Duplicate);
        }
    }
    let Some((base, len, hosts)) = found else {
        return Ok(None);
    };
    let word = |i| read(SMEM + base + i);
    if word(0) != u32::from_le_bytes(*b"$PRT") || word(4) != hosts || word(8) as u64 != len {
        return Err(Error::Header);
    }
    let end = word(12) as u64;
    let cached = word(16) as u64;
    if end < 32 || end > cached || cached > len {
        return Err(Error::Bounds);
    }
    let mut pos = 32;
    let mut info = Link::default();
    while pos < end {
        if pos + 16 > end || pos % 4 != 0 || info.items >= 1024 {
            return Err(Error::Bounds);
        }
        let id = word(pos);
        let size = word(pos + 4);
        let padding = word(pos + 8);
        let tail = padding & 0xffff;
        if id & 0xffff != 0xa5a5 || size <= tail {
            return Err(Error::Entry);
        }
        pos += 16 + (padding >> 16) as u64 + size as u64;
        if pos > end {
            return Err(Error::Bounds);
        }
        // sm6225.dtsi: ADSP inbound 443, outbound 429. Use only a
        // complete aligned header and 16 entries in the validated partition.
        if pid == 2
            && matches!(id >> 16, 443 | 429)
            && size - tail >= 340
            && (pos - size as u64) % 4 == 0
        {
            let slot = if id >> 16 == 443 {
                &mut info.smp_in
            } else {
                &mut info.smp_out
            };
            if slot.replace(SMEM + base + pos - size as u64).is_some() {
                return Err(Error::Duplicate);
            }
        }
        if let Some(slot) = info.bytes.get_mut(((id >> 16).wrapping_sub(478)) as usize) {
            if *slot != 0 {
                return Err(Error::Duplicate);
            }
            *slot = size - tail;
            if id >> 16 == 478 && *slot == 32 && (pos - size as u64) % 4 == 0 {
                info.desc = Some(SMEM + base + pos - size as u64)
            }
        }
        info.items += 1;
    }
    if word(12) as u64 != end || word(16) as u64 != cached {
        return Err(Error::Changed);
    }
    info.partition = SMEM + base;
    info.end = end as u32;
    info.free = (cached - end) as u32;
    Ok(Some(info))
}

#[cfg(all(not(test), feature = "rpm_gpu_submit_probe"))]
pub fn thermal_summary(stage: &str) {
    use crate::fb_println;
    match temperatures(super::super::registers::mmio::read32) {
        Ok(values) => {
            let hot = values
                .iter()
                .enumerate()
                .filter_map(|(i, &t)| t.map(|v| (i, v)))
                .max_by_key(|&(_, v)| v);
            if let Some((i, t)) = hot {
                fb_println!(
                    "TSENS {} GPU={:?} max {}={} x0.1C valid={}",
                    stage,
                    values[15],
                    ZONES[i],
                    t,
                    values.iter().flatten().count()
                );
            } else {
                fb_println!("TSENS {} no valid samples", stage);
            }
        }
        Err(e) => fb_println!("TSENS {} {:?}", stage, e),
    }
}

#[cfg(all(not(test), feature = "topaz_inventory"))]
pub fn probe() -> ! {
    use super::super::{registers::mmio::read32, timer};
    use crate::fb_println;
    fb_println!("[ .. ] Topaz inventory V2 SMEM metadata only");
    for (pid, name) in [(1, "MODEM"), (2, "ADSP"), (5, "CDSP")] {
        fb_println!("[ RD ] {} PID {}", name, pid);
        match link(read32, pid) {
            Ok(Some(l)) => fb_println!("Items {} GLINK desc/tx/rx bytes {:?}", l.items, l.bytes),
            Ok(None) => fb_println!("No private partition"),
            Err(e) => fb_println!("SMEM {:?}", e),
        }
    }
    fb_println!("[ RD ] TSENS SROT");
    fb_println!(
        "Version {:#x} control {:#x}",
        read32(SROT),
        read32(SROT + 4)
    );
    fb_println!("TRDY raw={:#x} using per-zone VALID", read32(TM + 0xe4));
    let mut ranges = [None::<(i16, i16, u32)>; 16];
    for _ in 0..20 {
        match temperatures(read32) {
            Ok(values) => {
                for (range, value) in ranges.iter_mut().zip(values) {
                    if let Some(t) = value {
                        let (lo, hi, n) = range.unwrap_or((t, t, 0));
                        *range = Some((lo.min(t), hi.max(t), n + 1));
                    }
                }
            }

            Err(e) => {
                fb_println!("TSENS {:?}", e);
                break;
            }
        }
        timer::busy_wait_us(100000);
    }
    if read32(SROT) >> 28 == 2 && read32(SROT + 4) & 3 == 1 {
        let mask = read32(SROT + 4) >> 3;
        for i in [0, 2, 6, 12, 15] {
            if mask & (1u32 << i) != 0 {
                fb_println!("Status {} raw={:#x}", i, read32(TM + 0xa0 + 4 * i as u64));
            }
        }
    }
    fb_println!("Zone min/max in tenths of C, valid samples");
    for (name, range) in ZONES.into_iter().zip(ranges) {
        match range {
            Some((lo, hi, n)) => fb_println!("{} {} / {} N={}", name, lo, hi, n),
            None => fb_println!("{} unavailable", name),
        }
    }
    fb_println!("[DONE] Inventory ended. Reboot to fastboot");
    loop {
        unsafe { core::arch::asm!("wfi") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signed_and_invalid() {
        assert_eq!(ZONES[15], "GPU");
        let v = temperatures(|a| match a - SROT {
            0 => 2 << 28,
            4 => (1 << 21) | 1 | (15 << 3),
            0x10e4 => panic!("TRDY must not gate v2"),
            0x10a0 => 0x200fff,
            0x10a4 => 0x200190,
            0x10a8 => 0x200800,
            0x10ac => 33,
            _ => panic!(),
        })
        .unwrap();
        assert_eq!(&v[..4], &[Some(-1), Some(400), None, None]);
    }
    #[test]
    fn no_inactive_tm() {
        for (c, e) in [
            (0, Error::Disabled),
            (3, Error::Disabled),
            (1, Error::RawCode),
        ] {
            assert_eq!(
                temperatures(|a| match a - SROT {
                    0 => 2 << 28,
                    4 => c,
                    _ => panic!(),
                }),
                Err(e)
            );
        }
    }
    fn fixture(a: u64) -> u32 {
        match a - SMEM {
            TOC => u32::from_le_bytes(*b"$TOC"),
            x if x > TOC => match x - TOC {
                4 | 8 => 1,
                32 | 36 => 4096,
                44 => 1 << 16,
                _ => panic!(),
            },
            4096 => u32::from_le_bytes(*b"$PRT"),
            4100 => 1 << 16,
            4104 | 4112 => 4096,
            4108 => 80,
            4128 => (478 << 16) | 0xa5a5,
            4132 => 32,
            4136 => 0,
            _ => panic!("unexpected read {a:x}"),
        }
    }
    #[test]
    fn descriptor_only() {
        assert_eq!(
            link(fixture, 1),
            Ok(Some(Link {
                partition: SMEM + 4096,
                end: 80,
                free: 4096 - 80,
                items: 1,
                desc: Some(SMEM + 4144),
                smp_in: None,
                smp_out: None,
                bytes: [32, 0, 0]
            }))
        );
        assert_eq!(link(fixture, 2), Ok(None));
    }
    #[test]
    fn reject_bad_metadata() {
        for (offset, value, e) in [
            (TOC + 8, 85, Error::Bounds),
            (TOC + 32, u32::MAX, Error::Bounds),
            (4108, 4097, Error::Bounds),
            (4128, 0, Error::Entry),
            (4132, u32::MAX, Error::Bounds),
            (4136, 32, Error::Entry),
        ] {
            assert_eq!(
                link(
                    |a| if a == SMEM + offset {
                        value
                    } else {
                        fixture(a)
                    },
                    1
                ),
                Err(e)
            );
        }
    }
}

#[test]
fn retry_per_zone_without_trdy() {
    let reads = core::cell::Cell::new(0);
    let result = temperatures(|a| match a - SROT {
        0 => 2 << 28,
        4 => (1 << 21) | 1 | 8,
        0x10a0 => {
            reads.set(reads.get() + 1);
            if reads.get() == 3 { 0x200123 } else { 0 }
        }
        _ => panic!(),
    })
    .unwrap();
    assert_eq!(result[0], Some(291));
    assert_eq!(reads.get(), 3);
}

#[test]
fn topaz_v2_valid_samples_with_zero_trdy() {
    let v = temperatures(|addr| match addr - SROT {
        0 => 0x20030002,
        4 => 0xde7fff9,
        0x10e4 => 0,
        0x10a0 => 0x20013e,
        0x10d0 => 0x3200141,
        0x10dc => 0x3e0013e,
        _ => 0,
    })
    .unwrap();
    assert_eq!((v[0], v[12], v[15]), (Some(318), Some(321), Some(318)));
    assert_eq!(v.iter().flatten().count(), 3);
}

#[cfg(all(not(test), feature = "rpm_gpu_desktop_probe"))]
pub fn gpu_temperature() -> Option<i16> {
    temperatures(super::super::registers::mmio::read32).ok()?[15]
}

/// Snapshot GLINK FIFO sizes without consuming any remote messages.
#[cfg(all(not(test), feature = "rpm_gpu_desktop_probe"))]
pub fn glink_sizes() -> [Option<[u32; 3]>; 3] {
    [1, 2, 5].map(|pid| {
        link(super::super::registers::mmio::read32, pid)
            .ok()
            .flatten()
            .map(|l| l.bytes)
    })
}

#[cfg(all(not(test), feature = "rpm_gpu_desktop_probe"))]
pub fn audio_probe() -> (bool, bool, u32, Option<[u32; 4]>, Option<u32>, bool) {
    use super::super::registers::mmio::read32;
    use super::{adreno_zap::AUDIO_RESERVED, topaz_adsp::Firmware};
    let firmware = Firmware::bundled(include_bytes!(env!("NOX_ADSP"))).is_ok();
    let edge = link(read32, 2).ok().flatten();
    let desc = edge
        .as_ref()
        .and_then(|l| l.desc)
        .map(|base| core::array::from_fn(|i| read32(base + 4 * i as u64)));
    (
        AUDIO_RESERVED.load(core::sync::atomic::Ordering::Acquire),
        firmware,
        edge.as_ref().map_or(0, |l| l.free),
        desc,
        edge.as_ref()
            .and_then(|l| l.smp_in)
            .and_then(|base| slave_state(|i| read32(base + i))),
        edge.is_some_and(|l| l.smp_out.is_some()),
    )
}

// SMP2P levels are diagnostics, not evidence of a new READY edge.
fn slave_state(read: impl Fn(u64) -> u32) -> Option<u32> {
    if read(0) != 0x504d5324 || !matches!(read(4) & 255, 1 | 2) || read(8) != 2 {
        return None;
    }
    let counts = read(12);
    if counts & 65535 != 16 || counts >> 16 > 16 {
        return None;
    }
    let mut state = None;
    for i in 0..(counts >> 16) as u64 {
        let at = 20 + i * 20;
        let mut name = [0u8; 16];
        for (j, chunk) in name.chunks_exact_mut(4).enumerate() {
            chunk.copy_from_slice(&read(at + j as u64 * 4).to_le_bytes())
        }
        if name.starts_with(b"slave-kernel\0") && state.replace(read(at + 16)).is_some() {
            return None;
        }
    }
    if counts != read(12) {
        return None;
    }
    state
}
#[test]
fn smp2p_adsp_snapshot() {
    let mut b = [0u32; 85];
    b[..4].copy_from_slice(&[0x504d5324, 0x102, 2, 0x10010]);
    b[5..8].copy_from_slice(&[*b"slav", *b"e-ke", *b"rnel"].map(u32::from_le_bytes));
    b[9] = 6;
    let sample = |buf: &[u32]| slave_state(|i| buf[i as usize / 4]);
    assert_eq!(sample(&b), Some(6));
    b[2] = 2 << 16;
    assert_eq!(sample(&b), None);
    b[2] = 2;
    b[3] = 0x110010;
    assert_eq!(sample(&b), None);
    b[3] = 0x20010;
    b.copy_within(5..10, 10);
    assert_eq!(sample(&b), None);
}

#[cfg(any(test, feature = "rpm_gpu_desktop_probe"))]
#[path = "topaz_smp2p.rs"]
pub(crate) mod smp2p;

#[test]
fn outbound_item_round_trips_through_private_partition() {
    use smp2p::*;
    assert_eq!(BYTES, 360);
    assert!(master_item(359, 0).is_none());
    assert!(master_item(360, 3).is_none());
    for (peer, version) in [(0, 2), (1, 1), (2, 2)] {
        let packet = master_item(360, peer).unwrap();
        assert_eq!(&packet[16..20], b"$SMP");
        assert_eq!(packet[20], version);
        assert_eq!(&packet[24..32], &[0, 0, 2, 0, 16, 0, 1, 0]);
        assert_eq!(&packet[36..49], b"master-kernel");
        assert!(packet[49..].iter().all(|&b| b == 0));
        let read = |addr: u64| match addr - SMEM {
            TOC => u32::from_le_bytes(*b"$TOC"),
            x if x > TOC => match x - TOC {
                4 | 8 => 1,
                32 | 36 => 4096,
                44 => 2 << 16,
                _ => panic!(),
            },
            4096 => u32::from_le_bytes(*b"$PRT"),
            4100 => 2 << 16,
            4104 | 4112 => 4096,
            4108 => 32 + BYTES as u32,
            x => {
                let i = (x - 4128) as usize;
                u32::from_le_bytes(packet[i..i + 4].try_into().unwrap())
            }
        };
        let edge = link(read, 2).unwrap().unwrap();
        assert_eq!(edge.smp_out, Some(SMEM + 4144));
        assert_eq!(edge.free, 4096 - 392);
    }
}

#[cfg(all(not(test), feature = "rpm_gpu_desktop_probe"))]
pub fn cold_adsp() -> bool {
    use super::super::registers::mmio::read32;
    let Ok(Some(edge)) = link(read32, 2) else {
        return false;
    };
    edge.items == 3
        && edge.smp_in.is_none()
        && edge.smp_out.is_some()
        && edge.bytes == [32, 16384, 0]
}
