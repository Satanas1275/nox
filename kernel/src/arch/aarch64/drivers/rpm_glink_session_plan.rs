//! Bounded, resource-free RPM GLINK control session.
//!
//! The [`Io`] boundary supplies only message-RAM words, barriers, one RPM
//! doorbell and a one-millisecond wait. This module never encodes or sends an
//! RPM resource request. Unknown/malformed frames are left unconsumed, and a
//! failed response write also leaves the triggering RX frame unconsumed.

use super::rpm_glink_handshake_plan::{
    self, Action, DecodeError, Handshake, HandshakeError, OPEN_REQUEST, Phase, VERSION_ACK,
    VERSION_REQUEST,
};
use super::rpm_glink_transport_plan::{self, RingError};
use super::rpm_msg_ram_plan::{self, FifoSnapshot, ProbeError, Snapshot};

pub const PHASE_TIMEOUT_POLLS: u32 = 1000;

/// The executor's complete I/O surface. `doorbell` must target RPM mailbox bit
/// zero only; the physical implementation documents its exact address.
pub trait Io {
    fn read32(&mut self, offset: u64) -> u32;
    fn write32(&mut self, offset: u64, value: u32);
    fn sync(&mut self);
    fn doorbell(&mut self);
    fn wait_1ms(&mut self);
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SessionError {
    Probe(ProbeError),
    Handshake(HandshakeError),
    Decode(DecodeError),
    Ring(RingError),
    FifoChangedBeforeStart {
        tx_tail: u32,
        tx_head: u32,
        rx_tail: u32,
        rx_head: u32,
    },
    TxHeadChanged {
        expected: u32,
        observed: u32,
    },
    RxTailChanged {
        expected: u32,
        observed: u32,
    },
    TruncatedFrame {
        available: u32,
        frame_len: usize,
    },
    Timeout(Phase),
    MissingRemoteChannel,
}

impl From<ProbeError> for SessionError {
    fn from(error: ProbeError) -> Self {
        Self::Probe(error)
    }
}

impl From<HandshakeError> for SessionError {
    fn from(error: HandshakeError) -> Self {
        Self::Handshake(error)
    }
}

impl From<DecodeError> for SessionError {
    fn from(error: DecodeError) -> Self {
        Self::Decode(error)
    }
}

impl From<RingError> for SessionError {
    fn from(error: RingError) -> Self {
        Self::Ring(error)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Report {
    pub initial: Snapshot,
    pub remote_channel_id: u16,
    pub version_polls: u32,
    pub open_polls: u32,
    pub tx_frames: u32,
    pub rx_frames: u32,
    pub final_tx_head: u32,
    pub final_rx_tail: u32,
}

struct Session {
    initial: Snapshot,
    handshake: Handshake,
    tx_head: u32,
    rx_tail: u32,
    tx_frames: u32,
    rx_frames: u32,
}

impl Session {
    fn new<I: Io>(io: &mut I) -> Result<Self, SessionError> {
        let initial = rpm_msg_ram_plan::decode(|offset| io.read32(offset))?;
        let handshake = Handshake::new(
            initial.tx.tail,
            initial.tx.head,
            initial.rx.tail,
            initial.rx.head,
        )?;

        // The inventory and constructor are not a permanent authorization. Read
        // all four words again immediately before the first possible FIFO write.
        let tx_tail = io.read32(initial.tx.offset);
        let tx_head = io.read32(initial.tx.offset + 4);
        let rx_tail = io.read32(initial.rx.offset);
        let rx_head = io.read32(initial.rx.offset + 4);
        if tx_tail != 0 || tx_head != 0 || rx_tail != 0 || rx_head != 0 {
            return Err(SessionError::FifoChangedBeforeStart {
                tx_tail,
                tx_head,
                rx_tail,
                rx_head,
            });
        }

        Ok(Self {
            initial,
            handshake,
            tx_head: 0,
            rx_tail: 0,
            tx_frames: 0,
            rx_frames: 0,
        })
    }

    fn send<I: Io>(&mut self, io: &mut I, words: &[u32]) -> Result<(), SessionError> {
        let fifo = self.initial.tx;
        let size = fifo.size as u32;
        let tail = io.read32(fifo.offset);
        let head = io.read32(fifo.offset + 4);
        if head != self.tx_head {
            return Err(SessionError::TxHeadChanged {
                expected: self.tx_head,
                observed: head,
            });
        }
        let frame_len = words.len() as u32 * 4;
        let reservation = rpm_glink_transport_plan::reserve_tx(size, tail, head, frame_len)?;
        copy_to_fifo(io, fifo, head, words)?;
        io.sync();
        io.write32(fifo.offset + 4, reservation.new_head);
        io.sync();
        io.doorbell();
        io.sync();
        self.tx_head = reservation.new_head;
        self.tx_frames += 1;
        Ok(())
    }

    fn apply<I: Io>(&mut self, io: &mut I, action: Action) -> Result<(), SessionError> {
        match action {
            Action::None => Ok(()),
            Action::SendVersion => self.send(io, &VERSION_REQUEST),
            Action::SendVersionAckAndOpen => {
                self.send(io, &VERSION_ACK)?;
                self.send(io, &OPEN_REQUEST)
            }
            Action::SendOpen => self.send(io, &OPEN_REQUEST),
            Action::SendOpenAck(remote_channel_id) => {
                self.send(io, &rpm_glink_handshake_plan::open_ack(remote_channel_id))
            }
        }
    }

    fn receive_one<I: Io>(&mut self, io: &mut I) -> Result<bool, SessionError> {
        let fifo = self.initial.rx;
        let size = fifo.size as u32;
        let tail = io.read32(fifo.offset);
        let head = io.read32(fifo.offset + 4);
        if tail != self.rx_tail {
            return Err(SessionError::RxTailChanged {
                expected: self.rx_tail,
                observed: tail,
            });
        }
        let available = rpm_glink_transport_plan::rx_available(size, tail, head)?;
        if available == 0 {
            return Ok(false);
        }
        if available < 8 {
            return Err(SessionError::TruncatedFrame {
                available,
                frame_len: 8,
            });
        }

        io.sync();
        let mut words = [0u32; OPEN_REQUEST.len()];
        copy_from_fifo(io, fifo, tail, &mut words[..2])?;
        let frame_len = rpm_glink_handshake_plan::control_frame_len(&[words[0], words[1]])?;
        if available < frame_len as u32 {
            return Err(SessionError::TruncatedFrame {
                available,
                frame_len,
            });
        }
        copy_from_fifo(io, fifo, tail, &mut words[..frame_len / 4])?;
        let event = rpm_glink_handshake_plan::decode_frame(&words[..frame_len / 4])?;
        let action = self.handshake.handle(event)?;

        // A frame is consumed only after both strict event handling and every
        // response it required have succeeded. No unknown-command FIFO purge.
        self.apply(io, action)?;
        let new_tail = rpm_glink_transport_plan::consume_rx(size, tail, head, frame_len as u32)?;
        if io.read32(fifo.offset) != tail {
            return Err(SessionError::RxTailChanged {
                expected: tail,
                observed: io.read32(fifo.offset),
            });
        }
        io.sync();
        io.write32(fifo.offset, new_tail);
        io.sync();
        self.rx_tail = new_tail;
        self.rx_frames += 1;
        Ok(true)
    }

    fn report(&self, version_polls: u32, open_polls: u32) -> Result<Report, SessionError> {
        Ok(Report {
            initial: self.initial,
            remote_channel_id: self
                .handshake
                .remote_channel_id()
                .ok_or(SessionError::MissingRemoteChannel)?,
            version_polls,
            open_polls,
            tx_frames: self.tx_frames,
            rx_frames: self.rx_frames,
            final_tx_head: self.tx_head,
            final_rx_tail: self.rx_tail,
        })
    }
}

fn copy_to_fifo<I: Io>(
    io: &mut I,
    fifo: FifoSnapshot,
    offset: u32,
    words: &[u32],
) -> Result<(), SessionError> {
    let segments =
        rpm_glink_transport_plan::segments(fifo.size as u32, offset, words.len() as u32 * 4)?;
    let first_words = segments.first_len as usize / 4;
    for (index, word) in words.iter().enumerate() {
        let at = if index < first_words {
            segments.first_offset as u64 + index as u64 * 4
        } else {
            segments.second_offset as u64 + (index - first_words) as u64 * 4
        };
        io.write32(fifo.offset + 8 + at, *word);
    }
    Ok(())
}

fn copy_from_fifo<I: Io>(
    io: &mut I,
    fifo: FifoSnapshot,
    offset: u32,
    words: &mut [u32],
) -> Result<(), SessionError> {
    let segments =
        rpm_glink_transport_plan::segments(fifo.size as u32, offset, words.len() as u32 * 4)?;
    let first_words = segments.first_len as usize / 4;
    for (index, word) in words.iter_mut().enumerate() {
        let at = if index < first_words {
            segments.first_offset as u64 + index as u64 * 4
        } else {
            segments.second_offset as u64 + (index - first_words) as u64 * 4
        };
        *word = io.read32(fifo.offset + 8 + at);
    }
    Ok(())
}

/// Negotiate GLINK v1 and open `rpm_requests`, then stop. Each version/open
/// phase has its own 1000-poll bound; no resource transaction follows success.
pub fn run<I: Io>(io: &mut I) -> Result<Report, SessionError> {
    let mut session = Session::new(io)?;
    session.apply(io, session.handshake.initial_action())?;

    let mut version_polls = 0;
    let mut open_polls = 0;
    while !session.handshake.is_open() {
        let phase = session.handshake.phase();
        let polls = match phase {
            Phase::AwaitVersion => &mut version_polls,
            Phase::AwaitOpen => &mut open_polls,
            Phase::Open => break,
            Phase::Failed => return Err(SessionError::Handshake(HandshakeError::Finished)),
        };
        if *polls >= PHASE_TIMEOUT_POLLS {
            return Err(SessionError::Timeout(phase));
        }
        *polls += 1;
        if !session.receive_one(io)? {
            io.wait_1ms();
        }
    }
    session.report(version_polls, open_polls)
}
