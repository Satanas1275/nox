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
    assert!(Firmware::inspect(&mdt, |i| if i == 3 { None } else { parts[i].as_deref() }).is_err());
    let mut buf = vec![0xcc; SIZE];
    assert!(f.stage(&mut buf[1..]).is_err());
    assert_eq!(buf[1], 0xcc);
    f.stage(&mut buf).unwrap();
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
