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
pub use unlock::{drip_unlock_at_ms, lesson_is_unlocked, UnlockContext, DAY_MS};
