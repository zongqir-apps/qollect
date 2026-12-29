//! Lightweight HTTPS update manifest checker & streaming SHA-256-verified installer downloader.
//! Uses `reqwest` + `sha2` inside `qollect-core` so `qollect-gpui` remains a zero-HTTP thin shell.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::Url;

pub const DEFAULT_UPDATE_MANIFEST_URL: &str =
    "https://dl.zongqir.com/releases/latest/gpui-latest.json";

/// Unauthenticated GitHub Releases redirect endpoint (avoids `api.github.com` 403 rate limits).
pub const DEFAULT_GITHUB_LATEST_RELEASE_URL: &str =
    "https://github.com/zongqir-apps/qollector/releases/latest";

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

fn build_no_redirect_client(timeout: Duration) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("Qollect-Updater/1.4")
        .build()
        .map_err(|e| format!("创建更新 HTTP 客户端失败: {e}"))
}

/// Extract `(release_base_url, tag)` from a GitHub `/releases/tag/gpui-vX.Y.Z` redirect target.
pub fn parse_github_release_tag_from_location(location: &str) -> Result<(String, String), String> {
    let trimmed = location.trim();
    if trimmed.is_empty() {
        return Err("GitHub Releases 重定向地址为空".to_string());
    }
    let resolved = if trimmed.starts_with('/') {
        format!("https://github.com{trimmed}")
    } else {
        trimmed.to_string()
    };
    let parsed = validate_update_url(&resolved)?;
    let host = parsed
        .host_str()
        .unwrap_or_default()
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if host != "github.com" {
        return Err(format!("GitHub Releases 重定向域名异常: {host}"));
    }
    if parsed.query().is_some() || parsed.fragment().is_some() || resolved.contains('\\') {
        return Err("GitHub Releases 重定向地址包含非法查询参数或字符".to_string());
    }
    let path = parsed.path().trim_end_matches('/');
    let segments: Vec<&str> = path.split('/').collect();
    if segments.len() != 6
        || !segments[0].is_empty()
        || segments[1].is_empty()
        || segments[2].is_empty()
        || segments[3] != "releases"
        || segments[4] != "tag"
    {
        return Err(format!("无法解析 GitHub Releases 标签路径: {path}"));
    }
    let owner = segments[1];
    let repo = segments[2];
    let tag = segments[5];
    if owner.contains("..")
        || repo.contains("..")
        || tag.is_empty()
        || tag.contains("..")
        || tag.contains(['/', '\\', '?', '#'])
        || !tag.starts_with("gpui-v")
        || parse_semver_triplet(tag).is_none()
    {
        return Err(format!("非法的 GPUI Release 标签: {tag}"));
    }
    Ok((
        format!("https://github.com/{owner}/{repo}/releases"),
        tag.to_string(),
    ))
}

/// Parse standard `sha256sum` / `Get-FileHash` output and return lowercase SHA-256 for the installer.
pub fn parse_sha256sums_for_installer(
    body: &str,
    expected_installer_name: &str,
) -> Result<String, String> {
    let cleaned = body.strip_prefix('\u{feff}').unwrap_or(body);
    for raw_line in cleaned.lines() {
        let line = raw_line.trim_end_matches('\r').trim();
        if line.is_empty() {
            continue;
        }
        let Some((hash_part, rest)) = line.split_once(|c: char| c.is_ascii_whitespace()) else {
            continue;
        };
        let file_name = rest.trim_start().strip_prefix('*').unwrap_or(rest.trim_start());
        if file_name == expected_installer_name {
            return validate_sha256_hex(hash_part);
        }
    }
    Err(format!("SHA256SUMS.txt 中未找到 {expected_installer_name}"))
}

/// Build the matching GitHub Releases asset URL when a manifest points at the primary mirror.
pub fn github_installer_fallback_url(manifest: &UpdateManifest) -> Option<String> {
    let primary = validate_update_url(&manifest.url).ok()?;
    let host = primary
        .host_str()?
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if host != "dl.zongqir.com" {
        return None;
    }
    let tag = if manifest.tag.trim().is_empty() {
        format!("gpui-v{}", manifest.version.trim())
    } else {
        manifest.tag.trim().to_string()
    };
    if !tag.starts_with("gpui-v")
        || tag.contains("..")
        || tag.contains(['/', '\\', '?', '#'])
        || parse_semver_triplet(&tag).is_none()
    {
        return None;
    }
    let version = tag.strip_prefix("gpui-v")?;
    if !version
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        return None;
    }
    let candidate = format!(
        "https://github.com/zongqir-apps/qollector/releases/download/{tag}/Qollect-Setup-{version}-x64.exe"
    );
    validate_update_url(&candidate).ok().map(|u| u.to_string())
}

