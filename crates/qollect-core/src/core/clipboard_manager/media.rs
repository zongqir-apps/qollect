use super::{ClipboardManager, IMAGE_PATH_KEYS};
use crate::core::models::ClipboardItem;
use std::path::{Path, PathBuf};

pub(super) struct DecodedImageFile {
    pub(super) content_hash: String,
    pub(super) decoded: image::DynamicImage,
}

impl ClipboardManager {
    /// Resolve and canonicalize an image path strictly within `self.image_dir`
    /// (blocking UNC shares, path traversal, and symlinks escaping the managed image folder).
    pub(super) fn resolve_managed_image_path(&self, raw_path: &str) -> Result<PathBuf, String> {
        let trimmed = raw_path.trim();
        if trimmed.is_empty() {
            return Err("原图路径为空".to_string());
        }
        let candidate = if Path::new(trimmed).is_absolute() {
            PathBuf::from(trimmed)
        } else {
            self.image_dir.join(trimmed)
        };
        let canonical =
            crate::core::safe_open::canonicalize_non_unc_path(&candidate.to_string_lossy())
                .map_err(|_| "原图文件不存在或路径受限".to_string())?;
        if !crate::core::safe_open::is_path_within_dir(&canonical, &self.image_dir) {
            return Err("图片路径超出受管图片目录，已安全拒绝".to_string());
        }
        if !canonical.is_file() {
            return Err("原图文件已被移动或不是有效文件".to_string());
        }
        Ok(canonical)
    }


    /// Save a timestamped copy of a clipboard image into the user's Downloads directory and return its path.
    pub fn save_image_copy_to_downloads(&self, image_path: &str) -> Result<PathBuf, String> {
        let src = self.resolve_managed_image_path(image_path)?;
        let ext = src
            .extension()
            .and_then(|e| e.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("png");
        let base_dir = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
            .map(|h| {
                let dl = h.join("Downloads");
                if dl.is_dir() { dl } else { h }
            })
            .unwrap_or_else(|| self.app_dir.clone());
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
        let dst = base_dir.join(format!("qollect-image-{stamp}.{ext}"));
        std::fs::copy(&src, &dst).map_err(|e| format!("另存图片失败: {e}"))?;
        Ok(dst)
    }


    pub(super) fn cleanup_image_files(image_dir: &Path, item_type: &str, image_paths: Option<&str>) {
        if item_type != "image" {
            return;
        }
        let remove_if_contained = |candidate: &str| {
            let trimmed = candidate.trim();
            if trimmed.is_empty() {
                return;
            }
            let raw_path = Path::new(trimmed);
            let resolved = if raw_path.is_absolute() {
                raw_path.to_path_buf()
            } else {
                image_dir.join(raw_path)
            };
            if !crate::core::safe_open::is_path_within_dir(&resolved, image_dir) {
                return;
            }
            if let Err(e) = std::fs::remove_file(&resolved) {
                if e.kind() != std::io::ErrorKind::NotFound {
                    eprintln!("[Delete] failed to delete {}: {}", trimmed, e);
                }
            }
        };
        if let Some(paths_str) = image_paths {
            if let Ok(paths) = serde_json::from_str::<serde_json::Value>(paths_str) {
                for key in &IMAGE_PATH_KEYS {
                    if let Some(p) = paths[key].as_str() {
                        remove_if_contained(p);
                    }
                }
            } else {
                // Legacy single-path format
                remove_if_contained(paths_str);
                let thumb = paths_str.replace(".png", "_thumb.png");
                remove_if_contained(&thumb);
            }
        }
    }

    /// True when both the original image and thumbnail referenced by `image_paths` still exist on disk.
    pub(super) fn are_image_files_intact(image_dir: &Path, image_paths: Option<&str>) -> bool {
        let Some(raw) = image_paths else {
            return false;
        };
        let resolve = |candidate: &str| -> Option<PathBuf> {
            let trimmed = candidate.trim();
            if trimmed.is_empty() {
                return None;
            }
            let p = Path::new(trimmed);
            let full = if p.is_absolute() {
                p.to_path_buf()
            } else {
                image_dir.join(p)
            };
            crate::core::safe_open::is_path_within_dir(&full, image_dir).then_some(full)
        };
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) {
            let orig = val.get("original").or_else(|| val.get("raw")).and_then(|v| v.as_str());
            let thumb = val.get("thumbnail").or_else(|| val.get("thumb")).and_then(|v| v.as_str());
            orig.and_then(resolve).is_some_and(|p| p.is_file())
                && thumb.and_then(resolve).is_some_and(|p| p.is_file())
        } else {
            resolve(raw).is_some_and(|p| p.is_file())
        }
    }

    /// Decode a single image file path and compute its RGBA content hash WITHOUT encoding PNG
    /// or touching disk, so duplicate hits incur zero file write/delete churn.
    pub(super) fn decode_single_image_file_for_dedupe(
        paths_str: &str,
    ) -> Result<Option<DecodedImageFile>, Box<dyn std::error::Error>> {
        let Some(path_str) = Self::single_file_path(paths_str) else {
            return Ok(None);
        };
        let Ok(canonical_source) = crate::core::safe_open::canonicalize_non_unc_path(path_str)
        else {
            return Ok(None);
        };
        let source_path = canonical_source.as_path();
        let Ok(meta) = std::fs::metadata(source_path) else {
            return Ok(None);
        };
        if !meta.is_file() || meta.len() > 50 * 1024 * 1024 {
            return Ok(None);
        }
        let extension = source_path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if !Self::is_promotable_image_extension(&extension) {
            return Ok(None);
        }
        let Some((_source_bytes, decoded)) =
            Self::read_and_decode_image_with_retry(source_path, 8, 25)
        else {
            eprintln!(
                "Skipped single image file promotion: decode failed after retries for '{}'",
                path_str
            );
            return Ok(None);
        };
        let owned_rgba;
        let rgba = match decoded.as_rgba8() {
            Some(buf) => buf,
            None => {
                owned_rgba = decoded.to_rgba8();
                &owned_rgba
            }
        };
        let content_hash =
            ClipboardItem::calculate_rgba_hash(decoded.width(), decoded.height(), rgba.as_raw());
        Ok(Some(DecodedImageFile {
            content_hash,
            decoded,
        }))
    }

