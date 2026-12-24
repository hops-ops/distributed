//! In-process commerce service with tenant-scoped commands.

use std::collections::BTreeMap;
use std::sync::Mutex;

use distributed::{AggregateRepository, InMemoryRepository, RepositoryError};

use crate::account::BillingAccount;
use crate::entitlement::Entitlement;
use crate::entitlement_sync::entitlement_id_for;
use crate::error::{CommerceError, CommerceResult};
use crate::plan::Plan;
use crate::provider::{BillingProviderClient, CheckoutRequest};
use crate::receipt::BillingWebhookReceipt;
use crate::session::BillingHttpRequest;
use crate::subscription::Subscription;
use crate::tenant::{Actor, SubjectKind};
use crate::webhook::BillingWebhookEvent;
use crate::workflow::{apply_verified_webhook, effective_plan, BillingApplyOutcome};

/// Commerce command and query facade over in-memory stores.
pub struct CommerceService<P> {
    provider: P,
    plans: AggregateRepository<InMemoryRepository, Plan>,
    accounts: AggregateRepository<InMemoryRepository, BillingAccount>,
    subscriptions: AggregateRepository<InMemoryRepository, Subscription>,
    entitlements: AggregateRepository<InMemoryRepository, Entitlement>,
    receipts: AggregateRepository<InMemoryRepository, BillingWebhookReceipt>,
    subscription_by_tenant: Mutex<BTreeMap<String, String>>,
}

impl<P: BillingProviderClient> CommerceService<P> {
    /// Create a service backed by fresh in-memory repositories.
    pub fn new(provider: P) -> Self {
        let store = InMemoryRepository::new();
        Self {
            provider,
            plans: AggregateRepository::new(store.clone()),
            accounts: AggregateRepository::new(store.clone()),
            subscriptions: AggregateRepository::new(store.clone()),
            entitlements: AggregateRepository::new(store.clone()),
            receipts: AggregateRepository::new(store),
            subscription_by_tenant: Mutex::new(BTreeMap::new()),
        }
    }

    /// Provider client.
    pub fn provider(&self) -> &P {
        &self.provider
    }

    /// Define a tenant plan.
    pub async fn define_plan(
        &self,
        actor: &Actor,
        plan_id: &str,
        name: &str,
        price_id: &str,
        entitlement_keys: Vec<String>,
    ) -> CommerceResult<Plan> {
        actor.require_manage_billing(&actor.tenant_id)?;
        let stream_id = plan_stream_id(&actor.tenant_id, plan_id);
        let mut plan = self.load_plan(&stream_id).await?;
        if plan.is_created() && plan.tenant_id != actor.tenant_id {
            return Err(CommerceError::forbidden("plan belongs to another tenant"));
        }
        plan.define(
            &stream_id,
            &actor.tenant_id,
            name,
            price_id,
            entitlement_keys,
        )?;
        self.commit_plan(&mut plan).await?;
        Ok(plan)
    }

    /// Open a billing account for the actor's tenant.
    pub async fn open_account(
        &self,
        actor: &Actor,
        account_id: &str,
        email: &str,
    ) -> CommerceResult<BillingAccount> {
        actor.require_manage_billing(&actor.tenant_id)?;
        let mut account = self.load_account(account_id).await?;
        account.open(
            account_id,
            &actor.tenant_id,
            SubjectKind::Org,
            &actor.tenant_id,
            self.provider.kind(),
            email,
        )?;
        self.commit_account(&mut account).await?;
        Ok(account)
    }

    /// Stage a checkout session for an existing account.
    pub async fn checkout(
        &self,
        actor: &Actor,
        account_id: &str,
        plan_id: &str,
        success_url: &str,
        cancel_url: &str,
    ) -> CommerceResult<BillingHttpRequest> {
        actor.require_manage_billing(&actor.tenant_id)?;
        let account = self.require_account(actor, account_id).await?;
        let plan = self.require_plan(actor, plan_id).await?;
        if !plan.active {
            return Err(CommerceError::rejected("plan is retired"));
        }
        self.provider.checkout_session(
            &account,
            &CheckoutRequest {
                price_id: plan.price_id.clone(),
                success_url: success_url.to_string(),
                cancel_url: cancel_url.to_string(),
            },
        )
    }

    /// Stage a customer-portal session.
    pub async fn portal(
        &self,
        actor: &Actor,
        account_id: &str,
        return_url: &str,
    ) -> CommerceResult<BillingHttpRequest> {
        actor.require_manage_billing(&actor.tenant_id)?;
        let account = self.require_account(actor, account_id).await?;
        if account.customer_id.is_none() {
            return Err(CommerceError::rejected("customer is not linked"));
        }
        self.provider.portal_session(&account, return_url)
    }

    /// Link a provider customer id.
    pub async fn link_customer(
        &self,
        actor: &Actor,
        account_id: &str,
        customer_id: &str,
    ) -> CommerceResult<BillingAccount> {
        actor.require_manage_billing(&actor.tenant_id)?;
        let mut account = self.require_account(actor, account_id).await?;
        account.link_customer(customer_id)?;
        self.commit_account(&mut account).await?;
        Ok(account)
    }

