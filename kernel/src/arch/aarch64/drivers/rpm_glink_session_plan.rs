//! Bounded RPM GLINK control session and explicit single-request runner.
//!
//! The [`Io`] boundary supplies only message-RAM words, barriers, one RPM
//! doorbell and a one-millisecond wait. [`run`] remains handshake-only. Only
//! [`run_single_request`] encodes and sends one caller-selected RPM request.
//! Unknown/malformed frames are left unconsumed, and no error causes a retry.

use super::rpm_glink_handshake_plan::{
    self, Action, DecodeError, Handshake, HandshakeError, OPEN_REQUEST, Phase, VERSION_ACK,
    VERSION_REQUEST,
};
use super::rpm_glink_transport_plan::{self, RingError};
use super::rpm_gpu_path_plan::Request;
use super::rpm_msg_ram_plan::{self, FifoSnapshot, ProbeError, Snapshot};
use super::rpm_pipeline_plan::{self, PendingRequest, PipelineError};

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
    Pipeline(PipelineError),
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
    PreRequestTimeout,
    RequestTimeout,
    AmbiguousRemoteChannels,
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

impl From<PipelineError> for SessionError {
    fn from(error: PipelineError) -> Self {
        Self::Pipeline(error)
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TransactionReport {
    pub initial: Snapshot,
    pub remote_channel_id: u16,
    pub message_id: u32,
    pub version_polls: u32,
    pub open_polls: u32,
    pub request_polls: u32,
    pub tx_frames: u32,
    pub rx_frames: u32,
    pub final_tx_head: u32,
    pub final_rx_tail: u32,
    pub response_fifo_bytes: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SequenceReport<const N: usize> {
    pub initial: Snapshot,
    pub remote_channel_id: u16,
    pub message_ids: [u32; N],
    pub version_polls: u32,
    pub open_polls: u32,
    pub request_polls: [u32; N],
    pub tx_frames: u32,
    pub rx_frames: u32,
    pub final_tx_head: u32,
    pub final_rx_tail: u32,
    pub response_fifo_bytes: [usize; N],
}

/// The failing request is zero-based. `completed` counts only requests whose
/// exact ACK was consumed; no request after `request_index` was transmitted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SequenceError {
    pub request_index: usize,
    pub message_id: u32,
    pub completed: usize,
    pub source: SessionError,
}

#[derive(Clone, Copy)]
struct RequestOutcome {
    completion: rpm_pipeline_plan::Completion,
    polls: u32,
}

pub(super) struct Session {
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

    fn open<I: Io>(&mut self, io: &mut I) -> Result<(u32, u32), SessionError> {
        self.apply(io, self.handshake.initial_action())?;

        let mut version_polls = 0;
        let mut open_polls = 0;
        while !self.handshake.is_open() {
            let phase = self.handshake.phase();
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
            if !self.receive_one(io)? {
                io.wait_1ms();
            }
        }
        Ok((version_polls, open_polls))
    }

    /// Drain controls already queued behind the opening event, including a
    /// repeated RPM OPEN whose doorbell ran while its predecessor was handled.
    /// Require one empty poll, a 1-ms wait and a second empty poll before the
    /// uniqueness check can authorize TX_DATA. Continuous traffic is bounded.
    fn await_pre_request_quiescence<I: Io>(&mut self, io: &mut I) -> Result<(), SessionError> {
        let mut waited_after_empty = false;
        for _ in 0..PHASE_TIMEOUT_POLLS {
            if !self.handshake.remote_channel_is_unique() {
                return Err(SessionError::AmbiguousRemoteChannels);
            }
            if self.receive_one(io)? {
                waited_after_empty = false;
                continue;
            }
            if waited_after_empty {
                return Ok(());
            }
            waited_after_empty = true;
            io.wait_1ms();
        }
        Err(SessionError::PreRequestTimeout)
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

    fn receive_request_completion<I: Io>(
        &mut self,
        io: &mut I,
        pending: &PendingRequest,
    ) -> Result<Option<rpm_pipeline_plan::Completion>, SessionError> {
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
            return Ok(None);
        }
        if available < 16 {
            return Err(SessionError::TruncatedFrame {
                available,
                frame_len: 16,
            });
        }

        io.sync();
        let mut words = [0u32; rpm_glink_transport_plan::MAX_RX_DATA_WORDS];
        copy_from_fifo(io, fifo, tail, &mut words[..4])?;
        let frame_len =
            rpm_glink_transport_plan::tx_data_frame_len(&[words[0], words[1], words[2], words[3]])
                .map_err(PipelineError::Data)?;
        if available < frame_len as u32 {
            return Err(SessionError::TruncatedFrame {
                available,
                frame_len,
            });
        }
        copy_from_fifo(io, fifo, tail, &mut words[..frame_len / 4])?;
        let completion = pending.complete(&words[..frame_len / 4])?;

        // Only a matching RCID, complete unfragmented frame and exact msg# ACK
        // authorize this consumer update. Every error above leaves RX intact.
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
        Ok(Some(completion))
    }

    fn transact<I: Io>(
        &mut self,
        io: &mut I,
        message_id: u32,
        request: Request,
    ) -> Result<RequestOutcome, SessionError> {
        self.await_pre_request_quiescence(io)?;
        if !self.handshake.remote_channel_is_unique() {
            return Err(SessionError::AmbiguousRemoteChannels);
        }
        let pending = rpm_pipeline_plan::prepare_request(&self.handshake, message_id, request)?;
        self.send(io, pending.tx_frame().as_words())?;

        let mut polls = 0;
        let completion = loop {
            if polls >= PHASE_TIMEOUT_POLLS {
                return Err(SessionError::RequestTimeout);
            }
            polls += 1;
            if let Some(completion) = self.receive_request_completion(io, &pending)? {
                break completion;
            }
            io.wait_1ms();
        };
        Ok(RequestOutcome { completion, polls })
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
    let (version_polls, open_polls) = session.open(io)?;
    session.report(version_polls, open_polls)
}

/// Open one unambiguous RPM channel, send exactly one request, and accept only
/// its matching unfragmented TX_DATA/msg# response. The request phase has the
/// same 1000-ms bound. No response timeout, malformed frame or RPM error causes
/// a second send, a FIFO purge, a level vote or any GPU-clock/firmware action.
pub fn run_single_request<I: Io>(
    io: &mut I,
    message_id: u32,
    request: Request,
) -> Result<TransactionReport, SessionError> {
    let report = run_requests(io, message_id, [request]).map_err(|error| error.source)?;
    Ok(TransactionReport {
        initial: report.initial,
        remote_channel_id: report.remote_channel_id,
        message_id: report.message_ids[0],
        version_polls: report.version_polls,
        open_polls: report.open_polls,
        request_polls: report.request_polls[0],
        tx_frames: report.tx_frames,
        rx_frames: report.rx_frames,
        final_tx_head: report.final_tx_head,
        final_rx_tail: report.final_rx_tail,
        response_fifo_bytes: report.response_fifo_bytes[0],
    })
}

/// Execute a fixed three-request sequence on one fresh GLINK channel. Before
/// every send, queued controls are drained and the channel must remain unique.
/// Only the exact ACK for the current msg# authorizes preparation of the next
/// request. Any error identifies its stage and prevents all subsequent sends.
pub fn run_three_requests<I: Io>(
    io: &mut I,
    first_message_id: u32,
    requests: [Request; 3],
) -> Result<SequenceReport<3>, SequenceError> {
    run_requests(io, first_message_id, requests)
}

/// Execute the fixed seven-request lowest-OPP VDDCX/EBI/BIMC sequence. Each
/// stage has exactly the same ACK, quiescence and fail-stop rules as the
/// three-request VDDCX sequence; this executor performs no MMIO clock access.
pub fn run_seven_requests<I: Io>(
    io: &mut I,
    first_message_id: u32,
    requests: [Request; 7],
) -> Result<SequenceReport<7>, SequenceError> {
    run_requests(io, first_message_id, requests)
}

pub(super) fn run_requests<I: Io, const N: usize>(
    io: &mut I,
    first_message_id: u32,
    requests: [Request; N],
) -> Result<SequenceReport<N>, SequenceError> {
    open_and_run(io, first_message_id, requests).map(|(report, _)| report)
}

pub(super) fn open_and_run<I: Io, const N: usize>(
    io: &mut I,
    first_message_id: u32,
    requests: [Request; N],
) -> Result<(SequenceReport<N>, Session), SequenceError> {
    let mut session = Session::new(io).map_err(|source| SequenceError {
        request_index: 0,
        message_id: first_message_id,
        completed: 0,
        source,
    })?;
    let (version_polls, open_polls) = session.open(io).map_err(|source| SequenceError {
        request_index: 0,
        message_id: first_message_id,
        completed: 0,
        source,
    })?;
    let remote_channel_id = session
        .handshake
        .remote_channel_id()
        .ok_or(SessionError::MissingRemoteChannel)
        .map_err(|source| SequenceError {
            request_index: 0,
            message_id: first_message_id,
            completed: 0,
            source,
        })?;
    let mut message_ids = [0; N];
    let mut request_polls = [0; N];
    let mut response_fifo_bytes = [0; N];

    for (index, request) in requests.into_iter().enumerate() {
        // prepare_request rejects zero, including the overflow sentinel here.
        let message_id = first_message_id.checked_add(index as u32).unwrap_or(0);
        message_ids[index] = message_id;
        let outcome = session
            .transact(io, message_id, request)
            .map_err(|source| SequenceError {
                request_index: index,
                message_id,
                completed: index,
                source,
            })?;
        request_polls[index] = outcome.polls;
        response_fifo_bytes[index] = outcome.completion.rx_fifo_byte_len;
    }

    Ok((
        SequenceReport {
            initial: session.initial,
            remote_channel_id,
            message_ids,
            version_polls,
            open_polls,
            request_polls,
            tx_frames: session.tx_frames,
            rx_frames: session.rx_frames,
            final_tx_head: session.tx_head,
            final_rx_tail: session.rx_tail,
            response_fifo_bytes,
        },
        session,
    ))
}

// The read-only check and the explicit one-shot XO transaction are separate.
#[cfg(any(test, feature = "rpm_gpu_desktop_probe"))]
impl Session {
    fn check_channel(&self, read: impl FnMut(u64) -> u32) -> Result<(), u32> {
        let now = rpm_msg_ram_plan::decode(read).map_err(|_| 0u32)?;
        let old = self.initial;
        if (now.tx.offset, now.tx.size, now.rx.offset, now.rx.size)
            != (old.tx.offset, old.tx.size, old.rx.offset, old.rx.size)
            || now.tx.head != self.tx_head
            || now.tx.tail != self.tx_head
            || now.rx.tail != self.rx_tail
            || now.rx.head != self.rx_tail
            || now.tx.offset + 8 + now.tx.size > now.rx.offset
        {
            return Err(0);
        }
        Ok(())
    }

    pub(super) fn audio_check(
        &self,
        mut read: impl FnMut(u64) -> u32,
    ) -> Result<(u32, u32, u32), u32> {
        self.check_channel(&mut read)?;
        let mut bytes = 0;
        for (i, vote) in super::topaz_audio_power::xo_enable().into_iter().enumerate() {
            let id = 8 + i as u32;
            let pending =
                rpm_pipeline_plan::prepare_request(&self.handshake, id, vote).map_err(|_| id)?;
            let frame = core::hint::black_box(pending.tx_frame().as_words());
            let len = frame.len() as u32 * 4;
            if len != 56
                || frame[2] != 40
                || frame[6] != id
                || frame[12] != 4
                || vote.value != super::rpm_gpu_path_plan::Value::U32(frame[13])
            {
                return Err(id);
            }
            bytes += len;
        }
        // The consumed FIFO slots are only historical evidence, never live ACKs.
        // On this Topaz boot the seven requests follow 48 control bytes and
        // seven 40-byte replies follow 72 control bytes. Reject other layouts.
        let (tx, rx) = (self.initial.tx, self.initial.rx);
        if self.tx_head != 456 || self.rx_tail != 352 || tx.size < 456 || rx.size < 352 {
            return Err(0);
        }
        let mut sent = 0;
        let mut replies = 0;
        let mut cursor = 48u64;
        for (i, vote) in super::rpm_gpu_path_plan::gpu_lowest_opp_rpm_requests()
            .into_iter()
            .enumerate()
        {
            let id = i as u32 + 1;
            let pending =
                rpm_pipeline_plan::prepare_request(&self.handshake, id, vote).map_err(|_| id)?;
            let frame = pending.tx_frame().as_words();
            let end = cursor + frame.len() as u64 * 4;
            if end > 456 {
                return Err(0);
            }
            if frame
                .iter()
                .enumerate()
                .all(|(j, w)| read(tx.offset + 8 + cursor + 4 * j as u64) == *w)
            {
                sent += 1;
            }
            cursor = end;
            let raw: [u32; 10] =
                core::array::from_fn(|j| read(rx.offset + 8 + 72 + 40 * i as u64 + 4 * j as u64));
            if pending.complete(&raw).is_ok() {
                replies += 1;
            }
        }
        self.check_channel(read)?;
        Ok((bytes, sent, replies))
    }

    // Consume this session even on timeout. A late reply must never be
    // mistaken for confirmation of a second attempt.
    pub(super) fn enable_xo<I: Io>(mut self, io: &mut I) -> Result<(), u32> {
        if self.audio_check(|a| io.read32(a))? != (112, 7, 7) {
            return Err(0);
        }
        for (i, vote) in super::topaz_audio_power::xo_enable().into_iter().enumerate() {
            let id = 8 + i as u32;
            self.check_channel(|a| io.read32(a)).map_err(|_| id)?;
            self.transact(io, id, vote).map_err(|_| id)?;
        }
        Ok(())
    }

    // The failed V50 sequence is retained only for host regression tests.
    #[cfg(test)]
    pub(super) fn audio_pulse<I: Io>(mut self, io: &mut I) -> Result<(), u32> {
        self.check_channel(|a| io.read32(a))?;
        for (i, vote) in super::topaz_audio_power::pulse().into_iter().enumerate() {
            let id = 8 + i as u32;
            self.transact(io, id, vote).map_err(|_| id)?;
        }
        Ok(())
    }
}
