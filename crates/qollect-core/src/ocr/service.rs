use super::ai_vision::AiVisionOcr;
use super::native::NativeOcr;
use super::{provider::OcrProvider, OcrConfig, OcrEngineMode, OcrError, OcrResult};
use crate::ai::AIConfig;
use std::sync::Arc;

/// OCR service supporting offline native OS OCR and OpenAI-compatible AI Vision OCR.
#[derive(Clone)]
pub struct OcrService {
    config: OcrConfig,
    provider: Arc<dyn OcrProvider>,
}

impl OcrService {
    pub fn new(config: OcrConfig) -> Result<Self, OcrError> {
        Self::new_with_ai(config, None)
    }

    pub fn new_with_ai(config: OcrConfig, ai_config: Option<&AIConfig>) -> Result<Self, OcrError> {
        let provider: Arc<dyn OcrProvider> = match config.engine {
            OcrEngineMode::Native => Arc::new(NativeOcr::new()),
            OcrEngineMode::AiVision => {
                let ai = ai_config.ok_or_else(|| {
                    OcrError::ConfigError("请先在上方 AI 配置中填入 API Key".to_string())
                })?;
                let model = config
                    .ai_vision_model
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .unwrap_or_else(|| ai.get_current_model());
                let label = format!("AI 视觉 ({model})");
                Arc::new(AiVisionOcr::new(
                    ai.get_current_api_key(),
                    ai.current_provider.base_url().to_string(),
                    model,
                    label,
                )?)
            }
        };
        Ok(Self::with_provider(config, provider))
    }

    pub fn with_provider(config: OcrConfig, provider: Arc<dyn OcrProvider>) -> Self {
        Self { config, provider }
    }

    pub async fn recognize(&self, image_path: &str) -> Result<OcrResult, OcrError> {
        if !self.config.enabled {
            return Err(OcrError::ConfigError("OCR is disabled".to_string()));
        }

        if !self.provider.is_available().await {
            return Err(OcrError::ConfigError(format!(
                "OCR provider '{}' is not available",
                self.provider.provider_name()
            )));
        }

        self.provider.recognize(image_path).await
    }

    pub async fn recognize_bytes(&self, image_data: &[u8]) -> Result<OcrResult, OcrError> {
        if !self.config.enabled {
            return Err(OcrError::ConfigError("OCR is disabled".to_string()));
        }

        if !self.provider.is_available().await {
            return Err(OcrError::ConfigError(format!(
                "OCR provider '{}' is not available",
                self.provider.provider_name()
            )));
        }

        self.provider.recognize_bytes(image_data).await
    }

    pub fn get_config(&self) -> &OcrConfig {
        &self.config
    }

    pub fn provider_name(&self) -> &str {
        self.provider.provider_name()
    }

    pub async fn is_available(&self) -> bool {
        self.config.enabled && self.provider.is_available().await
    }

    pub async fn test_connection(&self) -> Result<(), OcrError> {
        self.provider.test_connection().await
    }
}
