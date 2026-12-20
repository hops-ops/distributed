//! Course enrollment and rolled-up progress.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use distributed_identity::crypto::sha256_hex;
use distributed_identity::rbac::OrgRole;
use serde::{Deserialize, Serialize};

use crate::courses::course::{Course, CourseStatus, LessonKind};
use crate::courses::progress::LessonProgress;
use crate::error::{require_nonempty, ToolkitError, ToolkitResult};

/// Enrollment lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum EnrollmentStatus {
    #[default]
    Active,
    Completed,
    Withdrawn,
}

impl EnrollmentStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Completed => "completed",
            Self::Withdrawn => "withdrawn",
        }
    }
}

/// Rolled-up course progress derived from lesson rows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CourseProgress {
    pub completed_required: u32,
    pub required_total: u32,
    pub percent_complete: u8,
    pub quizzes_passed: bool,
    pub completed_lesson_ids: Vec<String>,
}

/// Public enrollment state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct EnrollmentState {
    pub enrollment_id: String,
    pub course_id: String,
    pub org_id: String,
    pub principal_id: String,
    pub status: String,
    pub enrolled_at_ms: i64,
    pub percent_complete: u8,
    pub quizzes_passed: bool,
    pub completed_lesson_ids: Vec<String>,
    pub passed_quiz_ids: Vec<String>,
}

/// A principal's enrollment in a course.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "enrollment_id")]
pub struct Enrollment {
    #[serde(skip, default)]
    pub entity: Entity,
    pub enrollment_id: String,
    pub course_id: String,
    pub org_id: String,
    pub principal_id: String,
    pub status: EnrollmentStatus,
    pub enrolled_at_ms: i64,
    pub percent_complete: u8,
    pub quizzes_passed: bool,
    pub completed_lesson_ids: Vec<String>,
    pub passed_quiz_ids: Vec<String>,
}

impl From<&Enrollment> for EnrollmentState {
    fn from(enrollment: &Enrollment) -> Self {
        Self {
            enrollment_id: enrollment.enrollment_id.clone(),
            course_id: enrollment.course_id.clone(),
            org_id: enrollment.org_id.clone(),
            principal_id: enrollment.principal_id.clone(),
            status: enrollment.status.as_str().into(),
            enrolled_at_ms: enrollment.enrolled_at_ms,
            percent_complete: enrollment.percent_complete,
            quizzes_passed: enrollment.quizzes_passed,
            completed_lesson_ids: enrollment.completed_lesson_ids.clone(),
            passed_quiz_ids: enrollment.passed_quiz_ids.clone(),
        }
    }
}

impl Enrollment {
    pub fn is_created(&self) -> bool {
        !self.enrollment_id.is_empty()
    }

    pub fn is_active(&self) -> bool {
        self.is_created() && self.status == EnrollmentStatus::Active
    }
}

/// Deterministic enrollment id for `(course_id, principal_id)`.
pub fn enrollment_id_for(course_id: &str, principal_id: &str) -> String {
    let mut bytes = Vec::with_capacity(course_id.len() + principal_id.len() + 1);
    bytes.extend_from_slice(course_id.as_bytes());
    bytes.push(0);
    bytes.extend_from_slice(principal_id.as_bytes());
    sha256_hex(&bytes)
}

/// Map organization roles onto the numeric member levels courses may require.
pub fn member_level_for(role: OrgRole) -> u32 {
    match role {
        OrgRole::Member => 1,
        OrgRole::Admin => 2,
        OrgRole::Owner => 3,
    }
}

/// Percent of required lessons completed, 0–100.
pub fn percent_complete(completed_required: u32, required_total: u32) -> u8 {
    if required_total == 0 {
        return 100;
    }
    ((u64::from(completed_required) * 100) / u64::from(required_total)) as u8
}

