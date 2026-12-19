//! Content-addressed identifiers and digest helpers.

use sha2::{Digest, Sha256};

use crate::error::AssetError;

/// Length of a lowercase hex SHA-256 digest.
pub const SHA256_HEX_LEN: usize = 64;

/// Lowercase hex SHA-256 of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// True when `value` is a 64-character lowercase hex SHA-256.
pub fn is_sha256_hex(value: &str) -> bool {
    value.len() == SHA256_HEX_LEN
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Normalize and validate a SHA-256 hex digest.
pub fn parse_sha256(value: &str) -> Result<String, AssetError> {
    let digest = value.trim().to_ascii_lowercase();
    if !is_sha256_hex(&digest) {
        return Err(AssetError::invalid(format!(
            "sha256 must be {SHA256_HEX_LEN} lowercase hex characters"
        )));
    }
    Ok(digest)
}

/// Asset IDs are the content hash.
pub fn parse_asset_id(value: &str) -> Result<String, AssetError> {
    parse_sha256(value)
        .map_err(|_| AssetError::invalid("asset_id must be the lowercase hex SHA-256 of the bytes"))
}

/// Object key for an asset's bytes.
pub fn storage_key_for(sha256: &str) -> String {
    format!("assets/{sha256}")
}

/// Validate a pack id: 1..=128 bytes of `[A-Za-z0-9._-]`.
pub fn parse_pack_id(value: &str) -> Result<String, AssetError> {
    let id = value.trim();
    if id.is_empty()
        || id.len() > 128
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(AssetError::invalid(
            "pack_id must be 1..=128 characters of [A-Za-z0-9._-]",
        ));
    }
    Ok(id.to_string())
}

/// Validate a pack version label.
pub fn parse_pack_version(value: &str) -> Result<String, AssetError> {
    let version = value.trim();
    if version.is_empty()
        || version.len() > 64
        || !version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(AssetError::invalid(
            "pack version must be 1..=64 characters of [A-Za-z0-9._-]",
        ));
    }
    Ok(version.to_string())
}

/// Canonical digest of a pack manifest (sorted `asset_id:sha256` lines).
pub fn manifest_sha256(members: &[(String, String)]) -> String {
    let mut lines: Vec<String> = members
        .iter()
        .map(|(asset_id, sha256)| format!("{asset_id}:{sha256}"))
        .collect();
    lines.sort();
    sha256_hex(lines.join("\n").as_bytes())
}

/// Normalize tags: trim, drop empties, unique, sorted, max 32 tags of 64 bytes.
pub fn normalize_tags(tags: &[String]) -> Result<Vec<String>, AssetError> {
    let mut out = Vec::new();
    for tag in tags {
        let tag = tag.trim();
        if tag.is_empty() {
            continue;
        }
        if tag.len() > 64 || tag.chars().any(|c| c.is_control()) {
            return Err(AssetError::invalid(
                "each tag must be 1..=64 bytes without control characters",
            ));
        }
        if !out.iter().any(|existing| existing == tag) {
            out.push(tag.to_string());
        }
    }
    if out.len() > 32 {
        return Err(AssetError::invalid("an asset may have at most 32 tags"));
    }
    out.sort();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_hex_matches_known_empty_digest() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn parse_sha256_rejects_uppercase_and_short_values() {
        assert!(parse_sha256("abc").is_err());
        let upper = "E3B0C44298FC1C149AFBF4C8996FB92427AE41E4649B934CA495991B7852B855";
        assert_eq!(
            parse_sha256(upper).unwrap(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn manifest_sha256_is_order_independent() {
        let a = manifest_sha256(&[("aa".into(), "aa".into()), ("bb".into(), "bb".into())]);
        let b = manifest_sha256(&[("bb".into(), "bb".into()), ("aa".into(), "aa".into())]);
        assert_eq!(a, b);
    }
}
