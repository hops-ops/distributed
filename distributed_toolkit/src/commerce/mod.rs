//! Billing accounts, subscriptions, and webhook receipts.
//!
//! Subscription changes stay independently mountable from notification
//! delivery and search indexing.

pub mod projections;
pub mod read_models;

pub use crate::billing::{apply_verified_webhook, BillingAccount, Subscription};
