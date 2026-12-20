//! Billing account aggregate.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use crate::error::{require_nonempty, CommerceError, CommerceResult};
use crate::tenant::SubjectKind;

/// Payment provider kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BillingProviderKind {
    /// Stripe.
    Stripe,
    /// Paddle.
    Paddle,
    /// Deterministic in-memory provider used by tests and local development.
    Memory,
}

impl BillingProviderKind {
    /// Stable lowercase label.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stripe => "stripe",
            Self::Paddle => "paddle",
            Self::Memory => "memory",
        }
    }

    /// Parse a provider label.
    pub fn parse(value: &str) -> CommerceResult<Self> {
        match value {
            "stripe" => Ok(Self::Stripe),
            "paddle" => Ok(Self::Paddle),
            "memory" => Ok(Self::Memory),
            other => Err(CommerceError::rejected(format!(
                "unknown billing provider '{other}'"
            ))),
        }
    }
}

/// Public billing account state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct BillingAccountState {
    /// Account id.
    pub account_id: String,
    /// Owning tenant.
    pub tenant_id: String,
    /// Subject kind label.
    pub subject_kind: String,
    /// Subject id.
    pub subject_id: String,
    /// Provider label.
    pub provider: String,
    /// Linked provider customer id.
    pub customer_id: Option<String>,
    /// Billing email.
    pub email: String,
}

/// Customer record for one subject and provider.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "account_id")]
pub struct BillingAccount {
    /// Event-sourced entity.
    #[serde(skip, default)]
    pub entity: Entity,
    /// Account id.
    pub account_id: String,
    /// Owning tenant.
    pub tenant_id: String,
    /// Subject kind.
    pub subject_kind: Option<SubjectKind>,
    /// Subject id.
    pub subject_id: String,
    /// Provider.
    pub provider: Option<BillingProviderKind>,
    /// Linked customer id.
    pub customer_id: Option<String>,
    /// Billing email.
    pub email: String,
}

impl From<&BillingAccount> for BillingAccountState {
    fn from(account: &BillingAccount) -> Self {
        Self {
            account_id: account.account_id.clone(),
            tenant_id: account.tenant_id.clone(),
            subject_kind: account
                .subject_kind
                .map(SubjectKind::as_str)
                .unwrap_or_default()
                .to_string(),
            subject_id: account.subject_id.clone(),
            provider: account
                .provider
                .map(BillingProviderKind::as_str)
                .unwrap_or_default()
                .to_string(),
            customer_id: account.customer_id.clone(),
            email: account.email.clone(),
        }
    }
}

impl BillingAccount {
    /// Whether the account stream has been created.
    pub fn is_created(&self) -> bool {
        !self.account_id.is_empty()
    }
}

#[sourced(
    entity,
    events = "BillingAccountEvent",
    aggregate_type = "commerce.billing_account",
    domain_state = BillingAccountState,
)]
impl BillingAccount {
    /// Open a billing account for one tenant subject.
    pub fn open(
        &mut self,
        account_id: impl Into<String>,
        tenant_id: impl Into<String>,
        subject_kind: SubjectKind,
        subject_id: impl Into<String>,
        provider: BillingProviderKind,
        email: impl Into<String>,
    ) -> CommerceResult<()> {
        if self.is_created() {
            return Err(CommerceError::rejected("billing account already exists"));
        }
        let account_id = require_nonempty(&account_id.into(), "account_id")?;
        let tenant_id = require_nonempty(&tenant_id.into(), "tenant_id")?;
        let subject_id = require_nonempty(&subject_id.into(), "subject_id")?;
        let email = require_nonempty(&email.into(), "email")?;
        if !email.contains('@') {
            return Err(CommerceError::rejected("email must contain '@'"));
        }
        self.record_opened(
            account_id,
            tenant_id,
            subject_kind,
            subject_id,
            provider,
            email,
        )?;
        Ok(())
    }

    #[event("commerce.billing_account.opened", version = 1, domain)]
    fn record_opened(
        &mut self,
        account_id: String,
        tenant_id: String,
        subject_kind: SubjectKind,
        subject_id: String,
        provider: BillingProviderKind,
        email: String,
    ) {
        self.entity.set_id(&account_id);
        self.account_id = account_id;
        self.tenant_id = tenant_id;
        self.subject_kind = Some(subject_kind);
        self.subject_id = subject_id;
        self.provider = Some(provider);
        self.customer_id = None;
        self.email = email;
    }

    /// Link a provider customer id. Relinking the same id is a no-op.
    pub fn link_customer(&mut self, customer_id: impl Into<String>) -> CommerceResult<()> {
        if !self.is_created() {
            return Err(CommerceError::rejected("billing account not found"));
        }
        let customer_id = require_nonempty(&customer_id.into(), "customer_id")?;
        if self.customer_id.as_deref() == Some(customer_id.as_str()) {
            return Ok(());
        }
        self.record_customer_linked(customer_id)?;
        Ok(())
    }

    #[event("commerce.billing_account.customer_linked", version = 1, domain)]
    fn record_customer_linked(&mut self, customer_id: String) {
        self.customer_id = Some(customer_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_and_link_customer_is_idempotent() {
        let mut account = BillingAccount::default();
        account
            .open(
                "acct-1",
                "org-1",
                SubjectKind::Org,
                "org-1",
                BillingProviderKind::Stripe,
                "billing@example.com",
            )
            .unwrap();
        account.link_customer("cus_123").unwrap();
        account.link_customer("cus_123").unwrap();
        assert_eq!(account.customer_id.as_deref(), Some("cus_123"));
    }
}
