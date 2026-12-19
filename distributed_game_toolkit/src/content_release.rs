//! Release channel / version promotion record.
//!
//! One [`ContentRelease`] per channel. Distinct from `distributed_game`'s
//! `ContentRollout`, which freezes and resumes live zones.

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
use crate::error::{clip_reason, require_id, validate_version};
use crate::roles::{ADMIN_ROLE, CONTENT_ADMIN_ROLE};

/// Aggregate type (cell `ContentRelease:{channel}`).
pub const CONTENT_RELEASE: &str = "ContentRelease";
/// Promote a version onto a channel.
pub const PROMOTE: &str = "content_release.promote";
/// Saga participant: stage a verified release and reply.
pub const SAGA_PROMOTE: &str = "content_release.saga_promote";

/// One channel's live release.
#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct ContentRelease {
    entity: Entity,
    channel: String,
    version: String,
    previous_version: String,
    notes: String,
    promoted_by: String,
    promoted_at_ms: u64,
    promotions: u32,
}

/// Post-transition release: one `content_releases` read-model row.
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
pub struct ContentReleaseState {
    /// Channel name.
    pub channel: String,
    /// Live version.
    pub version: String,
    /// Version replaced by the last promotion.
    pub previous_version: String,
    /// Notes from the last promotion.
    pub notes: String,
    /// Who promoted it.
    pub promoted_by: String,
    /// When it was promoted (host clock, Unix ms).
    pub promoted_at_ms: u64,
    /// Promotions so far.
    pub promotions: u32,
}

impl From<&ContentRelease> for ContentReleaseState {
    fn from(release: &ContentRelease) -> Self {
        Self {
            channel: release.channel.clone(),
            version: release.version.clone(),
            previous_version: release.previous_version.clone(),
            notes: release.notes.clone(),
            promoted_by: release.promoted_by.clone(),
            promoted_at_ms: release.promoted_at_ms,
            promotions: release.promotions,
        }
    }
}

#[sourced(
    entity,
    aggregate_type = "ContentRelease",
    events = "ContentReleaseEvent",
    domain_state = ContentReleaseState
)]
impl ContentRelease {
    #[event("content_release.promoted", version = 1, domain)]
    fn promoted(
        &mut self,
        channel: String,
        version: String,
        notes: String,
        actor_id: String,
        at_ms: u64,
    ) {
        if self.entity.id().is_empty() {
            self.entity.set_id(&channel);
        }
        self.previous_version = self.version.clone();
        self.channel = channel;
        self.version = version;
        self.notes = notes;
        self.promoted_by = actor_id;
        self.promoted_at_ms = at_ms;
        self.promotions += 1;
    }
}

impl ContentRelease {
    /// Outward state.
    pub fn state(&self) -> ContentReleaseState {
        ContentReleaseState::from(self)
    }

    /// Promote `version` onto `channel` at trusted time `now_ms`.
    pub fn promote(
        &mut self,
        actor_id: &str,
        channel: &str,
        version: &str,
        notes: &str,
        now_ms: u64,
    ) -> Result<ContentReleaseState, String> {
        let channel = require_id("channel", channel)?;
        let version = validate_version(version)?;
        if self.version == version {
            return Ok(self.state());
        }
        self.promoted(
            channel,
            version,
            clip_reason(notes),
            actor_id.to_string(),
            now_ms,
        )
        .map_err(|e| e.to_string())?;
        Ok(self.state())
    }
}

/// [`PROMOTE`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct PromoteReleaseInput {
    /// Channel (the cell shard).
    pub channel: String,
    /// Version to make live.
    pub version: String,
    /// Notes recorded with the promotion.
    pub notes: String,
}

fn is_content_admin(ctx: &CausalCommandContext<'_, ContentRelease>) -> bool {
    ctx.session().has_role(CONTENT_ADMIN_ROLE) || ctx.session().has_role(ADMIN_ROLE)
}

