//! Discovery lookup of registered assets. Pack publication does not use this
//! as its authority: a derived read model can lag the asset stream.

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;

use crate::asset::AssetState;
use crate::error::AssetError;

/// Query surface for asset discovery (GraphQL, CLIs, local demos).
///
/// [`crate::Publish`] loads members from [`crate::AssetAuthority`] instead.
#[async_trait]
pub trait AssetLookup: Send + Sync {
    /// Load the current discovery snapshot of `asset_id`, if present.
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

/// Discovery adapter over the framework `assets` read model.
#[cfg(feature = "graphql")]
pub struct ReadModelAssetCatalog<S> {
    store: S,
}

#[cfg(feature = "graphql")]
impl<S> ReadModelAssetCatalog<S> {
    /// Wrap a read-model store.
    pub fn new(store: S) -> Self {
        Self { store }
    }
}

#[cfg(feature = "graphql")]
#[async_trait]
impl<S> AssetLookup for ReadModelAssetCatalog<S>
where
    S: distributed::read_model::ReadModelWorkspaceExt + Send + Sync,
{
    async fn get_asset(&self, asset_id: &str) -> Result<Option<AssetState>, AssetError> {
        use distributed::table::{RowKey, RowValue};

        let row = self
            .store
            .workspace()
            .load::<crate::read_models::Assets>(RowKey::new([(
                "asset_id",
                RowValue::String(asset_id.to_string()),
            )]))
            .one()
            .await
            .map_err(|error| AssetError::unavailable(error.to_string()))?;
        Ok(row.map(|loaded| AssetState {
            asset_id: loaded.data.asset_id,
            sha256: loaded.data.sha256,
            mime_type: loaded.data.mime_type,
            byte_size: loaded.data.byte_size.max(0) as u64,
            storage_key: loaded.data.storage_key,
            storage_url: loaded.data.storage_url,
            tags: loaded.data.tags,
            previous_tags: Vec::new(),
            tags_csv: loaded.data.tags_csv,
            license: loaded.data.license,
            uploader: loaded.data.uploader,
            verification_status: loaded.data.verification_status,
            failure_reason: loaded.data.failure_reason,
        }))
    }
}
