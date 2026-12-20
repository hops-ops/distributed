//! Authoritative asset-stream loads used to attest pack members.

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use distributed::microsvc::ServiceStores;
use distributed::AggregateRepository;

use crate::asset::{Asset, AssetState};
use crate::error::AssetError;
use crate::pack::VerifiedAssetAttestation;

/// Load the current asset aggregate from its event stream.
///
/// Pack publication attests members through this trait. A discovery catalog
/// is not a substitute: projections can lag `asset.fail` or `asset.commit`.
#[async_trait]
pub trait AssetAuthority: Send + Sync {
    /// Load the authoritative state of `asset_id`, if the stream exists.
    async fn load_asset(&self, asset_id: &str) -> Result<Option<AssetState>, AssetError>;

    /// Attest that `asset_id` is verified on the asset stream.
    async fn attest_verified(
        &self,
        asset_id: &str,
    ) -> Result<VerifiedAssetAttestation, AssetError> {
        match self.load_asset(asset_id).await? {
            None => Err(AssetError::not_found(format!(
                "pack member {asset_id} is not registered"
            ))),
            Some(state) => state.verified_attestation(),
        }
    }
}

#[async_trait]
impl<T: AssetAuthority + ?Sized> AssetAuthority for std::sync::Arc<T> {
    async fn load_asset(&self, asset_id: &str) -> Result<Option<AssetState>, AssetError> {
        (**self).load_asset(asset_id).await
    }
}

/// In-process authority for tests and local demos.
#[derive(Debug, Default)]
pub struct InMemoryAssetAuthority {
    assets: Mutex<HashMap<String, AssetState>>,
}

impl InMemoryAssetAuthority {
    /// Empty authority.
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert or replace an authoritative asset snapshot.
    pub fn insert(&self, state: AssetState) {
        self.assets
            .lock()
            .expect("in-memory asset authority")
            .insert(state.asset_id.clone(), state);
    }
}

#[async_trait]
impl AssetAuthority for InMemoryAssetAuthority {
    async fn load_asset(&self, asset_id: &str) -> Result<Option<AssetState>, AssetError> {
        Ok(self
            .assets
            .lock()
            .expect("in-memory asset authority")
            .get(asset_id)
            .cloned())
    }
}

/// Production adapter that hydrates [`Asset`] from the service event store.
#[derive(Clone)]
pub struct StoreAssetAuthority<St> {
    stores: St,
}

impl<St> StoreAssetAuthority<St> {
    /// Read asset streams from `stores`.
    pub fn new(stores: St) -> Self {
        Self { stores }
    }
}

#[async_trait]
impl<St> AssetAuthority for StoreAssetAuthority<St>
where
    St: ServiceStores,
    St::Events: Clone,
{
    async fn load_asset(&self, asset_id: &str) -> Result<Option<AssetState>, AssetError> {
        let repo = AggregateRepository::<St::Events, Asset>::new(self.stores.events().clone());
        match repo.get(asset_id).await {
            Ok(Some(asset)) => Ok(Some(asset.state())),
            Ok(None) => Ok(None),
            Err(error) => Err(AssetError::unavailable(error.to_string())),
        }
    }
}
