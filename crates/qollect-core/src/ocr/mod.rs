use serde::{Deserialize, Serialize};
use thiserror::Error;

pub mod ai_vision;
pub mod native;
pub mod provider;
pub mod service;

pub use service::OcrService;

#[derive(Debug, Error)]
pub enum OcrError {
    #[error("HTTP request failed: {0}")]
    RequestError(#[from] reqwest::Error),
    #[error("API error: {0}")]
    ApiError(String),
    #[error("Invalid configuration: {0}")]
    ConfigError(String),
    #[error("Image processing error: {0}")]
    ImageError(String),
    #[error("OCR engine error: {0}")]
    EngineError(String),
    #[error("IO error: {0}")]
    IoError(#[from] std::io::Error),
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum OcrEngineMode {
    #[default]
    Native,
    AiVision,
}

fn default_true() -> bool {
    true
}

fn default_ocr_language() -> String {
    "chi_sim+eng".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub engine: OcrEngineMode,
    #[serde(default)]
    pub ai_vision_base_url: Option<String>,
    #[serde(default)]
    pub ai_vision_api_key: Option<String>,
    #[serde(default)]
    pub ai_vision_model: Option<String>,
    #[serde(default = "default_ocr_language")]
    pub language: String,
    #[serde(default = "default_true")]
    pub auto_ocr: bool,
}

impl Default for OcrConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            engine: OcrEngineMode::Native,
            ai_vision_base_url: None,
            ai_vision_api_key: None,
            ai_vision_model: None,
            language: default_ocr_language(),
            auto_ocr: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrResult {
    pub text: String,
    pub confidence: Option<f32>,
    pub language: Option<String>,
    pub provider: String,
}

impl OcrResult {
    pub fn new(text: String, provider: String) -> Self {
        Self {
            text,
            confidence: None,
            language: None,
            provider,
        }
    }
}

/// Lazily initialize the shared `OcrService` on first actual OCR demand (auto-OCR or manual
/// recognition) so app startup never eagerly loads platform OCR runtimes into RAM.
pub async fn ensure_ocr_service_ready(
    service_slot: &std::sync::Arc<parking_lot::Mutex<Option<OcrService>>>,
    config_repo: &crate::repository::config_repo::ConfigRepository,
    ai_config_slot: &std::sync::Arc<parking_lot::Mutex<crate::ai::AIConfig>>,
    require_auto_ocr: bool,
) -> Result<Option<OcrService>, String> {
    if let Some(existing) = service_slot.lock().clone() {
        let cfg = existing.get_config();
        if !cfg.enabled || (require_auto_ocr && !cfg.auto_ocr) {
            return Ok(None);
        }
        return Ok(Some(existing));
    }

    let config = config_repo
        .load_ocr_config()
        .await
        .map_err(|e| format!("Failed to load OCR config: {}", e))?
        .unwrap_or_default();

    if !config.enabled || (require_auto_ocr && !config.auto_ocr) {
        return Ok(None);
    }

    let mut ai_cfg = ai_config_slot.lock().clone();
    let needs_ai_fallback = config.engine == OcrEngineMode::AiVision
        && (config.ai_vision_api_key.as_deref().map(str::trim).unwrap_or("").is_empty()
            || config.ai_vision_base_url.as_deref().map(str::trim).unwrap_or("").is_empty());
    if needs_ai_fallback && ai_cfg.get_current_api_key().trim().is_empty() {
        if let Ok(Some(loaded)) = config_repo.load_ai_config().await {
            ai_cfg = loaded;
        }
    }

    let cfg_for_init = config.clone();
    let created = tokio::task::spawn_blocking(move || {
        OcrService::new_with_ai(cfg_for_init, Some(&ai_cfg))
    })
    .await
    .map_err(|e| format!("OCR initialization task failed: {}", e))?
    .map_err(|e| format!("Failed to initialize OCR service: {}", e))?;

    let mut guard = service_slot.lock();
    if let Some(existing) = guard.as_ref() {
        let cfg = existing.get_config();
        if !cfg.enabled || (require_auto_ocr && !cfg.auto_ocr) {
            return Ok(None);
        }
        return Ok(Some(existing.clone()));
    }
    *guard = Some(created.clone());
    Ok(Some(created))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_cloud_ocr_config_deserializes_to_native() {
        let json = r#"{
            "enabled": true,
            "current_provider": "SiliconFlow",
            "credentials": {
                "siliconflow": { "api_key": "sk-old", "model": "Qwen/Qwen3-VL" }
            },
            "language": "chi_sim+eng",
            "auto_ocr": false
        }"#;
        let parsed: OcrConfig = serde_json::from_str(json).expect("deserialize legacy OcrConfig");
        assert!(parsed.enabled);
        assert!(!parsed.auto_ocr);
        assert_eq!(parsed.engine, OcrEngineMode::Native);
        assert_eq!(parsed.language, "chi_sim+eng");
    }

    #[test]
    fn ai_vision_ocr_config_roundtrips_and_requires_ai_api_key() {
        let cfg = OcrConfig {
            enabled: true,
            engine: OcrEngineMode::AiVision,
            ai_vision_base_url: None,
            ai_vision_api_key: None,
            ai_vision_model: Some("Qwen/Qwen3-VL-32B-Instruct".to_string()),
            language: "chi_sim+eng".to_string(),
            auto_ocr: true,
        };
        let raw = serde_json::to_string(&cfg).expect("serialize");
        let parsed: OcrConfig = serde_json::from_str(&raw).expect("deserialize");
        assert_eq!(parsed.engine, OcrEngineMode::AiVision);
        assert_eq!(
            parsed.ai_vision_model.as_deref(),
            Some("Qwen/Qwen3-VL-32B-Instruct")
        );

        let empty_ai = crate::ai::AIConfig::default();
        assert!(OcrService::new_with_ai(cfg.clone(), Some(&empty_ai)).is_err());

        let mut valid_ai = crate::ai::AIConfig::default();
        valid_ai.set_current_credentials("sk-test".to_string(), "gpt-4o-mini".to_string());
        let svc = OcrService::new_with_ai(cfg, Some(&valid_ai)).expect("build ai vision svc");
        assert_eq!(svc.provider_name(), "AI 视觉 (Qwen/Qwen3-VL-32B-Instruct)");

        // Standalone AI Vision OCR works even when main AI config has no API key
        let standalone = OcrConfig {
            enabled: true,
            engine: OcrEngineMode::AiVision,
            ai_vision_base_url: Some("https://api.siliconflow.cn/v1".to_string()),
            ai_vision_api_key: Some("sk-ocr-only".to_string()),
            ai_vision_model: Some("Qwen/Qwen3-VL-32B-Instruct".to_string()),
            language: "chi_sim+eng".to_string(),
            auto_ocr: true,
        };
        let svc2 = OcrService::new_with_ai(standalone, Some(&empty_ai)).expect("standalone ai vision svc");
        assert_eq!(svc2.provider_name(), "AI 视觉 (Qwen/Qwen3-VL-32B-Instruct)");
    }

    #[test]
    fn preprocess_image_for_vlm_encodes_png_to_jpeg_base64() {
        let img = image::RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 255]));
        let mut png_bytes = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png)
            .expect("encode png");
        let b64 = ai_vision::preprocess_image_for_vlm(&png_bytes).expect("preprocess");
        assert!(!b64.is_empty());
        assert!(b64.starts_with("/9j/"));
    }
}
