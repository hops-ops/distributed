//! S3/R2-compatible SigV4 presigner and GET verification.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

use crate::error::AssetError;
use crate::storage::{PresignUpload, PresignedUrl, StoragePresigner, VerifiedObject};

type HmacSha256 = Hmac<Sha256>;

/// Connection settings for AWS S3 or Cloudflare R2.
#[derive(Clone, Debug)]
pub struct S3Config {
    /// Endpoint origin, e.g. `https://s3.amazonaws.com` or
    /// `https://<accountid>.r2.cloudflarestorage.com`.
    pub endpoint: String,
    /// Signing region (`us-east-1`, or `auto` for R2).
    pub region: String,
    /// Bucket name.
    pub bucket: String,
    /// Access key id.
    pub access_key: String,
    /// Secret access key.
    pub secret_key: String,
    /// Path-style URLs (`endpoint/bucket/key`). R2 and MinIO typically want this.
    pub path_style: bool,
}

/// [`StoragePresigner`] over S3-compatible HTTP.
#[derive(Clone, Debug)]
pub struct S3CompatibleStore {
    config: S3Config,
    client: reqwest::Client,
}

impl S3CompatibleStore {
    /// Build a store. `endpoint` must include the scheme.
    pub fn new(config: S3Config) -> Result<Self, AssetError> {
        if config.endpoint.is_empty()
            || config.bucket.is_empty()
            || config.access_key.is_empty()
            || config.secret_key.is_empty()
            || config.region.is_empty()
        {
            return Err(AssetError::invalid(
                "S3 config needs endpoint, region, bucket and credentials",
            ));
        }
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| AssetError::unavailable(e.to_string()))?;
        Ok(Self { config, client })
    }

    fn object_url(&self, key: &str) -> Result<(String, String, String), AssetError> {
        let endpoint = self.config.endpoint.trim_end_matches('/');
        let parsed = reqwest::Url::parse(endpoint)
            .map_err(|e| AssetError::invalid(format!("invalid S3 endpoint: {e}")))?;
        let host = signed_host(&parsed)?;
        let encoded_key = encode_key(key);
        if self.config.path_style {
            let url = format!("{endpoint}/{}/{encoded_key}", self.config.bucket);
            let canonical_uri = format!("/{}/{encoded_key}", self.config.bucket);
            Ok((url, host, canonical_uri))
        } else {
            let vhost = format!("{}.{host}", self.config.bucket);
            let url = format!("{}://{vhost}/{encoded_key}", parsed.scheme());
            let canonical_uri = format!("/{encoded_key}");
            Ok((url, vhost, canonical_uri))
        }
    }

    fn presign(
        &self,
        method: &str,
        key: &str,
        expires: Duration,
        extra_headers: Vec<(String, String)>,
    ) -> Result<PresignedUrl, AssetError> {
        let (url, host, canonical_uri) = self.object_url(key)?;
        let expires_secs = expires.as_secs().clamp(1, 7 * 24 * 3600);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| AssetError::unavailable(e.to_string()))?;
        let datetime = format_amz_datetime(now.as_secs());
        let date = &datetime[..8];
        let credential = format!(
            "{}/{}/{}/s3/aws4_request",
            self.config.access_key, date, self.config.region
        );
        let checksum = extra_headers
            .iter()
            .find(|(name, _)| name == "x-amz-checksum-sha256")
            .map(|(_, value)| value.clone());
        let signed_headers = if checksum.is_some() {
            "host;x-amz-checksum-sha256"
        } else {
            "host"
        };
        let mut query = [
            ("X-Amz-Algorithm", "AWS4-HMAC-SHA256".to_string()),
            ("X-Amz-Credential", credential.clone()),
            ("X-Amz-Date", datetime.clone()),
            ("X-Amz-Expires", expires_secs.to_string()),
            ("X-Amz-SignedHeaders", signed_headers.to_string()),
        ];
        query.sort_by(|a, b| a.0.cmp(b.0));
        let canonical_query = query
            .iter()
            .map(|(k, v)| format!("{}={}", uri_encode(k, true), uri_encode(v, true)))
            .collect::<Vec<_>>()
            .join("&");
        let canonical_headers = match &checksum {
            Some(value) => format!("host:{host}\nx-amz-checksum-sha256:{value}\n"),
            None => format!("host:{host}\n"),
        };
        let canonical_request = format!(
            "{method}\n{canonical_uri}\n{canonical_query}\n{canonical_headers}\n{signed_headers}\nUNSIGNED-PAYLOAD"
        );
        let scope = format!("{date}/{}/s3/aws4_request", self.config.region);
        let string_to_sign = format!(
            "AWS4-HMAC-SHA256\n{datetime}\n{scope}\n{}",
            hex_sha256(canonical_request.as_bytes())
        );
        let signing_key = signing_key(&self.config.secret_key, date, &self.config.region);
        let signature = hex_encode(&hmac_sha256(&signing_key, string_to_sign.as_bytes()));
        let signed = format!("{url}?{canonical_query}&X-Amz-Signature={signature}");
        Ok(PresignedUrl {
            method: method.to_string(),
            url: signed,
            headers: extra_headers,
            expires_secs,
        })
    }
}

