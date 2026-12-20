//! Timed mutes, queue cooldowns, temporary and permanent bans.
//!
//! One [`Sanction`] ledger per player. Appeals and early revocation keep a
//! moderator audit trail. [`active_sanctions`] is the query helper.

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
use crate::error::{clip_reason, require_id, SANCTIONS_MAX, SANCTION_TRAIL_MAX};
use crate::roles::{ADMIN_ROLE, MODERATOR_ROLE, PLAYER_ROLE};

/// Aggregate type (cell `Sanction:{player_id}`).
pub const SANCTION: &str = "Sanction";
/// Open an empty ledger.
pub const INITIALIZE: &str = "sanction.initialize";
/// Apply a sanction.
pub const APPLY: &str = "sanction.apply";
/// Submit an appeal.
pub const APPEAL: &str = "sanction.appeal";
/// Revoke a sanction early.
pub const REVOKE: &str = "sanction.revoke";
/// Mark timed sanctions expired.
pub const EXPIRE: &str = "sanction.expire";

/// Chat mute.
pub const KIND_MUTE: &str = "mute";
/// Matchmaking / queue cooldown.
pub const KIND_QUEUE_COOLDOWN: &str = "queue_cooldown";
/// Temporary ban.
pub const KIND_TEMP_BAN: &str = "temp_ban";
/// Permanent ban.
pub const KIND_PERM_BAN: &str = "perm_ban";

/// Currently enforced.
pub const STATUS_ACTIVE: &str = "active";
/// Player appealed; still active until a moderator decides.
pub const STATUS_APPEALED: &str = "appealed";
/// Lifted early.
pub const STATUS_REVOKED: &str = "revoked";
/// Timed sanction ran out.
pub const STATUS_EXPIRED: &str = "expired";

/// One sanction on the ledger.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SanctionRecord {
    /// Sanction id.
    pub sanction_id: String,
    /// Kind.
    pub kind: String,
    /// Status.
    pub status: String,
    /// Reason.
    pub reason: String,
    /// Moderator who applied it.
    pub actor_id: String,
    /// Applied at (Unix ms).
    pub started_at_ms: u64,
    /// Expiry (Unix ms), or 0 for permanent.
    pub expires_at_ms: u64,
    /// Appeal text, if any.
    pub appeal: String,
}

/// One audit-trail entry.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SanctionTrailEntry {
    /// Actor.
    pub actor_id: String,
    /// `applied`, `appealed`, `revoked`, or `expired`.
    pub action: String,
    /// Sanction id.
    pub sanction_id: String,
    /// Notes.
    pub reason: String,
    /// Host clock.
    pub at_ms: u64,
}

/// One player's sanction ledger.
#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct Sanction {
    entity: Entity,
    player_id: String,
    records: Vec<SanctionRecord>,
    trail: Vec<SanctionTrailEntry>,
}

/// Post-transition ledger: one `sanctions` read-model row.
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
pub struct SanctionState {
    /// Principal.
    pub player_id: String,
    /// Active (or appealed) sanction kinds.
    pub active_kinds: Vec<String>,
    /// True when a mute is active.
    pub muted: bool,
    /// True when a queue cooldown is active.
    pub queue_cooldown: bool,
    /// True when a temporary or permanent ban is active.
    pub banned: bool,
    /// Records JSON.
    pub records_json: String,
    /// Audit-trail length.
    pub trail_len: u32,
}

impl From<&Sanction> for SanctionState {
    fn from(ledger: &Sanction) -> Self {
        ledger.state()
    }
}

impl Sanction {
    /// Outward state at `now_ms`.
    pub fn state_at(&self, now_ms: u64) -> SanctionState {
        let active = active_sanctions(&self.records, now_ms);
        SanctionState {
            player_id: self.player_id.clone(),
            active_kinds: active.iter().map(|s| s.kind.clone()).collect(),
            muted: active.iter().any(|s| s.kind == KIND_MUTE),
            queue_cooldown: active.iter().any(|s| s.kind == KIND_QUEUE_COOLDOWN),
            banned: active
                .iter()
                .any(|s| s.kind == KIND_TEMP_BAN || s.kind == KIND_PERM_BAN),
            records_json: serde_json::to_string(&self.records).unwrap_or_else(|_| "[]".into()),
            trail_len: self.trail.len() as u32,
        }
    }

