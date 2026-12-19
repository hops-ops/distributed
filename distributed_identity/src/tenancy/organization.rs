//! Organizations and invitations.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use crate::error::{require_nonempty, IdentityError, IdentityResult};
use crate::rbac::OrgRole;

/// Member row stored on the organization.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub user_id: String,
    pub role: OrgRole,
}

/// Public organization state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct OrganizationState {
    pub org_id: String,
    pub name: String,
    pub members: Vec<Member>,
}

/// Workspace / tenant with member roles.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "org_id")]
pub struct Organization {
    #[serde(skip, default)]
    pub entity: Entity,
    pub org_id: String,
    pub name: String,
    pub members: Vec<Member>,
}

impl From<&Organization> for OrganizationState {
    fn from(org: &Organization) -> Self {
        Self {
            org_id: org.org_id.clone(),
            name: org.name.clone(),
            members: org.members.clone(),
        }
    }
}

impl Organization {
    pub fn is_created(&self) -> bool {
        !self.org_id.is_empty()
    }

    pub fn role_of(&self, user_id: &str) -> Option<OrgRole> {
        self.members
            .iter()
            .find(|member| member.user_id == user_id)
            .map(|member| member.role)
    }

    fn require_manager(&self, actor: &str) -> IdentityResult<OrgRole> {
        match self.role_of(actor) {
            Some(role) if role.can_manage_members() => Ok(role),
            Some(_) => Err(IdentityError::rejected("not an organization manager")),
            None => Err(IdentityError::rejected("not an organization member")),
        }
    }
}

#[sourced(
    entity,
    events = "OrganizationEvent",
    aggregate_type = "identity.organization",
    domain_state = OrganizationState,
)]
impl Organization {
    pub fn create(
        &mut self,
        org_id: impl Into<String>,
        name: impl Into<String>,
        owner_id: impl Into<String>,
    ) -> IdentityResult<()> {
        if self.is_created() {
            return Err(IdentityError::rejected("organization already exists"));
        }
        let org_id = require_nonempty(&org_id.into(), "org_id")?;
        let name = require_nonempty(&name.into(), "name")?;
        let owner_id = require_nonempty(&owner_id.into(), "owner_id")?;
        self.record_created(org_id, name, owner_id)?;
        Ok(())
    }

    #[event("identity.organization.created", version = 1, domain)]
    fn record_created(&mut self, org_id: String, name: String, owner_id: String) {
        self.entity.set_id(&org_id);
        self.org_id = org_id;
        self.name = name;
        self.members = vec![Member {
            user_id: owner_id,
            role: OrgRole::Owner,
        }];
    }

    pub fn add_member(
        &mut self,
        actor: &str,
        user_id: impl Into<String>,
        role: OrgRole,
    ) -> IdentityResult<()> {
        if !self.is_created() {
            return Err(IdentityError::rejected("organization not found"));
        }
        self.require_manager(actor)?;
        if role == OrgRole::Owner {
            return Err(IdentityError::rejected("cannot add a second owner"));
        }
        let user_id = require_nonempty(&user_id.into(), "user_id")?;
        if self.role_of(&user_id).is_some() {
            return Ok(());
        }
        self.record_member_added(user_id, role)?;
        Ok(())
    }

    /// Add the invitee after the invitation stream has accepted them.
    ///
    /// Idempotent: a retry after a crash between the two commits is a no-op
    /// when the member is already present. The invitation's role is the
    /// authority; the invitee does not need to be a manager.
    pub fn join_from_invitation(
        &mut self,
        user_id: impl Into<String>,
        role: OrgRole,
    ) -> IdentityResult<()> {
        if !self.is_created() {
            return Err(IdentityError::rejected("organization not found"));
        }
        if role == OrgRole::Owner {
            return Err(IdentityError::rejected("cannot add a second owner"));
        }
        let user_id = require_nonempty(&user_id.into(), "user_id")?;
        if self.role_of(&user_id).is_some() {
            return Ok(());
        }
        self.record_member_added(user_id, role)?;
        Ok(())
    }

    #[event("identity.organization.member_added", version = 1, domain)]
    fn record_member_added(&mut self, user_id: String, role: OrgRole) {
        self.members.push(Member { user_id, role });
    }

    pub fn change_role(&mut self, actor: &str, user_id: &str, role: OrgRole) -> IdentityResult<()> {
        self.require_manager(actor)?;
        let current = self
            .role_of(user_id)
            .ok_or_else(|| IdentityError::rejected("member not found"))?;
        if current == OrgRole::Owner {
            return Err(IdentityError::rejected("cannot change the owner role"));
        }
        if role == OrgRole::Owner {
            return Err(IdentityError::rejected("cannot promote to owner"));
        }
        if current == role {
            return Ok(());
        }
        self.record_role_changed(user_id.to_string(), role)?;
        Ok(())
    }

    #[event("identity.organization.role_changed", version = 1, domain)]
    fn record_role_changed(&mut self, user_id: String, role: OrgRole) {
        if let Some(member) = self.members.iter_mut().find(|m| m.user_id == user_id) {
            member.role = role;
        }
    }

    pub fn remove_member(&mut self, actor: &str, user_id: &str) -> IdentityResult<()> {
        self.require_manager(actor)?;
        let current = self
            .role_of(user_id)
            .ok_or_else(|| IdentityError::rejected("member not found"))?;
        if current == OrgRole::Owner {
            return Err(IdentityError::rejected("cannot remove the owner"));
        }
        self.record_member_removed(user_id.to_string())?;
        Ok(())
    }

    #[event("identity.organization.member_removed", version = 1, domain)]
    fn record_member_removed(&mut self, user_id: String) {
        self.members.retain(|member| member.user_id != user_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn organization_owner_manages_members() {
        let mut org = Organization::default();
        org.create("org-1", "Acme", "alice").unwrap();
        org.add_member("alice", "bob", OrgRole::Member).unwrap();
        org.add_member("alice", "bob", OrgRole::Member).unwrap();
        assert_eq!(org.role_of("bob"), Some(OrgRole::Member));
        assert!(org.add_member("bob", "cara", OrgRole::Member).is_err());
        org.change_role("alice", "bob", OrgRole::Admin).unwrap();
        org.add_member("bob", "cara", OrgRole::Member).unwrap();
        org.remove_member("alice", "cara").unwrap();
        assert!(org.role_of("cara").is_none());
        assert!(org.remove_member("alice", "alice").is_err());
    }
}
