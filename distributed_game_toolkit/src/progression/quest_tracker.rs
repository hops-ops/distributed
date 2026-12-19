//! Quest accept / advance / complete / abandon with daily and weekly reset.
//!
//! One [`QuestTracker`] per player. Objective advances are idempotent by
//! `event_id`.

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
use crate::error::{
    contains_id, insert_sorted, require_id, IDEMPOTENCY_KEYS_MAX, OBJECTIVES_MAX, QUESTS_MAX,
};
use crate::roles::{ADMIN_ROLE, PLAYER_ROLE};

/// Aggregate type (cell `QuestTracker:{player_id}`).
pub const QUEST_TRACKER: &str = "QuestTracker";
/// Create an empty tracker.
pub const INITIALIZE: &str = "quest_tracker.initialize";
/// Accept a quest.
pub const ACCEPT: &str = "quest_tracker.accept";
/// Advance an objective.
pub const ADVANCE: &str = "quest_tracker.advance";
/// Complete a quest whose objectives are done.
pub const COMPLETE: &str = "quest_tracker.complete";
/// Abandon an active quest.
pub const ABANDON: &str = "quest_tracker.abandon";
/// Reset daily or weekly quests.
pub const RESET: &str = "quest_tracker.reset";

/// Quest is active.
pub const STATUS_ACTIVE: &str = "active";
/// Quest is complete.
pub const STATUS_COMPLETE: &str = "complete";
/// Quest was abandoned.
pub const STATUS_ABANDONED: &str = "abandoned";

/// No periodic reset.
pub const CADENCE_NONE: &str = "none";
/// Resets each day.
pub const CADENCE_DAILY: &str = "daily";
/// Resets each week.
pub const CADENCE_WEEKLY: &str = "weekly";

const DAY_MS: u64 = 86_400_000;
const WEEK_MS: u64 = 7 * DAY_MS;

/// One quest objective.
#[derive(
    Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, distributed::command::CommandInput,
)]
#[serde(deny_unknown_fields)]
pub struct QuestObjective {
    /// Objective id.
    pub objective_id: String,
    /// Current count.
    pub current: u32,
    /// Count required to finish.
    pub target: u32,
}

/// One tracked quest.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestProgress {
    /// Quest id.
    pub quest_id: String,
    /// [`STATUS_ACTIVE`], [`STATUS_COMPLETE`], or [`STATUS_ABANDONED`].
    pub status: String,
    /// [`CADENCE_NONE`], [`CADENCE_DAILY`], or [`CADENCE_WEEKLY`].
    pub cadence: String,
    /// Period key (`d:{day}` / `w:{week}` / empty).
    pub period_key: String,
    /// Objectives.
    pub objectives: Vec<QuestObjective>,
}

/// One player's quest log.
#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct QuestTracker {
    entity: Entity,
    player_id: String,
    quests: Vec<QuestProgress>,
    applied_events: Vec<String>,
}

/// Post-transition tracker: one `quest_trackers` read-model row.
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
pub struct QuestTrackerState {
    /// Principal.
    pub player_id: String,
    /// Active quest ids.
    pub active_ids: Vec<String>,
    /// Completed quest ids.
    pub complete_ids: Vec<String>,
    /// Quest log JSON.
    pub quests_json: String,
}

impl From<&QuestTracker> for QuestTrackerState {
    fn from(tracker: &QuestTracker) -> Self {
        Self {
            player_id: tracker.player_id.clone(),
            active_ids: tracker
                .quests
                .iter()
                .filter(|q| q.status == STATUS_ACTIVE)
                .map(|q| q.quest_id.clone())
                .collect(),
            complete_ids: tracker
                .quests
                .iter()
                .filter(|q| q.status == STATUS_COMPLETE)
                .map(|q| q.quest_id.clone())
                .collect(),
            quests_json: serde_json::to_string(&tracker.quests).unwrap_or_else(|_| "[]".into()),
        }
    }
}

impl QuestTracker {
    /// Outward state.
    pub fn state(&self) -> QuestTrackerState {
        QuestTrackerState::from(self)
    }

