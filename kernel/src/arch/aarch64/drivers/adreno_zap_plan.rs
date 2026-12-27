//! Pure, non-executable plan for the signed A610 zap PAS sequence.
//!
//! There is no SMC instruction, function pointer, MMIO access or firmware copy
//! in this module. The executor must first validate the MDT with
//! `adreno_mdt`, place its metadata in DMA-safe memory and prove the reserved
//! region mapping. PAS_IS_SUPPORTED is deliberately not a gate: Linux and the
//! read-only MeowOS Topaz path proceed to INIT_IMAGE/MEM_SETUP/AUTH_AND_RESET.

pub const GPU_PAS_ID: u64 = 13;
pub const ZAP_REGION_BASE: u64 = 0x55b1_5000;
pub const ZAP_REGION_BYTES: u64 = 0x2000;
// ARM SMCCC: bit 31 is FAST, bit 30 is SMC64.
pub const SMC64_STD_CALL: u32 = 1 << 30;
pub const OWNER_SIP: u32 = 2 << 24;
pub const SVC_PIL: u32 = 2;
pub const PIL_INIT_IMAGE: u32 = 1;
pub const PIL_MEM_SETUP: u32 = 2;
pub const PIL_AUTH_AND_RESET: u32 = 5;
pub const SCM_ARG_RW: u32 = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PasCall {
    pub function_id: u32,
    pub arginfo: u32,
    pub args: [u64; 4],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PasCallKind {
    InitImage,
    MemorySetup,
    AuthAndReset,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ZapStep {
    /// The complete packed MDT header+hash buffer was copied to DMA-safe memory.
    SystemDataSyncBarrier,
    Call(PasCallKind, PasCall),
    /// Initialize only load_bytes, with zero padding beyond the signed segment.
    ClearReservedRegion,
    /// Copy only bounded external segments from the validated adreno_mdt plan.
    CopyValidatedSegments,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ZapPlanError {
    MisalignedMetadata,
    EmptyMetadata,
    MetadataAddressOverflow,
    InvalidLoadSize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ZapPlan {
    pub metadata_physical: u64,
    pub metadata_bytes: usize,
    pub load_bytes: u64,
}

impl ZapPlan {
    /// `load_bytes` must come from a successful bounded MDT load-plan parse.
    /// This function does not itself authenticate or copy any firmware bytes.
    pub const fn new(
        metadata_physical: u64,
        metadata_bytes: usize,
        load_bytes: u64,
    ) -> Result<Self, ZapPlanError> {
        if metadata_physical & 7 != 0 {
            return Err(ZapPlanError::MisalignedMetadata);
        }
        if metadata_bytes == 0 {
            return Err(ZapPlanError::EmptyMetadata);
        }
        if metadata_physical
            .checked_add(metadata_bytes as u64)
            .is_none()
        {
            return Err(ZapPlanError::MetadataAddressOverflow);
        }
        if load_bytes == 0 || load_bytes > ZAP_REGION_BYTES || load_bytes & 0xfff != 0 {
            return Err(ZapPlanError::InvalidLoadSize);
        }
        Ok(Self {
            metadata_physical,
            metadata_bytes,
            load_bytes,
        })
    }

    pub const fn call(&self, kind: PasCallKind) -> PasCall {
        let (command, arginfo, args) = match kind {
            PasCallKind::InitImage => (
                PIL_INIT_IMAGE,
                // Two arguments; argument 1 is an RW buffer pointer.
                2 | (SCM_ARG_RW << 6),
                [GPU_PAS_ID, self.metadata_physical, 0, 0],
            ),
            PasCallKind::MemorySetup => (
                PIL_MEM_SETUP,
                3,
                [GPU_PAS_ID, ZAP_REGION_BASE, self.load_bytes, 0],
            ),
            PasCallKind::AuthAndReset => (PIL_AUTH_AND_RESET, 1, [GPU_PAS_ID, 0, 0, 0]),
        };
        PasCall {
            function_id: SMC64_STD_CALL | OWNER_SIP | (SVC_PIL << 8) | command,
            arginfo,
            args,
        }
    }

    pub const fn steps(&self) -> [ZapStep; 7] {
        [
            ZapStep::SystemDataSyncBarrier,
            ZapStep::Call(PasCallKind::InitImage, self.call(PasCallKind::InitImage)),
            ZapStep::Call(
                PasCallKind::MemorySetup,
                self.call(PasCallKind::MemorySetup),
            ),
            ZapStep::ClearReservedRegion,
            ZapStep::CopyValidatedSegments,
            ZapStep::SystemDataSyncBarrier,
            ZapStep::Call(
                PasCallKind::AuthAndReset,
                self.call(PasCallKind::AuthAndReset),
            ),
        ]
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PasOutcome {
    pub status: u64,
    pub result: u64,
}

impl PasOutcome {
    pub const fn succeeded(self) -> bool {
        self.status == 0 && self.result == 0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ZapPhase {
    AwaitInitImage,
    AwaitMemorySetup,
    AwaitSegments,
    AwaitAuthAndReset,
    Authenticated,
    Failed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ZapProgressError {
    UnexpectedCall,
    UnexpectedSegmentCompletion,
    PasRejected(PasOutcome),
    AlreadyFinished,
}

/// Independent success gate for a future executor. There is deliberately no
/// method that issues a call; this only validates observed state transitions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ZapProgress {
    phase: ZapPhase,
}

impl ZapProgress {
    pub const fn new() -> Self {
        Self {
            phase: ZapPhase::AwaitInitImage,
        }
    }

    pub const fn phase(&self) -> ZapPhase {
        self.phase
    }

    pub fn complete(
        &mut self,
        call: PasCallKind,
        outcome: PasOutcome,
    ) -> Result<(), ZapProgressError> {
        let expected = match self.phase {
            ZapPhase::AwaitInitImage => PasCallKind::InitImage,
            ZapPhase::AwaitMemorySetup => PasCallKind::MemorySetup,
            ZapPhase::AwaitSegments => return Err(ZapProgressError::UnexpectedCall),
            ZapPhase::AwaitAuthAndReset => PasCallKind::AuthAndReset,
            ZapPhase::Authenticated | ZapPhase::Failed => {
                return Err(ZapProgressError::AlreadyFinished);
            }
        };
        if call != expected {
            return Err(ZapProgressError::UnexpectedCall);
        }
        if !outcome.succeeded() {
            self.phase = ZapPhase::Failed;
            return Err(ZapProgressError::PasRejected(outcome));
        }
        self.phase = match call {
            PasCallKind::InitImage => ZapPhase::AwaitMemorySetup,
            PasCallKind::MemorySetup => ZapPhase::AwaitSegments,
            PasCallKind::AuthAndReset => ZapPhase::Authenticated,
        };
        Ok(())
    }

    /// Record that clearing, all bounded copies and the final DSB completed.
    pub fn segments_ready(&mut self) -> Result<(), ZapProgressError> {
        match self.phase {
            ZapPhase::AwaitSegments => {
                self.phase = ZapPhase::AwaitAuthAndReset;
                Ok(())
            }
            ZapPhase::Authenticated | ZapPhase::Failed => Err(ZapProgressError::AlreadyFinished),
            _ => Err(ZapProgressError::UnexpectedSegmentCompletion),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan() -> ZapPlan {
        ZapPlan::new(0x8001_0000, 6_860, 0x1000).unwrap()
    }

    #[test]
    fn exact_pas_calls_match_the_smc64_qualcomm_encoding() {
        let plan = plan();
        assert_eq!(
            plan.call(PasCallKind::InitImage),
            PasCall {
                function_id: 0x4200_0201,
                arginfo: 0x82,
                args: [13, 0x8001_0000, 0, 0],
            }
        );
        assert_eq!(
            plan.call(PasCallKind::MemorySetup),
            PasCall {
                function_id: 0x4200_0202,
                arginfo: 3,
                args: [13, 0x55b1_5000, 0x1000, 0],
            }
        );
        assert_eq!(
            plan.call(PasCallKind::AuthAndReset),
            PasCall {
                function_id: 0x4200_0205,
                arginfo: 1,
                args: [13, 0, 0, 0],
            }
        );
    }

    #[test]
    fn metadata_barrier_segment_copy_and_auth_have_strict_order() {
        let steps = plan().steps();
        assert_eq!(steps[0], ZapStep::SystemDataSyncBarrier);
        assert!(matches!(steps[1], ZapStep::Call(PasCallKind::InitImage, _)));
        assert!(matches!(
            steps[2],
            ZapStep::Call(PasCallKind::MemorySetup, _)
        ));
        assert_eq!(steps[3], ZapStep::ClearReservedRegion);
        assert_eq!(steps[4], ZapStep::CopyValidatedSegments);
        assert_eq!(steps[5], ZapStep::SystemDataSyncBarrier);
        assert!(matches!(
            steps[6],
            ZapStep::Call(PasCallKind::AuthAndReset, _)
        ));
        // No support-query, shutdown, CP or secure-mode operation is represented.
        assert_eq!(steps.len(), 7);
    }

    #[test]
    fn metadata_and_reserved_load_ranges_are_validated() {
        assert_eq!(
            ZapPlan::new(0x8001_0001, 6_860, 0x1000),
            Err(ZapPlanError::MisalignedMetadata)
        );
        assert_eq!(
            ZapPlan::new(0x8001_0000, 0, 0x1000),
            Err(ZapPlanError::EmptyMetadata)
        );
        assert_eq!(
            ZapPlan::new(u64::MAX - 7, 16, 0x1000),
            Err(ZapPlanError::MetadataAddressOverflow)
        );
        for size in [0, 1, 0x1001, 0x3000] {
            assert_eq!(
                ZapPlan::new(0x8001_0000, 6_860, size),
                Err(ZapPlanError::InvalidLoadSize)
            );
        }
        assert!(ZapPlan::new(0x8001_0000, 6_860, 0x2000).is_ok());
    }

    #[test]
    fn failed_init_or_memory_setup_never_reaches_authentication() {
        for failing_call in [PasCallKind::InitImage, PasCallKind::MemorySetup] {
            let mut progress = ZapProgress::new();
            if failing_call == PasCallKind::MemorySetup {
                progress
                    .complete(PasCallKind::InitImage, PasOutcome::default())
                    .unwrap();
            }
            let failure = PasOutcome {
                status: 0,
                result: 1,
            };
            assert_eq!(
                progress.complete(failing_call, failure),
                Err(ZapProgressError::PasRejected(failure))
            );
            assert_eq!(progress.phase(), ZapPhase::Failed);
            assert_eq!(
                progress.complete(PasCallKind::AuthAndReset, PasOutcome::default()),
                Err(ZapProgressError::AlreadyFinished)
            );
        }
    }

    #[test]
    fn successful_progress_requires_each_call_in_order() {
        let mut progress = ZapProgress::new();
        assert_eq!(
            progress.complete(PasCallKind::AuthAndReset, PasOutcome::default()),
            Err(ZapProgressError::UnexpectedCall)
        );
        for (call, phase) in [
            (PasCallKind::InitImage, ZapPhase::AwaitMemorySetup),
            (PasCallKind::MemorySetup, ZapPhase::AwaitSegments),
        ] {
            progress.complete(call, PasOutcome::default()).unwrap();
            assert_eq!(progress.phase(), phase);
        }
        assert_eq!(
            progress.complete(PasCallKind::AuthAndReset, PasOutcome::default()),
            Err(ZapProgressError::UnexpectedCall)
        );
        progress.segments_ready().unwrap();
        assert_eq!(progress.phase(), ZapPhase::AwaitAuthAndReset);
        progress
            .complete(PasCallKind::AuthAndReset, PasOutcome::default())
            .unwrap();
        assert_eq!(progress.phase(), ZapPhase::Authenticated);
        assert_eq!(
            progress.complete(PasCallKind::AuthAndReset, PasOutcome::default()),
            Err(ZapProgressError::AlreadyFinished)
        );
    }

    #[test]
    fn segment_completion_cannot_skip_pas_initialization() {
        let mut progress = ZapProgress::new();
        assert_eq!(
            progress.segments_ready(),
            Err(ZapProgressError::UnexpectedSegmentCompletion)
        );
        progress
            .complete(PasCallKind::InitImage, PasOutcome::default())
            .unwrap();
        assert_eq!(
            progress.segments_ready(),
            Err(ZapProgressError::UnexpectedSegmentCompletion)
        );
    }

    #[test]
    fn both_scm_status_and_pas_result_must_be_zero() {
        assert!(PasOutcome::default().succeeded());
        assert!(
            !PasOutcome {
                status: 1,
                result: 0
            }
            .succeeded()
        );
        assert!(
            !PasOutcome {
                status: 0,
                result: 1
            }
            .succeeded()
        );
    }
}
