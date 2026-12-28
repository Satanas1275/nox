#[path = "../kernel/src/arch/aarch64/drivers/adreno_mdt.rs"]
mod adreno_mdt;
#[path = "../kernel/src/arch/aarch64/drivers/topaz_adsp.rs"]
mod topaz_adsp;
#[test]
fn real_adsp_segments() {
    use topaz_adsp::*;
    let root = std::path::Path::new(
        "../tapas-mainline-project/staging/firmware/usr/lib/firmware/qcom/sm6225/XIAOMI/TAPAS",
    );
    let mdt = std::fs::read(root.join("adsp.mdt")).unwrap();
    let parts: [Option<Vec<u8>>; COUNT] =
        core::array::from_fn(|i| std::fs::read(root.join(format!("adsp.b{i:02}"))).ok());
    let f = Firmware::inspect(&mdt, |i| parts[i].as_deref()).unwrap();
    assert_eq!(f.metadata.len(), 9580);
    let mut bundle = mdt.clone();
    for part in parts[2..].iter().flatten() {
        bundle.extend_from_slice(part);
    }
    for end in [0, 9579, 9580, bundle.len() - 1] {
        assert!(Firmware::bundled(&bundle[..end]).is_err());
    }
    bundle.push(0);
    assert!(Firmware::bundled(&bundle).is_err());
    bundle.pop();
    let embedded = Firmware::bundled(&bundle).unwrap();
    assert_eq!(embedded.metadata, f.metadata);
    assert!(Firmware::inspect(&mdt, |i| if i == 3 { None } else { parts[i].as_deref() }).is_err());
    let mut buf = vec![0xcc; SIZE];
    assert!(f.stage(&mut buf[1..]).is_err());
    assert_eq!(buf[1], 0xcc);
    f.stage(&mut buf).unwrap();
    let mut staged = vec![0x55; SIZE];
    embedded.stage(&mut staged).unwrap();
    assert!(staged == buf);
    assert!(buf[0x1bd9000..].iter().all(|b| *b == 0));
    for (i, b) in parts.iter().enumerate().skip(2) {
        if let Some(b) = b {
            let j = 52 + i * 32 + 12;
            let start =
                u32::from_le_bytes(mdt[j..j + 4].try_into().unwrap()) as usize - BASE as usize;
            assert_eq!(buf[start..start + b.len()], b[..])
        }
    }
}

#[test]
fn pas_order_fail_closed_and_preserve_holes() {
    use topaz_adsp::*;
    assert_eq!(
        Step::Init.descriptor(0x70001000),
        (0x42000201, 0x82, [1, 0x70001000, 0, 0])
    );
    assert_eq!(
        Step::Memory.descriptor(0),
        (0x42000202, 3, [1, 0x53800000, 0x2300000, 0])
    );
    assert_eq!(
        Step::Authenticate.descriptor(0),
        (0x42000205, 1, [1, 0, 0, 0])
    );
    let root = std::path::Path::new(
        "../tapas-mainline-project/staging/firmware/usr/lib/firmware/qcom/sm6225/XIAOMI/TAPAS",
    );
    let mdt = std::fs::read(root.join("adsp.mdt")).unwrap();
    let parts: [Option<Vec<u8>>; COUNT] =
        core::array::from_fn(|i| std::fs::read(root.join(format!("adsp.b{i:02}"))).ok());
    let fw = Firmware::inspect(&mdt, |i| parts[i].as_deref()).unwrap();
    for (n, step) in [(1, Step::Init), (2, Step::Memory)] {
        for error in [(-1, 0), (0, 7)] {
            let mut calls = vec![];
            let result = prepare(
                &fw,
                |s| {
                    calls.push(s);
                    if s == step { error } else { (0, 0) }
                },
                |_, _, _| panic!("premature write"),
            );
            assert_eq!(calls.len(), n);
            assert_eq!(result, Err((n as u8, error.0, error.1)));
        }
    }
    let mut calls = vec![];
    let mut ranges = vec![];
    let mut out = vec![0x55; SIZE];
    prepare(
        &fw,
        |s| {
            calls.push(s);
            (0, 0)
        },
        |start, end, bytes| {
            out[start..start + bytes.len()].copy_from_slice(bytes);
            out[start + bytes.len()..end].fill(0);
            ranges.push(start..end);
        },
    )
    .unwrap();
    assert_eq!(calls, [Step::Init, Step::Memory]);
    assert_eq!(ranges.len(), 35);
    let mut expected = vec![0; SIZE];
    fw.stage(&mut expected).unwrap();
    for gap in [0x1bd7400..0x1bd8000, 0x1bd80d4..0x1bd9000] {
        expected[gap].fill(0x55);
    }
    assert!(out == expected);
}
