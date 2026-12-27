//! QRTR name service wire format (Linux include/uapi/linux/qrtr.h).
//! The Linux socket strips the routing header. GLINK carries it intact.
pub const CTRL: u32 = 0xffff_fffe;
pub const LOOKUP: [u8; 20] = {
    let mut b = [0; 20];
    b[0] = 10;
    b
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Server {
    pub service: u32,
    pub instance: u32,
    pub node: u32,
    pub port: u32,
}
impl Server {
    pub fn label(self) -> &'static str {
        match self.service {
            1 => "WDS",
            2 => "DMS",
            3 => "NAS",
            5 => "WMS",
            9 => "VOICE",
            11 => "UIM",
            0x2b => "SSCTL",
            0x31 => "IPA",
            0x40 => "SERVREG_LOC",
            0x42 => "SERVREG_NOTIF",
            0x45 => "WLFW",
            _ => "other",
        }
    }
}
#[derive(Debug, PartialEq)]
pub enum Event {
    Add(Server),
    Remove(Server),
    Complete,
}
fn word(data: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(data[i * 4..i * 4 + 4].try_into().unwrap())
}
pub fn parse(data: &[u8]) -> Option<Event> {
    if data.len() != 20 {
        return None;
    }
    let s = Server {
        service: word(data, 1),
        instance: word(data, 2),
        node: word(data, 3),
        port: word(data, 4),
    };
    match word(data, 0) {
        4 if data[4..].iter().all(|&b| b == 0) => Some(Event::Complete),
        4 | 5 if s.service != 0 && s.node != u32::MAX && s.port > 0 && s.port < CTRL => {
            Some(if data[0] == 4 {
                Event::Add(s)
            } else {
                Event::Remove(s)
            })
        }
        _ => None,
    }
}

// Remote announcements, unlike local lookup replies, must originate
// from the advertised node. Do not treat a remote sentinel as completion.
#[allow(dead_code)] // Only the future GLINK transport receives full frames.
pub fn announcement(frame: &[u8], local: u32) -> Option<Event> {
    if frame.len() != 52
        || word(frame, 0) != 1
        || word(frame, 3) != CTRL
        || word(frame, 5) != 20
        || word(frame, 6) != local
        || word(frame, 7) != CTRL
        || word(frame, 1) != word(frame, 8)
    {
        return None;
    }
    let event = parse(&frame[32..])?;
    match event {
        Event::Add(s) | Event::Remove(s) if s.node == word(frame, 2) => Some(event),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn packet() -> Vec<u8> {
        [1u32, 4, 3, CTRL, 0, 20, 1, CTRL, 4, 69, 0x101, 3, 42]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect()
    }
    #[test]
    fn lookup_and_end() {
        assert_eq!(word(&LOOKUP, 0), 10);
        let mut b = [0; 20];
        b[0] = 4;
        assert_eq!(parse(&b), Some(Event::Complete));
        b[0] = 5;
        assert_eq!(parse(&b), None);
    }
    #[test]
    fn add_remove() {
        let mut b = packet();
        let s = Server {
            service: 69,
            instance: 257,
            node: 3,
            port: 42,
        };
        assert_eq!(s.label(), "WLFW");
        assert_eq!(announcement(&b, 1), Some(Event::Add(s)));
        b[4] = 5;
        assert_eq!(announcement(&b, 1), None);
        b[32] = 5;
        assert_eq!(announcement(&b, 1), Some(Event::Remove(s)));
    }
    #[test]
    fn invalid_frames() {
        let b = packet();
        for n in 0..b.len() {
            assert_eq!(announcement(&b[..n], 1), None);
        }
        for i in [0, 2, 3, 5, 6, 7, 8, 11] {
            let mut bad = b.clone();
            bad[i * 4] ^= 1;
            assert_eq!(announcement(&bad, 1), None);
        }
        let mut bad = b;
        bad[36..].fill(0);
        assert_eq!(announcement(&bad, 1), None);
    }
}
