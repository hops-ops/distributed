//! Authorized rows and projection descriptors.

#![allow(missing_docs)]

use distributed::graphql::claim;
use distributed::graphql::col;
use distributed::graphql::read;
use distributed::graphql::AuthorizedReadModel;
use distributed::graphql::ModelPermissions;
use distributed::mutation::Mutation;
use distributed::mutation_file;
use distributed::projection::lower::{EventualOnly, ProjectionDescriptor};
use distributed::read_model::ReadModel;
use serde::{Deserialize, Serialize};

use crate::content_release::ContentReleasePromotedDomainEvent;
use crate::content_review::{
    ContentReviewApprovedDomainEvent, ContentReviewRejectedDomainEvent,
    ContentReviewSubmittedDomainEvent,
};
use crate::pipelines::job::{
    GenerationJobCancelledDomainEvent, GenerationJobCompletedDomainEvent,
    GenerationJobDispatchedDomainEvent, GenerationJobFailedDomainEvent,
    GenerationJobHeartbeatDomainEvent, GenerationJobModerationRecordedDomainEvent,
    GenerationJobReadyDomainEvent, GenerationJobRequestedDomainEvent,
    GenerationJobRetryScheduledDomainEvent, GenerationJobReviewAttachedDomainEvent,
    GenerationJobVerifiedDomainEvent,
};
use crate::roles::{ADMIN_ROLE, MODERATOR_ROLE, PLAYER_ROLE};

/// One `content_reviews` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("content_reviews")]
pub struct ContentReviews {
    /// Review id.
    #[id("review_id")]
    pub review_id: String,
    /// Content id.
    pub content_id: String,
    /// Submitter.
    pub submitter_id: String,
    /// `pending`, `approved`, or `rejected`.
    pub status: String,
    /// Last reason.
    pub reason: String,
    /// Audit-trail length.
    pub trail_len: i64,
    /// Last actor.
    pub last_actor_id: String,
}

/// One `generation_jobs` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("generation_jobs")]
pub struct GenerationJobs {
    /// Job id.
    #[id("job_id")]
    pub job_id: String,
    /// Pipeline kind.
    pub pipeline_kind: String,
    /// Worker name.
    pub worker: String,
    /// Requester.
    pub requested_by: String,
    /// Input spec.
    pub input_spec: String,
    /// Lifecycle status.
    pub status: String,
    /// Current attempt.
    pub attempt: i64,
    /// Retry budget.
    pub max_attempts: i64,
    /// External run id.
    pub external_run_id: String,
    /// Artifact manifest JSON.
    pub artifacts_json: String,
    /// Moderation review id.
    pub moderation_review_id: String,
    /// Recorded moderation decision.
    pub moderation_status: String,
    /// Verified artifact revision.
    pub artifact_revision: String,
    /// Error history JSON.
    pub error_history_json: String,
    /// Last heartbeat (Unix ms).
    pub last_heartbeat_ms: i64,
    /// Backoff ms.
    pub backoff_ms: i64,
    /// Next retry (Unix ms).
    pub next_retry_at_ms: i64,
}

/// One `content_releases` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("content_releases")]
pub struct ContentReleases {
    /// Channel.
    #[id("channel")]
    pub channel: String,
    /// Live version.
    pub version: String,
    /// Previous version.
    pub previous_version: String,
    /// Notes.
    pub notes: String,
    /// Who promoted it.
    pub promoted_by: String,
    /// When (Unix ms).
    pub promoted_at_ms: i64,
    /// Promotion count.
    pub promotions: i64,
}

impl AuthorizedReadModel for ContentReviews {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(MODERATOR_ROLE, read().all_columns())
            .grant(ADMIN_ROLE, read().all_columns())
    }
}

impl AuthorizedReadModel for GenerationJobs {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                PLAYER_ROLE,
                read()
                    .all_columns()
                    .rows(col("requested_by").eq(claim("x-user-id"))),
            )
            .grant(MODERATOR_ROLE, read().all_columns())
            .grant(ADMIN_ROLE, read().all_columns())
    }
}

impl AuthorizedReadModel for ContentReleases {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(PLAYER_ROLE, read().all_columns())
    }
}

/// Upsert a [`ContentReviews`] row.
#[allow(non_snake_case)]
pub fn SaveContentReview() -> Mutation<()> {
    mutation_file!("src/content/mutations/save_content_review.mutation.graphql")
}

/// Upsert a [`GenerationJobs`] row.
#[allow(non_snake_case)]
pub fn SaveGenerationJob() -> Mutation<()> {
    mutation_file!("src/content/mutations/save_generation_job.mutation.graphql")
}

/// Upsert a [`ContentReleases`] row.
#[allow(non_snake_case)]
pub fn SaveContentRelease() -> Mutation<()> {
    mutation_file!("src/content/mutations/save_content_release.mutation.graphql")
}

distributed::projection! {
    pub const CONTENT_REVIEWS: ProjectionDescriptor<EventualOnly> = {
        name: "project_content_reviews",
        version: 1,
        model: ContentReviews,
        source: aggregate_snapshot,
        on {
            events: [
                ContentReviewSubmittedDomainEvent,
                ContentReviewApprovedDomainEvent,
                ContentReviewRejectedDomainEvent,
            ],
            mutation: SaveContentReview,
            input: { review: body },
        },
    };
}

distributed::projection! {
    pub const GENERATION_JOBS: ProjectionDescriptor<EventualOnly> = {
        name: "project_generation_jobs",
        version: 1,
        model: GenerationJobs,
        source: aggregate_snapshot,
        on {
            events: [
                GenerationJobRequestedDomainEvent,
                GenerationJobDispatchedDomainEvent,
                GenerationJobHeartbeatDomainEvent,
                GenerationJobCompletedDomainEvent,
                GenerationJobVerifiedDomainEvent,
                GenerationJobReviewAttachedDomainEvent,
                GenerationJobModerationRecordedDomainEvent,
                GenerationJobReadyDomainEvent,
                GenerationJobRetryScheduledDomainEvent,
                GenerationJobFailedDomainEvent,
                GenerationJobCancelledDomainEvent,
            ],
            mutation: SaveGenerationJob,
            input: { job: body },
        },
    };
}

distributed::projection! {
    pub const CONTENT_RELEASES: ProjectionDescriptor<EventualOnly> = {
        name: "project_content_releases",
        version: 1,
        model: ContentReleases,
        source: aggregate_snapshot,
        on {
            events: [ContentReleasePromotedDomainEvent],
            mutation: SaveContentRelease,
            input: { release: body },
        },
    };
}
