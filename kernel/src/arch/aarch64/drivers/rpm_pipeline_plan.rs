//! Pure composition of the RPM handshake, request, TX_DATA and acknowledgement
//! plans. There is no transport executor or hardware access in this module.

use super::rpm_gpu_path_plan::{
    AckError, PacketError, Request, decode_rpm_ack, encode_rpm_request,
};
use super::rpm_glink_handshake_plan::Handshake;
use super::rpm_glink_transport_plan::{
    DataError, TxDataFrame, decode_tx_data, encode_tx_data,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PipelineError {
    NotOpen,
    MissingRemoteChannel,
    Packet(PacketError),
    Data(DataError),
    Ack(AckError),
}

impl From<PacketError> for PipelineError {
    fn from(error: PacketError) -> Self {
        Self::Packet(error)
    }
}

impl From<DataError> for PipelineError {
    fn from(error: DataError) -> Self {
        Self::Data(error)
    }
}

impl From<AckError> for PipelineError {
    fn from(error: AckError) -> Self {
        Self::Ack(error)
    }
}

/// One in-flight request. Completion borrows it so an executor can poll an empty
/// FIFO without moving it; the transaction runner sends it once and never retries.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PendingRequest {
    message_id: u32,
    remote_channel_id: u16,
    tx_frame: TxDataFrame,
}

impl PendingRequest {
    pub const fn message_id(&self) -> u32 {
        self.message_id
    }

    pub const fn remote_channel_id(&self) -> u16 {
        self.remote_channel_id
    }

    pub const fn tx_frame(&self) -> &TxDataFrame {
        &self.tx_frame
    }

    /// Validate the whole response before returning its aligned FIFO length.
    /// An error grants no completion and no permission to advance the RX tail.
    pub fn complete(&self, rx_frame: &[u32]) -> Result<Completion, PipelineError> {
        let data = decode_tx_data(rx_frame, self.remote_channel_id)?;
        decode_rpm_ack(data.chunk(), self.message_id)?;
        Ok(Completion {
            message_id: self.message_id,
            rx_fifo_byte_len: data.fifo_byte_len(),
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Completion {
    pub message_id: u32,
    pub rx_fifo_byte_len: usize,
}

/// Build one TX frame only after both channel-opening conditions are complete.
/// This does not reserve FIFO space, write the frame or ring the doorbell.
pub fn prepare_request(
    handshake: &Handshake,
    message_id: u32,
    request: Request,
) -> Result<PendingRequest, PipelineError> {
    if !handshake.is_open() {
        return Err(PipelineError::NotOpen);
    }
    let remote_channel_id = handshake
        .remote_channel_id()
        .ok_or(PipelineError::MissingRemoteChannel)?;
    let rpm_request = encode_rpm_request(message_id, request)?;
    let tx_frame = encode_tx_data(rpm_request.as_words())?;
    Ok(PendingRequest {
        message_id,
        remote_channel_id,
        tx_frame,
    })
}
