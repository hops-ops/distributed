//! Hashed API keys for user and machine principals.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use crate::crypto::sha256_hex;
use crate::error::{require_nonempty, IdentityError, IdentityResult};
use crate::principal::{Principal, PrincipalKind};

/// Who the key authenticates as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ApiKeyPrincipalKind {
    #[default]
    User,
    Machine,
}

/// Public API-key state. The secret hash never leaves the aggregate events.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct ApiKeyState {
    pub key_id: String,
    pub principal_kind: String,
    pub principal_id: String,
    pub prefix: String,
    pub scopes: Vec<String>,
    pub expires_at_ms: Option<i64>,
    pub revoked: bool,
    pub rotated_at_ms: Option<i64>,
}

/// Hashed API key bound to a [`UserAccount`](super::UserAccount) or
/// [`MachineUser`](super::MachineUser).
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "key_id")]
pub struct ApiKey {
    #[serde(skip, default)]
    pub entity: Entity,
    pub key_id: String,
    pub principal_kind: ApiKeyPrincipalKind,
    pub principal_id: String,
    pub prefix: String,
    pub secret_hash: String,
    pub scopes: Vec<String>,
    pub expires_at_ms: Option<i64>,
    pub revoked: bool,
    pub rotated_at_ms: Option<i64>,
}

impl From<&ApiKey> for ApiKeyState {
    fn from(key: &ApiKey) -> Self {
        Self {
            key_id: key.key_id.clone(),
            principal_kind: match key.principal_kind {
                ApiKeyPrincipalKind::User => "user".into(),
                ApiKeyPrincipalKind::Machine => "machine".into(),
            },
            principal_id: key.principal_id.clone(),
            prefix: key.prefix.clone(),
            scopes: key.scopes.clone(),
            expires_at_ms: key.expires_at_ms,
            revoked: key.revoked,
            rotated_at_ms: key.rotated_at_ms,
        }
    }
}

impl ApiKey {
    pub fn is_created(&self) -> bool {
        !self.key_id.is_empty()
    }

    /// Verify a presented secret at `now_ms`.
    pub fn verify(&self, secret: &str, now_ms: i64) -> bool {
        if !self.is_created() || self.revoked {
            return false;
        }
        if self.expires_at_ms.is_some_and(|exp| now_ms >= exp) {
            return false;
        }
        self.secret_hash == sha256_hex(secret.as_bytes())
    }
}

impl Principal for ApiKey {
    fn principal_id(&self) -> &str {
        &self.principal_id
    }

    fn kind(&self) -> PrincipalKind {
        PrincipalKind::ApiKey
    }

    fn roles(&self) -> &[String] {
        &[]
    }

    fn permissions(&self) -> &[String] {
        &self.scopes
    }

    fn can(&self, permission: &str) -> bool {
        self.is_created()
            && !self.revoked
            && self
                .scopes
                .iter()
                .any(|held| held == "*" || held == permission)
    }
}

/// Parameters for issuing an API key. The raw `secret` is hashed before it
/// is recorded; events and snapshots store only `secret_hash`.
#[derive(Debug, Clone)]
pub struct ApiKeyIssue {
    pub key_id: String,
    pub principal_kind: ApiKeyPrincipalKind,
    pub principal_id: String,
    pub prefix: String,
    pub secret: String,
    pub scopes: Vec<String>,
    pub expires_at_ms: Option<i64>,
}

#[sourced(
    entity,
    events = "ApiKeyEvent",
    aggregate_type = "identity.api_key",
    domain_state = ApiKeyState,
)]
#[allow(clippy::too_many_arguments)]
impl ApiKey {
    pub fn issue(&mut self, request: ApiKeyIssue) -> IdentityResult<()> {
        let ApiKeyIssue {
            key_id,
            principal_kind,
            principal_id,
            prefix,
            secret,
            scopes,
            expires_at_ms,
        } = request;
        if self.is_created() {
            return Err(IdentityError::rejected("api key already issued"));
        }
        let key_id = require_nonempty(&key_id, "key_id")?;
        let principal_id = require_nonempty(&principal_id, "principal_id")?;
        let prefix = require_nonempty(&prefix, "prefix")?;
        if secret.trim().is_empty() {
            return Err(IdentityError::rejected("secret must not be empty"));
        }
        if scopes.is_empty() {
            return Err(IdentityError::rejected("api key needs at least one scope"));
        }
        self.record_issued(
            key_id,
            principal_kind,
            principal_id,
            prefix,
            sha256_hex(secret.as_bytes()),
            scopes,
            expires_at_ms,
        )?;
        Ok(())
    }

