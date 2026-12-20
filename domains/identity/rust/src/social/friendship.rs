//! Friendship between two accounts.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use crate::crypto::sha256_hex;
use crate::error::{require_nonempty, IdentityError, IdentityResult};

/// Stable friendship id for an unordered pair of accounts.
pub fn friendship_id_for(left: &str, right: &str) -> String {
    let (a, b) = if left <= right {
        (left, right)
    } else {
        (right, left)
    };
    let mut bytes = Vec::with_capacity(a.len() + b.len() + 1);
    bytes.extend_from_slice(a.as_bytes());
    bytes.push(0);
    bytes.extend_from_slice(b.as_bytes());
    sha256_hex(&bytes)
}

/// Public friendship state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct FriendshipState {
    pub friendship_id: String,
    pub requester_id: String,
    pub addressee_id: String,
    pub status: String,
}

/// Friendship between two accounts.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "friendship_id")]
pub struct Friendship {
    #[serde(skip, default)]
    pub entity: Entity,
    pub friendship_id: String,
    pub requester_id: String,
    pub addressee_id: String,
    pub accepted: bool,
}

impl From<&Friendship> for FriendshipState {
    fn from(friendship: &Friendship) -> Self {
        Self {
            friendship_id: friendship.friendship_id.clone(),
            requester_id: friendship.requester_id.clone(),
            addressee_id: friendship.addressee_id.clone(),
            status: if friendship.accepted {
                "accepted".into()
            } else if friendship.friendship_id.is_empty() {
                String::new()
            } else {
                "pending".into()
            },
        }
    }
}

#[sourced(
    entity,
    events = "FriendshipEvent",
    aggregate_type = "identity.friendship",
    domain_state = FriendshipState,
)]
impl Friendship {
    pub fn request(
        &mut self,
        requester_id: impl Into<String>,
        addressee_id: impl Into<String>,
    ) -> IdentityResult<()> {
        let requester_id = require_nonempty(&requester_id.into(), "requester_id")?;
        let addressee_id = require_nonempty(&addressee_id.into(), "addressee_id")?;
        if requester_id == addressee_id {
            return Err(IdentityError::rejected("cannot friend yourself"));
        }
        let friendship_id = friendship_id_for(&requester_id, &addressee_id);
        if !self.friendship_id.is_empty() {
            if self.friendship_id == friendship_id {
                return Ok(());
            }
            return Err(IdentityError::rejected("friendship already exists"));
        }
        self.record_requested(friendship_id, requester_id, addressee_id)?;
        Ok(())
    }

    #[event("identity.friendship.requested", version = 1, domain)]
    fn record_requested(
        &mut self,
        friendship_id: String,
        requester_id: String,
        addressee_id: String,
    ) {
        self.entity.set_id(&friendship_id);
        self.friendship_id = friendship_id;
        self.requester_id = requester_id;
        self.addressee_id = addressee_id;
        self.accepted = false;
    }

    pub fn accept(&mut self, actor_id: &str) -> IdentityResult<()> {
        if self.friendship_id.is_empty() {
            return Err(IdentityError::rejected("friendship not found"));
        }
        if actor_id != self.addressee_id {
            return Err(IdentityError::rejected("only the addressee can accept"));
        }
        if self.accepted {
            return Ok(());
        }
        self.record_accepted()?;
        Ok(())
    }

    #[event("identity.friendship.accepted", version = 1, domain)]
    fn record_accepted(&mut self) {
        self.accepted = true;
    }
}
