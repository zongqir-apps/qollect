pub mod config;
pub mod qr_generator;
pub mod relay;

pub use config::{ShareRelayConfig, MASKED_SHARE_TOKEN};
pub use qr_generator::generate_qr_png_bytes;
pub use relay::{
    clear_share_cache, encrypt_share_payload, lookup_cached_share, test_share_relay_health,
    upload_encrypted_share, validate_share_relay_url, UploadedShareResult, MAX_SHARE_PAYLOAD_BYTES,
};

use std::path::{Path, PathBuf};

use crate::core::models::ClipboardItem;
use crate::core::safe_open;

pub const LOCAL_QR_TEXT_LIMIT: usize = 450;

#[derive(Debug, thiserror::Error)]
pub enum ShareError {
    #[error("QR generation failed: {0}")]
    QrGeneration(String),

    #[error("Upload failed: {0}")]
    Upload(String),

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Invalid config: {0}")]
    InvalidConfig(String),
}

#[derive(Debug, Clone)]
pub struct SharePayloadData {
    pub raw_bytes: Vec<u8>,
    pub content_type: String,
    pub filename: Option<String>,
}

/// Prepare a purely offline QR PNG for short text, links, or code snippets.
pub fn prepare_offline_qr(
    content_type: &str,
    content: Option<&str>,
) -> Result<(Vec<u8>, String), ShareError> {
    if !matches!(content_type, "text" | "link" | "code") {
        return Err(ShareError::InvalidConfig(
            "Offline QR supports text, links, or code only".into(),
        ));
    }
    let text = content.unwrap_or("").trim();
    if text.is_empty() {
        return Err(ShareError::InvalidConfig(
            "No content available to generate a QR code".into(),
        ));
    }
    if text.len() > LOCAL_QR_TEXT_LIMIT {
        return Err(ShareError::InvalidConfig(format!(
            "Text exceeds the {LOCAL_QR_TEXT_LIMIT}-byte offline QR limit ({} bytes)",
            text.len()
        )));
    }
    let png_bytes = generate_qr_png_bytes(text)?;
    Ok((png_bytes, text.to_string()))
}

fn extract_first_image_path(image_paths_json: Option<&str>, image_dir: &Path) -> Option<PathBuf> {
    let raw = image_paths_json?.trim();
    if raw.is_empty() {
        return None;
    }
    let resolve = |s: &str| {
        let pb = PathBuf::from(s);
        if pb.is_absolute() { pb } else { image_dir.join(pb) }
    };
    if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(raw) {
        for key in ["original", "raw", "thumbnail", "thumb"] {
            if let Some(p) = parsed.get(key).and_then(|v| v.as_str()) {
                let trimmed = p.trim();
                if !trimmed.is_empty() {
                    return Some(resolve(trimmed));
                }
            }
        }
        return None;
    }
    Some(resolve(raw))
}

fn compress_image_for_share(raw_bytes: &[u8], orig_name: Option<String>) -> Result<(Vec<u8>, Option<String>), ShareError> {
    let img = crate::core::thumbnail::decode_image_bounded_default(raw_bytes)
        .map_err(|e| ShareError::InvalidConfig(format!("Failed to decode image for compression: {e}")))?;
    let jpeg_name = orig_name.map(|n| {
        let stem = Path::new(&n).file_stem().and_then(|s| s.to_str()).unwrap_or("clipboard");
        format!("{stem}.jpg")
    }).or_else(|| Some("clipboard.jpg".to_string()));
    for (max_dim, quality) in [(2048u32, 85u8), (1600u32, 75u8)] {
        let scaled = if img.width() > max_dim || img.height() > max_dim {
            crate::core::thumbnail::generate_thumbnail(&img, max_dim)
        } else {
            img.clone()
        };
        let mut buf = Vec::new();
        let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, quality);
        encoder.encode_image(&scaled.to_rgb8())
            .map_err(|e| ShareError::InvalidConfig(format!("Failed to JPEG-compress image: {e}")))?;
        if buf.len() <= MAX_SHARE_PAYLOAD_BYTES {
            return Ok((buf, jpeg_name));
        }
    }
    Err(ShareError::InvalidConfig("Image still exceeds 1.45 MB after compression".into()))
}

