//! Content-addressed [`Asset`] aggregate.
#![allow(missing_docs)]

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity};
use serde::{Deserialize, Serialize};

use crate::ids::{normalize_tags, parse_asset_id, parse_sha256, storage_key_for};
use crate::rbac::can_mutate_asset;

/// Aggregate type (cell `asset:{sha256}`).
pub const ASSET: &str = "asset";
/// Register command.
pub const REGISTER: &str = "asset.register";
/// Commit / verify command.
pub const COMMIT: &str = "asset.commit";
/// Admin commit / verify command.
pub const ADMIN_COMMIT: &str = "asset.admin_commit";
/// Record a verification failure.
pub const FAIL: &str = "asset.fail";
/// Replace metadata tags.
pub const RETAG: &str = "asset.retag";

/// Verification status stored on the aggregate and the read model.
pub const STATUS_PENDING: &str = "pending";
/// Bytes matched the registered SHA-256.
pub const STATUS_VERIFIED: &str = "verified";
/// Commit found a hash or size mismatch.
pub const STATUS_FAILED: &str = "failed";

/// Domain error of [`Asset`] commands (`Display` becomes the rejection).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssetCommandError {
    /// Input failed validation.
    Invalid(String),
    /// Aggregate already registered with different metadata.
    Conflict(String),
    /// Principal is not the uploader and not an admin.
    Forbidden,
    /// Commit observed a different digest.
    HashMismatch {
        /// Registered digest.
        expected: String,
        /// Digest computed from storage.
        observed: String,
    },
    /// Sourced transition failed.
    Sourced(String),
}

impl std::fmt::Display for AssetCommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(message) | Self::Conflict(message) | Self::Sourced(message) => {
                f.write_str(message)
            }
            Self::Forbidden => f.write_str("not allowed to mutate this asset"),
            Self::HashMismatch { expected, observed } => {
                write!(
                    f,
                    "sha256 mismatch: expected {expected}, observed {observed}"
                )
            }
        }
    }
}

fn sourced_error(error: impl std::fmt::Display) -> AssetCommandError {
    AssetCommandError::Sourced(error.to_string())
}

/// Immutable binary asset metadata. Bytes live in object storage.
#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct Asset {
    entity: Entity,
    sha256: String,
    mime_type: String,
    byte_size: u64,
    storage_key: String,
    storage_url: String,
    tags: Vec<String>,
    /// Tags removed by the latest retag, used to drop lookup rows.
    #[serde(default)]
    previous_tags: Vec<String>,
    license: String,
    uploader: String,
    verification_status: String,
    failure_reason: String,
}

/// Public state carried by every `asset.*` domain event.
#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    DomainState,
    distributed::command::CommandOutput,
)]
#[domain_state(version = 1)]
pub struct AssetState {
    /// Content-addressed id (lowercase hex SHA-256).
    pub asset_id: String,
    /// Lowercase hex SHA-256.
    pub sha256: String,
    /// MIME type.
    pub mime_type: String,
    /// Size in bytes.
    pub byte_size: u64,
    /// Object storage key.
    pub storage_key: String,
    /// Canonical object-store URL recorded at commit (empty while pending).
    pub storage_url: String,
    /// Metadata tags.
    pub tags: Vec<String>,
    /// Tags removed by the latest retag. Empty on every other event.
    #[serde(default)]
    pub previous_tags: Vec<String>,
    /// Comma-wrapped tags for read-model `_icontains` queries.
    pub tags_csv: String,
    /// License identifier or URL.
    pub license: String,
    /// Uploader principal.
    pub uploader: String,
    /// `pending`, `verified` or `failed`.
    pub verification_status: String,
    /// Failure reason when `verification_status` is `failed`.
    pub failure_reason: String,
}

impl From<&Asset> for AssetState {
    fn from(asset: &Asset) -> Self {
        Self {
            asset_id: asset.entity.id().to_string(),
            sha256: asset.sha256.clone(),
            mime_type: asset.mime_type.clone(),
            byte_size: asset.byte_size,
            storage_key: asset.storage_key.clone(),
            storage_url: asset.storage_url.clone(),
            tags: asset.tags.clone(),
            previous_tags: asset.previous_tags.clone(),
            tags_csv: tags_csv(&asset.tags),
            license: asset.license.clone(),
            uploader: asset.uploader.clone(),
            verification_status: asset.verification_status.clone(),
            failure_reason: asset.failure_reason.clone(),
        }
    }
}

impl AssetState {
    /// Payload helper for generated commands.
    pub fn from_asset(asset: &Asset) -> Self {
        Self::from(asset)
    }

