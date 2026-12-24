//! Points ledger with configurable level thresholds.

use std::collections::BTreeSet;

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use crate::error::{require_nonempty, ToolkitError, ToolkitResult};

/// Points required to occupy a level. Level 1 is the floor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LevelThreshold {
    pub level: u32,
    pub min_points: i64,
}

/// Skool-style community curve: Level 1–9.
pub fn skool_level_thresholds() -> Vec<LevelThreshold> {
    vec![
        LevelThreshold {
            level: 1,
            min_points: 0,
        },
        LevelThreshold {
            level: 2,
            min_points: 5,
        },
        LevelThreshold {
            level: 3,
            min_points: 20,
        },
        LevelThreshold {
            level: 4,
            min_points: 65,
        },
        LevelThreshold {
            level: 5,
            min_points: 155,
        },
        LevelThreshold {
            level: 6,
            min_points: 515,
        },
        LevelThreshold {
            level: 7,
            min_points: 2_015,
        },
        LevelThreshold {
            level: 8,
            min_points: 8_015,
        },
        LevelThreshold {
            level: 9,
            min_points: 33_015,
        },
    ]
}

/// Public points-ledger state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct PointsLedgerState {
    pub ledger_id: String,
    pub org_id: String,
    pub subject_id: String,
    pub points: i64,
    pub level: u32,
    pub thresholds: Vec<LevelThreshold>,
}

/// Per-subject XP / points stream, scoped to an organization.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "ledger_id")]
pub struct PointsLedger {
    #[serde(skip, default)]
    pub entity: Entity,
    pub ledger_id: String,
    pub org_id: String,
    pub subject_id: String,
    pub points: i64,
    pub level: u32,
    pub thresholds: Vec<LevelThreshold>,
    pub applied_awards: BTreeSet<String>,
    pub applied_revokes: BTreeSet<String>,
}

impl From<&PointsLedger> for PointsLedgerState {
    fn from(ledger: &PointsLedger) -> Self {
        Self {
            ledger_id: ledger.ledger_id.clone(),
            org_id: ledger.org_id.clone(),
            subject_id: ledger.subject_id.clone(),
            points: ledger.points,
            level: ledger.level,
            thresholds: ledger.thresholds.clone(),
        }
    }
}

impl PointsLedger {
    pub fn is_created(&self) -> bool {
        !self.ledger_id.is_empty()
    }

    /// Highest level whose `min_points` is `<= points`.
    pub fn level_for(points: i64, thresholds: &[LevelThreshold]) -> u32 {
        let mut level = 1;
        for threshold in thresholds {
            if points >= threshold.min_points && threshold.level >= level {
                level = threshold.level;
            }
        }
        level
    }

    fn require_created(&self) -> ToolkitResult<()> {
        if self.is_created() {
            Ok(())
        } else {
            Err(ToolkitError::rejected("points ledger not found"))
        }
    }
}

fn validate_thresholds(thresholds: &[LevelThreshold]) -> ToolkitResult<Vec<LevelThreshold>> {
    if thresholds.is_empty() {
        return Err(ToolkitError::rejected(
            "at least one level threshold is required",
        ));
    }
    let mut cleaned = thresholds.to_vec();
    cleaned.sort_by_key(|threshold| (threshold.level, threshold.min_points));
    if cleaned[0].level != 1 || cleaned[0].min_points != 0 {
        return Err(ToolkitError::rejected("level 1 must start at 0 points"));
    }
    for pair in cleaned.windows(2) {
        if pair[1].level != pair[0].level + 1 {
            return Err(ToolkitError::rejected(
                "level thresholds must be consecutive starting at 1",
            ));
        }
        if pair[1].min_points <= pair[0].min_points {
            return Err(ToolkitError::rejected(
                "level min_points must strictly increase",
            ));
        }
    }
    Ok(cleaned)
}

#[sourced(
    entity,
    events = "PointsLedgerEvent",
    aggregate_type = "toolkit.points_ledger",
    domain_state = PointsLedgerState,
)]
impl PointsLedger {
    pub fn open(
        &mut self,
        ledger_id: impl Into<String>,
        org_id: impl Into<String>,
        subject_id: impl Into<String>,
        thresholds: Vec<LevelThreshold>,
    ) -> ToolkitResult<()> {
        if self.is_created() {
            return Err(ToolkitError::rejected("points ledger already exists"));
        }
        let ledger_id = require_nonempty(&ledger_id.into(), "ledger_id")?;
        let org_id = require_nonempty(&org_id.into(), "org_id")?;
        let subject_id = require_nonempty(&subject_id.into(), "subject_id")?;
        let thresholds = if thresholds.is_empty() {
            skool_level_thresholds()
        } else {
            validate_thresholds(&thresholds)?
        };
        self.record_opened(ledger_id, org_id, subject_id, thresholds)?;
        Ok(())
    }

    #[event("toolkit.points_ledger.opened", version = 1, domain)]
    fn record_opened(
        &mut self,
        ledger_id: String,
        org_id: String,
        subject_id: String,
        thresholds: Vec<LevelThreshold>,
    ) {
        self.entity.set_id(&ledger_id);
        self.ledger_id = ledger_id;
        self.org_id = org_id;
        self.subject_id = subject_id;
        self.points = 0;
        self.level = 1;
        self.thresholds = thresholds;
        self.applied_awards = BTreeSet::new();
        self.applied_revokes = BTreeSet::new();
    }

    pub fn configure(&mut self, thresholds: Vec<LevelThreshold>) -> ToolkitResult<()> {
        self.require_created()?;
        let thresholds = validate_thresholds(&thresholds)?;
        if self.thresholds == thresholds {
            return Ok(());
        }
        let level = Self::level_for(self.points, &thresholds);
        self.record_configured(thresholds, level)?;
        Ok(())
    }

