use serde::Serialize;
use sha2::{Digest, Sha256};

use super::constants::PROJECTION_BINDING_DIGEST_DOMAIN;

pub(crate) fn canonical_projection_topology_bytes(
    value: &impl Serialize,
) -> Result<Vec<u8>, serde_json::Error> {
    crate::canonical_json::to_vec(value)
}

pub(crate) fn digest_projection_binding(canonical: &[u8]) -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(PROJECTION_BINDING_DIGEST_DOMAIN);
    digest.update((canonical.len() as u64).to_be_bytes());
    digest.update(canonical);
    digest.finalize().into()
}