    /// Immutable attestation that this asset stream recorded verification.
    pub fn verified_attestation(
        &self,
    ) -> Result<crate::pack::VerifiedAssetAttestation, crate::error::AssetError> {
        if self.verification_status != STATUS_VERIFIED {
            return Err(crate::error::AssetError::invalid(format!(
                "asset {} is not verified",
                self.asset_id
            )));
        }
        Ok(crate::pack::VerifiedAssetAttestation {
            asset_id: self.asset_id.clone(),
            sha256: self.sha256.clone(),
        })
    }
}

/// `,tag,tag,` form used by the assets read model.
pub fn tags_csv(tags: &[String]) -> String {
    if tags.is_empty() {
        String::new()
    } else {
        format!(",{},", tags.join(","))
    }
}

/// `asset.register` input. The uploader is the session principal.
#[derive(Debug, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct RegisterAsset {
    /// Must equal `sha256`.
    pub asset_id: String,
    /// Expected content hash.
    pub sha256: String,
    /// MIME type.
    pub mime_type: String,
    /// Size in bytes.
    pub byte_size: u64,
    /// Metadata tags.
    pub tags: Vec<String>,
    /// License string.
    pub license: String,
}

/// `asset.commit` input. The handler hashes object storage and records the
/// store's canonical URL; callers do not supply a digest or URL.
#[derive(Debug, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct CommitAsset {
    /// Asset id.
    pub asset_id: String,
}

/// `asset.fail` input.
#[derive(Debug, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct FailAsset {
    /// Asset id.
    pub asset_id: String,
    /// Why verification failed.
    pub reason: String,
}

/// `asset.retag` input.
#[derive(Debug, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct RetagAsset {
    /// Asset id.
    pub asset_id: String,
    /// Replacement tags.
    pub tags: Vec<String>,
}

impl Asset {
    /// Current public state.
    pub fn state(&self) -> AssetState {
        AssetState::from(self)
    }

    /// Verification status.
    pub fn verification_status(&self) -> &str {
        &self.verification_status
    }

    /// Uploader principal.
    pub fn uploader(&self) -> &str {
        &self.uploader
    }

    /// Content hash.
    pub fn sha256(&self) -> &str {
        &self.sha256
    }

    /// Set the causation id used when recording the next events.
    pub fn set_causation_id(&mut self, id: impl Into<String>) {
        self.entity.set_causation_id(id);
    }

    /// Domain events recorded since the last commit.
    pub fn pending_domain_events(&self) -> &[distributed::domain_event::DomainEventOccurrence] {
        self.entity.pending_domain_events()
    }
}

