use super::{provider::OcrProvider, OcrError, OcrResult};
use crate::ai::validate_ai_base_url;
use crate::http_client::{read_response_text_bounded, shared_client};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::time::Duration;

const MAX_OCR_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
const MAX_OCR_IMAGE_FILE_BYTES: u64 = 50 * 1024 * 1024;
const OCR_PROMPT: &str =
    "请识别图片中的所有文字，直接返回文字内容，不要添加任何解释或格式。如果图片中没有文字，返回空字符串。";

/// Scale oversized images down to at most 2048px and encode as JPEG base64 for VLM endpoints.
pub fn preprocess_image_for_vlm(image_data: &[u8]) -> Result<String, OcrError> {
    use base64::{engine::general_purpose, Engine as _};
    use image::{DynamicImage, ImageFormat};
    use std::io::Cursor;

    let img = crate::core::thumbnail::decode_image_bounded_default(image_data)
        .map_err(|e| OcrError::ImageError(format!("Invalid or unsupported image data: {e}")))?;
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return Err(OcrError::ImageError("Image has zero dimensions".to_string()));
    }

    let resized = if w > 2048 || h > 2048 {
        crate::core::thumbnail::generate_thumbnail(&img, 2048)
    } else {
        img
    };

    let rgb_img = DynamicImage::ImageRgb8(resized.to_rgb8());
    let mut buf = Cursor::new(Vec::new());
    rgb_img
        .write_to(&mut buf, ImageFormat::Jpeg)
        .map_err(|e| OcrError::ImageError(format!("Failed to encode image as JPEG: {e}")))?;
    let bytes = buf.into_inner();
    if bytes.is_empty() {
        return Err(OcrError::ImageError("Encoded JPEG image buffer is empty".to_string()));
    }
    Ok(general_purpose::STANDARD.encode(&bytes))
}

/// OpenAI-compatible Vision Language Model (VLM) OCR provider reusing the main AI credentials.
pub struct AiVisionOcr {
    api_key: String,
    base_url: String,
    model: String,
    provider_label: String,
}

#[derive(Debug, Serialize)]
struct ImageContent {
    #[serde(rename = "type")]
    content_type: &'static str,
    image_url: ImageUrl,
}

#[derive(Debug, Serialize)]
struct ImageUrl {
    url: String,
}

