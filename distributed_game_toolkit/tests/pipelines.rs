//! Generation-job lifecycle, license checks, retries, cancellation, and
//! pipeline saga coordination with ContentReview / ContentRelease.

#[path = "support/mod.rs"]
mod support;

use std::time::{Duration, SystemTime};

use distributed::microsvc::{Session, TRANSPORT_MESSAGE_ID_CLAIM, TRANSPORT_ROLE};
use distributed::outbox::OutboxMessage;
use distributed::saga::{
    Saga, SagaAction, SagaDefinition, SagaReply, SagaStatus, SagaTimeout, SAGA_TIMEOUT_SCHEDULE,
};
use distributed::schedule::ScheduleWrite;
use distributed_game_toolkit::content_release::{mount_content_release, PROMOTE};
use distributed_game_toolkit::content_review::{
    mount_content_review, APPROVE, STATUS_APPROVED, STATUS_PENDING, SUBMIT as REVIEW_SUBMIT,
};
use distributed_game_toolkit::pipelines::worker::{DispatchRequest, GenerationWorkerClient};
use distributed_game_toolkit::pipelines::{
    mount_generation_job, ArtifactRef, AssetGenerationSaga, GenerationSagaData,
    InMemoryGenerationWorker, PipelineKind, VoiceGenerationSaga, WorldCompileSaga, ATTACH_REVIEW,
    CANCEL, COMPLETE, DEFAULT_MAX_ATTEMPTS, HEARTBEAT, MARK_READY, RECORD_DISPATCH,
    RECORD_MODERATION, RETRY, SAGA_CANCEL, SAGA_GENERATE, SAGA_READY, SAGA_VERIFY,
    STATUS_CANCELLED, STATUS_DISPATCHED, STATUS_FAILED, STATUS_GENERATING,
    STATUS_PENDING_MODERATION, STATUS_READY, STATUS_REQUESTED, STATUS_VERIFYING, SUBMIT, VERIFY,
};
use distributed_game_toolkit::GENERATION_WORKER_ROLE;
use serde_json::json;
use support::{cell, clock, dispatch, rejected_with, session};

const HASH: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn artifact(license: &str) -> serde_json::Value {
    json!({
        "name": "mesh",
        "sha256": HASH,
        "license": license,
        "uri": "cas://mesh"
    })
}

fn worker() -> distributed::microsvc::Session {
    session("worker", GENERATION_WORKER_ROLE)
}

fn moderator() -> distributed::microsvc::Session {
    session("mod", "moderator")
}

fn run_id(job_id: &str) -> String {
    format!("run-{job_id}")
}

fn worker_run(job_id: &str, attempt: u32, run: &str) -> serde_json::Value {
    json!({
        "job_id": job_id,
        "attempt": attempt,
        "external_run_id": run
    })
}

async fn submit_job(
    cell: &distributed::microsvc::cell_host::AggregateCell<distributed_game_toolkit::GenerationJob>,
    job_id: &str,
    kind: &str,
) {
    dispatch(
        cell,
        SUBMIT,
        json!({
            "job_id": job_id,
            "pipeline_kind": kind,
            "input_spec": "photo://hero",
            "max_attempts": DEFAULT_MAX_ATTEMPTS
        }),
        session("p1", "player"),
    )
    .await
    .unwrap();
}

async fn drive_to_verifying(
    cell: &distributed::microsvc::cell_host::AggregateCell<distributed_game_toolkit::GenerationJob>,
    job_id: &str,
    license: &str,
) {
    let run = run_id(job_id);
    dispatch(
        cell,
        RECORD_DISPATCH,
        json!({ "job_id": job_id, "external_run_id": run }),
        worker(),
    )
    .await
    .unwrap();
    dispatch(cell, HEARTBEAT, worker_run(job_id, 1, &run), worker())
        .await
        .unwrap();
    dispatch(
        cell,
        COMPLETE,
        json!({
            "job_id": job_id,
            "attempt": 1,
            "external_run_id": run,
            "artifacts": [artifact(license)]
        }),
        worker(),
    )
    .await
    .unwrap();
}

