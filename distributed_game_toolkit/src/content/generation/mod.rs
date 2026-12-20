//! Event-driven content generation pipelines.
//!
//! [`GenerationJob`] is the `wasm32`-clean aggregate. Pipeline
//! [`SagaDefinition`](distributed::saga::SagaDefinition)s coordinate that job
//! with [`crate::ContentReview`] and [`crate::ContentRelease`]. Native hosts
//! dispatch work through [`GenerationWorkerClient`](worker::GenerationWorkerClient).

pub mod job;
pub mod kind;
pub mod license;
pub mod reply;
pub mod saga;
#[cfg(not(target_arch = "wasm32"))]
pub mod worker;

pub use job::{
    install_generation_job, mount_generation_job, retry_backoff_ms, ArtifactRef, AttachReviewInput,
    CompleteJobInput, GenerationJob, GenerationJobState, JobError, JobIdInput, JobReasonInput,
    MarkReadyInput, RecordDispatchInput, RecordModerationInput, SubmitJobInput, WorkerFailureInput,
    WorkerRunInput, ATTACH_REVIEW, CANCEL, COMPLETE, DEFAULT_MAX_ATTEMPTS, FAIL, GENERATION_JOB,
    HEARTBEAT, MARK_READY, RECORD_DISPATCH, RECORD_MODERATION, RETRY, SAGA_CANCEL, SAGA_GENERATE,
    SAGA_READY, SAGA_VERIFY, STATUS_CANCELLED, STATUS_DISPATCHED, STATUS_FAILED, STATUS_GENERATING,
    STATUS_PENDING_MODERATION, STATUS_READY, STATUS_REQUESTED, STATUS_VERIFYING, SUBMIT, VERIFY,
};
pub use kind::{PipelineKind, WORKER_PHOTO_TO_3D, WORKER_VOICE_FORGE, WORKER_WORLD_COMPILER};
pub use license::{
    validate_artifact_identity, validate_commercial_license, COMMERCIAL_SAFE_LICENSES,
};
pub use saga::{
    attach_review_command, review_id_for, AssetGenerationSaga, GenerationSagaData,
    VoiceGenerationSaga, WorldCompileSaga, ASSET_GENERATION_SAGA, VOICE_GENERATION_SAGA,
    WORLD_COMPILE_SAGA,
};
#[cfg(not(target_arch = "wasm32"))]
pub use worker::{
    DispatchReceipt, DispatchRequest, GenerationWorkerClient, HttpGenerationWorker,
    InMemoryGenerationWorker, WorkerError,
};
