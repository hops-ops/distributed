//! Daily or weekly activity streaks with grace periods and freezes.

use std::collections::BTreeSet;

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use crate::error::{require_nonempty, ToolkitError, ToolkitResult};

const DAY_MS: i64 = 86_400_000;

/// How streak periods are counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum StreakCadence {
    #[default]
    Daily,
    Weekly,
}

/// Public streak state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct StreakState {
    pub streak_id: String,
    pub org_id: String,
    pub subject_id: String,
    pub cadence: String,
    pub current: u32,
    pub longest: u32,
    pub last_period: Option<i64>,
    pub grace_periods: u32,
    pub freeze_tokens: u32,
    pub freeze_armed: bool,
}

/// Activity streak for one subject in one organization.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "streak_id")]
pub struct Streak {
    #[serde(skip, default)]
    pub entity: Entity,
    pub streak_id: String,
    pub org_id: String,
    pub subject_id: String,
    pub cadence: StreakCadence,
    pub current: u32,
    pub longest: u32,
    pub last_period: Option<i64>,
    pub grace_periods: u32,
    pub freeze_tokens: u32,
    pub freeze_armed: bool,
    pub milestones: Vec<u32>,
    pub reached_milestones: BTreeSet<u32>,
    pub applied_activity: BTreeSet<String>,
}

impl From<&Streak> for StreakState {
    fn from(streak: &Streak) -> Self {
        Self {
            streak_id: streak.streak_id.clone(),
            org_id: streak.org_id.clone(),
            subject_id: streak.subject_id.clone(),
            cadence: match streak.cadence {
                StreakCadence::Daily => "daily".into(),
                StreakCadence::Weekly => "weekly".into(),
            },
            current: streak.current,
            longest: streak.longest,
            last_period: streak.last_period,
            grace_periods: streak.grace_periods,
            freeze_tokens: streak.freeze_tokens,
            freeze_armed: streak.freeze_armed,
        }
    }
}

impl Streak {
    pub fn is_created(&self) -> bool {
        !self.streak_id.is_empty()
    }

    /// UTC day index, or Monday-aligned week index.
    pub fn period_of(cadence: StreakCadence, at_ms: i64) -> i64 {
        let days = at_ms.div_euclid(DAY_MS);
        match cadence {
            StreakCadence::Daily => days,
            // Unix epoch was Thursday; adding 3 aligns weeks to Monday.
            StreakCadence::Weekly => (days + 3).div_euclid(7),
        }
    }
}

#[sourced(
    entity,
    events = "StreakEvent",
    aggregate_type = "toolkit.streak",
    domain_state = StreakState,
)]
#[allow(clippy::too_many_arguments)]
impl Streak {
    #[allow(clippy::too_many_arguments)]
    pub fn open(
        &mut self,
        streak_id: impl Into<String>,
        org_id: impl Into<String>,
        subject_id: impl Into<String>,
        cadence: StreakCadence,
        grace_periods: u32,
        freeze_tokens: u32,
        milestones: Vec<u32>,
    ) -> ToolkitResult<()> {
        if self.is_created() {
            return Err(ToolkitError::rejected("streak already exists"));
        }
        let streak_id = require_nonempty(&streak_id.into(), "streak_id")?;
        let org_id = require_nonempty(&org_id.into(), "org_id")?;
        let subject_id = require_nonempty(&subject_id.into(), "subject_id")?;
        let mut milestones = milestones;
        milestones.sort_unstable();
        milestones.dedup();
        if milestones.contains(&0) {
            return Err(ToolkitError::rejected("milestones must be > 0"));
        }
        self.record_opened(
            streak_id,
            org_id,
            subject_id,
            cadence,
            grace_periods,
            freeze_tokens,
            milestones,
        )?;
        Ok(())
    }

