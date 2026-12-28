//! Transport-independent Topaz probes. No allocation, no radio configuration.
//! QMI payloads follow QRTR, HCI includes the H4 indicator, SSC is unwrapped.
use super::qmi::Message;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Query {
    WlanCapabilities,
    ServingSystem,
}
#[derive(Debug, PartialEq)]
pub enum Reply<'a> {
    Chip {
        id: u32,
        family: u32,
    },
    Network {
        registration: u8,
        cs: u8,
        ps: u8,
        network: u8,
        interfaces: &'a [u8],
    },
}
impl Query {
    pub fn service(self) -> u32 {
        match self {
            Self::WlanCapabilities => 0x45,
            Self::ServingSystem => 3,
        }
    }
    // Both services use 0x24. Bind responses to the discovered endpoint.
    pub fn start(self, service: u32, node: u32, port: u32, txn: u16) -> Option<(Pending, [u8; 7])> {
        if self.service() != service
            || node == u32::MAX
            || port == 0
            || port >= 0xfffffffe
            || txn == 0
        {
            return None;
        }
        let [lo, hi] = txn.to_le_bytes();
        Some((
            Pending {
                kind: self,
                node,
                port,
                txn,
            },
            [0, lo, hi, 0x24, 0, 0, 0],
        ))
    }
}
pub struct Pending {
    kind: Query,
    node: u32,
    port: u32,
    txn: u16,
}
impl Pending {
    pub fn finish(self, node: u32, port: u32, frame: &[u8]) -> Option<Reply<'_>> {
        if (node, port) != (self.node, self.port) {
            return None;
        }
        let msg = Message::parse(frame)?;
        msg.result(self.txn, 0x24)?.ok()?;
        let tag = match self.kind {
            Query::WlanCapabilities => 16,
            Query::ServingSystem => 1,
        };
        let mut fields = msg.fields().filter(|(t, _)| *t == tag);
        let (_, v) = fields.next()?;
        if fields.next().is_some() {
            return None;
        }
        match (self.kind, v) {
            (Query::WlanCapabilities, v) if v.len() == 8 => Some(Reply::Chip {
                id: u32::from_le_bytes(v[..4].try_into().ok()?),
                family: u32::from_le_bytes(v[4..].try_into().ok()?),
            }),
            (Query::ServingSystem, [registration, cs, ps, network, n, interfaces @ ..])
                if interfaces.len() == *n as usize
                    && *registration <= 4
                    && *cs <= 2
                    && *ps <= 2
                    && *network <= 2 =>
            {
                Some(Reply::Network {
                    registration: *registration,
                    cs: *cs,
                    ps: *ps,
                    network: *network,
                    interfaces,
                })
            }
            _ => None,
        }
    }
}

// WCN3950, UART H4 Read Local Version Information. No address or scan.
pub const READ_VERSION: [u8; 4] = [1, 1, 16, 0];
#[derive(Debug, PartialEq)]
pub struct Version {
    pub hci: u8,
    pub revision: u16,
    pub lmp: u8,
    pub manufacturer: u16,
    pub subversion: u16,
}
pub fn version(frame: &[u8]) -> Option<Version> {
    let &[4, 14, 12, _, 1, 16, 0, hci, a, b, lmp, c, d, e, f] = frame else {
        return None;
    };
    Some(Version {
        hci,
        revision: u16::from_le_bytes([a, b]),
        lmp,
        manufacturer: u16::from_le_bytes([c, d]),
        subversion: u16::from_le_bytes([e, f]),
    })
}

// SSC sns_std_sensor_event. Keep the DSP coordinate system. Saturating a
// corrupt float would look like motion, so reject non-finite/out-of-range.
fn fixed(b: &[u8]) -> Option<i32> {
    let bits = u32::from_le_bytes(b.try_into().ok()?);
    let exp = (bits >> 23) & 255;
    if exp > 141 {
        return None;
    }
    let frac = (bits & 0x7fffff) | 0x800000;
    let mag = if exp >= 134 {
        frac << (exp - 134)
    } else {
        frac.checked_shr(134 - exp).unwrap_or(0)
    } as i32;
    Some(if bits >> 31 == 0 { mag } else { -mag })
}
pub fn gyro(event: &[u8]) -> Option<([i32; 3], u8)> {
    let (xyz, status) = match event {
        [10, 12, data @ .., 16, s] if data.len() == 12 => (data, s),
        [16, s, 10, 12, data @ ..] if data.len() == 12 => (data, s),
        _ => return None,
    };
    if *status > 3 {
        return None;
    }
    Some((
        [fixed(&xyz[..4])?, fixed(&xyz[4..8])?, fixed(&xyz[8..])?],
        *status,
    ))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn qmi_endpoints() {
        let start = || Query::WlanCapabilities.start(69, 2, 7, 512).unwrap();
        assert_eq!(start().1, [0, 0, 2, 36, 0, 0, 0]);
        let mut b = [
            2, 0, 2, 36, 0, 18, 0, 2, 4, 0, 0, 0, 0, 0, 16, 8, 0, 1, 2, 0, 0, 3, 0, 0, 0,
        ];
        assert_eq!(
            start().0.finish(2, 7, &b),
            Some(Reply::Chip { id: 513, family: 3 })
        );
        assert_eq!(start().0.finish(2, 8, &b), None);
        b[1] = 1;
        assert_eq!(start().0.finish(2, 7, &b), None);
        assert!(Query::ServingSystem.start(69, 2, 7, 512).is_none());
        let nas = || Query::ServingSystem.start(3, 2, 7, 1).unwrap().0;
        let mut b = [
            2, 1, 0, 36, 0, 16, 0, 2, 4, 0, 0, 0, 0, 0, 1, 6, 0, 1, 2, 1, 2, 1, 8,
        ];
        assert!(matches!(
            nas().finish(2, 7, &b),
            Some(Reply::Network {
                interfaces: [8],
                ..
            })
        ));
        b[21] = 2;
        assert!(nas().finish(2, 7, &b).is_none());
    }
    #[test]
    fn h4() {
        assert_eq!(READ_VERSION[1..3], [1, 16]);
        let mut b = [4, 14, 12, 1, 1, 16, 0, 9, 3, 1, 9, 29, 0, 5, 0];
        assert_eq!(version(&b).unwrap().revision, 259);
        for n in 0..b.len() {
            assert_eq!(version(&b[..n]), None)
        }
        b[6] = 1;
        assert_eq!(version(&b), None)
    }
    #[test]
    fn rotation() {
        let mut b = [10, 12, 0, 0, 128, 63, 0, 0, 0, 191, 0, 0, 0, 0, 16, 3];
        assert_eq!(gyro(&b), Some(([65536, -32768, 0], 3)));
        b[5] = 127;
        assert_eq!(gyro(&b), None);
        assert_eq!(gyro(&b[..15]), None)
    }
}
