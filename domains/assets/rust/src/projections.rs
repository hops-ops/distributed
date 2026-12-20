//! Snapshot projections from asset and pack domain events into read models.
#![allow(missing_docs)]

use distributed::domain_event::DomainEventOccurrence;
use distributed::mutation::Mutation;
use distributed::projection::lower::{EventualOnly, ProjectionDescriptor};
use distributed::projection::LocalProjectionMounts;
use distributed::read_model::{ReadModelWorkspaceExt, RelationalReadModel};
use distributed::table::{ReadModelCatalog, RowKey, RowValue, TableStoreError};

use crate::error::AssetError;

use crate::asset::AssetState;
use crate::asset::{
    AssetFailedDomainEvent, AssetRegisteredDomainEvent, AssetRetaggedDomainEvent,
    AssetVerifiedDomainEvent,
};
use crate::pack::AssetPackPublishedDomainEvent;
use crate::pack::AssetPackState;
use crate::read_models::{
    AssetLookupPending, AssetPackMembers, AssetPackVersions, AssetTagSets, AssetTags, Assets,
};

/// Application name for the asset catalog.
pub const APPLICATION: &str = "distributed-assets";

/// Upsert an `assets` row from the event body (`AssetState`).
#[allow(non_snake_case)]
pub fn SaveAsset() -> Mutation<()> {
    distributed::mutation! {
        mutation SaveAsset {
            upsert_assets(object: $input.asset)
        }
    }
}

/// Upsert an `asset_pack_versions` row from the event body (`AssetPackState`).
#[allow(non_snake_case)]
pub fn SaveAssetPackVersion() -> Mutation<()> {
    distributed::mutation! {
        mutation SaveAssetPackVersion {
            upsert_asset_pack_versions(object: $input.pack)
        }
    }
}

distributed::projection! {
    pub const ASSETS: ProjectionDescriptor<EventualOnly> = {
        name: "project_assets",
        version: 1,
        model: Assets,
        source: aggregate_snapshot,
        on {
            events: [
                AssetRegisteredDomainEvent,
                AssetVerifiedDomainEvent,
                AssetFailedDomainEvent,
                AssetRetaggedDomainEvent,
            ],
            mutation: SaveAsset,
            input: { asset: body },
        },
    };
}

distributed::projection! {
    pub const ASSET_PACK_VERSIONS: ProjectionDescriptor<EventualOnly> = {
        name: "project_asset_pack_versions",
        version: 1,
        model: AssetPackVersions,
        source: aggregate_snapshot,
        on {
            events: [AssetPackPublishedDomainEvent],
            mutation: SaveAssetPackVersion,
            input: { pack: body },
        },
    };
}

/// Catalog of asset read-model tables.
pub fn read_model_catalog() -> ReadModelCatalog {
    ReadModelCatalog::new(APPLICATION)
        .table_schema(Assets::schema().clone())
        .table_schema(AssetPackVersions::schema().clone())
        .table_schema(crate::read_models::AssetTags::schema().clone())
        .table_schema(crate::read_models::AssetTagSets::schema().clone())
        .table_schema(crate::read_models::AssetPackMembers::schema().clone())
        .table_schema(crate::read_models::AssetLookupPending::schema().clone())
}

/// Tag lookup rows for one asset state.
pub fn asset_tag_rows(state: &AssetState) -> Vec<AssetTags> {
    state
        .tags
        .iter()
        .map(|tag| AssetTags {
            tag: tag.clone(),
            asset_id: state.asset_id.clone(),
        })
        .collect()
}

/// Member lookup rows for one pack version.
pub fn pack_member_rows(state: &AssetPackState) -> Vec<AssetPackMembers> {
    state
        .members
        .iter()
        .map(|member| AssetPackMembers {
            pack_id: state.pack_id.clone(),
            version: state.version.clone(),
            asset_id: member.asset_id.clone(),
            sha256: member.sha256.clone(),
        })
        .collect()
}

/// Projection mounts for a consumer service named [`APPLICATION`].
pub fn projection_mounts() -> LocalProjectionMounts {
    LocalProjectionMounts::builder(APPLICATION, "domain-events")
        .eventual(ASSETS)
        .eventual(ASSET_PACK_VERSIONS)
        .build()
        .expect("asset projection catalog")
}