    /// Outward state treating every non-revoked, non-expired record as live.
    /// Command handlers that have the host clock should use [`Self::state_at`].
    pub fn state(&self) -> SanctionState {
        self.state_at(0)
    }

    /// Full audit trail.
    pub fn trail(&self) -> &[SanctionTrailEntry] {
        &self.trail
    }

    /// Records.
    pub fn records(&self) -> &[SanctionRecord] {
        &self.records
    }

    fn record_mut(&mut self, sanction_id: &str) -> Option<&mut SanctionRecord> {
        self.records
            .iter_mut()
            .find(|s| s.sanction_id == sanction_id)
    }

    fn record(&self, sanction_id: &str) -> Option<&SanctionRecord> {
        self.records.iter().find(|s| s.sanction_id == sanction_id)
    }
}

/// Active sanctions at `now_ms`: status is active or appealed, and the
/// sanction is permanent or not yet expired.
pub fn active_sanctions(records: &[SanctionRecord], now_ms: u64) -> Vec<SanctionRecord> {
    records
        .iter()
        .filter(|record| {
            (record.status == STATUS_ACTIVE || record.status == STATUS_APPEALED)
                && (record.expires_at_ms == 0 || record.expires_at_ms > now_ms)
        })
        .cloned()
        .collect()
}

#[sourced(
    entity,
    aggregate_type = "Sanction",
    events = "SanctionEvent",
    domain_state = SanctionState
)]
impl Sanction {
    #[event("sanction.initialized", version = 1, domain)]
    fn initialized(&mut self, player_id: String) {
        self.entity.set_id(&player_id);
        self.player_id = player_id;
    }

    #[event("sanction.applied", version = 1, domain)]
    fn applied(&mut self, record: SanctionRecord, at_ms: u64) {
        self.trail.push(SanctionTrailEntry {
            actor_id: record.actor_id.clone(),
            action: "applied".into(),
            sanction_id: record.sanction_id.clone(),
            reason: record.reason.clone(),
            at_ms,
        });
        self.records.push(record);
    }

    #[event("sanction.appealed", version = 1, domain)]
    fn appealed(&mut self, sanction_id: String, appeal: String, actor_id: String, at_ms: u64) {
        if let Some(record) = self.record_mut(&sanction_id) {
            record.status = STATUS_APPEALED.to_string();
            record.appeal = appeal.clone();
        }
        self.trail.push(SanctionTrailEntry {
            actor_id,
            action: "appealed".into(),
            sanction_id,
            reason: appeal,
            at_ms,
        });
    }

    #[event("sanction.revoked", version = 1, domain)]
    fn revoked(&mut self, sanction_id: String, actor_id: String, reason: String, at_ms: u64) {
        if let Some(record) = self.record_mut(&sanction_id) {
            record.status = STATUS_REVOKED.to_string();
        }
        self.trail.push(SanctionTrailEntry {
            actor_id,
            action: "revoked".into(),
            sanction_id,
            reason,
            at_ms,
        });
    }

    #[event("sanction.expired", version = 1, domain)]
    fn expired(&mut self, sanction_ids: Vec<String>, at_ms: u64) {
        for sanction_id in &sanction_ids {
            if let Some(record) = self.record_mut(sanction_id) {
                record.status = STATUS_EXPIRED.to_string();
            }
            self.trail.push(SanctionTrailEntry {
                actor_id: "system".into(),
                action: "expired".into(),
                sanction_id: sanction_id.clone(),
                reason: String::new(),
                at_ms,
            });
        }
    }
}

/// Shard-only input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct SanctionPlayerInput {
    /// Player id.
    pub player_id: String,
}

/// [`APPLY`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct ApplySanctionInput {
    /// Player id.
    pub player_id: String,
    /// Sanction id.
    pub sanction_id: String,
    /// Kind.
    pub kind: String,
    /// Reason.
    pub reason: String,
    /// Duration in ms; 0 means permanent (required for [`KIND_PERM_BAN`]).
    pub duration_ms: u64,
}

