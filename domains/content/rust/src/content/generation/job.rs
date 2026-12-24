//! Event-sourced generation job: one cell per `job_id`.
//!
//! Lifecycle:
//! `Requested -> Dispatched -> Generating -> VerifyingLicenseAndHash ->
//! PendingModeration -> ReadyForRelease`, or `Failed` / `Cancelled`.
//! Times come from the host clock.

#![allow(missing_docs)]

use distributed::command::{typed_command, PreparedCommand, Succeeded};
use distributed::microsvc::cell_host::AggregateCell;
use distributed::microsvc::{
    CausalCommandContext, CausalRouteDependencies, HandlerError, PortableCommand, Routes,
};
use distributed::schedule::Capability;
use distributed::{sourced, Entity};
use serde::{Deserialize, Serialize};

use super::kind::PipelineKind;
use super::license::validate_artifact_identity;
use super::reply::PendingSagaReply;
use crate::clock::{now_ms, rejected};
use crate::error::{
    clip_reason, require_id, validate_input_spec, ARTIFACTS_MAX, ERROR_HISTORY_MAX,
};
use crate::roles::{
    ADMIN_ROLE, CONTENT_ADMIN_ROLE, GENERATION_WORKER_ROLE, MODERATOR_ROLE, PLAYER_ROLE,
};

/// Aggregate type (cell `GenerationJob:{job_id}`).
pub const GENERATION_JOB: &str = "GenerationJob";
/// Submit a generation job.
pub const SUBMIT: &str = "generation_job.submit";
/// Record that a worker accepted the job.
pub const RECORD_DISPATCH: &str = "generation_job.record_dispatch";
/// Worker progress / heartbeat.
pub const HEARTBEAT: &str = "generation_job.heartbeat";
/// Worker finished with an artifact manifest.
pub const COMPLETE: &str = "generation_job.complete";
/// Verify content hashes and commercial-safe licenses.
pub const VERIFY: &str = "generation_job.verify";
/// Attach the moderation review opened for this job.
pub const ATTACH_REVIEW: &str = "generation_job.attach_review";
/// Record a moderator decision for the attached review and artifact revision.
pub const RECORD_MODERATION: &str = "generation_job.record_moderation";
/// Mark a verified (and, when required, moderated) job ready for release.
pub const MARK_READY: &str = "generation_job.mark_ready";
/// Transient failure: bump attempt and record backoff.
pub const RETRY: &str = "generation_job.retry";
/// Terminal failure.
pub const FAIL: &str = "generation_job.fail";
/// Cancel a non-terminal job.
pub const CANCEL: &str = "generation_job.cancel";
/// Saga participant: start generation and reply when output is durable.
pub const SAGA_GENERATE: &str = "generation_job.saga_generate";
/// Saga participant: verify artifacts and reply with the outcome.
pub const SAGA_VERIFY: &str = "generation_job.saga_verify";
/// Saga participant: persist moderation approval and mark the job ready.
pub const SAGA_READY: &str = "generation_job.saga_ready";
/// Saga participant: cancel the job and reply.
pub const SAGA_CANCEL: &str = "generation_job.saga_cancel";

/// Job submitted, waiting for a worker.
pub const STATUS_REQUESTED: &str = "requested";
/// Worker accepted the job.
pub const STATUS_DISPATCHED: &str = "dispatched";
/// Worker is producing artifacts.
pub const STATUS_GENERATING: &str = "generating";
/// Artifacts received; hashes and licenses still to check.
pub const STATUS_VERIFYING: &str = "verifying_license_and_hash";
/// Waiting for [`crate::ContentReview`].
pub const STATUS_PENDING_MODERATION: &str = "pending_moderation";
/// Verified artifacts may be staged on [`crate::ContentRelease`].
pub const STATUS_READY: &str = "ready_for_release";
/// Terminal failure.
pub const STATUS_FAILED: &str = "failed";
/// Cancelled by the requester or an operator.
pub const STATUS_CANCELLED: &str = "cancelled";

/// Default retry budget.
pub const DEFAULT_MAX_ATTEMPTS: u32 = 3;
/// Cap on recorded backoff.
pub const MAX_BACKOFF_MS: u64 = 60_000;

/// One content-addressed output artifact.
#[derive(
    Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, distributed::command::CommandInput,
)]
#[serde(deny_unknown_fields)]
pub struct ArtifactRef {
    /// Artifact name within the job.
    pub name: String,
    /// SHA-256 hex digest of the bytes.
    pub sha256: String,
    /// SPDX license identifier.
    pub license: String,
    /// Optional locator (content-addressed store URI).
    pub uri: String,
}

/// One recorded failure.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobError {
    /// Attempt that failed.
    pub attempt: u32,
    /// Failure message.
    pub message: String,
    /// Host clock, Unix ms.
    pub at_ms: u64,
    /// Transient failures may be retried.
    pub transient: bool,
}

/// One generation job.
#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct GenerationJob {
    entity: Entity,
    job_id: String,
    pipeline_kind: String,
    worker: String,
    requested_by: String,
    input_spec: String,
    status: String,
    attempt: u32,
    max_attempts: u32,
    external_run_id: String,
    output_artifact_refs: Vec<ArtifactRef>,
    moderation_review_id: String,
    moderation_status: String,
    artifact_revision: String,
    error_history: Vec<JobError>,
    last_heartbeat_ms: u64,
    backoff_ms: u64,
    next_retry_at_ms: u64,
    requested_at_ms: u64,
    pending_saga: Option<PendingSagaReply>,
}