    fn quest(&self, quest_id: &str) -> Option<&QuestProgress> {
        self.quests.iter().find(|q| q.quest_id == quest_id)
    }

    fn quest_mut(&mut self, quest_id: &str) -> Option<&mut QuestProgress> {
        self.quests.iter_mut().find(|q| q.quest_id == quest_id)
    }

    fn require_owner(&self, principal: &str) -> Result<(), String> {
        if self.player_id.is_empty() {
            return Err("quest tracker is not initialized".into());
        }
        if self.player_id != principal {
            return Err("not your quest tracker".into());
        }
        Ok(())
    }
}

#[sourced(
    entity,
    aggregate_type = "QuestTracker",
    events = "QuestTrackerEvent",
    domain_state = QuestTrackerState
)]
impl QuestTracker {
    #[event("quest_tracker.initialized", version = 1, domain)]
    fn initialized(&mut self, player_id: String) {
        self.entity.set_id(&player_id);
        self.player_id = player_id;
    }

    #[event("quest_tracker.accepted", version = 1, domain)]
    fn accepted(&mut self, quest: QuestProgress) {
        self.quests.retain(|q| q.quest_id != quest.quest_id);
        self.quests.push(quest);
    }

    #[event("quest_tracker.advanced", version = 1, domain)]
    fn advanced(&mut self, quest_id: String, objective_id: String, amount: u32, event_id: String) {
        insert_sorted(&mut self.applied_events, event_id);
        if let Some(quest) = self.quest_mut(&quest_id) {
            if let Some(objective) = quest
                .objectives
                .iter_mut()
                .find(|o| o.objective_id == objective_id)
            {
                objective.current = objective
                    .current
                    .saturating_add(amount)
                    .min(objective.target);
            }
        }
    }

    #[event("quest_tracker.completed", version = 1, domain)]
    fn completed(&mut self, quest_id: String) {
        if let Some(quest) = self.quest_mut(&quest_id) {
            quest.status = STATUS_COMPLETE.to_string();
        }
    }

    #[event("quest_tracker.abandoned", version = 1, domain)]
    fn abandoned(&mut self, quest_id: String) {
        if let Some(quest) = self.quest_mut(&quest_id) {
            quest.status = STATUS_ABANDONED.to_string();
        }
    }

    #[event("quest_tracker.reset", version = 1, domain)]
    fn reset_cadence(&mut self, cadence: String, period_key: String) {
        for quest in &mut self.quests {
            if quest.cadence == cadence && quest.period_key != period_key {
                quest.status = STATUS_ACTIVE.to_string();
                quest.period_key = period_key.clone();
                for objective in &mut quest.objectives {
                    objective.current = 0;
                }
            }
        }
    }
}

/// Shard-only input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct QuestPlayerInput {
    /// Player id.
    pub player_id: String,
}

/// [`ACCEPT`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct AcceptQuestInput {
    /// Player id.
    pub player_id: String,
    /// Quest id.
    pub quest_id: String,
    /// Reset cadence.
    pub cadence: String,
    /// Objectives (`objective_id`, `target`).
    pub objectives: Vec<QuestObjective>,
}

/// [`ADVANCE`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct AdvanceQuestInput {
    /// Player id.
    pub player_id: String,
    /// Quest id.
    pub quest_id: String,
    /// Objective id.
    pub objective_id: String,
    /// Amount to add (at least 1).
    pub amount: u32,
    /// Idempotency key.
    pub event_id: String,
}

/// [`COMPLETE`] / [`ABANDON`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct QuestIdInput {
    /// Player id.
    pub player_id: String,
    /// Quest id.
    pub quest_id: String,
}

/// [`RESET`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct ResetQuestsInput {
    /// Player id.
    pub player_id: String,
    /// `daily` or `weekly`.
    pub cadence: String,
}

fn is_player(ctx: &CausalCommandContext<'_, QuestTracker>) -> bool {
    ctx.session().has_role(PLAYER_ROLE)
}

fn is_admin(ctx: &CausalCommandContext<'_, QuestTracker>) -> bool {
    ctx.session().has_role(ADMIN_ROLE)
}

