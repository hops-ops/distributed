//! Zitadel Action ingress and scrape reconciliation.
//!
//! Zitadel remains the source of truth. This module does not store passwords.
//! Action deliveries are accepted only when the shared secret header matches.
//! Mapped profiles upsert [`crate::read_models::AuthUsers`] and emit
//! [`IdentityUserProvisioned`] so downstream domains can react without
//! coupling to Zitadel payload shapes.

use std::time::{SystemTime, UNIX_EPOCH};

use distributed::domain_event::DomainEvent;
use serde::{Deserialize, Serialize};

use crate::crypto::sha256_hex;
use crate::error::{require_nonempty, IdentityError, IdentityResult};

/// Shared-secret header Zitadel Actions (or a gateway) must present.
pub const SECRET_HEADER: &str = "x-zitadel-ingestor-secret";
/// Ingress command name.
pub const INGRESS_COMMAND: &str = "zitadel.ingress.v1";
/// On-demand reconciliation command name.
pub const SCRAPE_COMMAND: &str = "zitadel.scrape.v1";

pub const HUMAN_CREATED: &str = "zitadel.user.human.created.v1";
pub const HUMAN_UPDATED: &str = "zitadel.user.human.updated.v1";
pub const HUMAN_DEACTIVATED: &str = "zitadel.user.human.deactivated.v1";
pub const HUMAN_REACTIVATED: &str = "zitadel.user.human.reactivated.v1";
pub const MACHINE_CREATED: &str = "zitadel.user.machine.created.v1";

/// Verify the shared secret. Comparison is over SHA-256 digests so a length
/// mismatch does not leak the configured secret.
pub fn verify_shared_secret(presented: Option<&str>, expected: Option<&str>) -> IdentityResult<()> {
    let expected = expected
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| IdentityError::rejected("Zitadel ingestor secret is not configured"))?;
    let presented = presented
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            IdentityError::rejected(format!("missing Zitadel authenticity ({SECRET_HEADER})"))
        })?;
    if sha256_hex(presented.as_bytes()) != sha256_hex(expected.as_bytes()) {
        return Err(IdentityError::rejected("invalid Zitadel ingestor secret"));
    }
    Ok(())
}

/// Read the secret from the dedicated header or `Authorization: Bearer`.
pub fn presented_secret<'a>(
    secret_header: Option<&'a str>,
    authorization: Option<&'a str>,
) -> Option<&'a str> {
    if let Some(value) = secret_header
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return Some(value);
    }
    authorization.and_then(|header| {
        header
            .strip_prefix("Bearer ")
            .or_else(|| header.strip_prefix("bearer "))
            .map(str::trim)
            .filter(|value| !value.is_empty())
    })
}

/// Normalized Action / scrape user profile.
#[derive(
    Debug, Clone, PartialEq, Eq, Serialize, Deserialize, distributed::domain_event::DomainEvent,
)]
#[domain_event(name = "zitadel.user_profile", version = 1)]
pub struct ZitadelUserProfile {
    pub user_id: String,
    pub email: String,
    pub display_name: String,
    /// `human` | `machine`
    pub user_kind: String,
    /// `active` | `deactivated`
    pub status: String,
    pub source_position: i64,
}

/// Event downstream domains subscribe to after AuthUsers is projected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, DomainEvent)]
#[domain_event(name = "identity.user_provisioned", version = 1)]
pub struct IdentityUserProvisioned {
    pub user_id: String,
    pub email: String,
    pub display_name: String,
    /// `human` | `machine`
    pub user_kind: String,
    pub status: String,
}

impl From<&ZitadelUserProfile> for IdentityUserProvisioned {
    fn from(profile: &ZitadelUserProfile) -> Self {
        Self {
            user_id: profile.user_id.clone(),
            email: profile.email.clone(),
            display_name: profile.display_name.clone(),
            user_kind: profile.user_kind.clone(),
            status: profile.status.clone(),
        }
    }
}

/// Ingress payload accepted by `zitadel.ingress.v1`.
#[derive(Debug, Clone, Deserialize, Serialize, distributed::command::CommandInput)]
pub struct ZitadelIngressInput {
    pub event_type: String,
    pub user_id: String,
    pub email: String,
    pub display_name: String,
    pub sequence: i64,
}

/// One user listed by scrape / Management API reconciliation.
#[derive(Debug, Clone, Deserialize, Serialize, distributed::command::CommandInput)]
pub struct ScrapedUser {
    pub user_id: String,
    pub email: String,
    pub display_name: String,
    pub user_kind: String,
    pub status: String,
    pub sequence: i64,
}

/// `zitadel.scrape.v1` input. Callers pass the listed users (from the
/// Management API or a fixture); this crate does not keep a password store.
#[derive(Debug, Clone, Deserialize, Serialize, distributed::command::CommandInput)]
pub struct ZitadelScrapeInput {
    pub trigger: String,
    pub users: Vec<ScrapedUser>,
}

