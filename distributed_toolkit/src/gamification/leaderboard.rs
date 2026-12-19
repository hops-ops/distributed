//! Rolling community leaderboards: 7-day, 30-day, and all-time.

use std::collections::{BTreeMap, BTreeSet};

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use crate::error::{require_nonempty, ToolkitError, ToolkitResult};

const DAY_MS: i64 = 86_400_000;
const WINDOW_7D_MS: i64 = 7 * DAY_MS;
const WINDOW_30D_MS: i64 = 30 * DAY_MS;

/// Ranking window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeaderboardWindow {
    Last7Days,
    Last30Days,
    AllTime,
}

/// One ranked row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RankedMember {
    pub rank: u32,
    pub subject_id: String,
    pub points: i64,
}

/// One scored award retained for rolling windows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScoreEvent {
    pub source_event_id: String,
    pub subject_id: String,
    pub delta: i64,
    pub at_ms: i64,
}

/// Public leaderboard state: current ranks for each window.
///
/// `score_events` lets a query recompute rolling windows against a trusted
/// clock. `rankings_*` are the windows as of `as_of_ms`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct CommunityLeaderboardState {
    pub org_id: String,
    pub as_of_ms: i64,
    pub score_events: Vec<ScoreEvent>,
    pub all_time: Vec<RankedMember>,
    pub rankings_7d: Vec<RankedMember>,
    pub rankings_30d: Vec<RankedMember>,
    pub rankings_all_time: Vec<RankedMember>,
}

/// Per-organization community point rankings.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "org_id")]
pub struct CommunityLeaderboard {
    #[serde(skip, default)]
    pub entity: Entity,
    pub org_id: String,
    pub all_time: BTreeMap<String, i64>,
    pub events: Vec<ScoreEvent>,
    pub applied: BTreeSet<String>,
    pub as_of_ms: i64,
}

impl CommunityLeaderboard {
    pub fn is_created(&self) -> bool {
        !self.org_id.is_empty()
    }

    pub fn rankings(&self, window: LeaderboardWindow, now_ms: i64) -> Vec<RankedMember> {
        let mut totals: BTreeMap<String, i64> = BTreeMap::new();
        match window {
            LeaderboardWindow::AllTime => {
                totals = self.all_time.clone();
            }
            LeaderboardWindow::Last7Days | LeaderboardWindow::Last30Days => {
                let span = match window {
                    LeaderboardWindow::Last7Days => WINDOW_7D_MS,
                    LeaderboardWindow::Last30Days => WINDOW_30D_MS,
                    LeaderboardWindow::AllTime => 0,
                };
                let cutoff = now_ms.saturating_sub(span);
                for event in &self.events {
                    if event.at_ms > cutoff && event.at_ms <= now_ms {
                        *totals.entry(event.subject_id.clone()).or_insert(0) += event.delta;
                    }
                }
            }
        }
        rank_totals(totals)
    }
}

fn rank_totals(totals: BTreeMap<String, i64>) -> Vec<RankedMember> {
    let mut rows: Vec<(String, i64)> = totals
        .into_iter()
        .filter(|(_, points)| *points > 0)
        .collect();
    rows.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));
    rows.into_iter()
        .enumerate()
        .map(|(index, (subject_id, points))| RankedMember {
            rank: (index as u32) + 1,
            subject_id,
            points,
        })
        .collect()
}

impl From<&CommunityLeaderboard> for CommunityLeaderboardState {
    fn from(board: &CommunityLeaderboard) -> Self {
        Self {
            org_id: board.org_id.clone(),
            as_of_ms: board.as_of_ms,
            score_events: board.events.clone(),
            all_time: board.rankings(LeaderboardWindow::AllTime, board.as_of_ms),
            rankings_7d: board.rankings(LeaderboardWindow::Last7Days, board.as_of_ms),
            rankings_30d: board.rankings(LeaderboardWindow::Last30Days, board.as_of_ms),
            rankings_all_time: board.rankings(LeaderboardWindow::AllTime, board.as_of_ms),
        }
    }
}