/// Post-transition job: one `generation_jobs` read-model row.
#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    distributed::domain_event::DomainState,
    distributed::command::CommandOutput,
)]
#[domain_state(version = 1)]
pub struct GenerationJobState {
    /// Job id.
    pub job_id: String,
    /// [`PipelineKind`] snake_case name.
    pub pipeline_kind: String,
    /// External worker name.
    pub worker: String,
    /// Who submitted the job.
    pub requested_by: String,
    /// Input spec.
    pub input_spec: String,
    /// Lifecycle status.
    pub status: String,
    /// Current attempt (1-based).
    pub attempt: u32,
    /// Retry budget.
    pub max_attempts: u32,
    /// Worker run id, or empty.
    pub external_run_id: String,
    /// Artifact manifest as JSON.
    pub artifacts_json: String,
    /// Opened review id, or empty.
    pub moderation_review_id: String,
    /// Recorded moderation decision, or empty.
    pub moderation_status: String,
    /// Verified artifact revision (primary SHA-256), or empty.
    pub artifact_revision: String,
    /// Error history as JSON.
    pub error_history_json: String,
    /// Last heartbeat (Unix ms).
    pub last_heartbeat_ms: u64,
    /// Last recorded backoff.
    pub backoff_ms: u64,
    /// Earliest retry time (Unix ms), or 0.
    pub next_retry_at_ms: u64,
}

impl From<&GenerationJob> for GenerationJobState {
    fn from(job: &GenerationJob) -> Self {
        Self {
            job_id: job.job_id.clone(),
            pipeline_kind: job.pipeline_kind.clone(),
            worker: job.worker.clone(),
            requested_by: job.requested_by.clone(),
            input_spec: job.input_spec.clone(),
            status: job.status.clone(),
            attempt: job.attempt,
            max_attempts: job.max_attempts,
            external_run_id: job.external_run_id.clone(),
            artifacts_json: serde_json::to_string(&job.output_artifact_refs)
                .unwrap_or_else(|_| "[]".into()),
            moderation_review_id: job.moderation_review_id.clone(),
            moderation_status: job.moderation_status.clone(),
            artifact_revision: job.artifact_revision.clone(),
            error_history_json: serde_json::to_string(&job.error_history)
                .unwrap_or_else(|_| "[]".into()),
            last_heartbeat_ms: job.last_heartbeat_ms,
            backoff_ms: job.backoff_ms,
            next_retry_at_ms: job.next_retry_at_ms,
        }
    }
}

#[sourced(
    entity,
    aggregate_type = "GenerationJob",
    events = "GenerationJobEvent",
    domain_state = GenerationJobState
)]
impl GenerationJob {
    #[event("generation_job.requested", version = 1, domain)]
    fn requested(
        &mut self,
        job_id: String,
        pipeline_kind: String,
        requested_by: String,
        input_spec: String,
        max_attempts: u32,
        at_ms: u64,
    ) {
        self.entity.set_id(&job_id);
        self.job_id = job_id;
        self.worker = PipelineKind::parse(&pipeline_kind)
            .map(|kind| kind.worker().to_string())
            .unwrap_or_default();
        self.pipeline_kind = pipeline_kind;
        self.requested_by = requested_by;
        self.input_spec = input_spec;
        self.status = STATUS_REQUESTED.to_string();
        self.attempt = 1;
        self.max_attempts = max_attempts;
        self.requested_at_ms = at_ms;
        self.last_heartbeat_ms = at_ms;
    }

    #[event("generation_job.dispatched", version = 1, domain)]
    fn dispatched(&mut self, external_run_id: String, at_ms: u64) {
        self.status = STATUS_DISPATCHED.to_string();
        self.external_run_id = external_run_id;
        self.last_heartbeat_ms = at_ms;
        self.backoff_ms = 0;
        self.next_retry_at_ms = 0;
    }

    #[event("generation_job.heartbeat", version = 1, domain)]
    fn heartbeat_recorded(&mut self, at_ms: u64) {
        self.status = STATUS_GENERATING.to_string();
        self.last_heartbeat_ms = at_ms;
    }

    #[event("generation_job.completed", version = 1, domain)]
    fn completed(&mut self, artifacts: Vec<ArtifactRef>, at_ms: u64) {
        self.status = STATUS_VERIFYING.to_string();
        self.output_artifact_refs = artifacts;
        self.last_heartbeat_ms = at_ms;
    }

    #[event("generation_job.verified", version = 1, domain)]
    fn verified(&mut self, next_status: String, artifacts: Vec<ArtifactRef>) {
        self.artifact_revision = artifacts
            .first()
            .map(|artifact| artifact.sha256.clone())
            .unwrap_or_default();
        self.status = next_status;
        self.output_artifact_refs = artifacts;
    }

    #[event("generation_job.review_attached", version = 1, domain)]
    fn review_attached(&mut self, review_id: String) {
        self.moderation_review_id = review_id;
        self.status = STATUS_PENDING_MODERATION.to_string();
    }

    #[event("generation_job.moderation_recorded", version = 1, domain)]
    fn moderation_recorded(&mut self, status: String) {
        self.moderation_status = status;
    }

    #[event("generation_job.ready", version = 1, domain)]
    fn marked_ready(&mut self) {
        self.status = STATUS_READY.to_string();
    }

    #[event("generation_job.retry_scheduled", version = 1, domain)]
    fn retry_scheduled(
        &mut self,
        attempt: u32,
        backoff_ms: u64,
        next_retry_at_ms: u64,
        error: JobError,
    ) {
        self.attempt = attempt;
        self.backoff_ms = backoff_ms;
        self.next_retry_at_ms = next_retry_at_ms;
        self.status = STATUS_REQUESTED.to_string();
        self.external_run_id.clear();
        self.push_error(error);
    }

    #[event("generation_job.failed", version = 1, domain)]
    fn failed(&mut self, error: JobError) {
        self.status = STATUS_FAILED.to_string();
        self.push_error(error);
    }

