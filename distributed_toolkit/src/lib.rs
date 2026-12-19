//! Web-app building blocks that sit on [`distributed`] and
//! [`distributed_identity`].
//!
//! Identity, tenancy, and entitlements live in `distributed_identity` so MCP
//! servers and automation workers can depend on that crate alone. This crate
//! adds feature flags, outbound webhooks, moderation reviews, notifications,
//! billing, search, community, courses, gamification, nurture, and the agenda.js-style command scheduler.

pub mod access;
pub mod agenda;
pub mod automation;
pub mod billing;
pub mod commerce;
pub mod community;
pub mod courses;
pub mod discovery;
pub mod engagement;
pub mod entitlements;
pub mod error;
pub mod gamification;
pub mod learning;
pub mod messaging;
pub mod moderation;
pub mod notifications;
pub mod nurture;
pub mod projections;
pub mod rbac;
pub mod read_models;
pub mod search;
pub mod time;
pub mod webhooks;

pub use agenda::Agenda;
pub use billing::{BillingAccount, Subscription};
pub use community::{Board, Comment, CommunityEvent, Post, Reaction};
pub use courses::{Certificate, Course, Enrollment, LessonProgress};
pub use distributed_identity as identity;
pub use entitlements::FeatureFlag;
pub use error::ToolkitError;
pub use gamification::{Achievement, CommunityLeaderboard, PointsLedger, Streak};
pub use moderation::ModerationReview;
pub use notifications::{Notification, NotificationPreference};
pub use nurture::{Contact, DripCampaign, DripCampaignSaga, Referral, Segment, Waitlist};
pub use webhooks::WebhookEndpoint;
