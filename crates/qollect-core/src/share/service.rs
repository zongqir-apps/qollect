use base64::Engine;
use serde::{Deserialize, Serialize};

use crate::share::qr_generator::generate_qr_base64;
use crate::share::ShareError;

const LOCAL_QR_TEXT_LIMIT: usize = 450;
// Relay worker enforces a 2 MB JSON payload ceiling; AES-GCM + Base64url expands ~1.34x,
// so 1.4 MB raw binary is the largest payload guaranteed to upload cleanly without HTTP 413.
const MAX_SHARE_FILE_BYTES: u64 = 1_450_000;

fn localize_share_path_error(err: String) -> ShareError {
    let msg = if err.contains("UNC") || err.contains("network") {
        "出于安全限制，禁止分享远程网络/UNC 路径文件"
    } else if err.contains("empty") {
        "文件路径为空"
    } else {
        "找不到可分享的本地文件"
    };
    ShareError::InvalidConfig(msg.into())
}

fn validate_and_read_share_file(first_path: &str) -> Result<(Vec<u8>, String), ShareError> {
    let canonical_initial = crate::core::safe_open::canonicalize_non_unc_path(first_path)
        .map_err(localize_share_path_error)?;

    // Resolve .lnk shortcuts safely on Windows and re-validate the resolved target.
    let actual_path = if let Some(target) = resolve_lnk_target(&canonical_initial) {
        let target_str = target.to_string_lossy().to_string();
        crate::core::safe_open::canonicalize_non_unc_path(&target_str)
            .map_err(localize_share_path_error)?
    } else {
        canonical_initial
    };

    if crate::core::safe_open::is_sensitive_app_data_path(&actual_path) {
        return Err(ShareError::InvalidConfig(
            "出于安全限制，禁止分享应用内部数据文件".into(),
        ));
    }

    let meta = std::fs::metadata(&actual_path)?;
    if !meta.is_file() {
        return Err(ShareError::InvalidConfig(
            "分享目标必须是普通文件（不支持直接分享文件夹）".into(),
        ));
    }
    if meta.len() > MAX_SHARE_FILE_BYTES {
        return Err(ShareError::InvalidConfig(
            "文件超过 1.4MB 加密分享大小限制".into(),
        ));
    }

    let bytes = std::fs::read(&actual_path)?;
    let filename = actual_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file")
        .to_string();
    Ok((bytes, filename))
}

/// Resolve a .lnk shortcut to its target path natively on Windows (without PowerShell).
/// Returns None if not a .lnk or resolution fails.
fn resolve_lnk_target(path: &std::path::Path) -> Option<std::path::PathBuf> {
    crate::core::safe_open::resolve_windows_shortcut_target(path)
}

const LOCAL_QR_NON_ASCII_FORCE_UPLOAD_THRESHOLD: usize = 120;

#[cfg(test)]
fn should_use_local_qr_for_text(text: &str) -> bool {
    should_use_local_qr_for_text_with_options(text, true)
}

pub fn can_fallback_to_local_qr(content_type: &str, byte_len: usize) -> bool {
    matches!(content_type, "text" | "link" | "code")
        && byte_len > 0
        && byte_len <= LOCAL_QR_TEXT_LIMIT
}