impl CommunityLeaderboardState {
    /// Recompute a rolling window at `now_ms` from retained score events.
    pub fn rankings_at(&self, window: LeaderboardWindow, now_ms: i64) -> Vec<RankedMember> {
        match window {
            LeaderboardWindow::AllTime => self.all_time.clone(),
            LeaderboardWindow::Last7Days | LeaderboardWindow::Last30Days => {
                let span = match window {
                    LeaderboardWindow::Last7Days => WINDOW_7D_MS,
                    LeaderboardWindow::Last30Days => WINDOW_30D_MS,
                    LeaderboardWindow::AllTime => 0,
                };
                let cutoff = now_ms.saturating_sub(span);
                let mut totals: BTreeMap<String, i64> = BTreeMap::new();
                for event in &self.score_events {
                    if event.at_ms > cutoff && event.at_ms <= now_ms {
                        *totals.entry(event.subject_id.clone()).or_insert(0) += event.delta;
                    }
                }
                rank_totals(totals)
            }
        }
    }
}

#[sourced(
    entity,
    events = "CommunityLeaderboardEvent",
    aggregate_type = "toolkit.community_leaderboard",
    domain_state = CommunityLeaderboardState,
)]
impl CommunityLeaderboard {
    pub fn open(&mut self, org_id: impl Into<String>) -> ToolkitResult<()> {
        if self.is_created() {
            return Err(ToolkitError::rejected("leaderboard already exists"));
        }
        let org_id = require_nonempty(&org_id.into(), "org_id")?;
        self.record_opened(org_id)?;
        Ok(())
    }

    #[event("toolkit.community_leaderboard.opened", version = 1, domain)]
    fn record_opened(&mut self, org_id: String) {
        self.entity.set_id(&org_id);
        self.org_id = org_id;
        self.all_time = BTreeMap::new();
        self.events = Vec::new();
        self.applied = BTreeSet::new();
        self.as_of_ms = 0;
    }

