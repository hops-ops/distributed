//! User accounts and API keys.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use crate::crypto::user_id_for;
use crate::error::{require_nonempty, IdentityError, IdentityResult};

/// Account status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AccountStatus {
    #[default]
    Active,
    Suspended,
}

/// Public user-account state carried by domain events.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct UserAccountState {
    pub user_id: String,
    pub issuer: String,
    pub subject: String,
    pub email: String,
    pub display_name: String,
    pub status: String,
}

/// Event-sourced user linked to an OIDC issuer + subject.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "user_id")]
pub struct UserAccount {
    #[serde(skip, default)]
    pub entity: Entity,
    pub user_id: String,
    pub issuer: String,
    pub subject: String,
    pub email: String,
    pub display_name: String,
    pub status: AccountStatus,
}

impl From<&UserAccount> for UserAccountState {
    fn from(account: &UserAccount) -> Self {
        Self {
            user_id: account.user_id.clone(),
            issuer: account.issuer.clone(),
            subject: account.subject.clone(),
            email: account.email.clone(),
            display_name: account.display_name.clone(),
            status: match account.status {
                AccountStatus::Active => "active".into(),
                AccountStatus::Suspended => "suspended".into(),
            },
        }
    }
}

impl UserAccount {
    pub fn is_created(&self) -> bool {
        !self.user_id.is_empty()
    }
}

impl crate::principal::Principal for UserAccount {
    fn principal_id(&self) -> &str {
        &self.user_id
    }

    fn kind(&self) -> crate::principal::PrincipalKind {
        crate::principal::PrincipalKind::User
    }

    fn roles(&self) -> &[String] {
        &[]
    }

    fn permissions(&self) -> &[String] {
        &[]
    }
}

impl UserAccount {
    /// Whether the account exists and is active. Status is not a permission.
    pub fn is_active(&self) -> bool {
        self.is_created() && self.status == AccountStatus::Active
    }
}

#[sourced(
    entity,
    events = "UserAccountEvent",
    aggregate_type = "identity.user_account",
    domain_state = UserAccountState,
)]
impl UserAccount {
    /// Idempotently provision (or refresh) the account for issuer + subject.
    pub fn provision(
        &mut self,
        issuer: impl Into<String>,
        subject: impl Into<String>,
        email: impl Into<String>,
        display_name: impl Into<String>,
    ) -> IdentityResult<()> {
        let issuer = require_nonempty(&issuer.into(), "issuer")?;
        let subject = require_nonempty(&subject.into(), "subject")?;
        let email = email.into().trim().to_string();
        let display_name = display_name.into().trim().to_string();
        let user_id = user_id_for(&issuer, &subject);
        if !self.is_created() {
            self.record_provisioned(user_id, issuer, subject, email, display_name)?;
            return Ok(());
        }
        if self.issuer.trim_end_matches('/') != issuer.trim_end_matches('/')
            || self.subject != subject
        {
            return Err(IdentityError::rejected(
                "account is already linked to a different issuer/subject",
            ));
        }
        if self.email == email && self.display_name == display_name {
            return Ok(());
        }
        self.record_profile_updated(email, display_name)?;
        Ok(())
    }

    #[event("identity.user_account.provisioned", version = 1, domain)]
    fn record_provisioned(
        &mut self,
        user_id: String,
        issuer: String,
        subject: String,
        email: String,
        display_name: String,
    ) {
        self.entity.set_id(&user_id);
        self.user_id = user_id;
        self.issuer = issuer;
        self.subject = subject;
        self.email = email;
        self.display_name = display_name;
        self.status = AccountStatus::Active;
    }

    #[event("identity.user_account.profile_updated", version = 1, domain)]
    fn record_profile_updated(&mut self, email: String, display_name: String) {
        self.email = email;
        self.display_name = display_name;
    }

    pub fn suspend(&mut self) -> IdentityResult<()> {
        if !self.is_created() {
            return Err(IdentityError::rejected("account is not provisioned"));
        }
        if self.status == AccountStatus::Suspended {
            return Ok(());
        }
        self.record_suspended()?;
        Ok(())
    }

    #[event("identity.user_account.suspended", version = 1, domain)]
    fn record_suspended(&mut self) {
        self.status = AccountStatus::Suspended;
    }

    pub fn activate(&mut self) -> IdentityResult<()> {
        if !self.is_created() {
            return Err(IdentityError::rejected("account is not provisioned"));
        }
        if self.status == AccountStatus::Active {
            return Ok(());
        }
        self.record_activated()?;
        Ok(())
    }

    #[event("identity.user_account.activated", version = 1, domain)]
    fn record_activated(&mut self) {
        self.status = AccountStatus::Active;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::user_id_for;

    #[test]
    fn provision_is_idempotent_for_the_same_issuer_and_subject() {
        let mut account = UserAccount::default();
        account
            .provision("https://issuer.example/", "sub-1", "a@example.com", "Ada")
            .unwrap();
        let version = account.entity.version();
        account
            .provision("https://issuer.example", "sub-1", "a@example.com", "Ada")
            .unwrap();
        assert_eq!(account.entity.version(), version);
        account
            .provision(
                "https://issuer.example",
                "sub-1",
                "ada@example.com",
                "Ada L.",
            )
            .unwrap();
        assert_eq!(account.email, "ada@example.com");
        assert_eq!(account.display_name, "Ada L.");
        assert_eq!(
            account.user_id,
            user_id_for("https://issuer.example", "sub-1")
        );
    }

    #[test]
    fn provision_rejects_a_different_subject_on_the_same_stream() {
        let mut account = UserAccount::default();
        account
            .provision("https://issuer.example", "sub-1", "a@example.com", "Ada")
            .unwrap();
        let err = account
            .provision("https://issuer.example", "sub-2", "b@example.com", "Bob")
            .unwrap_err();
        assert!(err.to_string().contains("different issuer"));
    }

    #[test]
    fn active_account_does_not_grant_admin_permissions() {
        use crate::principal::{authorize, Principal};

        let mut account = UserAccount::default();
        account
            .provision("https://issuer.example", "sub-1", "a@example.com", "Ada")
            .unwrap();
        assert!(account.is_active());
        assert!(account.roles().is_empty());
        assert!(account.permissions().is_empty());
        assert!(!authorize(&account, "admin"));
        assert!(!account.can("identity.organization.manage"));
    }
}
