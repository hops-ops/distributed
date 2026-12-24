//! Commercial-safe license and content-address checks for generated artifacts.

use crate::error::validate_sha256;

/// SPDX identifiers accepted for generated artifacts that may ship commercially.
pub const COMMERCIAL_SAFE_LICENSES: &[&str] =
    &["MIT", "Apache-2.0", "BSD-3-Clause", "CC0", "CC0-1.0"];

/// Normalize and accept a commercial-safe SPDX license.
pub fn validate_commercial_license(value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if COMMERCIAL_SAFE_LICENSES
        .iter()
        .any(|allowed| trimmed.eq_ignore_ascii_case(allowed))
    {
        let canonical = COMMERCIAL_SAFE_LICENSES
            .iter()
            .find(|allowed| trimmed.eq_ignore_ascii_case(allowed))
            .copied()
            .unwrap_or(trimmed);
        return Ok(canonical.to_string());
    }
    Err(format!(
        "license `{trimmed}` is not commercial-safe (allowed: {})",
        COMMERCIAL_SAFE_LICENSES.join(", ")
    ))
}

/// Content-addressed SHA-256 plus a commercial-safe license.
pub fn validate_artifact_identity(sha256: &str, license: &str) -> Result<(String, String), String> {
    Ok((
        validate_sha256(sha256)?,
        validate_commercial_license(license)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commercial_safe_licenses_are_accepted_case_insensitively() {
        assert_eq!(validate_commercial_license(" mit ").unwrap(), "MIT");
        assert_eq!(
            validate_commercial_license("apache-2.0").unwrap(),
            "Apache-2.0"
        );
        assert_eq!(
            validate_commercial_license("BSD-3-Clause").unwrap(),
            "BSD-3-Clause"
        );
        assert_eq!(validate_commercial_license("cc0-1.0").unwrap(), "CC0-1.0");
    }

    #[test]
    fn copyleft_and_unknown_licenses_are_rejected() {
        assert!(validate_commercial_license("GPL-3.0").is_err());
        assert!(validate_commercial_license("CC-BY-NC-4.0").is_err());
        assert!(validate_commercial_license("").is_err());
    }

    #[test]
    fn artifact_identity_requires_sha256_and_a_safe_license() {
        let (hash, license) = validate_artifact_identity(
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "MIT",
        )
        .unwrap();
        assert_eq!(hash.len(), 64);
        assert_eq!(license, "MIT");
        assert!(validate_artifact_identity("not-a-hash", "MIT").is_err());
        assert!(validate_artifact_identity(
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "GPL-3.0"
        )
        .is_err());
    }
}
