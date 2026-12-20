//! OIDC / OAuth2 PKCE helpers and JWT verification.
//!
//! Wraps [`distributed::graphql::OidcValidator`] so an app can point at
//! Zitadel or any standard issuer. Dev-mode bypass is off unless explicitly
//! enabled.

use distributed::graphql::{
    ClaimMapConfig, IdentityConfig, OidcConfig, OidcValidator, ValidationError,
};
use distributed::microsvc::Session;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::crypto::PkceChallenge;
use crate::error::{IdentityError, IdentityResult};

/// Toolkit OIDC configuration, including authorization-code PKCE settings.
#[derive(Debug, Clone)]
pub struct OidcToolkitConfig {
    pub issuer: String,
    pub audience: String,
    pub client_id: String,
    pub redirect_uri: String,
    pub scopes: Vec<String>,
    pub authorization_endpoint: Option<String>,
    pub token_endpoint: Option<String>,
    /// When true, unsigned `x-user-id` / `x-roles` headers are trusted.
    /// Never enable this in production.
    pub dev_bypass: bool,
    /// Zitadel project whose role claim this application accepts. Roles from
    /// any other project on the same token are ignored.
    pub project_id: Option<String>,
    pub oidc: OidcConfig,
}

impl OidcToolkitConfig {
    /// Standard issuer + API audience + public client PKCE settings.
    pub fn new(
        issuer: impl Into<String>,
        audience: impl Into<String>,
        client_id: impl Into<String>,
        redirect_uri: impl Into<String>,
    ) -> Self {
        let issuer = issuer.into();
        let audience = audience.into();
        Self {
            oidc: OidcConfig::new(&issuer, &audience),
            issuer,
            audience,
            client_id: client_id.into(),
            redirect_uri: redirect_uri.into(),
            scopes: vec![
                "openid".into(),
                "profile".into(),
                "email".into(),
                "offline_access".into(),
            ],
            authorization_endpoint: None,
            token_endpoint: None,
            dev_bypass: false,
            project_id: None,
        }
    }

    /// Zitadel defaults: project audience and the instance issuer URL.
    pub fn zitadel(
        issuer: impl Into<String>,
        audience: impl Into<String>,
        client_id: impl Into<String>,
        redirect_uri: impl Into<String>,
    ) -> Self {
        let mut config = Self::new(issuer, audience, client_id, redirect_uri);
        config.project_id = Some(config.audience.clone());
        config.oidc.claim_map = zitadel_claim_map(config.project_id.as_deref());
        config
    }

    /// Restrict Zitadel project-role claims to this project id.
    pub fn with_project_id(mut self, project_id: impl Into<String>) -> Self {
        let project_id = project_id.into();
        self.oidc.claim_map = zitadel_claim_map(Some(&project_id));
        self.project_id = Some(project_id);
        self
    }

    /// Offline / test JWKS document (skips HTTP discovery).
    pub fn with_static_jwks(mut self, jwks: impl Into<String>) -> Self {
        self.oidc = self.oidc.with_static_jwks(jwks);
        self
    }

    /// Explicit local-dev bypass. Production hosts leave this false.
    pub fn with_dev_bypass(mut self, enabled: bool) -> Self {
        self.dev_bypass = enabled;
        self
    }

    /// Authorization URL for the PKCE authorization-code flow.
    pub fn authorization_url(&self, pkce: &PkceChallenge, state: &str, nonce: &str) -> String {
        let endpoint = self
            .authorization_endpoint
            .clone()
            .unwrap_or_else(|| format!("{}/oauth/v2/authorize", self.issuer.trim_end_matches('/')));
        format!(
            "{endpoint}?response_type=code&client_id={}&redirect_uri={}&scope={}&state={}&nonce={}&code_challenge={}&code_challenge_method={}",
            urlencoding(&self.client_id),
            urlencoding(&self.redirect_uri),
            urlencoding(&self.scopes.join(" ")),
            urlencoding(state),
            urlencoding(nonce),
            urlencoding(&pkce.challenge),
            pkce.method,
        )
    }

    /// GraphQL identity mode for this config.
    pub fn identity_config(&self) -> IdentityConfig {
        if self.dev_bypass {
            IdentityConfig::dev_headers()
        } else {
            IdentityConfig::oidc_bearer(self.oidc.clone())
        }
    }
}