    #[event("identity.api_key.issued", version = 1, domain)]
    fn record_issued(
        &mut self,
        key_id: String,
        principal_kind: ApiKeyPrincipalKind,
        principal_id: String,
        prefix: String,
        secret_hash: String,
        scopes: Vec<String>,
        expires_at_ms: Option<i64>,
    ) {
        self.entity.set_id(&key_id);
        self.key_id = key_id;
        self.principal_kind = principal_kind;
        self.principal_id = principal_id;
        self.prefix = prefix;
        self.secret_hash = secret_hash;
        self.scopes = scopes;
        self.expires_at_ms = expires_at_ms;
        self.revoked = false;
        self.rotated_at_ms = None;
    }

    /// Replace the secret. The previous secret stops verifying immediately.
    pub fn rotate(
        &mut self,
        actor: &str,
        new_prefix: impl Into<String>,
        new_secret: &str,
        now_ms: i64,
    ) -> IdentityResult<()> {
        self.require_owner(actor)?;
        if self.revoked {
            return Err(IdentityError::rejected("revoked api key cannot be rotated"));
        }
        if new_secret.trim().is_empty() {
            return Err(IdentityError::rejected("secret must not be empty"));
        }
        let new_prefix = require_nonempty(&new_prefix.into(), "prefix")?;
        self.record_rotated(new_prefix, sha256_hex(new_secret.as_bytes()), now_ms)?;
        Ok(())
    }

    #[event("identity.api_key.rotated", version = 1, domain)]
    fn record_rotated(&mut self, prefix: String, secret_hash: String, rotated_at_ms: i64) {
        self.prefix = prefix;
        self.secret_hash = secret_hash;
        self.rotated_at_ms = Some(rotated_at_ms);
    }

    pub fn revoke(&mut self, actor: &str) -> IdentityResult<()> {
        if !self.is_created() {
            return Err(IdentityError::rejected("api key not found"));
        }
        self.require_owner(actor)?;
        if self.revoked {
            return Ok(());
        }
        self.record_revoked()?;
        Ok(())
    }

    #[event("identity.api_key.revoked", version = 1, domain)]
    fn record_revoked(&mut self) {
        self.revoked = true;
    }

    fn require_owner(&self, actor: &str) -> IdentityResult<()> {
        if actor != self.principal_id {
            Err(IdentityError::rejected("not the api key principal"))
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_key_issue_rotate_revoke_for_user_and_machine() {
        let mut key = ApiKey::default();
        key.issue(ApiKeyIssue {
            key_id: "k1".into(),
            principal_kind: ApiKeyPrincipalKind::User,
            principal_id: "user-1".into(),
            prefix: "abcd1234".into(),
            secret: "super-secret".into(),
            scopes: vec!["todos.read".into()],
            expires_at_ms: Some(2_000),
        })
        .unwrap();
        let stored = serde_json::to_value(&key).unwrap();
        assert!(stored.get("secret").is_none());
        assert_eq!(
            stored
                .get("secret_hash")
                .and_then(|v| v.as_str())
                .map(str::len),
            Some(64)
        );
        assert!(!stored.to_string().contains("super-secret"));
        assert!(key.verify("super-secret", 1_000));
        assert!(key.can("todos.read"));
        assert!(!key.can("todos.delete"));
        assert!(!key.verify("super-secret", 2_000));
        key.rotate("user-1", "ffff0000", "rotated-secret", 1_500)
            .unwrap();
        assert!(!key.verify("super-secret", 1_000));
        assert!(key.verify("rotated-secret", 1_000));
        key.revoke("user-1").unwrap();
        assert!(!key.verify("rotated-secret", 1_000));

        let mut machine_key = ApiKey::default();
        machine_key
            .issue(ApiKeyIssue {
                key_id: "k2".into(),
                principal_kind: ApiKeyPrincipalKind::Machine,
                principal_id: "mcp-1".into(),
                prefix: "mach0001".into(),
                secret: "machine-secret".into(),
                scopes: vec!["agenda.schedule".into()],
                expires_at_ms: None,
            })
            .unwrap();
        assert!(machine_key.verify("machine-secret", 0));
        assert!(machine_key.can("agenda.schedule"));
        assert!(machine_key.revoke("user-1").is_err());
    }
}
