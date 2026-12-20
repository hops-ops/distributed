//! Immutable versioned [`AssetPack`] aggregate.
#![allow(missing_docs)]

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity};
use serde::{Deserialize, Serialize};

use crate::ids::{
    manifest_sha256, parse_asset_id, parse_pack_id, parse_pack_version, parse_sha256,
};

/// Aggregate type (cell `asset_pack:{pack_id}`).
pub const ASSET_PACK: &str = "asset_pack";
/// Publish a pack version.
pub const PUBLISH: &str = "asset_pack.publish";

/// Domain error of [`AssetPack`] commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackCommandError {
    /// Input failed validation.
    Invalid(String),
    /// Version already published with different members.
    Conflict(String),
    /// Sourced transition failed.
    Sourced(String),
}

impl std::fmt::Display for PackCommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(message) | Self::Conflict(message) | Self::Sourced(message) => {
                f.write_str(message)
            }
        }
    }
}

fn sourced_error(error: impl std::fmt::Display) -> PackCommandError {
    PackCommandError::Sourced(error.to_string())
}

/// One asset referenced by a pack version.
#[derive(
    Clone,
    Debug,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    distributed::command::CommandInput,
    distributed::command::CommandOutput,
    distributed::table::JsonType,
)]
pub struct PackMember {
    /// Content-addressed asset id.
    pub asset_id: String,
    /// Expected SHA-256 (must equal `asset_id`).
    pub sha256: String,
}

/// Immutable proof that an asset stream recorded verification of `sha256`.
///
/// Pack publication requires one attestation per member. The public command
/// loads these from [`crate::AssetAuthority`]; callers of [`AssetPack::publish`]
/// must supply the same proofs so the domain method cannot skip the invariant.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifiedAssetAttestation {
    /// Content-addressed asset id.
    pub asset_id: String,
    /// Verified SHA-256 (must equal `asset_id`).
    pub sha256: String,
}

/// One published pack version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackVersion {
    /// Version label.
    pub version: String,
    /// Members in canonical (asset_id) order.
    pub members: Vec<PackMember>,
    /// Digest of the canonical manifest.
    pub manifest_sha256: String,
    /// Publisher principal.
    pub published_by: String,
}

/// Immutable bundle of asset IDs, versioned by append-only publishes.
#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct AssetPack {
    entity: Entity,
    pack_id: String,
    versions: Vec<PackVersion>,
}

/// Public state of the latest publish, carried by `asset_pack.published`.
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
pub struct AssetPackState {
    /// Pack id.
    pub pack_id: String,
    /// Version just published (or latest).
    pub version: String,
    /// Manifest digest.
    pub manifest_sha256: String,
    /// Publisher.
    pub published_by: String,
    /// Member count.
    pub member_count: u64,
    /// Members of this version.
    pub members: Vec<PackMember>,
}

impl From<&AssetPack> for AssetPackState {
    fn from(pack: &AssetPack) -> Self {
        pack.latest_state()
    }
}

impl AssetPackState {
    /// Payload helper.
    pub fn from_pack(pack: &AssetPack) -> Self {
        Self::from(pack)
    }
}

/// `asset_pack.publish` input.
#[derive(Debug, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct PublishPack {
    /// Pack id.
    pub pack_id: String,
    /// Version label.
    pub version: String,
    /// Members.
    pub members: Vec<PackMember>,
}

impl AssetPack {
    /// Pack id.
    pub fn pack_id(&self) -> &str {
        &self.pack_id
    }

    /// Published versions, oldest first.
    pub fn versions(&self) -> &[PackVersion] {
        &self.versions
    }

    /// Look up a version.
    pub fn version(&self, version: &str) -> Option<&PackVersion> {
        self.versions.iter().find(|entry| entry.version == version)
    }

    /// Set the causation id used when recording the next events.
    pub fn set_causation_id(&mut self, id: impl Into<String>) {
        self.entity.set_causation_id(id);
    }

    /// Domain events recorded since the last commit.
    pub fn pending_domain_events(&self) -> &[distributed::domain_event::DomainEventOccurrence] {
        self.entity.pending_domain_events()
    }

    /// State of the latest version, or empty.
    pub fn latest_state(&self) -> AssetPackState {
        match self.versions.last() {
            Some(latest) => AssetPackState {
                pack_id: self.pack_id.clone(),
                version: latest.version.clone(),
                manifest_sha256: latest.manifest_sha256.clone(),
                published_by: latest.published_by.clone(),
                member_count: latest.members.len() as u64,
                members: latest.members.clone(),
            },
            None => AssetPackState {
                pack_id: self.pack_id.clone(),
                ..AssetPackState::default()
            },
        }
    }
}

