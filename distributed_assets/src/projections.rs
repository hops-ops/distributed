//! Snapshot projections from asset and pack domain events into read models.
#![allow(missing_docs)]

use distributed::domain_event::DomainEventOccurrence;
use distributed::mutation::Mutation;
use distributed::projection::lower::{EventualOnly, ProjectionDescriptor};
use distributed::projection::LocalProjectionMounts;
use distributed::read_model::{ReadModelWorkspaceExt, RelationalReadModel};
use distributed::table::{ReadModelCatalog, RowKey, RowValue};

use crate::error::AssetError;

use crate::asset::AssetState;
use crate::asset::{
    AssetFailedDomainEvent, AssetRegisteredDomainEvent, AssetRetaggedDomainEvent,
    AssetVerifiedDomainEvent,
};
use crate::pack::AssetPackPublishedDomainEvent;
use crate::pack::AssetPackState;
use crate::read_models::{AssetPackMembers, AssetPackVersions, AssetTags, Assets};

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

/// Write `asset_tags` and `asset_pack_members` from one domain-event occurrence.
///
/// The snapshot projections above own `assets` and `asset_pack_versions`.
/// Lookup tables are maintained here because a tag or member list is
/// variable-length, and a retag must delete memberships that left the asset.
pub async fn apply_lookup_occurrence<S>(
    store: &S,
    occurrence: &DomainEventOccurrence,
) -> Result<(), AssetError>
where
    S: ReadModelWorkspaceExt,
{
    match occurrence.descriptor().name.as_ref() {
        "asset.registered" | "asset.verified" | "asset.failed" | "asset.retagged" => {
            let state: AssetState = serde_json::from_slice(occurrence.body_bytes())
                .map_err(|error| AssetError::invalid(error.to_string()))?;
            apply_asset_lookup(store, &state).await
        }
        "asset_pack.published" => {
            let state: AssetPackState = serde_json::from_slice(occurrence.body_bytes())
                .map_err(|error| AssetError::invalid(error.to_string()))?;
            apply_pack_lookup(store, &state).await
        }
        _ => Ok(()),
    }
}

async fn apply_asset_lookup<S>(store: &S, state: &AssetState) -> Result<(), AssetError>
where
    S: ReadModelWorkspaceExt,
{
    let mut workspace = store.workspace();
    for tag in &state.previous_tags {
        if !state.tags.iter().any(|current| current == tag) {
            workspace
                .delete::<AssetTags>(RowKey::new([
                    ("tag", RowValue::String(tag.clone())),
                    ("asset_id", RowValue::String(state.asset_id.clone())),
                ]))
                .map_err(|error| AssetError::unavailable(error.to_string()))?;
        }
    }
    for row in asset_tag_rows(state) {
        workspace
            .upsert(&row)
            .map_err(|error| AssetError::unavailable(error.to_string()))?;
    }
    workspace
        .commit()
        .await
        .map_err(|error| AssetError::unavailable(error.to_string()))
}

async fn apply_pack_lookup<S>(store: &S, state: &AssetPackState) -> Result<(), AssetError>
where
    S: ReadModelWorkspaceExt,
{
    let mut workspace = store.workspace();
    for row in pack_member_rows(state) {
        workspace
            .upsert(&row)
            .map_err(|error| AssetError::unavailable(error.to_string()))?;
    }
    workspace
        .commit()
        .await
        .map_err(|error| AssetError::unavailable(error.to_string()))
}
