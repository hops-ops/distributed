//! Pipeline sagas: coordinate [`GenerationJob`] with [`crate::ContentReview`]
//! and [`crate::ContentRelease`].
//!
//! Each definition is a pure [`SagaDefinition`]. Hosts dispatch workers, feed
//! job events, and start the matching saga once a job is ready to verify.
//! Worker timeouts compensate by cancelling the job.

use std::time::Duration;

use distributed::saga::{SagaAction, SagaCommand, SagaDefinition, SagaError, SagaStep};
use serde::{Deserialize, Serialize};

use super::job::{
    AttachReviewInput, JobIdInput, JobReasonInput, RecordDispatchInput, ATTACH_REVIEW, SAGA_CANCEL,
    SAGA_GENERATE, SAGA_READY, SAGA_VERIFY,
};
use super::kind::PipelineKind;
use crate::content_release::{PromoteReleaseInput, CONTENT_RELEASE};
use crate::content_review::{SubmitReviewInput, CONTENT_REVIEW};

/// [`AssetGenerationSaga`] type.
pub const ASSET_GENERATION_SAGA: &str = "game.asset_generation";
/// [`WorldCompileSaga`] type.
pub const WORLD_COMPILE_SAGA: &str = "game.world_compile";
/// [`VoiceGenerationSaga`] type.
pub const VOICE_GENERATION_SAGA: &str = "game.voice_generation";

const STEP_TIMEOUT: Duration = Duration::from_secs(30);
const GENERATE_TIMEOUT: Duration = Duration::from_secs(300);

/// Shared saga data for every generation pipeline.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GenerationSagaData {
    /// Job the saga coordinates.
    pub job_id: String,
    /// Pipeline kind.
    pub pipeline_kind: String,
    /// Who requested the job.
    pub requested_by: String,
    /// Worker run id recorded at dispatch.
    pub external_run_id: String,
    /// Review opened for UGC / avatars.
    pub review_id: String,
    /// Release channel that receives the staged artifacts.
    pub channel: String,
    /// Version staged on the release channel (artifact hash or job id).
    pub version: String,
}

impl GenerationSagaData {
    /// Saga data for `job_id` of `kind`.
    pub fn new(
        job_id: impl Into<String>,
        kind: PipelineKind,
        requested_by: impl Into<String>,
    ) -> Self {
        let job_id = job_id.into();
        Self {
            review_id: job_id.clone(),
            version: job_id.clone(),
            channel: "staging".into(),
            job_id,
            pipeline_kind: kind.as_str().to_string(),
            requested_by: requested_by.into(),
            external_run_id: String::new(),
        }
    }

    fn job_cell(&self) -> String {
        format!("GenerationJob:{}", self.job_id)
    }

    fn review_cell(&self) -> String {
        format!("{CONTENT_REVIEW}:{}", self.review_id)
    }

    fn release_cell(&self) -> String {
        format!("{CONTENT_RELEASE}:{}", self.channel)
    }

    fn run_id(&self, saga_id: &str) -> String {
        if self.external_run_id.is_empty() {
            format!("run-{saga_id}")
        } else {
            self.external_run_id.clone()
        }
    }
}

fn dispatch_action(saga_id: &str, data: &GenerationSagaData) -> Result<SagaAction, SagaError> {
    SagaCommand::json(
        data.job_cell(),
        SAGA_GENERATE,
        &RecordDispatchInput {
            job_id: data.job_id.clone(),
            external_run_id: data.run_id(saga_id),
        },
    )
    .map(Into::into)
}

fn verify_action(data: &GenerationSagaData) -> Result<SagaAction, SagaError> {
    SagaCommand::json(
        data.job_cell(),
        SAGA_VERIFY,
        &JobIdInput {
            job_id: data.job_id.clone(),
        },
    )
    .map(Into::into)
}

fn moderate_action(data: &GenerationSagaData) -> Result<SagaAction, SagaError> {
    SagaCommand::json(
        data.review_cell(),
        crate::content_review::SAGA_SUBMIT,
        &SubmitReviewInput {
            review_id: data.review_id.clone(),
            content_id: data.job_id.clone(),
        },
    )
    .map(Into::into)
}

fn attach_review_compensation(data: &GenerationSagaData) -> Result<SagaCommand, SagaError> {
    SagaCommand::json(
        data.job_cell(),
        ATTACH_REVIEW,
        &AttachReviewInput {
            job_id: data.job_id.clone(),
            review_id: data.review_id.clone(),
        },
    )
}