    /// Verify and apply a provider webhook for `account_id`.
    pub async fn ingest_webhook(
        &self,
        account_id: &str,
        signature_header: &str,
        payload: &[u8],
        now_unix_secs: i64,
    ) -> CommerceResult<BillingApplyOutcome> {
        let event = self
            .provider
            .verify_webhook(signature_header, payload, now_unix_secs)?;
        self.apply_event(account_id, &event, now_unix_secs.saturating_mul(1000))
            .await
    }

    /// Apply an already verified webhook event.
    pub async fn apply_event(
        &self,
        account_id: &str,
        event: &BillingWebhookEvent,
        now_ms: i64,
    ) -> CommerceResult<BillingApplyOutcome> {
        let mut account = self.load_account(account_id).await?;
        if !account.is_created() {
            return Err(CommerceError::rejected("billing account not found"));
        }
        if account.provider != Some(event.provider) {
            return Err(CommerceError::rejected(
                "webhook provider does not match billing account",
            ));
        }
        if let Some(customer_id) = event.customer_id.as_deref() {
            if account.customer_id.is_none() {
                account.link_customer(customer_id)?;
            } else if account.customer_id.as_deref() != Some(customer_id) {
                return Err(CommerceError::rejected(
                    "webhook customer does not match billing account",
                ));
            }
        }
        let receipt_id = crate::webhook::webhook_receipt_id(event.provider, &event.event_id);
        let mut receipt = self.load_receipt(&receipt_id).await?;
        let subscription_id = event
            .subscription_id
            .clone()
            .ok_or_else(|| CommerceError::rejected("webhook missing subscription id"))?;
        let mut subscription = self.load_subscription(&subscription_id).await?;
        if subscription.is_created()
            && (subscription.tenant_id != account.tenant_id
                || subscription.account_id != account.account_id)
        {
            return Err(CommerceError::forbidden(
                "subscription belongs to another billing account",
            ));
        }
        let previous_plan = subscription.is_created().then(|| subscription.plan.clone());
        let previous_id = previous_plan
            .as_deref()
            .map(|plan| entitlement_id_for(&subscription_id, plan));
        let next_id = entitlement_id_for(&subscription_id, effective_plan(&subscription, event)?);
        let mut previous = match previous_id {
            Some(id) if id != next_id => self.load_entitlement(&id).await?,
            _ => Entitlement::default(),
        };
        let mut entitlement = self.load_entitlement(&next_id).await?;
        let previous_ref = previous.is_created().then_some(&mut previous);
        let outcome = apply_verified_webhook(
            &mut receipt,
            &account,
            &mut subscription,
            previous_ref,
            &mut entitlement,
            event,
            now_ms,
        )?;
        if outcome == BillingApplyOutcome::Applied {
            // Never link a customer before the entire transition validates.
            self.commit_account(&mut account).await?;
            // Persist the revocation while the subscription still identifies
            // the old plan. A retry can then reconstruct any missing writes.
            if previous.is_created() {
                self.commit_entitlement(&mut previous).await?;
            }
            self.commit_subscription(&mut subscription).await?;
            if entitlement.is_created() {
                self.commit_entitlement(&mut entitlement).await?;
            }
            self.commit_receipt(&mut receipt).await?;
            self.subscription_by_tenant
                .lock()
                .map_err(|_| CommerceError::rejected("subscription index lock poisoned"))?
                .insert(
                    account.tenant_id.clone(),
                    subscription.subscription_id.clone(),
                );
        }
        Ok(outcome)
    }

    /// Whether `actor` currently holds `kind` in their tenant.
    pub async fn has_entitlement(
        &self,
        actor: &Actor,
        kind: &str,
        now_ms: i64,
    ) -> CommerceResult<bool> {
        actor.require_read_billing(&actor.tenant_id)?;
        let Some(subscription) = self.subscription_for_tenant(&actor.tenant_id).await? else {
            return Ok(false);
        };
        let entitlement = self
            .load_entitlement(&entitlement_id_for(&subscription.subscription_id, kind))
            .await?;
        Ok(entitlement.tenant_id == actor.tenant_id && entitlement.is_active_at(now_ms))
    }

    /// Load a tenant-scoped subscription for the actor.
    pub async fn subscription_for_actor(
        &self,
        actor: &Actor,
    ) -> CommerceResult<Option<Subscription>> {
        actor.require_read_billing(&actor.tenant_id)?;
        self.subscription_for_tenant(&actor.tenant_id).await
    }

    async fn subscription_for_tenant(
        &self,
        tenant_id: &str,
    ) -> CommerceResult<Option<Subscription>> {
        let subscription_id = self
            .subscription_by_tenant
            .lock()
            .map_err(|_| CommerceError::rejected("subscription index lock poisoned"))?
            .get(tenant_id)
            .cloned();
        let Some(subscription_id) = subscription_id else {
            return Ok(None);
        };
        let subscription = self.load_subscription(&subscription_id).await?;
        if subscription.is_created() {
            Ok(Some(subscription))
        } else {
            Ok(None)
        }
    }