    #[event("generation_job.cancelled", version = 1, domain)]
    fn cancelled(&mut self, error: JobError) {
        self.status = STATUS_CANCELLED.to_string();
        self.push_error(error);
    }

    #[event("generation_job.saga_armed", version = 1)]
    fn saga_armed(&mut self, pending: PendingSagaReply) {
        self.pending_saga = Some(pending);
    }

    #[event("generation_job.saga_cleared", version = 1)]
    fn saga_cleared(&mut self) {
        self.pending_saga = None;
    }
}

impl GenerationJob {
    /// Outward state.
    pub fn state(&self) -> GenerationJobState {
        GenerationJobState::from(self)
    }

    /// Artifact manifest.
    pub fn artifacts(&self) -> &[ArtifactRef] {
        &self.output_artifact_refs
    }

    /// Recorded failures.
    pub fn error_history(&self) -> &[JobError] {
        &self.error_history
    }

    /// Pipeline kind stored on the job.
    pub fn pipeline_kind(&self) -> Result<PipelineKind, String> {
        PipelineKind::parse(&self.pipeline_kind)
    }

    /// Record a worker dispatch. The job must be waiting and past any backoff.
    pub fn apply_dispatch(&mut self, run_id: String, now: u64) -> Result<(), String> {
        if self.status == STATUS_DISPATCHED && self.external_run_id == run_id {
            return Ok(());
        }
        if self.status != STATUS_REQUESTED {
            return Err("job is not waiting for dispatch".into());
        }
        if self.next_retry_at_ms > 0 && now < self.next_retry_at_ms {
            return Err("retry backoff has not elapsed".into());
        }
        self.dispatched(run_id, now)
            .map_err(|error| error.to_string())
    }

    /// True when generation output is already durable.
    pub fn generation_settled(&self) -> bool {
        matches!(
            self.status.as_str(),
            STATUS_VERIFYING | STATUS_PENDING_MODERATION | STATUS_READY
        )
    }

    /// Pending saga reply token, if a saga command is waiting on this job.
    pub fn pending_saga(&self) -> Option<&PendingSagaReply> {
        self.pending_saga.as_ref()
    }

    fn push_error(&mut self, error: JobError) {
        self.error_history.push(error);
        if self.error_history.len() > ERROR_HISTORY_MAX {
            let extra = self.error_history.len() - ERROR_HISTORY_MAX;
            self.error_history.drain(0..extra);
        }
    }

    fn is_terminal(&self) -> bool {
        matches!(
            self.status.as_str(),
            STATUS_READY | STATUS_FAILED | STATUS_CANCELLED
        )
    }
}

/// [`SUBMIT`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct SubmitJobInput {
    /// Job id (the cell shard).
    pub job_id: String,
    /// Pipeline kind (`avatar_3d`, `biome_kit_3d`, `voice_and_foley`, `world_chunk_compile`).
    pub pipeline_kind: String,
    /// Worker input spec.
    pub input_spec: String,
    /// Retry budget; 0 means [`DEFAULT_MAX_ATTEMPTS`].
    pub max_attempts: u32,
}

/// Job id only.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct JobIdInput {
    /// Job id.
    pub job_id: String,
}

/// Worker callback fenced to the current attempt and run.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct WorkerRunInput {
    /// Job id.
    pub job_id: String,
    /// Attempt this callback belongs to.
    pub attempt: u32,
    /// Run id recorded at dispatch.
    pub external_run_id: String,
}

/// [`RECORD_DISPATCH`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct RecordDispatchInput {
    /// Job id.
    pub job_id: String,
    /// Worker's run id.
    pub external_run_id: String,
}

/// [`COMPLETE`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct CompleteJobInput {
    /// Job id.
    pub job_id: String,
    /// Attempt this completion belongs to.
    pub attempt: u32,
    /// Run id recorded at dispatch.
    pub external_run_id: String,
    /// Artifact manifest.
    pub artifacts: Vec<ArtifactRef>,
}

/// [`ATTACH_REVIEW`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct AttachReviewInput {
    /// Job id.
    pub job_id: String,
    /// Review id opened for this job.
    pub review_id: String,
}

/// [`CANCEL`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct JobReasonInput {
    /// Job id.
    pub job_id: String,
    /// Why the job was cancelled.
    pub reason: String,
    /// Unused by cancel; kept so saga compensation payloads stay stable.
    pub backoff_ms: u64,
}

/// [`RETRY`] / [`FAIL`] input, fenced to the current attempt and run.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct WorkerFailureInput {
    /// Job id.
    pub job_id: String,
    /// Attempt this failure belongs to.
    pub attempt: u32,
    /// Run id recorded at dispatch, or empty before dispatch.
    pub external_run_id: String,
    /// Why the job failed or should retry.
    pub reason: String,
    /// Optional explicit backoff; 0 chooses exponential backoff from the attempt.
    pub backoff_ms: u64,
}

/// [`MARK_READY`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct MarkReadyInput {
    /// Job id.
    pub job_id: String,
    /// Review id; must equal the job id.
    pub review_id: String,
    /// Verified artifact revision.
    pub artifact_revision: String,
}

/// [`RECORD_MODERATION`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct RecordModerationInput {
    /// Job id.
    pub job_id: String,
    /// Review id; must equal the job id.
    pub review_id: String,
    /// Verified artifact revision.
    pub artifact_revision: String,
    /// `approved` or `rejected`.
    pub decision: String,
    /// Moderator reason.
    pub reason: String,
}

fn is_player(ctx: &CausalCommandContext<'_, GenerationJob>) -> bool {
    ctx.session().has_role(PLAYER_ROLE)
        || ctx.session().has_role(GENERATION_WORKER_ROLE)
        || ctx.session().has_role(ADMIN_ROLE)
}

