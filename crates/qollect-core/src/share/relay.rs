//! Pure-Rust E2EE Share Relay client (AES-256-GCM + HTTPS/SSRF-pinned upload + RAM-only LRU cache).
//! Wire-compatible with `https://qollect-share.zongqir.com` and legacy `src/share/{crypto,providers}.js`.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use aes_gcm::aead::{Aead, AeadCore, KeyInit, OsRng};
use aes_gcm::Aes256Gcm;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use url::{Host, Url};

use crate::http_client::{
    build_pinned_client_for_url, is_blocked_metadata_domain, is_blocked_ssrf_ip, is_loopback_ip,
};
use crate::share::qr_generator::generate_qr_png_bytes;
use crate::share::ShareError;

pub const DEFAULT_RELAY_URL: &str = "https://qollect-share.zongqir.com";
const DEFAULT_RELAY_TIMEOUT_SECS: u64 = 30;
const MAX_SHARE_CACHE_ENTRIES: usize = 100;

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

/// Strictly validate a share relay base URL:
/// - HTTPS only (no plaintext `http://`)
/// - No embedded credentials, query string, or fragment
/// - Blocks loopback, private metadata domains, unspecified/link-local/multicast IPs
pub fn validate_share_relay_url(endpoint_url: Option<&str>) -> Result<String, ShareError> {
    let raw = endpoint_url
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_RELAY_URL)
        .trim_end_matches('/');

    let parsed = Url::parse(raw)
        .map_err(|_| ShareError::InvalidConfig("分享中继 URL 格式无效".into()))?;
    if parsed.scheme() != "https" {
        return Err(ShareError::InvalidConfig(
            "分享中继必须使用 https:// 协议".into(),
        ));
    }
    if !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err(ShareError::InvalidConfig(
            "分享中继 URL 不能包含账号密码、查询参数或 # 片段".into(),
        ));
    }

    match parsed.host() {
        Some(Host::Domain(domain)) => {
            let lower = domain.trim_end_matches('.').to_ascii_lowercase();
            if lower == "localhost"
                || lower.ends_with(".localhost")
                || is_blocked_metadata_domain(&lower)
            {
                return Err(ShareError::InvalidConfig(
                    "分享中继禁止指向本机或内网元数据地址".into(),
                ));
            }
        }
        Some(Host::Ipv4(v4)) => {
            let ip = IpAddr::V4(v4);
            if is_blocked_ssrf_ip(ip) || is_loopback_ip(ip) {
                return Err(ShareError::InvalidConfig(
                    "分享中继禁止指向本机或受限 IP".into(),
                ));
            }
        }
        Some(Host::Ipv6(v6)) => {
            let ip = IpAddr::V6(v6);
            if is_blocked_ssrf_ip(ip) || is_loopback_ip(ip) {
                return Err(ShareError::InvalidConfig(
                    "分享中继禁止指向本机或受限 IP".into(),
                ));
            }
        }
        None => {
            return Err(ShareError::InvalidConfig("分享中继 URL 缺少主机名".into()));
        }
    }

    Ok(raw.to_string())
}

/// Encrypt raw bytes with a fresh 256-bit AES-GCM key and 12-byte random IV (wire-compatible with WebCrypto).
pub fn encrypt_share_payload(
    raw_bytes: &[u8],
    content_type: &str,
    filename: Option<String>,
) -> Result<EncryptedSharePayload, ShareError> {
    if raw_bytes.is_empty() {
        return Err(ShareError::InvalidConfig("没有可加密分享的内容".into()));
    }
    let key = Aes256Gcm::generate_key(OsRng);
    let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
    let cipher = Aes256Gcm::new(&key);
    let ciphertext_bytes = cipher
        .encrypt(&nonce, raw_bytes)
        .map_err(|e| ShareError::Upload(format!("AES-256-GCM 本地加密失败: {e}")))?;

    Ok(EncryptedSharePayload {
        ciphertext: URL_SAFE_NO_PAD.encode(&ciphertext_bytes),
        iv: URL_SAFE_NO_PAD.encode(nonce.as_slice()),
        key_b64: URL_SAFE_NO_PAD.encode(key.as_slice()),
        content_type: content_type.to_string(),
        filename,
    })
}

/// Lookup an unexpired in-memory cached share result (RAM only — keys are never written to SQLite).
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