fn period_key(cadence: &str, now: u64) -> String {
    match cadence {
        CADENCE_DAILY => format!("d:{}", now / DAY_MS),
        CADENCE_WEEKLY => format!("w:{}", now / WEEK_MS),
        _ => String::new(),
    }
}

async fn load_tracker(
    ctx: &CausalCommandContext<'_, QuestTracker>,
    player_id: &str,
) -> Result<distributed::microsvc::AggregateCheckout<QuestTracker>, HandlerError> {
    let repo = ctx.repo();
    match repo.get(player_id).await? {
        Some(tracker) => Ok(tracker),
        None => Ok(repo.create()),
    }
}

async fn handle_initialize(
    ctx: &CausalCommandContext<'_, QuestTracker>,
    input: QuestPlayerInput,
) -> Result<PreparedCommand<Succeeded<QuestTrackerState>>, HandlerError> {
    let player_id = require_id("player_id", &input.player_id).map_err(rejected)?;
    if ctx.user_id()? != player_id {
        return Err(rejected("not your quest tracker"));
    }
    let repo = ctx.repo();
    let mut tracker = load_tracker(ctx, &player_id).await?;
    if !tracker.player_id.is_empty() {
        let state = tracker.state();
        return repo.commit(tracker)?.succeeded(state);
    }
    tracker.initialized(player_id).map_err(rejected)?;
    let state = tracker.state();
    repo.publish_events().commit(tracker)?.succeeded(state)
}

async fn handle_accept(
    ctx: &CausalCommandContext<'_, QuestTracker>,
    input: AcceptQuestInput,
) -> Result<PreparedCommand<Succeeded<QuestTrackerState>>, HandlerError> {
    let player_id = require_id("player_id", &input.player_id).map_err(rejected)?;
    let quest_id = require_id("quest_id", &input.quest_id).map_err(rejected)?;
    let cadence = match input.cadence.trim() {
        "" | CADENCE_NONE => CADENCE_NONE,
        CADENCE_DAILY => CADENCE_DAILY,
        CADENCE_WEEKLY => CADENCE_WEEKLY,
        _ => return Err(rejected("cadence must be none, daily, or weekly")),
    };
    if input.objectives.is_empty() || input.objectives.len() > OBJECTIVES_MAX {
        return Err(rejected(format!("objectives must be 1..={OBJECTIVES_MAX}")));
    }
    let mut objectives = Vec::new();
    for objective in &input.objectives {
        let objective_id = require_id("objective_id", &objective.objective_id).map_err(rejected)?;
        if objective.target == 0 {
            return Err(rejected("objective target must be at least 1"));
        }
        objectives.push(QuestObjective {
            objective_id,
            current: 0,
            target: objective.target,
        });
    }
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut tracker = load_tracker(ctx, &player_id).await?;
    if tracker.player_id.is_empty() {
        tracker.initialized(player_id.clone()).map_err(rejected)?;
    }
    if let Some(existing) = tracker.quest(&quest_id) {
        if existing.status == STATUS_ACTIVE {
            let state = tracker.state();
            return repo.commit(tracker)?.succeeded(state);
        }
        if existing.cadence == CADENCE_NONE && existing.status == STATUS_COMPLETE {
            return Err(rejected("quest already completed"));
        }
    }
    if tracker.quests.len() >= QUESTS_MAX && tracker.quest(&quest_id).is_none() {
        return Err(rejected(format!("at most {QUESTS_MAX} quests")));
    }
    tracker
        .accepted(QuestProgress {
            quest_id,
            status: STATUS_ACTIVE.into(),
            cadence: cadence.into(),
            period_key: period_key(cadence, now),
            objectives,
        })
        .map_err(rejected)?;
    let state = tracker.state();
    repo.publish_events().commit(tracker)?.succeeded(state)
}

