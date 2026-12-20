//! Content review, release, and generation jobs.
//!
//! [`crate::content_review`] records the moderator decision.
//! [`crate::content_release`] records the channel promotion.
//! [`crate::pipelines`] owns [`crate::GenerationJob`] and the worker adapter.

pub mod generation;
pub mod release;
pub mod review;

pub use generation::GenerationJob;
pub use release::ContentRelease;
pub use review::ContentReview;
