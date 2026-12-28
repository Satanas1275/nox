//! Pipe to a local Linux PCM sink. No network or phone required.
#[path = "../kernel/src/arch/aarch64/drivers/desktop_pcm.rs"]
mod pcm;
use std::io::{self, Write};
fn main() -> io::Result<()> {
    let mut out = io::stdout().lock();
    let mut frames = [[0; 2]; 960];
    let mut bytes = [0; 3840];
    let mut start = 0;
    loop {
        let n = pcm::render(start, 8, &mut frames);
        if n == 0 {
            break;
        }
        for (pair, chunk) in frames[..n].iter().zip(bytes.chunks_exact_mut(4)) {
            chunk[..2].copy_from_slice(&pair[0].to_le_bytes());
            chunk[2..].copy_from_slice(&pair[1].to_le_bytes());
        }
        out.write_all(&bytes[..4 * n])?;
        start += n;
    }
    assert_eq!(start / 48, pcm::LENGTH as usize);
    Ok(())
}