#[sourced(
    entity,
    aggregate_type = "asset",
    events = "AssetEvent",
    domain_state = AssetState
)]
#[allow(clippy::too_many_arguments)]
impl Asset {
    /// Register a pending asset. Replaying the same metadata is a no-op.
    #[command(
        "asset.register",
        shard = asset_id,
        load = or_create,
        input = RegisterAsset,
        outcome = Succeeded<AssetState>,
        payload = AssetState::from_asset,
        roles = ["asset-publisher", "asset-admin"],
        field = "assets_register"
    )]
    pub fn register(
        &mut self,
        #[principal] uploader: &str,
        asset_id: &str,
        sha256: &str,
        mime_type: &str,
        byte_size: u64,
        tags: Vec<String>,
        license: &str,
    ) -> Result<(), AssetCommandError> {
        let asset_id =
            parse_asset_id(asset_id).map_err(|e| AssetCommandError::Invalid(e.message().into()))?;
        let sha256 =
            parse_sha256(sha256).map_err(|e| AssetCommandError::Invalid(e.message().into()))?;
        if asset_id != sha256 {
            return Err(AssetCommandError::Invalid(
                "asset_id must equal sha256".into(),
            ));
        }
        if mime_type.trim().is_empty() || mime_type.len() > 255 {
            return Err(AssetCommandError::Invalid(
                "mime_type must be 1..=255 bytes".into(),
            ));
        }
        if byte_size == 0 || byte_size > i64::MAX as u64 {
            return Err(AssetCommandError::Invalid(
                "byte_size must be between 1 and i64::MAX".into(),
            ));
        }
        let mime_type = mime_type.trim();
        if license.len() > 512 {
            return Err(AssetCommandError::Invalid(
                "license must be at most 512 bytes".into(),
            ));
        }
        let tags =
            normalize_tags(&tags).map_err(|e| AssetCommandError::Invalid(e.message().into()))?;
        if !self.entity.id().is_empty() {
            let same = self.sha256 == sha256
                && self.mime_type == mime_type
                && self.byte_size == byte_size
                && self.tags == tags
                && self.license == license
                && self.uploader == uploader;
            if same {
                return Ok(());
            }
            return Err(AssetCommandError::Conflict(
                "asset already registered with different metadata".into(),
            ));
        }
        self.registered(
            asset_id,
            sha256.clone(),
            mime_type.to_string(),
            byte_size,
            storage_key_for(&sha256),
            String::new(),
            tags,
            license.to_string(),
            uploader.to_string(),
        )
        .map_err(sourced_error)
    }

    /// Mark the asset verified when the observed digest matches.
    ///
    /// Public `asset.commit` / `asset.admin_commit` mounts verify object
    /// storage first and then call this transition with the server-derived
    /// digest and the store's canonical URL. Callers must not treat a
    /// client-supplied observation or URL as proof.
    pub fn commit(
        &mut self,
        actor: &str,
        asset_id: &str,
        observed_sha256: &str,
        observed_size: u64,
        storage_url: &str,
    ) -> Result<(), AssetCommandError> {
        let _ = asset_id;
        if self.entity.id().is_empty() {
            return Err(AssetCommandError::Invalid("asset is not registered".into()));
        }
        if actor != self.uploader {
            return Err(AssetCommandError::Forbidden);
        }
        let observed = parse_sha256(observed_sha256)
            .map_err(|e| AssetCommandError::Invalid(e.message().into()))?;
        if self.verification_status == STATUS_VERIFIED
            && observed == self.sha256
            && observed_size == self.byte_size
        {
            return Ok(());
        }
        if observed != self.sha256 || observed_size != self.byte_size {
            let reason = format!(
                "sha256 mismatch: expected {} ({} bytes), observed {observed} ({observed_size} bytes)",
                self.sha256, self.byte_size
            );
            // Persist the failed verification so the catalog can show it.
            // The command still succeeds: the outcome is a recorded status,
            // not a rejected write.
            self.failed(reason).map_err(sourced_error)?;
            return Ok(());
        }
        if storage_url.is_empty() {
            return Err(AssetCommandError::Invalid(
                "verified storage URL must be derived from the object store".into(),
            ));
        }
        self.verified(storage_url.to_string())
            .map_err(sourced_error)
    }

    /// Admin commit of any uploader's asset. Hash verification is unchanged.
    pub fn admin_commit(
        &mut self,
        actor: &str,
        asset_id: &str,
        observed_sha256: &str,
        observed_size: u64,
        storage_url: &str,
    ) -> Result<(), AssetCommandError> {
        let owner = self.uploader.clone();
        let _ = actor;
        self.commit(
            &owner,
            asset_id,
            observed_sha256,
            observed_size,
            storage_url,
        )
    }

    /// Record a verification failure. Admin-only at the command role list.
    #[command(
        "asset.fail",
        shard = asset_id,
        load = required,
        input = FailAsset,
        outcome = Succeeded<AssetState>,
        payload = AssetState::from_asset,
        roles = ["asset-admin"],
        field = "assets_fail"
    )]
    pub fn fail(
        &mut self,
        #[principal] actor: &str,
        asset_id: &str,
        reason: &str,
    ) -> Result<(), AssetCommandError> {
        let _ = (actor, asset_id);
        if reason.trim().is_empty() {
            return Err(AssetCommandError::Invalid(
                "reason must not be empty".into(),
            ));
        }
        if self.verification_status == STATUS_VERIFIED {
            return Err(AssetCommandError::Conflict(
                "verified assets are immutable; later invalidation is a separate concern".into(),
            ));
        }
        if self.verification_status == STATUS_FAILED && self.failure_reason == reason {
            return Ok(());
        }
        self.failed(reason.trim().to_string())
            .map_err(sourced_error)
    }

    /// Replace tags. The uploader or an admin may retag.
    #[command(
        "asset.retag",
        shard = asset_id,
        load = required,
        input = RetagAsset,
        outcome = Succeeded<AssetState>,
        payload = AssetState::from_asset,
        roles = ["asset-publisher", "asset-admin"],
        field = "assets_retag"
    )]
    pub fn retag(
        &mut self,
        #[principal] actor: &str,
        asset_id: &str,
        tags: Vec<String>,
    ) -> Result<(), AssetCommandError> {
        let _ = asset_id;
        if actor != self.uploader {
            return Err(AssetCommandError::Forbidden);
        }
        self.apply_tags(tags)
    }

    /// Admin retag of any asset.
    #[command(
        "asset.admin_retag",
        shard = asset_id,
        load = required,
        input = RetagAsset,
        outcome = Succeeded<AssetState>,
        payload = AssetState::from_asset,
        roles = ["asset-admin"],
        field = "assets_admin_retag"
    )]
    pub fn admin_retag(
        &mut self,
        #[principal] actor: &str,
        asset_id: &str,
        tags: Vec<String>,
    ) -> Result<(), AssetCommandError> {
        let _ = (actor, asset_id);
        self.apply_tags(tags)
    }

    fn apply_tags(&mut self, tags: Vec<String>) -> Result<(), AssetCommandError> {
        let tags =
            normalize_tags(&tags).map_err(|e| AssetCommandError::Invalid(e.message().into()))?;
        if self.tags == tags {
            return Ok(());
        }
        self.retagged(tags).map_err(sourced_error)
    }

    #[event("asset.registered", version = 1, domain)]
    fn registered(
        &mut self,
        asset_id: String,
        sha256: String,
        mime_type: String,
        byte_size: u64,
        storage_key: String,
        storage_url: String,
        tags: Vec<String>,
        license: String,
        uploader: String,
    ) {
        self.entity.set_id(asset_id);
        self.sha256 = sha256;
        self.mime_type = mime_type;
        self.byte_size = byte_size;
        self.storage_key = storage_key;
        self.storage_url = storage_url;
        self.tags = tags;
        self.previous_tags.clear();
        self.license = license;
        self.uploader = uploader;
        self.verification_status = STATUS_PENDING.into();
        self.failure_reason.clear();
    }

    #[event("asset.verified", version = 1, domain)]
    fn verified(&mut self, storage_url: String) {
        self.verification_status = STATUS_VERIFIED.into();
        self.failure_reason.clear();
        self.previous_tags.clear();
        if !storage_url.is_empty() {
            self.storage_url = storage_url;
        }
    }

    #[event("asset.failed", version = 1, domain)]
    fn failed(&mut self, reason: String) {
        self.verification_status = STATUS_FAILED.into();
        self.failure_reason = reason;
        self.previous_tags.clear();
    }

    #[event("asset.retagged", version = 1, domain)]
    fn retagged(&mut self, tags: Vec<String>) {
        self.previous_tags = self.tags.clone();
        self.tags = tags;
    }
}

