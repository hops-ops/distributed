//! Projection descriptors and mutations for the learning feature.

use distributed::mutation::Mutation;
use distributed::mutation_file;
use distributed::projection::lower::{EventualOnly, ProjectionDescriptor};

macro_rules! save_mutation {
    ($fn_name:ident, $file:literal) => {
        #[allow(non_snake_case)]
        pub fn $fn_name() -> Mutation<()> {
            mutation_file!($file)
        }
    };
}

use crate::courses::{
    CertificateIssuedDomainEvent, CertificateRevokedDomainEvent, CourseArchivedDomainEvent,
    CourseCreatedDomainEvent, CourseModulesSetDomainEvent, CoursePublishedDomainEvent,
    EnrollmentCompletedDomainEvent, EnrollmentCreatedDomainEvent,
    EnrollmentProgressSyncedDomainEvent, EnrollmentWithdrawnDomainEvent,
    LessonProgressCompletedDomainEvent, LessonProgressQuizRecordedDomainEvent,
    LessonProgressStartedDomainEvent,
};
use crate::learning::read_models::{
    ToolkitCertificates, ToolkitCourses, ToolkitEnrollments, ToolkitLessonProgress,
};

save_mutation!(SaveCourse, "src/mutations/save_course.mutation.graphql");
save_mutation!(
    SaveEnrollment,
    "src/mutations/save_enrollment.mutation.graphql"
);
save_mutation!(
    SaveLessonProgress,
    "src/mutations/save_lesson_progress.mutation.graphql"
);
save_mutation!(
    SaveCertificate,
    "src/mutations/save_certificate.mutation.graphql"
);

distributed::projection! {
    pub const COURSES: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_courses",
        version: 1,
        model: ToolkitCourses,
        source: aggregate_snapshot,
        on {
            events: [
                CourseCreatedDomainEvent,
                CourseModulesSetDomainEvent,
                CoursePublishedDomainEvent,
                CourseArchivedDomainEvent,
            ],
            mutation: SaveCourse,
            input: { course: body },
        },
    };
}

distributed::projection! {
    pub const ENROLLMENTS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_enrollments",
        version: 1,
        model: ToolkitEnrollments,
        source: aggregate_snapshot,
        on {
            events: [
                EnrollmentCreatedDomainEvent,
                EnrollmentProgressSyncedDomainEvent,
                EnrollmentCompletedDomainEvent,
                EnrollmentWithdrawnDomainEvent,
            ],
            mutation: SaveEnrollment,
            input: { enrollment: body },
        },
    };
}

distributed::projection! {
    pub const LESSON_PROGRESS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_lesson_progress",
        version: 1,
        model: ToolkitLessonProgress,
        source: aggregate_snapshot,
        on {
            events: [
                LessonProgressStartedDomainEvent,
                LessonProgressCompletedDomainEvent,
                LessonProgressQuizRecordedDomainEvent,
            ],
            mutation: SaveLessonProgress,
            input: { progress: body },
        },
    };
}

distributed::projection! {
    pub const CERTIFICATES: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_certificates",
        version: 1,
        model: ToolkitCertificates,
        source: aggregate_snapshot,
        on {
            events: [
                CertificateIssuedDomainEvent,
                CertificateRevokedDomainEvent,
            ],
            mutation: SaveCertificate,
            input: { certificate: body },
        },
    };
}
