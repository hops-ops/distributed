//! Entitlement grant aggregate.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use crate::error::{require_nonempty, CommerceError, CommerceResult};
use crate::tenant::SubjectKind;

/// Public entitlement state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct EntitlementState {
    /// Entitlement id.
    pub entitlement_id: String,
    /// Owning tenant.
    pub tenant_id: String,
    /// Subject kind label.
    pub subject_kind: String,
    /// Subject id.
    pub subject_id: String,
    /// Entitlement key / plan kind.
    pub kind: String,
    /// External provider reference.
    pub external_ref: Option<String>,
    /// Expiry, Unix milliseconds.
    pub expires_at_ms: Option<i64>,
    /// Whether the grant is revoked.
    pub revoked: bool,
}

/// Per-user or per-org grant.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "entitlement_id")]
pub struct Entitlement {
    /// Event-sourced entity.
    #[serde(skip, default)]
    pub entity: Entity,
    /// Entitlement id.
    pub entitlement_id: String,
    /// Owning tenant.
    pub tenant_id: String,
    /// Subject kind.
    pub subject_kind: Option<SubjectKind>,
    /// Subject id.
    pub subject_id: String,
    /// Entitlement key.
    pub kind: String,
    /// External provider reference.
    pub external_ref: Option<String>,
    /// Expiry, Unix milliseconds.
    pub expires_at_ms: Option<i64>,
    /// Whether the grant is revoked.
    pub revoked: bool,
}

impl From<&Entitlement> for EntitlementState {
    fn from(grant: &Entitlement) -> Self {
        Self {
            entitlement_id: grant.entitlement_id.clone(),
            tenant_id: grant.tenant_id.clone(),
            subject_kind: grant
                .subject_kind
                .map(SubjectKind::as_str)
                .unwrap_or_default()
                .to_string(),
            subject_id: grant.subject_id.clone(),
            kind: grant.kind.clone(),
            external_ref: grant.external_ref.clone(),
            expires_at_ms: grant.expires_at_ms,
            revoked: grant.revoked,
        }
    }
}

impl Entitlement {
    /// Whether the grant stream has been created.
    pub fn is_created(&self) -> bool {
        !self.entitlement_id.is_empty()
    }

    /// Whether the grant is active at `now_ms`.
    pub fn is_active_at(&self, now_ms: i64) -> bool {
        self.is_created() && !self.revoked && self.expires_at_ms.is_none_or(|exp| now_ms < exp)
    }
}

#[sourced(
    entity,
    events = "EntitlementEvent",
    aggregate_type = "commerce.entitlement",
    domain_state = EntitlementState,
)]
#[allow(clippy::too_many_arguments)]
impl Entitlement {
    /// Grant or renew access. Re-granting after revoke restores access.
    #[allow(clippy::too_many_arguments)]
    pub fn grant(
        &mut self,
        entitlement_id: impl Into<String>,
        tenant_id: impl Into<String>,
        subject_kind: SubjectKind,
        subject_id: impl Into<String>,
        kind: impl Into<String>,
        external_ref: Option<String>,
        expires_at_ms: Option<i64>,
    ) -> CommerceResult<()> {
        let entitlement_id = require_nonempty(&entitlement_id.into(), "entitlement_id")?;
        let tenant_id = require_nonempty(&tenant_id.into(), "tenant_id")?;
        let subject_id = require_nonempty(&subject_id.into(), "subject_id")?;
        let kind = require_nonempty(&kind.into(), "kind")?;
        if self.is_created() {
            if self.entitlement_id != entitlement_id {
                return Err(CommerceError::rejected("entitlement id mismatch"));
            }
            if self.tenant_id != tenant_id {
                return Err(CommerceError::rejected("entitlement tenant mismatch"));
            }
            if self.revoked {
                self.record_granted(
                    entitlement_id,
                    tenant_id,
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
            return Err(CommerceError::rejected("entitlement already exists"));
        }
        self.record_granted(
            entitlement_id,
            tenant_id,
            subject_kind,
            subject_id,
            kind,
            external_ref,
            expires_at_ms,
        )?;
        Ok(())
    }

    #[event("commerce.entitlement.granted", version = 1, domain)]
    fn record_granted(
        &mut self,
        entitlement_id: String,
        tenant_id: String,
        subject_kind: SubjectKind,
        subject_id: String,
        kind: String,
        external_ref: Option<String>,
        expires_at_ms: Option<i64>,
    ) {
        self.entity.set_id(&entitlement_id);
        self.entitlement_id = entitlement_id;
        self.tenant_id = tenant_id;
        self.subject_kind = Some(subject_kind);
        self.subject_id = subject_id;
        self.kind = kind;
        self.external_ref = external_ref;
        self.expires_at_ms = expires_at_ms;
        self.revoked = false;
    }

    #[event("commerce.entitlement.renewed", version = 1, domain)]
    fn record_renewed(&mut self, external_ref: Option<String>, expires_at_ms: Option<i64>) {
        self.external_ref = external_ref;
        self.expires_at_ms = expires_at_ms;
        self.revoked = false;
    }

    /// Revoke the grant. A second revoke is a no-op.
    pub fn revoke(&mut self) -> CommerceResult<()> {
        if !self.is_created() {
            return Err(CommerceError::rejected("entitlement not found"));
        }
        if self.revoked {
            return Ok(());
        }
        self.record_revoked()?;
        Ok(())
    }

    #[event("commerce.entitlement.revoked", version = 1, domain)]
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
                "org-1",
                SubjectKind::Org,
                "org-1",
                "pro",
                Some("sub_123".into()),
                Some(50),
            )
            .unwrap();
        grant
            .grant(
                "e1",
                "org-1",
                SubjectKind::Org,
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
}
