//! Presigned object storage: upload/download URLs and sha256 verification.

use std::time::Duration;

use async_trait::async_trait;

use crate::error::AssetError;
use crate::ids::{parse_sha256, sha256_hex};

/// Default lifetime of a presigned URL.
pub const DEFAULT_PRESIGN_TTL: Duration = Duration::from_secs(15 * 60);

/// A presigned URL and the headers the client must send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresignedUrl {
    /// HTTP method (`PUT` or `GET`).
    pub method: String,
    /// Absolute URL.
    pub url: String,
    /// Required request headers (content type, checksum, ...).
    pub headers: Vec<(String, String)>,
    /// Seconds until expiry.
    pub expires_secs: u64,
}

/// Request for a presigned upload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresignUpload {
    /// Object key.
    pub key: String,
    /// MIME type the client must send.
    pub content_type: String,
    /// Expected lowercase hex SHA-256.
    pub sha256: String,
    /// Expected byte size.
    pub byte_size: u64,
    /// URL lifetime.
    pub expires: Duration,
}

/// Object metadata after a successful verification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedObject {
    /// Object key.
    pub key: String,
    /// Hex SHA-256 of the bytes.
    pub sha256: String,
    /// Byte size.
    pub byte_size: u64,
}

/// Pluggable object storage: presign and verify, never stores bytes in SQL.
#[async_trait]
pub trait StoragePresigner: Send + Sync {
    /// Presign a PUT for `request.key`.
    async fn presign_upload(&self, request: PresignUpload) -> Result<PresignedUrl, AssetError>;

    /// Presign a GET for `key`.
    async fn presign_download(
        &self,
        key: &str,
        expires: Duration,
    ) -> Result<PresignedUrl, AssetError>;

    /// Fetch the object and confirm its SHA-256 and size.
    async fn verify_sha256(
        &self,
        key: &str,
        expected_sha256: &str,
        expected_size: u64,
    ) -> Result<VerifiedObject, AssetError>;

    /// Stable locator for `key`, derived from this store rather than the client.
    fn canonical_url(&self, key: &str) -> String {
        key.to_string()
    }
}

#[async_trait]
impl<T: StoragePresigner + ?Sized> StoragePresigner for std::sync::Arc<T> {
    async fn presign_upload(&self, request: PresignUpload) -> Result<PresignedUrl, AssetError> {
        (**self).presign_upload(request).await
    }

    async fn presign_download(
        &self,
        key: &str,
        expires: Duration,
    ) -> Result<PresignedUrl, AssetError> {
        (**self).presign_download(key, expires).await
    }

    async fn verify_sha256(
        &self,
        key: &str,
        expected_sha256: &str,
        expected_size: u64,
    ) -> Result<VerifiedObject, AssetError> {
        (**self)
            .verify_sha256(key, expected_sha256, expected_size)
            .await
    }

    fn canonical_url(&self, key: &str) -> String {
        (**self).canonical_url(key)
    }
}

/// Hash `bytes` and compare to the expected digest and size.
pub fn verify_bytes(
    key: &str,
    bytes: &[u8],
    expected_sha256: &str,
    expected_size: u64,
) -> Result<VerifiedObject, AssetError> {
    let expected = parse_sha256(expected_sha256)?;
    if bytes.len() as u64 != expected_size {
        return Err(AssetError::invalid(format!(
            "sha256 mismatch: object {key} is {} bytes, expected {expected_size}",
            bytes.len()
        )));
    }
    let actual = sha256_hex(bytes);
    if actual != expected {
        return Err(AssetError::invalid(format!(
            "sha256 mismatch: object {key} hashed to {actual}, expected {expected}"
        )));
    }
    Ok(VerifiedObject {
        key: key.to_string(),
        sha256: actual,
        byte_size: expected_size,
    })
}
