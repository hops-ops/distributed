//! Parties, guilds, friendships, and mail.

pub mod guild;
pub mod party;

pub use crate::sagas::{FriendAccept, FriendBlock, FriendRemove, FriendRequest, MailDeliver};
pub use crate::social;
