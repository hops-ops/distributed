//! Credential extraction and authenticators.

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use subtle::ConstantTimeEq;

use crate::principal::{MachineUserPrincipal, McpPrincipal, RbacPrincipal, SharedPrincipal};
use crate::McpAuthError;

/// Credential presented on an MCP request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpCredential {
    /// `Authorization: Bearer <token>`.
    Bearer(String),
    /// API key (`Authorization: ApiKey <key>` or `X-Api-Key`).
    ApiKey(String),
    /// No credential.
    None,
}

impl McpCredential {
    /// Parse `Authorization` and optional `X-Api-Key` header values.
    pub fn from_headers(authorization: Option<&str>, api_key: Option<&str>) -> Self {
        if let Some(value) = authorization
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            if let Some(token) = strip_scheme(value, "Bearer") {
                return Self::Bearer(token.to_string());
            }
            if let Some(token) = strip_scheme(value, "ApiKey") {
                return Self::ApiKey(token.to_string());
            }
        }
        if let Some(key) = api_key.map(str::trim).filter(|value| !value.is_empty()) {
            return Self::ApiKey(key.to_string());
        }
        Self::None
    }
}

fn strip_scheme<'a>(value: &'a str, scheme: &str) -> Option<&'a str> {
    let (head, rest) = value.split_once(' ')?;
    if head.eq_ignore_ascii_case(scheme) {
        let token = rest.trim();
        if token.is_empty() {
            None
        } else {
            Some(token)
        }
    } else {
        None
    }
}

/// Turns a request credential into an [`McpPrincipal`](crate::McpPrincipal).
#[async_trait]
pub trait McpAuthenticator: Send + Sync {
    /// Authenticate `credential`. Missing or unknown credentials fail closed.
    async fn authenticate(
        &self,
        credential: &McpCredential,
    ) -> Result<SharedPrincipal, McpAuthError>;
}

/// Looks up bearer tokens and API keys in an in-memory table.
///
/// Suitable for tests, local agents, and as the adapter shape
/// `distributed_identity` `ApiKey` verification can fill later.
#[derive(Clone, Default)]
pub struct BearerApiKeyAuthenticator {
    bearers: HashMap<String, SharedPrincipal>,
    api_keys: HashMap<String, SharedPrincipal>,
}

impl BearerApiKeyAuthenticator {
    /// Empty authenticator: every request is rejected until a key is inserted.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a bearer token for `principal`.
    #[must_use]
    pub fn bearer(
        mut self,
        token: impl Into<String>,
        principal: impl McpPrincipal + 'static,
    ) -> Self {
        self.bearers
            .insert(token.into(), Arc::new(principal) as SharedPrincipal);
        self
    }

    /// Register an API key for `principal`.
    #[must_use]
    pub fn api_key(
        mut self,
        key: impl Into<String>,
        principal: impl McpPrincipal + 'static,
    ) -> Self {
        self.api_keys
            .insert(key.into(), Arc::new(principal) as SharedPrincipal);
        self
    }

    /// Register a bearer token for an RBAC principal.
    ///
    /// # Errors
    ///
    /// When the principal subject is empty.
    pub fn rbac_bearer(
        self,
        token: impl Into<String>,
        subject: impl Into<String>,
        roles: impl IntoIterator<Item = impl Into<String>>,
    ) -> Result<Self, McpAuthError> {
        Ok(self.bearer(token, RbacPrincipal::new(subject, roles)?))
    }

    /// Register an API key for a machine user.
    ///
    /// # Errors
    ///
    /// When the machine-user id is empty.
    pub fn machine_api_key(
        self,
        key: impl Into<String>,
        machine_user_id: impl Into<String>,
        entitlements: impl IntoIterator<Item = impl Into<String>>,
    ) -> Result<Self, McpAuthError> {
        Ok(self.api_key(
            key,
            MachineUserPrincipal::new(machine_user_id, entitlements)?,
        ))
    }
}

#[async_trait]
impl McpAuthenticator for BearerApiKeyAuthenticator {
    async fn authenticate(
        &self,
        credential: &McpCredential,
    ) -> Result<SharedPrincipal, McpAuthError> {
        match credential {
            McpCredential::Bearer(token) => lookup(&self.bearers, token),
            McpCredential::ApiKey(key) => lookup(&self.api_keys, key),
            McpCredential::None => Err(McpAuthError::Missing),
        }
    }
}

/// Always returns one configured principal. Used by the stdio transport.
#[derive(Clone)]
pub struct StaticAuthenticator {
    principal: SharedPrincipal,
}

impl StaticAuthenticator {
    /// Serve every request as `principal`.
    pub fn new(principal: impl McpPrincipal + 'static) -> Self {
        Self {
            principal: Arc::new(principal),
        }
    }
}

#[async_trait]
impl McpAuthenticator for StaticAuthenticator {
    async fn authenticate(
        &self,
        _credential: &McpCredential,
    ) -> Result<SharedPrincipal, McpAuthError> {
        Ok(Arc::clone(&self.principal))
    }
}

fn lookup(
    table: &HashMap<String, SharedPrincipal>,
    presented: &str,
) -> Result<SharedPrincipal, McpAuthError> {
    if presented.is_empty() {
        return Err(McpAuthError::Invalid);
    }
    let mut matched = None;
    for (stored, principal) in table {
        if stored.len() == presented.len()
            && bool::from(stored.as_bytes().ct_eq(presented.as_bytes()))
        {
            matched = Some(Arc::clone(principal));
        }
    }
    matched.ok_or(McpAuthError::Invalid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authorization_header_selects_bearer_or_api_key() {
        assert_eq!(
            McpCredential::from_headers(Some("Bearer abc"), None),
            McpCredential::Bearer("abc".into())
        );
        assert_eq!(
            McpCredential::from_headers(Some("ApiKey k1"), None),
            McpCredential::ApiKey("k1".into())
        );
        assert_eq!(
            McpCredential::from_headers(None, Some("k2")),
            McpCredential::ApiKey("k2".into())
        );
        assert_eq!(McpCredential::from_headers(None, None), McpCredential::None);
    }

    #[tokio::test]
    async fn unknown_token_is_rejected() {
        let auth = BearerApiKeyAuthenticator::new()
            .rbac_bearer("good", "alice", ["user"])
            .unwrap();
        assert!(auth
            .authenticate(&McpCredential::Bearer("good".into()))
            .await
            .is_ok());
        assert_eq!(
            auth.authenticate(&McpCredential::Bearer("bad".into()))
                .await
                .err(),
            Some(McpAuthError::Invalid)
        );
        assert_eq!(
            auth.authenticate(&McpCredential::None).await.err(),
            Some(McpAuthError::Missing)
        );
    }
}