#[derive(Debug, Serialize)]
struct TextContent {
    #[serde(rename = "type")]
    content_type: &'static str,
    text: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
enum MessageContent {
    Text(TextContent),
    Image(ImageContent),
}

#[derive(Debug, Serialize)]
struct VisionMessage {
    role: &'static str,
    content: Vec<MessageContent>,
}

#[derive(Debug, Serialize)]
struct VisionOcrRequest {
    model: String,
    messages: Vec<VisionMessage>,
    max_tokens: u32,
    temperature: f32,
}

#[derive(Debug, Serialize)]
struct PingMessage {
    role: &'static str,
    content: &'static str,
}

#[derive(Debug, Serialize)]
struct PingRequest {
    model: String,
    messages: Vec<PingMessage>,
    max_tokens: u32,
    temperature: f32,
}

#[derive(Debug, Deserialize)]
struct OcrResponse {
    choices: Vec<Choice>,
}

#[derive(Debug, Deserialize)]
struct Choice {
    message: ResponseMessage,
}

#[derive(Debug, Deserialize)]
struct ResponseMessage {
    #[serde(default)]
    content: Option<String>,
}

impl AiVisionOcr {
    pub fn new(
        api_key: String,
        base_url: String,
        model: String,
        provider_label: String,
    ) -> Result<Self, OcrError> {
        let key = api_key.trim().to_string();
        if key.is_empty() {
            return Err(OcrError::ConfigError(
                "请先在上方 AI 配置中填入 API Key".to_string(),
            ));
        }
        let validated_base_url = validate_ai_base_url(&base_url)
            .map_err(|e| OcrError::ConfigError(e.to_string()))?;
        let trimmed_model = model.trim().to_string();
        if trimmed_model.is_empty() {
            return Err(OcrError::ConfigError("视觉模型名称不能为空".to_string()));
        }
        Ok(Self {
            api_key: key,
            base_url: validated_base_url,
            model: trimmed_model,
            provider_label,
        })
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    async fn read_image_to_base64(&self, image_path: &str) -> Result<String, OcrError> {
        let metadata = tokio::fs::metadata(image_path).await?;
        if metadata.len() > MAX_OCR_IMAGE_FILE_BYTES {
            return Err(OcrError::ImageError(format!(
                "Image exceeds {}MB OCR size limit",
                MAX_OCR_IMAGE_FILE_BYTES / (1024 * 1024)
            )));
        }
        let image_data = tokio::fs::read(image_path).await?;
        self.bytes_to_base64_async(image_data).await
    }

    async fn bytes_to_base64_async(&self, image_data: Vec<u8>) -> Result<String, OcrError> {
        tokio::task::spawn_blocking(move || preprocess_image_for_vlm(&image_data))
            .await
            .map_err(|e| OcrError::ImageError(format!("Image preprocess task failed: {e}")))?
    }

    async fn call_api(&self, image_base64: String) -> Result<OcrResult, OcrError> {
        let data_url = format!("data:image/jpeg;base64,{image_base64}");
        let request = VisionOcrRequest {
            model: self.model.clone(),
            messages: vec![VisionMessage {
                role: "user",
                content: vec![
                    MessageContent::Text(TextContent {
                        content_type: "text",
                        text: OCR_PROMPT,
                    }),
                    MessageContent::Image(ImageContent {
                        content_type: "image_url",
                        image_url: ImageUrl { url: data_url },
                    }),
                ],
            }],
            max_tokens: 2000,
            temperature: 0.0,
        };

        let url = format!("{}/chat/completions", self.base_url);
        let response = shared_client()
            .post(&url)
            .timeout(Duration::from_secs(120))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .map_err(|e| {
                if e.is_timeout() {
                    OcrError::ApiError(format!("AI 视觉识别超时（120 秒）: {e}"))
                } else {
                    OcrError::RequestError(e)
                }
            })?;

        let status = response.status();
        let body_text = read_response_text_bounded(response, MAX_OCR_RESPONSE_BYTES).await?;
        if !status.is_success() {
            return Err(OcrError::ApiError(format!(
                "AI 视觉 OCR 错误 ({status}): {body_text}"
            )));
        }

        let ocr_response: OcrResponse = serde_json::from_str(&body_text)
            .map_err(|e| OcrError::ApiError(format!("Failed to parse response: {e}")))?;
        if let Some(choice) = ocr_response.choices.first() {
            let text = choice.message.content.as_deref().unwrap_or("").trim().to_string();
            Ok(OcrResult::new(text, self.provider_label.clone()))
        } else {
            Err(OcrError::ApiError(format!(
                "No response from {}",
                self.provider_label
            )))
        }
    }
}

#[async_trait]
impl OcrProvider for AiVisionOcr {
    async fn recognize(&self, image_path: &str) -> Result<OcrResult, OcrError> {
        let image_base64 = self.read_image_to_base64(image_path).await?;
        self.call_api(image_base64).await
    }

    async fn recognize_bytes(&self, image_data: &[u8]) -> Result<OcrResult, OcrError> {
        let image_base64 = self.bytes_to_base64_async(image_data.to_vec()).await?;
        self.call_api(image_base64).await
    }

    fn provider_name(&self) -> &str {
        &self.provider_label
    }

    async fn is_available(&self) -> bool {
        !self.api_key.trim().is_empty()
    }

    async fn test_connection(&self) -> Result<(), OcrError> {
        let url = format!("{}/chat/completions", self.base_url);
        let request = PingRequest {
            model: self.model.clone(),
            messages: vec![PingMessage {
                role: "user",
                content: "Reply OK",
            }],
            max_tokens: 8,
            temperature: 0.0,
        };
        let response = shared_client()
            .post(&url)
            .timeout(Duration::from_secs(30))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await?;

        let status = response.status();
        let body = read_response_text_bounded(response, 256 * 1024).await?;
        if !status.is_success() {
            return Err(OcrError::ApiError(format!("HTTP {status}: {body}")));
        }
        let parsed: OcrResponse = serde_json::from_str(&body)
            .map_err(|e| OcrError::ApiError(format!("Invalid response JSON: {e}")))?;
        if parsed.choices.is_empty() {
            return Err(OcrError::ApiError("Empty choices from model".to_string()));
        }
        Ok(())
    }
}