/// [`APPEAL`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct AppealSanctionInput {
    /// Player id.
    pub player_id: String,
    /// Sanction id.
    pub sanction_id: String,
    /// Appeal text.
    pub appeal: String,
}

/// [`REVOKE`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct RevokeSanctionInput {
    /// Player id.
    pub player_id: String,
    /// Sanction id.
    pub sanction_id: String,
    /// Reason.
    pub reason: String,
}

fn is_moderator(ctx: &CausalCommandContext<'_, Sanction>) -> bool {
    ctx.session().has_role(MODERATOR_ROLE) || ctx.session().has_role(ADMIN_ROLE)
}

fn is_player_or_mod(ctx: &CausalCommandContext<'_, Sanction>) -> bool {
    ctx.session().has_role(PLAYER_ROLE) || is_moderator(ctx)
}

fn parse_kind(kind: &str) -> Result<&str, String> {
    match kind.trim() {
        KIND_MUTE => Ok(KIND_MUTE),
        KIND_QUEUE_COOLDOWN => Ok(KIND_QUEUE_COOLDOWN),
        KIND_TEMP_BAN => Ok(KIND_TEMP_BAN),
        KIND_PERM_BAN => Ok(KIND_PERM_BAN),
        _ => Err("kind must be mute, queue_cooldown, temp_ban, or perm_ban".into()),
    }
}

async fn load_ledger(
    ctx: &CausalCommandContext<'_, Sanction>,
    player_id: &str,
) -> Result<distributed::microsvc::AggregateCheckout<Sanction>, HandlerError> {
    let repo = ctx.repo();
    match repo.get(player_id).await? {
        Some(ledger) => Ok(ledger),
        None => Ok(repo.create()),
    }
}

async fn handle_initialize(
    ctx: &CausalCommandContext<'_, Sanction>,
    input: SanctionPlayerInput,
) -> Result<PreparedCommand<Succeeded<SanctionState>>, HandlerError> {
    let player_id = require_id("player_id", &input.player_id).map_err(rejected)?;
    let repo = ctx.repo();
    let mut ledger = load_ledger(ctx, &player_id).await?;
    if !ledger.player_id.is_empty() {
        let state = ledger.state();
        return repo.commit(ledger)?.succeeded(state);
    }
    ledger.initialized(player_id).map_err(rejected)?;
    let state = ledger.state();
    repo.publish_events().commit(ledger)?.succeeded(state)
}

async fn handle_apply(
    ctx: &CausalCommandContext<'_, Sanction>,
    input: ApplySanctionInput,
) -> Result<PreparedCommand<Succeeded<SanctionState>>, HandlerError> {
    let player_id = require_id("player_id", &input.player_id).map_err(rejected)?;
    let sanction_id = require_id("sanction_id", &input.sanction_id).map_err(rejected)?;
    let kind = parse_kind(&input.kind).map_err(rejected)?.to_string();
    let reason = clip_reason(&input.reason);
    if reason.is_empty() {
        return Err(rejected("reason must not be empty"));
    }
    if kind == KIND_PERM_BAN && input.duration_ms != 0 {
        return Err(rejected("permanent bans have no duration"));
    }
    if kind != KIND_PERM_BAN && input.duration_ms == 0 {
        return Err(rejected("timed sanctions need a duration"));
    }
    let actor = ctx.user_id()?.to_string();
    let now = now_ms(ctx)?;
    let expires_at_ms = if kind == KIND_PERM_BAN {
        0
    } else {
        now.saturating_add(input.duration_ms)
    };
    let repo = ctx.repo();
    let mut ledger = load_ledger(ctx, &player_id).await?;
    if ledger.player_id.is_empty() {
        ledger.initialized(player_id.clone()).map_err(rejected)?;
    }
    if ledger.record(&sanction_id).is_some() {
        let state = ledger.state_at(now);
        return repo.commit(ledger)?.succeeded(state);
    }
    if ledger.records.len() >= SANCTIONS_MAX {
        return Err(rejected(format!("at most {SANCTIONS_MAX} sanctions")));
    }
    if ledger.trail.len() >= SANCTION_TRAIL_MAX {
        return Err(rejected("audit trail is full"));
    }
    ledger
        .applied(
            SanctionRecord {
                sanction_id,
                kind,
                status: STATUS_ACTIVE.into(),
                reason,
                actor_id: actor,
                started_at_ms: now,
                expires_at_ms,
                appeal: String::new(),
            },
            now,
        )
        .map_err(rejected)?;
    let state = ledger.state_at(now);
    repo.publish_events().commit(ledger)?.succeeded(state)
}

