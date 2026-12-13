/// Why a client manifest could not be exported or decoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClientManifestError {
    /// The export names a service other than the one whose typed commands the
    /// Surface was bound to by `Surface::with_service`.
    ServiceProvenanceMismatch {
        requested: String,
        provenance: String,
    },
    /// Any other invalid manifest or export; the message names it.
    Invalid(String),
}

impl std::fmt::Display for ClientManifestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ServiceProvenanceMismatch {
                requested,
                provenance,
            } => write!(
                f,
                "client export service ID `{requested}` does not match typed Surface provenance `{provenance}`"
            ),
            Self::Invalid(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for ClientManifestError {}

impl From<serde_json::Error> for ClientManifestError {
    fn from(error: serde_json::Error) -> Self {
        Self::Invalid(format!("client manifest serialization failed: {error}"))
    }
}
