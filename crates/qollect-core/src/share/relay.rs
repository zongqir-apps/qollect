//! Pure-Rust E2EE 10-minute Share Relay client backed by `ring::aead` (AES-256-GCM).
//! Zero new transitive crates: reuses `ring 0.17` already in `Cargo.lock` via `rustls`.
//! Wire-compatible with `share-worker/worker.js` WebCrypto decryption:
//! - 32-byte key (URL-safe Base64 no-pad, passed exclusively in URL `#fragment`)
//! - 12-byte random IV (URL-safe Base64 no-pad)
//! - ciphertext || 16-byte GCM tag (URL-safe Base64 no-pad)

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use parking_lot::Mutex;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use url::{Host, Url};

use crate::http_client::{
    is_blocked_metadata_domain, is_blocked_ssrf_ip, is_loopback_ip, read_response_text_bounded,
    shared_client, validate_endpoint_url,
};
use crate::share::qr_generator::generate_qr_png_bytes;
use crate::share::ShareError;

/// Worker enforces a 2 MB JSON payload ceiling; AES-GCM + Base64url expands ~1.34x,
/// so 1.45 MB raw bytes is the largest payload guaranteed to upload without HTTP 413.
pub const MAX_SHARE_PAYLOAD_BYTES: usize = 1_450_000;
const DEFAULT_RELAY_TIMEOUT_SECS: u64 = 30;
const HEALTH_TIMEOUT_SECS: u64 = 8;
const MAX_SHARE_CACHE_ENTRIES: usize = 64;
const MAX_ERROR_BODY_BYTES: usize = 300;
const SHARE_KEY_LEN: usize = 32;
const SHARE_IV_LEN: usize = 12;

#[derive(Debug, Clone)]
pub struct EncryptedSharePayload {
    pub ciphertext: String,
    pub iv: String,
    pub key_b64: String,
    pub content_type: String,
    pub filename: Option<String>,
}

#[derive(Debug, Clone)]
pub struct UploadedShareResult {
    pub download_url: String,
    pub ttl_seconds: u64,
    pub qr_png_bytes: Vec<u8>,
}

struct CachedShareEntry {
    result: UploadedShareResult,
    expires_at: Instant,
    last_used: Instant,
}

static SHARE_CACHE: LazyLock<Mutex<HashMap<String, CachedShareEntry>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Strictly validate a user-configured share relay base URL:
/// - Must be non-empty (no default personal domain fallback)
/// - Enforces `https://` (blocks remote `http://`, embedded credentials, query, fragment)
/// - Blocks `localhost`, `*.localhost`, loopback IPs, and cloud metadata / link-local IPs
pub fn validate_share_relay_url(raw: &str) -> Result<String, ShareError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ShareError::InvalidConfig(
            "Share relay URL cannot be empty".into(),
        ));
    }
    let normalized = validate_endpoint_url(trimmed, false).map_err(ShareError::InvalidConfig)?;
    let parsed = Url::parse(&normalized)
        .map_err(|_| ShareError::InvalidConfig("Invalid share relay URL".into()))?;
    match parsed.host() {
        Some(Host::Domain(domain)) => {
            let lower = domain.trim_end_matches('.').to_ascii_lowercase();
            if lower == "localhost"
                || lower.ends_with(".localhost")
                || is_blocked_metadata_domain(&lower)
            {
                return Err(ShareError::InvalidConfig(
                    "Share relay URL cannot target localhost or metadata domains".into(),
                ));
            }
        }
        Some(Host::Ipv4(v4)) => {
            let ip = IpAddr::V4(v4);
            if is_blocked_ssrf_ip(ip) || is_loopback_ip(ip) {
                return Err(ShareError::InvalidConfig(
                    "Share relay URL cannot target loopback or restricted IPs".into(),
                ));
            }
        }
        Some(Host::Ipv6(v6)) => {
            let ip = IpAddr::V6(v6);
            if is_blocked_ssrf_ip(ip) || is_loopback_ip(ip) {
                return Err(ShareError::InvalidConfig(
                    "Share relay URL cannot target loopback or restricted IPs".into(),
                ));
            }
        }
        None => {
            return Err(ShareError::InvalidConfig(
                "Share relay URL must include a host".into(),
            ));
        }
    }
    Ok(normalized)
}