async fn approve_and_ready(
    jobs: &distributed::microsvc::cell_host::AggregateCell<distributed_game_toolkit::GenerationJob>,
    job_id: &str,
) {
    dispatch(
        jobs,
        RECORD_MODERATION,
        json!({
            "job_id": job_id,
            "review_id": job_id,
            "artifact_revision": HASH,
            "decision": "approved",
            "reason": "looks commercial-safe"
        }),
        moderator(),
    )
    .await
    .unwrap();
    dispatch(
        jobs,
        MARK_READY,
        json!({
            "job_id": job_id,
            "review_id": job_id,
            "artifact_revision": HASH
        }),
        moderator(),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn every_pipeline_kind_records_its_worker_on_submit() {
    let clock = clock();
    let cases = [
        ("job-avatar", "avatar_3d", "photo-to-3d-modal"),
        ("job-biome", "biome_kit_3d", "photo-to-3d-modal"),
        ("job-voice", "voice_and_foley", "voice-forge-modal"),
        ("job-world", "world_chunk_compile", "world-compiler"),
    ];
    for (job_id, kind, worker_name) in cases {
        let cell = mount_generation_job(cell("GenerationJob", job_id, &clock));
        submit_job(&cell, job_id, kind).await;
        let state = cell.load().await.unwrap().unwrap().state();
        assert_eq!(state.pipeline_kind, kind, "{job_id}");
        assert_eq!(state.worker, worker_name, "{job_id}");
        assert_eq!(state.status, STATUS_REQUESTED, "{job_id}");
        assert_eq!(state.requested_by, "p1", "{job_id}");
    }
}

#[tokio::test]
async fn avatar_job_walks_the_happy_path_into_moderation_then_ready() {
    let clock = clock();
    let jobs = mount_generation_job(cell("GenerationJob", "job-a", &clock));
    submit_job(&jobs, "job-a", "avatar_3d").await;
    drive_to_verifying(&jobs, "job-a", "MIT").await;
    assert_eq!(
        jobs.load().await.unwrap().unwrap().state().status,
        STATUS_VERIFYING
    );

    dispatch(&jobs, VERIFY, json!({ "job_id": "job-a" }), worker())
        .await
        .unwrap();
    assert_eq!(
        jobs.load().await.unwrap().unwrap().state().status,
        STATUS_PENDING_MODERATION
    );

    dispatch(
        &jobs,
        ATTACH_REVIEW,
        json!({ "job_id": "job-a", "review_id": "job-a" }),
        worker(),
    )
    .await
    .unwrap();
    let worker_ready = dispatch(
        &jobs,
        MARK_READY,
        json!({
            "job_id": "job-a",
            "review_id": "job-a",
            "artifact_revision": HASH
        }),
        worker(),
    )
    .await;
    assert!(worker_ready.is_err(), "{worker_ready:?}");
    let pending_ready = dispatch(
        &jobs,
        MARK_READY,
        json!({
            "job_id": "job-a",
            "review_id": "job-a",
            "artifact_revision": HASH
        }),
        moderator(),
    )
    .await;
    assert!(rejected_with(
        pending_ready.as_ref().unwrap_err(),
        "not approved"
    ));
    approve_and_ready(&jobs, "job-a").await;
    let state = jobs.load().await.unwrap().unwrap().state();
    assert_eq!(state.status, STATUS_READY);
    assert_eq!(state.moderation_review_id, "job-a");
    assert!(state.artifacts_json.contains(HASH));
}

#[tokio::test]
async fn world_compile_skips_moderation_after_verify() {
    let clock = clock();
    let jobs = mount_generation_job(cell("GenerationJob", "job-w", &clock));
    submit_job(&jobs, "job-w", "world_chunk_compile").await;
    drive_to_verifying(&jobs, "job-w", "Apache-2.0").await;
    dispatch(&jobs, VERIFY, json!({ "job_id": "job-w" }), worker())
        .await
        .unwrap();
    assert_eq!(
        jobs.load().await.unwrap().unwrap().state().status,
        STATUS_READY
    );
}

#[tokio::test]
async fn commercial_license_validation_rejects_copyleft_artifacts() {
    let clock = clock();
    let jobs = mount_generation_job(cell("GenerationJob", "job-gpl", &clock));
    submit_job(&jobs, "job-gpl", "biome_kit_3d").await;
    drive_to_verifying(&jobs, "job-gpl", "GPL-3.0").await;
    dispatch(&jobs, VERIFY, json!({ "job_id": "job-gpl" }), worker())
        .await
        .unwrap();
    let state = jobs.load().await.unwrap().unwrap().state();
    assert_eq!(state.status, STATUS_FAILED);
    assert!(
        state.error_history_json.contains("not commercial-safe"),
        "{}",
        state.error_history_json
    );
    assert!(state.error_history_json.contains("GPL-3.0"));
}

#[tokio::test]
async fn retry_exhaustion_fails_the_job() {
    let clock = clock();
    let jobs = mount_generation_job(cell("GenerationJob", "job-retry", &clock));
    submit_job(&jobs, "job-retry", "voice_and_foley").await;
    dispatch(
        &jobs,
        RECORD_DISPATCH,
        json!({ "job_id": "job-retry", "external_run_id": "run-1" }),
        worker(),
    )
    .await
    .unwrap();

    dispatch(
        &jobs,
        RETRY,
        json!({
            "job_id": "job-retry",
            "attempt": 1,
            "external_run_id": "run-1",
            "reason": "worker timeout",
            "backoff_ms": 0
        }),
        worker(),
    )
    .await
    .unwrap();
    let after_first = jobs.load().await.unwrap().unwrap().state();
    assert_eq!(after_first.status, STATUS_REQUESTED);
    assert_eq!(after_first.attempt, 2);
    assert_eq!(after_first.backoff_ms, 1_000);

    let early = dispatch(
        &jobs,
        RECORD_DISPATCH,
        json!({ "job_id": "job-retry", "external_run_id": "run-2" }),
        worker(),
    )
    .await;
    assert!(rejected_with(early.as_ref().unwrap_err(), "backoff"));
    clock.advance(std::time::Duration::from_millis(1_000));

    dispatch(
        &jobs,
        RECORD_DISPATCH,
        json!({ "job_id": "job-retry", "external_run_id": "run-2" }),
        worker(),
    )
    .await
    .unwrap();
    dispatch(
        &jobs,
        RETRY,
        json!({
            "job_id": "job-retry",
            "attempt": 2,
            "external_run_id": "run-2",
            "reason": "worker timeout",
            "backoff_ms": 0
        }),
        worker(),
    )
    .await
    .unwrap();
    assert_eq!(jobs.load().await.unwrap().unwrap().state().attempt, 3);
    clock.advance(std::time::Duration::from_millis(2_000));

    dispatch(
        &jobs,
        RECORD_DISPATCH,
        json!({ "job_id": "job-retry", "external_run_id": "run-3" }),
        worker(),
    )
    .await
    .unwrap();
    dispatch(
        &jobs,
        RETRY,
        json!({
            "job_id": "job-retry",
            "attempt": 3,
            "external_run_id": "run-3",
            "reason": "worker timeout",
            "backoff_ms": 0
        }),
        worker(),
    )
    .await
    .unwrap();
    let exhausted = jobs.load().await.unwrap().unwrap().state();
    assert_eq!(exhausted.status, STATUS_FAILED);
    assert!(exhausted.error_history_json.contains("retry exhausted"));
}

#[tokio::test]
async fn requester_can_cancel_a_generating_job() {
    let clock = clock();
    let jobs = mount_generation_job(cell("GenerationJob", "job-c", &clock));
    submit_job(&jobs, "job-c", "avatar_3d").await;
    dispatch(
        &jobs,
        RECORD_DISPATCH,
        json!({ "job_id": "job-c", "external_run_id": "run-c" }),
        worker(),
    )
    .await
    .unwrap();
    dispatch(&jobs, HEARTBEAT, worker_run("job-c", 1, "run-c"), worker())
        .await
        .unwrap();
    assert_eq!(
        jobs.load().await.unwrap().unwrap().state().status,
        STATUS_GENERATING
    );

    let stolen = dispatch(
        &jobs,
        CANCEL,
        json!({ "job_id": "job-c", "reason": "nope", "backoff_ms": 0 }),
        session("p2", "player"),
    )
    .await;
    assert!(rejected_with(
        stolen.as_ref().unwrap_err(),
        "only the requester"
    ));

    dispatch(
        &jobs,
        CANCEL,
        json!({ "job_id": "job-c", "reason": "player cancelled", "backoff_ms": 0 }),
        session("p1", "player"),
    )
    .await
    .unwrap();
    assert_eq!(
        jobs.load().await.unwrap().unwrap().state().status,
        STATUS_CANCELLED
    );
}

fn saga_now() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_millis(support::T0)
}

fn saga_session(command: &OutboxMessage) -> Session {
    let mut session = session("saga", TRANSPORT_ROLE);
    session.set(TRANSPORT_MESSAGE_ID_CLAIM, command.id());
    for (key, value) in &command.metadata {
        session.set(key, value);
    }
    session
}

fn reply_for(
    cell_outbox: Vec<OutboxMessage>,
    command: &OutboxMessage,
) -> distributed::saga::SagaMessage {
    let reply = cell_outbox
        .into_iter()
        .find(|message| {
            message.event_type == "saga-reply"
                && message
                    .metadata
                    .get("saga-command-id")
                    .is_some_and(|id| id == command.id())
        })
        .unwrap_or_else(|| panic!("participant stages a saga reply for {}", command.id()));
    distributed::saga::SagaMessage::from_outbox(&reply).unwrap()
}

async fn dispatch_saga<A: distributed::Aggregate + Send + Sync + 'static>(
    cell: &distributed::microsvc::cell_host::AggregateCell<A>,
    command: &OutboxMessage,
) {
    dispatch(
        cell,
        &command.event_type,
        serde_json::from_slice(&command.payload).unwrap(),
        saga_session(command),
    )
    .await
    .unwrap();
}

