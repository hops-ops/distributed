//! Course enrollment, progress, and certificate lifecycle.

use distributed::{AggregateBuilder, InMemoryRepository};
use distributed_toolkit::courses::{
    Certificate, Course, CourseModule, CreateCourse, Enrollment, Lesson, LessonAccess, LessonKind,
    LessonProgress,
};

fn published_course() -> Course {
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
    course
}

fn access<'a>(course: &'a Course, enrollment: &'a Enrollment, now_ms: i64) -> LessonAccess<'a> {
    LessonAccess {
        course,
        enrollment,
        now_ms,
        completed_lesson_ids: &[],
        has_entitlement: true,
        member_level: 1,
    }
}

#[tokio::test]
async fn enroll_complete_and_issue_certificate() {
    let course = published_course();
    let courses = InMemoryRepository::new().aggregate::<Course>();
    let mut stored = course.clone();
    courses.publish_events().commit(&mut stored).await.unwrap();

    let enrollments = InMemoryRepository::new().aggregate::<Enrollment>();
    let mut enrollment = Enrollment::default();
    enrollment.enroll(&course, "alice", 1, true, 1).unwrap();

    let progress_repo = InMemoryRepository::new().aggregate::<LessonProgress>();
    let mut progress = LessonProgress::default();
    progress
        .start("l1", access(&course, &enrollment, 2))
        .unwrap();
    progress.complete(access(&course, &enrollment, 3)).unwrap();
    progress_repo
        .publish_events()
        .commit(&mut progress)
        .await
        .unwrap();

    enrollment
        .sync_progress(&course, std::slice::from_ref(&progress))
        .unwrap();
    enrollments
        .publish_events()
        .commit(&mut enrollment)
        .await
        .unwrap();
    assert_eq!(enrollment.percent_complete, 100);

    let certificates = InMemoryRepository::new().aggregate::<Certificate>();
    let mut certificate = Certificate::default();
    certificate
        .issue(&course, &enrollment, &[progress], 4)
        .unwrap();
    let code = certificate.verification_code.clone();
    certificates
        .publish_events()
        .commit(&mut certificate)
        .await
        .unwrap();
    let loaded = certificates
        .get(&certificate.certificate_id)
        .await
        .unwrap()
        .unwrap();
    loaded.verify(&code).unwrap();
}