    /// Encode and persist an already-decoded image (or raw PNG bytes) plus its 640px thumbnail.
    pub(super) fn persist_image_and_thumbnail(
        raw_png_bytes: Option<&[u8]>,
        decoded_opt: Option<&image::DynamicImage>,
        image_dir: &Path,
    ) -> Result<(String, String), String> {
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| format!("SystemTime error: {}", e))?
            .as_millis();
        let unique_suffix = &uuid::Uuid::new_v4().simple().to_string()[..8];
        let filename = format!("{}_{}.png", timestamp, unique_suffix);
        let thumb_filename = format!("{}_{}_thumb.png", timestamp, unique_suffix);
        let image_path = image_dir.join(&filename);
        let thumb_path = image_dir.join(&thumb_filename);

        if let Some(bytes) = raw_png_bytes {
            std::fs::write(&image_path, bytes)
                .map_err(|e| format!("Failed to save image: {}", e))?;
        } else if let Some(decoded) = decoded_opt {
            let owned_rgba;
            let rgba = match decoded.as_rgba8() {
                Some(buf) => buf,
                None => {
                    owned_rgba = decoded.to_rgba8();
                    &owned_rgba
                }
            };
            let mut normalized_png = Vec::new();
            use image::codecs::png::PngEncoder;
            use image::ImageEncoder;
            PngEncoder::new(&mut normalized_png)
                .write_image(
                    rgba.as_raw(),
                    decoded.width(),
                    decoded.height(),
                    image::ColorType::Rgba8.into(),
                )
                .map_err(|e| format!("Failed to encode promoted image as png: {}", e))?;
            std::fs::write(&image_path, &normalized_png)
                .map_err(|e| format!("Failed to save promoted image: {}", e))?;
        } else {
            return Err("No image bytes or decoded buffer available".to_string());
        }

        if let Some(img) = decoded_opt {
            let thumbnail = crate::core::thumbnail::generate_thumbnail(
                img,
                crate::core::thumbnail::DEFAULT_THUMBNAIL_MAX_DIM,
            );
            if let Err(e) = thumbnail.save(&thumb_path) {
                let _ = std::fs::copy(&image_path, &thumb_path).map_err(|ce| {
                    let _ = std::fs::remove_file(&image_path);
                    format!("Failed to save thumbnail ({}): {}", e, ce)
                })?;
            }
        } else if let Err(e) = std::fs::copy(&image_path, &thumb_path) {
            let _ = std::fs::remove_file(&image_path);
            return Err(format!("Failed to copy fallback thumbnail: {}", e));
        }

        let image_paths_json = serde_json::json!({
            "original": image_path.to_string_lossy().to_string(),
            "thumbnail": thumb_path.to_string_lossy().to_string()
        })
        .to_string();
        Ok((filename, image_paths_json))
    }

    fn single_file_path(paths_str: &str) -> Option<&str> {
        let mut iter = paths_str.lines().map(str::trim).filter(|p| !p.is_empty());
        let path = iter.next()?;
        if iter.next().is_some() {
            return None;
        }
        Some(path)
    }

    pub(super) fn is_qollect_managed_source(source_app: &str) -> bool {
        let normalized = source_app.trim().to_ascii_lowercase();
        let normalized = normalized.strip_suffix(".exe").unwrap_or(&normalized);
        if normalized.is_empty() || normalized == "unknown" {
            return false;
        }
        let compact: String = normalized
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();

        normalized.contains("qollect")
            || normalized.contains("quick input")
            || normalized.contains("quick-input")
            || normalized.contains("quick note")
            || normalized.contains("quick-note")
            || normalized.contains("快速输入")
            || normalized.contains("快速笔记")
            || normalized.contains("快速备注")
            || compact.contains("quickinput")
            || compact.contains("quicknote")
    }

    fn read_and_decode_image_with_retry(
        path: &Path,
        retries: usize,
        delay_ms: u64,
    ) -> Option<(Vec<u8>, image::DynamicImage)> {
        let total = retries.max(1);
        for attempt in 0..total {
            let within_limit = std::fs::metadata(path)
                .map(|m| m.is_file() && m.len() <= crate::core::thumbnail::MAX_SAFE_IMAGE_BYTES as u64)
                .unwrap_or(false);
            if within_limit {
                if let Ok(bytes) = std::fs::read(path) {
                    if !bytes.is_empty() {
                        if let Ok(image) = crate::core::thumbnail::decode_image_bounded_default(&bytes) {
                            return Some((bytes, image));
                        }
                    }
                }
            }

            if attempt + 1 < total {
                std::thread::sleep(std::time::Duration::from_millis(delay_ms));
            }
        }
        None
    }

    fn is_promotable_image_extension(extension: &str) -> bool {
        matches!(
            extension,
            "bmp" | "png" | "jpg" | "jpeg" | "webp" | "gif" | "tif" | "tiff"
        )
    }

}