fn is_worker(ctx: &CausalCommandContext<'_, GenerationJob>) -> bool {
    ctx.session().has_role(GENERATION_WORKER_ROLE) || ctx.session().has_role(ADMIN_ROLE)
}

fn is_moderator(ctx: &CausalCommandContext<'_, GenerationJob>) -> bool {
    ctx.session().has_role(MODERATOR_ROLE) || ctx.session().has_role(ADMIN_ROLE)
}

fn is_ready_actor(ctx: &CausalCommandContext<'_, GenerationJob>) -> bool {
    is_moderator(ctx) || ctx.session().has_role(CONTENT_ADMIN_ROLE)
}

fn require_current_run(
    job: &GenerationJob,
    attempt: u32,
    external_run_id: &str,
) -> Result<(), HandlerError> {
    if job.attempt != attempt {
        return Err(rejected("stale generation attempt"));
    }
    let run_id = external_run_id.trim();
    if job.external_run_id.is_empty() {
        if !run_id.is_empty() {
            return Err(rejected("stale generation run"));
        }
        return Ok(());
    }
    if job.external_run_id != run_id {
        return Err(rejected("stale generation run"));
    }
    Ok(())
}

fn is_transport(ctx: &CausalCommandContext<'_, GenerationJob>) -> bool {
    ctx.session()
        .has_role(distributed::microsvc::TRANSPORT_ROLE)
}

async fn commit_job(
    repo: distributed::microsvc::CausalRepository<'_, '_, GenerationJob>,
    mut job: distributed::microsvc::AggregateCheckout<GenerationJob>,
    reply: Option<distributed::outbox::OutboxMessage>,
) -> Result<PreparedCommand<Succeeded<GenerationJobState>>, HandlerError> {
    if reply.is_some() && job.pending_saga().is_some() {
        job.saga_cleared().map_err(rejected)?;
    }
    let state = job.state();
    let mut commit = repo.publish_events();
    if let Some(reply) = reply {
        commit = commit.outbox(reply);
    }
    commit.commit(job)?.succeeded(state)
}

fn settled_reply(
    job: &GenerationJob,
) -> Result<Option<distributed::outbox::OutboxMessage>, HandlerError> {
    let Some(pending) = job.pending_saga() else {
        return Ok(None);
    };
    if job.generation_settled() || job.status == STATUS_READY {
        return Ok(Some(pending.succeeded()?));
    }
    if job.status == STATUS_FAILED || job.status == STATUS_CANCELLED {
        return Ok(Some(pending.failed("generation did not complete")?));
    }
    Ok(None)
}

fn require_job_review(
    job: &GenerationJob,
    review_id: &str,
    revision: &str,
) -> Result<(), HandlerError> {
    if review_id != job.job_id {
        return Err(rejected("review id must match the job id"));
    }
    if job.moderation_review_id != review_id {
        return Err(rejected("moderation review is not attached"));
    }
    if job.artifact_revision.is_empty() || job.artifact_revision != revision {
        return Err(rejected(
            "artifact revision does not match the verified output",
        ));
    }
    Ok(())
}

fn backoff_for(attempt: u32, requested: u64) -> u64 {
    if requested > 0 {
        return requested.min(MAX_BACKOFF_MS);
    }
    let shift = attempt.saturating_sub(1).min(6);
    (1_000u64.saturating_mul(1 << shift)).min(MAX_BACKOFF_MS)
}

fn normalize_artifacts(artifacts: &[ArtifactRef]) -> Result<Vec<ArtifactRef>, String> {
    if artifacts.is_empty() {
        return Err("artifacts must not be empty".into());
    }
    if artifacts.len() > ARTIFACTS_MAX {
        return Err(format!("at most {ARTIFACTS_MAX} artifacts"));
    }
    let mut normalized = Vec::with_capacity(artifacts.len());
    for artifact in artifacts {
        let name = require_id("artifact.name", &artifact.name)?;
        let (sha256, license) = validate_artifact_identity(&artifact.sha256, &artifact.license)?;
        let uri = artifact.uri.trim().to_string();
        if uri.len() > 256 {
            return Err("artifact.uri must be at most 256 characters".into());
        }
        normalized.push(ArtifactRef {
            name,
            sha256,
            license,
            uri,
        });
    }
    Ok(normalized)
}

async fn load_job<'a>(
    ctx: &'a CausalCommandContext<'a, GenerationJob>,
    job_id: &str,
) -> Result<distributed::microsvc::AggregateCheckout<GenerationJob>, HandlerError> {
    ctx.repo()
        .get(job_id)
        .await?
        .ok_or_else(|| rejected("no job"))
}

async fn handle_submit(
    ctx: &CausalCommandContext<'_, GenerationJob>,
    input: SubmitJobInput,
) -> Result<PreparedCommand<Succeeded<GenerationJobState>>, HandlerError> {
    let job_id = require_id("job_id", &input.job_id).map_err(rejected)?;
    let kind = PipelineKind::parse(&input.pipeline_kind).map_err(rejected)?;
    let input_spec = validate_input_spec(&input.input_spec).map_err(rejected)?;
    let max_attempts = if input.max_attempts == 0 {
        DEFAULT_MAX_ATTEMPTS
    } else {
        input.max_attempts.min(8)
    };
    let requester = ctx.user_id()?.to_string();
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut job = match repo.get(&job_id).await? {
        Some(job) => job,
        None => repo.create(),
    };
    if !job.job_id.is_empty() {
        if job.requested_by == requester
            && job.pipeline_kind == kind.as_str()
            && job.input_spec == input_spec
        {
            let state = job.state();
            return repo.commit(job)?.succeeded(state);
        }
        return Err(rejected("job already exists"));
    }
    job.requested(
        job_id,
        kind.as_str().to_string(),
        requester,
        input_spec,
        max_attempts,
        now,
    )
    .map_err(rejected)?;
    let state = job.state();
    repo.publish_events().commit(job)?.succeeded(state)
}