fn row_belongs_to(course: &Course, enrollment: &Enrollment, row: &LessonProgress) -> bool {
    row.enrollment_id == enrollment.enrollment_id
        && row.course_id == course.course_id
        && row.principal_id == enrollment.principal_id
}

/// Compute rolled-up progress from the course catalog and lesson rows.
///
/// Every row must belong to `enrollment`. A foreign learner's completed lesson
/// cannot credit this enrollment.
pub fn course_progress(
    course: &Course,
    enrollment: &Enrollment,
    rows: &[LessonProgress],
) -> ToolkitResult<CourseProgress> {
    if enrollment.course_id != course.course_id {
        return Err(ToolkitError::rejected("enrollment does not match course"));
    }
    if rows
        .iter()
        .any(|row| !row_belongs_to(course, enrollment, row))
    {
        return Err(ToolkitError::rejected(
            "lesson progress does not belong to this enrollment",
        ));
    }
    let required = course.required_lesson_ids();
    let completed_lesson_ids: Vec<String> = rows
        .iter()
        .filter(|row| row.is_complete())
        .map(|row| row.lesson_id.clone())
        .collect();
    let completed_required = required
        .iter()
        .filter(|id| completed_lesson_ids.iter().any(|done| done == *id))
        .count() as u32;
    let required_total = required.len() as u32;
    let quizzes_passed = course
        .modules
        .iter()
        .flat_map(|module| module.lessons.iter())
        .all(|lesson| {
            if lesson.kind != LessonKind::Quiz {
                return true;
            }
            rows.iter()
                .any(|row| row.lesson_id == lesson.lesson_id && row.quiz_passed)
        });
    Ok(CourseProgress {
        completed_required,
        required_total,
        percent_complete: percent_complete(completed_required, required_total),
        quizzes_passed,
        completed_lesson_ids,
    })
}

fn required_quizzes_passed(course: &Course, passed_quiz_ids: &[String]) -> bool {
    course
        .modules
        .iter()
        .flat_map(|module| module.lessons.iter())
        .filter(|lesson| lesson.kind == LessonKind::Quiz && lesson.required)
        .all(|lesson| passed_quiz_ids.iter().any(|id| id == &lesson.lesson_id))
}

fn entitlement_ok(course: &Course, has_entitlement: bool) -> bool {
    course
        .required_entitlement
        .as_deref()
        .is_none_or(|key| key.is_empty() || has_entitlement)
}

#[sourced(
    entity,
    events = "EnrollmentEvent",
    aggregate_type = "toolkit.enrollment",
    domain_state = EnrollmentState,
)]
impl Enrollment {
    pub fn enroll(
        &mut self,
        course: &Course,
        principal_id: impl Into<String>,
        enrolled_at_ms: i64,
        has_entitlement: bool,
        member_level: u32,
    ) -> ToolkitResult<()> {
        if !course.is_created() || course.status != CourseStatus::Published {
            return Err(ToolkitError::rejected("course is not open for enrollment"));
        }
        if !entitlement_ok(course, has_entitlement) {
            return Err(ToolkitError::rejected("required entitlement is missing"));
        }
        if course
            .min_member_level
            .is_some_and(|min| member_level < min)
        {
            return Err(ToolkitError::rejected("member level is too low"));
        }
        let principal_id = require_nonempty(&principal_id.into(), "principal_id")?;
        let enrollment_id = enrollment_id_for(&course.course_id, &principal_id);
        if self.is_created() {
            if self.enrollment_id == enrollment_id && self.status != EnrollmentStatus::Withdrawn {
                return Ok(());
            }
            return Err(ToolkitError::rejected("enrollment already exists"));
        }
        self.record_created(
            enrollment_id,
            course.course_id.clone(),
            course.org_id.clone(),
            principal_id,
            enrolled_at_ms,
        )?;
        Ok(())
    }

