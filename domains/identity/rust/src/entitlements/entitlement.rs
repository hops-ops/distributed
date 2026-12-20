//! Entitlements and feature flags.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use crate::error::{require_nonempty, IdentityError, IdentityResult};

/// Who the grant applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntitlementSubjectKind {
    User,
    Org,
    Machine,
}

/// Public entitlement state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct EntitlementState {
    pub entitlement_id: String,
    pub subject_kind: String,
    pub subject_id: String,
    pub kind: String,
    pub external_ref: Option<String>,
    pub expires_at_ms: Option<i64>,
    pub revoked: bool,
}

/// Per-user or per-org grant (paid tier, feature, Stripe subscription).
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "entitlement_id")]
pub struct Entitlement {
    #[serde(skip, default)]
    pub entity: Entity,
    pub entitlement_id: String,
    pub subject_kind: Option<EntitlementSubjectKind>,
    pub subject_id: String,
    pub kind: String,
    pub external_ref: Option<String>,
    pub expires_at_ms: Option<i64>,
    pub revoked: bool,
}

impl From<&Entitlement> for EntitlementState {
    fn from(grant: &Entitlement) -> Self {
        Self {
            entitlement_id: grant.entitlement_id.clone(),
            subject_kind: match grant.subject_kind {
                Some(EntitlementSubjectKind::User) => "user".into(),
                Some(EntitlementSubjectKind::Org) => "org".into(),
                Some(EntitlementSubjectKind::Machine) => "machine".into(),
                None => String::new(),
            },
            subject_id: grant.subject_id.clone(),
            kind: grant.kind.clone(),
            external_ref: grant.external_ref.clone(),
            expires_at_ms: grant.expires_at_ms,
            revoked: grant.revoked,
        }
    }
}

impl Entitlement {
    pub fn is_created(&self) -> bool {
        !self.entitlement_id.is_empty()
    }

    pub fn is_active_at(&self, now_ms: i64) -> bool {
        self.is_created() && !self.revoked && self.expires_at_ms.is_none_or(|exp| now_ms < exp)
    }
}

#[sourced(
    entity,
    events = "EntitlementEvent",
    aggregate_type = "identity.entitlement",
    domain_state = EntitlementState,
)]
impl Entitlement {
    pub fn grant(
        &mut self,
        entitlement_id: impl Into<String>,
        subject_kind: EntitlementSubjectKind,
        subject_id: impl Into<String>,
        kind: impl Into<String>,
        external_ref: Option<String>,
        expires_at_ms: Option<i64>,
    ) -> IdentityResult<()> {
        let entitlement_id = require_nonempty(&entitlement_id.into(), "entitlement_id")?;
        let subject_id = require_nonempty(&subject_id.into(), "subject_id")?;
        let kind = require_nonempty(&kind.into(), "kind")?;
        if self.is_created() {
            if self.entitlement_id != entitlement_id {
                return Err(IdentityError::rejected("entitlement id mismatch"));
            }
            if self.revoked {
                self.record_granted(
                    entitlement_id,
                    subject_kind,
                    subject_id,
                    kind,
                    external_ref,
                    expires_at_ms,
                )?;
                return Ok(());
            }
            if self.subject_id == subject_id && self.kind == kind {
                if self.expires_at_ms != expires_at_ms || self.external_ref != external_ref {
                    self.record_renewed(external_ref, expires_at_ms)?;
                }
                return Ok(());
            }
            return Err(IdentityError::rejected("entitlement already exists"));
        }
        self.record_granted(
            entitlement_id,
            subject_kind,
            subject_id,
            kind,
            external_ref,
            expires_at_ms,
        )?;
        Ok(())
    }

    #[event("identity.entitlement.granted", version = 1, domain)]
    fn record_granted(
        &mut self,
        entitlement_id: String,
        subject_kind: EntitlementSubjectKind,
        subject_id: String,
        kind: String,
        external_ref: Option<String>,
        expires_at_ms: Option<i64>,
    ) {
        self.entity.set_id(&entitlement_id);
        self.entitlement_id = entitlement_id;
        self.subject_kind = Some(subject_kind);
        self.subject_id = subject_id;
        self.kind = kind;
        self.external_ref = external_ref;
        self.expires_at_ms = expires_at_ms;
        self.revoked = false;
    }

    #[event("identity.entitlement.renewed", version = 1, domain)]
    fn record_renewed(&mut self, external_ref: Option<String>, expires_at_ms: Option<i64>) {
        self.external_ref = external_ref;
        self.expires_at_ms = expires_at_ms;
        self.revoked = false;
    }

    pub fn revoke(&mut self) -> IdentityResult<()> {
        if !self.is_created() {
            return Err(IdentityError::rejected("entitlement not found"));
        }
        if self.revoked {
            return Ok(());
        }
        self.record_revoked()?;
        Ok(())
    }

    #[event("identity.entitlement.revoked", version = 1, domain)]
    fn record_revoked(&mut self) {
        self.revoked = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entitlement_grant_is_idempotent_and_respects_expiry() {
        let mut grant = Entitlement::default();
        grant
            .grant(
                "e1",
                EntitlementSubjectKind::Org,
                "org-1",
                "pro",
                Some("sub_123".into()),
                Some(50),
            )
            .unwrap();
        grant
            .grant(
                "e1",
                EntitlementSubjectKind::Org,
                "org-1",
                "pro",
                Some("sub_123".into()),
                Some(50),
            )
            .unwrap();
        assert!(grant.is_active_at(10));
        assert!(!grant.is_active_at(50));
        grant.revoke().unwrap();
        assert!(!grant.is_active_at(10));
    }

    #[test]
    fn entitlement_renews_expiry_and_regrants_after_revoke() {
        let mut grant = Entitlement::default();
        grant
            .grant(
                "e1",
                EntitlementSubjectKind::Org,
                "org-1",
                "pro",
                Some("sub_123".into()),
                Some(50),
            )
            .unwrap();
        grant
            .grant(
                "e1",
                EntitlementSubjectKind::Org,
                "org-1",
                "pro",
                Some("sub_123".into()),
                Some(90),
            )
            .unwrap();
        assert!(grant.is_active_at(50));
        assert!(!grant.is_active_at(90));
        grant.revoke().unwrap();
        grant
            .grant(
                "e1",
                EntitlementSubjectKind::Org,
                "org-1",
                "pro",
                Some("sub_123".into()),
                Some(120),
            )
            .unwrap();
        assert!(grant.is_active_at(100));
        assert!(!grant.revoked);
    }
}
