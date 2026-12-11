//! Pure, strict GLINK v1 handshake plan for the SM6225 RPM channel.
//!
//! This module contains no MMIO, FIFO writes, doorbell or RPM resource request.
//! Construction is impossible unless all four FIFO head/tail words are zero.
//! A future executor must bound its polls and stop after every reported error.

pub const GLINK_VERSION: u16 = 1;
pub const GLINK_FEATURES: u32 = 0;
pub const LOCAL_CHANNEL_ID: u16 = 1;
pub const CHANNEL_NAME: &[u8; 13] = b"rpm_requests\0";
pub const MAX_NAME_BYTES: usize = 16;

pub const CMD_VERSION: u16 = 0;
pub const CMD_VERSION_ACK: u16 = 1;
pub const CMD_OPEN: u16 = 2;
pub const CMD_OPEN_ACK: u16 = 4;

pub const VERSION_REQUEST: [u32; 2] = [command_word(CMD_VERSION, GLINK_VERSION), 0];
pub const VERSION_ACK: [u32; 2] = [command_word(CMD_VERSION_ACK, GLINK_VERSION), 0];
pub const OPEN_REQUEST: [u32; 6] = [
    command_word(CMD_OPEN, LOCAL_CHANNEL_ID),
    CHANNEL_NAME.len() as u32,
    0x5f6d_7072, // "rpm_"
    0x7571_6572, // "requ"
    0x7374_7365, // "ests"
    0,
];

pub const fn command_word(command: u16, parameter: u16) -> u32 {
    command as u32 | ((parameter as u32) << 16)
}