    #[event("toolkit.enrollment.created", version = 1, domain)]
    fn record_created(
        &mut self,
        enrollment_id: String,
        course_id: String,
        org_id: String,
        principal_id: String,
        enrolled_at_ms: i64,
    ) {
        self.entity.set_id(&enrollment_id);
        self.enrollment_id = enrollment_id;
        self.course_id = course_id;
        self.org_id = org_id;
        self.principal_id = principal_id;
        self.status = EnrollmentStatus::Active;
        self.enrolled_at_ms = enrolled_at_ms;
        self.percent_complete = 0;
        self.quizzes_passed = false;
        self.completed_lesson_ids = Vec::new();
        self.passed_quiz_ids = Vec::new();
    }

    pub fn sync_progress(&mut self, course: &Course, rows: &[LessonProgress]) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("enrollment not found"));
        }
        if self.status == EnrollmentStatus::Withdrawn {
            return Err(ToolkitError::rejected("enrollment is withdrawn"));
        }
        if course.course_id != self.course_id {
            return Err(ToolkitError::rejected("course does not match enrollment"));
        }
        let progress = course_progress(course, self, rows)?;
        let mut completed_lesson_ids = self.completed_lesson_ids.clone();
        for lesson_id in progress.completed_lesson_ids {
            if !completed_lesson_ids.iter().any(|done| done == &lesson_id) {
                completed_lesson_ids.push(lesson_id);
            }
        }
        let mut passed_quiz_ids = self.passed_quiz_ids.clone();
        for row in rows {
            if row.quiz_passed && !passed_quiz_ids.iter().any(|done| done == &row.lesson_id) {
                passed_quiz_ids.push(row.lesson_id.clone());
            }
        }
        let required = course.required_lesson_ids();
        let completed_required = required
            .iter()
            .filter(|id| completed_lesson_ids.iter().any(|done| done == *id))
            .count() as u32;
        let percent_complete = percent_complete(completed_required, required.len() as u32);
        let quizzes_passed = required_quizzes_passed(course, &passed_quiz_ids);
        if self.percent_complete == percent_complete
            && self.quizzes_passed == quizzes_passed
            && self.completed_lesson_ids == completed_lesson_ids
            && self.passed_quiz_ids == passed_quiz_ids
            && (percent_complete < 100
                || !quizzes_passed
                || self.status == EnrollmentStatus::Completed)
        {
            return Ok(());
        }
        self.record_progress_synced(
            percent_complete,
            quizzes_passed,
            completed_lesson_ids,
            passed_quiz_ids,
        )?;
        if percent_complete == 100 && quizzes_passed && self.status == EnrollmentStatus::Active {
            self.record_completed()?;
        }
        Ok(())
    }

    #[event("toolkit.enrollment.progress_synced", version = 1, domain)]
    fn record_progress_synced(
        &mut self,
        percent_complete: u8,
        quizzes_passed: bool,
        completed_lesson_ids: Vec<String>,
        passed_quiz_ids: Vec<String>,
    ) {
        self.percent_complete = percent_complete;
        self.quizzes_passed = quizzes_passed;
        self.completed_lesson_ids = completed_lesson_ids;
        self.passed_quiz_ids = passed_quiz_ids;
    }

    #[event("toolkit.enrollment.completed", version = 1, domain)]
    fn record_completed(&mut self) {
        self.status = EnrollmentStatus::Completed;
        self.percent_complete = 100;
    }

    pub fn withdraw(&mut self) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("enrollment not found"));
        }
        if self.status == EnrollmentStatus::Withdrawn {
            return Ok(());
        }
        self.record_withdrawn()?;
        Ok(())
    }

    #[event("toolkit.enrollment.withdrawn", version = 1, domain)]
    fn record_withdrawn(&mut self) {
        self.status = EnrollmentStatus::Withdrawn;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::courses::course::{CourseModule, CreateCourse, Lesson};
    use crate::courses::progress::{LessonAccess, LessonProgress};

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

    fn published(entitlement: Option<String>, min_level: Option<u32>) -> Course {
        let mut course = Course::default();
        course
            .create(CreateCourse {
                course_id: "c1".into(),
                org_id: "org-1".into(),
                title: "Onboarding".into(),
                description: String::new(),
                required_entitlement: entitlement,
                min_member_level: min_level,
                sequential: false,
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
                        lesson_id: "l2".into(),
                        title: "Next".into(),
                        kind: LessonKind::Text,
                        content_ref: "text:next".into(),
                        drip_delay_days: None,
                        required: true,
                        quiz_pass_percent: None,
                    },
                    Lesson {
                        lesson_id: "opt".into(),
                        title: "Bonus".into(),
                        kind: LessonKind::Downloadable,
                        content_ref: "file:bonus".into(),
                        drip_delay_days: None,
                        required: false,
                        quiz_pass_percent: None,
                    },
                ],
            }])
            .unwrap();
        course.publish().unwrap();
        course
    }

    #[test]
    fn enroll_checks_entitlement_and_member_level() {
        let course = published(Some("pro".into()), Some(2));
        let mut enrollment = Enrollment::default();
        assert!(enrollment.enroll(&course, "alice", 1, false, 2).is_err());
        assert!(enrollment.enroll(&course, "alice", 1, true, 1).is_err());
        enrollment.enroll(&course, "alice", 1, true, 2).unwrap();
        enrollment.enroll(&course, "alice", 1, true, 2).unwrap();
        assert_eq!(enrollment.enrollment_id, enrollment_id_for("c1", "alice"));
        assert_eq!(member_level_for(OrgRole::Admin), 2);
    }

    #[test]
    fn progress_math_counts_required_lessons_only() {
        let course = published(None, None);
        let mut enrollment = Enrollment::default();
        enrollment.enroll(&course, "alice", 1, true, 1).unwrap();

        let mut first = LessonProgress::default();
        first
            .start("l1", access(&course, &enrollment, 2, &[]))
            .unwrap();
        first
            .complete(access(&course, &enrollment, 3, &[]))
            .unwrap();
        enrollment.sync_progress(&course, &[first.clone()]).unwrap();
        assert_eq!(enrollment.percent_complete, 50);
        assert_eq!(percent_complete(1, 2), 50);
        assert_eq!(percent_complete(0, 0), 100);

        let mut second = LessonProgress::default();
        let done = ["l1".to_string()];
        second
            .start("l2", access(&course, &enrollment, 4, &done))
            .unwrap();
        second
            .complete(access(&course, &enrollment, 5, &done))
            .unwrap();
        enrollment.sync_progress(&course, &[first, second]).unwrap();
        assert_eq!(enrollment.percent_complete, 100);
        assert_eq!(enrollment.status, EnrollmentStatus::Completed);
        assert!(enrollment.quizzes_passed);
    }

    #[test]
    fn progress_rejects_another_learners_completed_rows() {
        let course = published(None, None);
        let mut alice = Enrollment::default();
        alice.enroll(&course, "alice", 1, true, 1).unwrap();
        let mut bob = Enrollment::default();
        bob.enroll(&course, "bob", 1, true, 1).unwrap();

        let mut bob_first = LessonProgress::default();
        bob_first
            .start("l1", access(&course, &bob, 2, &[]))
            .unwrap();
        bob_first.complete(access(&course, &bob, 3, &[])).unwrap();
        let done = ["l1".to_string()];
        let mut bob_second = LessonProgress::default();
        bob_second
            .start("l2", access(&course, &bob, 4, &done))
            .unwrap();
        bob_second
            .complete(access(&course, &bob, 5, &done))
            .unwrap();

        assert!(alice
            .sync_progress(&course, &[bob_first.clone(), bob_second.clone()])
            .is_err());
        assert_eq!(alice.percent_complete, 0);
        assert_eq!(alice.status, EnrollmentStatus::Active);

        let mut certificate = crate::courses::Certificate::default();
        assert!(certificate
            .issue(&course, &alice, &[bob_first, bob_second], 6)
            .is_err());
        assert!(!certificate.is_created());
    }

    #[test]
    fn stale_progress_sync_does_not_erase_completions() {
        let course = published(None, None);
        let mut enrollment = Enrollment::default();
        enrollment.enroll(&course, "alice", 1, true, 1).unwrap();

        let mut first = LessonProgress::default();
        first
            .start("l1", access(&course, &enrollment, 2, &[]))
            .unwrap();
        first
            .complete(access(&course, &enrollment, 3, &[]))
            .unwrap();
        let done = ["l1".to_string()];
        let mut second = LessonProgress::default();
        second
            .start("l2", access(&course, &enrollment, 4, &done))
            .unwrap();
        second
            .complete(access(&course, &enrollment, 5, &done))
            .unwrap();
        enrollment
            .sync_progress(&course, &[first.clone(), second])
            .unwrap();
        assert_eq!(enrollment.status, EnrollmentStatus::Completed);
        assert_eq!(enrollment.percent_complete, 100);

        enrollment.sync_progress(&course, &[first]).unwrap();
        assert_eq!(enrollment.percent_complete, 100);
        assert_eq!(enrollment.status, EnrollmentStatus::Completed);
        assert_eq!(enrollment.completed_lesson_ids.len(), 2);
    }

    #[test]
    fn partial_quiz_sync_accumulates_passes_before_completion() {
        let mut course = Course::default();
        course
            .create(CreateCourse {
                course_id: "c-quiz".into(),
                org_id: "org-1".into(),
                title: "Quizzes".into(),
                description: String::new(),
                required_entitlement: None,
                min_member_level: None,
                sequential: false,
            })
            .unwrap();
        course
            .set_modules(vec![CourseModule {
                module_id: "m1".into(),
                title: "Week 1".into(),
                drip_delay_days: None,
                lessons: vec![
                    Lesson {
                        lesson_id: "q1".into(),
                        title: "Quiz 1".into(),
                        kind: LessonKind::Quiz,
                        content_ref: "quiz:1".into(),
                        drip_delay_days: None,
                        required: true,
                        quiz_pass_percent: Some(70),
                    },
                    Lesson {
                        lesson_id: "q2".into(),
                        title: "Quiz 2".into(),
                        kind: LessonKind::Quiz,
                        content_ref: "quiz:2".into(),
                        drip_delay_days: None,
                        required: true,
                        quiz_pass_percent: Some(70),
                    },
                ],
            }])
            .unwrap();
        course.publish().unwrap();

        let mut enrollment = Enrollment::default();
        enrollment.enroll(&course, "alice", 1, true, 1).unwrap();

        let mut first = LessonProgress::default();
        first
            .start("q1", access(&course, &enrollment, 2, &[]))
            .unwrap();
        first
            .record_quiz(80, access(&course, &enrollment, 3, &[]))
            .unwrap();
        first
            .complete(access(&course, &enrollment, 3, &[]))
            .unwrap();
        enrollment.sync_progress(&course, &[first.clone()]).unwrap();
        assert_eq!(enrollment.percent_complete, 50);
        assert!(!enrollment.quizzes_passed);
        assert_eq!(enrollment.status, EnrollmentStatus::Active);

        let mut second = LessonProgress::default();
        second
            .start("q2", access(&course, &enrollment, 4, &[]))
            .unwrap();
        second
            .record_quiz(90, access(&course, &enrollment, 5, &[]))
            .unwrap();
        second
            .complete(access(&course, &enrollment, 5, &[]))
            .unwrap();
        enrollment.sync_progress(&course, &[second]).unwrap();
        assert_eq!(enrollment.percent_complete, 100);
        assert!(enrollment.quizzes_passed);
        assert_eq!(enrollment.status, EnrollmentStatus::Completed);
        assert_eq!(
            enrollment.passed_quiz_ids,
            vec!["q1".to_string(), "q2".to_string()]
        );
    }
}
