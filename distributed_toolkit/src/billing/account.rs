//! Billing account aggregate.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use crate::error::{require_nonempty, ToolkitError, ToolkitResult};
use distributed_identity::entitlements::EntitlementSubjectKind;

/// Payment provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BillingProvider {
    Stripe,
    Paddle,
}

impl BillingProvider {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stripe => "stripe",
            Self::Paddle => "paddle",
        }
    }

    pub fn parse(value: &str) -> ToolkitResult<Self> {
        match value {
            "stripe" => Ok(Self::Stripe),
            "paddle" => Ok(Self::Paddle),
            other => Err(ToolkitError::rejected(format!(
                "unknown billing provider '{other}'"
            ))),
        }
    }
}

/// Public billing account state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct BillingAccountState {
    pub account_id: String,
    pub subject_kind: String,
    pub subject_id: String,
    pub provider: String,
    pub customer_id: Option<String>,
    pub email: String,
}

/// Customer record for one subject and provider.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "account_id")]
pub struct BillingAccount {
    #[serde(skip, default)]
    pub entity: Entity,
    pub account_id: String,
    pub subject_kind: Option<EntitlementSubjectKind>,
    pub subject_id: String,
    pub provider: Option<BillingProvider>,
    pub customer_id: Option<String>,
    pub email: String,
}

impl From<&BillingAccount> for BillingAccountState {
    fn from(account: &BillingAccount) -> Self {
        Self {
            account_id: account.account_id.clone(),
            subject_kind: match account.subject_kind {
                Some(EntitlementSubjectKind::User) => "user".into(),
                Some(EntitlementSubjectKind::Org) => "org".into(),
                Some(EntitlementSubjectKind::Machine) => "machine".into(),
                None => String::new(),
            },
            subject_id: account.subject_id.clone(),
            provider: account
                .provider
                .map(BillingProvider::as_str)
                .unwrap_or_default()
                .to_string(),
            customer_id: account.customer_id.clone(),
            email: account.email.clone(),
        }
    }
}

impl BillingAccount {
    pub fn is_created(&self) -> bool {
        !self.account_id.is_empty()
    }
}

#[sourced(
    entity,
    events = "BillingAccountEvent",
    aggregate_type = "toolkit.billing_account",
    domain_state = BillingAccountState,
)]
impl BillingAccount {
    pub fn open(
        &mut self,
        account_id: impl Into<String>,
        subject_kind: EntitlementSubjectKind,
        subject_id: impl Into<String>,
        provider: BillingProvider,
        email: impl Into<String>,
    ) -> ToolkitResult<()> {
        if self.is_created() {
            return Err(ToolkitError::rejected("billing account already exists"));
        }
        let account_id = require_nonempty(&account_id.into(), "account_id")?;
        let subject_id = require_nonempty(&subject_id.into(), "subject_id")?;
        let email = require_nonempty(&email.into(), "email")?;
        if !email.contains('@') {
            return Err(ToolkitError::rejected("email must contain '@'"));
        }
        self.record_opened(account_id, subject_kind, subject_id, provider, email)?;
        Ok(())
    }

    #[event("toolkit.billing_account.opened", version = 1, domain)]
    fn record_opened(
        &mut self,
        account_id: String,
        subject_kind: EntitlementSubjectKind,
        subject_id: String,
        provider: BillingProvider,
        email: String,
    ) {
        self.entity.set_id(&account_id);
        self.account_id = account_id;
        self.subject_kind = Some(subject_kind);
        self.subject_id = subject_id;
        self.provider = Some(provider);
        self.customer_id = None;
        self.email = email;
    }

    pub fn link_customer(&mut self, customer_id: impl Into<String>) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("billing account not found"));
        }
        let customer_id = require_nonempty(&customer_id.into(), "customer_id")?;
        if self.customer_id.as_deref() == Some(customer_id.as_str()) {
            return Ok(());
        }
        self.record_customer_linked(customer_id)?;
        Ok(())
    }

    #[event("toolkit.billing_account.customer_linked", version = 1, domain)]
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
                EntitlementSubjectKind::Org,
                "org-1",
                BillingProvider::Stripe,
                "billing@example.com",
            )
            .unwrap();
        account.link_customer("cus_123").unwrap();
        account.link_customer("cus_123").unwrap();
        assert_eq!(account.customer_id.as_deref(), Some("cus_123"));
    }
}
