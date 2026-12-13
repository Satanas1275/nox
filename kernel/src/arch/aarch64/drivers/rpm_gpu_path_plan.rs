//! Pure SM6225 GPU RPM resource descriptors; no transport or hardware access.
//!
//! The Topaz DT includes qcom,sm6115.h and selects "qcom,sm6115-bimc". Its
//! gfx-mem path is therefore BIMC node 4 (qnm_gpu) to node 6 (EBI), not the
//! similarly named nodes in the unused SM6225 GPU-virtual provider.
//!
//! None of these constructors opens GLINK, writes a FIFO or kicks a doorbell.
//! A future executor must first establish and acknowledge the RPM transport.
//! BIMC rates are provider-wide maxima, never a GPU-only value to write blindly.

pub const BIMC_MASTER_GRAPHICS_3D: u32 = 4;
pub const BIMC_SLAVE_EBI_CH0: u32 = 6;

pub const RPM_BUS_SLAVE_REQ: u32 = 0x766c_7362; // "slv"
pub const EBI_RPM_SLAVE_ID: u32 = 0;
pub const RPM_KEY_BW: u32 = 0x0000_7762; // "bw\0"

pub const RPM_MEM_CLK: u32 = 0x326b_6c63; // "clk2"
pub const BIMC_RPM_CLOCK_ID: u32 = 0;
pub const RPM_KEY_RATE_KHZ: u32 = 0x007a_484b; // "KHz\0"

pub const RPMPD_RWCX: u32 = 0x7863_7772; // "rwcx"
pub const VDDCX_RPM_RESOURCE_ID: u32 = 0;
pub const RPMPD_KEY_ENABLE: u32 = 0x6e65_7773; // "swen"
pub const RPMPD_KEY_LEVEL: u32 = 0x6c76_6c76; // "vlvl"
pub const RPM_SMD_LEVEL_LOW_SVS: u32 = 64;