#[async_trait]
impl StoragePresigner for S3CompatibleStore {
    async fn presign_upload(&self, request: PresignUpload) -> Result<PresignedUrl, AssetError> {
        let checksum = checksum_sha256_b64(&request.sha256)?;
        self.presign(
            "PUT",
            &request.key,
            request.expires,
            vec![
                ("content-type".into(), request.content_type),
                ("x-amz-checksum-sha256".into(), checksum),
            ],
        )
    }

    async fn presign_download(
        &self,
        key: &str,
        expires: Duration,
    ) -> Result<PresignedUrl, AssetError> {
        self.presign("GET", key, expires, Vec::new())
    }

    async fn verify_sha256(
        &self,
        key: &str,
        expected_sha256: &str,
        expected_size: u64,
    ) -> Result<VerifiedObject, AssetError> {
        let signed = self.presign_download(key, Duration::from_secs(60)).await?;
        let response = self
            .client
            .get(&signed.url)
            .send()
            .await
            .map_err(|e| AssetError::unavailable(e.to_string()))?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Err(AssetError::not_found(format!("object {key} is missing")));
        }
        if !response.status().is_success() {
            return Err(AssetError::unavailable(format!(
                "GET {key} returned {}",
                response.status()
            )));
        }
        if let Some(len) = response.content_length() {
            if len != expected_size {
                return Err(AssetError::invalid(format!(
                    "sha256 mismatch: object {key} is {len} bytes, expected {expected_size}"
                )));
            }
        }
        let mut hasher = sha2::Sha256::new();
        let mut read = 0_u64;
        let mut response = response;
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| AssetError::unavailable(e.to_string()))?
        {
            read = read.saturating_add(chunk.len() as u64);
            if read > expected_size {
                return Err(AssetError::invalid(format!(
                    "sha256 mismatch: object {key} exceeds {expected_size} bytes"
                )));
            }
            hasher.update(&chunk);
        }
        if read != expected_size {
            return Err(AssetError::invalid(format!(
                "sha256 mismatch: object {key} is {read} bytes, expected {expected_size}"
            )));
        }
        let actual = hex_encode(&hasher.finalize());
        let expected = crate::ids::parse_sha256(expected_sha256)?;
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

    fn canonical_url(&self, key: &str) -> String {
        self.object_url(key)
            .map(|(url, _, _)| url)
            .unwrap_or_else(|_| key.to_string())
    }
}

fn signed_host(parsed: &reqwest::Url) -> Result<String, AssetError> {
    let host = parsed
        .host_str()
        .ok_or_else(|| AssetError::invalid("S3 endpoint has no host"))?;
    Ok(match parsed.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    })
}