fn succeeded(command: &distributed::outbox::OutboxMessage) -> distributed::saga::SagaMessage {
    let reply = SagaReply::from_outbox(command)
        .unwrap()
        .succeeded(b"{}".to_vec())
        .unwrap();
    distributed::saga::SagaMessage::from_outbox(&reply).unwrap()
}

fn failed(
    command: &distributed::outbox::OutboxMessage,
    reason: &str,
) -> distributed::saga::SagaMessage {
    let reply = SagaReply::from_outbox(command)
        .unwrap()
        .failed(reason)
        .unwrap();
    distributed::saga::SagaMessage::from_outbox(&reply).unwrap()
}

fn single_command(
    action_messages: &[distributed::outbox::OutboxMessage],
) -> &distributed::outbox::OutboxMessage {
    action_messages
        .iter()
        .find(|message| message.event_type != "saga-reply")
        .expect("saga dispatched a command")
}

#[tokio::test]
async fn asset_generation_saga_opens_review_and_stages_release() {
    let clock = clock();
    let jobs = mount_generation_job(cell("GenerationJob", "job-saga", &clock));
    let reviews = mount_content_review(cell("ContentReview", "job-saga", &clock));
    let releases = mount_content_release(cell("ContentRelease", "staging", &clock));
    submit_job(&jobs, "job-saga", "avatar_3d").await;

    let worker_client = InMemoryGenerationWorker::new();
    let receipt = worker_client
        .dispatch(DispatchRequest::new(
            "job-saga",
            PipelineKind::Avatar3D,
            "photo://hero",
            1,
        ))
        .await
        .unwrap();

    let mut saga = Saga::<AssetGenerationSaga>::new();
    let mut data = GenerationSagaData::new("job-saga", PipelineKind::Avatar3D, "p1");
    data.external_run_id = receipt.external_run_id.clone();
    let started = saga.start("saga-avatar", data, saga_now()).unwrap();
    let dispatch_cmd = single_command(&started.messages).clone();
    assert_eq!(dispatch_cmd.event_type, SAGA_GENERATE);

    dispatch_saga(&jobs, &dispatch_cmd).await;
    drive_after_dispatch(&jobs, "job-saga").await;
    let verify = saga
        .handle(
            &reply_for(jobs.durable_outbox().unwrap(), &dispatch_cmd),
            saga_now(),
        )
        .unwrap();
    let verify_cmd = single_command(&verify.messages).clone();
    assert_eq!(verify_cmd.event_type, SAGA_VERIFY);
    dispatch_saga(&jobs, &verify_cmd).await;
    assert_eq!(
        jobs.load().await.unwrap().unwrap().state().status,
        STATUS_PENDING_MODERATION
    );

    let moderate = saga
        .handle(
            &reply_for(jobs.durable_outbox().unwrap(), &verify_cmd),
            saga_now(),
        )
        .unwrap();
    let moderate_cmd = single_command(&moderate.messages).clone();
    assert_eq!(
        moderate_cmd.event_type,
        distributed_game_toolkit::content_review::SAGA_SUBMIT
    );
    dispatch_saga(&reviews, &moderate_cmd).await;
    assert_eq!(
        reviews.load().await.unwrap().unwrap().state().status,
        STATUS_PENDING
    );
    assert_eq!(
        jobs.load().await.unwrap().unwrap().state().status,
        STATUS_PENDING_MODERATION
    );

    dispatch(
        &reviews,
        APPROVE,
        json!({ "review_id": "job-saga", "reason": "looks commercial-safe" }),
        session("mod", "moderator"),
    )
    .await
    .unwrap();
    let ready = saga
        .handle(
            &reply_for(reviews.durable_outbox().unwrap(), &moderate_cmd),
            saga_now(),
        )
        .unwrap();
    let ready_cmd = single_command(&ready.messages).clone();
    assert_eq!(ready_cmd.event_type, SAGA_READY);
    dispatch_saga(&jobs, &ready_cmd).await;
    assert_eq!(
        jobs.load().await.unwrap().unwrap().state().status,
        STATUS_READY
    );

    let stage = saga
        .handle(
            &reply_for(jobs.durable_outbox().unwrap(), &ready_cmd),
            saga_now(),
        )
        .unwrap();
    let stage_cmd = single_command(&stage.messages).clone();
    assert_eq!(
        stage_cmd.event_type,
        distributed_game_toolkit::content_release::SAGA_PROMOTE
    );
    dispatch_saga(&releases, &stage_cmd).await;
    saga.handle(
        &reply_for(releases.durable_outbox().unwrap(), &stage_cmd),
        saga_now(),
    )
    .unwrap();

    assert_eq!(saga.status(), SagaStatus::Completed);
    assert_eq!(
        jobs.load().await.unwrap().unwrap().state().status,
        STATUS_READY
    );
    assert_eq!(
        reviews.load().await.unwrap().unwrap().state().status,
        STATUS_APPROVED
    );
    assert_eq!(
        releases.load().await.unwrap().unwrap().state().version,
        "job-saga"
    );
}

