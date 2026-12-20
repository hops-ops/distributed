//! Per-lesson start / complete / quiz progress.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use crate::courses::course::{Course, LessonKind};
use crate::courses::enrollment::Enrollment;
use crate::courses::unlock::{lesson_is_unlocked, UnlockContext};
use crate::error::{require_nonempty, ToolkitError, ToolkitResult};

/// Lesson progress lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ProgressStatus {
    #[default]
    NotStarted,
    Started,
    Completed,
}

impl ProgressStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotStarted => "not_started",
            Self::Started => "started",
            Self::Completed => "completed",
        }
    }
}

/// Public lesson-progress state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct LessonProgressState {
    pub progress_id: String,
    pub enrollment_id: String,
    pub course_id: String,
    pub lesson_id: String,
    pub principal_id: String,
    pub status: String,
    pub started_at_ms: Option<i64>,
    pub completed_at_ms: Option<i64>,
    pub quiz_score: Option<u8>,
    pub quiz_passed: bool,
}

/// Progress for one lesson in one enrollment.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "progress_id")]
pub struct LessonProgress {
    #[serde(skip, default)]
    pub entity: Entity,
    pub progress_id: String,
    pub enrollment_id: String,
    pub course_id: String,
    pub lesson_id: String,
    pub principal_id: String,
    pub status: ProgressStatus,
    pub started_at_ms: Option<i64>,
    pub completed_at_ms: Option<i64>,
    pub quiz_score: Option<u8>,
    pub quiz_passed: bool,
}

impl From<&LessonProgress> for LessonProgressState {
    fn from(progress: &LessonProgress) -> Self {
        Self {
            progress_id: progress.progress_id.clone(),
            enrollment_id: progress.enrollment_id.clone(),
            course_id: progress.course_id.clone(),
            lesson_id: progress.lesson_id.clone(),
            principal_id: progress.principal_id.clone(),
            status: progress.status.as_str().into(),
            started_at_ms: progress.started_at_ms,
            completed_at_ms: progress.completed_at_ms,
            quiz_score: progress.quiz_score,
            quiz_passed: progress.quiz_passed,
        }
    }
}

impl LessonProgress {
    pub fn is_created(&self) -> bool {
        !self.progress_id.is_empty()
    }

    pub fn is_complete(&self) -> bool {
        self.status == ProgressStatus::Completed
    }
}

/// Deterministic id for `(enrollment_id, lesson_id)`.
pub fn progress_id_for(enrollment_id: &str, lesson_id: &str) -> String {
    format!("{enrollment_id}::{lesson_id}")
}

/// Unlock inputs for starting or completing a lesson.
#[derive(Clone, Copy)]
pub struct LessonAccess<'a> {
    pub course: &'a Course,
    pub enrollment: &'a Enrollment,
    pub now_ms: i64,
    pub completed_lesson_ids: &'a [String],
    pub has_entitlement: bool,
    pub member_level: u32,
}

fn require_unlocked(access: LessonAccess<'_>, lesson_id: &str) -> ToolkitResult<()> {
    if !access.enrollment.is_active() {
        return Err(ToolkitError::rejected("enrollment is not active"));
    }
    if access.enrollment.course_id != access.course.course_id {
        return Err(ToolkitError::rejected("enrollment does not match course"));
    }
    let ctx = UnlockContext {
        enrolled_at_ms: access.enrollment.enrolled_at_ms,
        now_ms: access.now_ms,
        completed_lesson_ids: access.completed_lesson_ids,
        has_entitlement: access.has_entitlement,
        member_level: access.member_level,
    };
    if !lesson_is_unlocked(access.course, lesson_id, &ctx) {
        return Err(ToolkitError::rejected("lesson is locked"));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ProgressStarted {
    progress_id: String,
    enrollment_id: String,
    course_id: String,
    lesson_id: String,
    principal_id: String,
    started_at_ms: i64,
}

#[sourced(
    entity,
    events = "LessonProgressEvent",
    aggregate_type = "toolkit.lesson_progress",
    domain_state = LessonProgressState,
)]
impl LessonProgress {
    pub fn start(&mut self, lesson_id: &str, access: LessonAccess<'_>) -> ToolkitResult<()> {
        require_unlocked(access, lesson_id)?;
        let lesson_id = require_nonempty(lesson_id, "lesson_id")?;
        let progress_id = progress_id_for(&access.enrollment.enrollment_id, &lesson_id);
        if !self.is_created() {
            self.record_started(ProgressStarted {
                progress_id,
                enrollment_id: access.enrollment.enrollment_id.clone(),
                course_id: access.course.course_id.clone(),
                lesson_id,
                principal_id: access.enrollment.principal_id.clone(),
                started_at_ms: access.now_ms,
            })?;
            return Ok(());
        }
        if self.progress_id != progress_id {
            return Err(ToolkitError::rejected("progress stream mismatch"));
        }
        Ok(())
    }

    #[event("toolkit.lesson_progress.started", version = 1, domain)]
    fn record_started(&mut self, started: ProgressStarted) {
        self.entity.set_id(&started.progress_id);
        self.progress_id = started.progress_id;
        self.enrollment_id = started.enrollment_id;
        self.course_id = started.course_id;
        self.lesson_id = started.lesson_id;
        self.principal_id = started.principal_id;
        self.status = ProgressStatus::Started;
        self.started_at_ms = Some(started.started_at_ms);
        self.completed_at_ms = None;
        self.quiz_score = None;
        self.quiz_passed = false;
    }

