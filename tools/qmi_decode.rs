//! Decode one captured payload per line. Never print TLV contents by default.
#[path = "../kernel/src/arch/aarch64/drivers/topaz_clients.rs"]
mod clients;
#[path = "../kernel/src/arch/aarch64/drivers/qmi.rs"]
mod qmi;
use std::io::{self, BufRead};
fn main() {
    let mode = std::env::args().nth(1).unwrap_or_default();
    if !matches!(mode.as_str(), "qmi" | "proximity" | "gyro" | "hci") {
        eprintln!("usage: qmi-decode qmi|proximity|gyro|hci < hex-lines");
        std::process::exit(2)
    }
    let mut errors = false;
    for (n, line) in io::stdin().lock().lines().enumerate() {
        let Ok(line) = line else {
            std::process::exit(2)
        };
        let hex: Vec<_> = line
            .bytes()
            .filter(|&b| b != b':' && !b.is_ascii_whitespace())
            .collect();
        if hex.is_empty() {
            continue;
        }
        if hex.len() <= 2 * (65535 + 7) && hex.len() % 2 == 0 {
            let bytes: Option<Vec<u8>> = hex
                .chunks_exact(2)
                .map(|p| {
                    Some(((p[0] as char).to_digit(16)? * 16 + (p[1] as char).to_digit(16)?) as u8)
                })
                .collect();
            if let Some(b) = bytes {
                if mode == "gyro" {
                    if let Some((xyz, status)) = clients::gyro(&b) {
                        println!("rad/s Q16={xyz:?} status={status}");
                        continue;
                    }
                } else if mode == "hci" {
                    if let Some(version) = clients::version(&b) {
                        println!("{version:?}");
                        continue;
                    }
                } else if mode == "proximity" {
                    if let Some(p) = qmi::proximity(&b) {
                        println!(
                            "near={} distance={} accuracy={}",
                            p.near, p.distance, p.accuracy
                        );
                        continue;
                    }
                } else if let Some(m) = qmi::Message::parse(&b) {
                    println!(
                        "kind={} txn={} id={:#x} result={:?}",
                        m.kind,
                        m.transaction,
                        m.id,
                        m.result(m.transaction, m.id)
                    );
                    for (t, v) in m.fields() {
                        println!("tag={:#x} len={}", t, v.len())
                    }
                    continue;
                }
            }
        }
        errors = true;
        eprintln!("invalid frame at line {}", n + 1)
    }
    if errors {
        std::process::exit(1)
    }
}
