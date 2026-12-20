//! Course catalog: modules, lessons, publish/archive.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use crate::error::{require_nonempty, ToolkitError, ToolkitResult};

/// Course lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CourseStatus {
    #[default]
    Draft,
    Published,
    Archived,
}

impl CourseStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Published => "published",
            Self::Archived => "archived",
        }
    }
}

/// Lesson media kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LessonKind {
    Video,
    Text,
    Quiz,
    Downloadable,
}

impl LessonKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Text => "text",
            Self::Quiz => "quiz",
            Self::Downloadable => "downloadable",
        }
    }
}

/// One lesson inside a module.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lesson {
    pub lesson_id: String,
    pub title: String,
    pub kind: LessonKind,
    pub content_ref: String,
    pub drip_delay_days: Option<u32>,
    pub required: bool,
    pub quiz_pass_percent: Option<u8>,
}

/// Ordered module of lessons.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CourseModule {
    pub module_id: String,
    pub title: String,
    pub drip_delay_days: Option<u32>,
    pub lessons: Vec<Lesson>,
}

/// Public course state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct CourseState {
    pub course_id: String,
    pub org_id: String,
    pub title: String,
    pub description: String,
    pub status: String,
    pub required_entitlement: Option<String>,
    pub min_member_level: Option<u32>,
    pub sequential: bool,
    pub modules: Vec<CourseModule>,
}

/// Structured course catalog.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "course_id")]
pub struct Course {
    #[serde(skip, default)]
    pub entity: Entity,
    pub course_id: String,
    pub org_id: String,
    pub title: String,
    pub description: String,
    pub status: CourseStatus,
    pub required_entitlement: Option<String>,
    pub min_member_level: Option<u32>,
    pub sequential: bool,
    pub modules: Vec<CourseModule>,
}

impl From<&Course> for CourseState {
    fn from(course: &Course) -> Self {
        Self {
            course_id: course.course_id.clone(),
            org_id: course.org_id.clone(),
            title: course.title.clone(),
            description: course.description.clone(),
            status: course.status.as_str().into(),
            required_entitlement: course.required_entitlement.clone(),
            min_member_level: course.min_member_level,
            sequential: course.sequential,
            modules: course.modules.clone(),
        }
    }
}

impl Course {
    pub fn is_created(&self) -> bool {
        !self.course_id.is_empty()
    }

    pub fn lesson(&self, lesson_id: &str) -> Option<&Lesson> {
        self.modules
            .iter()
            .flat_map(|module| module.lessons.iter())
            .find(|lesson| lesson.lesson_id == lesson_id)
    }

    pub fn required_lesson_ids(&self) -> Vec<String> {
        self.modules
            .iter()
            .flat_map(|module| module.lessons.iter())
            .filter(|lesson| lesson.required)
            .map(|lesson| lesson.lesson_id.clone())
            .collect()
    }

    pub fn quiz_lesson_ids(&self) -> Vec<String> {
        self.modules
            .iter()
            .flat_map(|module| module.lessons.iter())
            .filter(|lesson| lesson.kind == LessonKind::Quiz)
            .map(|lesson| lesson.lesson_id.clone())
            .collect()
    }
}

/// Create payload for a course.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateCourse {
    pub course_id: String,
    pub org_id: String,
    pub title: String,
    pub description: String,
    pub required_entitlement: Option<String>,
    pub min_member_level: Option<u32>,
    pub sequential: bool,
}

fn validate_modules(modules: &[CourseModule]) -> ToolkitResult<Vec<CourseModule>> {
    if modules.is_empty() {
        return Err(ToolkitError::rejected("course needs at least one module"));
    }
    let mut seen_modules = Vec::new();
    let mut seen_lessons = Vec::new();
    let mut out = Vec::new();
    for module in modules {
        let module_id = require_nonempty(&module.module_id, "module_id")?;
        if seen_modules.iter().any(|id| id == &module_id) {
            return Err(ToolkitError::rejected("duplicate module_id"));
        }
        seen_modules.push(module_id.clone());
        let title = require_nonempty(&module.title, "module title")?;
        if module.lessons.is_empty() {
            return Err(ToolkitError::rejected("module needs at least one lesson"));
        }
        let mut lessons = Vec::new();
        for lesson in &module.lessons {
            let lesson_id = require_nonempty(&lesson.lesson_id, "lesson_id")?;
            if seen_lessons.iter().any(|id| id == &lesson_id) {
                return Err(ToolkitError::rejected("duplicate lesson_id"));
            }
            seen_lessons.push(lesson_id.clone());
            if let Some(pass) = lesson.quiz_pass_percent {
                if pass > 100 {
                    return Err(ToolkitError::rejected("quiz_pass_percent must be <= 100"));
                }
            }
            lessons.push(Lesson {
                lesson_id,
                title: require_nonempty(&lesson.title, "lesson title")?,
                kind: lesson.kind,
                content_ref: require_nonempty(&lesson.content_ref, "content_ref")?,
                drip_delay_days: lesson.drip_delay_days,
                required: lesson.required,
                quiz_pass_percent: lesson.quiz_pass_percent,
            });
        }
        out.push(CourseModule {
            module_id,
            title,
            drip_delay_days: module.drip_delay_days,
            lessons,
        });
    }
    Ok(out)
}

