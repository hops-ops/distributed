//! GraphQL read models and RBAC for toolkit aggregates.
//!
//! Feature modules own the row types. This module re-exports them so existing
//! imports keep working.

pub use crate::access::read_models::*;
pub use crate::automation::read_models::*;
pub use crate::commerce::read_models::*;
pub use crate::community::read_models::*;
pub use crate::engagement::read_models::*;
pub use crate::learning::read_models::*;
pub use crate::messaging::read_models::*;

#[cfg(test)]
mod tests {
    use super::*;
    use distributed::graphql::AuthorizedReadModel;

    #[test]
    fn moderation_reviews_are_hidden_from_plain_users() {
        let permissions = ToolkitModerationReviews::permissions().by_role();
        assert!(!permissions.contains_key("user"));
        assert!(permissions.contains_key("moderator"));
    }

    #[test]
    fn agenda_jobs_expose_schedule_status_columns() {
        let row = ToolkitAgendaJobs {
            job_id: "j".into(),
            name: "digest".into(),
            target_command: "mail.send".into(),
            payload: serde_json::json!({}),
            spec: "every:300000".into(),
            status: "scheduled".into(),
            next_run_ms: Some(1),
            last_run_ms: None,
            run_count: 0,
            max_runs: None,
            last_error: None,
            metadata: serde_json::json!({}),
        };
        assert_eq!(row.status, "scheduled");
        assert!(ToolkitAgendaJobs::permissions()
            .by_role()
            .contains_key("machine"));
    }

    #[test]
    fn enrollments_are_scoped_to_the_principal() {
        let permissions = ToolkitEnrollments::permissions().by_role();
        assert!(permissions.contains_key("user"));
        assert!(permissions.contains_key("admin"));
        assert!(ToolkitCertificates::permissions()
            .by_role()
            .contains_key("user"));
    }

    #[test]
    fn course_catalog_omits_content_refs() {
        let course = crate::courses::CourseState {
            course_id: "c1".into(),
            org_id: "org-1".into(),
            title: "Onboarding".into(),
            description: String::new(),
            status: "published".into(),
            required_entitlement: Some("pro".into()),
            min_member_level: Some(1),
            sequential: true,
            modules: vec![crate::courses::CourseModule {
                module_id: "m1".into(),
                title: "Week 1".into(),
                drip_delay_days: Some(2),
                lessons: vec![crate::courses::Lesson {
                    lesson_id: "l1".into(),
                    title: "Intro".into(),
                    kind: crate::courses::LessonKind::Text,
                    content_ref: "secret:intro".into(),
                    drip_delay_days: None,
                    required: true,
                    quiz_pass_percent: None,
                }],
            }],
        };
        let row = ToolkitCourses::from(course);
        let catalog = row.catalog.to_string();
        assert!(!catalog.contains("secret:intro"));
        assert!(!catalog.contains("content_ref"));
        assert!(row.modules.to_string().contains("secret:intro"));
        assert!(ToolkitCourses::permissions().by_role().contains_key("user"));
        assert!(ToolkitPosts::permissions()
            .by_role()
            .contains_key("moderator"));
        assert!(ToolkitComments::permissions()
            .by_role()
            .contains_key("moderator"));
    }
}
