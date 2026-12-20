//! GraphQL read models for assets and packs.

use distributed::graphql::{read, AuthorizedReadModel, ModelPermissions};
use distributed::read_model::ReadModel;
use serde::{Deserialize, Serialize};

use crate::pack::PackMember;
use crate::rbac::{ASSET_ADMIN_ROLE, ASSET_PUBLISHER_ROLE};

/// One `assets` row: metadata only, never the bytes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[readmodel(primary_key = ["asset_id"])]
pub struct Assets {
    /// Content-addressed id.
    #[readmodel(id)]
    pub asset_id: String,
    /// Lowercase hex SHA-256.
    #[index]
    pub sha256: String,
    /// MIME type.
    pub mime_type: String,
    /// Size in bytes.
    pub byte_size: i64,
    /// Object storage key.
    pub storage_key: String,
    /// Storage URL.
    pub storage_url: String,
    /// Tags.
    #[readmodel(jsonb)]
    pub tags: Vec<String>,
    /// Comma-wrapped tag list (`,hero,biome,`) for `_icontains` queries.
    pub tags_csv: String,
    /// License.
    pub license: String,
    /// Uploader principal.
    pub uploader: String,
    /// `pending`, `verified` or `failed`.
    pub verification_status: String,
    /// Failure reason.
    pub failure_reason: String,
}

/// Last reconciled tag membership for one asset.
///
/// Lookup writes compare this fence with the stored `assets` row so a late
/// event cannot restore tags the snapshot has already replaced.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[readmodel(primary_key = ["asset_id"])]
pub struct AssetTagSets {
    /// Asset id.
    #[readmodel(id)]
    pub asset_id: String,
    /// Tags present on the stored asset row at the last reconcile.
    #[readmodel(jsonb)]
    pub tags: Vec<String>,
    /// `_sourced_version` of the `assets` row this fence was taken from.
    pub assets_version: i64,
}

/// Lookup work that arrived before its source snapshot was visible.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[readmodel(primary_key = ["pending_id"])]
pub struct AssetLookupPending {
    /// `asset:{asset_id}` or `pack:{pack_id}:{version}`.
    #[readmodel(id)]
    pub pending_id: String,
    /// `asset` or `pack`.
    pub kind: String,
    /// Asset id, or pack id.
    pub subject: String,
    /// Pack version. Empty for an asset.
    pub version: String,
}

/// Tag index: query assets by tag.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[readmodel(primary_key = ["tag", "asset_id"])]
pub struct AssetTags {
    /// Tag value.
    #[readmodel(id)]
    pub tag: String,
    /// Asset id.
    pub asset_id: String,
}

/// One published pack version.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[readmodel(primary_key = ["pack_id", "version"])]
pub struct AssetPackVersions {
    /// Pack id.
    #[readmodel(id)]
    pub pack_id: String,
    /// Version label.
    pub version: String,
    /// Manifest digest.
    pub manifest_sha256: String,
    /// Publisher.
    pub published_by: String,
    /// Member count.
    pub member_count: i64,
    /// Members of this version.
    #[readmodel(jsonb)]
    pub members: Vec<PackMember>,
}

/// Pack member index: look up which packs include an asset.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[readmodel(primary_key = ["pack_id", "version", "asset_id"])]
pub struct AssetPackMembers {
    /// Pack id.
    #[readmodel(id)]
    pub pack_id: String,
    /// Version label.
    pub version: String,
    /// Asset id.
    pub asset_id: String,
    /// SHA-256.
    pub sha256: String,
}

fn catalog_grant() -> distributed::graphql::ReadPermission {
    read().all_columns()
}

impl AuthorizedReadModel for Assets {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(ASSET_PUBLISHER_ROLE, catalog_grant())
            .grant(ASSET_ADMIN_ROLE, catalog_grant())
    }
}

impl AuthorizedReadModel for AssetTagSets {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(ASSET_PUBLISHER_ROLE, catalog_grant())
            .grant(ASSET_ADMIN_ROLE, catalog_grant())
    }
}

impl AuthorizedReadModel for AssetLookupPending {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(ASSET_PUBLISHER_ROLE, catalog_grant())
            .grant(ASSET_ADMIN_ROLE, catalog_grant())
    }
}

impl AuthorizedReadModel for AssetTags {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(ASSET_PUBLISHER_ROLE, catalog_grant())
            .grant(ASSET_ADMIN_ROLE, catalog_grant())
    }
}

impl AuthorizedReadModel for AssetPackVersions {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(ASSET_PUBLISHER_ROLE, catalog_grant())
            .grant(ASSET_ADMIN_ROLE, catalog_grant())
    }
}

impl AuthorizedReadModel for AssetPackMembers {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(ASSET_PUBLISHER_ROLE, catalog_grant())
            .grant(ASSET_ADMIN_ROLE, catalog_grant())
    }
}