#[sourced(
    entity,
    events = "CourseEvent",
    aggregate_type = "toolkit.course",
    domain_state = CourseState,
)]
impl Course {
    pub fn create(&mut self, spec: CreateCourse) -> ToolkitResult<()> {
        if self.is_created() {
            return Err(ToolkitError::rejected("course already exists"));
        }
        let spec = CreateCourse {
            course_id: require_nonempty(&spec.course_id, "course_id")?,
            org_id: require_nonempty(&spec.org_id, "org_id")?,
            title: require_nonempty(&spec.title, "title")?,
            description: spec.description.trim().to_string(),
            required_entitlement: match spec.required_entitlement {
                Some(key) => Some(require_nonempty(&key, "required_entitlement")?),
                None => None,
            },
            min_member_level: spec.min_member_level,
            sequential: spec.sequential,
        };
        self.record_created(spec)?;
        Ok(())
    }

    #[event("toolkit.course.created", version = 1, domain)]
    fn record_created(&mut self, spec: CreateCourse) {
        self.entity.set_id(&spec.course_id);
        self.course_id = spec.course_id;
        self.org_id = spec.org_id;
        self.title = spec.title;
        self.description = spec.description;
        self.status = CourseStatus::Draft;
        self.required_entitlement = spec.required_entitlement;
        self.min_member_level = spec.min_member_level;
        self.sequential = spec.sequential;
        self.modules = Vec::new();
    }

    pub fn set_modules(&mut self, modules: Vec<CourseModule>) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("course not found"));
        }
        if self.status == CourseStatus::Archived {
            return Err(ToolkitError::rejected("archived course cannot be edited"));
        }
        let modules = validate_modules(&modules)?;
        if self.modules == modules {
            return Ok(());
        }
        self.record_modules_set(modules)?;
        Ok(())
    }

    #[event("toolkit.course.modules_set", version = 1, domain)]
    fn record_modules_set(&mut self, modules: Vec<CourseModule>) {
        self.modules = modules;
    }

    pub fn publish(&mut self) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("course not found"));
        }
        if self.status == CourseStatus::Archived {
            return Err(ToolkitError::rejected(
                "archived course cannot be published",
            ));
        }
        if self.modules.is_empty() {
            return Err(ToolkitError::rejected(
                "publish requires at least one module",
            ));
        }
        if self.status == CourseStatus::Published {
            return Ok(());
        }
        self.record_published()?;
        Ok(())
    }

    #[event("toolkit.course.published", version = 1, domain)]
    fn record_published(&mut self) {
        self.status = CourseStatus::Published;
    }

    pub fn archive(&mut self) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("course not found"));
        }
        if self.status == CourseStatus::Archived {
            return Ok(());
        }
        self.record_archived()?;
        Ok(())
    }

    #[event("toolkit.course.archived", version = 1, domain)]
    fn record_archived(&mut self) {
        self.status = CourseStatus::Archived;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_module() -> CourseModule {
        CourseModule {
            module_id: "m1".into(),
            title: "Week 1".into(),
            drip_delay_days: Some(0),
            lessons: vec![Lesson {
                lesson_id: "l1".into(),
                title: "Intro".into(),
                kind: LessonKind::Video,
                content_ref: "video:intro".into(),
                drip_delay_days: None,
                required: true,
                quiz_pass_percent: None,
            }],
        }
    }

    #[test]
    fn publish_requires_modules_and_archive_is_idempotent() {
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
        assert!(course.publish().is_err());
        course.set_modules(vec![sample_module()]).unwrap();
        course.set_modules(vec![sample_module()]).unwrap();
        course.publish().unwrap();
        course.publish().unwrap();
        assert_eq!(course.status, CourseStatus::Published);
        course.archive().unwrap();
        course.archive().unwrap();
        assert_eq!(course.status, CourseStatus::Archived);
        assert!(course.set_modules(vec![sample_module()]).is_err());
    }
}