/// Optional primary mirror manifest URL injected at compile time for official CI releases
/// (`QOLLECT_UPDATE_MANIFEST_URL`). Source/community builds leave this unset and query
/// GitHub Releases directly with zero requests to any personal mirror domain.
pub fn configured_mirror_manifest_url() -> Option<&'static str> {
    resolve_mirror_manifest_url(option_env!("QOLLECT_UPDATE_MANIFEST_URL"))
}

pub fn resolve_mirror_manifest_url(raw: Option<&str>) -> Option<&str> {
    raw.map(str::trim).filter(|s| !s.is_empty())
}

/// Check for updates using the compile-time configured mirror manifest first (when set by
/// official CI builds) with automatic fallback to GitHub Releases redirect + `SHA256SUMS.txt`.
/// Source/community builds without `QOLLECT_UPDATE_MANIFEST_URL` query GitHub Releases directly.
pub async fn check_for_update(current_version: &str) -> Result<UpdateCheckOutcome, String> {
    let Some(mirror_url) = configured_mirror_manifest_url() else {
        return check_for_update_from_github_releases(
            current_version,
            DEFAULT_GITHUB_LATEST_RELEASE_URL,
        )
        .await;
    };
    match check_for_update_from_url(current_version, mirror_url).await {
        Ok(outcome) => Ok(outcome),
        Err(primary_err) => {
            match check_for_update_from_github_releases(
                current_version,
                DEFAULT_GITHUB_LATEST_RELEASE_URL,
            )
            .await
            {
                Ok(outcome) => Ok(outcome),
                Err(fallback_err) => Err(format!(
                    "{primary_err}; GitHub Releases 回退失败: {fallback_err}"
                )),
            }
        }
    }
}

/// Check for updates via GitHub's zero-rate-limit `/releases/latest` redirect and `SHA256SUMS.txt`.
pub async fn check_for_update_from_github_releases(
    current_version: &str,
    latest_release_url: &str,
) -> Result<UpdateCheckOutcome, String> {
    let valid_url = validate_update_url(latest_release_url)?;
    let no_redirect = build_no_redirect_client(Duration::from_secs(15))?;
    let mut resp = no_redirect
        .head(valid_url.clone())
        .send()
        .await
        .map_err(|e| format!("请求 GitHub Releases 失败: {e}"))?;
    if resp.status() == reqwest::StatusCode::METHOD_NOT_ALLOWED {
        resp = no_redirect
            .get(valid_url)
            .send()
            .await
            .map_err(|e| format!("请求 GitHub Releases 失败: {e}"))?;
    }
    if !resp.status().is_redirection() {
        return Err(format!("GitHub Releases 未返回重定向: HTTP {}", resp.status()));
    }
    let location = resp
        .headers()
        .get(reqwest::header::LOCATION)
        .ok_or_else(|| "GitHub Releases 重定向缺少 Location 头".to_string())?
        .to_str()
        .map_err(|_| "GitHub Releases Location 头编码无效".to_string())?;
    let (release_base, tag) = parse_github_release_tag_from_location(location)?;
    let version = tag.strip_prefix("gpui-v").unwrap_or(&tag).to_string();
    if !is_newer_version(current_version, &version) {
        return Ok(UpdateCheckOutcome::UpToDate {
            current: current_version.to_string(),
        });
    }

    let installer_name = format!("Qollect-Setup-{version}-x64.exe");
    let sums_url = validate_update_url(&format!("{release_base}/download/{tag}/SHA256SUMS.txt"))?;
    let client = build_update_client(Duration::from_secs(15))?;
    let sums_resp = client
        .get(sums_url)
        .header(reqwest::header::CACHE_CONTROL, "no-cache")
        .send()
        .await
        .map_err(|e| format!("下载 SHA256SUMS.txt 失败: {e}"))?;
    if !sums_resp.status().is_success() {
        return Err(format!("下载 SHA256SUMS.txt 失败: HTTP {}", sums_resp.status()));
    }
    let sums_body = crate::http_client::read_response_text_bounded(sums_resp, MAX_MANIFEST_BYTES)
        .await
        .map_err(|e| format!("读取 SHA256SUMS.txt 失败: {e}"))?;
    let sha256 = parse_sha256sums_for_installer(&sums_body, &installer_name)?;
    let installer_url =
        validate_update_url(&format!("{release_base}/download/{tag}/{installer_name}"))?
            .to_string();

    Ok(UpdateCheckOutcome::Available(UpdateManifest {
        version: version.clone(),
        tag,
        url: installer_url,
        sha256,
        notes: format!("Qollect Native GPUI v{version}"),
    }))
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
/// rename `.part` into the final `.exe`. Retries once from GitHub Releases (with identical SHA-256
/// verification) when the primary mirror fails. Deletes `.part` on any error or hash mismatch.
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

    match download_installer_from_url(
        download_url,
        &expected_sha,
        &final_path,
        &part_path,
        &mut on_progress,
    )
    .await
    {
        Ok(path) => Ok(path),
        Err(primary_err) => {
            let Some(fallback_raw) = github_installer_fallback_url(manifest)
                .filter(|u| u != &manifest.url)
            else {
                return Err(primary_err);
            };
            let fallback_url = validate_update_url(&fallback_raw)?;
            let _ = std::fs::remove_file(&part_path);
            download_installer_from_url(
                fallback_url,
                &expected_sha,
                &final_path,
                &part_path,
                &mut on_progress,
            )
            .await
            .map_err(|fallback_err| {
                format!("{primary_err}; GitHub Releases 回退失败: {fallback_err}")
            })
        }
    }
}

