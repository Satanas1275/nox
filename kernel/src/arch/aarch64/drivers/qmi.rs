//! QMI over QRTR (no QMUX prefix). Validate the whole datagram before
//! exposing borrowed TLVs. See include/linux/soc/qcom/qmi.h.
#[derive(Debug, PartialEq)]
pub struct Message<'a> {
    pub kind: u8,
    pub transaction: u16,
    pub id: u16,
    payload: &'a [u8],
}
fn le(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}
impl<'a> Message<'a> {
    pub fn parse(b: &'a [u8]) -> Option<Self> {
        let payload = b.get(7..)?;
        if !matches!(b[0], 0 | 2 | 4) || le(&b[5..]) as usize != payload.len() {
            return None;
        }
        let mut rest = payload;
        while !rest.is_empty() {
            let length = le(rest.get(1..3)?) as usize;
            rest = rest.get(3 + length..)?;
        }
        Some(Self {
            kind: b[0],
            transaction: le(&b[1..]),
            id: le(&b[3..]),
            payload,
        })
    }
    pub fn fields(&self) -> impl Iterator<Item = (u8, &'a [u8])> {
        let mut rest = self.payload;
        core::iter::from_fn(move || {
            let tag = *rest.first()?;
            let n = le(&rest[1..]) as usize;
            let (field, next) = rest[3..].split_at(n);
            rest = next;
            Some((tag, field))
        })
    }
    pub fn result(&self, transaction: u16, id: u16) -> Option<Result<(), u16>> {
        if self.kind != 2 || self.transaction != transaction || self.id != id {
            return None;
        }
        let mut fields = self.fields().filter(|(tag, _)| *tag == 2);
        let (_, v) = fields.next()?;
        if fields.next().is_some() || v.len() != 4 {
            return None;
        }
        match (le(v), le(&v[2..])) {
            (0, 0) => Some(Ok(())),
            (1, error) => Some(Err(error)),
            _ => None,
        }
    }
}

// Strict subset measured on Topaz, docs/proximity.md. Input starts
// at the framed SSC event payload, not at an arbitrary byte in a TLV.
#[derive(Debug, PartialEq)]
pub struct Proximity {
    pub near: bool,
    pub distance: u32,
    pub accuracy: u8,
}
fn varint(bytes: &mut &[u8]) -> Option<u32> {
    let mut value = 0;
    for shift in (0..=28).step_by(7) {
        let (&b, tail) = bytes.split_first()?;
        *bytes = tail;
        if shift == 28 && b > 15 {
            return None;
        }
        value |= ((b & 127) as u32) << shift;
        if b & 128 == 0 {
            return Some(value);
        }
    }
    None
}
pub fn proximity(mut b: &[u8]) -> Option<Proximity> {
    if varint(&mut b)? != 26 || varint(&mut b)? as usize != b.len() {
        return None;
    }
    let mut values = [None; 3];
    while !b.is_empty() {
        let index = match varint(&mut b)? {
            8 => 0,
            16 => 1,
            24 => 2,
            _ => return None,
        };
        if values[index].replace(varint(&mut b)?).is_some() {
            return None;
        }
    }
    let [Some(near), Some(distance), Some(accuracy)] = values else {
        return None;
    };
    if near > 1 || accuracy > 3 {
        return None;
    }
    Some(Proximity {
        near: near == 1,
        distance,
        accuracy: accuracy as u8,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn response() {
        let mut data = [2, 2, 1, 7, 0, 10, 0, 16, 0, 0, 2, 4, 0, 0, 0, 0, 0];
        let m = Message::parse(&data).unwrap();
        assert_eq!(m.fields().count(), 2);
        assert_eq!(m.result(258, 7), Some(Ok(())));
        assert_eq!(m.result(2, 7), None);
        data[13] = 1;
        data[15] = 42;
        assert_eq!(Message::parse(&data).unwrap().result(258, 7), Some(Err(42)));
        data[11] = 5;
        assert!(Message::parse(&data).is_none());
    }
    #[test]
    fn duplicate_or_truncated() {
        let b = [
            2, 1, 0, 1, 0, 14, 0, 2, 4, 0, 0, 0, 0, 0, 2, 4, 0, 0, 0, 0, 0,
        ];
        for n in 0..b.len() {
            assert!(Message::parse(&b[..n]).is_none());
        }
        assert_eq!(Message::parse(&b).unwrap().result(1, 1), None);
    }
    #[test]
    fn measured_overlap_does_not_infer_near() {
        for d in 12..=17 {
            assert_eq!(
                proximity(&[26, 6, 8, 0, 16, d, 24, 3]),
                Some(Proximity {
                    near: false,
                    distance: d.into(),
                    accuracy: 3
                })
            );
        }
        assert_eq!(
            proximity(&[26, 7, 24, 3, 8, 1, 16, 128, 1])
                .unwrap()
                .distance,
            128
        );
    }
    #[test]
    fn malformed() {
        for b in [
            &[26, 6, 8, 0, 16, 12, 24, 3][..],
            &[26, 10, 8, 1, 16, 255, 255, 255, 255, 16, 24, 3],
            &[26, 6, 8, 1, 8, 1, 24, 3],
            &[26, 6, 8, 2, 16, 1, 24, 3],
        ] {
            for n in 0..b.len() {
                assert_eq!(proximity(&b[..n]), None);
            }
            if b[5] != 12 {
                assert_eq!(proximity(b), None)
            }
        }
    }
}
