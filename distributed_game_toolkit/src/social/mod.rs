//! Friends, blocks, mutes, and player mail.
//!
//! [`Relationship`] is one cell per player and the persisted owner of the
//! friend graph and directional block/mute lists. [`policy`] is the portable
//! rule set communication settings, invitations, and voice consult.
//! Symmetric friendship is completed across the two cells by
//! [`crate::sagas::FriendRequest`] / [`crate::sagas::FriendAccept`] /
//! [`crate::sagas::FriendRemove`] / [`crate::sagas::FriendBlock`].
//! [`PlayerMail`] is one inbox per player.

#[path = "../groups/mail.rs"]
pub mod player_mail;
pub mod policy;
#[path = "../groups/relationship.rs"]
pub mod relationship;

pub use player_mail::{
    install_player_mail, mount_player_mail, ClaimMailInput, DeliverMailInput, MailAttachment,
    MailIdInput, MailMessage, PlayerMail, PlayerMailState, PLAYER_MAIL,
};
pub use policy::{
    invitation_allowed, reconcile_blocks, voice_allowed, whisper_allowed, SocialSafety,
};
pub use relationship::{
    install_relationship, mount_relationship, RecordPeerInput, Relationship, RelationshipInitInput,
    RelationshipState, RelationshipTargetInput, RELATIONSHIP,
};