    pub fn record_points(
        &mut self,
        subject_id: impl Into<String>,
        source_event_id: impl Into<String>,
        delta: i64,
        at_ms: i64,
    ) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("leaderboard not found"));
        }
        let subject_id = require_nonempty(&subject_id.into(), "subject_id")?;
        let source_event_id = require_nonempty(&source_event_id.into(), "source_event_id")?;
        if delta == 0 {
            return Err(ToolkitError::rejected("delta must not be 0"));
        }
        if at_ms < 0 {
            return Err(ToolkitError::rejected("timestamp is before Unix epoch"));
        }
        if self.applied.contains(&source_event_id) {
            return Ok(());
        }
        self.record_points_recorded(subject_id, source_event_id, delta, at_ms)?;
        Ok(())
    }

    #[event("toolkit.community_leaderboard.points_recorded", version = 1, domain)]
    fn record_points_recorded(
        &mut self,
        subject_id: String,
        source_event_id: String,
        delta: i64,
        at_ms: i64,
    ) {
        self.applied.insert(source_event_id.clone());
        *self.all_time.entry(subject_id.clone()).or_insert(0) += delta;
        self.events.push(ScoreEvent {
            source_event_id,
            subject_id,
            delta,
            at_ms,
        });
        self.as_of_ms = self.as_of_ms.max(at_ms);
        let cutoff = self.as_of_ms.saturating_sub(WINDOW_30D_MS);
        self.events.retain(|event| event.at_ms > cutoff);
    }

    pub fn revoke_points(
        &mut self,
        subject_id: impl Into<String>,
        source_event_id: impl Into<String>,
        amount: i64,
        at_ms: i64,
    ) -> ToolkitResult<()> {
        if amount <= 0 {
            return Err(ToolkitError::rejected("revoke amount must be positive"));
        }
        if !self.is_created() {
            return Err(ToolkitError::rejected("leaderboard not found"));
        }
        let subject_id = subject_id.into();
        let source_event_id = require_nonempty(&source_event_id.into(), "source_event_id")?;
        if self.applied.contains(&source_event_id) {
            return Ok(());
        }
        self.record_points_revoked(subject_id, source_event_id, amount, at_ms)?;
        Ok(())
    }

    /// Advance rolling windows to `now_ms` without requiring new scores.
    pub fn refresh(&mut self, now_ms: i64) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("leaderboard not found"));
        }
        if now_ms < 0 {
            return Err(ToolkitError::rejected("timestamp is before Unix epoch"));
        }
        if now_ms <= self.as_of_ms {
            return Ok(());
        }
        self.record_refreshed(now_ms)?;
        Ok(())
    }

    #[event("toolkit.community_leaderboard.refreshed", version = 1, domain)]
    fn record_refreshed(&mut self, now_ms: i64) {
        self.as_of_ms = now_ms;
        let cutoff = self.as_of_ms.saturating_sub(WINDOW_30D_MS);
        self.events.retain(|event| event.at_ms > cutoff);
    }

    #[event("toolkit.community_leaderboard.points_revoked", version = 1, domain)]
    fn record_points_revoked(
        &mut self,
        subject_id: String,
        source_event_id: String,
        amount: i64,
        at_ms: i64,
    ) {
        self.applied.insert(source_event_id.clone());
        let entry = self.all_time.entry(subject_id.clone()).or_insert(0);
        *entry = (*entry - amount).max(0);
        self.events.push(ScoreEvent {
            source_event_id,
            subject_id,
            delta: -amount,
            at_ms,
        });
        self.as_of_ms = self.as_of_ms.max(at_ms);
        let cutoff = self.as_of_ms.saturating_sub(WINDOW_30D_MS);
        self.events.retain(|event| event.at_ms > cutoff);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_drop_scores_outside_seven_and_thirty_days() {
        let mut board = CommunityLeaderboard::default();
        board.open("org-1").unwrap();
        let day = DAY_MS;
        board.record_points("alice", "a-old", 50, 0).unwrap();
        board
            .record_points("alice", "a-recent", 10, day * 28)
            .unwrap();
        board.record_points("bob", "b-now", 20, day * 29).unwrap();
        board.record_points("alice", "a-now", 5, day * 29).unwrap();

        let now = day * 31;
        let week = board.rankings(LeaderboardWindow::Last7Days, now);
        assert_eq!(week[0].subject_id, "bob");
        assert_eq!(week[0].points, 20);
        assert_eq!(week[1].subject_id, "alice");
        assert_eq!(week[1].points, 15);

        let month = board.rankings(LeaderboardWindow::Last30Days, now);
        let alice_month = month.iter().find(|row| row.subject_id == "alice").unwrap();
        assert_eq!(alice_month.points, 15);

        let all = board.rankings(LeaderboardWindow::AllTime, now);
        assert_eq!(all[0].subject_id, "alice");
        assert_eq!(all[0].points, 65);
        assert_eq!(all[0].rank, 1);
        assert_eq!(all[1].rank, 2);
    }

    #[test]
    fn record_points_is_idempotent() {
        let mut board = CommunityLeaderboard::default();
        board.open("org-1").unwrap();
        board.record_points("alice", "evt-1", 10, 1).unwrap();
        let version = board.entity.version();
        board.record_points("alice", "evt-1", 10, 1).unwrap();
        assert_eq!(board.entity.version(), version);
        assert_eq!(board.all_time["alice"], 10);
    }

    #[test]
    fn refresh_expires_rolling_windows_after_a_quiet_period() {
        let mut board = CommunityLeaderboard::default();
        board.open("org-1").unwrap();
        board.record_points("alice", "evt-1", 10, 0).unwrap();
        let snapshot = CommunityLeaderboardState::from(&board);
        assert_eq!(snapshot.rankings_7d[0].points, 10);

        let later = DAY_MS * 31;
        assert!(board
            .rankings(LeaderboardWindow::Last7Days, later)
            .is_empty());
        board.refresh(later).unwrap();
        let refreshed = CommunityLeaderboardState::from(&board);
        assert!(refreshed.rankings_7d.is_empty());
        assert!(refreshed.rankings_30d.is_empty());
        assert_eq!(refreshed.rankings_all_time[0].points, 10);
        assert!(refreshed
            .rankings_at(LeaderboardWindow::Last7Days, later)
            .is_empty());
        board.refresh(later).unwrap();
    }
}