async fn drive_after_dispatch(
    jobs: &distributed::microsvc::cell_host::AggregateCell<distributed_game_toolkit::GenerationJob>,
    job_id: &str,
) {
    let state = jobs.load().await.unwrap().unwrap().state();
    dispatch(
        jobs,
        HEARTBEAT,
        worker_run(job_id, state.attempt, &state.external_run_id),
        worker(),
    )
    .await
    .unwrap();
    dispatch(
        jobs,
        COMPLETE,
        json!({
            "job_id": job_id,
            "attempt": state.attempt,
            "external_run_id": state.external_run_id,
            "artifacts": [artifact("BSD-3-Clause")]
        }),
        worker(),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn voice_and_world_sagas_stage_release_on_the_happy_path() {
    let clock = clock();

    let voice_jobs = mount_generation_job(cell("GenerationJob", "job-voice", &clock));
    let voice_reviews = mount_content_review(cell("ContentReview", "job-voice", &clock));
    let voice_releases = mount_content_release(cell("ContentRelease", "staging", &clock));
    submit_job(&voice_jobs, "job-voice", "voice_and_foley").await;
    let mut voice = Saga::<VoiceGenerationSaga>::new();
    let started = voice
        .start(
            "saga-voice",
            GenerationSagaData::new("job-voice", PipelineKind::VoiceAndFoley, "p1"),
            saga_now(),
        )
        .unwrap();
    let dispatch_cmd = single_command(&started.messages).clone();
    dispatch(
        &voice_jobs,
        RECORD_DISPATCH,
        json!({ "job_id": "job-voice", "external_run_id": "run-job-voice" }),
        worker(),
    )
    .await
    .unwrap();
    drive_after_dispatch(&voice_jobs, "job-voice").await;
    let verify = voice.handle(&succeeded(&dispatch_cmd), saga_now()).unwrap();
    dispatch(
        &voice_jobs,
        VERIFY,
        json!({ "job_id": "job-voice" }),
        worker(),
    )
    .await
    .unwrap();
    let moderate = voice
        .handle(&succeeded(single_command(&verify.messages)), saga_now())
        .unwrap();
    dispatch(
        &voice_reviews,
        REVIEW_SUBMIT,
        json!({ "review_id": "job-voice", "content_id": "job-voice" }),
        session("p1", "player"),
    )
    .await
    .unwrap();
    dispatch(
        &voice_jobs,
        ATTACH_REVIEW,
        json!({ "job_id": "job-voice", "review_id": "job-voice" }),
        worker(),
    )
    .await
    .unwrap();
    dispatch(
        &voice_reviews,
        APPROVE,
        json!({ "review_id": "job-voice", "reason": "ok" }),
        session("mod", "moderator"),
    )
    .await
    .unwrap();
    approve_and_ready(&voice_jobs, "job-voice").await;
    let ready = voice
        .handle(&succeeded(single_command(&moderate.messages)), saga_now())
        .unwrap();
    assert_eq!(single_command(&ready.messages).event_type, SAGA_READY);
    dispatch_saga(&voice_jobs, single_command(&ready.messages)).await;
    let stage = voice
        .handle(
            &reply_for(
                voice_jobs.durable_outbox().unwrap(),
                single_command(&ready.messages),
            ),
            saga_now(),
        )
        .unwrap();
    dispatch(
        &voice_releases,
        PROMOTE,
        json!({ "channel": "staging", "version": "job-voice", "notes": "voice" }),
        session("rel", "content-admin"),
    )
    .await
    .unwrap();
    voice
        .handle(&succeeded(single_command(&stage.messages)), saga_now())
        .unwrap();
    assert_eq!(voice.status(), SagaStatus::Completed);

    let world_jobs = mount_generation_job(cell("GenerationJob", "job-world", &clock));
    let world_releases = mount_content_release(cell("ContentRelease", "staging", &clock));
    submit_job(&world_jobs, "job-world", "world_chunk_compile").await;
    let mut world = Saga::<WorldCompileSaga>::new();
    let started = world
        .start(
            "saga-world",
            GenerationSagaData::new("job-world", PipelineKind::WorldChunkCompile, "p1"),
            saga_now(),
        )
        .unwrap();
    dispatch(
        &world_jobs,
        RECORD_DISPATCH,
        json!({ "job_id": "job-world", "external_run_id": "run-job-world" }),
        worker(),
    )
    .await
    .unwrap();
    drive_after_dispatch(&world_jobs, "job-world").await;
    let verify = world
        .handle(&succeeded(single_command(&started.messages)), saga_now())
        .unwrap();
    dispatch(
        &world_jobs,
        VERIFY,
        json!({ "job_id": "job-world" }),
        worker(),
    )
    .await
    .unwrap();
    assert_eq!(
        world_jobs.load().await.unwrap().unwrap().state().status,
        STATUS_READY
    );
    let stage = world
        .handle(&succeeded(single_command(&verify.messages)), saga_now())
        .unwrap();
    assert_eq!(
        single_command(&stage.messages).event_type,
        distributed_game_toolkit::content_release::SAGA_PROMOTE
    );
    dispatch(
        &world_releases,
        PROMOTE,
        json!({ "channel": "staging", "version": "job-world", "notes": "chunk" }),
        session("rel", "content-admin"),
    )
    .await
    .unwrap();
    world
        .handle(&succeeded(single_command(&stage.messages)), saga_now())
        .unwrap();
    assert_eq!(world.status(), SagaStatus::Completed);
}

#[tokio::test]
async fn worker_timeout_compensates_by_cancelling_the_job() {
    let clock = clock();
    let jobs = mount_generation_job(cell("GenerationJob", "job-to", &clock));
    submit_job(&jobs, "job-to", "avatar_3d").await;
    let mut saga = Saga::<AssetGenerationSaga>::new();
    let started = saga
        .start(
            "saga-timeout",
            GenerationSagaData::new("job-to", PipelineKind::Avatar3D, "p1"),
            saga_now(),
        )
        .unwrap();
    dispatch(
        &jobs,
        RECORD_DISPATCH,
        json!({ "job_id": "job-to", "external_run_id": "run-job-to" }),
        worker(),
    )
    .await
    .unwrap();

    let Some(ScheduleWrite::Arm(schedule)) = &started.timer else {
        panic!("expected an armed timeout, got {:?}", started.timer);
    };
    assert_eq!(schedule.name(), SAGA_TIMEOUT_SCHEDULE);
    let timeout: SagaTimeout = serde_json::from_value(schedule.input().clone()).unwrap();
    let timed_out = saga.time_out(&timeout, saga_now()).unwrap();
    let compensation = single_command(&timed_out.messages);
    assert_eq!(compensation.event_type, SAGA_CANCEL);
    dispatch(
        &jobs,
        CANCEL,
        json!({ "job_id": "job-to", "reason": "generation dispatch compensated", "backoff_ms": 0 }),
        worker(),
    )
    .await
    .unwrap();
    saga.handle(&succeeded(compensation), saga_now()).unwrap();
    assert_eq!(saga.status(), SagaStatus::Compensated);
    assert_eq!(
        jobs.load().await.unwrap().unwrap().state().status,
        STATUS_CANCELLED
    );
}

#[tokio::test]
async fn license_rejection_on_verify_compensates_the_dispatched_job() {
    let clock = clock();
    let jobs = mount_generation_job(cell("GenerationJob", "job-lic", &clock));
    submit_job(&jobs, "job-lic", "avatar_3d").await;
    let mut saga = Saga::<AssetGenerationSaga>::new();
    let started = saga
        .start(
            "saga-license",
            GenerationSagaData::new("job-lic", PipelineKind::Avatar3D, "p1"),
            saga_now(),
        )
        .unwrap();
    dispatch(
        &jobs,
        RECORD_DISPATCH,
        json!({ "job_id": "job-lic", "external_run_id": "run-job-lic" }),
        worker(),
    )
    .await
    .unwrap();
    drive_after_dispatch(&jobs, "job-lic").await;
    let verify = saga
        .handle(&succeeded(single_command(&started.messages)), saga_now())
        .unwrap();
    let compensated = saga
        .handle(
            &failed(
                single_command(&verify.messages),
                "license is not commercial-safe",
            ),
            saga_now(),
        )
        .unwrap();
    let compensation = single_command(&compensated.messages);
    assert_eq!(compensation.event_type, SAGA_CANCEL);
    dispatch(
        &jobs,
        CANCEL,
        json!({
            "job_id": "job-lic",
            "reason": "license or hash verification compensated",
            "backoff_ms": 0
        }),
        worker(),
    )
    .await
    .unwrap();
    saga.handle(&succeeded(compensation), saga_now()).unwrap();
    assert_eq!(saga.status(), SagaStatus::Compensated);
}

#[tokio::test]
async fn late_completion_from_a_previous_attempt_is_rejected() {
    let clock = clock();
    let jobs = mount_generation_job(cell("GenerationJob", "job-late", &clock));
    submit_job(&jobs, "job-late", "avatar_3d").await;
    dispatch(
        &jobs,
        RECORD_DISPATCH,
        json!({ "job_id": "job-late", "external_run_id": "run-1" }),
        worker(),
    )
    .await
    .unwrap();
    dispatch(
        &jobs,
        RETRY,
        json!({
            "job_id": "job-late",
            "attempt": 1,
            "external_run_id": "run-1",
            "reason": "worker timeout",
            "backoff_ms": 0
        }),
        worker(),
    )
    .await
    .unwrap();
    clock.advance(std::time::Duration::from_millis(1_000));
    dispatch(
        &jobs,
        RECORD_DISPATCH,
        json!({ "job_id": "job-late", "external_run_id": "run-2" }),
        worker(),
    )
    .await
    .unwrap();

    let late = dispatch(
        &jobs,
        COMPLETE,
        json!({
            "job_id": "job-late",
            "attempt": 1,
            "external_run_id": "run-1",
            "artifacts": [artifact("MIT")]
        }),
        worker(),
    )
    .await;
    assert!(rejected_with(late.as_ref().unwrap_err(), "stale"));
    assert_eq!(
        jobs.load().await.unwrap().unwrap().state().status,
        STATUS_DISPATCHED
    );

    dispatch(
        &jobs,
        COMPLETE,
        json!({
            "job_id": "job-late",
            "attempt": 2,
            "external_run_id": "run-2",
            "artifacts": [artifact("MIT")]
        }),
        worker(),
    )
    .await
    .unwrap();
    assert_eq!(
        jobs.load().await.unwrap().unwrap().state().status,
        STATUS_VERIFYING
    );
}

#[tokio::test]
async fn moderation_requires_the_job_review_and_an_approval() {
    let clock = clock();
    let jobs = mount_generation_job(cell("GenerationJob", "job-mod", &clock));
    submit_job(&jobs, "job-mod", "avatar_3d").await;
    drive_to_verifying(&jobs, "job-mod", "MIT").await;
    dispatch(&jobs, VERIFY, json!({ "job_id": "job-mod" }), worker())
        .await
        .unwrap();

    let unrelated = dispatch(
        &jobs,
        ATTACH_REVIEW,
        json!({ "job_id": "job-mod", "review_id": "other-review" }),
        worker(),
    )
    .await;
    assert!(rejected_with(
        unrelated.as_ref().unwrap_err(),
        "review id must match"
    ));

    dispatch(
        &jobs,
        ATTACH_REVIEW,
        json!({ "job_id": "job-mod", "review_id": "job-mod" }),
        worker(),
    )
    .await
    .unwrap();

    let pending = dispatch(
        &jobs,
        MARK_READY,
        json!({
            "job_id": "job-mod",
            "review_id": "job-mod",
            "artifact_revision": HASH
        }),
        moderator(),
    )
    .await;
    assert!(rejected_with(pending.as_ref().unwrap_err(), "not approved"));

    dispatch(
        &jobs,
        RECORD_MODERATION,
        json!({
            "job_id": "job-mod",
            "review_id": "job-mod",
            "artifact_revision": HASH,
            "decision": "rejected",
            "reason": "unsafe mesh"
        }),
        moderator(),
    )
    .await
    .unwrap();
    assert_eq!(
        jobs.load().await.unwrap().unwrap().state().status,
        STATUS_FAILED
    );
    let after_reject = dispatch(
        &jobs,
        MARK_READY,
        json!({
            "job_id": "job-mod",
            "review_id": "job-mod",
            "artifact_revision": HASH
        }),
        moderator(),
    )
    .await;
    assert!(after_reject.is_err(), "{after_reject:?}");
}

fn transport_session(
    command: &distributed::outbox::OutboxMessage,
) -> distributed::microsvc::Session {
    let mut session = distributed::microsvc::Session::new();
    session.set(distributed::microsvc::USER_ID_KEY, "system:transport");
    session.set(distributed::microsvc::ROLE_KEY, "transport");
    session.set(
        distributed::microsvc::TRANSPORT_MESSAGE_ID_CLAIM,
        command.id(),
    );
    for (key, value) in &command.metadata {
        session.set(key, value);
    }
    session
}

#[tokio::test]
async fn saga_generate_replies_only_after_completion_is_durable() {
    let clock = clock();
    let jobs = mount_generation_job(cell("GenerationJob", "job-tx", &clock));
    submit_job(&jobs, "job-tx", "avatar_3d").await;

    let mut saga = Saga::<AssetGenerationSaga>::new();
    let mut data = GenerationSagaData::new("job-tx", PipelineKind::Avatar3D, "p1");
    data.external_run_id = "run-job-tx".into();
    let started = saga.start("saga-tx", data, saga_now()).unwrap();
    let command = single_command(&started.messages);
    assert_eq!(command.event_type, SAGA_GENERATE);

    dispatch(
        &jobs,
        SAGA_GENERATE,
        serde_json::from_slice(&command.payload).unwrap(),
        transport_session(command),
    )
    .await
    .unwrap();
    let after_start: Vec<_> = jobs
        .durable_outbox()
        .unwrap()
        .into_iter()
        .filter(|message| message.event_type == "saga-reply")
        .collect();
    assert!(
        after_start.is_empty(),
        "generate must not reply before completion: {after_start:?}"
    );
    assert_eq!(
        jobs.load().await.unwrap().unwrap().state().status,
        STATUS_DISPATCHED
    );

    drive_after_dispatch(&jobs, "job-tx").await;
    let replies: Vec<_> = jobs
        .durable_outbox()
        .unwrap()
        .into_iter()
        .filter(|message| message.event_type == "saga-reply")
        .collect();
    assert_eq!(replies.len(), 1, "{replies:?}");
    let reply = distributed::saga::SagaMessage::from_outbox(&replies[0]).unwrap();
    let verified = saga.handle(&reply, saga_now()).unwrap();
    assert_eq!(single_command(&verified.messages).event_type, SAGA_VERIFY);
}

#[test]
fn saga_actions_are_single_commands() {
    let data = GenerationSagaData::new("job-1", PipelineKind::BiomeKit3D, "p1");
    match AssetGenerationSaga::action("dispatch", "s", &data).unwrap() {
        SagaAction::Single(command) => {
            assert_eq!(command.command_type, SAGA_GENERATE);
            assert_eq!(command.destination, "GenerationJob:job-1");
        }
        SagaAction::FanOut(_) => panic!("expected a single command"),
    }
}

#[test]
fn artifact_ref_round_trips() {
    let artifact = ArtifactRef {
        name: "mesh".into(),
        sha256: HASH.into(),
        license: "CC0".into(),
        uri: String::new(),
    };
    let json = serde_json::to_value(&artifact).unwrap();
    assert_eq!(json["license"], "CC0");
}