pub const GPU_LOWEST_OPP_HZ: u64 = 320_000_000;
pub const GPU_LOWEST_OPP_PEAK_KBPS: u64 = 4_273_437;
pub const EBI_CHANNELS: u64 = 2;
pub const EBI_BUS_WIDTH: u64 = 4;
pub const BIMC_AB_COEFF_PERCENT: u64 = 153;
pub const RPM_MAX_CLOCK_RATE_KHZ: u64 = i32::MAX as u64;
pub const GPU_LOWEST_OPP_BIMC_RATE_KHZ: u64 = 1_068_359;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum State {
    Active = 0,
    Sleep = 1,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Value {
    U32(u32),
    U64(u64),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Request {
    pub state: State,
    pub resource_type: u32,
    pub resource_id: u32,
    pub key: u32,
    pub value: Value,
}

impl Request {
    pub const fn payload_bytes(&self) -> u32 {
        match self.value {
            Value::U32(_) => 4,
            Value::U64(_) => 8,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlanError {
    BandwidthOverflow,
}

/// Linux rpmpd powers VDDCX on in the active context before applying levels.
pub const fn vddcx_enable() -> Request {
    Request {
        state: State::Active,
        resource_type: RPMPD_RWCX,
        resource_id: VDDCX_RPM_RESOURCE_ID,
        key: RPMPD_KEY_ENABLE,
        value: Value::U32(1),
    }
}

/// The 320 MHz GPU OPP requires low-SVS. The non-AO VDDCX domain votes in both
/// active and sleep contexts. This descriptor does not bypass the enable step.
pub const fn vddcx_low_svs(state: State) -> Request {
    Request {
        state,
        resource_type: RPMPD_RWCX,
        resource_id: VDDCX_RPM_RESOURCE_ID,
        key: RPMPD_KEY_LEVEL,
        value: Value::U32(RPM_SMD_LEVEL_LOW_SVS),
    }
}

/// icc-rpm sends only the path's aggregate average to the EBI slave resource.
/// Peak bandwidth affects the BIMC clock calculation below, not this request.
pub fn ebi_average_bandwidth(state: State, average_kbps: u64) -> Result<Request, PlanError> {
    let average_bps = average_kbps
        .checked_mul(1000)
        .ok_or(PlanError::BandwidthOverflow)?;
    Ok(Request {
        state,
        resource_type: RPM_BUS_SLAVE_REQ,
        resource_id: EBI_RPM_SLAVE_ID,
        key: RPM_KEY_BW,
        value: Value::U64(average_bps),
    })
}

const fn qcom_bw_div(value: u64, divisor: u64) -> u64 {
    if value != 0 && value < divisor {
        1
    } else {
        value / divisor
    }
}

/// Compute this GPU path's contribution to the provider-wide BIMC maximum.
/// The caller must combine it with every other BIMC client's contribution.
pub fn bimc_rate_contribution_khz(
    average_kbps: u64,
    peak_kbps: u64,
) -> Result<u64, PlanError> {
    let compensated_average = qcom_bw_div(average_kbps, EBI_CHANNELS)
        .checked_mul(BIMC_AB_COEFF_PERCENT)
        .ok_or(PlanError::BandwidthOverflow)?
        / 100;
    let aggregate = if compensated_average > peak_kbps {
        compensated_average
    } else {
        peak_kbps
    };
    Ok(qcom_bw_div(aggregate, EBI_BUS_WIDTH))
}

/// Encode an already aggregated BIMC clock vote. Linux clamps the RPM value to
/// INT_MAX kHz; this function deliberately does not invent the aggregation.
pub const fn bimc_clock_rate(state: State, aggregate_rate_khz: u64) -> Request {
    let clamped = if aggregate_rate_khz > RPM_MAX_CLOCK_RATE_KHZ {
        RPM_MAX_CLOCK_RATE_KHZ
    } else {
        aggregate_rate_khz
    };
    Request {
        state,
        resource_type: RPM_MEM_CLK,
        resource_id: BIMC_RPM_CLOCK_ID,
        key: RPM_KEY_RATE_KHZ,
        value: Value::U32(clamped as u32),
    }
}

/// The lowest GPU OPP has no opp-avg-kBps, so Linux sends a zero average to
/// EBI in both contexts selected by RPM_ALWAYS_TAG.
pub const fn gpu_lowest_opp_ebi_bandwidth(state: State) -> Request {
    Request {
        state,
        resource_type: RPM_BUS_SLAVE_REQ,
        resource_id: EBI_RPM_SLAVE_ID,
        key: RPM_KEY_BW,
        value: Value::U64(0),
    }
}

pub const fn vddcx_low_svs_rpm_requests() -> [Request; 3] {
    [
        vddcx_enable(),
        vddcx_low_svs(State::Active),
        vddcx_low_svs(State::Sleep),
    ]
}

/// Nox's complete lowest-OPP VDDCX and BIMC sequence. Nox currently has no
/// other AP BIMC bandwidth client, so its provider-wide aggregate is exactly
/// the GPU contribution. Reusing this fixed rate after adding another Nox BIMC
/// client would be invalid without aggregating that client first.
pub const fn gpu_lowest_opp_rpm_requests() -> [Request; 7] {
    let vddcx = vddcx_low_svs_rpm_requests();
    [
        vddcx[0],
        vddcx[1],
        vddcx[2],
        gpu_lowest_opp_ebi_bandwidth(State::Active),
        gpu_lowest_opp_ebi_bandwidth(State::Sleep),
        bimc_clock_rate(State::Active, GPU_LOWEST_OPP_BIMC_RATE_KHZ),
        bimc_clock_rate(State::Sleep, GPU_LOWEST_OPP_BIMC_RATE_KHZ),
    ]
}

pub const RPM_SERVICE_TYPE_REQUEST: u32 = 0x0071_6572; // "req\0"
pub const RPM_MSG_TYPE_MESSAGE_ID: u32 = 0x2367_736d; // "msg#"
pub const RPM_MSG_TYPE_ERROR: u32 = 0x0072_7265; // "err\0"
pub const MAX_RPM_MESSAGE_BYTES: usize = 256;
pub const MAX_ENCODED_REQUEST_WORDS: usize = 11;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PacketError {
    InvalidMessageId,
}

/// One RPM request excluding its GLINK TX_DATA envelope. The unused tail words
/// are never exposed. All multi-byte fields use the RPM's little-endian layout.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EncodedRequest {
    words: [u32; MAX_ENCODED_REQUEST_WORDS],
    word_count: usize,
}

impl EncodedRequest {
    pub fn as_words(&self) -> &[u32] {
        &self.words[..self.word_count]
    }

    pub const fn byte_len(&self) -> usize {
        self.word_count * 4
    }
}

/// Serialize a resource descriptor without opening a channel or sending it.
/// Message ID zero is reserved as an invalid/absent response identifier by Nox.
pub fn encode_rpm_request(
    message_id: u32,
    request: Request,
) -> Result<EncodedRequest, PacketError> {
    if message_id == 0 {
        return Err(PacketError::InvalidMessageId);
    }
    let value_bytes = request.payload_bytes() as usize;
    let payload_bytes = 8 + value_bytes;
    let mut words = [0; MAX_ENCODED_REQUEST_WORDS];
    words[0] = RPM_SERVICE_TYPE_REQUEST;
    words[1] = (20 + payload_bytes) as u32;
    words[2] = message_id;
    words[3] = request.state as u32;
    words[4] = request.resource_type;
    words[5] = request.resource_id;
    words[6] = payload_bytes as u32;
    words[7] = request.key;
    words[8] = value_bytes as u32;
    let word_count = match request.value {
        Value::U32(value) => {
            words[9] = value;
            10
        }
        Value::U64(value) => {
            words[9] = value as u32;
            words[10] = (value >> 32) as u32;
            11
        }
    };
    let packet = EncodedRequest { words, word_count };
    // The two Value variants produce 40 or 44 bytes, strictly below 256.
    Ok(packet)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AckError {
    InvalidMessageId,
    PacketTooLarge(usize),
    TooShort,
    WrongService(u32),
    LengthMismatch,
    TruncatedMessage,
    InvalidAckLength(u32),
    InvalidErrorLength,
    UnexpectedMessageType(u32),
    DuplicateMessageId,
    MessageIdMismatch { expected: u32, observed: u32 },
    MissingMessageId,
    RemoteError,
}

fn read_le32(bytes: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    Some(u32::from_le_bytes(bytes.get(offset..end)?.try_into().ok()?))
}

/// Validate exactly one RPM response payload (not its aligned GLINK padding).
/// Stacked msg#/err records are accepted, but unknown types and absent,
/// duplicate or mismatched message IDs are terminal errors for the future caller.
pub fn decode_rpm_ack(bytes: &[u8], expected_message_id: u32) -> Result<(), AckError> {
    if expected_message_id == 0 {
        return Err(AckError::InvalidMessageId);
    }
    if bytes.len() > MAX_RPM_MESSAGE_BYTES {
        return Err(AckError::PacketTooLarge(bytes.len()));
    }
    if bytes.len() < 8 {
        return Err(AckError::TooShort);
    }
    let service = read_le32(bytes, 0).ok_or(AckError::TooShort)?;
    if service != RPM_SERVICE_TYPE_REQUEST {
        return Err(AckError::WrongService(service));
    }
    let payload_len = read_le32(bytes, 4).ok_or(AckError::TooShort)? as usize;
    let end = payload_len.checked_add(8).ok_or(AckError::LengthMismatch)?;
    if end != bytes.len() || payload_len < 12 {
        return Err(AckError::LengthMismatch);
    }

    let mut offset = 8usize;
    let mut acknowledged_id = None;
    let mut remote_error = false;
    while offset < end {
        let msg_type = read_le32(bytes, offset).ok_or(AckError::TruncatedMessage)?;
        let msg_len = read_le32(bytes, offset + 4).ok_or(AckError::TruncatedMessage)? as usize;
        let content = offset.checked_add(8).ok_or(AckError::TruncatedMessage)?;
        let record_end = content
            .checked_add(msg_len)
            .ok_or(AckError::TruncatedMessage)?;
        let aligned_end = record_end
            .checked_add(3)
            .ok_or(AckError::TruncatedMessage)?
            & !3;
        if aligned_end > end {
            return Err(AckError::TruncatedMessage);
        }
        match msg_type {
            RPM_MSG_TYPE_MESSAGE_ID => {
                if msg_len != 4 {
                    return Err(AckError::InvalidAckLength(msg_len as u32));
                }
                if acknowledged_id.is_some() {
                    return Err(AckError::DuplicateMessageId);
                }
                let observed = read_le32(bytes, content).ok_or(AckError::TruncatedMessage)?;
                if observed != expected_message_id {
                    return Err(AckError::MessageIdMismatch {
                        expected: expected_message_id,
                        observed,
                    });
                }
                acknowledged_id = Some(observed);
            }
            RPM_MSG_TYPE_ERROR => {
                if msg_len == 0 {
                    return Err(AckError::InvalidErrorLength);
                }
                remote_error = true;
            }
            other => return Err(AckError::UnexpectedMessageType(other)),
        }
        offset = aligned_end;
    }
    if acknowledged_id.is_none() {
        return Err(AckError::MissingMessageId);
    }
    if remote_error {
        return Err(AckError::RemoteError);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet_bytes(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|word| word.to_le_bytes()).collect()
    }

    fn valid_ack(message_id: u32) -> Vec<u8> {
        packet_bytes(&[
            RPM_SERVICE_TYPE_REQUEST,
            12,
            RPM_MSG_TYPE_MESSAGE_ID,
            4,
            message_id,
        ])
    }

    #[test]
    fn dt_path_uses_sm6115_bimc_not_gpu_virtual_ids() {
        assert_eq!(BIMC_MASTER_GRAPHICS_3D, 4);
        assert_eq!(BIMC_SLAVE_EBI_CH0, 6);
        assert_eq!(EBI_RPM_SLAVE_ID, 0);
        assert_ne!(EBI_RPM_SLAVE_ID, 6);
        assert_ne!(EBI_RPM_SLAVE_ID, 165);
        assert_ne!(EBI_RPM_SLAVE_ID, 266);
    }

    #[test]
    fn lowest_gpu_opp_has_exact_vddcx_descriptors() {
        assert_eq!(GPU_LOWEST_OPP_HZ, 320_000_000);
        assert_eq!(
            vddcx_enable(),
            Request {
                state: State::Active,
                resource_type: 0x7863_7772,
                resource_id: 0,
                key: 0x6e65_7773,
                value: Value::U32(1),
            }
        );
        for state in [State::Active, State::Sleep] {
            let request = vddcx_low_svs(state);
            assert_eq!(request.state, state);
            assert_eq!(request.resource_type, RPMPD_RWCX);
            assert_eq!(request.resource_id, 0);
            assert_eq!(request.key, RPMPD_KEY_LEVEL);
            assert_eq!(request.value, Value::U32(64));
            assert_eq!(request.payload_bytes(), 4);
        }
    }

    #[test]
    fn ebi_request_uses_average_kilobytes_converted_to_bytes() {
        let request = ebi_average_bandwidth(State::Active, 123_456).unwrap();
        assert_eq!(request.resource_type, RPM_BUS_SLAVE_REQ);
        assert_eq!(request.resource_id, 0);
        assert_eq!(request.key, RPM_KEY_BW);
        assert_eq!(request.value, Value::U64(123_456_000));
        assert_eq!(request.payload_bytes(), 8);
    }

    #[test]
    fn peak_only_gpu_opp_leaves_the_ebi_average_vote_at_zero() {
        for state in [State::Active, State::Sleep] {
            assert_eq!(
                ebi_average_bandwidth(state, 0).unwrap().value,
                Value::U64(0)
            );
        }
    }

    #[test]
    fn lowest_opp_bimc_contribution_matches_icc_rpm() {
        assert_eq!(
            bimc_rate_contribution_khz(0, GPU_LOWEST_OPP_PEAK_KBPS).unwrap(),
            GPU_LOWEST_OPP_BIMC_RATE_KHZ
        );
        for state in [State::Active, State::Sleep] {
            let request = bimc_clock_rate(state, GPU_LOWEST_OPP_BIMC_RATE_KHZ);
            assert_eq!(request.state, state);
            assert_eq!(request.resource_type, RPM_MEM_CLK);
            assert_eq!(request.resource_id, 0);
            assert_eq!(request.key, RPM_KEY_RATE_KHZ);
            assert_eq!(request.value, Value::U32(1_068_359));
        }
    }

    #[test]
    fn complete_lowest_opp_plan_preserves_linux_vote_order_and_values() {
        assert_eq!(
            gpu_lowest_opp_rpm_requests(),
            [
                Request {
                    state: State::Active,
                    resource_type: RPMPD_RWCX,
                    resource_id: 0,
                    key: RPMPD_KEY_ENABLE,
                    value: Value::U32(1),
                },
                Request {
                    state: State::Active,
                    resource_type: RPMPD_RWCX,
                    resource_id: 0,
                    key: RPMPD_KEY_LEVEL,
                    value: Value::U32(64),
                },
                Request {
                    state: State::Sleep,
                    resource_type: RPMPD_RWCX,
                    resource_id: 0,
                    key: RPMPD_KEY_LEVEL,
                    value: Value::U32(64),
                },
                Request {
                    state: State::Active,
                    resource_type: RPM_BUS_SLAVE_REQ,
                    resource_id: 0,
                    key: RPM_KEY_BW,
                    value: Value::U64(0),
                },
                Request {
                    state: State::Sleep,
                    resource_type: RPM_BUS_SLAVE_REQ,
                    resource_id: 0,
                    key: RPM_KEY_BW,
                    value: Value::U64(0),
                },
                Request {
                    state: State::Active,
                    resource_type: RPM_MEM_CLK,
                    resource_id: 0,
                    key: RPM_KEY_RATE_KHZ,
                    value: Value::U32(1_068_359),
                },
                Request {
                    state: State::Sleep,
                    resource_type: RPM_MEM_CLK,
                    resource_id: 0,
                    key: RPM_KEY_RATE_KHZ,
                    value: Value::U32(1_068_359),
                },
            ]
        );
    }

    #[test]
    fn bimc_contribution_applies_channels_coefficient_and_width() {
        // average: ((1000 / 2) * 153 / 100) / 4 = 191 kHz;
        // peak: 900 / 4 = 225 kHz, so the peak wins.
        assert_eq!(bimc_rate_contribution_khz(1000, 900).unwrap(), 225);
        assert_eq!(bimc_rate_contribution_khz(4000, 900).unwrap(), 765);
        assert_eq!(qcom_bw_div(1, 4), 1);
        assert_eq!(qcom_bw_div(0, 4), 0);
    }

    #[test]
    fn bimc_clock_rate_clamps_only_the_final_rpm_value() {
        assert_eq!(
            bimc_clock_rate(State::Sleep, u64::MAX).value,
            Value::U32(i32::MAX as u32)
        );
    }

    #[test]
    fn bandwidth_and_coefficient_overflows_are_explicit() {
        assert_eq!(
            ebi_average_bandwidth(State::Active, u64::MAX),
            Err(PlanError::BandwidthOverflow)
        );
        assert_eq!(
            bimc_rate_contribution_khz(u64::MAX, 0),
            Err(PlanError::BandwidthOverflow)
        );
    }

    #[test]
    fn u32_request_has_the_exact_40_byte_rpm_layout() {
        let packet = encode_rpm_request(7, vddcx_enable()).unwrap();
        assert_eq!(packet.byte_len(), 40);
        assert_eq!(
            packet.as_words(),
            &[
                RPM_SERVICE_TYPE_REQUEST,
                32,
                7,
                0,
                RPMPD_RWCX,
                0,
                12,
                RPMPD_KEY_ENABLE,
                4,
                1,
            ]
        );
    }

    #[test]
    fn u64_request_encodes_both_value_words_and_exact_lengths() {
        let request = Request {
            state: State::Sleep,
            resource_type: RPM_BUS_SLAVE_REQ,
            resource_id: 0,
            key: RPM_KEY_BW,
            value: Value::U64(0x1122_3344_5566_7788),
        };
        let packet = encode_rpm_request(9, request).unwrap();
        assert_eq!(packet.byte_len(), 44);
        assert_eq!(
            packet.as_words(),
            &[
                RPM_SERVICE_TYPE_REQUEST,
                36,
                9,
                1,
                RPM_BUS_SLAVE_REQ,
                0,
                16,
                RPM_KEY_BW,
                8,
                0x5566_7788,
                0x1122_3344,
            ]
        );
    }

    #[test]
    fn request_message_id_zero_is_not_serializable() {
        assert_eq!(
            encode_rpm_request(0, vddcx_enable()),
            Err(PacketError::InvalidMessageId)
        );
        assert_eq!(
            decode_rpm_ack(&valid_ack(0), 0),
            Err(AckError::InvalidMessageId)
        );
    }

    #[test]
    fn matching_rpm_message_id_ack_is_accepted() {
        assert_eq!(decode_rpm_ack(&valid_ack(0x1234_5678), 0x1234_5678), Ok(()));
    }

    #[test]
    fn response_service_lengths_and_bounds_are_strict() {
        let mut wrong_service = valid_ack(7);
        wrong_service[0] = 0;
        assert_eq!(
            decode_rpm_ack(&wrong_service, 7),
            Err(AckError::WrongService(0x0071_6500))
        );
        let mut short = valid_ack(7);
        short.pop();
        assert_eq!(decode_rpm_ack(&short, 7), Err(AckError::LengthMismatch));
        assert_eq!(decode_rpm_ack(&[0; 7], 7), Err(AckError::TooShort));
        assert_eq!(
            decode_rpm_ack(&[0; 257], 7),
            Err(AckError::PacketTooLarge(257))
        );
        let truncated = packet_bytes(&[
            RPM_SERVICE_TYPE_REQUEST,
            12,
            RPM_MSG_TYPE_MESSAGE_ID,
            8,
            7,
        ]);
        assert_eq!(decode_rpm_ack(&truncated, 7), Err(AckError::TruncatedMessage));
    }

    #[test]
    fn missing_mismatched_duplicate_and_malformed_acks_are_rejected() {
        assert_eq!(
            decode_rpm_ack(&valid_ack(8), 7),
            Err(AckError::MessageIdMismatch {
                expected: 7,
                observed: 8,
            })
        );
        let duplicate = packet_bytes(&[
            RPM_SERVICE_TYPE_REQUEST,
            24,
            RPM_MSG_TYPE_MESSAGE_ID,
            4,
            7,
            RPM_MSG_TYPE_MESSAGE_ID,
            4,
            7,
        ]);
        assert_eq!(decode_rpm_ack(&duplicate, 7), Err(AckError::DuplicateMessageId));
        let malformed = packet_bytes(&[
            RPM_SERVICE_TYPE_REQUEST,
            16,
            RPM_MSG_TYPE_MESSAGE_ID,
            8,
            7,
            0,
        ]);
        assert_eq!(decode_rpm_ack(&malformed, 7), Err(AckError::InvalidAckLength(8)));
        let missing = packet_bytes(&[
            RPM_SERVICE_TYPE_REQUEST,
            12,
            RPM_MSG_TYPE_ERROR,
            4,
            u32::from_le_bytes(*b"bad\0"),
        ]);
        assert_eq!(decode_rpm_ack(&missing, 7), Err(AckError::MissingMessageId));
    }

    #[test]
    fn rpm_error_records_and_unknown_types_never_mean_success() {
        let remote_error = packet_bytes(&[
            RPM_SERVICE_TYPE_REQUEST,
            24,
            RPM_MSG_TYPE_MESSAGE_ID,
            4,
            7,
            RPM_MSG_TYPE_ERROR,
            4,
            u32::from_le_bytes(*b"bad\0"),
        ]);
        assert_eq!(decode_rpm_ack(&remote_error, 7), Err(AckError::RemoteError));
        let unknown = packet_bytes(&[RPM_SERVICE_TYPE_REQUEST, 12, 0x5555_5555, 4, 7]);
        assert_eq!(
            decode_rpm_ack(&unknown, 7),
            Err(AckError::UnexpectedMessageType(0x5555_5555))
        );
        let empty_error = packet_bytes(&[
            RPM_SERVICE_TYPE_REQUEST,
            20,
            RPM_MSG_TYPE_MESSAGE_ID,
            4,
            7,
            RPM_MSG_TYPE_ERROR,
            0,
        ]);
        assert_eq!(decode_rpm_ack(&empty_error, 7), Err(AckError::InvalidErrorLength));
    }
}