fn ready_action(data: &GenerationSagaData) -> Result<SagaAction, SagaError> {
    SagaCommand::json(
        data.job_cell(),
        SAGA_READY,
        &AttachReviewInput {
            job_id: data.job_id.clone(),
            review_id: data.review_id.clone(),
        },
    )
    .map(Into::into)
}

fn stage_action(data: &GenerationSagaData) -> Result<SagaAction, SagaError> {
    SagaCommand::json(
        data.release_cell(),
        crate::content_release::SAGA_PROMOTE,
        &PromoteReleaseInput {
            channel: data.channel.clone(),
            version: data.version.clone(),
            notes: format!("staged generation job {}", data.job_id),
        },
    )
    .map(Into::into)
}

fn cancel_job(data: &GenerationSagaData, reason: &str) -> Result<Option<SagaCommand>, SagaError> {
    SagaCommand::json(
        data.job_cell(),
        SAGA_CANCEL,
        &JobReasonInput {
            job_id: data.job_id.clone(),
            reason: reason.to_string(),
            backoff_ms: 0,
        },
    )
    .map(Some)
}

fn unknown_step(step: &str) -> SagaError {
    SagaError::Definition(format!("unknown step {step}"))
}

/// Avatar and biome-kit generation: dispatch, verify, moderate, stage.
pub struct AssetGenerationSaga;

impl SagaDefinition for AssetGenerationSaga {
    const SAGA_TYPE: &'static str = ASSET_GENERATION_SAGA;
    const REPLY_TO: &'static str = "asset-generation-saga";
    const TIMEOUT_COMMAND: &'static str = "game.asset_generation.timeout";
    type Data = GenerationSagaData;

    fn steps() -> &'static [SagaStep] {
        const STEPS: &[SagaStep] = &[
            SagaStep::new("dispatch", GENERATE_TIMEOUT),
            SagaStep::new("verify", STEP_TIMEOUT),
            SagaStep::new("moderate", STEP_TIMEOUT),
            SagaStep::new("ready", STEP_TIMEOUT),
            SagaStep::new("stage", STEP_TIMEOUT),
        ];
        STEPS
    }

    fn action(step: &str, saga_id: &str, data: &Self::Data) -> Result<SagaAction, SagaError> {
        match step {
            "dispatch" => dispatch_action(saga_id, data),
            "verify" => verify_action(data),
            "moderate" => moderate_action(data),
            "ready" => ready_action(data),
            "stage" => stage_action(data),
            other => Err(unknown_step(other)),
        }
    }

    fn compensation(
        step: &str,
        _member: usize,
        _saga_id: &str,
        data: &Self::Data,
    ) -> Result<Option<SagaCommand>, SagaError> {
        match step {
            "dispatch" => cancel_job(data, "generation dispatch compensated"),
            "verify" => cancel_job(data, "license or hash verification compensated"),
            "moderate" => cancel_job(data, "moderation compensated"),
            "ready" => cancel_job(data, "ready transition compensated"),
            "stage" => Ok(None),
            other => Err(unknown_step(other)),
        }
    }

    fn on_step_succeeded(step: &str, _member: usize, data: &mut Self::Data, _output: &[u8]) {
        if step == "dispatch" && data.external_run_id.is_empty() {
            data.external_run_id = format!("run-{}", data.job_id);
        }
        if step == "moderate" && data.review_id.is_empty() {
            data.review_id = data.job_id.clone();
        }
    }
}

/// Voice and foley generation: same coordination as assets, voice worker.
pub struct VoiceGenerationSaga;

impl SagaDefinition for VoiceGenerationSaga {
    const SAGA_TYPE: &'static str = VOICE_GENERATION_SAGA;
    const REPLY_TO: &'static str = "voice-generation-saga";
    const TIMEOUT_COMMAND: &'static str = "game.voice_generation.timeout";
    type Data = GenerationSagaData;

    fn steps() -> &'static [SagaStep] {
        AssetGenerationSaga::steps()
    }

    fn action(step: &str, saga_id: &str, data: &Self::Data) -> Result<SagaAction, SagaError> {
        AssetGenerationSaga::action(step, saga_id, data)
    }

    fn compensation(
        step: &str,
        member: usize,
        saga_id: &str,
        data: &Self::Data,
    ) -> Result<Option<SagaCommand>, SagaError> {
        AssetGenerationSaga::compensation(step, member, saga_id, data)
    }

    fn on_step_succeeded(step: &str, member: usize, data: &mut Self::Data, output: &[u8]) {
        AssetGenerationSaga::on_step_succeeded(step, member, data, output);
    }
}

