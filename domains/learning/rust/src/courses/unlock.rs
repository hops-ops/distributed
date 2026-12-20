//! Drip, sequential, and entitlement unlock rules.

use crate::courses::course::{Course, CourseStatus, Lesson};

/// Milliseconds in one UTC day. Compatible with agenda delays expressed in days.
pub const DAY_MS: i64 = 86_400_000;

/// Instant a drip delay elapses after enrollment.
pub fn drip_unlock_at_ms(enrolled_at_ms: i64, drip_delay_days: u32) -> i64 {
    enrolled_at_ms.saturating_add(i64::from(drip_delay_days).saturating_mul(DAY_MS))
}

/// Inputs the unlock check needs besides the course catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnlockContext<'a> {
    pub enrolled_at_ms: i64,
    pub now_ms: i64,
    pub completed_lesson_ids: &'a [String],
    pub has_entitlement: bool,
    pub member_level: u32,
}

/// Resolve a lesson `content_ref` only when the enrollment may open it.
pub fn lesson_content_ref<'a>(
    course: &'a Course,
    lesson_id: &str,
    ctx: &UnlockContext<'_>,
) -> crate::error::ToolkitResult<&'a str> {
    if !lesson_is_unlocked(course, lesson_id, ctx) {
        return Err(crate::error::ToolkitError::rejected("lesson is locked"));
    }
    course
        .lesson(lesson_id)
        .map(|lesson| lesson.content_ref.as_str())
        .ok_or_else(|| crate::error::ToolkitError::rejected("lesson not found"))
}

/// Catalog modules with lesson metadata and no `content_ref`.
pub fn public_catalog(course: &Course) -> Vec<serde_json::Value> {
    public_catalog_from_modules(&course.modules)
}

/// Catalog modules with lesson metadata and no `content_ref`.
pub fn public_catalog_from_modules(
    modules: &[crate::courses::course::CourseModule],
) -> Vec<serde_json::Value> {
    modules
        .iter()
        .map(|module| {
            serde_json::json!({
                "module_id": module.module_id,
                "title": module.title,
                "drip_delay_days": module.drip_delay_days,
                "lessons": module.lessons.iter().map(|lesson| {
                    serde_json::json!({
                        "lesson_id": lesson.lesson_id,
                        "title": lesson.title,
                        "kind": lesson.kind.as_str(),
                        "drip_delay_days": lesson.drip_delay_days,
                        "required": lesson.required,
                        "quiz_pass_percent": lesson.quiz_pass_percent,
                    })
                }).collect::<Vec<_>>(),
            })
        })
        .collect()
}

/// Whether `lesson_id` is visible / startable for this enrollment.
pub fn lesson_is_unlocked(course: &Course, lesson_id: &str, ctx: &UnlockContext<'_>) -> bool {
    if !course.is_created() || course.status != CourseStatus::Published {
        return false;
    }
    if let Some(required) = course.required_entitlement.as_deref() {
        if !required.is_empty() && !ctx.has_entitlement {
            return false;
        }
    }
    if course
        .min_member_level
        .is_some_and(|min| ctx.member_level < min)
    {
        return false;
    }
    let Some((module_index, lesson_index, module_drip, lesson)) = locate(course, lesson_id) else {
        return false;
    };
    let delay = module_drip.max(lesson.drip_delay_days.unwrap_or(0));
    if ctx.now_ms < drip_unlock_at_ms(ctx.enrolled_at_ms, delay) {
        return false;
    }
    if course.sequential && !previous_required_complete(course, module_index, lesson_index, ctx) {
        return false;
    }
    true
}

fn locate<'a>(course: &'a Course, lesson_id: &str) -> Option<(usize, usize, u32, &'a Lesson)> {
    for (module_index, module) in course.modules.iter().enumerate() {
        for (lesson_index, lesson) in module.lessons.iter().enumerate() {
            if lesson.lesson_id == lesson_id {
                return Some((
                    module_index,
                    lesson_index,
                    module.drip_delay_days.unwrap_or(0),
                    lesson,
                ));
            }
        }
    }
    None
}