async fn handle_dispatch(
    ctx: &CausalCommandContext<'_, GenerationJob>,
    input: RecordDispatchInput,
) -> Result<PreparedCommand<Succeeded<GenerationJobState>>, HandlerError> {
    let job_id = require_id("job_id", &input.job_id).map_err(rejected)?;
    let run_id = require_id("external_run_id", &input.external_run_id).map_err(rejected)?;
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut job = load_job(ctx, &job_id).await?;
    job.apply_dispatch(run_id, now).map_err(rejected)?;
    let state = job.state();
    repo.publish_events().commit(job)?.succeeded(state)
}

async fn handle_heartbeat(
    ctx: &CausalCommandContext<'_, GenerationJob>,
    input: WorkerRunInput,
) -> Result<PreparedCommand<Succeeded<GenerationJobState>>, HandlerError> {
    let job_id = require_id("job_id", &input.job_id).map_err(rejected)?;
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut job = load_job(ctx, &job_id).await?;
    require_current_run(&job, input.attempt, &input.external_run_id)?;
    if job.status != STATUS_DISPATCHED && job.status != STATUS_GENERATING {
        return Err(rejected("job is not generating"));
    }
    job.heartbeat_recorded(now).map_err(rejected)?;
    let state = job.state();
    repo.publish_events().commit(job)?.succeeded(state)
}

async fn handle_complete(
    ctx: &CausalCommandContext<'_, GenerationJob>,
    input: CompleteJobInput,
) -> Result<PreparedCommand<Succeeded<GenerationJobState>>, HandlerError> {
    let job_id = require_id("job_id", &input.job_id).map_err(rejected)?;
    if input.artifacts.is_empty() || input.artifacts.len() > ARTIFACTS_MAX {
        return Err(rejected(format!(
            "artifacts must contain 1..={ARTIFACTS_MAX} entries"
        )));
    }
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut job = load_job(ctx, &job_id).await?;
    require_current_run(&job, input.attempt, &input.external_run_id)?;
    if job.status == STATUS_VERIFYING {
        let state = job.state();
        return repo.commit(job)?.succeeded(state);
    }
    if job.status != STATUS_DISPATCHED && job.status != STATUS_GENERATING {
        return Err(rejected("job is not generating"));
    }
    job.completed(input.artifacts, now).map_err(rejected)?;
    let reply = settled_reply(&job)?;
    commit_job(repo, job, reply).await
}

async fn handle_verify(
    ctx: &CausalCommandContext<'_, GenerationJob>,
    input: JobIdInput,
) -> Result<PreparedCommand<Succeeded<GenerationJobState>>, HandlerError> {
    let job_id = require_id("job_id", &input.job_id).map_err(rejected)?;
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut job = load_job(ctx, &job_id).await?;
    if job.status == STATUS_PENDING_MODERATION || job.status == STATUS_READY {
        let state = job.state();
        return repo.commit(job)?.succeeded(state);
    }
    if job.status != STATUS_VERIFYING {
        return Err(rejected("job is not verifying artifacts"));
    }
    match normalize_artifacts(&job.output_artifact_refs) {
        Ok(artifacts) => {
            let kind = job.pipeline_kind().map_err(rejected)?;
            let next = if kind.requires_moderation() {
                STATUS_PENDING_MODERATION
            } else {
                STATUS_READY
            };
            job.verified(next.to_string(), artifacts)
                .map_err(rejected)?;
        }
        Err(reason) => {
            let attempt = job.attempt;
            job.failed(JobError {
                attempt,
                message: clip_reason(&reason),
                at_ms: now,
                transient: false,
            })
            .map_err(rejected)?;
            let state = job.state();
            return repo.publish_events().commit(job)?.succeeded(state);
        }
    }
    let state = job.state();
    repo.publish_events().commit(job)?.succeeded(state)
}

async fn handle_attach_review(
    ctx: &CausalCommandContext<'_, GenerationJob>,
    input: AttachReviewInput,
) -> Result<PreparedCommand<Succeeded<GenerationJobState>>, HandlerError> {
    let job_id = require_id("job_id", &input.job_id).map_err(rejected)?;
    let review_id = require_id("review_id", &input.review_id).map_err(rejected)?;
    let repo = ctx.repo();
    let mut job = load_job(ctx, &job_id).await?;
    if job.moderation_review_id == review_id && job.status == STATUS_PENDING_MODERATION {
        let state = job.state();
        return repo.commit(job)?.succeeded(state);
    }
    if job.status != STATUS_PENDING_MODERATION {
        return Err(rejected("job is not pending moderation"));
    }
    if review_id != job.job_id {
        return Err(rejected("review id must match the job id"));
    }
    job.review_attached(review_id).map_err(rejected)?;
    let state = job.state();
    repo.publish_events().commit(job)?.succeeded(state)
}

async fn handle_record_moderation(
    ctx: &CausalCommandContext<'_, GenerationJob>,
    input: RecordModerationInput,
) -> Result<PreparedCommand<Succeeded<GenerationJobState>>, HandlerError> {
    let job_id = require_id("job_id", &input.job_id).map_err(rejected)?;
    let review_id = require_id("review_id", &input.review_id).map_err(rejected)?;
    let revision = require_id("artifact_revision", &input.artifact_revision).map_err(rejected)?;
    let decision = input.decision.trim().to_ascii_lowercase();
    let reason = clip_reason(&input.reason);
    if reason.is_empty() {
        return Err(rejected("reason must not be empty"));
    }
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut job = load_job(ctx, &job_id).await?;
    if job.status != STATUS_PENDING_MODERATION {
        return Err(rejected("job is not pending moderation"));
    }
    require_job_review(&job, &review_id, &revision)?;
    match decision.as_str() {
        "approved" => {
            if job.moderation_status == "approved" {
                let state = job.state();
                return repo.commit(job)?.succeeded(state);
            }
            job.moderation_recorded("approved".into())
                .map_err(rejected)?;
        }
        "rejected" => {
            let attempt = job.attempt;
            job.failed(JobError {
                attempt,
                message: reason,
                at_ms: now,
                transient: false,
            })
            .map_err(rejected)?;
        }
        _ => return Err(rejected("decision must be approved or rejected")),
    }
    let state = job.state();
    repo.publish_events().commit(job)?.succeeded(state)
}

