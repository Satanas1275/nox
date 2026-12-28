// Host-only execution tests for the resource-free RPM GLINK control session.

#[path = "../kernel/src/arch/aarch64/drivers/rpm_gpu_path_plan.rs"]
mod rpm_gpu_path_plan;
#[path = "../kernel/src/arch/aarch64/drivers/rpm_glink_handshake_plan.rs"]
mod rpm_glink_handshake_plan;
#[path = "../kernel/src/arch/aarch64/drivers/rpm_glink_session_plan.rs"]
mod rpm_glink_session_plan;
#[path = "../kernel/src/arch/aarch64/drivers/rpm_glink_transport_plan.rs"]
mod rpm_glink_transport_plan;
#[path = "../kernel/src/arch/aarch64/drivers/rpm_msg_ram_plan.rs"]
mod rpm_msg_ram_plan;
#[path = "../kernel/src/arch/aarch64/drivers/rpm_pipeline_plan.rs"]
mod rpm_pipeline_plan;
#[path = "../kernel/src/arch/aarch64/drivers/topaz_audio_power.rs"]
mod topaz_audio_power;

#[cfg(test)]
mod tests {
    use super::rpm_gpu_path_plan::{
        self, AckError, RPM_MSG_TYPE_ERROR, RPM_MSG_TYPE_MESSAGE_ID, RPM_SERVICE_TYPE_REQUEST,
        Request, gpu_lowest_opp_rpm_requests, vddcx_enable, vddcx_low_svs_rpm_requests,
    };
    use super::rpm_glink_handshake_plan::{
        CMD_OPEN, DecodeError, HandshakeError, OPEN_REQUEST, Phase, VERSION_ACK, VERSION_REQUEST,
        command_word, open_ack,
    };
    use super::rpm_glink_session_plan::{
        Io, PHASE_TIMEOUT_POLLS, SequenceError, SessionError, run, run_seven_requests,
        run_single_request, run_three_requests,
    };
    use super::rpm_glink_transport_plan::{
        CMD_TX_DATA, DataError, RingError, encode_tx_data,
    };
    use super::rpm_pipeline_plan::PipelineError;
    use super::rpm_msg_ram_plan::{FIFO_AP2R, FIFO_R2AP, MESSAGE_RAM_BYTES, TOC_MAGIC, TOC_OFFSET};

    const TX_OFFSET: u64 = 0x200;
    const RX_OFFSET: u64 = 0x800;

    struct Fake {
        words: Vec<u32>,
        ring_size: u32,
        scripts: Vec<(u32, Vec<u32>)>,
        next_script: usize,
        late_script: Option<(u32, u32, Vec<u32>)>,
        late_rx: Option<(u32, Vec<u32>)>,
        consume_tx: bool,
        doorbells: u32,
        waits: u32,
        syncs: u32,
        writes: Vec<(u64, u32)>,
    }

    impl Fake {
        fn new(ring_size: u32) -> Self {
            let mut fake = Self {
                words: vec![0; MESSAGE_RAM_BYTES as usize / 4],
                ring_size,
                scripts: Vec::new(),
                next_script: 0,
                late_script: None,
                late_rx: None,
                consume_tx: true,
                doorbells: 0,
                waits: 0,
                syncs: 0,
                writes: Vec::new(),
            };
            fake.put(TOC_OFFSET, TOC_MAGIC);
            fake.put(TOC_OFFSET + 4, 2);
            fake.put(TOC_OFFSET + 8, FIFO_AP2R);
            fake.put(TOC_OFFSET + 12, TX_OFFSET as u32);
            fake.put(TOC_OFFSET + 16, ring_size);
            fake.put(TOC_OFFSET + 20, FIFO_R2AP);
            fake.put(TOC_OFFSET + 24, RX_OFFSET as u32);
            fake.put(TOC_OFFSET + 28, ring_size);
            fake
        }

        fn get(&self, offset: u64) -> u32 {
            self.words[offset as usize / 4]
        }

        fn put(&mut self, offset: u64, value: u32) {
            self.words[offset as usize / 4] = value;
        }

        fn respond(&mut self, doorbell: u32, words: &[u32]) {
            self.scripts.push((doorbell, words.to_vec()));
        }

        fn respond_after_rx_head_reads(&mut self, doorbell: u32, reads: u32, words: &[u32]) {
            self.late_script = Some((doorbell, reads, words.to_vec()));
        }