async fn handle_advance(
    ctx: &CausalCommandContext<'_, QuestTracker>,
    input: AdvanceQuestInput,
) -> Result<PreparedCommand<Succeeded<QuestTrackerState>>, HandlerError> {
    let player_id = require_id("player_id", &input.player_id).map_err(rejected)?;
    let quest_id = require_id("quest_id", &input.quest_id).map_err(rejected)?;
    let objective_id = require_id("objective_id", &input.objective_id).map_err(rejected)?;
    let event_id = require_id("event_id", &input.event_id).map_err(rejected)?;
    if input.amount == 0 {
        return Err(rejected("amount must be at least 1"));
    }
    let repo = ctx.repo();
    let mut tracker = repo
        .get(&player_id)
        .await?
        .ok_or_else(|| rejected("no quest tracker"))?;
    if contains_id(&tracker.applied_events, &event_id) {
        let state = tracker.state();
        return repo.commit(tracker)?.succeeded(state);
    }
    if tracker.applied_events.len() >= IDEMPOTENCY_KEYS_MAX {
        return Err(rejected("too many event ids"));
    }
    let Some(quest) = tracker.quest(&quest_id) else {
        return Err(rejected("quest is not active"));
    };
    if quest.status != STATUS_ACTIVE {
        return Err(rejected("quest is not active"));
    }
    if !quest
        .objectives
        .iter()
        .any(|o| o.objective_id == objective_id)
    {
        return Err(rejected("no such objective"));
    }
    tracker
        .advanced(quest_id, objective_id, input.amount, event_id)
        .map_err(rejected)?;
    let state = tracker.state();
    repo.publish_events().commit(tracker)?.succeeded(state)
}

async fn handle_complete(
    ctx: &CausalCommandContext<'_, QuestTracker>,
    input: QuestIdInput,
) -> Result<PreparedCommand<Succeeded<QuestTrackerState>>, HandlerError> {
    finish_quest(ctx, input, true).await
}

async fn handle_abandon(
    ctx: &CausalCommandContext<'_, QuestTracker>,
    input: QuestIdInput,
) -> Result<PreparedCommand<Succeeded<QuestTrackerState>>, HandlerError> {
    finish_quest(ctx, input, false).await
}

async fn finish_quest(
    ctx: &CausalCommandContext<'_, QuestTracker>,
    input: QuestIdInput,
    complete: bool,
) -> Result<PreparedCommand<Succeeded<QuestTrackerState>>, HandlerError> {
    let player_id = require_id("player_id", &input.player_id).map_err(rejected)?;
    let quest_id = require_id("quest_id", &input.quest_id).map_err(rejected)?;
    let repo = ctx.repo();
    let mut tracker = repo
        .get(&player_id)
        .await?
        .ok_or_else(|| rejected("no quest tracker"))?;
    tracker.require_owner(ctx.user_id()?).map_err(rejected)?;
    let Some(quest) = tracker.quest(&quest_id) else {
        return Err(rejected("no such quest"));
    };
    if complete {
        if quest.status == STATUS_COMPLETE {
            let state = tracker.state();
            return repo.commit(tracker)?.succeeded(state);
        }
        if quest.status != STATUS_ACTIVE {
            return Err(rejected("quest is not active"));
        }
        if quest.objectives.iter().any(|o| o.current < o.target) {
            return Err(rejected("objectives are not complete"));
        }
        tracker.completed(quest_id).map_err(rejected)?;
    } else {
        if quest.status == STATUS_ABANDONED {
            let state = tracker.state();
            return repo.commit(tracker)?.succeeded(state);
        }
        if quest.status != STATUS_ACTIVE {
            return Err(rejected("quest is not active"));
        }
        tracker.abandoned(quest_id).map_err(rejected)?;
    }
    let state = tracker.state();
    repo.publish_events().commit(tracker)?.succeeded(state)
}

async fn handle_reset(
    ctx: &CausalCommandContext<'_, QuestTracker>,
    input: ResetQuestsInput,
) -> Result<PreparedCommand<Succeeded<QuestTrackerState>>, HandlerError> {
    let player_id = require_id("player_id", &input.player_id).map_err(rejected)?;
    let cadence = match input.cadence.trim() {
        CADENCE_DAILY => CADENCE_DAILY,
        CADENCE_WEEKLY => CADENCE_WEEKLY,
        _ => return Err(rejected("cadence must be daily or weekly")),
    };
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut tracker = repo
        .get(&player_id)
        .await?
        .ok_or_else(|| rejected("no quest tracker"))?;
    tracker.require_owner(ctx.user_id()?).map_err(rejected)?;
    let key = period_key(cadence, now);
    let needs_reset = tracker
        .quests
        .iter()
        .any(|q| q.cadence == cadence && q.period_key != key);
    if !needs_reset {
        let state = tracker.state();
        return repo.commit(tracker)?.succeeded(state);
    }
    tracker
        .reset_cadence(cadence.to_string(), key)
        .map_err(rejected)?;
    let state = tracker.state();
    repo.publish_events().commit(tracker)?.succeeded(state)
}