async fn handle_mark_ready(
    ctx: &CausalCommandContext<'_, GenerationJob>,
    input: MarkReadyInput,
) -> Result<PreparedCommand<Succeeded<GenerationJobState>>, HandlerError> {
    let job_id = require_id("job_id", &input.job_id).map_err(rejected)?;
    let review_id = require_id("review_id", &input.review_id).map_err(rejected)?;
    let revision = require_id("artifact_revision", &input.artifact_revision).map_err(rejected)?;
    let repo = ctx.repo();
    let mut job = load_job(ctx, &job_id).await?;
    if job.status == STATUS_READY {
        let state = job.state();
        return repo.commit(job)?.succeeded(state);
    }
    if job.status != STATUS_PENDING_MODERATION {
        return Err(rejected("job is not pending moderation"));
    }
    require_job_review(&job, &review_id, &revision)?;
    if job.moderation_status != "approved" {
        return Err(rejected("moderation review is not approved"));
    }
    job.marked_ready().map_err(rejected)?;
    let state = job.state();
    repo.publish_events().commit(job)?.succeeded(state)
}

async fn handle_retry(
    ctx: &CausalCommandContext<'_, GenerationJob>,
    input: WorkerFailureInput,
) -> Result<PreparedCommand<Succeeded<GenerationJobState>>, HandlerError> {
    let job_id = require_id("job_id", &input.job_id).map_err(rejected)?;
    let reason = clip_reason(&input.reason);
    if reason.is_empty() {
        return Err(rejected("reason must not be empty"));
    }
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut job = load_job(ctx, &job_id).await?;
    require_current_run(&job, input.attempt, &input.external_run_id)?;
    if job.is_terminal() {
        return Err(rejected("job is already terminal"));
    }
    if job.status != STATUS_REQUESTED
        && job.status != STATUS_DISPATCHED
        && job.status != STATUS_GENERATING
    {
        return Err(rejected("job cannot retry from this status"));
    }
    let error = JobError {
        attempt: job.attempt,
        message: reason.clone(),
        at_ms: now,
        transient: true,
    };
    if job.attempt >= job.max_attempts {
        job.failed(JobError {
            transient: false,
            message: format!("retry exhausted: {reason}"),
            ..error
        })
        .map_err(rejected)?;
    } else {
        let next_attempt = job.attempt + 1;
        let backoff_ms = backoff_for(job.attempt, input.backoff_ms);
        job.retry_scheduled(
            next_attempt,
            backoff_ms,
            now.saturating_add(backoff_ms),
            error,
        )
        .map_err(rejected)?;
    }
    let reply = settled_reply(&job)?;
    commit_job(repo, job, reply).await
}

async fn handle_fail(
    ctx: &CausalCommandContext<'_, GenerationJob>,
    input: WorkerFailureInput,
) -> Result<PreparedCommand<Succeeded<GenerationJobState>>, HandlerError> {
    let job_id = require_id("job_id", &input.job_id).map_err(rejected)?;
    let reason = clip_reason(&input.reason);
    if reason.is_empty() {
        return Err(rejected("reason must not be empty"));
    }
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut job = load_job(ctx, &job_id).await?;
    require_current_run(&job, input.attempt, &input.external_run_id)?;
    if job.status == STATUS_FAILED {
        let state = job.state();
        return repo.commit(job)?.succeeded(state);
    }
    if job.is_terminal() {
        return Err(rejected("job is already terminal"));
    }
    let attempt = job.attempt;
    job.failed(JobError {
        attempt,
        message: reason,
        at_ms: now,
        transient: false,
    })
    .map_err(rejected)?;
    let reply = settled_reply(&job)?;
    commit_job(repo, job, reply).await
}

async fn handle_cancel(
    ctx: &CausalCommandContext<'_, GenerationJob>,
    input: JobReasonInput,
) -> Result<PreparedCommand<Succeeded<GenerationJobState>>, HandlerError> {
    let job_id = require_id("job_id", &input.job_id).map_err(rejected)?;
    let reason = clip_reason(&input.reason);
    if reason.is_empty() {
        return Err(rejected("reason must not be empty"));
    }
    let actor = ctx.user_id()?.to_string();
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut job = load_job(ctx, &job_id).await?;
    if job.status == STATUS_CANCELLED {
        let state = job.state();
        return repo.commit(job)?.succeeded(state);
    }
    if job.is_terminal() {
        return Err(rejected("job is already terminal"));
    }
    let is_owner = job.requested_by == actor;
    let privileged =
        ctx.session().has_role(GENERATION_WORKER_ROLE) || ctx.session().has_role(ADMIN_ROLE);
    if !is_owner && !privileged {
        return Err(rejected("only the requester may cancel this job"));
    }
    let attempt = job.attempt;
    job.cancelled(JobError {
        attempt,
        message: reason,
        at_ms: now,
        transient: false,
    })
    .map_err(rejected)?;
    let reply = settled_reply(&job)?;
    commit_job(repo, job, reply).await
}

