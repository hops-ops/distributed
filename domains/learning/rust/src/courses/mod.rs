//! Courses, enrollments, lesson progress, and certificates.

mod certificate;
mod course;
mod enrollment;
mod progress;
mod unlock;

pub use certificate::{
    certificate_id_for, verification_code_for, Certificate, CertificateIssuedDomainEvent,
    CertificateRevokedDomainEvent, CertificateState,
};
pub use course::{
    Course, CourseArchivedDomainEvent, CourseCreatedDomainEvent, CourseModule,
    CourseModulesSetDomainEvent, CoursePublishedDomainEvent, CourseState, CourseStatus,
    CreateCourse, Lesson, LessonKind,
};
pub use enrollment::{
    course_progress, enrollment_id_for, member_level_for, percent_complete, CourseProgress,
    Enrollment, EnrollmentCompletedDomainEvent, EnrollmentCreatedDomainEvent,
    EnrollmentProgressSyncedDomainEvent, EnrollmentState, EnrollmentStatus,
    EnrollmentWithdrawnDomainEvent,
};
pub use progress::{
    progress_id_for, LessonAccess, LessonProgress, LessonProgressCompletedDomainEvent,
    LessonProgressQuizRecordedDomainEvent, LessonProgressStartedDomainEvent, LessonProgressState,
    ProgressStatus,
};
pub use unlock::{
    drip_unlock_at_ms, lesson_content_ref, lesson_is_unlocked, public_catalog,
    public_catalog_from_modules, UnlockContext, DAY_MS,
};
