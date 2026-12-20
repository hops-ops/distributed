//! Principal and permission traits shared by users, machines, and API keys.
//!
//! Hosts such as `distributed_mcp` authorize a caller by asking whether the
//! resolved [`Principal`] holds a permission, without depending on toolkit
//! aggregates.

/// Kind of authenticated actor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrincipalKind {
    User,
    Machine,
    ApiKey,
}

/// A permission or command scope (`todos.read`, `mail.send`, `*`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Permission(pub String);

impl Permission {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether this grant covers `needed`. `*` covers everything.
    pub fn covers(&self, needed: &str) -> bool {
        self.0 == "*" || self.0 == needed
    }
}

/// An actor that can be authorized for commands and read models.
pub trait Principal {
    fn principal_id(&self) -> &str;
    fn kind(&self) -> PrincipalKind;
    fn roles(&self) -> &[String];
    fn permissions(&self) -> &[String];

    fn has_role(&self, role: &str) -> bool {
        self.roles().iter().any(|held| held == role)
    }

    fn can(&self, permission: &str) -> bool {
        self.permissions()
            .iter()
            .any(|held| Permission::new(held.clone()).covers(permission))
            || self.has_role("admin")
    }
}

/// Authorize a command or read-model name against a principal.
pub fn authorize(principal: &dyn Principal, permission: &str) -> bool {
    principal.can(permission)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Bot {
        id: String,
        roles: Vec<String>,
        permissions: Vec<String>,
    }

    impl Principal for Bot {
        fn principal_id(&self) -> &str {
            &self.id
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
    }

    #[test]
    fn scoped_machine_cannot_call_unlisted_commands() {
        let bot = Bot {
            id: "mcp-1".into(),
            roles: vec!["machine".into()],
            permissions: vec!["todos.read".into()],
        };
        assert!(authorize(&bot, "todos.read"));
        assert!(!authorize(&bot, "todos.delete"));
    }
}