/// Claims extracted from a verified access token (or the explicit dev bypass).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthClaims {
    pub issuer: String,
    pub subject: String,
    pub email: Option<String>,
    pub display_name: Option<String>,
    pub roles: Vec<String>,
}

impl AuthClaims {
    /// Internal user id derived from issuer + subject.
    pub fn user_id(&self) -> String {
        crate::crypto::user_id_for(&self.issuer, &self.subject)
    }

    /// Session the GraphQL/command edge understands.
    pub fn to_session(&self) -> Session {
        let mut session = Session::new();
        session.set(distributed::microsvc::USER_ID_KEY, self.user_id());
        session.set("x-oidc-sub", &self.subject);
        session.set("x-oidc-issuer", &self.issuer);
        if let Some(email) = &self.email {
            session.set("x-email", email);
        }
        if let Some(name) = &self.display_name {
            session.set("x-display-name", name);
        }
        if !self.roles.is_empty() {
            session.set(distributed::microsvc::ROLE_KEY, self.roles.join(","));
        }
        session
    }
}

/// Verify bearer tokens (or apply the explicit dev bypass).
pub struct OidcAuth {
    config: OidcToolkitConfig,
    validator: OidcValidator,
}

impl OidcAuth {
    pub fn new(config: OidcToolkitConfig) -> Self {
        let validator = OidcValidator::new(config.oidc.clone());
        Self { config, validator }
    }

    pub fn config(&self) -> &OidcToolkitConfig {
        &self.config
    }

    /// Validate a raw JWT and extract toolkit claims.
    pub fn verify_token(&self, token: &str) -> IdentityResult<AuthClaims> {
        let claims = self
            .validator
            .validate_token(token)
            .map_err(map_validation)?;
        claims_from_json(
            &claims,
            &self.config.issuer,
            self.config.project_id.as_deref(),
        )
    }

    /// Resolve claims from request headers.
    ///
    /// Production: `Authorization: Bearer`. Dev bypass (explicit): `x-user-id`
    /// and optional `x-email`, `x-display-name`, `x-roles`.
    pub fn resolve_headers(
        &self,
        authorization: Option<&str>,
        headers: &[(String, String)],
    ) -> IdentityResult<AuthClaims> {
        if let Some(header) = authorization {
            if let Some(token) = header
                .strip_prefix("Bearer ")
                .or_else(|| header.strip_prefix("bearer "))
            {
                return self.verify_token(token.trim());
            }
        }
        if self.config.dev_bypass {
            return dev_claims(headers, &self.config.issuer);
        }
        Err(IdentityError::rejected("missing bearer token"))
    }

    /// Map an already-built GraphQL [`Session`] after identity resolution.
    pub fn claims_from_session(session: &Session, issuer: &str) -> IdentityResult<AuthClaims> {
        let subject = session
            .get("x-oidc-sub")
            .or_else(|| session.user_id())
            .ok_or_else(|| IdentityError::rejected("session has no subject"))?;
        Ok(AuthClaims {
            issuer: session.get("x-oidc-issuer").unwrap_or(issuer).to_string(),
            subject: subject.to_string(),
            email: session.get("x-email").map(str::to_string),
            display_name: session.get("x-display-name").map(str::to_string),
            roles: session.roles().into_iter().map(str::to_string).collect(),
        })
    }
}

/// Extract a bearer token from an Authorization header value.
pub fn bearer_token(authorization: Option<&str>) -> Option<&str> {
    let header = authorization?;
    header
        .strip_prefix("Bearer ")
        .or_else(|| header.strip_prefix("bearer "))
        .map(str::trim)
        .filter(|token| !token.is_empty())
}

fn zitadel_claim_map(project_id: Option<&str>) -> ClaimMapConfig {
    let mut role_claims = vec![
        "urn:zitadel:iam:org:project:roles".into(),
        "groups".into(),
        "roles".into(),
    ];
    if let Some(project_id) = project_id.filter(|id| !id.is_empty()) {
        role_claims.insert(0, format!("urn:zitadel:iam:org:project:{project_id}:roles"));
    }
    ClaimMapConfig {
        role_claims,
        ..ClaimMapConfig::default()
    }
}