pub const fn open_ack(remote_channel_id: u16) -> [u32; 2] {
    [command_word(CMD_OPEN_ACK, remote_channel_id), 0]
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    Version {
        version: u16,
        features: u32,
    },
    VersionAck {
        version: u16,
        features: u32,
    },
    Open {
        remote_channel_id: u16,
        name: [u8; MAX_NAME_BYTES],
        name_len: usize,
    },
    OpenAck {
        local_channel_id: u16,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EventKind {
    Version,
    VersionAck,
    Open,
    OpenAck,
}

impl Event {
    pub const fn kind(&self) -> EventKind {
        match self {
            Self::Version { .. } => EventKind::Version,
            Self::VersionAck { .. } => EventKind::VersionAck,
            Self::Open { .. } => EventKind::Open,
            Self::OpenAck { .. } => EventKind::OpenAck,
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub struct ChannelName {
    bytes: [u8; MAX_NAME_BYTES],
    len: usize,
}

impl ChannelName {
    const fn new(bytes: [u8; MAX_NAME_BYTES], len: usize) -> Self {
        Self { bytes, len }
    }
}

impl core::fmt::Debug for ChannelName {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let text_len = self.len.saturating_sub(1).min(self.bytes.len());
        match core::str::from_utf8(&self.bytes[..text_len]) {
            Ok(name) => core::fmt::Debug::fmt(name, formatter),
            Err(_) => formatter
                .debug_list()
                .entries(&self.bytes[..text_len])
                .finish(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DecodeError {
    TooShort,
    WrongLength,
    UnsupportedCommand(u16),
    NonzeroParameter,
    InvalidNameLength(u32),
    MissingTerminator,
    NonzeroPadding,
}

/// Determine the complete FIFO size from the first two words. Unknown commands,
/// malformed OPEN lengths and data frames are rejected before a consumer can
/// advance its tail. The result is at most 24 bytes for this strict dialect.
pub fn control_frame_len(header: &[u32; 2]) -> Result<usize, DecodeError> {
    match header[0] as u16 {
        CMD_VERSION | CMD_VERSION_ACK | CMD_OPEN_ACK => Ok(8),
        CMD_OPEN => {
            if header[1] >> 16 != 0 {
                return Err(DecodeError::NonzeroParameter);
            }
            let name_len = header[1] & 0xffff;
            if name_len == 0 || name_len as usize > MAX_NAME_BYTES {
                return Err(DecodeError::InvalidNameLength(name_len));
            }
            Ok((8 + name_len as usize + 7) & !7)
        }
        command => Err(DecodeError::UnsupportedCommand(command)),
    }
}

/// Decode exactly one control frame, including its aligned padding. Data frames
/// and unknown commands are rejected rather than consumed or silently discarded.
pub fn decode_frame(words: &[u32]) -> Result<Event, DecodeError> {
    if words.len() < 2 {
        return Err(DecodeError::TooShort);
    }
    let command = words[0] as u16;
    let parameter = (words[0] >> 16) as u16;
    let frame_len = control_frame_len(&[words[0], words[1]])?;
    if words.len() * 4 != frame_len {
        return Err(DecodeError::WrongLength);
    }
    match command {
        CMD_VERSION | CMD_VERSION_ACK => {
            if words.len() != 2 {
                return Err(DecodeError::WrongLength);
            }
            if command == CMD_VERSION {
                Ok(Event::Version {
                    version: parameter,
                    features: words[1],
                })
            } else {
                Ok(Event::VersionAck {
                    version: parameter,
                    features: words[1],
                })
            }
        }
        CMD_OPEN => {
            if words[1] >> 16 != 0 {
                return Err(DecodeError::NonzeroParameter);
            }
            let name_len = words[1] & 0xffff;
            if name_len == 0 || name_len as usize > MAX_NAME_BYTES {
                return Err(DecodeError::InvalidNameLength(name_len));
            }
            let frame_bytes = (8 + name_len as usize + 7) & !7;
            if words.len() != frame_bytes / 4 {
                return Err(DecodeError::WrongLength);
            }
            let mut payload = [0u8; MAX_NAME_BYTES];
            let payload_len = frame_bytes - 8;
            for (index, byte) in payload.iter_mut().take(payload_len).enumerate() {
                *byte = (words[2 + index / 4] >> ((index % 4) * 8)) as u8;
            }
            let name_len = name_len as usize;
            if payload[name_len - 1] != 0 {
                return Err(DecodeError::MissingTerminator);
            }
            if payload[name_len..].iter().any(|byte| *byte != 0) {
                return Err(DecodeError::NonzeroPadding);
            }
            Ok(Event::Open {
                remote_channel_id: parameter,
                name: payload,
                name_len,
            })
        }
        CMD_OPEN_ACK => {
            if words.len() != 2 {
                return Err(DecodeError::WrongLength);
            }
            if words[1] != 0 {
                return Err(DecodeError::NonzeroParameter);
            }
            Ok(Event::OpenAck {
                local_channel_id: parameter,
            })
        }
        _ => Err(DecodeError::UnsupportedCommand(command)),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    AwaitVersion,
    AwaitOpen,
    Open,
    Failed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    None,
    SendVersion,
    SendVersionAckAndOpen,
    SendOpen,
    SendOpenAck(u16),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HandshakeError {
    FifoNotUntouched,
    UnexpectedEvent { phase: Phase, event: EventKind },
    UnsupportedVersion(u16),
    UnsupportedFeatures(u32),
    WrongChannel {
        remote_channel_id: u16,
        name_len: usize,
        name: ChannelName,
    },
    DuplicateOpen {
        previous_remote_channel_id: u16,
        remote_channel_id: u16,
    },
    WrongLocalChannel(u16),
    Finished,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Handshake {
    phase: Phase,
    open_ack: bool,
    remote_open: bool,
    remote_channel_id: Option<u16>,
}

impl Handshake {
    /// Refuse any second negotiation on a link used since boot. The initial
    /// action is always SendVersion; this constructor itself performs no I/O.
    pub const fn new(
        tx_tail: u32,
        tx_head: u32,
        rx_tail: u32,
        rx_head: u32,
    ) -> Result<Self, HandshakeError> {
        if tx_tail != 0 || tx_head != 0 || rx_tail != 0 || rx_head != 0 {
            return Err(HandshakeError::FifoNotUntouched);
        }
        Ok(Self {
            phase: Phase::AwaitVersion,
            open_ack: false,
            remote_open: false,
            remote_channel_id: None,
        })
    }

    pub const fn initial_action(&self) -> Action {
        Action::SendVersion
    }

    pub const fn phase(&self) -> Phase {
        self.phase
    }

    pub const fn is_open(&self) -> bool {
        matches!(self.phase, Phase::Open)
    }

    pub const fn remote_channel_id(&self) -> Option<u16> {
        self.remote_channel_id
    }

    const fn check_version(version: u16, features: u32) -> Result<(), HandshakeError> {
        if version != GLINK_VERSION {
            return Err(HandshakeError::UnsupportedVersion(version));
        }
        if features != GLINK_FEATURES {
            return Err(HandshakeError::UnsupportedFeatures(features));
        }
        Ok(())
    }

    fn finish_if_ready(&mut self) {
        if self.phase == Phase::AwaitOpen && self.open_ack && self.remote_open {
            self.phase = Phase::Open;
        }
    }

    fn handle_inner(&mut self, event: Event) -> Result<Action, HandshakeError> {
        match event {
            Event::Version { version, features } => {
                if self.phase != Phase::AwaitVersion {
                    return Err(HandshakeError::UnexpectedEvent {
                        phase: self.phase,
                        event: event.kind(),
                    });
                }
                Self::check_version(version, features)?;
                self.phase = Phase::AwaitOpen;
                Ok(Action::SendVersionAckAndOpen)
            }
            Event::VersionAck { version, features } => {
                Self::check_version(version, features)?;
                match self.phase {
                    Phase::AwaitVersion => {
                        self.phase = Phase::AwaitOpen;
                        Ok(Action::SendOpen)
                    }
                    // The RPM may repeat an identical negotiation ACK after
                    // OPEN. It is already satisfied and requires no response.
                    Phase::AwaitOpen => Ok(Action::None),
                    Phase::Open | Phase::Failed => Err(HandshakeError::UnexpectedEvent {
                        phase: self.phase,
                        event: event.kind(),
                    }),
                }
            }
            Event::Open {
                remote_channel_id,
                name,
                name_len,
            } => {
                if self.phase != Phase::AwaitVersion && self.phase != Phase::AwaitOpen {
                    return Err(HandshakeError::UnexpectedEvent {
                        phase: self.phase,
                        event: event.kind(),
                    });
                }
                if let Some(previous_remote_channel_id) = self.remote_channel_id {
                    return Err(HandshakeError::DuplicateOpen {
                        previous_remote_channel_id,
                        remote_channel_id,
                    });
                }
                if &name[..name_len] != CHANNEL_NAME {
                    return Err(HandshakeError::WrongChannel {
                        remote_channel_id,
                        name_len,
                        name: ChannelName::new(name, name_len),
                    });
                }
                self.remote_open = true;
                self.remote_channel_id = Some(remote_channel_id);
                self.finish_if_ready();
                Ok(Action::SendOpenAck(remote_channel_id))
            }
            Event::OpenAck { local_channel_id } => {
                if self.phase != Phase::AwaitOpen {
                    return Err(HandshakeError::UnexpectedEvent {
                        phase: self.phase,
                        event: event.kind(),
                    });
                }
                if local_channel_id != LOCAL_CHANNEL_ID || self.open_ack {
                    return Err(HandshakeError::WrongLocalChannel(local_channel_id));
                }
                self.open_ack = true;
                self.finish_if_ready();
                Ok(Action::None)
            }
        }
    }

    /// Apply one decoded event. Every failure is terminal for this diagnostic;
    /// no automatic retry, FIFO purge or resource request is represented.
    pub fn handle(&mut self, event: Event) -> Result<Action, HandshakeError> {
        if self.phase == Phase::Failed || self.phase == Phase::Open {
            return Err(HandshakeError::Finished);
        }
        let result = self.handle_inner(event);
        if result.is_err() {
            self.phase = Phase::Failed;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VERSION_REPLY: Event = Event::VersionAck {
        version: 1,
        features: 0,
    };

    fn remote_open(remote_channel_id: u16) -> Event {
        let mut name = [0; MAX_NAME_BYTES];
        name[..CHANNEL_NAME.len()].copy_from_slice(CHANNEL_NAME);
        Event::Open {
            remote_channel_id,
            name,
            name_len: CHANNEL_NAME.len(),
        }
    }

    fn after_version() -> Handshake {
        let mut handshake = Handshake::new(0, 0, 0, 0).unwrap();
        assert_eq!(handshake.handle(VERSION_REPLY), Ok(Action::SendOpen));
        handshake
    }

    #[test]
    fn outgoing_words_match_the_reference_transport() {
        assert_eq!(VERSION_REQUEST, [0x0001_0000, 0]);
        assert_eq!(VERSION_ACK, [0x0001_0001, 0]);
        assert_eq!(
            OPEN_REQUEST,
            [0x0001_0002, 13, 0x5f6d_7072, 0x7571_6572, 0x7374_7365, 0]
        );
        assert_eq!(open_ack(7), [0x0007_0004, 0]);
    }

    #[test]
    fn decoder_accepts_version_open_and_open_ack_frames() {
        assert_eq!(
            decode_frame(&VERSION_REQUEST),
            Ok(Event::Version {
                version: 1,
                features: 0,
            })
        );
        assert_eq!(decode_frame(&VERSION_ACK), Ok(VERSION_REPLY));
        assert_eq!(decode_frame(&OPEN_REQUEST), Ok(remote_open(1)));
        assert_eq!(
            decode_frame(&open_ack(1)),
            Ok(Event::OpenAck {
                local_channel_id: 1,
            })
        );
    }

    #[test]
    fn decoder_handles_shorter_aligned_control_frames() {
        let event = decode_frame(&[command_word(CMD_OPEN, 5), 2, 0x0000_0078, 0]);
        match event {
            Ok(Event::Open {
                remote_channel_id,
                name,
                name_len,
            }) => {
                assert_eq!(remote_channel_id, 5);
                assert_eq!(name_len, 2);
                assert_eq!(&name[..name_len], b"x\0");
            }
            other => panic!("unexpected decode result: {other:?}"),
        }
    }

    #[test]
    fn frame_header_sizes_are_bounded_before_fifo_consumption() {
        assert_eq!(control_frame_len(&VERSION_REQUEST), Ok(8));
        assert_eq!(control_frame_len(&VERSION_ACK), Ok(8));
        assert_eq!(control_frame_len(&open_ack(1)), Ok(8));
        assert_eq!(
            control_frame_len(&[OPEN_REQUEST[0], OPEN_REQUEST[1]]),
            Ok(24)
        );
        assert_eq!(
            control_frame_len(&[command_word(CMD_OPEN, 1), 17]),
            Err(DecodeError::InvalidNameLength(17))
        );
        assert_eq!(
            control_frame_len(&[command_word(9, 1), 0]),
            Err(DecodeError::UnsupportedCommand(9))
        );
    }

    #[test]
    fn decoder_rejects_truncation_bad_lengths_and_unknown_commands() {
        assert_eq!(decode_frame(&[0]), Err(DecodeError::TooShort));
        assert_eq!(
            decode_frame(&[VERSION_REQUEST[0], 0, 0]),
            Err(DecodeError::WrongLength)
        );
        assert_eq!(
            decode_frame(&[command_word(9, 1), 0]),
            Err(DecodeError::UnsupportedCommand(9))
        );
        let mut open = OPEN_REQUEST;
        open[1] = 17;
        assert_eq!(decode_frame(&open), Err(DecodeError::InvalidNameLength(17)));
    }

    #[test]
    fn decoder_requires_terminated_names_and_zero_padding() {
        let mut unterminated = OPEN_REQUEST;
        unterminated[5] = 1;
        assert_eq!(
            decode_frame(&unterminated),
            Err(DecodeError::MissingTerminator)
        );
        let mut padded = OPEN_REQUEST;
        padded[5] = 0x0100_0000;
        assert_eq!(decode_frame(&padded), Err(DecodeError::NonzeroPadding));
        let mut priority = OPEN_REQUEST;
        priority[1] |= 1 << 16;
        assert_eq!(decode_frame(&priority), Err(DecodeError::NonzeroParameter));
    }

    #[test]
    fn every_nonzero_fifo_word_blocks_construction() {
        for headers in [[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 0], [0, 0, 0, 1]] {
            assert_eq!(
                Handshake::new(headers[0], headers[1], headers[2], headers[3]),
                Err(HandshakeError::FifoNotUntouched)
            );
        }
        let handshake = Handshake::new(0, 0, 0, 0).unwrap();
        assert_eq!(handshake.initial_action(), Action::SendVersion);
        assert_eq!(handshake.phase(), Phase::AwaitVersion);
    }

    #[test]
    fn local_version_ack_leads_to_one_open_request() {
        let handshake = after_version();
        assert_eq!(handshake.phase(), Phase::AwaitOpen);
        assert!(!handshake.is_open());
    }

    #[test]
    fn remote_version_requires_ack_before_open() {
        let mut handshake = Handshake::new(0, 0, 0, 0).unwrap();
        assert_eq!(
            handshake.handle(Event::Version {
                version: 1,
                features: 0,
            }),
            Ok(Action::SendVersionAckAndOpen)
        );
        assert_eq!(handshake.phase(), Phase::AwaitOpen);
    }

    #[test]
    fn both_open_ack_orders_complete_the_same_handshake() {
        let mut ack_first = after_version();
        assert_eq!(
            ack_first.handle(Event::OpenAck {
                local_channel_id: 1,
            }),
            Ok(Action::None)
        );
        assert!(!ack_first.is_open());
        assert_eq!(ack_first.handle(remote_open(9)), Ok(Action::SendOpenAck(9)));
        assert!(ack_first.is_open());
        assert_eq!(ack_first.remote_channel_id(), Some(9));

        let mut remote_first = after_version();
        assert_eq!(
            remote_first.handle(remote_open(9)),
            Ok(Action::SendOpenAck(9))
        );
        assert!(!remote_first.is_open());
        assert_eq!(
            remote_first.handle(Event::OpenAck {
                local_channel_id: 1,
            }),
            Ok(Action::None)
        );
        assert!(remote_first.is_open());
        assert_eq!(remote_first.remote_channel_id(), Some(9));
    }

    #[test]
    fn remote_open_may_arrive_while_version_is_pending() {
        let mut handshake = Handshake::new(0, 0, 0, 0).unwrap();
        assert_eq!(handshake.handle(remote_open(3)), Ok(Action::SendOpenAck(3)));
        assert_eq!(handshake.handle(VERSION_REPLY), Ok(Action::SendOpen));
        assert!(!handshake.is_open());
        assert_eq!(
            handshake.handle(Event::OpenAck {
                local_channel_id: 1,
            }),
            Ok(Action::None)
        );
        assert!(handshake.is_open());
    }

    #[test]
    fn unexpected_event_reports_its_exact_phase_and_kind() {
        let mut handshake = Handshake::new(0, 0, 0, 0).unwrap();
        assert_eq!(
            handshake.handle(Event::OpenAck { local_channel_id: 1 }),
            Err(HandshakeError::UnexpectedEvent {
                phase: Phase::AwaitVersion,
                event: EventKind::OpenAck,
            })
        );

        let mut handshake = after_version();
        assert_eq!(
            handshake.handle(Event::Version {
                version: 1,
                features: 0,
            }),
            Err(HandshakeError::UnexpectedEvent {
                phase: Phase::AwaitOpen,
                event: EventKind::Version,
            })
        );
    }

    #[test]
    fn duplicate_version_ack_while_opening_is_an_exact_noop() {
        let mut handshake = after_version();
        assert_eq!(handshake.handle(VERSION_REPLY), Ok(Action::None));
        assert_eq!(handshake.phase(), Phase::AwaitOpen);
        assert_eq!(
            handshake.handle(Event::OpenAck {
                local_channel_id: 1,
            }),
            Ok(Action::None)
        );
        assert_eq!(handshake.handle(VERSION_REPLY), Ok(Action::None));
        assert_eq!(handshake.handle(remote_open(9)), Ok(Action::SendOpenAck(9)));
        assert!(handshake.is_open());

        for event in [
            Event::VersionAck {
                version: 0,
                features: 0,
            },
            Event::VersionAck {
                version: 1,
                features: 2,
            },
        ] {
            let mut invalid = after_version();
            assert!(invalid.handle(event).is_err());
            assert_eq!(invalid.phase(), Phase::Failed);
        }
    }

    #[test]
    fn unsupported_negotiation_and_wrong_channel_are_terminal() {
        for event in [
            Event::VersionAck {
                version: 0,
                features: 0,
            },
            Event::VersionAck {
                version: 1,
                features: 2,
            },
            Event::OpenAck {
                local_channel_id: 2,
            },
        ] {
            let mut handshake = Handshake::new(0, 0, 0, 0).unwrap();
            assert!(handshake.handle(event).is_err());
            assert_eq!(handshake.phase(), Phase::Failed);
            assert_eq!(
                handshake.handle(VERSION_REPLY),
                Err(HandshakeError::Finished)
            );
        }

        let mut wrong_name = after_version();
        let mut event = remote_open(4);
        if let Event::Open { name, .. } = &mut event {
            name[0] = b'X';
        }
        let error = wrong_name.handle(event);
        assert!(matches!(
            error,
            Err(HandshakeError::WrongChannel {
                remote_channel_id: 4,
                name_len: 13,
                ..
            })
        ));
        let diagnostic = std::format!("{error:?}");
        assert!(diagnostic.contains("\"Xpm_requests\""));
        assert_eq!(wrong_name.phase(), Phase::Failed);
    }

    #[test]
    fn duplicate_or_post_open_events_never_restart_the_plan() {
        let mut duplicate = after_version();
        assert!(duplicate.handle(remote_open(3)).is_ok());
        assert_eq!(
            duplicate.handle(remote_open(3)),
            Err(HandshakeError::DuplicateOpen {
                previous_remote_channel_id: 3,
                remote_channel_id: 3,
            })
        );
        assert_eq!(duplicate.phase(), Phase::Failed);

        let mut complete = after_version();
        assert!(complete.handle(remote_open(3)).is_ok());
        assert_eq!(
            complete.handle(Event::OpenAck {
                local_channel_id: 1,
            }),
            Ok(Action::None)
        );
        assert_eq!(
            complete.handle(VERSION_REPLY),
            Err(HandshakeError::Finished)
        );
        assert!(complete.is_open());
    }
}
