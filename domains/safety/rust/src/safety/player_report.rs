//! Structured player-behavior / anti-cheat reports.
//!
//! One [`PlayerReport`] per `report_id`. An open report with the same
//! reporter, subject, and category is a duplicate.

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
use crate::error::{clip_reason, require_id, EVIDENCE_MAX};
use crate::roles::{ADMIN_ROLE, MODERATOR_ROLE, PLAYER_ROLE};

/// Aggregate type (cell `PlayerReport:{report_id}`).
pub const PLAYER_REPORT: &str = "PlayerReport";
/// File a report.
pub const SUBMIT: &str = "player_report.submit";
/// Resolve a report.
pub const RESOLVE: &str = "player_report.resolve";

/// Waiting for a moderator.
pub const REPORT_OPEN: &str = "open";
/// Upheld.
pub const REPORT_UPHELD: &str = "upheld";
/// Dismissed.
pub const REPORT_DISMISSED: &str = "dismissed";

/// One report.
#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct PlayerReport {
    entity: Entity,
    report_id: String,
    reporter_id: String,
    subject_id: String,
    category: String,
    evidence: Vec<String>,
    details: String,
    status: String,
    resolution: String,
    resolver_id: String,
    submitted_at_ms: u64,
    resolved_at_ms: u64,
}

/// Post-transition report: one `player_reports` read-model row.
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
pub struct PlayerReportState {
    /// Report id.
    pub report_id: String,
    /// Reporter.
    pub reporter_id: String,
    /// Reported player.
    pub subject_id: String,
    /// Category (`chat`, `cheat`, …).
    pub category: String,
    /// Dedup key `reporter:subject:category`.
    pub dedup_key: String,
    /// [`REPORT_OPEN`], [`REPORT_UPHELD`], or [`REPORT_DISMISSED`].
    pub status: String,
    /// Evidence refs JSON.
    pub evidence_json: String,
    /// Resolution notes.
    pub resolution: String,
    /// Resolver.
    pub resolver_id: String,
}

impl From<&PlayerReport> for PlayerReportState {
    fn from(report: &PlayerReport) -> Self {
        Self {
            report_id: report.report_id.clone(),
            reporter_id: report.reporter_id.clone(),
            subject_id: report.subject_id.clone(),
            category: report.category.clone(),
            dedup_key: format!(
                "{}:{}:{}",
                report.reporter_id, report.subject_id, report.category
            ),
            status: report.status.clone(),
            evidence_json: serde_json::to_string(&report.evidence).unwrap_or_else(|_| "[]".into()),
            resolution: report.resolution.clone(),
            resolver_id: report.resolver_id.clone(),
        }
    }
}

impl PlayerReport {
    /// Outward state.
    pub fn state(&self) -> PlayerReportState {
        PlayerReportState::from(self)
    }
}

#[sourced(
    entity,
    aggregate_type = "PlayerReport",
    events = "PlayerReportEvent",
    domain_state = PlayerReportState
)]
impl PlayerReport {
    #[event("player_report.submitted", version = 1, domain)]
    fn submitted(
        &mut self,
        report_id: String,
        reporter_id: String,
        subject_id: String,
        category: String,
        payload_json: String,
        at_ms: u64,
    ) {
        self.entity.set_id(&report_id);
        self.report_id = report_id;
        self.reporter_id = reporter_id;
        self.subject_id = subject_id;
        self.category = category;
        let payload: serde_json::Value =
            serde_json::from_str(&payload_json).unwrap_or(serde_json::json!({}));
        self.evidence = payload
            .get("evidence")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        self.details = payload
            .get("details")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        self.status = REPORT_OPEN.to_string();
        self.submitted_at_ms = at_ms;
    }

    #[event("player_report.resolved", version = 1, domain)]
    fn resolved(&mut self, status: String, resolver_id: String, resolution: String, at_ms: u64) {
        self.status = status;
        self.resolver_id = resolver_id;
        self.resolution = resolution;
        self.resolved_at_ms = at_ms;
    }
}

/// [`SUBMIT`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct SubmitReportInput {
    /// Report id.
    pub report_id: String,
    /// Reported player.
    pub subject_id: String,
    /// Category.
    pub category: String,
    /// Evidence refs.
    pub evidence: Vec<String>,
    /// Free-form details.
    pub details: String,
}

/// [`RESOLVE`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct ResolveReportInput {
    /// Report id.
    pub report_id: String,
    /// [`REPORT_UPHELD`] or [`REPORT_DISMISSED`].
    pub status: String,
    /// Notes.
    pub resolution: String,
}

fn is_player(ctx: &CausalCommandContext<'_, PlayerReport>) -> bool {
    ctx.session().has_role(PLAYER_ROLE)
        || ctx.session().has_role(MODERATOR_ROLE)
        || ctx.session().has_role(ADMIN_ROLE)
}

fn is_moderator(ctx: &CausalCommandContext<'_, PlayerReport>) -> bool {
    ctx.session().has_role(MODERATOR_ROLE) || ctx.session().has_role(ADMIN_ROLE)
}

