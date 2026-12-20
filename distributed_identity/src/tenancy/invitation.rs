//! Organization invitations.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use crate::crypto::sha256_hex;
use crate::error::{require_nonempty, IdentityError, IdentityResult};
use crate::rbac::OrgRole;

/// Invitation status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum InvitationStatus {
    #[default]
    Pending,
    Accepted,
    Revoked,
}

/// Public invitation state (token hash omitted).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct InvitationState {
    pub invitation_id: String,
    pub org_id: String,
    pub email: String,
    pub role: String,
    pub expires_at_ms: i64,
    pub status: String,
    pub accepted_by: Option<String>,
}

/// Organization invitation with hashed token, role, expiry, accept and revoke.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "invitation_id")]
pub struct Invitation {
    #[serde(skip, default)]
    pub entity: Entity,
    pub invitation_id: String,
    pub org_id: String,
    pub email: String,
    pub role: OrgRole,
    pub token_hash: String,
    pub expires_at_ms: i64,
    pub status: InvitationStatus,
    pub accepted_by: Option<String>,
}

impl From<&Invitation> for InvitationState {
    fn from(invite: &Invitation) -> Self {
        Self {
            invitation_id: invite.invitation_id.clone(),
            org_id: invite.org_id.clone(),
            email: invite.email.clone(),
            role: invite.role.as_str().into(),
            expires_at_ms: invite.expires_at_ms,
            status: match invite.status {
                InvitationStatus::Pending => "pending".into(),
                InvitationStatus::Accepted => "accepted".into(),
                InvitationStatus::Revoked => "revoked".into(),
            },
            accepted_by: invite.accepted_by.clone(),
        }
    }
}

impl Invitation {
    pub fn is_created(&self) -> bool {
        !self.invitation_id.is_empty()
    }
}

#[sourced(
    entity,
    events = "InvitationEvent",
    aggregate_type = "identity.invitation",
    domain_state = InvitationState,
)]
impl Invitation {
    pub fn create(
        &mut self,
        invitation_id: impl Into<String>,
        org_id: impl Into<String>,
        email: impl Into<String>,
        role: OrgRole,
        token: &str,
        expires_at_ms: i64,
    ) -> IdentityResult<()> {
        if self.is_created() {
            return Err(IdentityError::rejected("invitation already exists"));
        }
        if role == OrgRole::Owner {
            return Err(IdentityError::rejected("cannot invite an owner"));
        }
        let invitation_id = require_nonempty(&invitation_id.into(), "invitation_id")?;
        let org_id = require_nonempty(&org_id.into(), "org_id")?;
        let email = require_nonempty(&email.into(), "email")?;
        if token.trim().is_empty() {
            return Err(IdentityError::rejected("token must not be empty"));
        }
        self.record_created(
            invitation_id,
            org_id,
            email,
            role,
            sha256_hex(token.as_bytes()),
            expires_at_ms,
        )?;
        Ok(())
    }

    #[event("identity.invitation.created", version = 1, domain)]
    fn record_created(
        &mut self,
        invitation_id: String,
        org_id: String,
        email: String,
        role: OrgRole,
        token_hash: String,
        expires_at_ms: i64,
    ) {
        self.entity.set_id(&invitation_id);
        self.invitation_id = invitation_id;
        self.org_id = org_id;
        self.email = email;
        self.role = role;
        self.token_hash = token_hash;
        self.expires_at_ms = expires_at_ms;
        self.status = InvitationStatus::Pending;
        self.accepted_by = None;
    }

    pub fn accept(&mut self, token: &str, user_id: &str, now_ms: i64) -> IdentityResult<()> {
        if !self.is_created() {
            return Err(IdentityError::rejected("invitation not found"));
        }
        if self.status == InvitationStatus::Accepted && self.accepted_by.as_deref() == Some(user_id)
        {
            return Ok(());
        }
        if self.status != InvitationStatus::Pending {
            return Err(IdentityError::rejected("invitation is not pending"));
        }
        if now_ms >= self.expires_at_ms {
            return Err(IdentityError::rejected("invitation has expired"));
        }
        if self.token_hash != sha256_hex(token.as_bytes()) {
            return Err(IdentityError::rejected("invitation token mismatch"));
        }
        let user_id = require_nonempty(user_id, "user_id")?;
        self.record_accepted(user_id)?;
        Ok(())
    }

    #[event("identity.invitation.accepted", version = 1, domain)]
    fn record_accepted(&mut self, user_id: String) {
        self.status = InvitationStatus::Accepted;
        self.accepted_by = Some(user_id);
    }

    pub fn revoke(&mut self) -> IdentityResult<()> {
        if !self.is_created() {
            return Err(IdentityError::rejected("invitation not found"));
        }
        if self.status == InvitationStatus::Revoked {
            return Ok(());
        }
        if self.status == InvitationStatus::Accepted {
            return Err(IdentityError::rejected(
                "accepted invitation cannot be revoked",
            ));
        }
        self.record_revoked()?;
        Ok(())
    }

    #[event("identity.invitation.revoked", version = 1, domain)]
    fn record_revoked(&mut self) {
        self.status = InvitationStatus::Revoked;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invitation_accept_revoke_and_expiry() {
        let mut invite = Invitation::default();
        invite
            .create(
                "inv-1",
                "org-1",
                "bob@example.com",
                OrgRole::Member,
                "tok-1",
                5_000,
            )
            .unwrap();
        assert!(invite.accept("wrong", "bob", 1_000).is_err());
        invite.accept("tok-1", "bob", 1_000).unwrap();
        invite.accept("tok-1", "bob", 1_000).unwrap();
        assert_eq!(invite.status, InvitationStatus::Accepted);

        let mut expired = Invitation::default();
        expired
            .create(
                "inv-2",
                "org-1",
                "cara@example.com",
                OrgRole::Admin,
                "tok-2",
                10,
            )
            .unwrap();
        assert!(expired.accept("tok-2", "cara", 10).is_err());
        expired.revoke().unwrap();
        assert_eq!(expired.status, InvitationStatus::Revoked);
    }
}