/// Session-aware mutate check used by handwritten handlers.
pub fn actor_can_mutate(
    session: &distributed::microsvc::Session,
    actor: &str,
    asset: &Asset,
) -> bool {
    can_mutate_asset(session, actor, asset.uploader())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::sha256_hex;

    fn digest() -> String {
        sha256_hex(b"hello-asset")
    }

    fn register(asset: &mut Asset, uploader: &str) {
        let sha = digest();
        asset
            .register(
                uploader,
                &sha,
                &sha,
                "image/png",
                11,
                vec!["hero".into(), "biome".into()],
                "CC-BY-4.0",
            )
            .unwrap();
    }

    #[test]
    fn register_commit_and_idempotent_replay() {
        let mut asset = Asset::default();
        register(&mut asset, "alice");
        assert_eq!(asset.verification_status(), STATUS_PENDING);
        register(&mut asset, "alice");
        assert_eq!(asset.entity.pending_domain_events().len(), 1);

        let sha = digest();
        asset
            .commit("alice", &sha, &sha, 11, "memory://assets/x")
            .unwrap();
        assert_eq!(asset.verification_status(), STATUS_VERIFIED);
        assert_eq!(asset.state().storage_url, "memory://assets/x");
        asset
            .commit("alice", &sha, &sha, 11, "memory://assets/x")
            .unwrap();
        assert_eq!(asset.verification_status(), STATUS_VERIFIED);
    }

    #[test]
    fn commit_records_failure_on_hash_mismatch() {
        let mut asset = Asset::default();
        register(&mut asset, "alice");
        let sha = digest();
        let other = sha256_hex(b"other-bytes");
        asset
            .commit("alice", &sha, &other, 11, "memory://assets/x")
            .unwrap();
        assert_eq!(asset.verification_status(), STATUS_FAILED);
    }

    #[test]
    fn conflicting_reregister_is_rejected() {
        let mut asset = Asset::default();
        register(&mut asset, "alice");
        let sha = digest();
        let err = asset
            .register(
                "alice",
                &sha,
                &sha,
                "image/jpeg",
                11,
                vec!["hero".into()],
                "CC-BY-4.0",
            )
            .unwrap_err();
        assert!(matches!(err, AssetCommandError::Conflict(_)));
    }

    #[test]
    fn publisher_cannot_commit_someone_elses_asset() {
        let mut asset = Asset::default();
        register(&mut asset, "alice");
        let sha = digest();
        let err = asset
            .commit("bob", &sha, &sha, 11, "memory://assets/x")
            .unwrap_err();
        assert_eq!(err, AssetCommandError::Forbidden);
    }
}
