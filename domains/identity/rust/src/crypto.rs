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

/// Decode a lowercase or uppercase hex string.
pub fn hex_decode(hex: &str) -> IdentityResult<Vec<u8>> {
    let hex = hex.trim();
    if !hex.len().is_multiple_of(2) {
        return Err(IdentityError::rejected("hex string has odd length"));
    }
    let mut out = Vec::with_capacity(hex.len() / 2);
    let bytes = hex.as_bytes();
    for chunk in bytes.as_chunks::<2>().0 {
        let hi = hex_nibble(chunk[0])?;
        let lo = hex_nibble(chunk[1])?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

fn hex_nibble(byte: u8) -> IdentityResult<u8> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err(IdentityError::rejected("invalid hex digit")),
    }
}

/// Constant-time equality. Length mismatch returns false without leaking
/// which prefix matched.
pub fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut diff = 0u8;
    for (a, b) in left.iter().zip(right.iter()) {
        diff |= a ^ b;
    }
    diff == 0
}

/// Verify an HMAC-SHA256 hex signature in constant time.
pub fn verify_hmac_sha256_hex(
    secret: &[u8],
    payload: &[u8],
    presented_hex: &str,
) -> IdentityResult<()> {
    let expected = hmac_sha256_hex(secret, payload)?;
    let expected_bytes = hex_decode(&expected)?;
    let presented_bytes =
        hex_decode(presented_hex).map_err(|_| IdentityError::rejected("invalid HMAC signature"))?;
    if constant_time_eq(&expected_bytes, &presented_bytes) {
        Ok(())
    } else {
        Err(IdentityError::rejected("invalid HMAC signature"))
    }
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

    #[test]
    fn hmac_verify_accepts_matching_signature_and_rejects_tampering() {
        let signature = hmac_sha256_hex(b"secret", b"payload").unwrap();
        verify_hmac_sha256_hex(b"secret", b"payload", &signature).unwrap();
        assert!(verify_hmac_sha256_hex(b"secret", b"other", &signature).is_err());
        assert!(verify_hmac_sha256_hex(b"wrong", b"payload", &signature).is_err());
        assert!(verify_hmac_sha256_hex(b"secret", b"payload", "zz").is_err());
    }
}
