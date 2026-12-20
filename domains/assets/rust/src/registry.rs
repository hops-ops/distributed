//! Upload helpers: presign, verify object bytes, then commit.

use std::sync::Arc;
use std::time::Duration;

use crate::asset::{Asset, AssetState, STATUS_VERIFIED};
use crate::error::AssetError;
use crate::ids::{parse_sha256, storage_key_for};
use crate::rbac::can_mutate_asset;
use crate::storage::{PresignUpload, PresignedUrl, StoragePresigner, DEFAULT_PRESIGN_TTL};
use distributed::microsvc::Session;

/// Coordinates aggregate decisions with object storage.
pub struct AssetRegistry<S> {
    storage: Arc<S>,
}

impl<S: StoragePresigner> AssetRegistry<S> {
    /// Wrap a storage adapter.
    pub fn new(storage: S) -> Self {
        Self {
            storage: Arc::new(storage),
        }
    }

    /// Storage adapter.
    pub fn storage(&self) -> &S {
        &self.storage
    }

    /// Presign a PUT for a registered asset. The session must be a publisher or admin.
    pub async fn presign_upload(
        &self,
        session: &Session,
        asset: &Asset,
        expires: Duration,
    ) -> Result<PresignedUrl, AssetError> {
        let actor = session
            .user_id()
            .filter(|id| !id.is_empty())
            .ok_or_else(|| AssetError::forbidden("presign requires a principal"))?;
        if !can_mutate_asset(session, actor, asset.uploader()) {
            return Err(AssetError::forbidden(
                "presign requires the uploader or asset-admin",
            ));
        }
        if asset.sha256().is_empty() {
            return Err(AssetError::invalid("asset is not registered"));
        }
        if asset.verification_status() == STATUS_VERIFIED {
            return Err(AssetError::invalid(
                "verified assets cannot be uploaded again",
            ));
        }
        let state = asset.state();
        self.storage
            .presign_upload(PresignUpload {
                key: state.storage_key,
                content_type: state.mime_type,
                sha256: state.sha256,
                byte_size: state.byte_size,
                expires,
            })
            .await
    }

    /// Verify object bytes, then mark the asset verified (or fail on mismatch).
    ///
    /// The recorded URL is [`StoragePresigner::canonical_url`] for the verified
    /// key. Callers cannot supply a different locator.
    pub async fn commit_verified(
        &self,
        session: &Session,
        asset: &mut Asset,
    ) -> Result<AssetState, AssetError> {
        let actor = session
            .user_id()
            .filter(|id| !id.is_empty())
            .ok_or_else(|| AssetError::forbidden("commit requires a principal"))?;
        if !can_mutate_asset(session, actor, asset.uploader()) {
            return Err(AssetError::forbidden(
                "commit requires the uploader or asset-admin",
            ));
        }
        let state = asset.state();
        let key = if state.storage_key.is_empty() {
            storage_key_for(&state.sha256)
        } else {
            state.storage_key.clone()
        };
        match self
            .storage
            .verify_sha256(&key, &state.sha256, state.byte_size)
            .await
        {
            Ok(verified) => {
                let observed = parse_sha256(&verified.sha256)?;
                let storage_url = self.storage.canonical_url(&verified.key);
                let commit = if session.has_role(crate::ASSET_ADMIN_ROLE) {
                    asset.admin_commit(
                        actor,
                        &state.asset_id,
                        &observed,
                        verified.byte_size,
                        &storage_url,
                    )
                } else {
                    asset.commit(
                        actor,
                        &state.asset_id,
                        &observed,
                        verified.byte_size,
                        &storage_url,
                    )
                };
                commit.map_err(|e| AssetError::invalid(e.to_string()))?;
                let state = asset.state();
                if state.verification_status != STATUS_VERIFIED {
                    return Err(AssetError::invalid(state.failure_reason.clone()));
                }
                Ok(state)
            }
            Err(error) if error.kind() == crate::AssetErrorKind::Invalid => {
                let _ = asset.fail(actor, &state.asset_id, error.message());
                Err(error)
            }
            Err(error) => Err(error),
        }
    }

    /// Presign a GET for a verified asset after re-hashing the stored object.
    pub async fn presign_download(
        &self,
        asset: &Asset,
        expires: Duration,
    ) -> Result<PresignedUrl, AssetError> {
        if asset.verification_status() != STATUS_VERIFIED {
            return Err(AssetError::invalid("asset is not verified"));
        }
        let state = asset.state();
        // A still-valid upload URL can replace bytes after commit. Re-hash
        // before issuing a download so a verified asset cannot serve a
        // different object under the same key.
        self.storage
            .verify_sha256(&state.storage_key, &state.sha256, state.byte_size)
            .await?;
        self.storage
            .presign_download(&state.storage_key, expires)
            .await
    }
}

impl<S: StoragePresigner> AssetRegistry<S> {
    /// Default-TTL upload presign.
    pub async fn presign_upload_default(
        &self,
        session: &Session,
        asset: &Asset,
    ) -> Result<PresignedUrl, AssetError> {
        self.presign_upload(session, asset, DEFAULT_PRESIGN_TTL)
            .await
    }
}