fn should_use_local_qr_for_text_with_options(
    text: &str,
    force_upload_non_ascii_text: bool,
) -> bool {
    if text.is_empty() || text.len() > LOCAL_QR_TEXT_LIMIT {
        return false;
    }
    if force_upload_non_ascii_text
        && !text.is_ascii()
        && text.len() > LOCAL_QR_NON_ASCII_FORCE_UPLOAD_THRESHOLD
    {
        return false;
    }
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ShareMethod {
    LocalQr,
    NeedUpload,
    CloudUpload,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShareResult {
    pub method: ShareMethod,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qr_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data_base64: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filename: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
}

/// Prepare item data for sharing. For short text, returns LocalQr directly.
/// For longer content, returns base64 data + filename for the frontend to upload.
pub fn prepare_share_data(
    content_type: &str,
    content: Option<&str>,
    image_bytes: Option<Vec<u8>>,
    image_ext: Option<&str>,
) -> Result<ShareResult, ShareError> {
    prepare_share_data_with_options(content_type, content, image_bytes, image_ext, true)
}

/// Prepare item data for sharing with `ShareConfig.force_upload_non_ascii_text` honored.
pub fn prepare_share_data_with_options(
    content_type: &str,
    content: Option<&str>,
    image_bytes: Option<Vec<u8>>,
    image_ext: Option<&str>,
    force_upload_non_ascii_text: bool,
) -> Result<ShareResult, ShareError> {
    match content_type {
        "text" | "link" | "code" => {
            let text = content.unwrap_or("");
            if text.is_empty() {
                return Err(ShareError::InvalidConfig("没有可分享的内容".into()));
            }
            if should_use_local_qr_for_text_with_options(text, force_upload_non_ascii_text) {
                let qr = generate_qr_base64(text)?;
                return Ok(ShareResult {
                    method: ShareMethod::LocalQr,
                    qr_code: Some(qr),
                    url: None,
                    text: Some(text.to_string()),
                    data_base64: None,
                    filename: None,
                    notice: None,
                });
            }
            if text.len() as u64 > MAX_SHARE_FILE_BYTES {
                return Err(ShareError::InvalidConfig(
                    "文本内容超过 1.4MB 加密分享大小限制".into(),
                ));
            }
            let b64 = base64::engine::general_purpose::STANDARD.encode(text.as_bytes());
            Ok(ShareResult {
                method: ShareMethod::NeedUpload,
                qr_code: None,
                url: None,
                text: None,
                data_base64: Some(b64),
                filename: Some("clipboard.txt".into()),
                notice: None,
            })
        }
        "image" => {
            let mut bytes = image_bytes
                .ok_or_else(|| ShareError::InvalidConfig("未找到可分享的图片数据".into()))?;
            let mut ext = image_ext.unwrap_or("png").to_string();
            if bytes.len() as u64 > MAX_SHARE_FILE_BYTES {
                // Downscale / JPEG-compress oversized screenshots so they fit within the 2MB relay cap.
                if let Ok(img) = crate::core::thumbnail::decode_image_bounded_default(&bytes) {
                    let resized = if img.width() > 1920 || img.height() > 1920 {
                        img.thumbnail(1920, 1920)
                    } else {
                        img
                    };
                    let mut out = std::io::Cursor::new(Vec::new());
                    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 80);
                    if resized.to_rgb8().write_with_encoder(encoder).is_ok() {
                        bytes = out.into_inner();
                        ext = "jpg".to_string();
                    }
                }
            }
            if bytes.len() as u64 > MAX_SHARE_FILE_BYTES {
                return Err(ShareError::InvalidConfig(
                    "图片压缩后仍超过 1.4MB 加密分享大小限制".into(),
                ));
            }
            let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
            Ok(ShareResult {
                method: ShareMethod::NeedUpload,
                qr_code: None,
                url: None,
                text: None,
                data_base64: Some(b64),
                filename: Some(format!("clipboard.{}", ext)),
                notice: None,
            })
        }
        "file" => {
            let paths_str = content.unwrap_or("");
            if paths_str.trim().is_empty() {
                return Err(ShareError::InvalidConfig("未找到可分享的文件路径".into()));
            }
            let file_paths: Vec<&str> = paths_str
                .lines()
                .map(|line| line.trim().trim_matches('"'))
                .filter(|line| !line.is_empty())
                .collect();
            let Some(&first_path) = file_paths.first() else {
                return Err(ShareError::InvalidConfig("文件路径为空".into()));
            };
            let (bytes, filename) = validate_and_read_share_file(first_path)?;
            let notice = if file_paths.len() > 1 {
                Some(format!(
                    "多文件分享暂仅支持首个文件（已选择「{}」，其余 {} 个文件未包含）",
                    filename,
                    file_paths.len() - 1
                ))
            } else {
                None
            };
            let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
            Ok(ShareResult {
                method: ShareMethod::NeedUpload,
                qr_code: None,
                url: None,
                text: None,
                data_base64: Some(b64),
                filename: Some(filename),
                notice,
            })
        }
        _ => Err(ShareError::InvalidConfig(format!(
            "暂不支持分享该内容类型: {}",
            content_type
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::should_use_local_qr_for_text;

    #[test]
    fn local_qr_allowed_for_text_within_limit() {
        assert!(should_use_local_qr_for_text("hello world"));
        assert!(should_use_local_qr_for_text("短中文文本"));
    }

    #[test]
    fn local_qr_rejected_when_empty_or_exceeding_limit() {
        assert!(!should_use_local_qr_for_text(""));
        let long_text = "a".repeat(500);
        assert!(!should_use_local_qr_for_text(&long_text));
    }

    #[test]
    fn force_upload_non_ascii_text_routes_dense_cjk_to_relay() {
        let short_zh = "验证码 482910";
        let dense_zh = "这是一段超过一百二十字节的中文剪贴板内容，用来验证开启强制上传非ASCII长文本开关后会自动走加密中继，避免二维码过密导致手机扫不出来。";
        assert!(super::should_use_local_qr_for_text_with_options(short_zh, true));
        assert!(super::should_use_local_qr_for_text_with_options(dense_zh, false));
        assert!(!super::should_use_local_qr_for_text_with_options(dense_zh, true));
    }

    #[test]
    fn localized_errors_and_multi_file_notice_are_returned() {
        let missing_img = super::prepare_share_data("image", None, None, None).unwrap_err();
        assert!(missing_img.to_string().contains("未找到可分享的图片数据"));

        let dir = std::env::temp_dir().join(format!("qollect_share_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir_err = super::prepare_share_data("file", Some(&dir.to_string_lossy()), None, None)
            .unwrap_err();
        assert!(dir_err.to_string().contains("分享目标必须是普通文件"));

        let f1 = dir.join("first.txt");
        let f2 = dir.join("second.txt");
        std::fs::write(&f1, b"hello").unwrap();
        std::fs::write(&f2, b"world").unwrap();
        let multi = format!("{}\n{}", f1.display(), f2.display());
        let res = super::prepare_share_data("file", Some(&multi), None, None).unwrap();
        assert_eq!(res.filename.as_deref(), Some("first.txt"));
        assert!(res
            .notice
            .as_deref()
            .is_some_and(|n| n.contains("首个文件") && n.contains("1")));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
