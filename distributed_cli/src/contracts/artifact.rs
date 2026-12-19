use serde::{Deserialize, Serialize};
use std::fmt;

/// The reference-level artifact vocabulary shared by lifecycle checks.
///
/// These variants identify semantic owners; they do not carry the payload of
/// the referenced artifact.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
#[serde(deny_unknown_fields)]
pub enum ContractArtifactKind {
    /// Compiler-owned generated client artifact tree.
    GeneratedClientTree,
    /// Framework-owned logical application manifest.
    ApplicationManifest,
}

impl ContractArtifactKind {
    /// The stable wire spelling for this kind.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::GeneratedClientTree => "generated_client_tree",
            Self::ApplicationManifest => "application_manifest",
        }
    }
}

impl fmt::Display for ContractArtifactKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}
