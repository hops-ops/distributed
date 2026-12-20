//! Content-addressed asset and asset-pack registry for [`distributed`].
//!
//! Games and content pipelines register immutable binary metadata, verify
//! `sha256` on commit, and query GraphQL read models. Bytes live in object
//! storage (S3, R2, or [`InMemoryObjectStore`]), never in Postgres or a cell.
//!
//! The crate is content-agnostic: it records MIME type, size, tags, license
//! and hashes. Rendering and game-specific packing stay in the caller.
//!
//! # Roles
//!
//! - [`ASSET_PUBLISHER_ROLE`] (`asset-publisher`) registers, commits and
//!   publishes packs.
//! - [`ASSET_ADMIN_ROLE`] (`asset-admin`) has the publisher grants plus
//!   verification failure and retag of any asset.
//!
//! # Upload
//!
//! 1. `asset.register` records a `pending` [`Asset`] keyed by SHA-256.
//! 2. [`StoragePresigner::presign_upload`] returns a PUT URL.
//! 3. The client writes bytes to object storage.
//! 4. [`AssetRegistry::commit_verified`] hashes the object and records
//!    `verified` with the store's canonical URL, or rejects a mismatch.
//! 5. `asset_pack.publish` freezes a version only when every member has a
//!    [`VerifiedAssetAttestation`] loaded from the asset stream. Verification
//!    is immutable once committed; [`AssetLookup`] is a discovery catalog,
//!    not the publish authority.

#![warn(missing_docs)]

mod asset;
mod authority;
mod catalog;
mod commands;
mod error;
mod ids;
mod memory;
mod pack;
mod pack_commands;
mod projections;
mod rbac;
mod read_models;
mod registry;
#[cfg(feature = "s3")]
mod s3;
mod storage;

pub use asset::{
    actor_can_mutate, tags_csv, Asset, AssetCommandError, AssetState, CommitAsset, FailAsset,
    RegisterAsset, RetagAsset, ADMIN_COMMIT, ASSET, COMMIT, FAIL, REGISTER, RETAG, STATUS_FAILED,
    STATUS_PENDING, STATUS_VERIFIED,
};
pub use authority::{AssetAuthority, InMemoryAssetAuthority, StoreAssetAuthority};
#[cfg(feature = "graphql")]
pub use catalog::ReadModelAssetCatalog;
pub use catalog::{AssetLookup, InMemoryAssetCatalog};
pub use commands::{AdminCommit, Commit};
pub use error::{AssetError, AssetErrorKind};
pub use ids::{
    is_sha256_hex, manifest_sha256, normalize_tags, parse_asset_id, parse_pack_id,
    parse_pack_version, parse_sha256, sha256_hex, storage_key_for, SHA256_HEX_LEN,
};
pub use memory::InMemoryObjectStore;
pub use pack::{
    AssetPack, AssetPackState, PackCommandError, PackMember, PackVersion, PublishPack,
    VerifiedAssetAttestation, ASSET_PACK, PUBLISH,
};
pub use projections::{
    apply_lookup_occurrence, asset_tag_rows, drain_pending_lookups, pack_member_rows,
    projection_mounts, read_model_catalog, rebuild_asset_lookups, reconcile_asset_tags,
    reconcile_pack_members, SaveAsset, SaveAssetPackVersion, APPLICATION, ASSETS,
    ASSET_PACK_VERSIONS,
};
pub use rbac::{
    can_publish_assets, is_asset_admin, ASSET_ADMIN_ROLE, ASSET_PUBLISHER_ROLE, ASSET_WRITE_ROLES,
};
pub use read_models::{
    AssetLookupPending, AssetPackMembers, AssetPackVersions, AssetTagSets, AssetTags, Assets,
};
pub use registry::AssetRegistry;
#[cfg(feature = "s3")]
pub use s3::{S3CompatibleStore, S3Config};
pub use storage::{
    verify_bytes, PresignUpload, PresignedUrl, StoragePresigner, VerifiedObject,
    DEFAULT_PRESIGN_TTL,
};

/// Generated command mounts (`Register`, `Fail`, ...).
pub use asset::{AdminRetag, Fail, Register, Retag};
/// Pack publish mount that checks verified membership.
pub use pack_commands::Publish;

/// Register just this domain's rows and their existing role grants.
pub fn read_models() -> distributed::graphql::ReadModels {
    distributed::graphql::ReadModels::new(APPLICATION)
        .model::<Assets>()
        .model::<AssetTagSets>()
        .model::<AssetLookupPending>()
        .model::<AssetTags>()
        .model::<AssetPackVersions>()
        .model::<AssetPackMembers>()
}

/// Reference surface for checking the bundled documents as a asset-publisher.
#[cfg(feature = "graphql")]
pub fn distributed_client_surface() -> distributed::graphql::DistributedClientSurfaceExport {
    distributed_domain_support::client_surface(APPLICATION, "asset-publisher", &read_models())
}