async fn handle_saga_generate(
    ctx: &CausalCommandContext<'_, GenerationJob>,
    input: RecordDispatchInput,
) -> Result<PreparedCommand<Succeeded<GenerationJobState>>, HandlerError> {
    let job_id = require_id("job_id", &input.job_id).map_err(rejected)?;
    let run_id = require_id("external_run_id", &input.external_run_id).map_err(rejected)?;
    let pending = PendingSagaReply::from_context(ctx)?
        .ok_or_else(|| rejected("saga generate requires a saga command"))?;
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut job = load_job(ctx, &job_id).await?;
    if job.status == STATUS_REQUESTED {
        job.apply_dispatch(run_id, now).map_err(rejected)?;
    }
    if job.generation_settled() {
        let reply = pending.succeeded()?;
        return commit_job(repo, job, Some(reply)).await;
    }
    if job.status == STATUS_FAILED || job.status == STATUS_CANCELLED {
        let reply = pending.failed("generation did not complete")?;
        return commit_job(repo, job, Some(reply)).await;
    }
    if job.pending_saga().is_none() {
        job.saga_armed(pending).map_err(rejected)?;
    }
    let state = job.state();
    repo.publish_events().commit(job)?.succeeded(state)
}

async fn handle_saga_verify(
    ctx: &CausalCommandContext<'_, GenerationJob>,
    input: JobIdInput,
) -> Result<PreparedCommand<Succeeded<GenerationJobState>>, HandlerError> {
    let job_id = require_id("job_id", &input.job_id).map_err(rejected)?;
    let pending = PendingSagaReply::from_context(ctx)?
        .ok_or_else(|| rejected("saga verify requires a saga command"))?;
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut job = load_job(ctx, &job_id).await?;
    if job.status == STATUS_PENDING_MODERATION || job.status == STATUS_READY {
        let reply = pending.succeeded()?;
        return commit_job(repo, job, Some(reply)).await;
    }
    if job.status != STATUS_VERIFYING {
        let reply = pending.failed("job is not verifying artifacts")?;
        let state = job.state();
        return repo
            .publish_events()
            .outbox(reply)
            .commit(job)?
            .succeeded(state);
    }
    match normalize_artifacts(&job.output_artifact_refs) {
        Ok(artifacts) => {
            let kind = job.pipeline_kind().map_err(rejected)?;
            let next = if kind.requires_moderation() {
                STATUS_PENDING_MODERATION
            } else {
                STATUS_READY
            };
            job.verified(next.to_string(), artifacts)
                .map_err(rejected)?;
            let reply = pending.succeeded()?;
            commit_job(repo, job, Some(reply)).await
        }
        Err(reason) => {
            let attempt = job.attempt;
            job.failed(JobError {
                attempt,
                message: clip_reason(&reason),
                at_ms: now,
                transient: false,
            })
            .map_err(rejected)?;
            let reply = pending.failed(&reason)?;
            commit_job(repo, job, Some(reply)).await
        }
    }
}

async fn handle_saga_ready(
    ctx: &CausalCommandContext<'_, GenerationJob>,
    input: AttachReviewInput,
) -> Result<PreparedCommand<Succeeded<GenerationJobState>>, HandlerError> {
    let job_id = require_id("job_id", &input.job_id).map_err(rejected)?;
    let review_id = require_id("review_id", &input.review_id).map_err(rejected)?;
    let pending = PendingSagaReply::from_context(ctx)?
        .ok_or_else(|| rejected("saga ready requires a saga command"))?;
    let repo = ctx.repo();
    let mut job = load_job(ctx, &job_id).await?;
    if job.status == STATUS_READY {
        let reply = pending.succeeded()?;
        return commit_job(repo, job, Some(reply)).await;
    }
    if job.status != STATUS_PENDING_MODERATION {
        let reply = pending.failed("job is not pending moderation")?;
        return commit_job(repo, job, Some(reply)).await;
    }
    if review_id != job.job_id {
        let reply = pending.failed("review id must match the job id")?;
        return commit_job(repo, job, Some(reply)).await;
    }
    if job.moderation_review_id != review_id {
        job.review_attached(review_id.clone()).map_err(rejected)?;
    }
    let revision = job.artifact_revision.clone();
    require_job_review(&job, &review_id, &revision)?;
    if job.moderation_status != "approved" {
        job.moderation_recorded("approved".into())
            .map_err(rejected)?;
    }
    job.marked_ready().map_err(rejected)?;
    let reply = pending.succeeded()?;
    commit_job(repo, job, Some(reply)).await
}

async fn handle_saga_cancel(
    ctx: &CausalCommandContext<'_, GenerationJob>,
    input: JobReasonInput,
) -> Result<PreparedCommand<Succeeded<GenerationJobState>>, HandlerError> {
    let job_id = require_id("job_id", &input.job_id).map_err(rejected)?;
    let reason = clip_reason(&input.reason);
    if reason.is_empty() {
        return Err(rejected("reason must not be empty"));
    }
    let pending = PendingSagaReply::from_context(ctx)?
        .ok_or_else(|| rejected("saga cancel requires a saga command"))?;
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut job = load_job(ctx, &job_id).await?;
    if !job.is_terminal() {
        let attempt = job.attempt;
        job.cancelled(JobError {
            attempt,
            message: reason,
            at_ms: now,
            transient: false,
        })
        .map_err(rejected)?;
    }
    let reply = pending.succeeded()?;
    commit_job(repo, job, Some(reply)).await
}

macro_rules! job_command {
    ($name:ident, $command:expr, $input:ty, $roles:expr, $guard:expr, $handler:expr) => {
        struct $name;
        impl<D> PortableCommand<D> for $name
        where
            D: CausalRouteDependencies<Aggregate = GenerationJob> + Send + Sync + 'static,
        {
            fn install(self, routes: Routes<D>) -> Routes<D> {
                routes
                    .typed_command(typed_command::<$input, Succeeded<GenerationJobState>>(
                        $command,
                    ))
                    .shard_by(|input: &$input| input.job_id.clone())
                    .roles($roles)
                    .requires(Capability::Clock)
                    .guarded($guard, $handler)
            }
        }
    };
}

