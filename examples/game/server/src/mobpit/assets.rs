//! Mob Pit content packs published through the asset registry.
//!
//! Each built-in pack (`mobpit_rooms::content_packs`) is a canonical JSON
//! manifest. The services register that manifest, verify the stored bytes,
//! and publish one `mobpit-content` pack version. Rollout consumes the
//! published version: a known game version is not enough until its asset
//! pack is frozen against verified members.
//!
//! Lookup rows are reconciled after the asset or pack snapshot row is
//! written. If a lookup arrives first, the registry records a pending row
//! and returns unavailable; this catalog projects the snapshot, then drains
//! that pending work.

use std::path::Path;
use std::sync::Arc;

use distributed::microsvc::{
    ServiceStores, Session, SqlStores, SqliteStores, ROLE_KEY, USER_ID_KEY,
};
use distributed::read_model::ReadModelWorkspaceExt;
use distributed::table::{RowKey, RowValue};
use distributed::AggregateRepository;
use distributed_assets::{
    apply_lookup_occurrence, read_model_catalog, sha256_hex, storage_key_for, Asset,
    AssetAuthority, AssetLookup, AssetPack, AssetPackVersions, AssetRegistry, AssetState,
    AssetTags, Assets, InMemoryObjectStore, PackMember, ReadModelAssetCatalog, StoreAssetAuthority,
    ASSET_PUBLISHER_ROLE,
};
use mobpit_rooms::ContentPack;
use serde_json::json;

/// Pack id of every published Mob Pit content version.
pub const CONTENT_PACK_ID: &str = "mobpit-content";
/// Registry version of the built-in pack, whose game version is empty.
pub const CLASSIC_PACK_VERSION: &str = "classic";
/// Tag on every content-manifest asset.
pub const CONTENT_TAG: &str = "mobpit-content";

const PUBLISHER: &str = "mobpit";

/// Registry version for a game content version (`""` → [`CLASSIC_PACK_VERSION`]).
pub fn pack_version(game_version: &str) -> &str {
    if game_version.is_empty() {
        CLASSIC_PACK_VERSION
    } else {
        game_version
    }
}

/// Canonical manifest bytes for one content pack.
pub fn manifest_bytes(pack: &ContentPack) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "version": pack.version,
        "name": pack.name,
        "mobPace": pack.mob_pace,
        "mobHpPct": pack.mob_hp_pct,
        "tint": pack.tint,
        "notes": pack.notes,
    }))
    .expect("content manifest json")
}

/// SQLite-backed asset registry for Mob Pit content packs.
#[derive(Clone)]
pub struct ContentCatalog {
    stores: SqliteStores,
    registry: Arc<AssetRegistry<InMemoryObjectStore>>,
}

impl ContentCatalog {
    /// Open the catalog database and its read-model tables.
    pub async fn open(path: &Path) -> Result<Self, String> {
        let url = format!("sqlite:{}?mode=rwc", path.display());
        let stores = SqliteStores::connect(&url)
            .await
            .map_err(|e| format!("content catalog {url}: {e}"))?;
        stores
            .bootstrap_read_models(&read_model_catalog())
            .await
            .map_err(|e| format!("content catalog tables: {e}"))?;
        Ok(Self {
            stores,
            registry: Arc::new(AssetRegistry::new(InMemoryObjectStore::new())),
        })
    }

    /// Register, verify and publish every built-in content pack.
    pub async fn publish_builtin_packs(&self) -> Result<(), String> {
        for pack in mobpit_rooms::content_packs() {
            self.publish_content_pack(&pack).await?;
        }
        Ok(())
    }

    /// Publish one content pack version from its canonical manifest.
    pub async fn publish_content_pack(&self, pack: &ContentPack) -> Result<String, String> {
        let bytes = manifest_bytes(pack);
        let sha = sha256_hex(&bytes);
        self.register_verified(&sha, &bytes).await?;
        self.publish_pack(pack_version(&pack.version), &sha).await?;
        Ok(sha)
    }

    /// True when `mobpit-content` has a published version for this game version.
    pub async fn published(&self, game_version: &str) -> Result<bool, String> {
        let version = pack_version(game_version);
        let row = self
            .stores
            .read_models
            .workspace()
            .load::<AssetPackVersions>(RowKey::new([
                ("pack_id", RowValue::String(CONTENT_PACK_ID.into())),
                ("version", RowValue::String(version.into())),
            ]))
            .one()
            .await
            .map_err(|e| e.to_string())?;
        Ok(row.is_some())
    }