    pub fn complete(&mut self, access: LessonAccess<'_>) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("lesson has not been started"));
        }
        require_unlocked(access, &self.lesson_id)?;
        let lesson = access
            .course
            .lesson(&self.lesson_id)
            .ok_or_else(|| ToolkitError::rejected("lesson not found"))?;
        if lesson.kind == LessonKind::Quiz && !self.quiz_passed {
            return Err(ToolkitError::rejected("quiz has not been passed"));
        }
        if self.status == ProgressStatus::Completed {
            return Ok(());
        }
        self.record_completed(access.now_ms)?;
        Ok(())
    }

    #[event("toolkit.lesson_progress.completed", version = 1, domain)]
    fn record_completed(&mut self, completed_at_ms: i64) {
        self.status = ProgressStatus::Completed;
        self.completed_at_ms = Some(completed_at_ms);
        if self.started_at_ms.is_none() {
            self.started_at_ms = Some(completed_at_ms);
        }
    }

    pub fn record_quiz(&mut self, score: u8, access: LessonAccess<'_>) -> ToolkitResult<()> {
        if score > 100 {
            return Err(ToolkitError::rejected("quiz score must be <= 100"));
        }
        if !self.is_created() {
            return Err(ToolkitError::rejected("lesson has not been started"));
        }
        require_unlocked(access, &self.lesson_id)?;
        let lesson = access
            .course
            .lesson(&self.lesson_id)
            .ok_or_else(|| ToolkitError::rejected("lesson not found"))?;
        if lesson.kind != LessonKind::Quiz {
            return Err(ToolkitError::rejected("lesson is not a quiz"));
        }
        let pass_mark = lesson.quiz_pass_percent.unwrap_or(100);
        let passed = score >= pass_mark;
        if self.quiz_score == Some(score) && self.quiz_passed == passed {
            return Ok(());
        }
        if self.quiz_passed && !passed {
            return Ok(());
        }
        self.record_quiz_recorded(score, passed)?;
        Ok(())
    }

    #[event("toolkit.lesson_progress.quiz_recorded", version = 1, domain)]
    fn record_quiz_recorded(&mut self, score: u8, passed: bool) {
        self.quiz_score = Some(score);
        self.quiz_passed = passed || self.quiz_passed;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::courses::course::{CourseModule, CourseStatus, CreateCourse, Lesson};
    use crate::courses::enrollment::Enrollment;

    fn access<'a>(
        course: &'a Course,
        enrollment: &'a Enrollment,
        now_ms: i64,
        completed: &'a [String],
    ) -> LessonAccess<'a> {
        LessonAccess {
            course,
            enrollment,
            now_ms,
            completed_lesson_ids: completed,
            has_entitlement: true,
            member_level: 1,
        }
    }

    fn course() -> Course {
        let mut course = Course::default();
        course
            .create(CreateCourse {
                course_id: "c1".into(),
                org_id: "org-1".into(),
                title: "Onboarding".into(),
                description: String::new(),
                required_entitlement: None,
                min_member_level: None,
                sequential: true,
            })
            .unwrap();
        course
            .set_modules(vec![CourseModule {
                module_id: "m1".into(),
                title: "Week 1".into(),
                drip_delay_days: None,
                lessons: vec![
                    Lesson {
                        lesson_id: "l1".into(),
                        title: "Intro".into(),
                        kind: LessonKind::Text,
                        content_ref: "text:intro".into(),
                        drip_delay_days: None,
                        required: true,
                        quiz_pass_percent: None,
                    },
                    Lesson {
                        lesson_id: "q1".into(),
                        title: "Check".into(),
                        kind: LessonKind::Quiz,
                        content_ref: "quiz:1".into(),
                        drip_delay_days: None,
                        required: true,
                        quiz_pass_percent: Some(70),
                    },
                ],
            }])
            .unwrap();
        course.publish().unwrap();
        assert_eq!(course.status, CourseStatus::Published);
        course
    }

    fn enrollment() -> Enrollment {
        let course = course();
        let mut enrollment = Enrollment::default();
        enrollment.enroll(&course, "alice", 0, true, 1).unwrap();
        enrollment
    }

    #[test]
    fn start_and_complete_are_idempotent_and_quiz_must_pass() {
        let course = course();
        let enrollment = enrollment();
        let mut intro = LessonProgress::default();
        intro
            .start("l1", access(&course, &enrollment, 1, &[]))
            .unwrap();
        let version = intro.entity.version();
        intro
            .start("l1", access(&course, &enrollment, 2, &[]))
            .unwrap();
        assert_eq!(intro.entity.version(), version);
        intro
            .complete(access(&course, &enrollment, 3, &[]))
            .unwrap();
        intro
            .complete(access(&course, &enrollment, 4, &[]))
            .unwrap();
        assert!(intro.is_complete());

        let mut quiz = LessonProgress::default();
        let done = ["l1".to_string()];
        quiz.start("q1", access(&course, &enrollment, 5, &done))
            .unwrap();
        quiz.record_quiz(50, access(&course, &enrollment, 6, &done))
            .unwrap();
        assert!(!quiz.quiz_passed);
        assert!(quiz
            .complete(access(&course, &enrollment, 7, &done))
            .is_err());
        quiz.record_quiz(80, access(&course, &enrollment, 8, &done))
            .unwrap();
        assert!(quiz.quiz_passed);
        quiz.complete(access(&course, &enrollment, 9, &done))
            .unwrap();
        assert!(quiz.is_complete());
    }

    #[test]
    fn locked_lesson_cannot_start() {
        let course = course();
        let enrollment = enrollment();
        let mut quiz = LessonProgress::default();
        assert!(quiz
            .start("q1", access(&course, &enrollment, 1, &[]))
            .is_err());
    }
}
