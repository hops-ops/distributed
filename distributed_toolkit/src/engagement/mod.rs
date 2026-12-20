//! Points, streaks, achievements, and nurture campaigns.
//!
//! Points and streaks do not depend on marketing consent. Campaign enrollment
//! checks that the actor can manage the contact and the campaign.

pub mod projections;
pub mod read_models;

pub use crate::gamification::{Achievement, CommunityLeaderboard, PointsLedger, Streak};
pub use crate::nurture::{Contact, DripCampaign, DripCampaignSaga, Referral, Segment, Waitlist};