/// Encrypt raw bytes with a fresh 256-bit AES-GCM key and 12-byte random IV via `ring`.
pub fn encrypt_share_payload(
    raw_bytes: &[u8],
    content_type: &str,
    filename: Option<String>,
) -> Result<EncryptedSharePayload, ShareError> {
    if raw_bytes.is_empty() {
        return Err(ShareError::InvalidConfig(
            "No content available to encrypt".into(),
        ));
    }
    if raw_bytes.len() > MAX_SHARE_PAYLOAD_BYTES {
        return Err(ShareError::InvalidConfig(format!(
            "Payload exceeds {MAX_SHARE_PAYLOAD_BYTES} bytes limit (got {} bytes)",
            raw_bytes.len()
        )));
    }
    let rng = SystemRandom::new();
    let mut key_bytes = [0u8; SHARE_KEY_LEN];
    let mut iv_bytes = [0u8; SHARE_IV_LEN];
    rng.fill(&mut key_bytes)
        .map_err(|_| ShareError::Upload("OS CSPRNG failed while generating share key".into()))?;
    rng.fill(&mut iv_bytes)
        .map_err(|_| ShareError::Upload("OS CSPRNG failed while generating share IV".into()))?;

    let unbound = UnboundKey::new(&AES_256_GCM, &key_bytes)
        .map_err(|_| ShareError::Upload("Failed to initialize AES-256-GCM key".into()))?;
    let key = LessSafeKey::new(unbound);
    let nonce = Nonce::assume_unique_for_key(iv_bytes);

    let mut in_out = raw_bytes.to_vec();
    key.seal_in_place_append_tag(nonce, Aad::empty(), &mut in_out)
        .map_err(|_| ShareError::Upload("AES-256-GCM encryption failed".into()))?;

    Ok(EncryptedSharePayload {
        ciphertext: URL_SAFE_NO_PAD.encode(&in_out),
        iv: URL_SAFE_NO_PAD.encode(iv_bytes),
        key_b64: URL_SAFE_NO_PAD.encode(key_bytes),
        content_type: content_type.to_string(),
        filename,
    })
}

/// Lookup an unexpired RAM-only cached share result (keys are never persisted to SQLite).
pub fn lookup_cached_share(cache_key: &str) -> Option<UploadedShareResult> {
    let now = Instant::now();
    let mut guard = SHARE_CACHE.lock();
    guard.retain(|_, entry| entry.expires_at > now);
    if let Some(entry) = guard.get_mut(cache_key) {
        entry.last_used = now;
        let mut res = entry.result.clone();
        res.ttl_seconds = entry
            .expires_at
            .saturating_duration_since(now)
            .as_secs()
            .max(1);
        return Some(res);
    }
    None
}

fn store_cached_share(cache_key: String, result: UploadedShareResult, ttl_seconds: u64) {
    let now = Instant::now();
    let safe_ttl = ttl_seconds.saturating_sub(30).max(30);
    let mut guard = SHARE_CACHE.lock();
    guard.retain(|_, entry| entry.expires_at > now);
    while guard.len() >= MAX_SHARE_CACHE_ENTRIES {
        if let Some(oldest_key) = guard
            .iter()
            .min_by_key(|(_, e)| e.last_used)
            .map(|(k, _)| k.clone())
        {
            guard.remove(&oldest_key);
        } else {
            break;
        }
    }
    guard.insert(
        cache_key,
        CachedShareEntry {
            result,
            expires_at: now + Duration::from_secs(safe_ttl),
            last_used: now,
        },
    );
}

/// Drop all cached share URLs and decryption keys from memory (called on Clear All Data).
pub fn clear_share_cache() {
    SHARE_CACHE.lock().clear();
}

#[derive(Serialize)]
struct RelayUploadRequest<'a> {
    ciphertext: &'a str,
    iv: &'a str,
    #[serde(rename = "type")]
    content_type: &'a str,
    filename: Option<&'a str>,
}

