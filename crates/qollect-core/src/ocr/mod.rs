use serde::{Deserialize, Serialize};
use thiserror::Error;

pub mod native;
pub mod provider;
pub mod service;

pub use service::OcrService;

#[derive(Debug, Error)]
pub enum OcrError {
    #[error("Invalid configuration: {0}")]
    ConfigError(String),
    #[error("Image processing error: {0}")]
    ImageError(String),
    #[error("OCR engine error: {0}")]
    EngineError(String),
    #[error("IO error: {0}")]
    IoError(#[from] std::io::Error),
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
    #[serde(default = "default_ocr_language")]
    pub language: String,
    #[serde(default = "default_true")]
    pub auto_ocr: bool,
}

impl Default for OcrConfig {
    fn default() -> Self {
        Self {
            enabled: true,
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

    let cfg_for_init = config.clone();
    let created = tokio::task::spawn_blocking(move || OcrService::new(cfg_for_init))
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
        assert_eq!(parsed.language, "chi_sim+eng");
    }
}
