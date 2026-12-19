//! Snapshot projections from asset and pack domain events into read models.
#![allow(missing_docs)]

use distributed::mutation::Mutation;
use distributed::projection::lower::{EventualOnly, ProjectionDescriptor};
use distributed::projection::LocalProjectionMounts;
use distributed::read_model::RelationalReadModel;
use distributed::table::ReadModelCatalog;

use crate::asset::{
    AssetFailedDomainEvent, AssetRegisteredDomainEvent, AssetRetaggedDomainEvent,
    AssetVerifiedDomainEvent,
};
use crate::pack::AssetPackPublishedDomainEvent;
use crate::read_models::{AssetPackVersions, Assets};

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

/// Projection mounts for a consumer service named [`APPLICATION`].
pub fn projection_mounts() -> LocalProjectionMounts {
    LocalProjectionMounts::builder(APPLICATION, "domain-events")
        .eventual(ASSETS)
        .eventual(ASSET_PACK_VERSIONS)
        .build()
        .expect("asset projection catalog")
}