async fn handle_submit(
    ctx: &CausalCommandContext<'_, PlayerReport>,
    input: SubmitReportInput,
) -> Result<PreparedCommand<Succeeded<PlayerReportState>>, HandlerError> {
    let report_id = require_id("report_id", &input.report_id).map_err(rejected)?;
    let subject_id = require_id("subject_id", &input.subject_id).map_err(rejected)?;
    let category = require_id("category", &input.category).map_err(rejected)?;
    let reporter_id = ctx.user_id()?.to_string();
    if reporter_id == subject_id {
        return Err(rejected("cannot report yourself"));
    }
    if input.evidence.len() > EVIDENCE_MAX {
        return Err(rejected(format!("at most {EVIDENCE_MAX} evidence refs")));
    }
    let mut evidence = Vec::new();
    for item in &input.evidence {
        evidence.push(require_id("evidence", item).map_err(rejected)?);
    }
    let details = clip_reason(&input.details);
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut report = match repo.get(&report_id).await? {
        Some(report) => report,
        None => repo.create(),
    };
    if !report.report_id.is_empty() {
        if report.reporter_id == reporter_id
            && report.subject_id == subject_id
            && report.category == category
        {
            let state = report.state();
            return repo.commit(report)?.succeeded(state);
        }
        return Err(rejected("report already exists"));
    }
    report
        .submitted(
            report_id,
            reporter_id,
            subject_id,
            category,
            serde_json::json!({ "evidence": evidence, "details": details }).to_string(),
            now,
        )
        .map_err(rejected)?;
    let state = report.state();
    repo.publish_events().commit(report)?.succeeded(state)
}

async fn handle_resolve(
    ctx: &CausalCommandContext<'_, PlayerReport>,
    input: ResolveReportInput,
) -> Result<PreparedCommand<Succeeded<PlayerReportState>>, HandlerError> {
    let report_id = require_id("report_id", &input.report_id).map_err(rejected)?;
    let status = match input.status.trim() {
        REPORT_UPHELD => REPORT_UPHELD,
        REPORT_DISMISSED => REPORT_DISMISSED,
        _ => return Err(rejected("status must be upheld or dismissed")),
    };
    let resolution = clip_reason(&input.resolution);
    if resolution.is_empty() {
        return Err(rejected("resolution must not be empty"));
    }
    let resolver = ctx.user_id()?.to_string();
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut report = repo
        .get(&report_id)
        .await?
        .ok_or_else(|| rejected("no report"))?;
    if report.status == status {
        let state = report.state();
        return repo.commit(report)?.succeeded(state);
    }
    if report.status != REPORT_OPEN {
        return Err(rejected("report is already resolved"));
    }
    report
        .resolved(status.to_string(), resolver, resolution, now)
        .map_err(rejected)?;
    let state = report.state();
    repo.publish_events().commit(report)?.succeeded(state)
}

macro_rules! report_command {
    ($name:ident, $command:expr, $input:ty, $roles:expr, $guard:expr, $handler:expr) => {
        struct $name;
        impl<D> PortableCommand<D> for $name
        where
            D: CausalRouteDependencies<Aggregate = PlayerReport> + Send + Sync + 'static,
        {
            fn install(self, routes: Routes<D>) -> Routes<D> {
                routes
                    .typed_command(
                        typed_command::<$input, Succeeded<PlayerReportState>>($command)
                            .roles($roles),
                    )
                    .shard_by(|input: &$input| input.report_id.clone())
                    .requires(Capability::Clock)
                    .guarded($guard, $handler)
            }
        }
    };
}

report_command!(
    Submit,
    SUBMIT,
    SubmitReportInput,
    [PLAYER_ROLE, MODERATOR_ROLE, ADMIN_ROLE],
    is_player,
    handle_submit
);
report_command!(
    Resolve,
    RESOLVE,
    ResolveReportInput,
    [MODERATOR_ROLE, ADMIN_ROLE],
    is_moderator,
    handle_resolve
);

/// Install every player-report command on service routes.
pub fn install_player_report<D>(routes: Routes<D>) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = PlayerReport> + Send + Sync + 'static,
{
    routes.mount(Submit).mount(Resolve)
}

/// Mount every player-report command.
pub fn mount_player_report(cell: AggregateCell<PlayerReport>) -> AggregateCell<PlayerReport> {
    cell.mount(Submit).mount(Resolve)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn submit_and_resolve_keep_status() {
        let mut report = PlayerReport::default();
        report
            .submitted(
                "r1".into(),
                "p1".into(),
                "p2".into(),
                "cheat".into(),
                "{\"evidence\":[\"replay-1\"],\"details\":\"speed\"}".into(),
                1,
            )
            .unwrap();
        assert_eq!(report.state().status, REPORT_OPEN);
        assert_eq!(report.state().dedup_key, "p1:p2:cheat");
        report
            .resolved(REPORT_UPHELD.into(), "mod".into(), "confirmed".into(), 2)
            .unwrap();
        assert_eq!(report.state().status, REPORT_UPHELD);
    }
}
