//! Admin / moderator content approval with a reason and an audit trail.
//!
//! One [`ContentReview`] per `review_id`. Submit is open to players;
//! approve and reject require [`MODERATOR_ROLE`] or [`ADMIN_ROLE`].

#![allow(missing_docs)]

use distributed::command::{typed_command, PreparedCommand, Succeeded};
use distributed::microsvc::cell_host::AggregateCell;
use distributed::microsvc::{
    CausalCommandContext, CausalRouteDependencies, HandlerError, PortableCommand, Routes,
};
use distributed::schedule::Capability;
use distributed::{sourced, Entity};
use serde::{Deserialize, Serialize};

use crate::clock::{now_ms, rejected};
use crate::error::{clip_reason, require_id};
use crate::pipelines::reply::PendingSagaReply;
use crate::roles::{ADMIN_ROLE, MODERATOR_ROLE, PLAYER_ROLE};

/// Aggregate type (cell `ContentReview:{review_id}`).
pub const CONTENT_REVIEW: &str = "ContentReview";
/// Submit content for review.
pub const SUBMIT: &str = "content_review.submit";
/// Approve submitted content.
pub const APPROVE: &str = "content_review.approve";
/// Reject submitted content.
pub const REJECT: &str = "content_review.reject";
/// Saga participant: submit a review and reply when it is decided.
pub const SAGA_SUBMIT: &str = "content_review.saga_submit";

/// Waiting for a moderator.
pub const STATUS_PENDING: &str = "pending";
/// Approved.
pub const STATUS_APPROVED: &str = "approved";
/// Rejected.
pub const STATUS_REJECTED: &str = "rejected";

/// One audit-trail entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewDecision {
    /// Who decided.
    pub actor_id: String,
    /// `submitted`, `approved`, or `rejected`.
    pub decision: String,
    /// Reason or notes.
    pub reason: String,
    /// Host clock, Unix ms.
    pub at_ms: u64,
}

/// One content review.
#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct ContentReview {
    entity: Entity,
    review_id: String,
    content_id: String,
    submitter_id: String,
    status: String,
    reason: String,
    trail: Vec<ReviewDecision>,
    pending_saga: Option<PendingSagaReply>,
}

/// Post-transition review: one `content_reviews` read-model row.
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
pub struct ContentReviewState {
    /// Review id.
    pub review_id: String,
    /// Content being reviewed.
    pub content_id: String,
    /// Who submitted it.
    pub submitter_id: String,
    /// [`STATUS_PENDING`], [`STATUS_APPROVED`], or [`STATUS_REJECTED`].
    pub status: String,
    /// Last decision reason.
    pub reason: String,
    /// Number of audit-trail entries.
    pub trail_len: u32,
    /// Last actor.
    pub last_actor_id: String,
}

impl From<&ContentReview> for ContentReviewState {
    fn from(review: &ContentReview) -> Self {
        Self {
            review_id: review.review_id.clone(),
            content_id: review.content_id.clone(),
            submitter_id: review.submitter_id.clone(),
            status: review.status.clone(),
            reason: review.reason.clone(),
            trail_len: review.trail.len() as u32,
            last_actor_id: review
                .trail
                .last()
                .map(|d| d.actor_id.clone())
                .unwrap_or_default(),
        }
    }
}

#[sourced(
    entity,
    aggregate_type = "ContentReview",
    events = "ContentReviewEvent",
    domain_state = ContentReviewState
)]
impl ContentReview {
    #[event("content_review.submitted", version = 1, domain)]
    fn submitted(
        &mut self,
        review_id: String,
        content_id: String,
        submitter_id: String,
        at_ms: u64,
    ) {
        self.entity.set_id(&review_id);
        self.review_id = review_id;
        self.content_id = content_id;
        self.submitter_id = submitter_id.clone();
        self.status = STATUS_PENDING.to_string();
        self.reason.clear();
        self.trail.push(ReviewDecision {
            actor_id: submitter_id,
            decision: "submitted".into(),
            reason: String::new(),
            at_ms,
        });
    }

    #[event("content_review.approved", version = 1, domain)]
    fn approved(&mut self, actor_id: String, reason: String, at_ms: u64) {
        self.status = STATUS_APPROVED.to_string();
        self.reason = reason.clone();
        self.trail.push(ReviewDecision {
            actor_id,
            decision: STATUS_APPROVED.into(),
            reason,
            at_ms,
        });
    }

    #[event("content_review.rejected", version = 1, domain)]
    fn rejected_review(&mut self, actor_id: String, reason: String, at_ms: u64) {
        self.status = STATUS_REJECTED.to_string();
        self.reason = reason.clone();
        self.trail.push(ReviewDecision {
            actor_id,
            decision: STATUS_REJECTED.into(),
            reason,
            at_ms,
        });
    }

    #[event("content_review.saga_armed", version = 1)]
    fn saga_armed(&mut self, pending: PendingSagaReply) {
        self.pending_saga = Some(pending);
    }

    #[event("content_review.saga_cleared", version = 1)]
    fn saga_cleared(&mut self) {
        self.pending_saga = None;
    }
}

