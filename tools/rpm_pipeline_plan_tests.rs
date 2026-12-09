// Host-only integration harness for the pure SM6225 RPM planning modules.
// This is compiled with rustc --test; it is not part of a boot image.

#[path = "../kernel/src/arch/aarch64/drivers/rpm_gpu_path_plan.rs"]
mod rpm_gpu_path_plan;
#[path = "../kernel/src/arch/aarch64/drivers/rpm_glink_handshake_plan.rs"]
mod rpm_glink_handshake_plan;
#[path = "../kernel/src/arch/aarch64/drivers/rpm_glink_transport_plan.rs"]
mod rpm_glink_transport_plan;
#[path = "../kernel/src/arch/aarch64/drivers/rpm_pipeline_plan.rs"]
mod rpm_pipeline_plan;

#[cfg(test)]
mod integration_tests {
    use super::rpm_gpu_path_plan::{
        AckError, RPM_MSG_TYPE_ERROR, RPM_MSG_TYPE_MESSAGE_ID, RPM_SERVICE_TYPE_REQUEST, State,
        ebi_average_bandwidth, vddcx_enable,
    };
    use super::rpm_glink_handshake_plan::{
        CMD_OPEN, Event, Handshake, OPEN_REQUEST, command_word, decode_frame,
    };
    use super::rpm_glink_transport_plan::{CMD_TX_DATA, DataError};
    use super::rpm_pipeline_plan::{PipelineError, prepare_request};

    fn open_handshake() -> Handshake {
        let mut handshake = Handshake::new(0, 0, 0, 0).unwrap();
        assert!(handshake
            .handle(Event::VersionAck {
                version: 1,
                features: 0,
            })
            .is_ok());
        let mut remote_open = OPEN_REQUEST;
        remote_open[0] = command_word(CMD_OPEN, 9);
        assert!(handshake
            .handle(decode_frame(&remote_open).unwrap())
            .is_ok());
        assert_eq!(
            handshake.handle(Event::OpenAck {
                local_channel_id: 1,
            }),
            Ok(super::rpm_glink_handshake_plan::Action::None)
        );
        assert!(handshake.is_open());
        handshake
    }

    fn valid_ack(message_id: u32) -> Vec<u32> {
        vec![
            RPM_SERVICE_TYPE_REQUEST,
            12,
            RPM_MSG_TYPE_MESSAGE_ID,
            4,
            message_id,
        ]
    }

    fn remote_error(message_id: u32) -> Vec<u32> {
        vec![
            RPM_SERVICE_TYPE_REQUEST,
            24,
            RPM_MSG_TYPE_MESSAGE_ID,
            4,
            message_id,
            RPM_MSG_TYPE_ERROR,
            4,
            u32::from_le_bytes(*b"bad\0"),
        ]
    }

    fn rx_message(remote_channel_id: u16, payload: &[u32]) -> Vec<u32> {
        let chunk_bytes = payload.len() * 4;
        let fifo_bytes = (16 + chunk_bytes + 7) & !7;
        let mut words = vec![0; fifo_bytes / 4];
        words[0] = CMD_TX_DATA as u32 | ((remote_channel_id as u32) << 16);
        words[1] = 0;
        words[2] = chunk_bytes as u32;
        words[3] = 0;
        words[4..4 + payload.len()].copy_from_slice(payload);
        words
    }

    #[test]
    fn request_requires_an_open_channel_and_nonzero_message_id() {
        let handshake = Handshake::new(0, 0, 0, 0).unwrap();
        assert_eq!(
            prepare_request(&handshake, 1, vddcx_enable()),
            Err(PipelineError::NotOpen)
        );
        assert_eq!(
            prepare_request(&open_handshake(), 0, vddcx_enable()),
            Err(PipelineError::Packet(
                super::rpm_gpu_path_plan::PacketError::InvalidMessageId
            ))
        );
    }

    #[test]
    fn u32_transaction_completes_only_with_matching_channel_and_ack() {
        let pending = prepare_request(&open_handshake(), 7, vddcx_enable()).unwrap();
        assert_eq!(pending.message_id(), 7);
        assert_eq!(pending.remote_channel_id(), 9);
        assert_eq!(pending.tx_frame().fifo_byte_len(), 56);
        let completion = pending.complete(&rx_message(9, &valid_ack(7))).unwrap();
        assert_eq!(completion.message_id, 7);
        assert_eq!(completion.rx_fifo_byte_len, 40);
    }

    #[test]
    fn response_on_another_remote_channel_is_rejected() {
        let pending = prepare_request(&open_handshake(), 7, vddcx_enable()).unwrap();
        assert_eq!(
            pending.complete(&rx_message(8, &valid_ack(7))),
            Err(PipelineError::Data(DataError::WrongRemoteChannel {
                expected: 9,
                observed: 8,
            }))
        );
    }

    #[test]
    fn response_for_another_message_id_is_rejected() {
        let pending = prepare_request(&open_handshake(), 7, vddcx_enable()).unwrap();
        assert_eq!(
            pending.complete(&rx_message(9, &valid_ack(8))),
            Err(PipelineError::Ack(AckError::MessageIdMismatch {
                expected: 7,
                observed: 8,
            }))
        );
    }

    #[test]
    fn rpm_error_is_not_a_successful_transaction() {
        let pending = prepare_request(&open_handshake(), 7, vddcx_enable()).unwrap();
        assert_eq!(
            pending.complete(&rx_message(9, &remote_error(7))),
            Err(PipelineError::Ack(AckError::RemoteError))
        );
    }

    #[test]
    fn fragmented_response_cannot_complete_a_transaction() {
        let pending = prepare_request(&open_handshake(), 7, vddcx_enable()).unwrap();
        let mut response = rx_message(9, &valid_ack(7));
        response[3] = 4;
        assert_eq!(
            pending.complete(&response),
            Err(PipelineError::Data(DataError::Fragmented(4)))
        );
    }

    #[test]
    fn u64_bandwidth_transaction_uses_64_byte_frame_and_validates_ack() {
        let request = ebi_average_bandwidth(State::Sleep, 123_456).unwrap();
        let pending = prepare_request(&open_handshake(), 8, request).unwrap();
        assert_eq!(pending.tx_frame().fifo_byte_len(), 64);
        let completion = pending.complete(&rx_message(9, &valid_ack(8))).unwrap();
        assert_eq!(completion.message_id, 8);
        assert_eq!(completion.rx_fifo_byte_len, 40);
    }
}
