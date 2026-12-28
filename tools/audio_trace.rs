//! Offline comparison only. Accept dmesg on stdin from the diagnostic Linux build.
#![allow(dead_code)]
#[path = "../kernel/src/arch/aarch64/drivers/rpm_gpu_path_plan.rs"]
mod rpm_gpu_path_plan;
#[path = "../kernel/src/arch/aarch64/drivers/topaz_audio_power.rs"]
mod topaz_audio_power;
use rpm_gpu_path_plan::{Request, State, Value};
use std::io::{self, BufRead};

fn parse(row: &str) -> Option<(u32, Request, i32)> {
    let (_, line) = row.split_once("NOX_RPM ")?;
    let mut fields = line.split_whitespace();
    let id = fields.next()?.parse().ok()?;
    let state = match fields.next()? {
        "0" => State::Active,
        "1" => State::Sleep,
        _ => return None,
    };
    let resource_type = u32::from_str_radix(fields.next()?, 16).ok()?;
    let key = u32::from_str_radix(fields.next()?, 16).ok()?;
    let value = Value::U32(fields.next()?.parse().ok()?);
    let status = fields.next()?.parse().ok()?;
    if fields.next().is_some() {
        return None;
    }
    Some((
        id,
        Request {
            state,
            resource_type,
            resource_id: 0,
            key,
            value,
        },
        status,
    ))
}
fn main() {
    let votes = topaz_audio_power::pulse();
    let mut count = 0;
    for row in io::stdin().lock().lines() {
        let line = row.expect("read dmesg");
        if !line.contains("NOX_RPM ") {
            continue;
        }
        let (id, req, status) = parse(&line).expect("malformed NOX_RPM line");
        let matches: Vec<_> = votes
            .iter()
            .enumerate()
            .filter(|(_, r)| **r == req)
            .map(|(i, _)| i + 8)
            .collect();
        println!(
            "Linux #{id} {:?} {} {} {:?} rc={status}   V50 {matches:?}",
            req.state,
            String::from_utf8_lossy(&req.resource_type.to_le_bytes()),
            String::from_utf8_lossy(&req.key.to_le_bytes()),
            req.value
        );
        count += 1;
    }
    if count == 0 {
        eprintln!("No NOX_RPM events");
        std::process::exit(1);
    }
}
#[test]
fn filtered_votes() {
    let (id, r, status) = parse("[0.819] rpm: NOX_RPM 71 0 636c7772 6e657773 1 -110").unwrap();
    assert_eq!((id, r, status), (71, topaz_audio_power::pulse()[0], -110));
    assert_eq!(
        parse("NOX_RPM 80 1 306b6c63 62616e45 1 0").unwrap().1,
        topaz_audio_power::pulse()[7]
    );
    assert!(parse("NOX_RPM 10 2 636c7772 6e657773 1 0").is_none());
    assert!(parse("NOX_RPM 10 1 636c7772 6e657773 1").is_none());
}