impl ContentReview {
    /// Outward state.
    pub fn state(&self) -> ContentReviewState {
        ContentReviewState::from(self)
    }

    /// Full audit trail.
    pub fn trail(&self) -> &[ReviewDecision] {
        &self.trail
    }

    /// Submit content for review at trusted time `now_ms`.
    pub fn submit(
        &mut self,
        submitter_id: &str,
        review_id: &str,
        content_id: &str,
        now_ms: u64,
    ) -> Result<ContentReviewState, String> {
        let review_id = require_id("review_id", review_id)?;
        let content_id = require_id("content_id", content_id)?;
        let submitter_id = require_id("submitter_id", submitter_id)?;
        if !self.review_id.is_empty() {
            if self.submitter_id == submitter_id && self.content_id == content_id {
                return Ok(self.state());
            }
            return Err("review already exists".into());
        }
        self.submitted(review_id, content_id, submitter_id, now_ms)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Approve a pending review at trusted time `now_ms`.
    pub fn approve(
        &mut self,
        actor_id: &str,
        review_id: &str,
        reason: &str,
        now_ms: u64,
    ) -> Result<ContentReviewState, String> {
        self.decide(actor_id, review_id, reason, now_ms, true)
    }

    /// Reject a pending review at trusted time `now_ms`.
    pub fn reject(
        &mut self,
        actor_id: &str,
        review_id: &str,
        reason: &str,
        now_ms: u64,
    ) -> Result<ContentReviewState, String> {
        self.decide(actor_id, review_id, reason, now_ms, false)
    }

    fn decide(
        &mut self,
        actor_id: &str,
        review_id: &str,
        reason: &str,
        now_ms: u64,
        approve: bool,
    ) -> Result<ContentReviewState, String> {
        let review_id = require_id("review_id", review_id)?;
        if self.review_id.is_empty() || self.review_id != review_id {
            return Err("no review".into());
        }
        let reason = clip_reason(reason);
        if reason.is_empty() {
            return Err("reason must not be empty".into());
        }
        let target = if approve {
            STATUS_APPROVED
        } else {
            STATUS_REJECTED
        };
        if self.status == target {
            return Ok(self.state());
        }
        if self.status != STATUS_PENDING {
            return Err("review is already decided".into());
        }
        if approve {
            self.approved(actor_id.to_string(), reason, now_ms)
                .map_err(|e| e.to_string())?;
        } else {
            self.rejected_review(actor_id.to_string(), reason, now_ms)
                .map_err(|e| e.to_string())?;
        }
        Ok(self.state())
    }
}

/// [`SUBMIT`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct SubmitReviewInput {
    /// Review id (the cell shard).
    pub review_id: String,
    /// Content being submitted.
    pub content_id: String,
}

/// [`APPROVE`] / [`REJECT`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct DecideReviewInput {
    /// Review id.
    pub review_id: String,
    /// Reason recorded on the audit trail.
    pub reason: String,
}

fn is_player(ctx: &CausalCommandContext<'_, ContentReview>) -> bool {
    ctx.session().has_role(PLAYER_ROLE)
        || ctx.session().has_role(MODERATOR_ROLE)
        || ctx.session().has_role(ADMIN_ROLE)
}

fn is_moderator(ctx: &CausalCommandContext<'_, ContentReview>) -> bool {
    ctx.session().has_role(MODERATOR_ROLE) || ctx.session().has_role(ADMIN_ROLE)
}

fn is_transport(ctx: &CausalCommandContext<'_, ContentReview>) -> bool {
    ctx.session()
        .has_role(distributed::microsvc::TRANSPORT_ROLE)
}

async fn handle_submit(
    ctx: &CausalCommandContext<'_, ContentReview>,
    input: SubmitReviewInput,
) -> Result<PreparedCommand<Succeeded<ContentReviewState>>, HandlerError> {
    let submitter = ctx.user_id()?.to_string();
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut review = match repo.get(&input.review_id).await? {
        Some(review) => review,
        None => repo.create(),
    };
    let already_submitted = !review.review_id.is_empty();
    let state = review
        .submit(&submitter, &input.review_id, &input.content_id, now)
        .map_err(rejected)?;
    if already_submitted {
        repo.commit(review)?.succeeded(state)
    } else {
        repo.publish_events().commit(review)?.succeeded(state)
    }
}

async fn decide(
    ctx: &CausalCommandContext<'_, ContentReview>,
    input: DecideReviewInput,
    approve: bool,
) -> Result<PreparedCommand<Succeeded<ContentReviewState>>, HandlerError> {
    let actor = ctx.user_id()?.to_string();
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut review = repo
        .get(&input.review_id)
        .await?
        .ok_or_else(|| rejected("no review"))?;
    let already_decided = review.status != STATUS_PENDING;
    if approve {
        review
            .approve(&actor, &input.review_id, &input.reason, now)
            .map_err(rejected)?;
    } else {
        review
            .reject(&actor, &input.review_id, &input.reason, now)
            .map_err(rejected)?;
    }
    let reply = match review.pending_saga.as_ref() {
        Some(_) if already_decided => None,
        Some(pending) if review.status == STATUS_APPROVED => {
            Some(pending.succeeded().map_err(rejected)?)
        }
        Some(pending) if review.status == STATUS_REJECTED => {
            Some(pending.failed("review rejected").map_err(rejected)?)
        }
        _ => None,
    };
    if reply.is_some() {
        review.saga_cleared().map_err(rejected)?;
    }
    let state = review.state();
    if reply.is_none() && already_decided {
        return repo.commit(review)?.succeeded(state);
    }
    let mut commit = repo.publish_events();
    if let Some(reply) = reply {
        commit = commit.outbox(reply);
    }
    commit.commit(review)?.succeeded(state)
}