fn claims_from_json(
    claims: &Value,
    issuer: &str,
    project_id: Option<&str>,
) -> IdentityResult<AuthClaims> {
    let subject = claims
        .get("sub")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| IdentityError::rejected("token missing sub"))?;
    let email = claims
        .get("email")
        .and_then(Value::as_str)
        .map(str::to_string);
    let display_name = claims
        .get("name")
        .or_else(|| claims.get("preferred_username"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let mut roles = Vec::new();
    collect_roles(claims.get("roles"), &mut roles);
    collect_roles(claims.get("groups"), &mut roles);
    collect_roles(claims.get("urn:zitadel:iam:org:project:roles"), &mut roles);
    if let Some(project_id) = project_id.filter(|id| !id.is_empty()) {
        collect_roles(
            claims.get(format!("urn:zitadel:iam:org:project:{project_id}:roles")),
            &mut roles,
        );
    }
    roles.sort();
    roles.dedup();
    Ok(AuthClaims {
        issuer: claims
            .get("iss")
            .and_then(Value::as_str)
            .unwrap_or(issuer)
            .to_string(),
        subject: subject.to_string(),
        email,
        display_name,
        roles,
    })
}

fn collect_roles(node: Option<&Value>, out: &mut Vec<String>) {
    match node {
        Some(Value::Array(items)) => {
            for item in items {
                if let Some(role) = item.as_str() {
                    out.push(role.to_string());
                }
            }
        }
        Some(Value::Object(map)) => {
            let mut keys: Vec<_> = map.keys().cloned().collect();
            keys.sort();
            out.extend(keys);
        }
        Some(Value::String(role)) => out.push(role.clone()),
        _ => {}
    }
}

fn dev_claims(headers: &[(String, String)], issuer: &str) -> IdentityResult<AuthClaims> {
    let lookup = |name: &str| {
        headers.iter().find_map(|(key, value)| {
            key.eq_ignore_ascii_case(name)
                .then_some(value.as_str())
                .filter(|v| !v.is_empty())
        })
    };
    let subject = lookup("x-user-id")
        .ok_or_else(|| IdentityError::rejected("dev bypass requires x-user-id"))?;
    let roles = lookup("x-roles")
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .map(str::to_string)
        .collect();
    Ok(AuthClaims {
        issuer: issuer.to_string(),
        subject: subject.to_string(),
        email: lookup("x-email").map(str::to_string),
        display_name: lookup("x-display-name").map(str::to_string),
        roles,
    })
}

fn map_validation(error: ValidationError) -> IdentityError {
    IdentityError::rejected(error.to_string())
}

fn urlencoding(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Re-export so hosts can share the framework extractor.
pub use distributed::graphql::extract_bearer;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authorization_url_includes_pkce() {
        let config = OidcToolkitConfig::zitadel(
            "https://issuer.example",
            "api",
            "client",
            "http://localhost/callback",
        );
        let pkce = PkceChallenge::from_verifier("verifier-value-0123456789abcdef");
        let url = config.authorization_url(&pkce, "st", "nn");
        assert!(url.contains("code_challenge="));
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains("client_id=client"));
    }

    #[test]
    fn dev_bypass_is_off_by_default() {
        let config = OidcToolkitConfig::new("https://issuer.example", "api", "c", "http://cb");
        assert!(!config.dev_bypass);
        let auth = OidcAuth::new(config);
        let err = auth
            .resolve_headers(None, &[("x-user-id".into(), "alice".into())])
            .unwrap_err();
        assert!(err.to_string().contains("bearer"));
    }

    #[test]
    fn explicit_dev_bypass_reads_headers() {
        let config = OidcToolkitConfig::new("https://issuer.example", "api", "c", "http://cb")
            .with_dev_bypass(true);
        let auth = OidcAuth::new(config);
        let claims = auth
            .resolve_headers(
                None,
                &[
                    ("x-user-id".into(), "alice".into()),
                    ("x-email".into(), "alice@example.com".into()),
                    ("x-display-name".into(), "Alice".into()),
                    ("x-roles".into(), "user,admin".into()),
                ],
            )
            .unwrap();
        assert_eq!(claims.subject, "alice");
        assert_eq!(claims.email.as_deref(), Some("alice@example.com"));
        assert_eq!(claims.display_name.as_deref(), Some("Alice"));
        assert_eq!(claims.roles, ["user", "admin"]);
    }
}
