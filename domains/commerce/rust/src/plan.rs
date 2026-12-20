//! Tenant-scoped plan catalog aggregate.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use crate::error::{require_nonempty, CommerceError, CommerceResult};

/// Public plan state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct PlanState {
    /// Plan id, unique within a tenant.
    pub plan_id: String,
    /// Owning tenant.
    pub tenant_id: String,
    /// Display name.
    pub name: String,
    /// Provider price identifier.
    pub price_id: String,
    /// Entitlement keys granted while this plan is active.
    pub entitlement_keys: Vec<String>,
    /// Whether new subscriptions may select this plan.
    pub active: bool,
}

/// Catalog entry for a paid plan.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "plan_id")]
pub struct Plan {
    /// Event-sourced entity.
    #[serde(skip, default)]
    pub entity: Entity,
    /// Plan id.
    pub plan_id: String,
    /// Owning tenant.
    pub tenant_id: String,
    /// Display name.
    pub name: String,
    /// Provider price identifier.
    pub price_id: String,
    /// Entitlement keys granted by this plan.
    pub entitlement_keys: Vec<String>,
    /// Whether the plan can be sold.
    pub active: bool,
}

impl From<&Plan> for PlanState {
    fn from(plan: &Plan) -> Self {
        Self {
            plan_id: plan.plan_id.clone(),
            tenant_id: plan.tenant_id.clone(),
            name: plan.name.clone(),
            price_id: plan.price_id.clone(),
            entitlement_keys: plan.entitlement_keys.clone(),
            active: plan.active,
        }
    }
}

impl Plan {
    /// Whether the plan stream has been created.
    pub fn is_created(&self) -> bool {
        !self.plan_id.is_empty()
    }
}

#[sourced(
    entity,
    events = "PlanEvent",
    aggregate_type = "commerce.plan",
    domain_state = PlanState,
)]
impl Plan {
    /// Define a sellable plan for one tenant.
    pub fn define(
        &mut self,
        plan_id: impl Into<String>,
        tenant_id: impl Into<String>,
        name: impl Into<String>,
        price_id: impl Into<String>,
        entitlement_keys: Vec<String>,
    ) -> CommerceResult<()> {
        if self.is_created() {
            return Err(CommerceError::rejected("plan already exists"));
        }
        let plan_id = require_nonempty(&plan_id.into(), "plan_id")?;
        let tenant_id = require_nonempty(&tenant_id.into(), "tenant_id")?;
        let name = require_nonempty(&name.into(), "name")?;
        let price_id = require_nonempty(&price_id.into(), "price_id")?;
        if entitlement_keys.is_empty() {
            return Err(CommerceError::rejected(
                "plan must grant at least one entitlement",
            ));
        }
        let mut keys = Vec::new();
        for key in entitlement_keys {
            keys.push(require_nonempty(&key, "entitlement_key")?);
        }
        self.record_defined(plan_id, tenant_id, name, price_id, keys)?;
        Ok(())
    }

    #[event("commerce.plan.defined", version = 1, domain)]
    fn record_defined(
        &mut self,
        plan_id: String,
        tenant_id: String,
        name: String,
        price_id: String,
        entitlement_keys: Vec<String>,
    ) {
        self.entity.set_id(&plan_id);
        self.plan_id = plan_id;
        self.tenant_id = tenant_id;
        self.name = name;
        self.price_id = price_id;
        self.entitlement_keys = entitlement_keys;
        self.active = true;
    }

    /// Retire a plan so it cannot be selected for new subscriptions.
    pub fn retire(&mut self) -> CommerceResult<()> {
        if !self.is_created() {
            return Err(CommerceError::rejected("plan not found"));
        }
        if !self.active {
            return Ok(());
        }
        self.record_retired()?;
        Ok(())
    }

    #[event("commerce.plan.retired", version = 1, domain)]
    fn record_retired(&mut self) {
        self.active = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn define_and_retire_plan() {
        let mut plan = Plan::default();
        plan.define("pro", "org-1", "Pro", "price_pro", vec!["pro".into()])
            .unwrap();
        assert!(plan.active);
        plan.retire().unwrap();
        plan.retire().unwrap();
        assert!(!plan.active);
    }
}