#[derive(Deserialize)]
struct RelayUploadResponse {
    url: Option<String>,
    ttl_seconds: Option<u64>,
}

fn apply_relay_headers(
    mut req: reqwest::RequestBuilder,
    upload_token: Option<&str>,
) -> reqwest::RequestBuilder {
    req = req.header("X-Qollect-Client", "qollect-desktop");
    if let Some(tok) = upload_token.map(str::trim).filter(|t| !t.is_empty()) {
        req = req.header("Authorization", format!("Bearer {tok}"));
    }
    req
}

/// Encrypt locally with AES-256-GCM, upload ciphertext to the user's HTTPS relay,
/// append `#<key>` locally (never sent to server), and render PNG QR bytes.
pub async fn upload_encrypted_share(
    endpoint_url: &str,
    upload_token: Option<&str>,
    cache_key: Option<&str>,
    raw_bytes: &[u8],
    content_type: &str,
    filename: Option<String>,
) -> Result<UploadedShareResult, ShareError> {
    let base = validate_share_relay_url(endpoint_url)?;
    let full_cache_key = cache_key.map(|k| format!("{base}|{k}"));
    if let Some(ref ck) = full_cache_key {
        if let Some(hit) = lookup_cached_share(ck) {
            return Ok(hit);
        }
    }

    let encrypted = encrypt_share_payload(raw_bytes, content_type, filename)?;
    let post_url = format!("{base}/api/share");
    let parsed_base = Url::parse(&base)
        .map_err(|_| ShareError::InvalidConfig("Invalid share relay URL".into()))?;

    let body = RelayUploadRequest {
        ciphertext: &encrypted.ciphertext,
        iv: &encrypted.iv,
        content_type: &encrypted.content_type,
        filename: encrypted.filename.as_deref(),
    };

    let req = apply_relay_headers(
        shared_client()
            .post(&post_url)
            .timeout(Duration::from_secs(DEFAULT_RELAY_TIMEOUT_SECS)),
        upload_token,
    )
    .json(&body);

    let resp = req
        .send()
        .await
        .map_err(|e| ShareError::Upload(format!("Share relay upload failed: {e}")))?;

    let status = resp.status();
    if !status.is_success() {
        let brief = read_response_text_bounded(resp, MAX_ERROR_BODY_BYTES)
            .await
            .unwrap_or_default();
        return Err(ShareError::Upload(match status.as_u16() {
            401 | 403 => "Relay rejected request (HTTP 401/403): check Bearer upload token".into(),
            413 => "Payload too large for relay (HTTP 413)".into(),
            429 => "Relay rate limit exceeded (HTTP 429), please retry later".into(),
            code => format!("Relay returned HTTP {code}: {}", brief.trim()),
        }));
    }

    let parsed_resp: RelayUploadResponse = resp
        .json()
        .await
        .map_err(|e| ShareError::Upload(format!("Failed to parse relay response: {e}")))?;

    let raw_return_url = parsed_resp
        .url
        .filter(|u| !u.trim().is_empty())
        .ok_or_else(|| ShareError::Upload("Relay response missing download URL".into()))?;

    let mut return_url = Url::parse(&raw_return_url)
        .map_err(|_| ShareError::Upload("Relay returned an invalid download URL".into()))?;
    if return_url.scheme() != "https" || return_url.origin() != parsed_base.origin() {
        return Err(ShareError::Upload(
            "Relay returned a mismatched origin URL (blocked for security)".into(),
        ));
    }
    return_url.set_fragment(None);

    let download_url = format!("{}#{}", return_url.as_str(), encrypted.key_b64);
    let ttl_seconds = parsed_resp.ttl_seconds.unwrap_or(600);
    let qr_png_bytes = generate_qr_png_bytes(&download_url)?;

    let result = UploadedShareResult {
        download_url,
        ttl_seconds,
        qr_png_bytes,
    };
    if let Some(ck) = full_cache_key {
        store_cached_share(ck, result.clone(), ttl_seconds);
    }
    Ok(result)
}