/// Encrypt locally with AES-256-GCM, upload to the validated HTTPS E2EE relay, assemble
/// `${url}#${keyB64}` (key never sent to server), and generate crisp PNG QR bytes.
pub async fn upload_encrypted_share(
    endpoint_url: Option<&str>,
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
        .map_err(|_| ShareError::InvalidConfig("分享中继 URL 无效".into()))?;

    let client = build_pinned_client_for_url(
        &post_url,
        Duration::from_secs(DEFAULT_RELAY_TIMEOUT_SECS),
        Duration::from_secs(10),
        false,
    )
    .await
    .map_err(ShareError::Upload)?;

    let body = RelayUploadRequest {
        ciphertext: &encrypted.ciphertext,
        iv: &encrypted.iv,
        content_type: &encrypted.content_type,
        filename: encrypted.filename.as_deref(),
    };

    let resp = client
        .post(&post_url)
        .header("X-Qollect-Client", "qollect-desktop")
        .json(&body)
        .send()
        .await
        .map_err(|e| ShareError::Upload(format!("上传分享中继失败: {e}")))?;

    let status = resp.status();
    if !status.is_success() {
        let err_text = resp.text().await.unwrap_or_default();
        let brief: String = err_text.chars().take(160).collect();
        return Err(ShareError::Upload(format!(
            "中继服务返回 HTTP {status}: {brief}"
        )));
    }

    let parsed_resp: RelayUploadResponse = resp
        .json()
        .await
        .map_err(|e| ShareError::Upload(format!("解析中继响应失败: {e}")))?;

    let raw_return_url = parsed_resp
        .url
        .filter(|u| !u.trim().is_empty())
        .ok_or_else(|| ShareError::Upload("中继响应缺少下载链接".into()))?;

    let mut return_url = Url::parse(&raw_return_url)
        .map_err(|_| ShareError::Upload("中继返回的下载链接格式无效".into()))?;
    if return_url.scheme() != "https" || return_url.origin() != parsed_base.origin() {
        return Err(ShareError::Upload(
            "中继返回的下载链接域名不匹配（安全拦截）".into(),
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

/// Probe `{relay_url}/healthz` with HTTPS + DNS-pinned SSRF checks to verify Share Relay reachability.
pub async fn test_share_relay_health(endpoint_url: Option<&str>) -> Result<String, ShareError> {
    let base = validate_share_relay_url(endpoint_url)?;
    let health_url = format!("{base}/healthz");
    let client = build_pinned_client_for_url(
        &health_url,
        Duration::from_secs(8),
        Duration::from_secs(6),
        false,
    )
    .await
    .map_err(ShareError::Upload)?;

    let resp = client
        .get(&health_url)
        .header("X-Qollect-Client", "qollect-desktop")
        .send()
        .await
        .map_err(|e| ShareError::Upload(format!("中继连接失败: {e}")))?;

    if !resp.status().is_success() {
        return Err(ShareError::Upload(format!(
            "中继健康检查返回 HTTP {}",
            resp.status()
        )));
    }
    Ok(format!("分享中继连接正常 ({base})"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use aes_gcm::Nonce;

    #[test]
    fn relay_url_validator_enforces_https_and_blocks_ssrf() {
        assert_eq!(
            validate_share_relay_url(None).unwrap(),
            DEFAULT_RELAY_URL
        );
        assert_eq!(
            validate_share_relay_url(Some("https://share.example.com/")).unwrap(),
            "https://share.example.com"
        );
        assert!(validate_share_relay_url(Some("http://share.example.com")).is_err());
        assert!(validate_share_relay_url(Some("https://localhost:8443")).is_err());
        assert!(validate_share_relay_url(Some("https://127.0.0.1")).is_err());
        assert!(validate_share_relay_url(Some("https://169.254.169.254")).is_err());
        assert!(validate_share_relay_url(Some("https://user:pass@share.example.com")).is_err());
        assert!(validate_share_relay_url(Some("https://share.example.com?foo=1")).is_err());
    }

    #[test]
    fn encrypt_share_payload_matches_webcrypto_aes256_gcm_wire_format() {
        let plaintext = "Qollect 端到端加密分享测试 🚀".as_bytes();
        let enc = encrypt_share_payload(plaintext, "text", Some("clipboard.txt".into()))
            .expect("encrypt payload");

        let key_bytes = URL_SAFE_NO_PAD.decode(&enc.key_b64).expect("decode key");
        let iv_bytes = URL_SAFE_NO_PAD.decode(&enc.iv).expect("decode iv");
        let ct_bytes = URL_SAFE_NO_PAD
            .decode(&enc.ciphertext)
            .expect("decode ciphertext");

        assert_eq!(key_bytes.len(), 32);
        assert_eq!(iv_bytes.len(), 12);
        assert_eq!(ct_bytes.len(), plaintext.len() + 16);

        let cipher = Aes256Gcm::new_from_slice(&key_bytes).unwrap();
        let decrypted = cipher
            .decrypt(Nonce::from_slice(&iv_bytes), ct_bytes.as_slice())
            .expect("decrypt roundtrip");
        assert_eq!(decrypted, plaintext);
    }

    #[test]
    fn ram_share_cache_stores_and_retrieves_entries_with_remaining_ttl() {
        let key = format!("test-cache-{}", uuid::Uuid::new_v4());
        let sample = UploadedShareResult {
            download_url: "https://qollect-share.zongqir.com/s/abc#key".into(),
            ttl_seconds: 600,
            qr_png_bytes: vec![1, 2, 3, 4],
        };
        store_cached_share(key.clone(), sample.clone(), 600);
        let hit = lookup_cached_share(&key).expect("cache hit");
        assert_eq!(hit.download_url, sample.download_url);
        assert_eq!(hit.qr_png_bytes, sample.qr_png_bytes);
        // store_cached_share trims 30s safety buffer from 600s -> <= 570s remaining
        assert!(hit.ttl_seconds >= 1 && hit.ttl_seconds <= 570);

        // Sub-second remaining expiry must floor to at least 1s rather than 0s
        let short_key = format!("test-cache-short-{}", uuid::Uuid::new_v4());
        {
            let now = Instant::now();
            SHARE_CACHE.lock().insert(
                short_key.clone(),
                CachedShareEntry {
                    result: sample,
                    expires_at: now + Duration::from_millis(400),
                    last_used: now,
                },
            );
        }
        let short_hit = lookup_cached_share(&short_key).expect("short cache hit");
        assert_eq!(short_hit.ttl_seconds, 1);
    }
}