    /// Published pack version and manifest digest for a game content version.
    ///
    /// A runtime consumes this pair. It does not build or verify manifests.
    pub async fn published_manifest(
        &self,
        game_version: &str,
    ) -> Result<Option<(String, String)>, String> {
        let version = pack_version(game_version);
        let row = self
            .stores
            .read_models
            .workspace()
            .load::<AssetPackVersions>(RowKey::new([
                ("pack_id", RowValue::String(CONTENT_PACK_ID.into())),
                ("version", RowValue::String(version.into())),
            ]))
            .one()
            .await
            .map_err(|e| e.to_string())?;
        Ok(row.map(|loaded| (loaded.data.version, loaded.data.manifest_sha256)))
    }

    /// Try to publish `version` from `bytes`. A digest mismatch leaves every
    /// previously published version in place.
    pub async fn publish_candidate(&self, version: &str, bytes: &[u8]) -> Result<String, String> {
        let sha = sha256_hex(bytes);
        self.register_verified(&sha, bytes).await?;
        self.publish_pack(pack_version(version), &sha).await?;
        Ok(sha)
    }

    /// Register `bytes` under their digest, then replace the stored object
    /// with `corrupt` before verification. The asset stays unpublished.
    pub async fn reject_corrupt_candidate(
        &self,
        bytes: &[u8],
        corrupt: &[u8],
    ) -> Result<(), String> {
        let sha = sha256_hex(bytes);
        let mut asset = Asset::default();
        asset.set_causation_id(format!("mobpit-corrupt-{sha}"));
        asset
            .register(
                PUBLISHER,
                &sha,
                &sha,
                "application/json",
                bytes.len() as u64,
                vec![CONTENT_TAG.into()],
                "LicenseRef-MobPit",
            )
            .map_err(|e| e.to_string())?;
        self.registry
            .storage()
            .put(storage_key_for(&sha), corrupt.to_vec());
        let err = self
            .registry
            .commit_verified(&publisher_session(), &mut asset)
            .await
            .expect_err("corrupt bytes must not verify");
        if !err.message().contains("sha256 mismatch") {
            return Err(err.to_string());
        }
        Ok(())
    }

    /// Asset ids currently indexed under [`CONTENT_TAG`].
    pub async fn content_asset_ids(&self) -> Result<Vec<String>, String> {
        let mut ids = Vec::new();
        for pack in mobpit_rooms::content_packs() {
            let sha = sha256_hex(&manifest_bytes(&pack));
            let tagged = self
                .stores
                .read_models
                .workspace()
                .load::<AssetTags>(RowKey::new([
                    ("tag", RowValue::String(CONTENT_TAG.into())),
                    ("asset_id", RowValue::String(sha.clone())),
                ]))
                .one()
                .await
                .map_err(|e| e.to_string())?;
            if tagged.is_some() {
                ids.push(sha);
            }
        }
        ids.sort();
        Ok(ids)
    }

    /// Discovery lookup of one asset. Publication does not use this.
    pub async fn lookup(&self, asset_id: &str) -> Result<Option<AssetState>, String> {
        ReadModelAssetCatalog::new(self.stores.read_models.clone())
            .get_asset(asset_id)
            .await
            .map_err(|e| e.to_string())
    }

    /// Reconcile lookup rows for `asset_id` from the stored snapshot.
    ///
    /// Returns `false` when the snapshot row is not stored yet, so the
    /// caller can project first and reconcile again.
    pub async fn reconcile_asset(&self, asset_id: &str) -> Result<bool, String> {
        let stored = self
            .stores
            .read_models
            .workspace()
            .load::<Assets>(RowKey::new([(
                "asset_id",
                RowValue::String(asset_id.to_string()),
            )]))
            .one()
            .await
            .map_err(|e| e.to_string())?;
        if stored.is_none() {
            return Ok(false);
        }
        distributed_assets::reconcile_asset_tags(&self.stores.read_models, asset_id)
            .await
            .map_err(|e| e.to_string())?;
        Ok(true)
    }

