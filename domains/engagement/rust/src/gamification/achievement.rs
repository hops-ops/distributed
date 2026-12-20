//! Milestone achievements: single-shot or progressive counters.

use std::collections::BTreeSet;

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use crate::error::{require_nonempty, ToolkitError, ToolkitResult};

/// How progress unlocks the achievement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AchievementKind {
    /// First recorded progress unlocks.
    #[default]
    SingleShot,
    /// Counter that unlocks at `target`.
    Progressive,
}

/// Public achievement state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct AchievementState {
    pub achievement_id: String,
    pub org_id: String,
    pub subject_id: String,
    pub name: String,
    pub kind: String,
    pub progress: u32,
    pub target: u32,
    pub unlocked: bool,
}

/// One subject's progress toward a named milestone.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "achievement_id")]
pub struct Achievement {
    #[serde(skip, default)]
    pub entity: Entity,
    pub achievement_id: String,
    pub org_id: String,
    pub subject_id: String,
    pub name: String,
    pub kind: AchievementKind,
    pub progress: u32,
    pub target: u32,
    pub unlocked: bool,
    pub applied_progress: BTreeSet<String>,
}

impl From<&Achievement> for AchievementState {
    fn from(achievement: &Achievement) -> Self {
        Self {
            achievement_id: achievement.achievement_id.clone(),
            org_id: achievement.org_id.clone(),
            subject_id: achievement.subject_id.clone(),
            name: achievement.name.clone(),
            kind: match achievement.kind {
                AchievementKind::SingleShot => "single_shot".into(),
                AchievementKind::Progressive => "progressive".into(),
            },
            progress: achievement.progress,
            target: achievement.target,
            unlocked: achievement.unlocked,
        }
    }
}

impl Achievement {
    pub fn is_created(&self) -> bool {
        !self.achievement_id.is_empty()
    }
}

#[sourced(
    entity,
    events = "AchievementEvent",
    aggregate_type = "toolkit.achievement",
    domain_state = AchievementState,
)]
impl Achievement {
    pub fn define(
        &mut self,
        achievement_id: impl Into<String>,
        org_id: impl Into<String>,
        subject_id: impl Into<String>,
        name: impl Into<String>,
        kind: AchievementKind,
        target: u32,
    ) -> ToolkitResult<()> {
        if self.is_created() {
            return Err(ToolkitError::rejected("achievement already exists"));
        }
        let achievement_id = require_nonempty(&achievement_id.into(), "achievement_id")?;
        let org_id = require_nonempty(&org_id.into(), "org_id")?;
        let subject_id = require_nonempty(&subject_id.into(), "subject_id")?;
        let name = require_nonempty(&name.into(), "name")?;
        let target = match kind {
            AchievementKind::SingleShot => 1,
            AchievementKind::Progressive => {
                if target == 0 {
                    return Err(ToolkitError::rejected("progressive target must be > 0"));
                }
                target
            }
        };
        self.record_defined(achievement_id, org_id, subject_id, name, kind, target)?;
        Ok(())
    }

    #[event("toolkit.achievement.defined", version = 1, domain)]
    fn record_defined(
        &mut self,
        achievement_id: String,
        org_id: String,
        subject_id: String,
        name: String,
        kind: AchievementKind,
        target: u32,
    ) {
        self.entity.set_id(&achievement_id);
        self.achievement_id = achievement_id;
        self.org_id = org_id;
        self.subject_id = subject_id;
        self.name = name;
        self.kind = kind;
        self.progress = 0;
        self.target = target;
        self.unlocked = false;
        self.applied_progress = BTreeSet::new();
    }

    /// Record progress. Replaying the same `source_event_id` is a no-op.
    pub fn record_progress(
        &mut self,
        source_event_id: impl Into<String>,
        delta: u32,
    ) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("achievement not found"));
        }
        let source_event_id = require_nonempty(&source_event_id.into(), "source_event_id")?;
        if delta == 0 {
            return Err(ToolkitError::rejected("progress delta must be > 0"));
        }
        if self.applied_progress.contains(&source_event_id) {
            return Ok(());
        }
        let progress = self.progress.saturating_add(delta);
        let unlocked = self.unlocked || progress >= self.target;
        let just_unlocked = unlocked && !self.unlocked;
        self.record_progress_recorded(source_event_id, delta, progress, unlocked)?;
        if just_unlocked {
            self.record_unlocked(progress)?;
        }
        Ok(())
    }

    #[event("toolkit.achievement.progress_recorded", version = 1, domain)]
    fn record_progress_recorded(
        &mut self,
        source_event_id: String,
        delta: u32,
        progress: u32,
        unlocked: bool,
    ) {
        let _ = delta;
        self.applied_progress.insert(source_event_id);
        self.progress = progress;
        self.unlocked = unlocked;
    }

    #[event("toolkit.achievement.unlocked", version = 1, domain)]
    fn record_unlocked(&mut self, progress: u32) {
        self.progress = progress;
        self.unlocked = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_shot_unlocks_once_and_ignores_duplicate_progress() {
        let mut achievement = Achievement::default();
        achievement
            .define(
                "ach-1",
                "org-1",
                "user-1",
                "First post",
                AchievementKind::SingleShot,
                1,
            )
            .unwrap();
        achievement.record_progress("evt-1", 1).unwrap();
        let version = achievement.entity.version();
        achievement.record_progress("evt-1", 1).unwrap();
        assert_eq!(achievement.entity.version(), version);
        assert!(achievement.unlocked);
        achievement.record_progress("evt-2", 1).unwrap();
        assert!(achievement.unlocked);
        let unlocks = achievement
            .entity
            .pending_domain_events()
            .iter()
            .filter(|event| event.descriptor().name == "toolkit.achievement.unlocked")
            .count();
        assert_eq!(unlocks, 1);
    }

    #[test]
    fn progressive_counter_unlocks_at_target() {
        let mut achievement = Achievement::default();
        achievement
            .define(
                "ach-2",
                "org-1",
                "user-1",
                "Ten comments",
                AchievementKind::Progressive,
                10,
            )
            .unwrap();
        achievement.record_progress("c1", 4).unwrap();
        assert!(!achievement.unlocked);
        assert_eq!(achievement.progress, 4);
        achievement.record_progress("c2", 6).unwrap();
        assert!(achievement.unlocked);
        assert_eq!(achievement.progress, 10);
    }
}
