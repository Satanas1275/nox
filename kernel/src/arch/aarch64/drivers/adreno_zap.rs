//! Topaz-only signed GPU firmware. Fail closed on a different carveout.
use super::adreno_zap_plan::*;
#[cfg(not(test))]
use core::sync::atomic::{AtomicU64, Ordering};
#[cfg(not(test))]
static REGION: AtomicU64 = AtomicU64::new(0);
#[cfg(all(not(test), feature = "rpm_gpu_desktop_probe"))]
pub static AUDIO_RESERVED: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

fn word(b: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize)
}
fn name(b: &[u8], i: usize) -> Option<&[u8]> {
    let rest = b.get(i..)?;
    rest.get(..rest.iter().position(|&x| x == 0)?)
}

#[derive(Default)]
struct Inventory {
    audio_reserved: bool,
    cells: u8,
    gpu: &'static str,
    link: Option<usize>,
    handle: Option<usize>,
    address: u64,
    no_map: bool,
    blocked: bool,
}

#[cfg(test)]
pub(super) fn region(blob: &[u8]) -> Option<u64> {
    parse(blob, &mut Inventory::default())
}

// Require a direct child of /reserved-memory, 2+2 cells, identity ranges,
// a single 8 KiB no-map reservation and no overlapping static reservation.
fn parse(blob: &[u8], report: &mut Inventory) -> Option<u64> {
    if word(blob, 0)? != 0xd00dfeed || word(blob, 20)? < 17 {
        return None;
    }
    let blob = blob.get(..word(blob, 4)?)?;
    let structure = word(blob, 8)?;
    let strings = word(blob, 12)?;
    let b = blob.get(structure..structure + word(blob, 36)?)?;
    let names = blob.get(strings..strings + word(blob, 32)?)?;
    let (mut i, mut depth) = (0, 0usize);
    let (mut root, mut reserved, mut seen) = (false, false, false);

    let mut found = None;
    let mut candidate = None;
    let mut audio = false;
    let mut audio_overlap = false;
    let (mut gpu, mut shader) = (None, None);
    let (mut handle, mut owner, mut link) = (None, None, None);
    let mut named_gpu = false;
    let (mut no_map, mut blocked, mut has_reg) = (false, false, false);
    loop {
        let token = word(b, i)?;
        i += 4;
        match token {
            1 => {
                let n = name(b, i)?;
                i = (i + n.len() + 4) & !3;
                depth += 1;
                if depth == 1 {
                    if root || !n.is_empty() {
                        return None;
                    }
                    root = true;
                }
                if depth == 2 && n == b"reserved-memory" {
                    if seen {
                        return None;
                    }
                    seen = true;
                    reserved = true;
                }
                if matches!(n, b"gpu@5900000" | b"qcom,kgsl-3d0@5900000") {
                    if !report.gpu.is_empty() {
                        return None;
                    }
                    report.gpu = if n == b"gpu@5900000" {
                        "Adreno"
                    } else {
                        "KGSL"
                    };
                    gpu = Some(depth);
                }
                if gpu == Some(depth - 1) && n == b"zap-shader" {
                    shader = Some(depth);
                }
                if depth == 3 && reserved {
                    handle = None;
                    named_gpu = n.split(|&v| v == b'@').next() == Some(b"pil_gpu_mem");
                    candidate = None;
                    audio = false;
                    no_map = false;
                    blocked = false;
                    has_reg = false;
                }
            }
            2 => {
                if shader == Some(depth) {
                    shader = None;
                }
                if gpu == Some(depth) {
                    gpu = None;
                }
                if reserved && depth == 3 && audio {
                    if report.audio_reserved || !no_map || blocked {
                        audio_overlap = true;
                    }
                    report.audio_reserved = true;
                }
                if reserved
                    && depth == 3
                    && let Some(base) = candidate
                {
                    report.address = base;
                    report.handle = handle;
                    report.no_map = no_map;
                    report.blocked = blocked;
                    if blocked || !no_map || found.is_some() {
                        return None;
                    }
                    found = Some(base);
                    owner = Some((handle, named_gpu));
                }
                if depth == 2 {
                    reserved = false;
                }
                depth = depth.checked_sub(1)?;
            }
            3 => {
                let len = word(b, i)?;
                let key = name(names, word(b, i + 4)?)?;
                i += 8;
                let val = b.get(i..i + len)?;
                i = (i + len + 3) & !3;
                if shader == Some(depth) && key == b"memory-region" {
                    if len != 4 || link.is_some() {
                        return None;
                    }
                    link = Some(word(val, 0)?);
                    report.link = link;
                }
                if !reserved {
                    continue;
                }
                match (depth, key) {
                    (2, b"#address-cells") if val == 2u32.to_be_bytes() => report.cells |= 1,
                    (2, b"#size-cells") if val == 2u32.to_be_bytes() => report.cells |= 2,
                    (2, b"ranges") if val.is_empty() => report.cells |= 4,
                    (2, b"status") if val != b"okay\0" && val != b"ok\0" => return None,
                    (3, b"phandle") if len == 4 && handle.is_none() => handle = Some(word(val, 0)?),
                    (3, b"phandle") => return None,
                    (3, b"no-map") => no_map = val.is_empty(),
                    (3, b"reusable") => blocked = true,
                    (3, b"status") if val != b"okay\0" && val != b"ok\0" => blocked = true,
                    (3, b"reg") => {
                        if has_reg || len % 16 != 0 {
                            return None;
                        }
                        has_reg = true;
                        for tuple in val.chunks_exact(16) {
                            let start = u64::from_be_bytes(tuple[..8].try_into().ok()?);
                            let size = u64::from_be_bytes(tuple[8..].try_into().ok()?);
                            if start == 0x53800000 && size == 0x2300000 && len == 16 {
                                audio = true
                            } else if start < 0x55b00000 && start.saturating_add(size) > 0x53800000
                            {
                                audio_overlap = true
                            }
                            if matches!(start, 0x55b15000 | 0x55615000)
                                && size == ZAP_REGION_BYTES
                                && len == 16
                            {
                                candidate = Some(start);
                            } else if start < ZAP_REGION_BASE + ZAP_REGION_BYTES
                                && start.checked_add(size)? > ZAP_REGION_BASE
                            {
                                return None;
                            }
                        }
                    }
                    _ => {}
                }
            }
            4 => {}
            9 if depth == 0 && report.cells == 7 => {
                report.audio_reserved &= !audio_overlap;
                let (phandle, named) = owner?;
                // Mainline links the anonymous reservation via zap-shader.
                // Downstream trees can explicitly name the GPU PIL reservation.
                return match link {
                    Some(h) if h != 0 && h != 0xffffffff && Some(h) == phandle => found,
                    None if named && report.gpu != "KGSL" => found,
                    _ => None,
                };
            }
            _ => return None,
        }
    }
}

