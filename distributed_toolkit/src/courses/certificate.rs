//! Course certificates with deterministic verification codes.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use distributed_identity::crypto::sha256_hex;
use serde::{Deserialize, Serialize};

use crate::courses::course::Course;
use crate::courses::enrollment::{course_progress, Enrollment, EnrollmentStatus};
use crate::courses::progress::LessonProgress;
use crate::error::{require_nonempty, ToolkitError, ToolkitResult};

/// Public certificate state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct CertificateState {
    pub certificate_id: String,
    pub course_id: String,
    pub enrollment_id: String,
    pub principal_id: String,
    pub verification_code: String,
    pub issued_at_ms: i64,
    pub revoked: bool,
}

/// Issued once every required lesson is complete.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "certificate_id")]
pub struct Certificate {
    #[serde(skip, default)]
    pub entity: Entity,
    pub certificate_id: String,
    pub course_id: String,
    pub enrollment_id: String,
    pub principal_id: String,
    pub verification_code: String,
    pub issued_at_ms: i64,
    pub revoked: bool,
}

impl From<&Certificate> for CertificateState {
    fn from(certificate: &Certificate) -> Self {
        Self {
            certificate_id: certificate.certificate_id.clone(),
            course_id: certificate.course_id.clone(),
            enrollment_id: certificate.enrollment_id.clone(),
            principal_id: certificate.principal_id.clone(),
            verification_code: certificate.verification_code.clone(),
            issued_at_ms: certificate.issued_at_ms,
            revoked: certificate.revoked,
        }
    }
}

impl Certificate {
    pub fn is_created(&self) -> bool {
        !self.certificate_id.is_empty()
    }

    pub fn is_valid_code(&self, code: &str) -> bool {
        self.is_created() && !self.revoked && self.verification_code == code
    }
}

/// Deterministic verification code for a course completion.
pub fn verification_code_for(course_id: &str, principal_id: &str, enrollment_id: &str) -> String {
    sha256_hex(format!("certificate:{course_id}:{principal_id}:{enrollment_id}").as_bytes())
}

/// Deterministic certificate id for `(course_id, principal_id)`.
pub fn certificate_id_for(course_id: &str, principal_id: &str) -> String {
    sha256_hex(format!("certificate-id:{course_id}:{principal_id}").as_bytes())
}

#[sourced(
    entity,
    events = "CertificateEvent",
    aggregate_type = "toolkit.certificate",
    domain_state = CertificateState,
)]
impl Certificate {
    pub fn issue(
        &mut self,
        course: &Course,
        enrollment: &Enrollment,
        rows: &[LessonProgress],
        issued_at_ms: i64,
    ) -> ToolkitResult<()> {
        if !enrollment.is_created() {
            return Err(ToolkitError::rejected("enrollment not found"));
        }
        if enrollment.course_id != course.course_id {
            return Err(ToolkitError::rejected("enrollment does not match course"));
        }
        if enrollment.status == EnrollmentStatus::Withdrawn {
            return Err(ToolkitError::rejected("enrollment is withdrawn"));
        }
        let progress = course_progress(course, enrollment, rows)?;
        let complete = enrollment.status == EnrollmentStatus::Completed
            || (progress.percent_complete == 100 && enrollment.quizzes_passed);
        if !complete {
            return Err(ToolkitError::rejected(
                "required lessons and quizzes are not complete",
            ));
        }
        let certificate_id = certificate_id_for(&course.course_id, &enrollment.principal_id);
        let verification_code = verification_code_for(
            &course.course_id,
            &enrollment.principal_id,
            &enrollment.enrollment_id,
        );
        if self.is_created() {
            if self.certificate_id == certificate_id && !self.revoked {
                return Ok(());
            }
            return Err(ToolkitError::rejected("certificate already exists"));
        }
        self.record_issued(
            certificate_id,
            course.course_id.clone(),
            enrollment.enrollment_id.clone(),
            enrollment.principal_id.clone(),
            verification_code,
            issued_at_ms,
        )?;
        Ok(())
    }

