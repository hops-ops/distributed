//! Hashing, token generation, PKCE, and HMAC helpers.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

use crate::error::{IdentityError, IdentityResult};

type HmacSha256 = Hmac<Sha256>;

/// SHA-256 hex digest.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    hex_encode(&digest)
}

/// Hex encoding without an extra crate.
pub fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

/// Stable internal user id for an OIDC issuer + subject pair.
pub fn user_id_for(issuer: &str, subject: &str) -> String {
    let issuer = issuer.trim().trim_end_matches('/');
    let mut bytes = Vec::with_capacity(issuer.len() + subject.len() + 1);
    bytes.extend_from_slice(issuer.as_bytes());
    bytes.push(0);
    bytes.extend_from_slice(subject.as_bytes());
    sha256_hex(&bytes)
}

/// Fill `buf` with OS (or wasm) entropy.
pub fn fill_random(buf: &mut [u8]) -> IdentityResult<()> {
    getrandom::getrandom(buf).map_err(|error| IdentityError::rejected(format!("entropy: {error}")))
}

/// URL-safe random token of `nbytes` entropy.
pub fn random_token(nbytes: usize) -> IdentityResult<String> {
    let mut buf = vec![0u8; nbytes];
    fill_random(&mut buf)?;
    Ok(URL_SAFE_NO_PAD.encode(buf))
}

/// HMAC-SHA256 hex signature.
pub fn hmac_sha256_hex(secret: &[u8], payload: &[u8]) -> IdentityResult<String> {
    let mut mac = HmacSha256::new_from_slice(secret)
        .map_err(|_| IdentityError::rejected("HMAC key was rejected"))?;
    mac.update(payload);
    Ok(hex_encode(&mac.finalize().into_bytes()))
}

/// PKCE S256 verifier + challenge (RFC 7636).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PkceChallenge {
    pub verifier: String,
    pub challenge: String,
    pub method: &'static str,
}

impl PkceChallenge {
    /// Generate a new S256 challenge.
    pub fn generate() -> IdentityResult<Self> {
        let verifier = random_token(32)?;
        Ok(Self::from_verifier(verifier))
    }

    /// Build the S256 challenge for an existing verifier.
    pub fn from_verifier(verifier: impl Into<String>) -> Self {
        let verifier = verifier.into();
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        Self {
            verifier,
            challenge,
            method: "S256",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_id_is_stable_and_issuer_slash_insensitive() {
        let a = user_id_for("https://issuer.example/", "sub-1");
        let b = user_id_for("https://issuer.example", "sub-1");
        assert_eq!(a, b);
        assert_ne!(a, user_id_for("https://issuer.example", "sub-2"));
    }

    #[test]
    fn pkce_s256_matches_rfc_example_shape() {
        let pkce = PkceChallenge::from_verifier("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk");
        assert_eq!(pkce.method, "S256");
        assert_eq!(
            pkce.challenge,
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }
}