async fn handle_appeal(
    ctx: &CausalCommandContext<'_, Sanction>,
    input: AppealSanctionInput,
) -> Result<PreparedCommand<Succeeded<SanctionState>>, HandlerError> {
    let player_id = require_id("player_id", &input.player_id).map_err(rejected)?;
    let sanction_id = require_id("sanction_id", &input.sanction_id).map_err(rejected)?;
    let appeal = clip_reason(&input.appeal);
    if appeal.is_empty() {
        return Err(rejected("appeal must not be empty"));
    }
    let actor = ctx.user_id()?.to_string();
    if actor != player_id {
        return Err(rejected("not your sanction ledger"));
    }
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut ledger = repo
        .get(&player_id)
        .await?
        .ok_or_else(|| rejected("no sanction ledger"))?;
    let Some(record) = ledger.record(&sanction_id) else {
        return Err(rejected("no such sanction"));
    };
    if record.status == STATUS_APPEALED {
        let state = ledger.state_at(now);
        return repo.commit(ledger)?.succeeded(state);
    }
    if record.status != STATUS_ACTIVE {
        return Err(rejected("sanction is not active"));
    }
    if record.expires_at_ms != 0 && record.expires_at_ms <= now {
        return Err(rejected("sanction has expired"));
    }
    ledger
        .appealed(sanction_id, appeal, actor, now)
        .map_err(rejected)?;
    let state = ledger.state_at(now);
    repo.publish_events().commit(ledger)?.succeeded(state)
}

async fn handle_revoke(
    ctx: &CausalCommandContext<'_, Sanction>,
    input: RevokeSanctionInput,
) -> Result<PreparedCommand<Succeeded<SanctionState>>, HandlerError> {
    let player_id = require_id("player_id", &input.player_id).map_err(rejected)?;
    let sanction_id = require_id("sanction_id", &input.sanction_id).map_err(rejected)?;
    let reason = clip_reason(&input.reason);
    if reason.is_empty() {
        return Err(rejected("reason must not be empty"));
    }
    let actor = ctx.user_id()?.to_string();
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut ledger = repo
        .get(&player_id)
        .await?
        .ok_or_else(|| rejected("no sanction ledger"))?;
    let Some(record) = ledger.record(&sanction_id) else {
        return Err(rejected("no such sanction"));
    };
    if record.status == STATUS_REVOKED {
        let state = ledger.state_at(now);
        return repo.commit(ledger)?.succeeded(state);
    }
    if record.status != STATUS_ACTIVE && record.status != STATUS_APPEALED {
        return Err(rejected("sanction is not active"));
    }
    ledger
        .revoked(sanction_id, actor, reason, now)
        .map_err(rejected)?;
    let state = ledger.state_at(now);
    repo.publish_events().commit(ledger)?.succeeded(state)
}

async fn handle_expire(
    ctx: &CausalCommandContext<'_, Sanction>,
    input: SanctionPlayerInput,
) -> Result<PreparedCommand<Succeeded<SanctionState>>, HandlerError> {
    let player_id = require_id("player_id", &input.player_id).map_err(rejected)?;
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut ledger = repo
        .get(&player_id)
        .await?
        .ok_or_else(|| rejected("no sanction ledger"))?;
    let expired: Vec<String> = ledger
        .records
        .iter()
        .filter(|record| {
            (record.status == STATUS_ACTIVE || record.status == STATUS_APPEALED)
                && record.expires_at_ms != 0
                && record.expires_at_ms <= now
        })
        .map(|record| record.sanction_id.clone())
        .collect();
    if expired.is_empty() {
        let state = ledger.state_at(now);
        return repo.commit(ledger)?.succeeded(state);
    }
    ledger.expired(expired, now).map_err(rejected)?;
    let state = ledger.state_at(now);
    repo.publish_events().commit(ledger)?.succeeded(state)
}

