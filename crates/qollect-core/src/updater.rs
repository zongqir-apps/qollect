//! Lightweight HTTPS update manifest checker & streaming SHA-256-verified installer downloader.
//! Uses `reqwest` + `sha2` inside `qollect-core` so `qollect-gpui` remains a zero-HTTP thin shell.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::Url;

pub const DEFAULT_UPDATE_MANIFEST_URL: &str =
    "https://dl.zongqir.com/releases/latest/gpui-latest.json";

/// Hard ceiling (120 MB) on downloaded Windows installer binaries.
pub const MAX_INSTALLER_DOWNLOAD_BYTES: u64 = 120 * 1024 * 1024;
const MAX_MANIFEST_BYTES: usize = 64 * 1024;

const ALLOWED_UPDATE_HOSTS: &[&str] = &[
    "dl.zongqir.com",
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateManifest {
    pub version: String,
    #[serde(default)]
    pub tag: String,
    pub url: String,
    pub sha256: String,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheckOutcome {
    UpToDate { current: String },
    Available(UpdateManifest),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DownloadProgress {
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
}

/// Strip leading `gpui-v` / `v` and compare `major.minor.patch` numerically.
pub fn parse_semver_triplet(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw
        .trim()
        .strip_prefix("gpui-v")
        .or_else(|| raw.trim().strip_prefix('v'))
        .or_else(|| raw.trim().strip_prefix('V'))
        .unwrap_or_else(|| raw.trim());
    let core = trimmed.split(['-', '+']).next()?.trim();
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    match (parse_semver_triplet(current), parse_semver_triplet(candidate)) {
        (Some(cur), Some(cand)) => cand > cur,
        _ => false,
    }
}

/// Strictly enforce HTTPS and official release host allowlist on manifest URL, download URL,
/// and every redirect hop.
pub fn validate_update_url(raw_url: &str) -> Result<Url, String> {
    let parsed = Url::parse(raw_url.trim()).map_err(|e| format!("更新地址无效: {e}"))?;
    if parsed.scheme() != "https" {
        return Err("更新地址必须使用 HTTPS".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("更新地址禁止包含凭据".to_string());
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| "更新地址缺少主机名".to_string())?
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if !ALLOWED_UPDATE_HOSTS.contains(&host.as_str()) {
        return Err(format!("拒绝从非授权域名下载更新: {host}"));
    }
    Ok(parsed)
}

fn validate_sha256_hex(raw: &str) -> Result<String, String> {
    let clean = raw.trim().to_ascii_lowercase();
    if clean.len() != 64 || !clean.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("更新清单缺少有效的 64 位 SHA-256 校验值".to_string());
    }
    Ok(clean)
}

fn build_update_client(timeout: Duration) -> Result<reqwest::Client, String> {
    let redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 5 {
            return attempt.error("更新下载重定向次数过多");
        }
        match validate_update_url(attempt.url().as_str()) {
            Ok(_) => attempt.follow(),
            Err(err) => attempt.error(err),
        }
    });
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(timeout)
        .redirect(redirect_policy)
        .user_agent("Qollect-Updater/1.2")
        .build()
        .map_err(|e| format!("创建更新 HTTP 客户端失败: {e}"))
}

/// Fetch and validate the remote `gpui-latest.json` manifest and compare against `current_version`.
pub async fn check_for_update(current_version: &str) -> Result<UpdateCheckOutcome, String> {
    check_for_update_from_url(current_version, DEFAULT_UPDATE_MANIFEST_URL).await
}

pub async fn check_for_update_from_url(
    current_version: &str,
    manifest_url: &str,
) -> Result<UpdateCheckOutcome, String> {
    let valid_url = validate_update_url(manifest_url)?;
    let client = build_update_client(Duration::from_secs(15))?;
    let resp = client
        .get(valid_url)
        .header(reqwest::header::CACHE_CONTROL, "no-cache")
        .send()
        .await
        .map_err(|e| format!("检查更新失败: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("检查更新失败: HTTP {}", resp.status()));
    }
    let body = crate::http_client::read_response_text_bounded(resp, MAX_MANIFEST_BYTES)
        .await
        .map_err(|e| format!("读取更新清单失败: {e}"))?;
    let mut manifest: UpdateManifest =
        serde_json::from_str(&body).map_err(|e| format!("解析更新清单失败: {e}"))?;
    validate_update_url(&manifest.url)?;
    manifest.sha256 = validate_sha256_hex(&manifest.sha256)?;
    if is_newer_version(current_version, &manifest.version) {
        Ok(UpdateCheckOutcome::Available(manifest))
    } else {
        Ok(UpdateCheckOutcome::UpToDate {
            current: current_version.to_string(),
        })
    }
}

/// Stream-download the installer into `dest_dir`, verify SHA-256 incrementally, and atomically
/// rename `.part` into the final `.exe`. Deletes the `.part` file on any error or hash mismatch.
pub async fn download_and_verify_installer<F>(
    manifest: &UpdateManifest,
    dest_dir: &Path,
    mut on_progress: F,
) -> Result<PathBuf, String>
where
    F: FnMut(DownloadProgress) + Send,
{
    let download_url = validate_update_url(&manifest.url)?;
    let expected_sha = validate_sha256_hex(&manifest.sha256)?;
    std::fs::create_dir_all(dest_dir).map_err(|e| format!("创建更新目录失败: {e}"))?;

    let safe_ver: String = manifest
        .version
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect();
    let final_name = format!(
        "Qollect-Setup-{}-x64.exe",
        if safe_ver.is_empty() { "latest" } else { &safe_ver }
    );
    let final_path = dest_dir.join(&final_name);
    let part_path = dest_dir.join(format!("{final_name}.part"));
    let _ = std::fs::remove_file(&part_path);

    let client = build_update_client(Duration::from_secs(300))?;
    let mut resp = client
        .get(download_url)
        .send()
        .await
        .map_err(|e| format!("下载安装包失败: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("下载安装包失败: HTTP {}", resp.status()));
    }

    let total_bytes = resp.content_length();
    if let Some(total) = total_bytes {
        if total > MAX_INSTALLER_DOWNLOAD_BYTES {
            return Err("安装包体积超出安全上限 (120 MB)".to_string());
        }
    }

    let mut file =
        std::fs::File::create(&part_path).map_err(|e| format!("创建临时安装包失败: {e}"))?;
    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;

    use std::io::Write as _;
    while let Some(chunk) = match resp.chunk().await {
        Ok(c) => c,
        Err(e) => {
            drop(file);
            let _ = std::fs::remove_file(&part_path);
            return Err(format!("下载中断: {e}"));
        }
    } {
        downloaded = downloaded.saturating_add(chunk.len() as u64);
        if downloaded > MAX_INSTALLER_DOWNLOAD_BYTES {
            drop(file);
            let _ = std::fs::remove_file(&part_path);
            return Err("安装包体积超出安全上限 (120 MB)".to_string());
        }
        if let Err(e) = file.write_all(&chunk) {
            drop(file);
            let _ = std::fs::remove_file(&part_path);
            return Err(format!("写入安装包失败: {e}"));
        }
        hasher.update(&chunk);
        on_progress(DownloadProgress {
            downloaded_bytes: downloaded,
            total_bytes,
        });
    }

    if let Err(e) = file.flush() {
        drop(file);
        let _ = std::fs::remove_file(&part_path);
        return Err(format!("刷新安装包缓冲失败: {e}"));
    }
    drop(file);

    let actual_sha = hex::encode(hasher.finalize());
    if actual_sha != expected_sha {
        let _ = std::fs::remove_file(&part_path);
        return Err(format!(
            "SHA-256 校验失败（预期 {}…，实际 {}…），已删除损坏文件",
            &expected_sha[..8],
            &actual_sha[..8]
        ));
    }

    if final_path.exists() {
        let _ = std::fs::remove_file(&final_path);
    }
    std::fs::rename(&part_path, &final_path).map_err(|e| {
        let _ = std::fs::remove_file(&part_path);
        format!("保存安装包失败: {e}")
    })?;
    Ok(final_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_handles_prefixes_and_numeric_order() {
        assert!(is_newer_version("1.1.8", "1.2.0"));
        assert!(is_newer_version("1.2.0", "gpui-v1.10.0"));
        assert!(is_newer_version("v0.8.4", "1.2.0"));
        assert!(!is_newer_version("1.2.0", "1.2.0"));
        assert!(!is_newer_version("1.2.1", "1.2.0"));
        assert!(!is_newer_version("1.2.0", "invalid"));
    }

    #[test]
    fn update_url_allowlist_enforces_https_and_official_hosts() {
        assert!(validate_update_url(DEFAULT_UPDATE_MANIFEST_URL).is_ok());
        assert!(validate_update_url(
            "https://github.com/zongqir-apps/qollector/releases/download/gpui-v1.2.0/Qollect-Setup-1.2.0-x64.exe"
        )
        .is_ok());
        assert!(validate_update_url("http://dl.zongqir.com/releases/latest/gpui-latest.json").is_err());
        assert!(validate_update_url("https://evil.example.com/Qollect.exe").is_err());
        assert!(validate_update_url("https://user:pass@dl.zongqir.com/x.json").is_err());
    }

    #[test]
    fn validates_sha256_hex_format_strictly() {
        let ok = "a".repeat(64);
        assert_eq!(validate_sha256_hex(&ok.to_uppercase()).unwrap(), ok);
        assert!(validate_sha256_hex("deadbeef").is_err());
        assert!(validate_sha256_hex(&"z".repeat(64)).is_err());
    }
}
