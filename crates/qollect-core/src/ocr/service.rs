use super::native::NativeOcr;
use super::{provider::OcrProvider, OcrConfig, OcrError, OcrResult};
use std::sync::Arc;

/// Offline native OS OCR service (`Windows.Media.Ocr` on Windows, `Vision` on macOS).
#[derive(Clone)]
pub struct OcrService {
    config: OcrConfig,
    provider: Arc<dyn OcrProvider>,
}

impl OcrService {
    pub fn new(config: OcrConfig) -> Result<Self, OcrError> {
        Ok(Self::with_provider(config, Arc::new(NativeOcr::new())))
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
