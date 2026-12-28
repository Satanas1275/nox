//! Topaz adsp_apps: one AudioReach GET_SPF_STATE exchange on an open GLINK
//! channel. Wire words are little endian. No hardware accesses or fake replies.
//! Linux references: qcom_glink_native.c, apr.h, audioreach.c, q6apm.c.
const GET: u32 = 0x01001021;
const RESPONSE: u32 = 0x02001007;
const BASIC_RESULT: u32 = 0x02001005;
const INTENT: u32 = 5;
const DATA: u32 = 9;
const DONE: u32 = 6;
const DONE_REUSE: u32 = 14;

#[derive(Debug, PartialEq)]
pub enum Error {
    Channel,
    Intent,
    Malformed,
    Unexpected,
    Remote(u32),
}

#[derive(Debug, PartialEq)]
pub enum State {
    Down,
    Ready,
}

/// Both channel IDs must come from the GLINK OPEN exchange. Receive intent
/// 1 is reserved by the caller for this single transaction (no reuse).
pub struct Probe {
    local: u32,
    remote: u32,
    token: u32,
    sent: Option<u32>,
    tx_done: bool,
    replied: bool,
}
impl Probe {
    pub fn new(local: u16, remote: u16, token: u32) -> Result<Self, Error> {
        if local == 0 || remote == 0 {
            return Err(Error::Channel);
        }
        Ok(Self {
            local: u32::from(local) << 16,
            remote: u32::from(remote) << 16,
            token,
            sent: None,
            tx_done: false,
            replied: false,
        })
    }
    pub fn receive_intent(&self) -> [u32; 4] {
        [self.local | INTENT, 1, 512, 1]
    }
    /// Consume the first suitable intent from one complete advertisement.
    pub fn request(&mut self, msg: &[u32]) -> Result<[u32; 14], Error> {
        if self.sent.is_some() {
            return Err(Error::Unexpected);
        }
        if msg.first() != Some(&(self.remote | INTENT)) {
            return Err(Error::Channel);
        }
        if msg.len() < 4 || msg.len() % 2 != 0 || msg[1] as usize != (msg.len() - 2) / 2 {
            return Err(Error::Malformed);
        }
        let id = msg[2..]
            .chunks_exact(2)
            .find(|p| p[0] >= 40 && p[1] != 0)
            .ok_or(Error::Intent)?[1];
        self.sent = Some(id);
        // 16-byte TX_DATA, 24-byte GPR, 16-byte empty in-band APM command.
        Ok([
            self.local | DATA,
            id,
            40,
            0,
            (40 << 8) | 0x60,
            0x0302,
            1,
            1,
            self.token,
            GET,
            0,
            0,
            0,
            0,
        ])
    }
    pub fn sent_done(&mut self, msg: &[u32]) -> Result<(), Error> {
        if self.tx_done
            || self.sent.is_none()
            || msg.len() != 2
            || ![self.remote | DONE, self.remote | DONE_REUSE].contains(&msg[0])
            || self.sent != Some(msg[1])
        {
            return Err(Error::Unexpected);
        }
        self.tx_done = true;
        Ok(())
    }
    /// A valid negative response still consumes our RX intent. Return its
    /// GLINK acknowledgement separately from the service result.
    pub fn reply(&mut self, msg: &[u32]) -> Result<([u32; 2], Result<State, Error>), Error> {
        if self.sent.is_none() || self.replied {
            return Err(Error::Unexpected);
        }
        if msg.len() != 12
            || msg[3] != 0
            || !matches!(msg[2], 28 | 32)
            || msg[4] != (msg[2] << 8) | 0x60
        {
            return Err(Error::Malformed);
        }
        if msg[0] != self.remote | DATA
            || msg[1] != 1
            || msg[5] != 0x0203
            || msg[6] != 1
            || msg[7] != 1
            || msg[8] != self.token
        {
            return Err(Error::Unexpected);
        }
        let result = match (msg[9], msg[2], msg[10]) {
            (RESPONSE, 28, 0) => Ok(State::Down),
            (RESPONSE, 28, 1) => Ok(State::Ready),
            (BASIC_RESULT, 32, GET) if msg[11] != 0 => Err(Error::Remote(msg[11])),
            _ => return Err(Error::Unexpected),
        };
        self.replied = true;
        Ok(([self.local | DONE, 1], result))
    }
    pub fn complete(&self) -> bool {
        self.tx_done && self.replied
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const INTENTS: [u32; 6] = [0x70005, 2, 24, 2, 512, 31];
    const RX: [u32; 12] = [0x70009, 1, 28, 0, 0x1c60, 0x203, 1, 1, 42, RESPONSE, 1, 0];
    #[test]
    fn response_can_precede_done() {
        let mut p = Probe::new(4, 7, 42).unwrap();
        assert_eq!(p.receive_intent(), [0x40005, 1, 512, 1]);
        assert_eq!(
            p.request(&INTENTS).unwrap(),
            [
                0x40009, 31, 40, 0, 0x2860, 0x302, 1, 1, 42, 0x01001021, 0, 0, 0, 0
            ]
        );
        assert!(p.request(&INTENTS).is_err());
        assert_eq!(p.reply(&RX), Ok(([0x40006, 1], Ok(State::Ready))));
        assert!(p.reply(&RX).is_err());
        assert!(!p.complete());
        assert!(p.sent_done(&[0x70006, 30]).is_err());
        p.sent_done(&[0x7000e, 31]).unwrap();
        assert!(p.complete());
    }
    #[test]
    fn reject_truncation_wrong_token_fragment_and_unknown_service() {
        let mut p = Probe::new(4, 7, 42).unwrap();
        for n in 0..INTENTS.len() {
            assert!(p.request(&INTENTS[..n]).is_err());
        }
        assert_eq!(p.request(&[0x70005, 1, 39, 9]), Err(Error::Intent));
        p.request(&INTENTS).unwrap();
        p.sent_done(&[0x70006, 31]).unwrap();
        for n in 0..RX.len() {
            assert!(p.reply(&RX[..n]).is_err());
        }
        for i in 0..11 {
            let mut r = RX;
            r[i] ^= 4;
            assert!(p.reply(&r).is_err());
        }
        let mut r = RX;
        r[10] = 0;
        assert_eq!(p.reply(&r).unwrap().1, Ok(State::Down));
        assert!(p.complete());
    }
    #[test]
    fn service_failure_is_not_ready() {
        let mut p = Probe::new(4, 7, 42).unwrap();
        p.request(&INTENTS).unwrap();
        let mut r = RX;
        r[2] = 32;
        r[4] = 0x2060;
        r[9] = BASIC_RESULT;
        r[10] = GET;
        r[11] = 3;
        assert_eq!(p.reply(&r), Ok(([0x40006, 1], Err(Error::Remote(3)))));
    }
}