async fn download_installer_from_url<F>(
    download_url: Url,
    expected_sha: &str,
    final_path: &Path,
    part_path: &Path,
    on_progress: &mut F,
) -> Result<PathBuf, String>
where
    F: FnMut(DownloadProgress) + Send,
{
    let _ = std::fs::remove_file(part_path);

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
        std::fs::File::create(part_path).map_err(|e| format!("创建临时安装包失败: {e}"))?;
    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;

    use std::io::Write as _;
    while let Some(chunk) = match resp.chunk().await {
        Ok(c) => c,
        Err(e) => {
            drop(file);
            let _ = std::fs::remove_file(part_path);
            return Err(format!("下载中断: {e}"));
        }
    } {
        downloaded = downloaded.saturating_add(chunk.len() as u64);
        if downloaded > MAX_INSTALLER_DOWNLOAD_BYTES {
            drop(file);
            let _ = std::fs::remove_file(part_path);
            return Err("安装包体积超出安全上限 (120 MB)".to_string());
        }
        if let Err(e) = file.write_all(&chunk) {
            drop(file);
            let _ = std::fs::remove_file(part_path);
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
        let _ = std::fs::remove_file(part_path);
        return Err(format!("刷新安装包缓冲失败: {e}"));
    }
    drop(file);

    let actual_sha = hex::encode(hasher.finalize());
    if actual_sha != expected_sha {
        let _ = std::fs::remove_file(part_path);
        return Err(format!(
            "SHA-256 校验失败（预期 {}…，实际 {}…），已删除损坏文件",
            &expected_sha[..8],
            &actual_sha[..8]
        ));
    }

    if final_path.exists() {
        let _ = std::fs::remove_file(final_path);
    }
    std::fs::rename(part_path, final_path).map_err(|e| {
        let _ = std::fs::remove_file(part_path);
        format!("保存安装包失败: {e}")
    })?;
    Ok(final_path.to_path_buf())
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

    #[test]
    fn parses_github_release_location_and_rejects_non_gpui_or_untrusted_hosts() {
        assert_eq!(
            parse_github_release_tag_from_location(
                "https://github.com/zongqir-apps/qollector/releases/tag/gpui-v1.4.3"
            )
            .unwrap(),
            (
                "https://github.com/zongqir-apps/qollector/releases".to_string(),
                "gpui-v1.4.3".to_string(),
            )
        );
        assert_eq!(
            parse_github_release_tag_from_location(
                "/zongqir-apps/qollector/releases/tag/gpui-v1.4.3"
            )
            .unwrap(),
            (
                "https://github.com/zongqir-apps/qollector/releases".to_string(),
                "gpui-v1.4.3".to_string(),
            )
        );
        assert!(parse_github_release_tag_from_location(
            "https://github.com/zongqir-apps/qollector/releases/tag/collector-v1.0.0"
        )
        .is_err());
        assert!(parse_github_release_tag_from_location(
            "https://evil.example.com/zongqir-apps/qollector/releases/tag/gpui-v1.4.3"
        )
        .is_err());
        assert!(parse_github_release_tag_from_location(
            "https://github.com/zongqir-apps/qollector/releases/tag/gpui-v1.4.3..bad"
        )
        .is_err());
        assert!(parse_github_release_tag_from_location(
            "https://github.com/zongqir-apps/qollector/releases/tag/gpui-v1.4.3?foo=bar"
        )
        .is_err());
    }

    #[test]
    fn parses_sha256sums_lines_with_bom_crlf_and_binary_marker() {
        let valid_hash = "6f24cddb63b1ffd28071cc10c0e8c6ad298d8f11d0acb66aa9fba0f8ae5715f4";
        let body = format!(
            "\u{feff}{}  other.zip\r\n{} *Qollect-Setup-1.4.3-x64.exe\r\n",
            "0".repeat(64),
            valid_hash.to_uppercase()
        );
        assert_eq!(
            parse_sha256sums_for_installer(&body, "Qollect-Setup-1.4.3-x64.exe").unwrap(),
            valid_hash
        );
        assert!(
            parse_sha256sums_for_installer(&body, "Qollect-Setup-1.4.4-x64.exe").is_err()
        );
        assert!(parse_sha256sums_for_installer(
            "not-a-hash  Qollect-Setup-1.4.3-x64.exe\n",
            "Qollect-Setup-1.4.3-x64.exe"
        )
        .is_err());
    }

    #[test]
    fn builds_github_installer_fallback_url_only_for_primary_mirror_manifests() {
        let primary = UpdateManifest {
            version: "1.4.3".to_string(),
            tag: "gpui-v1.4.3".to_string(),
            url: "https://dl.zongqir.com/releases/gpui-v1.4.3/Qollect-Setup-1.4.3-x64.exe"
                .to_string(),
            sha256: "a".repeat(64),
            notes: String::new(),
        };
        assert_eq!(
            github_installer_fallback_url(&primary).as_deref(),
            Some(
                "https://github.com/zongqir-apps/qollector/releases/download/gpui-v1.4.3/Qollect-Setup-1.4.3-x64.exe"
            )
        );

        let gh_primary = UpdateManifest {
            url: "https://github.com/zongqir-apps/qollector/releases/download/gpui-v1.4.3/Qollect-Setup-1.4.3-x64.exe"
                .to_string(),
            ..primary.clone()
        };
        assert!(github_installer_fallback_url(&gh_primary).is_none());

        let bad_tag = UpdateManifest {
            tag: "collector-v1.0.0".to_string(),
            ..primary
        };
        assert!(github_installer_fallback_url(&bad_tag).is_none());
    }

    #[test]
    fn resolve_mirror_manifest_url_defaults_to_none_for_source_builds_and_trims_configured_url() {
        assert_eq!(resolve_mirror_manifest_url(None), None);
        assert_eq!(resolve_mirror_manifest_url(Some("")), None);
        assert_eq!(resolve_mirror_manifest_url(Some("   \t\n  ")), None);
        assert_eq!(
            resolve_mirror_manifest_url(Some(
                " https://dl.zongqir.com/releases/latest/gpui-latest.json "
            )),
            Some("https://dl.zongqir.com/releases/latest/gpui-latest.json")
        );
        if option_env!("QOLLECT_UPDATE_MANIFEST_URL")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .is_none()
        {
            assert_eq!(configured_mirror_manifest_url(), None);
        }
    }

    #[test]
    fn parses_sha256sums_with_both_installer_and_portable_zip_entries() {
        let exe_hash = "6f24cddb63b1ffd28071cc10c0e8c6ad298d8f11d0acb66aa9fba0f8ae5715f4";
        let zip_hash = "1b4f0e9851971998e732078544c96b36c3d01cedf7caa332359d6f1d83567014";
        let body = format!(
            "{exe_hash}  Qollect-Setup-1.4.7-x64.exe\n{zip_hash}  Qollect-Portable-1.4.7-x64.zip\n"
        );
        assert_eq!(
            parse_sha256sums_for_installer(&body, "Qollect-Setup-1.4.7-x64.exe").unwrap(),
            exe_hash
        );
    }
}