/// Probe `{base}/healthz` over HTTPS to verify user-configured Share Relay reachability.
pub async fn test_share_relay_health(
    endpoint_url: &str,
    upload_token: Option<&str>,
) -> Result<String, ShareError> {
    let base = validate_share_relay_url(endpoint_url)?;
    let health_url = format!("{base}/healthz");
    let resp = apply_relay_headers(
        shared_client()
            .get(&health_url)
            .timeout(Duration::from_secs(HEALTH_TIMEOUT_SECS)),
        upload_token,
    )
    .send()
    .await
    .map_err(|e| ShareError::Upload(format!("Share relay connection failed: {e}")))?;

    if !resp.status().is_success() {
        return Err(ShareError::Upload(format!(
            "Share relay health check returned HTTP {}",
            resp.status().as_u16()
        )));
    }
    Ok(base)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relay_url_validator_rejects_empty_http_localhost_and_ssrf() {
        assert!(validate_share_relay_url("").is_err());
        assert!(validate_share_relay_url("   ").is_err());
        assert_eq!(
            validate_share_relay_url("https://share.example.com/").unwrap(),
            "https://share.example.com"
        );
        assert!(validate_share_relay_url("http://share.example.com").is_err());
        assert!(validate_share_relay_url("https://localhost:8443").is_err());
        assert!(validate_share_relay_url("https://api.localhost").is_err());
        assert!(validate_share_relay_url("https://127.0.0.1").is_err());
        assert!(validate_share_relay_url("https://[::1]").is_err());
        assert!(validate_share_relay_url("https://169.254.169.254").is_err());
        assert!(validate_share_relay_url("https://metadata.google.internal").is_err());
        assert!(validate_share_relay_url("https://user:pass@share.example.com").is_err());
        assert!(validate_share_relay_url("https://share.example.com?a=1").is_err());
        assert!(validate_share_relay_url("https://share.example.com#frag").is_err());
    }

    #[test]
    fn aes_256_gcm_roundtrip_matches_webcrypto_wire_format() {
        let plaintext = "Qollect E2EE 中文测试 payload 123456".as_bytes();
        let enc = encrypt_share_payload(plaintext, "text", Some("note.txt".into())).unwrap();
        let key_bytes = URL_SAFE_NO_PAD.decode(&enc.key_b64).unwrap();
        let iv_bytes = URL_SAFE_NO_PAD.decode(&enc.iv).unwrap();
        let mut ct = URL_SAFE_NO_PAD.decode(&enc.ciphertext).unwrap();

        assert_eq!(key_bytes.len(), 32);
        assert_eq!(iv_bytes.len(), 12);
        assert_eq!(ct.len(), plaintext.len() + 16);

        let unbound = UnboundKey::new(&AES_256_GCM, &key_bytes).unwrap();
        let key = LessSafeKey::new(unbound);
        let nonce = Nonce::try_assume_unique_for_key(&iv_bytes).unwrap();
        let decrypted = key.open_in_place(nonce, Aad::empty(), &mut ct).unwrap();
        assert_eq!(decrypted, plaintext);

        assert!(encrypt_share_payload(b"", "text", None).is_err());
        let oversized = vec![0u8; MAX_SHARE_PAYLOAD_BYTES + 1];
        assert!(encrypt_share_payload(&oversized, "file", None).is_err());
    }

    #[test]
    fn ram_share_cache_hits_and_clears() {
        clear_share_cache();
        let key = format!("https://share.example.com|unit-{}", uuid::Uuid::new_v4());
        store_cached_share(
            key.clone(),
            UploadedShareResult {
                download_url: "https://share.example.com/s/abc#key".into(),
                ttl_seconds: 600,
                qr_png_bytes: vec![0x89, b'P', b'N', b'G'],
            },
            600,
        );
        let hit = lookup_cached_share(&key).expect("expected cache hit");
        assert!(hit.ttl_seconds > 500 && hit.ttl_seconds <= 570);
        clear_share_cache();
        assert!(lookup_cached_share(&key).is_none());
    }
}