        fn queue_rx(&mut self, words: &[u32]) {
            let tail = self.get(RX_OFFSET);
            let head = self.get(RX_OFFSET + 4);
            let available = if head >= tail {
                head - tail
            } else {
                self.ring_size - tail + head
            };
            assert!(words.len() as u32 * 4 <= self.ring_size - available);
            for (index, word) in words.iter().enumerate() {
                let at = (head as usize + index * 4) % self.ring_size as usize;
                self.put(RX_OFFSET + 8 + at as u64, *word);
            }
            self.put(
                RX_OFFSET + 4,
                (head as usize + words.len() * 4) as u32 % self.ring_size,
            );
        }
    }

    impl Io for Fake {
        fn read32(&mut self, offset: u64) -> u32 {
            let value = self.get(offset);
            let inject = if offset == RX_OFFSET + 4 {
                match self.late_rx.as_mut() {
                    Some((0, _)) => self.late_rx.take().map(|(_, frame)| frame),
                    Some((remaining, _)) => {
                        *remaining -= 1;
                        None
                    }
                    None => None,
                }
            } else {
                None
            };
            if let Some(frame) = inject {
                // Model publication immediately after the last empty-head read.
                // The caller saw `value`, but its next RX read will see this frame.
                self.queue_rx(&frame);
            }
            value
        }

        fn write32(&mut self, offset: u64, value: u32) {
            self.writes.push((offset, value));
            self.put(offset, value);
        }

        fn sync(&mut self) {
            self.syncs += 1;
        }

        fn doorbell(&mut self) {
            self.doorbells += 1;
            if self
                .late_script
                .as_ref()
                .is_some_and(|(doorbell, _, _)| *doorbell == self.doorbells)
            {
                let (_, reads, frame) = self.late_script.take().unwrap();
                self.late_rx = Some((reads, frame));
            }
            if self.consume_tx {
                let head = self.get(TX_OFFSET + 4);
                self.put(TX_OFFSET, head);
            }
            while self.next_script < self.scripts.len()
                && self.scripts[self.next_script].0 == self.doorbells
            {
                let frame = self.scripts[self.next_script].1.clone();
                self.next_script += 1;
                self.queue_rx(&frame);
            }
        }

        fn wait_1ms(&mut self) {
            self.waits += 1;
        }
    }

    fn remote_open_named(remote_channel_id: u16, name: &[u8]) -> [u32; 6] {
        let mut frame = OPEN_REQUEST;
        frame[0] = command_word(CMD_OPEN, remote_channel_id);
        frame[1] = name.len() as u32;
        frame[2..].fill(0);
        for (index, byte) in name.iter().enumerate() {
            frame[2 + index / 4] |= (*byte as u32) << ((index % 4) * 8);
        }
        frame
    }

    fn remote_open(remote_channel_id: u16) -> [u32; 6] {
        remote_open_named(remote_channel_id, b"rpm_requests\0")
    }

    fn physical_open(fake: &mut Fake) {
        fake.respond(1, &VERSION_REQUEST);
        fake.respond(3, &VERSION_ACK);
        fake.respond(3, &remote_open(2));
        fake.respond(3, &remote_open_named(3, b"GLINK_SSR\0"));
        fake.respond(3, &open_ack(1));
    }

    fn rpm_ack(message_id: u32) -> [u32; 5] {
        [
            RPM_SERVICE_TYPE_REQUEST,
            12,
            RPM_MSG_TYPE_MESSAGE_ID,
            4,
            message_id,
        ]
    }

