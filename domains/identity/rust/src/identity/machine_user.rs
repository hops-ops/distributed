//! Machine / agent principals for MCP servers and automation workers.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use crate::error::{require_nonempty, IdentityError, IdentityResult};
use crate::principal::{Principal, PrincipalKind};
use crate::rbac::ROLE_MACHINE;

/// Machine user status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MachineStatus {
    #[default]
    Active,
    Disabled,
}

/// Public machine-user state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct MachineUserState {
    pub machine_id: String,
    pub name: String,
    pub roles: Vec<String>,
    pub permissions: Vec<String>,
    pub status: String,
}

/// Service or agent principal with scoped roles and permissions.
///
/// `distributed_mcp` and automation workers authenticate as a machine user
/// and may only see or call the commands and read models named in
/// [`permissions`](Self::permissions).
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "machine_id")]
pub struct MachineUser {
    #[serde(skip, default)]
    pub entity: Entity,
    pub machine_id: String,
    pub name: String,
    pub roles: Vec<String>,
    pub permissions: Vec<String>,
    pub status: MachineStatus,
}

impl From<&MachineUser> for MachineUserState {
    fn from(machine: &MachineUser) -> Self {
        Self {
            machine_id: machine.machine_id.clone(),
            name: machine.name.clone(),
            roles: machine.roles.clone(),
            permissions: machine.permissions.clone(),
            status: match machine.status {
                MachineStatus::Active => "active".into(),
                MachineStatus::Disabled => "disabled".into(),
            },
        }
    }
}

impl MachineUser {
    pub fn is_created(&self) -> bool {
        !self.machine_id.is_empty()
    }

    pub fn is_active(&self) -> bool {
        self.is_created() && self.status == MachineStatus::Active
    }
}

impl Principal for MachineUser {
    fn principal_id(&self) -> &str {
        &self.machine_id
    }

    fn kind(&self) -> PrincipalKind {
        PrincipalKind::Machine
    }

    fn roles(&self) -> &[String] {
        &self.roles
    }

    fn permissions(&self) -> &[String] {
        &self.permissions
    }

    fn can(&self, permission: &str) -> bool {
        self.is_active()
            && (self
                .permissions
                .iter()
                .any(|held| held == "*" || held == permission)
                || self.roles.iter().any(|role| role == "admin"))
    }
}

#[sourced(
    entity,
    events = "MachineUserEvent",
    aggregate_type = "identity.machine_user",
    domain_state = MachineUserState,
)]
impl MachineUser {
    pub fn create(
        &mut self,
        machine_id: impl Into<String>,
        name: impl Into<String>,
        roles: Vec<String>,
        permissions: Vec<String>,
    ) -> IdentityResult<()> {
        if self.is_created() {
            return Err(IdentityError::rejected("machine user already exists"));
        }
        let machine_id = require_nonempty(&machine_id.into(), "machine_id")?;
        let name = require_nonempty(&name.into(), "name")?;
        let mut roles = roles;
        if !roles.iter().any(|role| role == ROLE_MACHINE) {
            roles.push(ROLE_MACHINE.into());
        }
        self.record_created(machine_id, name, roles, permissions)?;
        Ok(())
    }

    #[event("identity.machine_user.created", version = 1, domain)]
    fn record_created(
        &mut self,
        machine_id: String,
        name: String,
        roles: Vec<String>,
        permissions: Vec<String>,
    ) {
        self.entity.set_id(&machine_id);
        self.machine_id = machine_id;
        self.name = name;
        self.roles = roles;
        self.permissions = permissions;
        self.status = MachineStatus::Active;
    }

    pub fn grant_permission(&mut self, permission: impl Into<String>) -> IdentityResult<()> {
        self.require_active()?;
        let permission = require_nonempty(&permission.into(), "permission")?;
        if self.permissions.iter().any(|held| held == &permission) {
            return Ok(());
        }
        self.record_permission_granted(permission)?;
        Ok(())
    }

    #[event("identity.machine_user.permission_granted", version = 1, domain)]
    fn record_permission_granted(&mut self, permission: String) {
        self.permissions.push(permission);
    }

    pub fn revoke_permission(&mut self, permission: &str) -> IdentityResult<()> {
        self.require_active()?;
        if !self.permissions.iter().any(|held| held == permission) {
            return Ok(());
        }
        self.record_permission_revoked(permission.to_string())?;
        Ok(())
    }

    #[event("identity.machine_user.permission_revoked", version = 1, domain)]
    fn record_permission_revoked(&mut self, permission: String) {
        self.permissions.retain(|held| held != &permission);
    }

    pub fn disable(&mut self) -> IdentityResult<()> {
        if !self.is_created() {
            return Err(IdentityError::rejected("machine user not found"));
        }
        if self.status == MachineStatus::Disabled {
            return Ok(());
        }
        self.record_disabled()?;
        Ok(())
    }

    #[event("identity.machine_user.disabled", version = 1, domain)]
    fn record_disabled(&mut self) {
        self.status = MachineStatus::Disabled;
    }

    pub fn enable(&mut self) -> IdentityResult<()> {
        if !self.is_created() {
            return Err(IdentityError::rejected("machine user not found"));
        }
        if self.status == MachineStatus::Active {
            return Ok(());
        }
        self.record_enabled()?;
        Ok(())
    }

    #[event("identity.machine_user.enabled", version = 1, domain)]
    fn record_enabled(&mut self) {
        self.status = MachineStatus::Active;
    }

    fn require_active(&self) -> IdentityResult<()> {
        if self.is_active() {
            Ok(())
        } else {
            Err(IdentityError::rejected("machine user is not active"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn machine_user_scopes_commands_and_can_be_disabled() {
        let mut machine = MachineUser::default();
        machine
            .create(
                "mcp-1",
                "MCP worker",
                vec![],
                vec!["todos.read".into(), "agenda.schedule".into()],
            )
            .unwrap();
        assert!(machine.can("todos.read"));
        assert!(!machine.can("todos.delete"));
        machine.grant_permission("todos.delete").unwrap();
        assert!(machine.can("todos.delete"));
        machine.revoke_permission("todos.delete").unwrap();
        machine.disable().unwrap();
        assert!(!machine.can("todos.read"));
    }
}
