//! Directional block from one account to another.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use crate::crypto::sha256_hex;
use crate::error::{require_nonempty, IdentityError, IdentityResult};

/// Public directional block state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct BlockState {
    pub block_id: String,
    pub blocker_id: String,
    pub blocked_id: String,
    pub active: bool,
}

/// One account blocking another. The reverse direction is a separate stream.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "block_id")]
pub struct Block {
    #[serde(skip, default)]
    pub entity: Entity,
    pub block_id: String,
    pub blocker_id: String,
    pub blocked_id: String,
    pub active: bool,
}

impl From<&Block> for BlockState {
    fn from(block: &Block) -> Self {
        Self {
            block_id: block.block_id.clone(),
            blocker_id: block.blocker_id.clone(),
            blocked_id: block.blocked_id.clone(),
            active: block.active,
        }
    }
}

/// Stable block id for one direction.
pub fn block_id_for(blocker_id: &str, blocked_id: &str) -> String {
    let mut bytes = Vec::with_capacity(blocker_id.len() + blocked_id.len() + 1);
    bytes.extend_from_slice(blocker_id.as_bytes());
    bytes.push(0);
    bytes.extend_from_slice(blocked_id.as_bytes());
    sha256_hex(&bytes)
}

#[sourced(
    entity,
    events = "BlockEvent",
    aggregate_type = "identity.block",
    domain_state = BlockState,
)]
impl Block {
    pub fn block(
        &mut self,
        blocker_id: impl Into<String>,
        blocked_id: impl Into<String>,
    ) -> IdentityResult<()> {
        let blocker_id = require_nonempty(&blocker_id.into(), "blocker_id")?;
        let blocked_id = require_nonempty(&blocked_id.into(), "blocked_id")?;
        if blocker_id == blocked_id {
            return Err(IdentityError::rejected("cannot block yourself"));
        }
        let block_id = block_id_for(&blocker_id, &blocked_id);
        if self.active && self.block_id == block_id {
            return Ok(());
        }
        self.record_blocked(block_id, blocker_id, blocked_id)?;
        Ok(())
    }

    #[event("identity.block.blocked", version = 1, domain)]
    fn record_blocked(&mut self, block_id: String, blocker_id: String, blocked_id: String) {
        self.entity.set_id(&block_id);
        self.block_id = block_id;
        self.blocker_id = blocker_id;
        self.blocked_id = blocked_id;
        self.active = true;
    }
}