fn checksum_sha256_b64(sha256_hex: &str) -> Result<String, AssetError> {
    let digest = crate::ids::parse_sha256(sha256_hex)?;
    let mut bytes = Vec::with_capacity(32);
    for pair in digest.as_bytes().as_chunks::<2>().0 {
        let hex = std::str::from_utf8(pair).map_err(|e| AssetError::invalid(e.to_string()))?;
        bytes.push(u8::from_str_radix(hex, 16).map_err(|e| AssetError::invalid(e.to_string()))?);
    }
    use base64::Engine as _;
    Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
}

fn signing_key(secret: &str, date: &str, region: &str) -> Vec<u8> {
    let k_date = hmac_sha256(format!("AWS4{secret}").as_bytes(), date.as_bytes());
    let k_region = hmac_sha256(&k_date, region.as_bytes());
    let k_service = hmac_sha256(&k_region, b"s3");
    hmac_sha256(&k_service, b"aws4_request")
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

fn hex_sha256(bytes: &[u8]) -> String {
    hex_encode(&Sha256::digest(bytes))
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn encode_key(key: &str) -> String {
    key.split('/')
        .map(|part| uri_encode(part, true))
        .collect::<Vec<_>>()
        .join("/")
}

fn uri_encode(value: &str, encode_slash: bool) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b'/' if !encode_slash => out.push('/'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn format_amz_datetime(unix_secs: u64) -> String {
    // UTC YYYYMMDD'T'HHMMSS'Z' without chrono.
    const DAYS_BEFORE_MONTH: [u64; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    let days = unix_secs / 86400;
    let tod = unix_secs % 86400;
    let hour = tod / 3600;
    let min = (tod % 3600) / 60;
    let sec = tod % 60;
    let (year, month, day) = civil_from_days(days as i64, &DAYS_BEFORE_MONTH);
    format!("{year:04}{month:02}{day:02}T{hour:02}{min:02}{sec:02}Z")
}

fn civil_from_days(days: i64, _days_before_month: &[u64; 12]) -> (i32, u32, u32) {
    // Howard Hinnant's civil_from_days.
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y as i32, m as u32, d as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amz_datetime_formats_unix_epoch() {
        assert_eq!(format_amz_datetime(0), "19700101T000000Z");
        assert_eq!(format_amz_datetime(1_700_000_000), "20231114T221320Z");
    }

    #[test]
    fn presign_includes_sigv4_query_fields() {
        let store = S3CompatibleStore::new(S3Config {
            endpoint: "https://example.r2.cloudflarestorage.com".into(),
            region: "auto".into(),
            bucket: "assets".into(),
            access_key: "AKID".into(),
            secret_key: "SECRET".into(),
            path_style: true,
        })
        .unwrap();
        let signed = store
            .presign("PUT", "assets/abc", Duration::from_secs(60), Vec::new())
            .unwrap();
        assert!(signed.url.contains("X-Amz-Algorithm=AWS4-HMAC-SHA256"));
        assert!(signed.url.contains("X-Amz-Signature="));
        assert!(signed.url.contains("/assets/assets/abc"));
        assert_eq!(signed.method, "PUT");
    }

    #[test]
    fn path_style_preserves_endpoint_port() {
        let store = S3CompatibleStore::new(S3Config {
            endpoint: "http://localhost:9000".into(),
            region: "us-east-1".into(),
            bucket: "assets".into(),
            access_key: "AKID".into(),
            secret_key: "SECRET".into(),
            path_style: true,
        })
        .unwrap();
        let (url, host, _) = store.object_url("assets/abc").unwrap();
        assert_eq!(host, "localhost:9000");
        assert!(url.starts_with("http://localhost:9000/assets/assets/abc"));
        assert_eq!(
            store.canonical_url("assets/abc"),
            "http://localhost:9000/assets/assets/abc"
        );
    }
}
