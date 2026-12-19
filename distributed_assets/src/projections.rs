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
use crate::read_models::{AssetPackMembers, AssetPackVersions, AssetTagSets, AssetTags, Assets};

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
/// restore tags the fenced snapshot has already replaced. If the snapshot
/// row is not stored yet, this is a no-op and the caller reconciles again
/// after the snapshot projection lands.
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
        return Ok(());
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
        return Ok(());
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
    workspace.commit().await.map_err(store_error)
}

fn store_error(error: TableStoreError) -> AssetError {
    AssetError::unavailable(error.to_string())
}
