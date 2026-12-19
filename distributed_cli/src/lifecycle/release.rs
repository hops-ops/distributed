use crate::contracts::ContractArtifactKind;
use serde::{Deserialize, Serialize};

use super::{digest_bytes, GenerationManifest, LifecycleError};

pub const RELEASE_MANIFEST_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReleaseMember {
    pub node_id: String,
    pub kind: ContractArtifactKind,
    pub path: String,
    pub identity: String,
    pub receipt_id: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReleaseManifest {
    pub schema_version: u32,
    pub application: String,
    pub source_identity: String,
    pub lifecycle_graph_id: String,
    pub generation_id: String,
    pub members: Vec<ReleaseMember>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub release_id: String,
}

impl ReleaseManifest {
    pub fn new(generation: &GenerationManifest) -> Result<Self, LifecycleError> {
        let mut members = Vec::new();
        for (node_id, receipt) in &generation.receipts {
            for (path, identity) in &receipt.output_identities {
                members.push(ReleaseMember {
                    node_id: node_id.clone(),
                    kind: receipt.kind,
                    path: path.clone(),
                    identity: identity.clone(),
                    receipt_id: receipt.receipt_id.clone(),
                });
            }
        }
        let mut manifest = Self {
            schema_version: RELEASE_MANIFEST_SCHEMA_VERSION,
            application: generation.application.clone(),
            source_identity: generation.source_identity.clone(),
            lifecycle_graph_id: generation.lifecycle_graph_id.clone(),
            generation_id: generation.generation_id.clone(),
            members,
            release_id: String::new(),
        };
        manifest.release_id = digest_bytes(&manifest.canonical_bytes()?);
        Ok(manifest)
    }

    pub fn canonical_bytes(&self) -> Result<Vec<u8>, LifecycleError> {
        serde_json::to_vec(self).map_err(|error| LifecycleError::new(error.to_string()))
    }
}
