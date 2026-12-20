//! In-memory object store used by tests and local demos.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;

use crate::error::AssetError;
use crate::storage::{verify_bytes, PresignUpload, PresignedUrl, StoragePresigner, VerifiedObject};

/// Dependency-free [`StoragePresigner`] that keeps object bytes in process.
#[derive(Debug, Default)]
pub struct InMemoryObjectStore {
    objects: Mutex<HashMap<String, Vec<u8>>>,
}

impl InMemoryObjectStore {
    /// Empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert or replace object bytes (stands in for a client PUT).
    pub fn put(&self, key: impl Into<String>, bytes: impl Into<Vec<u8>>) {
        self.objects
            .lock()
            .expect("in-memory object store")
            .insert(key.into(), bytes.into());
    }

    /// Fetch object bytes, if present.
    pub fn get(&self, key: &str) -> Option<Vec<u8>> {
        self.objects
            .lock()
            .expect("in-memory object store")
            .get(key)
            .cloned()
    }
}

#[async_trait]
impl StoragePresigner for InMemoryObjectStore {
    async fn presign_upload(&self, request: PresignUpload) -> Result<PresignedUrl, AssetError> {
        if request.key.is_empty() {
            return Err(AssetError::invalid("object key must not be empty"));
        }
        Ok(PresignedUrl {
            method: "PUT".into(),
            url: format!("memory://upload/{}", request.key),
            headers: vec![
                ("content-type".into(), request.content_type),
                ("x-amz-checksum-sha256".into(), request.sha256),
            ],
            expires_secs: request.expires.as_secs(),
        })
    }

    async fn presign_download(
        &self,
        key: &str,
        expires: Duration,
    ) -> Result<PresignedUrl, AssetError> {
        if self.get(key).is_none() {
            return Err(AssetError::not_found(format!("object {key} is missing")));
        }
        Ok(PresignedUrl {
            method: "GET".into(),
            url: format!("memory://download/{key}"),
            headers: Vec::new(),
            expires_secs: expires.as_secs(),
        })
    }

    async fn verify_sha256(
        &self,
        key: &str,
        expected_sha256: &str,
        expected_size: u64,
    ) -> Result<VerifiedObject, AssetError> {
        let bytes = self
            .get(key)
            .ok_or_else(|| AssetError::not_found(format!("object {key} is missing")))?;
        verify_bytes(key, &bytes, expected_sha256, expected_size)
    }

    fn canonical_url(&self, key: &str) -> String {
        format!("memory://{key}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::sha256_hex;
    use crate::storage::DEFAULT_PRESIGN_TTL;

    #[tokio::test]
    async fn verify_accepts_matching_bytes_and_rejects_a_mismatch() {
        let store = InMemoryObjectStore::new();
        store.put("assets/x", b"hello".to_vec());
        let digest = sha256_hex(b"hello");
        store.verify_sha256("assets/x", &digest, 5).await.unwrap();
        let err = store
            .verify_sha256("assets/x", &digest, 4)
            .await
            .unwrap_err();
        assert!(err.message().contains("sha256 mismatch"), "{err}");
        store.put("assets/x", b"other".to_vec());
        let err = store
            .verify_sha256("assets/x", &digest, 5)
            .await
            .unwrap_err();
        assert!(err.message().contains("sha256 mismatch"), "{err}");
    }

    #[tokio::test]
    async fn presign_download_requires_the_object() {
        let store = InMemoryObjectStore::new();
        let err = store
            .presign_download("missing", DEFAULT_PRESIGN_TTL)
            .await
            .unwrap_err();
        assert_eq!(err.kind(), crate::AssetErrorKind::NotFound);
    }
}