    #[event("toolkit.points_ledger.configured", version = 1, domain)]
    fn record_configured(&mut self, thresholds: Vec<LevelThreshold>, level: u32) {
        self.thresholds = thresholds;
        self.level = level;
    }

    /// Award points. Replaying the same `source_event_id` is a no-op.
    pub fn award_points(
        &mut self,
        source_event_id: impl Into<String>,
        amount: i64,
        reason: impl Into<String>,
    ) -> ToolkitResult<()> {
        self.require_created()?;
        let source_event_id = require_nonempty(&source_event_id.into(), "source_event_id")?;
        if amount <= 0 {
            return Err(ToolkitError::rejected("award amount must be positive"));
        }
        if self.applied_awards.contains(&source_event_id) {
            return Ok(());
        }
        let previous_level = self.level;
        let points = self.points.saturating_add(amount);
        let level = Self::level_for(points, &self.thresholds);
        self.record_awarded(source_event_id, amount, reason.into(), points, level)?;
        if level > previous_level {
            for unlocked in (previous_level + 1)..=level {
                self.record_level_unlocked(unlocked, points)?;
            }
        }
        Ok(())
    }

    #[event("toolkit.points_ledger.awarded", version = 1, domain)]
    fn record_awarded(
        &mut self,
        source_event_id: String,
        amount: i64,
        reason: String,
        points: i64,
        level: u32,
    ) {
        let _ = (amount, reason);
        self.applied_awards.insert(source_event_id);
        self.points = points;
        self.level = level;
    }

    #[event("toolkit.level.unlocked", version = 1, domain = event)]
    fn record_level_unlocked(&mut self, level: u32, points: i64) {
        let _ = points;
        self.level = self.level.max(level);
    }

    /// Revoke previously awarded points. Replaying the same `source_event_id`
    /// is a no-op. The balance never goes below zero; levels may drop.
    pub fn revoke_points(
        &mut self,
        source_event_id: impl Into<String>,
        amount: i64,
        reason: impl Into<String>,
    ) -> ToolkitResult<()> {
        self.require_created()?;
        let source_event_id = require_nonempty(&source_event_id.into(), "source_event_id")?;
        if amount <= 0 {
            return Err(ToolkitError::rejected("revoke amount must be positive"));
        }
        if self.applied_revokes.contains(&source_event_id) {
            return Ok(());
        }
        let points = self.points.saturating_sub(amount).max(0);
        let level = Self::level_for(points, &self.thresholds);
        self.record_revoked(source_event_id, amount, reason.into(), points, level)?;
        Ok(())
    }

    #[event("toolkit.points_ledger.revoked", version = 1, domain)]
    fn record_revoked(
        &mut self,
        source_event_id: String,
        amount: i64,
        reason: String,
        points: i64,
        level: u32,
    ) {
        let _ = (amount, reason);
        self.applied_revokes.insert(source_event_id);
        self.points = points;
        self.level = level;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open_ledger() -> PointsLedger {
        let mut ledger = PointsLedger::default();
        ledger
            .open("led-1", "org-1", "user-1", skool_level_thresholds())
            .unwrap();
        ledger
    }

    #[test]
    fn award_is_idempotent_on_source_event_id() {
        let mut ledger = open_ledger();
        ledger.award_points("evt-1", 5, "post").unwrap();
        let version = ledger.entity.version();
        ledger.award_points("evt-1", 5, "post").unwrap();
        assert_eq!(ledger.entity.version(), version);
        assert_eq!(ledger.points, 5);
        assert_eq!(ledger.level, 2);
    }

    #[test]
    fn crossing_thresholds_emits_each_unlocked_level() {
        let mut ledger = open_ledger();
        ledger.award_points("evt-jump", 20, "bonus").unwrap();
        assert_eq!(ledger.points, 20);
        assert_eq!(ledger.level, 3);
        let unlocks: Vec<_> = ledger
            .entity
            .pending_domain_events()
            .iter()
            .filter(|event| event.descriptor().name == "toolkit.level.unlocked")
            .collect();
        assert_eq!(unlocks.len(), 2);
        let first = unlocks[0]
            .decode_body::<PointsLedgerUnlockedDomainEvent>()
            .unwrap();
        let second = unlocks[1]
            .decode_body::<PointsLedgerUnlockedDomainEvent>()
            .unwrap();
        assert_eq!(first.level, 2);
        assert_eq!(second.level, 3);
        assert_eq!(first.points, 20);
        assert_eq!(second.points, 20);
    }

    #[test]
    fn revoke_is_idempotent_and_can_drop_a_level() {
        let mut ledger = open_ledger();
        ledger.award_points("evt-1", 20, "bonus").unwrap();
        ledger.revoke_points("rev-1", 16, "spam").unwrap();
        ledger.revoke_points("rev-1", 16, "spam").unwrap();
        assert_eq!(ledger.points, 4);
        assert_eq!(ledger.level, 1);
        ledger.revoke_points("rev-2", 100, "floor").unwrap();
        assert_eq!(ledger.points, 0);
    }

    #[test]
    fn custom_curve_rejects_non_increasing_thresholds() {
        let mut ledger = PointsLedger::default();
        let err = ledger
            .open(
                "led-2",
                "org-1",
                "user-1",
                vec![
                    LevelThreshold {
                        level: 1,
                        min_points: 0,
                    },
                    LevelThreshold {
                        level: 2,
                        min_points: 0,
                    },
                ],
            )
            .unwrap_err();
        assert!(err.to_string().contains("strictly increase"));
    }
}