    fn rpm_error(message_id: u32) -> [u32; 8] {
        [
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

    fn rx_data(remote_channel_id: u16, payload: &[u32]) -> Vec<u32> {
        let chunk_bytes = payload.len() * 4;
        let fifo_bytes = (16 + chunk_bytes + 7) & !7;
        let mut words = vec![0; fifo_bytes / 4];
        words[0] = CMD_TX_DATA as u32 | ((remote_channel_id as u32) << 16);
        words[2] = chunk_bytes as u32;
        words[4..4 + payload.len()].copy_from_slice(payload);
        words
    }

    fn enable_once(fake: &mut Fake) -> Result<super::rpm_glink_session_plan::TransactionReport, SessionError> {
        run_single_request(fake, 1, vddcx_enable())
    }

    fn vddcx_requests() -> [Request; 3] {
        vddcx_low_svs_rpm_requests()
    }

    fn low_svs_sequence(
        fake: &mut Fake,
    ) -> Result<super::rpm_glink_session_plan::SequenceReport<3>, SequenceError> {
        run_three_requests(fake, 1, vddcx_requests())
    }

    fn lowest_opp_sequence(
        fake: &mut Fake,
    ) -> Result<super::rpm_glink_session_plan::SequenceReport<7>, SequenceError> {
        run_seven_requests(fake, 1, gpu_lowest_opp_rpm_requests())
    }

    fn tx_head_writes(fake: &Fake) -> usize {
        fake.writes
            .iter()
            .filter(|(offset, _)| *offset == TX_OFFSET + 4)
            .count()
    }

    #[test]
    fn version_ack_open_ack_then_remote_open_completes_without_data() {
        let mut fake = Fake::new(64);
        fake.respond(1, &VERSION_ACK);
        fake.respond(2, &open_ack(1));
        fake.respond(2, &remote_open(7));
        let report = run(&mut fake).unwrap();
        assert_eq!(report.remote_channel_id, 7);
        assert_eq!(report.tx_frames, 3);
        assert_eq!(report.rx_frames, 3);
        assert_eq!(report.final_tx_head, 40);
        assert_eq!(report.final_rx_tail, 40);
        assert_eq!(fake.doorbells, 3);
        assert_eq!(fake.waits, 0);
        assert!(fake.writes.iter().all(|(offset, value)| {
            *offset < TX_OFFSET || *offset >= TX_OFFSET + 8 + 64 || *value & 0xffff != 9
        }));
    }

    #[test]
    fn duplicate_version_ack_after_open_is_consumed_without_new_tx() {
        let mut fake = Fake::new(64);
        fake.respond(1, &VERSION_ACK);
        fake.respond(2, &VERSION_ACK);
        fake.respond(2, &open_ack(1));
        fake.respond(2, &remote_open(7));
        let report = run(&mut fake).unwrap();
        assert_eq!(report.remote_channel_id, 7);
        assert_eq!(report.tx_frames, 3);
        assert_eq!(report.rx_frames, 4);
        assert_eq!(report.final_tx_head, 40);
        assert_eq!(report.final_rx_tail, 48);
        assert_eq!(fake.doorbells, 3);
        assert_eq!(fake.waits, 0);
    }

    #[test]
    fn unrelated_glink_ssr_open_is_consumed_without_ack() {
        let mut fake = Fake::new(128);
        fake.respond(1, &VERSION_REQUEST);
        fake.respond(3, &VERSION_ACK);
        fake.respond(3, &remote_open(2));
        fake.respond(3, &remote_open_named(3, b"GLINK_SSR\0"));
        fake.respond(3, &open_ack(1));
        let report = run(&mut fake).unwrap();
        assert_eq!(report.remote_channel_id, 2);
        assert_eq!(report.tx_frames, 4);
        assert_eq!(report.rx_frames, 5);
        assert_eq!(report.final_tx_head, 48);
        assert_eq!(report.final_rx_tail, 72);
        assert_eq!(fake.doorbells, 4);
        assert_eq!(fake.waits, 0);
    }

    #[test]
    fn remote_version_and_open_before_ack_use_the_same_bounded_session() {
        let mut fake = Fake::new(64);
        fake.respond(1, &VERSION_REQUEST);
        fake.respond(3, &remote_open(11));
        fake.respond(3, &open_ack(1));
        let report = run(&mut fake).unwrap();
        assert_eq!(report.remote_channel_id, 11);
        assert_eq!(report.tx_frames, 4);
        assert_eq!(report.rx_frames, 3);
        assert_eq!(fake.doorbells, 4);
    }

    #[test]
    fn tiny_rings_exercise_tx_and_rx_wrap_without_aliasing() {
        let mut fake = Fake::new(32);
        fake.respond(1, &VERSION_REQUEST);
        fake.respond(3, &remote_open(5));
        fake.respond(4, &open_ack(1));
        let report = run(&mut fake).unwrap();
        assert_eq!(report.remote_channel_id, 5);
        assert_eq!(report.tx_frames, 4);
        assert_eq!(report.rx_frames, 3);
        assert_eq!(report.final_tx_head, 16);
        assert_eq!(report.final_rx_tail, 8);
        assert_eq!(fake.get(RX_OFFSET), 8);
    }

    #[test]
    fn any_initially_used_fifo_blocks_every_write_and_doorbell() {
        let mut fake = Fake::new(64);
        fake.put(RX_OFFSET + 4, 8);
        assert_eq!(
            run(&mut fake),
            Err(SessionError::Handshake(HandshakeError::FifoNotUntouched))
        );
        assert!(fake.writes.is_empty());
        assert_eq!(fake.doorbells, 0);
    }

    #[test]
    fn unknown_frame_is_an_error_and_is_never_purged() {
        let mut fake = Fake::new(64);
        fake.respond(1, &[command_word(9, 1), 0]);
        assert!(matches!(
            run(&mut fake),
            Err(SessionError::Decode(DecodeError::UnsupportedCommand(9)))
        ));
        assert_eq!(fake.get(RX_OFFSET), 0);
        assert_eq!(fake.get(RX_OFFSET + 4), 8);
        assert_eq!(fake.doorbells, 1);
    }

    #[test]
    fn truncated_frame_does_not_wait_or_advance_rx() {
        let mut fake = Fake::new(64);
        fake.respond(1, &[VERSION_REQUEST[0]]);
        assert_eq!(
            run(&mut fake),
            Err(SessionError::TruncatedFrame {
                available: 4,
                frame_len: 8,
            })
        );
        assert_eq!(fake.get(RX_OFFSET), 0);
        assert_eq!(fake.waits, 0);
    }

    #[test]
    fn failed_response_write_leaves_the_triggering_frame_pending() {
        let mut fake = Fake::new(32);
        fake.consume_tx = false;
        fake.respond(1, &VERSION_REQUEST);
        assert_eq!(run(&mut fake), Err(SessionError::Ring(RingError::Full)));
        assert_eq!(fake.get(RX_OFFSET), 0);
        assert_eq!(fake.get(RX_OFFSET + 4), 8);
        assert_eq!(fake.doorbells, 2);
    }

    #[test]
    fn missing_version_response_stops_after_exactly_one_phase_budget() {
        let mut fake = Fake::new(64);
        assert_eq!(
            run(&mut fake),
            Err(SessionError::Timeout(Phase::AwaitVersion))
        );
        assert_eq!(fake.waits, PHASE_TIMEOUT_POLLS);
        assert_eq!(fake.doorbells, 1);
        assert_eq!(fake.get(TX_OFFSET + 4), 8);
        assert_eq!(fake.get(RX_OFFSET), 0);
    }

    #[test]
    fn physical_sequence_sends_one_enable_and_consumes_its_exact_ack() {
        let mut fake = Fake::new(128);
        physical_open(&mut fake);
        fake.respond(5, &rx_data(2, &rpm_ack(1)));
        let report = enable_once(&mut fake).unwrap();
        assert_eq!(report.remote_channel_id, 2);
        assert_eq!(report.message_id, 1);
        assert_eq!(report.request_polls, 1);
        assert_eq!(report.tx_frames, 5);
        assert_eq!(report.rx_frames, 6);
        assert_eq!(report.final_tx_head, 104);
        assert_eq!(report.final_rx_tail, 112);
        assert_eq!(report.response_fifo_bytes, 40);
        assert_eq!(fake.doorbells, 5);
        assert_eq!(fake.waits, 1);
        assert_eq!(tx_head_writes(&fake), 5);

        let expected = encode_tx_data(
            rpm_gpu_path_plan::encode_rpm_request(1, vddcx_enable())
                .unwrap()
                .as_words(),
        )
        .unwrap();
        for (index, word) in expected.as_words().iter().enumerate() {
            assert_eq!(fake.get(TX_OFFSET + 8 + 48 + index as u64 * 4), *word);
        }
    }

    #[test]
    fn wrong_remote_channel_preserves_rx_and_never_resends() {
        let mut fake = Fake::new(128);
        physical_open(&mut fake);
        fake.respond(5, &rx_data(3, &rpm_ack(1)));
        assert_eq!(
            enable_once(&mut fake),
            Err(SessionError::Pipeline(PipelineError::Data(
                DataError::WrongRemoteChannel {
                    expected: 2,
                    observed: 3,
                }
            )))
        );
        assert_eq!(fake.get(RX_OFFSET), 72);
        assert_eq!(fake.get(RX_OFFSET + 4), 112);
        assert_eq!(fake.get(TX_OFFSET + 4), 104);
        assert_eq!(tx_head_writes(&fake), 5);
        assert_eq!(fake.doorbells, 5);
    }

    #[test]
    fn wrong_message_id_preserves_rx_and_never_resends() {
        let mut fake = Fake::new(128);
        physical_open(&mut fake);
        fake.respond(5, &rx_data(2, &rpm_ack(2)));
        assert_eq!(
            enable_once(&mut fake),
            Err(SessionError::Pipeline(PipelineError::Ack(
                AckError::MessageIdMismatch {
                    expected: 1,
                    observed: 2,
                }
            )))
        );
        assert_eq!(fake.get(RX_OFFSET), 72);
        assert_eq!(fake.get(RX_OFFSET + 4), 112);
        assert_eq!(tx_head_writes(&fake), 5);
        assert_eq!(fake.doorbells, 5);
    }

    #[test]
    fn rpm_error_preserves_rx_and_never_resends() {
        let mut fake = Fake::new(128);
        physical_open(&mut fake);
        fake.respond(5, &rx_data(2, &rpm_error(1)));
        assert_eq!(
            enable_once(&mut fake),
            Err(SessionError::Pipeline(PipelineError::Ack(
                AckError::RemoteError
            )))
        );
        assert_eq!(fake.get(RX_OFFSET), 72);
        assert_eq!(fake.get(RX_OFFSET + 4), 120);
        assert_eq!(tx_head_writes(&fake), 5);
        assert_eq!(fake.doorbells, 5);
    }

    #[test]
    fn fragmented_response_preserves_rx_and_never_resends() {
        let mut fake = Fake::new(128);
        physical_open(&mut fake);
        let mut response = rx_data(2, &rpm_ack(1));
        response[3] = 4;
        fake.respond(5, &response);
        assert_eq!(
            enable_once(&mut fake),
            Err(SessionError::Pipeline(PipelineError::Data(
                DataError::Fragmented(4)
            )))
        );
        assert_eq!(fake.get(RX_OFFSET), 72);
        assert_eq!(fake.get(RX_OFFSET + 4), 112);
        assert_eq!(tx_head_writes(&fake), 5);
        assert_eq!(fake.doorbells, 5);
    }

    #[test]
    fn request_timeout_has_exact_budget_and_no_second_send() {
        let mut fake = Fake::new(128);
        physical_open(&mut fake);
        assert_eq!(enable_once(&mut fake), Err(SessionError::RequestTimeout));
        assert_eq!(fake.waits, PHASE_TIMEOUT_POLLS + 1);
        assert_eq!(fake.get(RX_OFFSET), 72);
        assert_eq!(fake.get(RX_OFFSET + 4), 72);
        assert_eq!(fake.get(TX_OFFSET + 4), 104);
        assert_eq!(tx_head_writes(&fake), 5);
        assert_eq!(fake.doorbells, 5);
    }

    #[test]
    fn repeated_rpm_open_blocks_any_resource_request() {
        let mut fake = Fake::new(128);
        fake.respond(1, &VERSION_REQUEST);
        fake.respond(3, &VERSION_ACK);
        fake.respond(3, &remote_open(2));
        fake.respond(3, &remote_open(4));
        fake.respond(3, &open_ack(1));
        assert_eq!(
            enable_once(&mut fake),
            Err(SessionError::AmbiguousRemoteChannels)
        );
        assert_eq!(tx_head_writes(&fake), 5);
        assert_eq!(fake.get(TX_OFFSET + 4), 56);
        assert!(fake.writes.iter().all(|(offset, value)| {
            *offset < TX_OFFSET || *offset >= TX_OFFSET + 8 + 128 || *value & 0xffff != 9
        }));
    }

    #[test]
    fn queued_open_after_channel_opens_is_drained_before_any_vote() {
        let mut fake = Fake::new(128);
        fake.respond(1, &VERSION_ACK);
        fake.respond(2, &open_ack(1));
        fake.respond(2, &remote_open(2));
        fake.respond(3, &remote_open(4));
        assert_eq!(
            enable_once(&mut fake),
            Err(SessionError::AmbiguousRemoteChannels)
        );
        assert_eq!(tx_head_writes(&fake), 4);
        assert_eq!(fake.get(TX_OFFSET + 4), 48);
        assert_eq!(fake.get(RX_OFFSET), 64);
        assert_eq!(fake.get(RX_OFFSET + 4), 64);
        assert_eq!(fake.doorbells, 4);
        assert!(fake.writes.iter().all(|(offset, value)| {
            *offset < TX_OFFSET || *offset >= TX_OFFSET + 8 + 128 || *value & 0xffff != 9
        }));
    }

    #[test]
    fn truncated_data_header_preserves_rx_and_never_resends() {
        let mut fake = Fake::new(128);
        physical_open(&mut fake);
        fake.respond(5, &[CMD_TX_DATA as u32 | (2 << 16), 0]);
        assert_eq!(
            enable_once(&mut fake),
            Err(SessionError::TruncatedFrame {
                available: 8,
                frame_len: 16,
            })
        );
        assert_eq!(fake.get(RX_OFFSET), 72);
        assert_eq!(fake.get(RX_OFFSET + 4), 80);
        assert_eq!(tx_head_writes(&fake), 5);
        assert_eq!(fake.doorbells, 5);
    }

    #[test]
    fn three_acknowledged_vddcx_requests_split_both_fifo_wraps() {
        let mut fake = Fake::new(184);
        physical_open(&mut fake);
        fake.respond(5, &rx_data(2, &rpm_ack(1)));
        fake.respond(6, &rx_data(2, &rpm_ack(2)));
        fake.respond(7, &rx_data(2, &rpm_ack(3)));
        let report = low_svs_sequence(&mut fake).unwrap();
        assert_eq!(report.remote_channel_id, 2);
        assert_eq!(report.message_ids, [1, 2, 3]);
        assert_eq!(report.request_polls, [1, 1, 1]);
        assert_eq!(report.response_fifo_bytes, [40, 40, 40]);
        assert_eq!(report.tx_frames, 7);
        assert_eq!(report.rx_frames, 8);
        assert_eq!(report.final_tx_head, 32);
        assert_eq!(report.final_rx_tail, 8);
        assert_eq!(fake.doorbells, 7);
        assert_eq!(fake.waits, 3);
        assert_eq!(tx_head_writes(&fake), 7);

        for (stage, request) in vddcx_requests().into_iter().enumerate() {
            let expected = encode_tx_data(
                rpm_gpu_path_plan::encode_rpm_request(stage as u32 + 1, request)
                    .unwrap()
                    .as_words(),
            )
            .unwrap();
            for (index, word) in expected.as_words().iter().enumerate() {
                let at = (48 + stage * 56 + index * 4) % 184;
                assert_eq!(fake.get(TX_OFFSET + 8 + at as u64), *word);
            }
        }
    }

    #[test]
    fn wrong_ack_at_any_sequence_stage_prevents_every_later_request() {
        for failed_stage in 0..3 {
            let mut fake = Fake::new(256);
            physical_open(&mut fake);
            for stage in 0..3 {
                let message_id = if stage == failed_stage {
                    99
                } else {
                    stage as u32 + 1
                };
                fake.respond(5 + stage as u32, &rx_data(2, &rpm_ack(message_id)));
            }
            assert_eq!(
                low_svs_sequence(&mut fake),
                Err(SequenceError {
                    request_index: failed_stage,
                    message_id: failed_stage as u32 + 1,
                    completed: failed_stage,
                    source: SessionError::Pipeline(PipelineError::Ack(
                        AckError::MessageIdMismatch {
                            expected: failed_stage as u32 + 1,
                            observed: 99,
                        }
                    )),
                })
            );
            assert_eq!(fake.doorbells, 5 + failed_stage as u32);
            assert_eq!(tx_head_writes(&fake), 5 + failed_stage);
            assert_eq!(fake.get(TX_OFFSET + 4), 48 + 56 * (failed_stage as u32 + 1));
            assert_eq!(fake.get(RX_OFFSET), 72 + 40 * failed_stage as u32);
            assert_eq!(fake.get(RX_OFFSET + 4), 72 + 40 * (failed_stage as u32 + 1));
            assert_eq!(fake.waits, failed_stage as u32 + 1);
        }
    }

    #[test]
    fn repeated_open_between_votes_blocks_the_next_level_request() {
        let mut fake = Fake::new(256);
        physical_open(&mut fake);
        fake.respond(5, &rx_data(2, &rpm_ack(1)));
        fake.respond(5, &remote_open(4));
        assert_eq!(
            low_svs_sequence(&mut fake),
            Err(SequenceError {
                request_index: 1,
                message_id: 2,
                completed: 1,
                source: SessionError::AmbiguousRemoteChannels,
            })
        );
        assert_eq!(fake.doorbells, 6);
        assert_eq!(tx_head_writes(&fake), 6);
        assert_eq!(fake.get(TX_OFFSET + 4), 112);
        assert_eq!(fake.get(RX_OFFSET), 136);
        assert_eq!(fake.get(RX_OFFSET + 4), 136);
    }

    #[test]
    fn open_published_after_final_pre_tx_read_preserves_rx_and_stops_sequence() {
        let mut fake = Fake::new(256);
        physical_open(&mut fake);
        fake.respond(5, &rx_data(2, &rpm_ack(1)));
        // ACK1 head read, first empty quiescence read, then the final empty
        // read. Publication after that final value is observed wins the race.
        fake.respond_after_rx_head_reads(5, 2, &remote_open(4));
        assert_eq!(
            low_svs_sequence(&mut fake),
            Err(SequenceError {
                request_index: 1,
                message_id: 2,
                completed: 1,
                source: SessionError::Pipeline(PipelineError::Data(DataError::WrongCommand(2))),
            })
        );
        assert_eq!(fake.doorbells, 6);
        assert_eq!(tx_head_writes(&fake), 6);
        assert_eq!(fake.get(TX_OFFSET + 4), 160);
        assert_eq!(fake.get(RX_OFFSET), 112);
        assert_eq!(fake.get(RX_OFFSET + 4), 136);
        assert_eq!(fake.waits, 2);
    }

    #[test]
    fn xo_only_requires_intact_history_and_two_exact_acks() {
        use super::rpm_glink_session_plan::open_and_run;
        use super::rpm_gpu_path_plan::{State, Value};
        for scenario in 0..5 {
            let mut fake = Fake::new(512);
            physical_open(&mut fake);
            for msg in 1..=7 {
                fake.respond(4 + msg, &rx_data(2, &rpm_ack(msg)));
            }
            let (_, channel) = open_and_run(&mut fake, 1, gpu_lowest_opp_rpm_requests()).unwrap();
            match scenario {
                0 => fake.put(RX_OFFSET + 8 + 72 + 32, 99),
                1 => fake.respond(12, &rx_data(2, &rpm_ack(7))),
                2 => (),
                _ => {
                    fake.respond(12, &rx_data(2, &rpm_ack(8)));
                    if scenario == 4 {
                        fake.respond(13, &rx_data(2, &rpm_ack(9)));
                    }
                }
            }
            let expected = [Err(0), Err(8), Err(8), Err(9), Ok(())][scenario];
            assert_eq!(channel.enable_xo(&mut fake), expected);
            assert_eq!(fake.doorbells, [11,12,12,13,13][scenario]);
        }
        for (state, vote) in [State::Active, State::Sleep].into_iter().zip(super::topaz_audio_power::xo_enable()) {
            assert_eq!(vote, Request { state, resource_type: 0x306b6c63, resource_id: 0,
                key: 0x62616e45, value: Value::U32(1) });
        }
    }

    #[test]
    fn desktop_audio_resumes_once_and_stops_on_lost_ack_or_stale_fifo() {
        use super::rpm_glink_session_plan::open_and_run;
        use super::rpm_gpu_path_plan::Value;
        let votes = super::topaz_audio_power::pulse();
        assert_eq!(votes[..8], super::topaz_audio_power::startup()[7..]);
        for (off, on) in votes[8..].iter().zip([1, 2, 0, 4, 5, 3]) {
            assert_eq!(*off, Request { value: Value::U32(0), ..votes[on] });
        }
        for last in 6..=21 {
            let mut fake = Fake::new(512);
            physical_open(&mut fake);
            for msg in 1..=last.max(7) {
                fake.respond(4 + msg, &rx_data(2, &rpm_ack(msg)));
            }
            let (_, channel) = open_and_run(&mut fake, 1, gpu_lowest_opp_rpm_requests()).unwrap();
            let before = fake.writes.len();
            assert_eq!(channel.audio_check(|a| fake.get(a)), Ok((112, 7, 7)));
            let corrupt = |a| {
                let v=fake.get(a);
                if a==TX_OFFSET+8+48 || a==RX_OFFSET+8+72+32 {v^1} else {v}
            };
            assert_eq!(channel.audio_check(corrupt), Ok((112, 6, 6)));
            assert_eq!(fake.writes.len(),before);
            assert_eq!(fake.doorbells, 11);
            if last == 6 {
                fake.put(TX_OFFSET + 4, 0);
                assert_eq!(channel.audio_check(|a|fake.get(a)),Err(0));
                assert_eq!(channel.audio_pulse(&mut fake), Err(0));
                assert_eq!(fake.doorbells, 11);
            } else if last == 21 {
                assert_eq!(channel.audio_pulse(&mut fake), Ok(()));
                assert_eq!(fake.doorbells, 25);
            } else {
                assert_eq!(channel.audio_pulse(&mut fake), Err(last + 1));
                assert_eq!(fake.doorbells, last + 5);
            }
        }
    }

    #[test]
    fn adsp_power_shares_gpu_session_and_stops_at_each_missing_ack() {
        use super::rpm_gpu_path_plan::{State, Value};
        let votes = super::topaz_audio_power::startup();
        assert_eq!(votes[..7], gpu_lowest_opp_rpm_requests());
        for (start, kind) in [(7, 0x636c7772), (10, 0x6d6c7772)] {
            let block = &votes[start..start + 3];
            assert!(block.iter().all(|v| v.resource_type == kind && v.resource_id == 0));
            assert_eq!(block[0].value, Value::U32(1));
            assert_eq!(block[1].value, Value::U32(416));
            assert_eq!(block[2].state, State::Sleep);
        }
        assert!(votes[13..].iter().all(|v| v.resource_type == 0x306b6c63 && v.key == 0x62616e45));
        for count in 7..=15 {
            let mut fake = Fake::new(256);
            physical_open(&mut fake);
            for msg in 1..=count {
                fake.respond(4 + msg, &rx_data(2, &rpm_ack(msg)));
            }
            let result = super::rpm_glink_session_plan::run_requests(&mut fake, 1, votes);
            if count == 15 {
                assert_eq!(result.unwrap().message_ids[14], 15);
            } else {
                let err = result.unwrap_err();
                assert_eq!(err.completed, count as usize);
                assert_eq!(err.source, SessionError::RequestTimeout);
                assert_eq!(fake.doorbells, 5 + count);
            }
        }
    }

    #[test]
    fn lowest_opp_sequence_sends_vddcx_ebi_then_bimc_and_seven_exact_acks() {
        const TX_BYTES: [u32; 7] = [56, 56, 56, 64, 64, 56, 56];
        let requests = gpu_lowest_opp_rpm_requests();
        let mut fake = Fake::new(512);
        physical_open(&mut fake);
        for index in 0..7 {
            fake.respond(5 + index as u32, &rx_data(2, &rpm_ack(index as u32 + 1)));
        }
        let report = lowest_opp_sequence(&mut fake).expect("seven requests");
        assert_eq!(report.remote_channel_id, 2);
        assert_eq!(report.message_ids, [1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(report.request_polls, [1; 7]);
        assert_eq!(report.response_fifo_bytes, [40; 7]);
        assert_eq!(report.version_polls, 1);
        assert_eq!(report.open_polls, 4);
        assert_eq!(report.tx_frames, 11);
        assert_eq!(report.rx_frames, 12);
        assert_eq!(report.final_tx_head, 0x1c8);
        assert_eq!(report.final_rx_tail, 0x160);
        assert_eq!(fake.doorbells, 11);
        assert_eq!(tx_head_writes(&fake), 11);
        assert_eq!(fake.waits, 7);
        assert_eq!(fake.get(TX_OFFSET + 4), 0x1c8);
        assert_eq!(fake.get(RX_OFFSET), 0x160);
        assert_eq!(fake.get(RX_OFFSET + 4), 0x160);
        let mut offset = 48;
        for (index, request) in requests.into_iter().enumerate() {
            let expected = encode_tx_data(
                rpm_gpu_path_plan::encode_rpm_request(index as u32 + 1, request)
                    .unwrap()
                    .as_words(),
            )
            .unwrap();
            assert_eq!(expected.fifo_byte_len() as u32, TX_BYTES[index]);
            for (word_index, word) in expected.as_words().iter().enumerate() {
                assert_eq!(fake.get((TX_OFFSET as usize + 8 + offset + word_index * 4) as u64), *word);
            }
            offset += expected.fifo_byte_len();
        }
        assert_eq!(offset, 0x1c8);
    }

    #[test]
    fn lowest_opp_sequence_stops_at_every_wrong_ack_without_sending_next_vote() {
        const TX_BYTES: [u32; 7] = [56, 56, 56, 64, 64, 56, 56];
        for failed_stage in 0..7 {
            let mut fake = Fake::new(512);
            physical_open(&mut fake);
            for index in 0..7 {
                let id = if index == failed_stage { 99 } else { index as u32 + 1 };
                fake.respond(5 + index as u32, &rx_data(2, &rpm_ack(id)));
            }
            assert_eq!(
                lowest_opp_sequence(&mut fake),
                Err(SequenceError {
                    request_index: failed_stage,
                    message_id: failed_stage as u32 + 1,
                    completed: failed_stage,
                    source: SessionError::Pipeline(PipelineError::Ack(
                        AckError::MessageIdMismatch {
                            expected: failed_stage as u32 + 1,
                            observed: 99,
                        }
                    )),
                }),
                "failed stage {failed_stage}"
            );
            let expected_tx = 48 + TX_BYTES.iter().take(failed_stage + 1).sum::<u32>();
            let expected_rx_tail = 72 + 40 * failed_stage as u32;
            let expected_rx_head = 72 + 40 * (failed_stage as u32 + 1);
            assert_eq!(fake.get(TX_OFFSET + 4), expected_tx);
            assert_eq!(fake.get(RX_OFFSET), expected_rx_tail);
            assert_eq!(fake.get(RX_OFFSET + 4), expected_rx_head);
            assert_eq!(fake.doorbells, 5 + failed_stage as u32);
            assert_eq!(tx_head_writes(&fake), 5 + failed_stage);
            assert_eq!(fake.waits, failed_stage as u32 + 1);
            if failed_stage == 3 {
                // A rejected active EBI vote must stop before sleep EBI and
                // every BIMC clock vote.
                assert_eq!(fake.get(TX_OFFSET + 4), 280);
            }
        }
    }

    #[test]
    fn second_request_timeout_preserves_enable_ack_and_never_sends_sleep() {
        let mut fake = Fake::new(256);
        physical_open(&mut fake);
        fake.respond(5, &rx_data(2, &rpm_ack(1)));
        assert_eq!(
            low_svs_sequence(&mut fake),
            Err(SequenceError {
                request_index: 1,
                message_id: 2,
                completed: 1,
                source: SessionError::RequestTimeout,
            })
        );
        assert_eq!(fake.waits, PHASE_TIMEOUT_POLLS + 2);
        assert_eq!(fake.doorbells, 6);
        assert_eq!(tx_head_writes(&fake), 6);
        assert_eq!(fake.get(TX_OFFSET + 4), 160);
        assert_eq!(fake.get(RX_OFFSET), 112);
        assert_eq!(fake.get(RX_OFFSET + 4), 112);
    }
}