    /// Load a subscription by id after a tenant check.
    pub async fn subscription(
        &self,
        actor: &Actor,
        subscription_id: &str,
    ) -> CommerceResult<Subscription> {
        actor.require_read_billing(&actor.tenant_id)?;
        let subscription = self.load_subscription(subscription_id).await?;
        if !subscription.is_created() {
            return Err(CommerceError::rejected("subscription not found"));
        }
        if subscription.tenant_id != actor.tenant_id {
            return Err(CommerceError::forbidden(
                "subscription belongs to another tenant",
            ));
        }
        Ok(subscription)
    }

    /// Load an entitlement by id after a tenant check.
    pub async fn entitlement(
        &self,
        actor: &Actor,
        entitlement_id: &str,
        now_ms: i64,
    ) -> CommerceResult<bool> {
        actor.require_read_billing(&actor.tenant_id)?;
        let entitlement = self.load_entitlement(entitlement_id).await?;
        if !entitlement.is_created() {
            return Ok(false);
        }
        if entitlement.tenant_id != actor.tenant_id {
            return Err(CommerceError::forbidden(
                "entitlement belongs to another tenant",
            ));
        }
        Ok(entitlement.is_active_at(now_ms))
    }

    async fn require_account(
        &self,
        actor: &Actor,
        account_id: &str,
    ) -> CommerceResult<BillingAccount> {
        let account = self.load_account(account_id).await?;
        if !account.is_created() {
            return Err(CommerceError::rejected("billing account not found"));
        }
        if account.tenant_id != actor.tenant_id {
            return Err(CommerceError::forbidden(
                "billing account belongs to another tenant",
            ));
        }
        Ok(account)
    }

    async fn require_plan(&self, actor: &Actor, plan_id: &str) -> CommerceResult<Plan> {
        let plan = self
            .load_plan(&plan_stream_id(&actor.tenant_id, plan_id))
            .await?;
        if !plan.is_created() {
            return Err(CommerceError::rejected("plan not found"));
        }
        if plan.tenant_id != actor.tenant_id {
            return Err(CommerceError::forbidden("plan belongs to another tenant"));
        }
        Ok(plan)
    }

    async fn load_plan(&self, id: &str) -> CommerceResult<Plan> {
        Ok(self
            .plans
            .get(id)
            .await
            .map_err(repo_error)?
            .unwrap_or_default())
    }

    async fn load_account(&self, id: &str) -> CommerceResult<BillingAccount> {
        Ok(self
            .accounts
            .get(id)
            .await
            .map_err(repo_error)?
            .unwrap_or_default())
    }

    async fn load_subscription(&self, id: &str) -> CommerceResult<Subscription> {
        Ok(self
            .subscriptions
            .get(id)
            .await
            .map_err(repo_error)?
            .unwrap_or_default())
    }

    async fn load_entitlement(&self, id: &str) -> CommerceResult<Entitlement> {
        Ok(self
            .entitlements
            .get(id)
            .await
            .map_err(repo_error)?
            .unwrap_or_default())
    }

    async fn load_receipt(&self, id: &str) -> CommerceResult<BillingWebhookReceipt> {
        Ok(self
            .receipts
            .get(id)
            .await
            .map_err(repo_error)?
            .unwrap_or_default())
    }

    async fn commit_plan(&self, plan: &mut Plan) -> CommerceResult<()> {
        self.plans
            .publish_events()
            .commit(plan)
            .await
            .map_err(repo_error)?;
        Ok(())
    }

    async fn commit_account(&self, account: &mut BillingAccount) -> CommerceResult<()> {
        if account.entity.new_events().is_empty() {
            return Ok(());
        }
        self.accounts
            .publish_events()
            .commit(account)
            .await
            .map_err(repo_error)?;
        Ok(())
    }

    async fn commit_subscription(&self, subscription: &mut Subscription) -> CommerceResult<()> {
        if subscription.entity.new_events().is_empty() {
            return Ok(());
        }
        self.subscriptions
            .publish_events()
            .commit(subscription)
            .await
            .map_err(repo_error)?;
        Ok(())
    }

    async fn commit_entitlement(&self, entitlement: &mut Entitlement) -> CommerceResult<()> {
        if entitlement.entity.new_events().is_empty() {
            return Ok(());
        }
        self.entitlements
            .publish_events()
            .commit(entitlement)
            .await
            .map_err(repo_error)?;
        Ok(())
    }

    async fn commit_receipt(&self, receipt: &mut BillingWebhookReceipt) -> CommerceResult<()> {
        if receipt.entity.new_events().is_empty() {
            return Ok(());
        }
        self.receipts
            .publish_events()
            .commit(receipt)
            .await
            .map_err(repo_error)?;
        Ok(())
    }
}

fn repo_error(error: RepositoryError) -> CommerceError {
    CommerceError::rejected(error.to_string())
}

fn plan_stream_id(tenant_id: &str, plan_id: &str) -> String {
    format!("{tenant_id}:{plan_id}")
}
