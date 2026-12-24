//! Outbound webhook endpoints.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use crate::error::{require_nonempty, ToolkitError, ToolkitResult};
use distributed_identity::crypto::hmac_sha256_hex;

/// Public webhook endpoint state (secret reference only).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct WebhookEndpointState {
    pub endpoint_id: String,
    pub owner_id: String,
    pub url: String,
    pub events: Vec<String>,
    pub secret_ref: String,
    pub enabled: bool,
}

/// Registered outbound webhook.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "endpoint_id")]
pub struct WebhookEndpoint {
    #[serde(skip, default)]
    pub entity: Entity,
    pub endpoint_id: String,
    pub owner_id: String,
    pub url: String,
    pub events: Vec<String>,
    pub secret_ref: String,
    pub enabled: bool,
}

impl From<&WebhookEndpoint> for WebhookEndpointState {
    fn from(endpoint: &WebhookEndpoint) -> Self {
        Self {
            endpoint_id: endpoint.endpoint_id.clone(),
            owner_id: endpoint.owner_id.clone(),
            url: endpoint.url.clone(),
            events: endpoint.events.clone(),
            secret_ref: endpoint.secret_ref.clone(),
            enabled: endpoint.enabled,
        }
    }
}

impl WebhookEndpoint {
    pub fn is_created(&self) -> bool {
        !self.endpoint_id.is_empty()
    }

    pub fn subscribes_to(&self, event_name: &str) -> bool {
        self.enabled
            && self
                .events
                .iter()
                .any(|name| name == event_name || name == "*")
    }

    /// HMAC-SHA256 hex signature of `payload` with the resolved secret.
    pub fn sign(secret: &[u8], payload: &[u8]) -> ToolkitResult<String> {
        hmac_sha256_hex(secret, payload).map_err(|error| ToolkitError::rejected(error.to_string()))
    }
}

#[sourced(
    entity,
    events = "WebhookEndpointEvent",
    aggregate_type = "toolkit.webhook_endpoint",
    domain_state = WebhookEndpointState,
)]
impl WebhookEndpoint {
    pub fn register(
        &mut self,
        endpoint_id: impl Into<String>,
        owner_id: impl Into<String>,
        url: impl Into<String>,
        events: Vec<String>,
        secret_ref: impl Into<String>,
    ) -> ToolkitResult<()> {
        if self.is_created() {
            return Err(ToolkitError::rejected("webhook endpoint already exists"));
        }
        let endpoint_id = require_nonempty(&endpoint_id.into(), "endpoint_id")?;
        let owner_id = require_nonempty(&owner_id.into(), "owner_id")?;
        let url = require_nonempty(&url.into(), "url")?;
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return Err(ToolkitError::rejected("url must be http(s)"));
        }
        if events.is_empty() {
            return Err(ToolkitError::rejected("subscribe to at least one event"));
        }
        let secret_ref = require_nonempty(&secret_ref.into(), "secret_ref")?;
        self.record_registered(endpoint_id, owner_id, url, events, secret_ref)?;
        Ok(())
    }

    #[event("toolkit.webhook_endpoint.registered", version = 1, domain)]
    fn record_registered(
        &mut self,
        endpoint_id: String,
        owner_id: String,
        url: String,
        events: Vec<String>,
        secret_ref: String,
    ) {
        self.entity.set_id(&endpoint_id);
        self.endpoint_id = endpoint_id;
        self.owner_id = owner_id;
        self.url = url;
        self.events = events;
        self.secret_ref = secret_ref;
        self.enabled = true;
    }

    pub fn set_enabled(&mut self, actor: &str, enabled: bool) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("webhook endpoint not found"));
        }
        if actor != self.owner_id {
            return Err(ToolkitError::rejected("not the webhook owner"));
        }
        if self.enabled == enabled {
            return Ok(());
        }
        self.record_enabled(enabled)?;
        Ok(())
    }

    #[event("toolkit.webhook_endpoint.enabled_set", version = 1, domain)]
    fn record_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_subscribe_disable_and_sign() {
        let mut endpoint = WebhookEndpoint::default();
        endpoint
            .register(
                "wh-1",
                "org-1",
                "https://hooks.example/app",
                vec!["toolkit.user_account.provisioned".into()],
                "secret/webhooks/wh-1",
            )
            .unwrap();
        assert!(endpoint.subscribes_to("toolkit.user_account.provisioned"));
        endpoint.set_enabled("org-1", false).unwrap();
        assert!(!endpoint.subscribes_to("toolkit.user_account.provisioned"));
        assert!(endpoint.set_enabled("other", true).is_err());
        let sig = WebhookEndpoint::sign(b"secret", b"{\"ok\":true}").unwrap();
        assert_eq!(sig.len(), 64);
    }
}
