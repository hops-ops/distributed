//! Lookup of registered assets for pack publication.

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;

use crate::asset::AssetState;
use crate::error::AssetError;

/// Read model used by `asset_pack.publish` to require verified members.
#[async_trait]
pub trait AssetLookup: Send + Sync {
    /// Load the current state of `asset_id`, if it has been registered.
    async fn get_asset(&self, asset_id: &str) -> Result<Option<AssetState>, AssetError>;
}

#[async_trait]
impl<T: AssetLookup + ?Sized> AssetLookup for std::sync::Arc<T> {
    async fn get_asset(&self, asset_id: &str) -> Result<Option<AssetState>, AssetError> {
        (**self).get_asset(asset_id).await
    }
}

/// In-process catalog for tests and local demos.
#[derive(Debug, Default)]
pub struct InMemoryAssetCatalog {
    assets: Mutex<HashMap<String, AssetState>>,
}

impl InMemoryAssetCatalog {
    /// Empty catalog.
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert or replace an asset snapshot.
    pub fn insert(&self, state: AssetState) {
        self.assets
            .lock()
            .expect("in-memory asset catalog")
            .insert(state.asset_id.clone(), state);
    }
}

#[async_trait]
impl AssetLookup for InMemoryAssetCatalog {
    async fn get_asset(&self, asset_id: &str) -> Result<Option<AssetState>, AssetError> {
        Ok(self
            .assets
            .lock()
            .expect("in-memory asset catalog")
            .get(asset_id)
            .cloned())
    }
}