/// World-chunk compile: dispatch, verify, stage. No moderation review.
pub struct WorldCompileSaga;

impl SagaDefinition for WorldCompileSaga {
    const SAGA_TYPE: &'static str = WORLD_COMPILE_SAGA;
    const REPLY_TO: &'static str = "world-compile-saga";
    const TIMEOUT_COMMAND: &'static str = "game.world_compile.timeout";
    type Data = GenerationSagaData;

    fn steps() -> &'static [SagaStep] {
        const STEPS: &[SagaStep] = &[
            SagaStep::new("dispatch", GENERATE_TIMEOUT),
            SagaStep::new("verify", STEP_TIMEOUT),
            SagaStep::new("stage", STEP_TIMEOUT),
        ];
        STEPS
    }

    fn action(step: &str, saga_id: &str, data: &Self::Data) -> Result<SagaAction, SagaError> {
        match step {
            "dispatch" => dispatch_action(saga_id, data),
            "verify" => verify_action(data),
            "stage" => stage_action(data),
            other => Err(unknown_step(other)),
        }
    }

    fn compensation(
        step: &str,
        _member: usize,
        _saga_id: &str,
        data: &Self::Data,
    ) -> Result<Option<SagaCommand>, SagaError> {
        match step {
            "dispatch" => cancel_job(data, "world compile dispatch compensated"),
            "verify" => cancel_job(data, "world compile verification compensated"),
            "stage" => Ok(None),
            other => Err(unknown_step(other)),
        }
    }
}

/// Review id a moderated pipeline opens for `job_id`.
pub fn review_id_for(job_id: &str) -> String {
    job_id.to_string()
}

/// Attach-review command a host emits after the moderate step succeeds.
pub fn attach_review_command(data: &GenerationSagaData) -> Result<SagaCommand, SagaError> {
    attach_review_compensation(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed::saga::SagaAction;

    fn data(kind: PipelineKind) -> GenerationSagaData {
        GenerationSagaData::new("job-1", kind, "p1")
    }

    fn command_type(action: SagaAction) -> String {
        match action {
            SagaAction::Single(command) => command.command_type,
            SagaAction::FanOut(_) => panic!("pipeline sagas dispatch a single command"),
        }
    }

    #[test]
    fn asset_saga_dispatches_job_review_and_release_commands() {
        let data = data(PipelineKind::Avatar3D);
        assert_eq!(
            command_type(AssetGenerationSaga::action("dispatch", "s1", &data).unwrap()),
            SAGA_GENERATE
        );
        assert_eq!(
            command_type(AssetGenerationSaga::action("verify", "s1", &data).unwrap()),
            SAGA_VERIFY
        );
        assert_eq!(
            command_type(AssetGenerationSaga::action("moderate", "s1", &data).unwrap()),
            crate::content_review::SAGA_SUBMIT
        );
        assert_eq!(
            command_type(AssetGenerationSaga::action("ready", "s1", &data).unwrap()),
            SAGA_READY
        );
        assert_eq!(
            command_type(AssetGenerationSaga::action("stage", "s1", &data).unwrap()),
            crate::content_release::SAGA_PROMOTE
        );
        let compensation = AssetGenerationSaga::compensation("dispatch", 0, "s1", &data)
            .unwrap()
            .unwrap();
        assert_eq!(compensation.command_type, SAGA_CANCEL);
    }

    #[test]
    fn voice_saga_reuses_the_asset_steps() {
        assert_eq!(VoiceGenerationSaga::steps().len(), 5);
        assert_eq!(VoiceGenerationSaga::SAGA_TYPE, VOICE_GENERATION_SAGA);
        let data = data(PipelineKind::VoiceAndFoley);
        assert_eq!(
            command_type(VoiceGenerationSaga::action("moderate", "s1", &data).unwrap()),
            crate::content_review::SAGA_SUBMIT
        );
    }

    #[test]
    fn world_compile_saga_skips_moderation() {
        let steps: Vec<_> = WorldCompileSaga::steps()
            .iter()
            .map(|step| step.name)
            .collect();
        assert_eq!(steps, ["dispatch", "verify", "stage"]);
        let data = data(PipelineKind::WorldChunkCompile);
        assert_eq!(
            command_type(WorldCompileSaga::action("stage", "s1", &data).unwrap()),
            crate::content_release::SAGA_PROMOTE
        );
        assert!(WorldCompileSaga::action("moderate", "s1", &data).is_err());
    }
}