    #[event("toolkit.streak.opened", version = 1, domain)]
    fn record_opened(
        &mut self,
        streak_id: String,
        org_id: String,
        subject_id: String,
        cadence: StreakCadence,
        grace_periods: u32,
        freeze_tokens: u32,
        milestones: Vec<u32>,
    ) {
        self.entity.set_id(&streak_id);
        self.streak_id = streak_id;
        self.org_id = org_id;
        self.subject_id = subject_id;
        self.cadence = cadence;
        self.current = 0;
        self.longest = 0;
        self.last_period = None;
        self.grace_periods = grace_periods;
        self.freeze_tokens = freeze_tokens;
        self.freeze_armed = false;
        self.milestones = milestones;
        self.reached_milestones = BTreeSet::new();
        self.applied_activity = BTreeSet::new();
    }

    pub fn grant_freeze(&mut self, tokens: u32) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("streak not found"));
        }
        if tokens == 0 {
            return Err(ToolkitError::rejected("freeze grant must be > 0"));
        }
        self.record_freeze_granted(self.freeze_tokens.saturating_add(tokens), self.freeze_armed)?;
        Ok(())
    }

    /// Arm a freeze so the next missed period does not break the streak.
    pub fn arm_freeze(&mut self) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("streak not found"));
        }
        if self.freeze_armed {
            return Ok(());
        }
        if self.freeze_tokens == 0 {
            return Err(ToolkitError::rejected("no freeze tokens available"));
        }
        self.record_freeze_granted(self.freeze_tokens.saturating_sub(1), true)?;
        Ok(())
    }

    #[event("toolkit.streak.freeze_granted", version = 1, domain)]
    fn record_freeze_granted(&mut self, freeze_tokens: u32, freeze_armed: bool) {
        self.freeze_tokens = freeze_tokens;
        self.freeze_armed = freeze_armed;
    }

    /// Record activity at `at_ms`. Same-period repeats and duplicate
    /// `source_event_id`s are no-ops.
    pub fn record_activity(
        &mut self,
        source_event_id: impl Into<String>,
        at_ms: i64,
    ) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("streak not found"));
        }
        if at_ms < 0 {
            return Err(ToolkitError::rejected(
                "activity timestamp is before Unix epoch",
            ));
        }
        let source_event_id = require_nonempty(&source_event_id.into(), "source_event_id")?;
        if self.applied_activity.contains(&source_event_id) {
            return Ok(());
        }
        let period = Self::period_of(self.cadence, at_ms);
        if self.last_period == Some(period) {
            self.record_activity_recorded(
                source_event_id,
                at_ms,
                period,
                self.current,
                self.longest,
                self.freeze_tokens,
                self.freeze_armed,
            )?;
            return Ok(());
        }
        if self.last_period.is_some_and(|last| period < last) {
            return Err(ToolkitError::rejected(
                "activity is older than the last period",
            ));
        }

        let mut current = self.current;
        let mut freeze_tokens = self.freeze_tokens;
        let mut freeze_armed = self.freeze_armed;
        match self.last_period {
            None => current = 1,
            Some(last) => {
                let gap = period - last;
                if gap == 1 {
                    current = current.saturating_add(1);
                    freeze_armed = false;
                } else {
                    let missed = (gap - 1) as u32;
                    if missed <= self.grace_periods {
                        current = current.saturating_add(1);
                        freeze_armed = false;
                    } else if freeze_armed || freeze_tokens > 0 {
                        if !freeze_armed {
                            freeze_tokens = freeze_tokens.saturating_sub(1);
                        }
                        freeze_armed = false;
                        current = current.saturating_add(1);
                    } else {
                        current = 1;
                        freeze_armed = false;
                    }
                }
            }
        }
        let longest = self.longest.max(current);
        let newly_reached: Vec<u32> = self
            .milestones
            .iter()
            .copied()
            .filter(|milestone| {
                current >= *milestone && !self.reached_milestones.contains(milestone)
            })
            .collect();
        self.record_activity_recorded(
            source_event_id,
            at_ms,
            period,
            current,
            longest,
            freeze_tokens,
            freeze_armed,
        )?;
        for milestone in newly_reached {
            self.record_milestone_reached(milestone, current)?;
        }
        Ok(())
    }

    #[event("toolkit.streak.activity_recorded", version = 1, domain)]
    fn record_activity_recorded(
        &mut self,
        source_event_id: String,
        at_ms: i64,
        period: i64,
        current: u32,
        longest: u32,
        freeze_tokens: u32,
        freeze_armed: bool,
    ) {
        let _ = at_ms;
        self.applied_activity.insert(source_event_id);
        self.last_period = Some(period);
        self.current = current;
        self.longest = longest;
        self.freeze_tokens = freeze_tokens;
        self.freeze_armed = freeze_armed;
    }

    #[event("toolkit.streak.milestone_reached", version = 1, domain = event)]
    fn record_milestone_reached(&mut self, milestone: u32, current: u32) {
        let _ = current;
        self.reached_milestones.insert(milestone);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn daily() -> Streak {
        let mut streak = Streak::default();
        streak
            .open(
                "st-1",
                "org-1",
                "user-1",
                StreakCadence::Daily,
                1,
                0,
                vec![3, 7],
            )
            .unwrap();
        streak
    }

    #[test]
    fn consecutive_days_increment_and_hit_milestones() {
        let mut streak = daily();
        streak.record_activity("d0", 0).unwrap();
        streak.record_activity("d1", DAY_MS).unwrap();
        streak.record_activity("d2", DAY_MS * 2).unwrap();
        assert_eq!(streak.current, 3);
        assert!(streak.reached_milestones.contains(&3));
        streak.record_activity("d2-again", DAY_MS * 2 + 10).unwrap();
        assert_eq!(streak.current, 3);
        streak.record_activity("d2", DAY_MS * 2).unwrap();
        assert_eq!(streak.current, 3);
    }

    #[test]
    fn grace_period_covers_one_missed_day() {
        let mut streak = daily();
        streak.record_activity("d0", 0).unwrap();
        streak.record_activity("d2", DAY_MS * 2).unwrap();
        assert_eq!(streak.current, 2);
        streak.record_activity("d5", DAY_MS * 5).unwrap();
        assert_eq!(streak.current, 1);
    }

    #[test]
    fn freeze_token_preserves_streak_across_a_long_gap() {
        let mut streak = Streak::default();
        streak
            .open(
                "st-2",
                "org-1",
                "user-1",
                StreakCadence::Daily,
                0,
                1,
                vec![2],
            )
            .unwrap();
        streak.record_activity("d0", 0).unwrap();
        streak.record_activity("d3", DAY_MS * 3).unwrap();
        assert_eq!(streak.current, 2);
        assert_eq!(streak.freeze_tokens, 0);
        streak.record_activity("d6", DAY_MS * 6).unwrap();
        assert_eq!(streak.current, 1);
    }

    #[test]
    fn weekly_periods_use_monday_aligned_weeks() {
        let thursday = Streak::period_of(StreakCadence::Weekly, 0);
        let sunday = Streak::period_of(StreakCadence::Weekly, DAY_MS * 3);
        let next_monday = Streak::period_of(StreakCadence::Weekly, DAY_MS * 4);
        assert_eq!(sunday, thursday);
        assert_eq!(next_monday, thursday + 1);
    }

    #[test]
    fn armed_freeze_is_consumed_before_inventory() {
        let mut streak = Streak::default();
        streak
            .open(
                "st-3",
                "org-1",
                "user-1",
                StreakCadence::Daily,
                0,
                1,
                vec![],
            )
            .unwrap();
        streak.record_activity("d0", 0).unwrap();
        streak.arm_freeze().unwrap();
        assert!(streak.freeze_armed);
        assert_eq!(streak.freeze_tokens, 0);
        streak.record_activity("d3", DAY_MS * 3).unwrap();
        assert_eq!(streak.current, 2);
        assert!(!streak.freeze_armed);
    }
}