/// Validate and load shareable payload bytes for text (>450B), managed images, or local files.
/// Blocks UNC paths, path traversal outside `image_dir`, sensitive app-data files, directories,
/// and payloads larger than `MAX_SHARE_PAYLOAD_BYTES`.
pub fn read_share_payload_for_item(
    item: &ClipboardItem,
    image_dir: &Path,
) -> Result<SharePayloadData, ShareError> {
    match item.type_.as_str() {
        "text" | "link" | "code" => {
            let text = item.content.as_deref().unwrap_or("").trim();
            if text.is_empty() {
                return Err(ShareError::InvalidConfig(
                    "No content available to share".into(),
                ));
            }
            if text.len() > MAX_SHARE_PAYLOAD_BYTES {
                return Err(ShareError::InvalidConfig(format!(
                    "Text exceeds {MAX_SHARE_PAYLOAD_BYTES} bytes encrypted share limit"
                )));
            }
            Ok(SharePayloadData {
                raw_bytes: text.as_bytes().to_vec(),
                content_type: "text".to_string(),
                filename: None,
            })
        }
        "image" => {
            let candidate = extract_first_image_path(item.image_paths.as_deref(), image_dir)
                .ok_or_else(|| ShareError::InvalidConfig("Image file path not found".into()))?;
            let canonical = safe_open::canonicalize_non_unc_path(&candidate.to_string_lossy())
                .map_err(ShareError::InvalidConfig)?;
            if !safe_open::is_path_within_dir(&canonical, image_dir) {
                return Err(ShareError::InvalidConfig(
                    "Image path is outside the managed directory".into(),
                ));
            }
            let meta = std::fs::metadata(&canonical)?;
            if !meta.is_file() {
                return Err(ShareError::InvalidConfig("Image target is not a file".into()));
            }
            let raw_bytes = std::fs::read(&canonical)?;
            let orig_name = canonical
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_string)
                .or_else(|| Some("clipboard.png".to_string()));
            let (raw_bytes, filename) = if raw_bytes.len() <= MAX_SHARE_PAYLOAD_BYTES {
                (raw_bytes, orig_name)
            } else {
                compress_image_for_share(&raw_bytes, orig_name)?
            };
            Ok(SharePayloadData {
                raw_bytes,
                content_type: "image".to_string(),
                filename,
            })
        }
        "file" => {
            let first = item
                .content
                .as_deref()
                .unwrap_or("")
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .map(|l| l.trim_matches('"'))
                .ok_or_else(|| ShareError::InvalidConfig("File path is empty".into()))?;
            let canonical = safe_open::canonicalize_non_unc_path(first)
                .map_err(ShareError::InvalidConfig)?;
            if safe_open::is_sensitive_app_data_path(&canonical) {
                return Err(ShareError::InvalidConfig(
                    "Sharing internal app data files is blocked for security".into(),
                ));
            }
            let meta = std::fs::metadata(&canonical)?;
            if !meta.is_file() {
                return Err(ShareError::InvalidConfig(
                    "Share target must be a regular file (folders are not supported)".into(),
                ));
            }
            if meta.len() > MAX_SHARE_PAYLOAD_BYTES as u64 {
                return Err(ShareError::InvalidConfig(
                    "File exceeds 1.45 MB encrypted share limit".into(),
                ));
            }
            let raw_bytes = std::fs::read(&canonical)?;
            let filename = canonical
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_string)
                .or_else(|| Some("file".to_string()));
            Ok(SharePayloadData {
                raw_bytes,
                content_type: "file".to_string(),
                filename,
            })
        }
        other => Err(ShareError::InvalidConfig(format!(
            "Unsupported share item type: {other}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::models::WindowMetadata;

    fn dummy_meta() -> WindowMetadata {
        WindowMetadata {
            source_app: "test".into(),
            window_title: "test".into(),
            source_url: None,
            is_self: false,
        }
    }

    #[test]
    fn generates_offline_qr_for_short_text_and_rejects_oversized_or_media() {
        let (png, text) = prepare_offline_qr("text", Some("hello qollect")).unwrap();
        assert_eq!(text, "hello qollect");
        assert!(png.starts_with(b"\x89PNG"));

        assert!(prepare_offline_qr("image", Some("ignored")).is_err());
        assert!(prepare_offline_qr("file", Some("/tmp/a.txt")).is_err());
        assert!(prepare_offline_qr("text", Some("   ")).is_err());

        let too_long = "a".repeat(LOCAL_QR_TEXT_LIMIT + 1);
        assert!(prepare_offline_qr("text", Some(&too_long)).is_err());
    }

    #[test]
    fn reads_share_payloads_with_directory_and_size_guards() {
        let root = std::env::temp_dir().join(format!("qollect-share-test-{}", uuid::Uuid::new_v4()));
        let img_dir = root.join("images");
        std::fs::create_dir_all(&img_dir).unwrap();

        let long_text = "x".repeat(900);
        let text_item = ClipboardItem::new_text(long_text.clone(), dummy_meta());
        let p = read_share_payload_for_item(&text_item, &img_dir).unwrap();
        assert_eq!(p.content_type, "text");
        assert_eq!(p.raw_bytes, long_text.as_bytes());

        // Managed image inside image_dir succeeds
        let ok_img = img_dir.join("shot.png");
        std::fs::write(&ok_img, b"\x89PNGfake").unwrap();
        let mut img_item = ClipboardItem::new_text(String::new(), dummy_meta());
        img_item.type_ = "image".into();
        img_item.image_paths = Some(serde_json::json!({ "original": "shot.png" }).to_string());
        let p_img = read_share_payload_for_item(&img_item, &img_dir).unwrap();
        assert_eq!(p_img.content_type, "image");
        assert_eq!(p_img.filename.as_deref(), Some("shot.png"));

        // Path traversal outside image_dir fails
        let outside = root.join("secret.png");
        std::fs::write(&outside, b"secret").unwrap();
        img_item.image_paths =
            Some(serde_json::json!({ "original": outside.to_string_lossy() }).to_string());
        assert!(read_share_payload_for_item(&img_item, &img_dir).is_err());

        // Raw non-JSON image_paths fallback succeeds
        img_item.image_paths = Some("shot.png".to_string());
        let p_raw = read_share_payload_for_item(&img_item, &img_dir).unwrap();
        assert_eq!(p_raw.filename.as_deref(), Some("shot.png"));

        // Oversized (>1.45 MB) PNG image auto-compresses to JPEG <= MAX_SHARE_PAYLOAD_BYTES
        let mut noisy = image::RgbImage::new(1200, 900);
        for (x, y, px) in noisy.enumerate_pixels_mut() {
            let v = ((x.wrapping_mul(2654435761) ^ y.wrapping_mul(40503)) & 0xFF) as u8;
            *px = image::Rgb([v, v.wrapping_mul(3), v.wrapping_mul(7)]);
        }
        let big_img = img_dir.join("big_shot.png");
        image::DynamicImage::ImageRgb8(noisy).save_with_format(&big_img, image::ImageFormat::Png).unwrap();
        assert!(std::fs::metadata(&big_img).unwrap().len() > MAX_SHARE_PAYLOAD_BYTES as u64);
        img_item.image_paths = Some(serde_json::json!({ "original": "big_shot.png" }).to_string());
        let p_comp = read_share_payload_for_item(&img_item, &img_dir).unwrap();
        assert_eq!(p_comp.content_type, "image");
        assert!(p_comp.raw_bytes.len() <= MAX_SHARE_PAYLOAD_BYTES);
        assert!(p_comp.filename.as_deref().is_some_and(|n| n.ends_with(".jpg")));

        // Regular file succeeds, directory fails, oversized fails
        let ok_file = root.join("note.txt");
        std::fs::write(&ok_file, b"hello file").unwrap();
        let mut file_item = ClipboardItem::new_text(ok_file.to_string_lossy().into(), dummy_meta());
        file_item.type_ = "file".into();
        let p_file = read_share_payload_for_item(&file_item, &img_dir).unwrap();
        assert_eq!(p_file.content_type, "file");
        assert_eq!(p_file.filename.as_deref(), Some("note.txt"));

        file_item.content = Some(root.to_string_lossy().into());
        assert!(read_share_payload_for_item(&file_item, &img_dir).is_err());

        let big_file = root.join("big.bin");
        std::fs::write(&big_file, vec![0u8; MAX_SHARE_PAYLOAD_BYTES + 1]).unwrap();
        file_item.content = Some(big_file.to_string_lossy().into());
        assert!(read_share_payload_for_item(&file_item, &img_dir).is_err());

        let _ = std::fs::remove_dir_all(&root);
    }
}