/// Reconcile lookup rows for one domain-event occurrence.
///
/// Membership comes from the stored `assets` or `asset_pack_versions` row,
/// not from the event body. A late or reordered event therefore cannot
/// restore tags the fenced snapshot has already replaced.
///
/// If the source snapshot is not visible yet, this records a durable
/// pending row and returns [`AssetErrorKind::Unavailable`]. The consumer
/// must retry, or call [`drain_pending_lookups`] after the snapshot
/// projection commits. A missing snapshot is never treated as success.
pub async fn apply_lookup_occurrence<S>(
    store: &S,
    occurrence: &DomainEventOccurrence,
) -> Result<(), AssetError>
where
    S: ReadModelWorkspaceExt,
{
    match occurrence.descriptor().name.as_ref() {
        "asset.registered" | "asset.verified" | "asset.failed" | "asset.retagged" => {
            reconcile_asset_tags(store, occurrence.aggregate_id()).await
        }
        "asset_pack.published" => {
            let state: AssetPackState = serde_json::from_slice(occurrence.body_bytes())
                .map_err(|error| AssetError::invalid(error.to_string()))?;
            reconcile_pack_members(store, &state.pack_id, &state.version).await
        }
        _ => Ok(()),
    }
}

/// Make `asset_tags` match the stored `assets` row for `asset_id`.
pub async fn reconcile_asset_tags<S>(store: &S, asset_id: &str) -> Result<(), AssetError>
where
    S: ReadModelWorkspaceExt,
{
    for _ in 0..8 {
        match reconcile_asset_tags_once(store, asset_id).await {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == crate::AssetErrorKind::Unavailable => {
                if error.message().contains("concurrency") {
                    continue;
                }
                return Err(error);
            }
            Err(error) => return Err(error),
        }
    }
    Err(AssetError::unavailable(format!(
        "asset tag reconcile for {asset_id} kept conflicting"
    )))
}

async fn reconcile_asset_tags_once<S>(store: &S, asset_id: &str) -> Result<(), AssetError>
where
    S: ReadModelWorkspaceExt,
{
    let mut workspace = store.workspace();
    let Some(asset) = workspace
        .load::<Assets>(RowKey::new([(
            "asset_id",
            RowValue::String(asset_id.to_string()),
        )]))
        .one()
        .await
        .map_err(store_error)?
    else {
        record_pending(store, &asset_pending_id(asset_id), "asset", asset_id, "").await?;
        return Err(AssetError::unavailable(format!(
            "asset snapshot {asset_id} is not visible yet"
        )));
    };
    let fence = workspace
        .load::<AssetTagSets>(RowKey::new([(
            "asset_id",
            RowValue::String(asset_id.to_string()),
        )]))
        .one()
        .await
        .map_err(store_error)?;
    let desired = asset.data.tags.clone();
    let observed_version = asset.version;
    let assets_version = i64::try_from(observed_version).unwrap_or(i64::MAX);
    if fence
        .as_ref()
        .is_some_and(|row| row.data.tags == desired && row.data.assets_version == assets_version)
    {
        clear_pending(store, &asset_pending_id(asset_id)).await?;
        return Ok(());
    }
    let previous = fence
        .as_ref()
        .map(|row| row.data.tags.clone())
        .unwrap_or_default();
    for tag in &previous {
        if !desired.iter().any(|current| current == tag) {
            workspace
                .delete::<AssetTags>(RowKey::new([
                    ("tag", RowValue::String(tag.clone())),
                    ("asset_id", RowValue::String(asset_id.to_string())),
                ]))
                .map_err(store_error)?;
        }
    }
    for tag in &desired {
        workspace
            .upsert(&AssetTags {
                tag: tag.clone(),
                asset_id: asset_id.to_string(),
            })
            .map_err(store_error)?;
    }
    workspace
        .upsert(&AssetTagSets {
            asset_id: asset_id.to_string(),
            tags: desired,
            assets_version,
        })
        .map_err(store_error)?;
    workspace.commit().await.map_err(store_error)?;
    let current = store
        .workspace()
        .load::<Assets>(RowKey::new([(
            "asset_id",
            RowValue::String(asset_id.to_string()),
        )]))
        .one()
        .await
        .map_err(store_error)?;
    if current.as_ref().map(|row| row.version) != Some(observed_version) {
        return Err(AssetError::unavailable(format!(
            "concurrency conflict on assets:{asset_id}"
        )));
    }
    clear_pending(store, &asset_pending_id(asset_id)).await?;
    Ok(())
}