job_command!(
    Submit,
    SUBMIT,
    SubmitJobInput,
    [PLAYER_ROLE, GENERATION_WORKER_ROLE, ADMIN_ROLE],
    is_player,
    handle_submit
);
job_command!(
    RecordDispatch,
    RECORD_DISPATCH,
    RecordDispatchInput,
    [GENERATION_WORKER_ROLE, ADMIN_ROLE],
    is_worker,
    handle_dispatch
);
job_command!(
    Heartbeat,
    HEARTBEAT,
    WorkerRunInput,
    [GENERATION_WORKER_ROLE, ADMIN_ROLE],
    is_worker,
    handle_heartbeat
);
job_command!(
    Complete,
    COMPLETE,
    CompleteJobInput,
    [GENERATION_WORKER_ROLE, ADMIN_ROLE],
    is_worker,
    handle_complete
);
job_command!(
    Verify,
    VERIFY,
    JobIdInput,
    [GENERATION_WORKER_ROLE, ADMIN_ROLE],
    is_worker,
    handle_verify
);
job_command!(
    AttachReview,
    ATTACH_REVIEW,
    AttachReviewInput,
    [GENERATION_WORKER_ROLE, ADMIN_ROLE],
    is_worker,
    handle_attach_review
);
job_command!(
    RecordModeration,
    RECORD_MODERATION,
    RecordModerationInput,
    [MODERATOR_ROLE, ADMIN_ROLE],
    is_moderator,
    handle_record_moderation
);
job_command!(
    MarkReady,
    MARK_READY,
    MarkReadyInput,
    [MODERATOR_ROLE, CONTENT_ADMIN_ROLE, ADMIN_ROLE],
    is_ready_actor,
    handle_mark_ready
);
job_command!(
    Retry,
    RETRY,
    WorkerFailureInput,
    [GENERATION_WORKER_ROLE, ADMIN_ROLE],
    is_worker,
    handle_retry
);
job_command!(
    Fail,
    FAIL,
    WorkerFailureInput,
    [GENERATION_WORKER_ROLE, ADMIN_ROLE],
    is_worker,
    handle_fail
);
job_command!(
    Cancel,
    CANCEL,
    JobReasonInput,
    [PLAYER_ROLE, GENERATION_WORKER_ROLE, ADMIN_ROLE],
    is_player,
    handle_cancel
);
job_command!(
    SagaGenerate,
    SAGA_GENERATE,
    RecordDispatchInput,
    [distributed::microsvc::TRANSPORT_ROLE],
    is_transport,
    handle_saga_generate
);
job_command!(
    SagaVerify,
    SAGA_VERIFY,
    JobIdInput,
    [distributed::microsvc::TRANSPORT_ROLE],
    is_transport,
    handle_saga_verify
);
job_command!(
    SagaReady,
    SAGA_READY,
    AttachReviewInput,
    [distributed::microsvc::TRANSPORT_ROLE],
    is_transport,
    handle_saga_ready
);
job_command!(
    SagaCancel,
    SAGA_CANCEL,
    JobReasonInput,
    [distributed::microsvc::TRANSPORT_ROLE],
    is_transport,
    handle_saga_cancel
);

/// Install every generation-job command on service routes.
pub fn install_generation_job<D>(routes: Routes<D>) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = GenerationJob> + Send + Sync + 'static,
{
    routes
        .mount(Submit)
        .mount(RecordDispatch)
        .mount(Heartbeat)
        .mount(Complete)
        .mount(Verify)
        .mount(AttachReview)
        .mount(RecordModeration)
        .mount(MarkReady)
        .mount(Retry)
        .mount(Fail)
        .mount(Cancel)
        .mount(SagaGenerate)
        .mount(SagaVerify)
        .mount(SagaReady)
        .mount(SagaCancel)
}

/// Mount every generation-job command.
pub fn mount_generation_job(cell: AggregateCell<GenerationJob>) -> AggregateCell<GenerationJob> {
    cell.mount(Submit)
        .mount(RecordDispatch)
        .mount(Heartbeat)
        .mount(Complete)
        .mount(Verify)
        .mount(AttachReview)
        .mount(RecordModeration)
        .mount(MarkReady)
        .mount(Retry)
        .mount(Fail)
        .mount(Cancel)
        .mount(SagaGenerate)
        .mount(SagaVerify)
        .mount(SagaReady)
        .mount(SagaCancel)
}

/// Exponential backoff for `attempt` (1-based), capped at [`MAX_BACKOFF_MS`].
pub fn retry_backoff_ms(attempt: u32) -> u64 {
    backoff_for(attempt, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_artifact(license: &str) -> ArtifactRef {
        ArtifactRef {
            name: "mesh".into(),
            sha256: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
            license: license.into(),
            uri: "cas://mesh".into(),
        }
    }

    #[test]
    fn backoff_doubles_until_the_cap() {
        assert_eq!(retry_backoff_ms(1), 1_000);
        assert_eq!(retry_backoff_ms(2), 2_000);
        assert_eq!(retry_backoff_ms(3), 4_000);
        assert_eq!(retry_backoff_ms(10), MAX_BACKOFF_MS);
    }

    #[test]
    fn commercial_artifacts_normalize_and_copyleft_fails() {
        let ok = normalize_artifacts(&[sample_artifact("MIT")]).unwrap();
        assert_eq!(ok[0].license, "MIT");
        let err = normalize_artifacts(&[sample_artifact("GPL-3.0")]).unwrap_err();
        assert!(err.contains("not commercial-safe"), "{err}");
    }
}