/// Map a supported Action event onto a profile fact.
pub fn map_ingress(input: &ZitadelIngressInput) -> IdentityResult<ZitadelUserProfile> {
    let user_id = require_nonempty(&input.user_id, "user_id")?;
    let event_type = input.event_type.trim();
    let (user_kind, status) = match event_type {
        HUMAN_CREATED | HUMAN_UPDATED | HUMAN_REACTIVATED => ("human", "active"),
        HUMAN_DEACTIVATED => ("human", "deactivated"),
        MACHINE_CREATED => ("machine", "active"),
        other => {
            return Err(IdentityError::rejected(format!(
                "unsupported Zitadel event type '{other}'"
            )))
        }
    };
    if input.sequence <= 0 {
        return Err(IdentityError::rejected(
            "Zitadel delivery needs a positive aggregate sequence",
        ));
    }
    let email = input.email.trim().to_string();
    let display_name = if input.display_name.trim().is_empty() {
        email.clone()
    } else {
        input.display_name.trim().to_string()
    };
    Ok(ZitadelUserProfile {
        user_id,
        email,
        display_name,
        user_kind: user_kind.into(),
        status: status.into(),
        source_position: input.sequence.saturating_mul(2),
    })
}

/// Map a scraped listing. Listed state sits at `2 * sequence + 1`.
pub fn map_scraped(user: &ScrapedUser) -> IdentityResult<ZitadelUserProfile> {
    let user_id = require_nonempty(&user.user_id, "user_id")?;
    let user_kind = match user.user_kind.trim() {
        "human" | "machine" => user.user_kind.trim().to_string(),
        other => {
            return Err(IdentityError::rejected(format!(
                "user_kind must be human or machine, got '{other}'"
            )))
        }
    };
    let status = match user.status.trim() {
        "active" | "deactivated" => user.status.trim().to_string(),
        other => {
            return Err(IdentityError::rejected(format!(
                "status must be active or deactivated, got '{other}'"
            )))
        }
    };
    if user.sequence <= 0 {
        return Err(IdentityError::rejected(
            "scraped user needs a positive sequence",
        ));
    }
    let email = user.email.trim().to_string();
    let display_name = if user.display_name.trim().is_empty() {
        email.clone()
    } else {
        user.display_name.trim().to_string()
    };
    Ok(ZitadelUserProfile {
        user_id,
        email,
        display_name,
        user_kind,
        status,
        source_position: user.sequence.saturating_mul(2).saturating_add(1),
    })
}

/// Whether a newly mapped profile should replace the stored AuthUsers row.
pub fn profile_differs(
    profile: &ZitadelUserProfile,
    stored: Option<&crate::read_models::AuthUsers>,
) -> bool {
    stored.is_none_or(|row| {
        row.user_id != profile.user_id
            || row.email != profile.email
            || row.display_name != profile.display_name
            || row.user_kind != profile.user_kind
            || row.status != profile.status
            || row.source_position < profile.source_position
    })
}

/// Provider time helper for hosts that stamp scrape facts.
pub fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed::domain_event::DomainEventContract;

    #[test]
    fn shared_secret_is_required_and_checked() {
        assert!(verify_shared_secret(Some("s3cret"), Some("s3cret")).is_ok());
        assert!(verify_shared_secret(Some("nope"), Some("s3cret")).is_err());
        assert!(verify_shared_secret(None, Some("s3cret")).is_err());
        assert!(verify_shared_secret(Some("s3cret"), None).is_err());
        assert_eq!(
            presented_secret(Some("abc"), Some("Bearer other")),
            Some("abc")
        );
        assert_eq!(presented_secret(None, Some("Bearer tok")), Some("tok"));
    }

    #[test]
    fn maps_human_and_machine_action_events() {
        let created = map_ingress(&ZitadelIngressInput {
            event_type: HUMAN_CREATED.into(),
            user_id: "sub-1".into(),
            email: "ada@example.com".into(),
            display_name: "Ada".into(),
            sequence: 3,
        })
        .unwrap();
        assert_eq!(created.user_kind, "human");
        assert_eq!(created.status, "active");
        assert_eq!(created.source_position, 6);

        let machine = map_ingress(&ZitadelIngressInput {
            event_type: MACHINE_CREATED.into(),
            user_id: "bot-1".into(),
            email: String::new(),
            display_name: "MCP".into(),
            sequence: 1,
        })
        .unwrap();
        assert_eq!(machine.user_kind, "machine");

        let deactivated = map_ingress(&ZitadelIngressInput {
            event_type: HUMAN_DEACTIVATED.into(),
            user_id: "sub-1".into(),
            email: "ada@example.com".into(),
            display_name: "Ada".into(),
            sequence: 4,
        })
        .unwrap();
        assert_eq!(deactivated.status, "deactivated");
        assert!(map_ingress(&ZitadelIngressInput {
            event_type: "zitadel.user.human.removed.v1".into(),
            user_id: "sub-1".into(),
            email: "ada@example.com".into(),
            display_name: "Ada".into(),
            sequence: 5,
        })
        .is_err());
    }

    #[test]
    fn scrape_maps_listed_users_and_provisioned_event_keeps_kind() {
        let profile = map_scraped(&ScrapedUser {
            user_id: "bot-1".into(),
            email: String::new(),
            display_name: "Worker".into(),
            user_kind: "machine".into(),
            status: "active".into(),
            sequence: 2,
        })
        .unwrap();
        assert_eq!(profile.source_position, 5);
        let event = IdentityUserProvisioned::from(&profile);
        assert_eq!(event.user_kind, "machine");
        assert_eq!(
            IdentityUserProvisioned::EVENT_NAME,
            "identity.user_provisioned"
        );
    }
}
