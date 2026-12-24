//! HMAC-SHA256 helpers for Stripe-compatible webhook signatures.

use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::error::{CommerceError, CommerceResult};

type HmacSha256 = Hmac<Sha256>;

/// Hex-encoded HMAC-SHA256 of `payload` with `secret`.
pub fn hmac_sha256_hex(secret: &[u8], payload: &[u8]) -> CommerceResult<String> {
    let mut mac = HmacSha256::new_from_slice(secret)
        .map_err(|_| CommerceError::rejected("invalid HMAC key"))?;
    mac.update(payload);
    Ok(hex_encode(&mac.finalize().into_bytes()))
}

/// Verify a hex HMAC-SHA256 signature in constant time.
pub fn verify_hmac_sha256_hex(
    secret: &[u8],
    payload: &[u8],
    signature: &str,
) -> CommerceResult<()> {
    let mut mac = HmacSha256::new_from_slice(secret)
        .map_err(|_| CommerceError::rejected("invalid HMAC key"))?;
    mac.update(payload);
    let expected = hex_decode(signature)?;
    mac.verify_slice(&expected)
        .map_err(|_| CommerceError::rejected("invalid webhook signature"))
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn hex_decode(value: &str) -> CommerceResult<Vec<u8>> {
    if !value.len().is_multiple_of(2) {
        return Err(CommerceError::rejected("invalid webhook signature"));
    }
    let mut out = Vec::with_capacity(value.len() / 2);
    let bytes = value.as_bytes();
    for chunk in bytes.as_chunks::<2>().0 {
        let hi = hex_nibble(chunk[0])?;
        let lo = hex_nibble(chunk[1])?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

fn hex_nibble(byte: u8) -> CommerceResult<u8> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err(CommerceError::rejected("invalid webhook signature")),
    }
}