#[cfg(not(test))]
/// # Safety
/// The bootloader must provide a readable FDT at x0 until this returns.
pub unsafe fn inspect_boot_dtb(pa: u64) -> bool {
    use crate::fb_println;
    REGION.store(0, Ordering::Release);
    fb_println!("[ .. ] V30 ZAP boot DTB={:#x}", pa);
    if pa & 7 != 0 || !(0x60000000..=0x90000000 - 40).contains(&pa) {
        fb_println!("[STOP] DTB pointer");
        return false;
    }
    let ptr = pa as *const u8;
    let header = unsafe { core::slice::from_raw_parts(ptr, 40) };
    let len = word(header, 4).unwrap_or(0);
    fb_println!(
        "DTB magic={:#x} bytes={} v{}",
        word(header, 0).unwrap_or(0),
        len,
        word(header, 20).unwrap_or(0)
    );
    if word(header, 0) != Some(0xd00dfeed)
        || !(40..=2097152).contains(&len)
        || pa + len as u64 > 0x90000000
    {
        fb_println!("[STOP] DTB header");
        return false;
    }
    let blob = unsafe { core::slice::from_raw_parts(ptr, len) };
    let mut r = Inventory::default();
    let region = parse(blob, &mut r);
    fb_println!("Reserved flags={} GPU={} link={:?}", r.cells, r.gpu, r.link);
    fb_println!("8K base={:#x} handle={:?}", r.address, r.handle);
    fb_println!("No-map={} blocked={}", r.no_map, r.blocked);
    if region != Some(ZAP_REGION_BASE) {
        fb_println!("[STOP] Expected GPU no-map 55B15000 size 2000");
        return false;
    }
    #[cfg(feature = "rpm_gpu_desktop_probe")]
    AUDIO_RESERVED.store(r.audio_reserved, Ordering::Release);
    REGION.store(ZAP_REGION_BASE, Ordering::Release);
    true
}