/// Make `asset_pack_members` match the stored pack-version row.
pub async fn reconcile_pack_members<S>(
    store: &S,
    pack_id: &str,
    version: &str,
) -> Result<(), AssetError>
where
    S: ReadModelWorkspaceExt,
{
    let mut workspace = store.workspace();
    let Some(pack) = workspace
        .load::<AssetPackVersions>(RowKey::new([
            ("pack_id", RowValue::String(pack_id.to_string())),
            ("version", RowValue::String(version.to_string())),
        ]))
        .one()
        .await
        .map_err(store_error)?
    else {
        record_pending(
            store,
            &pack_pending_id(pack_id, version),
            "pack",
            pack_id,
            version,
        )
        .await?;
        return Err(AssetError::unavailable(format!(
            "pack snapshot {pack_id}@{version} is not visible yet"
        )));
    };
    for member in &pack.data.members {
        workspace
            .upsert(&AssetPackMembers {
                pack_id: pack.data.pack_id.clone(),
                version: pack.data.version.clone(),
                asset_id: member.asset_id.clone(),
                sha256: member.sha256.clone(),
            })
            .map_err(store_error)?;
    }
    workspace.commit().await.map_err(store_error)?;
    clear_pending(store, &pack_pending_id(pack_id, version)).await
}

/// Retry every lookup whose snapshot was missing when the event arrived.
pub async fn drain_pending_lookups<S>(store: &S) -> Result<u64, AssetError>
where
    S: ReadModelWorkspaceExt + distributed::RelationalReadModelQueryStore,
{
    let mut done = 0;
    let mut cursor = None;
    loop {
        let request = distributed::read_model::ReadModelScanRequest::new::<AssetLookupPending>(
            distributed::table::RowValues::new(),
            100,
            cursor,
        )
        .map_err(store_error)?;
        let page = store.scan_read_model(request).await.map_err(store_error)?;
        let rows = page.typed::<AssetLookupPending>().map_err(store_error)?;
        cursor = page.next;
        for row in rows {
            let result = if row.data.kind == "pack" {
                reconcile_pack_members(store, &row.data.subject, &row.data.version).await
            } else {
                reconcile_asset_tags(store, &row.data.subject).await
            };
            match result {
                Ok(()) => done += 1,
                Err(error) if error.message().contains("not visible") => {}
                Err(error) => return Err(error),
            }
        }
        if cursor.is_none() {
            break;
        }
    }
    Ok(done)
}

/// Rebuild asset tag lookup from every stored `assets` snapshot.
pub async fn rebuild_asset_lookups<S>(store: &S) -> Result<u64, AssetError>
where
    S: ReadModelWorkspaceExt + distributed::RelationalReadModelQueryStore,
{
    let mut rebuilt = 0;
    let mut cursor = None;
    loop {
        let request = distributed::read_model::ReadModelScanRequest::new::<Assets>(
            distributed::table::RowValues::new(),
            100,
            cursor,
        )
        .map_err(store_error)?;
        let page = store.scan_read_model(request).await.map_err(store_error)?;
        let rows = page.typed::<Assets>().map_err(store_error)?;
        cursor = page.next;
        for row in rows {
            reconcile_asset_tags(store, &row.data.asset_id).await?;
            rebuilt += 1;
        }
        if cursor.is_none() {
            break;
        }
    }
    Ok(rebuilt)
}

fn asset_pending_id(asset_id: &str) -> String {
    format!("asset:{asset_id}")
}

fn pack_pending_id(pack_id: &str, version: &str) -> String {
    format!("pack:{pack_id}:{version}")
}

async fn record_pending<S>(
    store: &S,
    pending_id: &str,
    kind: &str,
    subject: &str,
    version: &str,
) -> Result<(), AssetError>
where
    S: ReadModelWorkspaceExt,
{
    let mut workspace = store.workspace();
    workspace
        .upsert(&AssetLookupPending {
            pending_id: pending_id.to_string(),
            kind: kind.to_string(),
            subject: subject.to_string(),
            version: version.to_string(),
        })
        .map_err(store_error)?;
    workspace.commit().await.map_err(store_error)
}

async fn clear_pending<S>(store: &S, pending_id: &str) -> Result<(), AssetError>
where
    S: ReadModelWorkspaceExt,
{
    let mut workspace = store.workspace();
    let existing = workspace
        .load::<AssetLookupPending>(RowKey::new([(
            "pending_id",
            RowValue::String(pending_id.to_string()),
        )]))
        .one()
        .await
        .map_err(store_error)?;
    if existing.is_none() {
        return Ok(());
    }
    workspace
        .delete::<AssetLookupPending>(RowKey::new([(
            "pending_id",
            RowValue::String(pending_id.to_string()),
        )]))
        .map_err(store_error)?;
    workspace.commit().await.map_err(store_error)
}

fn store_error(error: TableStoreError) -> AssetError {
    AssetError::unavailable(error.to_string())
}