pub(crate) fn normalize_members(
    members: Vec<PackMember>,
) -> Result<Vec<PackMember>, PackCommandError> {
    if members.is_empty() {
        return Err(PackCommandError::Invalid(
            "a pack version needs at least one member".into(),
        ));
    }
    if members.len() > 10_000 {
        return Err(PackCommandError::Invalid(
            "a pack version may have at most 10000 members".into(),
        ));
    }
    let mut out = Vec::with_capacity(members.len());
    for member in members {
        let asset_id = parse_asset_id(&member.asset_id)
            .map_err(|e| PackCommandError::Invalid(e.message().into()))?;
        let sha256 = parse_sha256(&member.sha256)
            .map_err(|e| PackCommandError::Invalid(e.message().into()))?;
        if asset_id != sha256 {
            return Err(PackCommandError::Invalid(
                "pack member asset_id must equal sha256".into(),
            ));
        }
        if out
            .iter()
            .any(|existing: &PackMember| existing.asset_id == asset_id)
        {
            return Err(PackCommandError::Invalid(format!(
                "duplicate pack member {asset_id}"
            )));
        }
        out.push(PackMember { asset_id, sha256 });
    }
    out.sort_by(|a, b| a.asset_id.cmp(&b.asset_id));
    Ok(out)
}

fn require_attestations(
    members: &[PackMember],
    attestations: &[VerifiedAssetAttestation],
) -> Result<(), PackCommandError> {
    for member in members {
        let attested = attestations.iter().any(|attestation| {
            attestation.asset_id == member.asset_id && attestation.sha256 == member.sha256
        });
        if !attested {
            return Err(PackCommandError::Invalid(format!(
                "pack member {} needs a verified attestation",
                member.asset_id
            )));
        }
    }
    Ok(())
}

#[sourced(
    entity,
    aggregate_type = "asset_pack",
    events = "AssetPackEvent",
    domain_state = AssetPackState
)]
impl AssetPack {
    /// Publish an immutable pack version. Republishing the same members is a no-op.
    ///
    /// Every member needs a [`VerifiedAssetAttestation`]. The public
    /// `asset_pack.publish` mount loads those proofs from the asset stream.
    pub fn publish(
        &mut self,
        publisher: &str,
        pack_id: &str,
        version: &str,
        members: Vec<PackMember>,
        attestations: &[VerifiedAssetAttestation],
    ) -> Result<(), PackCommandError> {
        let pack_id =
            parse_pack_id(pack_id).map_err(|e| PackCommandError::Invalid(e.message().into()))?;
        let version = parse_pack_version(version)
            .map_err(|e| PackCommandError::Invalid(e.message().into()))?;
        let members = normalize_members(members)?;
        if let Some(existing) = self.version(&version) {
            if existing.members == members {
                return Ok(());
            }
            return Err(PackCommandError::Conflict(format!(
                "pack {pack_id} version {version} is immutable"
            )));
        }
        require_attestations(&members, attestations)?;
        let digest = manifest_sha256(
            &members
                .iter()
                .map(|member| (member.asset_id.clone(), member.sha256.clone()))
                .collect::<Vec<_>>(),
        );
        self.published(pack_id, version, members, digest, publisher.to_string())
            .map_err(sourced_error)
    }

    #[event("asset_pack.published", version = 1, domain)]
    fn published(
        &mut self,
        pack_id: String,
        version: String,
        members: Vec<PackMember>,
        manifest_sha256: String,
        published_by: String,
    ) {
        if self.entity.id().is_empty() {
            self.entity.set_id(&pack_id);
        }
        self.pack_id = pack_id;
        self.versions.push(PackVersion {
            version,
            members,
            manifest_sha256,
            published_by,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::sha256_hex;

    fn member(bytes: &[u8]) -> PackMember {
        let sha = sha256_hex(bytes);
        PackMember {
            asset_id: sha.clone(),
            sha256: sha,
        }
    }

    fn attest(members: &[PackMember]) -> Vec<VerifiedAssetAttestation> {
        members
            .iter()
            .map(|member| VerifiedAssetAttestation {
                asset_id: member.asset_id.clone(),
                sha256: member.sha256.clone(),
            })
            .collect()
    }

    #[test]
    fn publish_is_idempotent_and_versions_are_immutable() {
        let mut pack = AssetPack::default();
        let members = vec![member(b"a"), member(b"b")];
        let proofs = attest(&members);
        pack.publish("alice", "biome-kit", "1.0.0", members.clone(), &proofs)
            .unwrap();
        pack.publish("alice", "biome-kit", "1.0.0", members.clone(), &proofs)
            .unwrap();
        assert_eq!(pack.versions().len(), 1);
        let next = vec![member(b"c")];
        let err = pack
            .publish("alice", "biome-kit", "1.0.0", next.clone(), &attest(&next))
            .unwrap_err();
        assert!(matches!(err, PackCommandError::Conflict(_)));
        pack.publish("alice", "biome-kit", "1.0.1", next.clone(), &attest(&next))
            .unwrap();
        assert_eq!(pack.versions().len(), 2);
        assert_eq!(pack.latest_state().version, "1.0.1");
    }

    #[test]
    fn publish_requires_verified_attestations() {
        let mut pack = AssetPack::default();
        let members = vec![member(b"a")];
        let err = pack
            .publish("alice", "biome-kit", "1.0.0", members, &[])
            .unwrap_err();
        assert!(matches!(err, PackCommandError::Invalid(_)));
        assert!(pack.versions().is_empty());
    }
}
