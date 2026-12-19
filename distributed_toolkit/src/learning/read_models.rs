//! Course, enrollment, progress, and certificate read models.

use distributed::graphql::{claim, col, lit, read, AuthorizedReadModel, ModelPermissions};
use distributed::read_model::ReadModel;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::courses::{CertificateState, CourseState, EnrollmentState, LessonProgressState};

/// Course catalog query row.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_courses")]
pub struct ToolkitCourses {
    #[id("course_id")]
    pub course_id: String,
    pub org_id: String,
    pub title: String,
    pub description: String,
    pub status: String,
    pub required_entitlement: Option<String>,
    pub min_member_level: Option<u32>,
    pub sequential: bool,
    /// Lesson metadata without `content_ref`. Users read this catalog.
    #[readmodel(jsonb)]
    pub catalog: Value,
    /// Full modules including `content_ref`. Hidden from the `user` role.
    #[readmodel(jsonb)]
    pub modules: Value,
}

impl AuthorizedReadModel for ToolkitCourses {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                "user",
                read()
                    .columns([
                        "course_id",
                        "org_id",
                        "title",
                        "description",
                        "status",
                        "required_entitlement",
                        "min_member_level",
                        "sequential",
                        "catalog",
                    ])
                    .rows(col("status").eq(lit("published"))),
            )
            .grant("moderator", read().all_columns())
            .grant("admin", read().all_columns())
    }
}

impl From<CourseState> for ToolkitCourses {
    fn from(state: CourseState) -> Self {
        Self {
            course_id: state.course_id,
            org_id: state.org_id,
            title: state.title,
            description: state.description,
            status: state.status,
            required_entitlement: state.required_entitlement,
            min_member_level: state.min_member_level,
            sequential: state.sequential,
            catalog: serde_json::to_value(crate::courses::public_catalog_from_modules(
                &state.modules,
            ))
            .unwrap_or(Value::Array(vec![])),
            modules: serde_json::to_value(state.modules).unwrap_or(Value::Array(vec![])),
        }
    }
}

/// Enrollment query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_enrollments")]
pub struct ToolkitEnrollments {
    #[id("enrollment_id")]
    pub enrollment_id: String,
    pub course_id: String,
    pub org_id: String,
    pub principal_id: String,
    pub status: String,
    pub enrolled_at_ms: i64,
    pub percent_complete: u8,
    pub quizzes_passed: bool,
    #[readmodel(jsonb)]
    pub completed_lesson_ids: Vec<String>,
}

impl AuthorizedReadModel for ToolkitEnrollments {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                "user",
                read()
                    .all_columns()
                    .rows(col("principal_id").eq(claim("x-user-id"))),
            )
            .grant("admin", read().all_columns())
    }
}

impl From<EnrollmentState> for ToolkitEnrollments {
    fn from(state: EnrollmentState) -> Self {
        Self {
            enrollment_id: state.enrollment_id,
            course_id: state.course_id,
            org_id: state.org_id,
            principal_id: state.principal_id,
            status: state.status,
            enrolled_at_ms: state.enrolled_at_ms,
            percent_complete: state.percent_complete,
            quizzes_passed: state.quizzes_passed,
            completed_lesson_ids: state.completed_lesson_ids,
        }
    }
}

/// Lesson progress query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_lesson_progress")]
pub struct ToolkitLessonProgress {
    #[id("progress_id")]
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

impl AuthorizedReadModel for ToolkitLessonProgress {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                "user",
                read()
                    .all_columns()
                    .rows(col("principal_id").eq(claim("x-user-id"))),
            )
            .grant("admin", read().all_columns())
    }
}

impl From<LessonProgressState> for ToolkitLessonProgress {
    fn from(state: LessonProgressState) -> Self {
        Self {
            progress_id: state.progress_id,
            enrollment_id: state.enrollment_id,
            course_id: state.course_id,
            lesson_id: state.lesson_id,
            principal_id: state.principal_id,
            status: state.status,
            started_at_ms: state.started_at_ms,
            completed_at_ms: state.completed_at_ms,
            quiz_score: state.quiz_score,
            quiz_passed: state.quiz_passed,
        }
    }
}

/// Certificate query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_certificates")]
pub struct ToolkitCertificates {
    #[id("certificate_id")]
    pub certificate_id: String,
    pub course_id: String,
    pub enrollment_id: String,
    pub principal_id: String,
    pub verification_code: String,
    pub issued_at_ms: i64,
    pub revoked: bool,
}

impl AuthorizedReadModel for ToolkitCertificates {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                "user",
                read()
                    .all_columns()
                    .rows(col("principal_id").eq(claim("x-user-id"))),
            )
            .grant("admin", read().all_columns())
    }
}

impl From<CertificateState> for ToolkitCertificates {
    fn from(state: CertificateState) -> Self {
        Self {
            certificate_id: state.certificate_id,
            course_id: state.course_id,
            enrollment_id: state.enrollment_id,
            principal_id: state.principal_id,
            verification_code: state.verification_code,
            issued_at_ms: state.issued_at_ms,
            revoked: state.revoked,
        }
    }
}