async fn handle_saga_submit(
    ctx: &CausalCommandContext<'_, ContentReview>,
    input: SubmitReviewInput,
) -> Result<PreparedCommand<Succeeded<ContentReviewState>>, HandlerError> {
    let pending = PendingSagaReply::from_context(ctx)?
        .ok_or_else(|| rejected("saga submit requires a saga command"))?;
    let submitter = ctx.user_id()?.to_string();
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut review = match repo.get(&input.review_id).await? {
        Some(review) => review,
        None => repo.create(),
    };
    if review.review_id.is_empty() {
        review
            .submit(&submitter, &input.review_id, &input.content_id, now)
            .map_err(rejected)?;
    }
    if review.status == STATUS_APPROVED {
        let reply = pending.succeeded()?;
        let state = review.state();
        return repo
            .publish_events()
            .outbox(reply)
            .commit(review)?
            .succeeded(state);
    }
    if review.status == STATUS_REJECTED {
        let reply = pending.failed("review rejected")?;
        let state = review.state();
        return repo
            .publish_events()
            .outbox(reply)
            .commit(review)?
            .succeeded(state);
    }
    if review.pending_saga.is_none() {
        review.saga_armed(pending).map_err(rejected)?;
    }
    let state = review.state();
    repo.publish_events().commit(review)?.succeeded(state)
}

async fn handle_approve(
    ctx: &CausalCommandContext<'_, ContentReview>,
    input: DecideReviewInput,
) -> Result<PreparedCommand<Succeeded<ContentReviewState>>, HandlerError> {
    decide(ctx, input, true).await
}

async fn handle_reject(
    ctx: &CausalCommandContext<'_, ContentReview>,
    input: DecideReviewInput,
) -> Result<PreparedCommand<Succeeded<ContentReviewState>>, HandlerError> {
    decide(ctx, input, false).await
}

macro_rules! review_command_roles {
    ($name:ident, $command:expr, $input:ty, $roles:expr, $guard:expr, $handler:expr) => {
        pub struct $name;
        impl<D> PortableCommand<D> for $name
        where
            D: CausalRouteDependencies<Aggregate = ContentReview> + Send + Sync + 'static,
        {
            fn install(self, routes: Routes<D>) -> Routes<D> {
                routes
                    .typed_command(typed_command::<$input, Succeeded<ContentReviewState>>(
                        $command,
                    ))
                    .shard_by(|input: &$input| input.review_id.clone())
                    .roles($roles)
                    .requires(Capability::Clock)
                    .guarded($guard, $handler)
            }
        }
    };
}

review_command_roles!(
    Submit,
    SUBMIT,
    SubmitReviewInput,
    [PLAYER_ROLE, MODERATOR_ROLE, ADMIN_ROLE],
    is_player,
    handle_submit
);
review_command_roles!(
    Approve,
    APPROVE,
    DecideReviewInput,
    [MODERATOR_ROLE, ADMIN_ROLE],
    is_moderator,
    handle_approve
);
review_command_roles!(
    Reject,
    REJECT,
    DecideReviewInput,
    [MODERATOR_ROLE, ADMIN_ROLE],
    is_moderator,
    handle_reject
);
review_command_roles!(
    SagaSubmit,
    SAGA_SUBMIT,
    SubmitReviewInput,
    [distributed::microsvc::TRANSPORT_ROLE],
    is_transport,
    handle_saga_submit
);

/// Install every content-review command on service routes.
pub fn install_content_review<D>(routes: Routes<D>) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = ContentReview> + Send + Sync + 'static,
{
    routes
        .mount(Submit)
        .mount(Approve)
        .mount(Reject)
        .mount(SagaSubmit)
}

/// Mount every content-review command.
pub fn mount_content_review(cell: AggregateCell<ContentReview>) -> AggregateCell<ContentReview> {
    cell.mount(Submit)
        .mount(Approve)
        .mount(Reject)
        .mount(SagaSubmit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn submit_approve_and_reject_are_domain_transitions() {
        let mut review = ContentReview::default();
        review.submit("author", "r1", "map-1", 10).unwrap();
        assert_eq!(review.state().status, STATUS_PENDING);
        review.approve("mod", "r1", "looks good", 20).unwrap();
        assert_eq!(review.state().status, STATUS_APPROVED);
        assert_eq!(review.trail().len(), 2);
        assert_eq!(
            review.reject("mod", "r1", "too late", 30).unwrap_err(),
            "review is already decided"
        );
    }
}
