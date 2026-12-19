//! Friends, blocks, mutes, and player mail.
//!
//! [`Relationship`] is one cell per player. Symmetric friendship is completed
//! across the two cells by [`crate::sagas::FriendRequest`] /
//! [`crate::sagas::FriendAccept`] / [`crate::sagas::FriendRemove`] /
//! [`crate::sagas::FriendBlock`]. [`PlayerMail`] is one inbox per player.

pub mod player_mail;
pub mod relationship;

pub use player_mail::{
    install_player_mail, mount_player_mail, ClaimMailInput, DeliverMailInput, MailAttachment,
    MailIdInput, MailMessage, PlayerMail, PlayerMailState, PLAYER_MAIL,
};
pub use relationship::{
    install_relationship, mount_relationship, RecordPeerInput, Relationship, RelationshipInitInput,
    RelationshipState, RelationshipTargetInput, RELATIONSHIP,
};
