//! Web-app building blocks that sit on [`distributed`] and
//! [`distributed_identity`].
//!
//! Identity, tenancy, and entitlements live in `distributed_identity` so MCP
//! servers and automation workers can depend on that crate alone. This crate
//! adds feature flags, outbound webhooks, moderation reviews, notifications,
//! billing, search, community, courses, gamification, nurture, and the agenda.js-style command scheduler.

pub use distributed_domain_access::access;
pub use distributed_domain_access::entitlements;
pub use distributed_domain_automation::agenda;
pub use distributed_domain_automation::automation;
pub use distributed_domain_billing::billing;
pub use distributed_domain_billing::commerce;
pub use distributed_domain_community::community;
pub use distributed_domain_discovery::discovery;
/// Original combined points and campaign imports.
pub mod engagement {
    pub use distributed_domain_engagement::engagement::*;
    pub use distributed_domain_nurture::{
        Contact, DripCampaign, DripCampaignSaga, Referral, Segment, Waitlist,
    };
    pub mod projections {
        pub use distributed_domain_engagement::projections::*;
        pub use distributed_domain_nurture::projections::*;
    }
    pub mod read_models {
        pub use distributed_domain_engagement::read_models::*;
        pub use distributed_domain_nurture::read_models::*;
    }
}
pub use distributed_domain_engagement::gamification;
pub use distributed_domain_learning::courses;
pub use distributed_domain_learning::learning;
pub use distributed_domain_moderation::moderation;
pub use distributed_domain_notifications::messaging;
pub use distributed_domain_notifications::notifications;
pub use distributed_domain_nurture::nurture;
pub use distributed_domain_support::error;
pub mod projections;
pub use distributed_identity::rbac;
pub mod read_models;
pub use distributed_domain_automation::webhooks;
pub use distributed_domain_discovery::search;
pub use distributed_domain_support::time;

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