macro_rules! sanction_command {
    ($name:ident, $command:expr, $input:ty, $roles:expr, $guard:expr, $handler:expr) => {
        struct $name;
        impl<D> PortableCommand<D> for $name
        where
            D: CausalRouteDependencies<Aggregate = Sanction> + Send + Sync + 'static,
        {
            fn install(self, routes: Routes<D>) -> Routes<D> {
                routes
                    .typed_command(
                        typed_command::<$input, Succeeded<SanctionState>>($command).roles($roles),
                    )
                    .shard_by(|input: &$input| input.player_id.clone())
                    .requires(Capability::Clock)
                    .guarded($guard, $handler)
            }
        }
    };
}

sanction_command!(
    Initialize,
    INITIALIZE,
    SanctionPlayerInput,
    [MODERATOR_ROLE, ADMIN_ROLE],
    is_moderator,
    handle_initialize
);
sanction_command!(
    Apply,
    APPLY,
    ApplySanctionInput,
    [MODERATOR_ROLE, ADMIN_ROLE],
    is_moderator,
    handle_apply
);
sanction_command!(
    Appeal,
    APPEAL,
    AppealSanctionInput,
    [PLAYER_ROLE],
    |ctx: &CausalCommandContext<'_, Sanction>| ctx.session().has_role(PLAYER_ROLE),
    handle_appeal
);
sanction_command!(
    Revoke,
    REVOKE,
    RevokeSanctionInput,
    [MODERATOR_ROLE, ADMIN_ROLE],
    is_moderator,
    handle_revoke
);
sanction_command!(
    Expire,
    EXPIRE,
    SanctionPlayerInput,
    [PLAYER_ROLE, MODERATOR_ROLE, ADMIN_ROLE],
    is_player_or_mod,
    handle_expire
);

/// Install every sanction command on service routes.
pub fn install_sanction<D>(routes: Routes<D>) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = Sanction> + Send + Sync + 'static,
{
    routes
        .mount(Initialize)
        .mount(Apply)
        .mount(Appeal)
        .mount(Revoke)
        .mount(Expire)
}

/// Mount every sanction command.
pub fn mount_sanction(cell: AggregateCell<Sanction>) -> AggregateCell<Sanction> {
    cell.mount(Initialize)
        .mount(Apply)
        .mount(Appeal)
        .mount(Revoke)
        .mount(Expire)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_helper_respects_expiry_appeal_and_revoke() {
        let mut ledger = Sanction::default();
        ledger.initialized("p1".into()).unwrap();
        ledger
            .applied(
                SanctionRecord {
                    sanction_id: "s1".into(),
                    kind: KIND_MUTE.into(),
                    status: STATUS_ACTIVE.into(),
                    reason: "spam".into(),
                    actor_id: "mod".into(),
                    started_at_ms: 10,
                    expires_at_ms: 50,
                    appeal: String::new(),
                },
                10,
            )
            .unwrap();
        ledger
            .applied(
                SanctionRecord {
                    sanction_id: "s2".into(),
                    kind: KIND_PERM_BAN.into(),
                    status: STATUS_ACTIVE.into(),
                    reason: "cheat".into(),
                    actor_id: "mod".into(),
                    started_at_ms: 10,
                    expires_at_ms: 0,
                    appeal: String::new(),
                },
                10,
            )
            .unwrap();
        assert_eq!(active_sanctions(ledger.records(), 20).len(), 2);
        assert!(ledger.state_at(20).muted);
        assert!(ledger.state_at(20).banned);
        ledger
            .appealed("s1".into(), "sorry".into(), "p1".into(), 21)
            .unwrap();
        assert_eq!(active_sanctions(ledger.records(), 20).len(), 2);
        ledger
            .revoked("s2".into(), "mod".into(), "appeal granted".into(), 22)
            .unwrap();
        assert!(!ledger.state_at(22).banned);
        ledger.expired(vec!["s1".into()], 50).unwrap();
        assert!(active_sanctions(ledger.records(), 50).is_empty());
        assert_eq!(ledger.trail().len(), 5);
    }
}