async fn handle_promote(
    ctx: &CausalCommandContext<'_, ContentRelease>,
    input: PromoteReleaseInput,
) -> Result<PreparedCommand<Succeeded<ContentReleaseState>>, HandlerError> {
    let actor = ctx.user_id()?.to_string();
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut release = match repo.get(&input.channel).await? {
        Some(release) => release,
        None => repo.create(),
    };
    let before = release.version.clone();
    let state = release
        .promote(&actor, &input.channel, &input.version, &input.notes, now)
        .map_err(rejected)?;
    if before == state.version {
        repo.commit(release)?.succeeded(state)
    } else {
        repo.publish_events().commit(release)?.succeeded(state)
    }
}

async fn handle_saga_promote(
    ctx: &CausalCommandContext<'_, ContentRelease>,
    input: PromoteReleaseInput,
) -> Result<PreparedCommand<Succeeded<ContentReleaseState>>, HandlerError> {
    let pending = crate::pipelines::reply::PendingSagaReply::from_context(ctx)?
        .ok_or_else(|| rejected("saga promote requires a saga command"))?;
    let actor = ctx.user_id()?.to_string();
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut release = match repo.get(&input.channel).await? {
        Some(release) => release,
        None => repo.create(),
    };
    release
        .promote(&actor, &input.channel, &input.version, &input.notes, now)
        .map_err(rejected)?;
    let reply = pending.succeeded()?;
    let state = release.state();
    repo.publish_events()
        .outbox(reply)
        .commit(release)?
        .succeeded(state)
}

fn is_transport(ctx: &CausalCommandContext<'_, ContentRelease>) -> bool {
    ctx.session()
        .has_role(distributed::microsvc::TRANSPORT_ROLE)
}

/// Portable mount for [`PROMOTE`].
pub struct Promote;
impl<D> PortableCommand<D> for Promote
where
    D: CausalRouteDependencies<Aggregate = ContentRelease> + Send + Sync + 'static,
{
    fn install(self, routes: Routes<D>) -> Routes<D> {
        routes
            .typed_command(typed_command::<
                PromoteReleaseInput,
                Succeeded<ContentReleaseState>,
            >(PROMOTE))
            .shard_by(|input: &PromoteReleaseInput| input.channel.clone())
            .roles([CONTENT_ADMIN_ROLE, ADMIN_ROLE])
            .requires(Capability::Clock)
            .guarded(is_content_admin, handle_promote)
    }
}

struct SagaPromote;
impl<D> PortableCommand<D> for SagaPromote
where
    D: CausalRouteDependencies<Aggregate = ContentRelease> + Send + Sync + 'static,
{
    fn install(self, routes: Routes<D>) -> Routes<D> {
        routes
            .typed_command(typed_command::<
                PromoteReleaseInput,
                Succeeded<ContentReleaseState>,
            >(SAGA_PROMOTE))
            .shard_by(|input: &PromoteReleaseInput| input.channel.clone())
            .roles([distributed::microsvc::TRANSPORT_ROLE])
            .requires(Capability::Clock)
            .guarded(is_transport, handle_saga_promote)
    }
}

/// Install every content-release command on service routes.
pub fn install_content_release<D>(routes: Routes<D>) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = ContentRelease> + Send + Sync + 'static,
{
    routes.mount(Promote).mount(SagaPromote)
}

/// Mount every content-release command.
pub fn mount_content_release(cell: AggregateCell<ContentRelease>) -> AggregateCell<ContentRelease> {
    cell.mount(Promote).mount(SagaPromote)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn promote_records_channel_version_and_is_idempotent() {
        let mut release = ContentRelease::default();
        let first = release
            .promote("rel", "stable", "1.2.0", "ships", 10)
            .unwrap();
        assert_eq!(first.version, "1.2.0");
        assert_eq!(first.promotions, 1);
        let same = release
            .promote("rel", "stable", "1.2.0", "ships", 20)
            .unwrap();
        assert_eq!(same.promotions, 1);
        let next = release
            .promote("rel", "stable", "1.3.0", "hotfix", 30)
            .unwrap();
        assert_eq!(next.previous_version, "1.2.0");
        assert_eq!(next.promotions, 2);
    }
}