    async fn register_verified(&self, sha: &str, bytes: &[u8]) -> Result<(), String> {
        let repo = AggregateRepository::<_, Asset>::new(self.stores.events().clone());
        let mut asset = repo
            .get(sha)
            .await
            .map_err(|e| e.to_string())?
            .unwrap_or_default();
        asset.set_causation_id(format!("mobpit-asset-{sha}"));
        if asset.sha256().is_empty() {
            asset
                .register(
                    PUBLISHER,
                    sha,
                    sha,
                    "application/json",
                    bytes.len() as u64,
                    vec![CONTENT_TAG.into(), "content-manifest".into()],
                    "LicenseRef-MobPit",
                )
                .map_err(|e| e.to_string())?;
        }
        self.registry
            .storage()
            .put(storage_key_for(sha), bytes.to_vec());
        if asset.verification_status() != distributed_assets::STATUS_VERIFIED {
            self.registry
                .commit_verified(&publisher_session(), &mut asset)
                .await
                .map_err(|e| e.to_string())?;
        }
        let events = asset.pending_domain_events().to_vec();
        if !events.is_empty() {
            repo.publish_events()
                .commit(&mut asset)
                .await
                .map_err(|e| e.to_string())?;
        }
        self.project_asset(&asset.state()).await?;
        for occurrence in &events {
            apply_lookup_occurrence(&self.stores.read_models, occurrence)
                .await
                .map_err(|e| e.to_string())?;
        }
        distributed_assets::drain_pending_lookups(&self.stores.read_models)
            .await
            .map_err(|e| e.to_string())?;
        if !self.reconcile_asset(sha).await? {
            return Err(format!("content asset {sha} snapshot was not stored"));
        }
        Ok(())
    }

    async fn publish_pack(&self, version: &str, sha: &str) -> Result<(), String> {
        let repo = AggregateRepository::<_, AssetPack>::new(self.stores.events().clone());
        let mut pack = repo
            .get(CONTENT_PACK_ID)
            .await
            .map_err(|e| e.to_string())?
            .unwrap_or_default();
        pack.set_causation_id(format!("mobpit-pack-{version}"));
        let member = PackMember {
            asset_id: sha.to_string(),
            sha256: sha.to_string(),
        };
        let authority = StoreAssetAuthority::new(self.stores.clone());
        let attestation = authority
            .attest_verified(sha)
            .await
            .map_err(|e| e.to_string())?;
        pack.publish(
            PUBLISHER,
            CONTENT_PACK_ID,
            version,
            vec![member],
            &[attestation],
        )
        .map_err(|e| e.to_string())?;
        let events = pack.pending_domain_events().to_vec();
        if !events.is_empty() {
            repo.publish_events()
                .commit(&mut pack)
                .await
                .map_err(|e| e.to_string())?;
        }
        let published = pack
            .version(version)
            .cloned()
            .ok_or_else(|| format!("pack version {version} missing after publish"))?;
        self.project_pack(&published).await?;
        for occurrence in &events {
            apply_lookup_occurrence(&self.stores.read_models, occurrence)
                .await
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    async fn project_asset(&self, state: &AssetState) -> Result<(), String> {
        let mut workspace = self.stores.read_models.workspace();
        workspace
            .upsert(&Assets {
                asset_id: state.asset_id.clone(),
                sha256: state.sha256.clone(),
                mime_type: state.mime_type.clone(),
                byte_size: i64::try_from(state.byte_size).unwrap_or(i64::MAX),
                storage_key: state.storage_key.clone(),
                storage_url: state.storage_url.clone(),
                tags: state.tags.clone(),
                tags_csv: state.tags_csv.clone(),
                license: state.license.clone(),
                uploader: state.uploader.clone(),
                verification_status: state.verification_status.clone(),
                failure_reason: state.failure_reason.clone(),
            })
            .map_err(|e| e.to_string())?;
        workspace.commit().await.map_err(|e| e.to_string())
    }

    async fn project_pack(&self, version: &distributed_assets::PackVersion) -> Result<(), String> {
        let mut workspace = self.stores.read_models.workspace();
        workspace
            .upsert(&AssetPackVersions {
                pack_id: CONTENT_PACK_ID.into(),
                version: version.version.clone(),
                manifest_sha256: version.manifest_sha256.clone(),
                published_by: version.published_by.clone(),
                member_count: version.members.len() as i64,
                members: version.members.clone(),
            })
            .map_err(|e| e.to_string())?;
        workspace.commit().await.map_err(|e| e.to_string())?;
        distributed_assets::reconcile_pack_members(
            &self.stores.read_models,
            CONTENT_PACK_ID,
            &version.version,
        )
        .await
        .map_err(|e| e.to_string())
    }
}

fn publisher_session() -> Session {
    let mut session = Session::new();
    session.set(USER_ID_KEY, PUBLISHER);
    session.set(ROLE_KEY, ASSET_PUBLISHER_ROLE);
    session
}