fn previous_required_complete(
    course: &Course,
    module_index: usize,
    lesson_index: usize,
    ctx: &UnlockContext<'_>,
) -> bool {
    for (mi, module) in course.modules.iter().enumerate() {
        for (li, lesson) in module.lessons.iter().enumerate() {
            if mi > module_index || (mi == module_index && li >= lesson_index) {
                return true;
            }
            if lesson.required
                && !ctx
                    .completed_lesson_ids
                    .iter()
                    .any(|id| id == &lesson.lesson_id)
            {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::courses::course::{CourseModule, CreateCourse, LessonKind};

    fn published_course(sequential: bool) -> Course {
        let mut course = Course::default();
        course
            .create(CreateCourse {
                course_id: "c1".into(),
                org_id: "org-1".into(),
                title: "Onboarding".into(),
                description: "Start here".into(),
                required_entitlement: Some("pro".into()),
                min_member_level: Some(1),
                sequential,
            })
            .unwrap();
        course
            .set_modules(vec![CourseModule {
                module_id: "m1".into(),
                title: "Week 1".into(),
                drip_delay_days: Some(0),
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
                        title: "Quiz".into(),
                        kind: LessonKind::Quiz,
                        content_ref: "quiz:1".into(),
                        drip_delay_days: Some(2),
                        required: true,
                        quiz_pass_percent: Some(80),
                    },
                ],
            }])
            .unwrap();
        course.publish().unwrap();
        course
    }

    #[test]
    fn drip_and_entitlement_gate_lesson_access() {
        let course = published_course(false);
        let enrolled_at = 1_000;
        let locked = UnlockContext {
            enrolled_at_ms: enrolled_at,
            now_ms: enrolled_at + DAY_MS,
            completed_lesson_ids: &[],
            has_entitlement: true,
            member_level: 1,
        };
        assert!(lesson_is_unlocked(&course, "l1", &locked));
        assert!(!lesson_is_unlocked(&course, "l2", &locked));
        let later = UnlockContext {
            now_ms: enrolled_at + 2 * DAY_MS,
            ..locked.clone()
        };
        assert!(lesson_is_unlocked(&course, "l2", &later));
        let unpaid = UnlockContext {
            has_entitlement: false,
            now_ms: enrolled_at + 2 * DAY_MS,
            ..locked.clone()
        };
        assert!(!lesson_is_unlocked(&course, "l1", &unpaid));
        let junior = UnlockContext {
            member_level: 0,
            now_ms: enrolled_at + 2 * DAY_MS,
            ..locked
        };
        assert!(!lesson_is_unlocked(&course, "l1", &junior));
    }

    #[test]
    fn sequential_unlock_requires_prior_required_lessons() {
        let course = published_course(true);
        let enrolled_at = 0;
        let first = UnlockContext {
            enrolled_at_ms: enrolled_at,
            now_ms: 3 * DAY_MS,
            completed_lesson_ids: &[],
            has_entitlement: true,
            member_level: 1,
        };
        assert!(lesson_is_unlocked(&course, "l1", &first));
        assert!(!lesson_is_unlocked(&course, "l2", &first));
        let done = ["l1".to_string()];
        let second = UnlockContext {
            completed_lesson_ids: &done,
            ..first
        };
        assert!(lesson_is_unlocked(&course, "l2", &second));
    }

    #[test]
    fn content_ref_requires_unlock_and_catalog_omits_it() {
        let course = published_course(false);
        let enrolled_at = 1_000;
        let locked = UnlockContext {
            enrolled_at_ms: enrolled_at,
            now_ms: enrolled_at + DAY_MS,
            completed_lesson_ids: &[],
            has_entitlement: true,
            member_level: 1,
        };
        assert_eq!(
            lesson_content_ref(&course, "l1", &locked).unwrap(),
            "text:intro"
        );
        assert!(lesson_content_ref(&course, "l2", &locked).is_err());
        let unpaid = UnlockContext {
            has_entitlement: false,
            ..locked.clone()
        };
        assert!(lesson_content_ref(&course, "l1", &unpaid).is_err());

        let catalog = public_catalog(&course);
        let encoded = serde_json::to_string(&catalog).unwrap();
        assert!(!encoded.contains("content_ref"));
        assert!(!encoded.contains("text:intro"));
        assert!(encoded.contains("l1"));
    }
}