fn execute(
    plan: ZapPlan,
    base: u64,
    mut call: impl FnMut(PasCallKind) -> PasOutcome,
    copy: impl FnOnce() -> bool,
) -> bool {
    if base != ZAP_REGION_BASE
        || plan.load_bytes != 4096
        || plan.metadata_bytes != 6860
        || plan.metadata_physical & 4095 != 0
        || !(0x60000000..0xffffd000).contains(&plan.metadata_physical)
    {
        return false;
    }
    let mut progress = ZapProgress::new();
    for kind in [PasCallKind::InitImage, PasCallKind::MemorySetup] {
        if progress.complete(kind, call(kind)).is_err() {
            return false;
        }
    }
    if !copy() || progress.segments_ready().is_err() {
        return false;
    }
    let auth = PasCallKind::AuthAndReset;
    progress.complete(auth, call(auth)).is_ok() && progress.phase() == ZapPhase::Authenticated
}

#[cfg(not(test))]
pub(super) fn authenticate(base: u64) -> bool {
    use super::{qcom_scm as scm, qcom_scm_plan::Query};
    use crate::fb_println;
    let region = REGION.load(Ordering::Acquire);
    fb_println!("[ .. ] V30 ZAP DTB region={:#x}", region);
    if region != ZAP_REGION_BASE {
        fb_println!("[STOP] Expected no-map 55B15000 size 2000");
        return false;
    }
    let ctl: u64;
    unsafe {
        core::arch::asm!("mrs {},sctlr_el1",out(reg)ctl);
    }
    if ctl & 5 != 0 || base & 4095 != 0 || !(0x60000000..0xfffe0000).contains(&base) {
        fb_println!("[STOP] SCTLR={:#x} base={:#x}", ctl, base);
        return false;
    }
    // Upper half of the firmware allocation is pinned outside GPU mappings.
    let pa = base + 0x18000;
    let scratch = unsafe { core::slice::from_raw_parts_mut(pa as *mut u8, 12288) };
    let Some(plan) = super::adreno_preflight::stage_zap(
        include_bytes!(env!("NOX_ZAP_MDT")),
        include_bytes!(env!("NOX_ZAP_SEGMENT")),
        scratch,
        pa,
    ) else {
        fb_println!("[STOP] ZAP metadata or segment");
        return false;
    };
    for q in [Query::Smc64Convention, Query::PasAuthAndResetAvailability] {
        fb_println!("[ .. ] SCM {:?}", q);
        let r = scm::query(q);
        fb_println!("SCM {:?} {} {}", q, r.status, r.results[0]);
        if r.status != 0 || r.results[0] != 1 {
            return false;
        }
    }
    // Caches are off. Only write the single load page accepted by PAS.
    unsafe {
        core::arch::asm!("dsb sy");
    }
    execute(
        plan,
        region,
        |kind| {
            fb_println!("[ .. ] GPU PAS 13 {:?}", kind);
            let r = scm::gpu_pas(&plan, kind);
            fb_println!("SCM={:#x} PAS={:#x}", r.status, r.result);
            r
        },
        || {
            fb_println!("[ .. ] ZAP signed segment and zero padding");
            // Use the immutable embedded bytes, never data returned in the SCM buffer.
            let code = include_bytes!(env!("NOX_ZAP_SEGMENT"));
            for i in 0..4096 {
                unsafe {
                    core::ptr::write_volatile(
                        (ZAP_REGION_BASE as *mut u8).add(i),
                        code.get(i).copied().unwrap_or(0),
                    );
                }
            }
            unsafe {
                core::arch::asm!("dsb sy");
            }
            true
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn topaz_dtb() {
        let mut dtb =
            std::fs::read("../tapas-mainline-project/staging/kernel/sm6225-xiaomi-topaz.dtb")
                .unwrap();
        assert_eq!(region(&dtb), Some(ZAP_REGION_BASE));
        let mut inventory = Inventory::default();
        parse(&dtb, &mut inventory);
        assert!(inventory.audio_reserved);
        assert_eq!(region(&dtb[..word(&dtb, 4).unwrap() - 1]), None);
        let shader = dtb.windows(11).position(|w| w == b"zap-shader\0").unwrap();
        dtb[shader] = b'x';
        assert_eq!(region(&dtb), None);
        dtb[shader] = b'z';
        let pos = dtb
            .windows(8)
            .position(|w| w == ZAP_REGION_BASE.to_be_bytes())
            .unwrap();
        dtb[pos..pos + 8].copy_from_slice(&0x55615000u64.to_be_bytes());
        assert_eq!(region(&dtb), Some(0x55615000));
        dtb[pos..pos + 8].copy_from_slice(&ZAP_REGION_BASE.to_be_bytes());
        dtb[pos + 15] = 1;
        assert_eq!(region(&dtb), None);
        dtb[pos + 15] = 0;
        let key = dtb.windows(7).position(|w| w == b"no-map\0").unwrap();
        dtb[key] = b'x';
        assert_eq!(region(&dtb), None);
    }
    #[test]
    fn kgsl_requires_a_matching_zap_link() {
        // Replace the mainline node name with the Android vendor DT spelling.
        let mut dtb =
            std::fs::read("../tapas-mainline-project/staging/kernel/sm6225-xiaomi-topaz.dtb")
                .unwrap();
        let pos = dtb.windows(12).position(|w| w == b"gpu@5900000\0").unwrap();
        let mut replacement = b"qcom,kgsl-3d0@5900000\0".to_vec();
        replacement.resize(replacement.len().next_multiple_of(4), 0);
        let delta = replacement.len() - 12;
        for offset in [4, 12, 36] {
            let n = word(&dtb, offset).unwrap() + delta;
            dtb[offset..offset + 4].copy_from_slice(&(n as u32).to_be_bytes());
        }
        dtb.splice(pos..pos + 12, replacement);
        let mut r = Inventory::default();
        assert_eq!(parse(&dtb, &mut r), Some(ZAP_REGION_BASE));
        assert_eq!(r.gpu, "KGSL");
        assert_eq!(r.link, r.handle);
        let shader = dtb.windows(11).position(|w| w == b"zap-shader\0").unwrap();
        let link = (r.link.unwrap() as u32).to_be_bytes();
        let slot = shader + dtb[shader..].windows(4).position(|w| w == link).unwrap();
        dtb[slot + 3] ^= 1;
        assert_eq!(region(&dtb), None);
        dtb[slot + 3] ^= 1;
        dtb[pos] = b'x';
        assert_eq!(region(&dtb), None);
    }

    #[test]
    fn pas_failures_stop_in_order() {
        use std::cell::RefCell;
        let plan = ZapPlan::new(0x70018000, 6860, 4096).unwrap();
        assert!(!execute(plan, 0x55615000, |_| panic!(), || panic!()));
        for fail in 0..=4 {
            for transport in [true, false] {
                let order = RefCell::new(Vec::new());
                let ok = execute(
                    plan,
                    ZAP_REGION_BASE,
                    |k| {
                        let i = match k {
                            PasCallKind::InitImage => 0,
                            PasCallKind::MemorySetup => 1,
                            PasCallKind::AuthAndReset => 3,
                        };
                        order.borrow_mut().push(i);
                        PasOutcome {
                            status: u64::from(i == fail && transport),
                            result: u64::from(i == fail && !transport),
                        }
                    },
                    || {
                        order.borrow_mut().push(2);
                        fail != 2
                    },
                );
                assert_eq!(ok, fail == 4);
                assert_eq!(order.into_inner(), (0..=fail.min(3)).collect::<Vec<_>>());
            }
        }
    }
}