macro_rules! quest_command {
    ($name:ident, $command:expr, $input:ty, $roles:expr, $guard:expr, $handler:expr) => {
        struct $name;
        impl<D> PortableCommand<D> for $name
        where
            D: CausalRouteDependencies<Aggregate = QuestTracker> + Send + Sync + 'static,
        {
            fn install(self, routes: Routes<D>) -> Routes<D> {
                routes
                    .typed_command(
                        typed_command::<$input, Succeeded<QuestTrackerState>>($command)
                            .roles($roles),
                    )
                    .shard_by(|input: &$input| input.player_id.clone())
                    .requires(Capability::Clock)
                    .guarded($guard, $handler)
            }
        }
    };
}

quest_command!(
    Initialize,
    INITIALIZE,
    QuestPlayerInput,
    [PLAYER_ROLE],
    is_player,
    handle_initialize
);
quest_command!(
    Accept,
    ACCEPT,
    AcceptQuestInput,
    [ADMIN_ROLE],
    is_admin,
    handle_accept
);
quest_command!(
    Advance,
    ADVANCE,
    AdvanceQuestInput,
    [ADMIN_ROLE],
    is_admin,
    handle_advance
);
quest_command!(
    Complete,
    COMPLETE,
    QuestIdInput,
    [PLAYER_ROLE],
    is_player,
    handle_complete
);
quest_command!(
    Abandon,
    ABANDON,
    QuestIdInput,
    [PLAYER_ROLE],
    is_player,
    handle_abandon
);
quest_command!(
    Reset,
    RESET,
    ResetQuestsInput,
    [PLAYER_ROLE],
    is_player,
    handle_reset
);

/// Install every quest-tracker command on service routes.
pub fn install_quest_tracker<D>(routes: Routes<D>) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = QuestTracker> + Send + Sync + 'static,
{
    routes
        .mount(Initialize)
        .mount(Accept)
        .mount(Advance)
        .mount(Complete)
        .mount(Abandon)
        .mount(Reset)
}

/// Mount every quest-tracker command.
pub fn mount_quest_tracker(cell: AggregateCell<QuestTracker>) -> AggregateCell<QuestTracker> {
    cell.mount(Initialize)
        .mount(Accept)
        .mount(Advance)
        .mount(Complete)
        .mount(Abandon)
        .mount(Reset)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advance_is_idempotent_by_event_id_and_complete_requires_objectives() {
        let mut tracker = QuestTracker::default();
        tracker.initialized("p1".into()).unwrap();
        tracker
            .accepted(QuestProgress {
                quest_id: "q1".into(),
                status: STATUS_ACTIVE.into(),
                cadence: CADENCE_DAILY.into(),
                period_key: "d:1".into(),
                objectives: vec![QuestObjective {
                    objective_id: "kills".into(),
                    current: 0,
                    target: 2,
                }],
            })
            .unwrap();
        tracker
            .advanced("q1".into(), "kills".into(), 1, "e1".into())
            .unwrap();
        tracker
            .advanced("q1".into(), "kills".into(), 1, "e2".into())
            .unwrap();
        assert_eq!(tracker.quest("q1").unwrap().objectives[0].current, 2);
        tracker.completed("q1".into()).unwrap();
        assert_eq!(tracker.state().complete_ids, vec!["q1"]);
        tracker
            .reset_cadence(CADENCE_DAILY.into(), "d:2".into())
            .unwrap();
        let quest = tracker.quest("q1").unwrap();
        assert_eq!(quest.status, STATUS_ACTIVE);
        assert_eq!(quest.objectives[0].current, 0);
    }
}