    #[event("toolkit.certificate.issued", version = 1, domain)]
    fn record_issued(
        &mut self,
        certificate_id: String,
        course_id: String,
        enrollment_id: String,
        principal_id: String,
        verification_code: String,
        issued_at_ms: i64,
    ) {
        self.entity.set_id(&certificate_id);
        self.certificate_id = certificate_id;
        self.course_id = course_id;
        self.enrollment_id = enrollment_id;
        self.principal_id = principal_id;
        self.verification_code = verification_code;
        self.issued_at_ms = issued_at_ms;
        self.revoked = false;
    }

    pub fn revoke(&mut self) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("certificate not found"));
        }
        if self.revoked {
            return Ok(());
        }
        self.record_revoked()?;
        Ok(())
    }

    #[event("toolkit.certificate.revoked", version = 1, domain)]
    fn record_revoked(&mut self) {
        self.revoked = true;
    }

    pub fn verify(&self, code: &str) -> ToolkitResult<()> {
        let code = require_nonempty(code, "verification_code")?;
        if self.is_valid_code(&code) {
            Ok(())
        } else {
            Err(ToolkitError::rejected("certificate is not valid"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::courses::course::{CourseModule, CreateCourse, Lesson, LessonKind};
    use crate::courses::enrollment::Enrollment;
    use crate::courses::progress::{LessonAccess, LessonProgress};

    fn finished() -> (Course, Enrollment, Vec<LessonProgress>) {
        let mut course = Course::default();
        course
            .create(CreateCourse {
                course_id: "c1".into(),
                org_id: "org-1".into(),
                title: "Onboarding".into(),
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
                lessons: vec![Lesson {
                    lesson_id: "l1".into(),
                    title: "Intro".into(),
                    kind: LessonKind::Text,
                    content_ref: "text:intro".into(),
                    drip_delay_days: None,
                    required: true,
                    quiz_pass_percent: None,
                }],
            }])
            .unwrap();
        course.publish().unwrap();
        let mut enrollment = Enrollment::default();
        enrollment.enroll(&course, "alice", 1, true, 1).unwrap();
        let mut progress = LessonProgress::default();
        let access = |now_ms| LessonAccess {
            course: &course,
            enrollment: &enrollment,
            now_ms,
            completed_lesson_ids: &[],
            has_entitlement: true,
            member_level: 1,
        };
        progress.start("l1", access(2)).unwrap();
        progress.complete(access(3)).unwrap();
        enrollment
            .sync_progress(&course, std::slice::from_ref(&progress))
            .unwrap();
        (course, enrollment, vec![progress])
    }

    #[test]
    fn certificate_issues_once_with_deterministic_code_and_revokes() {
        let (course, enrollment, rows) = finished();
        let mut incomplete_enrollment = Enrollment::default();
        incomplete_enrollment
            .enroll(&course, "bob", 1, true, 1)
            .unwrap();
        let mut incomplete = Certificate::default();
        assert!(incomplete
            .issue(&course, &incomplete_enrollment, &[], 4)
            .is_err());
        // A completed enrollment already holds the lesson facts, so a later
        // partial row batch can still issue the certificate.
        let mut from_enrollment = Certificate::default();
        from_enrollment.issue(&course, &enrollment, &[], 4).unwrap();

        let mut certificate = Certificate::default();
        certificate.issue(&course, &enrollment, &rows, 4).unwrap();
        let code = certificate.verification_code.clone();
        assert_eq!(
            code,
            verification_code_for("c1", "alice", &enrollment.enrollment_id)
        );
        certificate.issue(&course, &enrollment, &rows, 5).unwrap();
        certificate.verify(&code).unwrap();
        certificate.revoke().unwrap();
        certificate.revoke().unwrap();
        assert!(certificate.verify(&code).is_err());
        assert!(!certificate.is_valid_code(&code));
    }
}
