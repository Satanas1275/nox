//! Single embedded track, S16LE 24 kHz. Render interleaved stereo frames at
//! 48 kHz with linear interpolation and gain from the system volume control.
static PCM: &[u8] = include_bytes!(env!("NOX_DESKTOP_PCM"));
pub const LENGTH: u64 = PCM.len() as u64 / 48;
pub fn sample(index: usize, volume: u8) -> Option<i16> {
    let i = index.checked_mul(2)?;
    let bytes = PCM.get(i..)?.get(..2)?;
    Some(
        (i32::from(i16::from_le_bytes([bytes[0], bytes[1]])) * i32::from(volume.min(16)) / 16)
            as i16,
    )
}
pub fn render(mut frame: usize, volume: u8, out: &mut [[i16; 2]]) -> usize {
    for (i, pair) in out.iter_mut().enumerate() {
        let Some(mut value) = sample(frame / 2, volume) else {
            out[i..].fill([0; 2]);
            return i;
        };
        if frame % 2 == 1 {
            let next = sample(frame / 2 + 1, volume).unwrap_or(value);
            value = ((i32::from(value) + i32::from(next)) / 2) as i16;
        }
        *pair = [value; 2];
        frame += 1;
    }
    out.len()
}
#[test]
fn stereo() {
    let mut b = [[123; 2]; 64];
    let start = PCM.len().saturating_sub(19);
    let n = render(start, 16, &mut b);
    assert_eq!(n, PCM.len().min(19));
    assert!(b[n..].iter().all(|p| *p == [0, 0]));
    for (i, &[l, r]) in b[..n].iter().enumerate() {
        assert_eq!(l, r);
        if (start + i) % 2 == 0 {
            assert_eq!(Some(l), sample((start + i) / 2, 16))
        }
    }
    render(0, 0, &mut b);
    assert_eq!(b, [[0; 2]; 64]);
}
