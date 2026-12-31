pub mod config;
mod prompts;

pub use config::{AIConfig, AICredentials, AIError, AIProvider, validate_ai_base_url};
pub use prompts::get_system_prompt;

use prompts::parse_ai_tag_output;
use serde::{Deserialize, Serialize};
use std::time::Duration;

const MAX_AI_TAG_RESPONSE_TOKENS: u32 = 280;
const AI_REQUEST_MAX_ATTEMPTS: u32 = 3;
const MAX_AI_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
const MAX_TRANSLATE_INPUT_CHARS: usize = 12_000;

#[derive(Debug, Serialize)]
struct ChatMessage {
    role: String,
    content: String,
}

#[derive(Debug, Serialize)]
struct ChatRequest {
    model: String,
    messages: Vec<ChatMessage>,
    max_tokens: u32,
    temperature: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    stream: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct StreamChatChunk {
    #[serde(default)]
    choices: Vec<StreamChoice>,
}

#[derive(Debug, Deserialize)]
struct StreamChoice {
    #[serde(default)]
    delta: StreamDelta,
    #[serde(default)]
    message: Option<Message>,
}

#[derive(Debug, Deserialize, Default)]
struct StreamDelta {
    #[serde(default)]
    content: Option<String>,
}

fn drain_sse_lines_from_bytes<F>(
    byte_buf: &mut Vec<u8>,
    saw_sse_data: &mut bool,
    accumulated: &mut String,
    on_delta: &mut F,
) -> Result<(), AIError>
where
    F: FnMut(&str),
{
    while let Some(nl_pos) = byte_buf.iter().position(|&b| b == b'\n') {
        let mut line_bytes: Vec<u8> = byte_buf.drain(..=nl_pos).collect();
        if line_bytes.last() == Some(&b'\n') {
            line_bytes.pop();
        }
        if line_bytes.last() == Some(&b'\r') {
            line_bytes.pop();
        }
        let line = String::from_utf8_lossy(&line_bytes);
        let trimmed = line.trim();
        if let Some(payload) = trimmed.strip_prefix("data:") {
            *saw_sse_data = true;
            if let Some(delta) = extract_sse_delta_content(payload)? {
                accumulated.push_str(&delta);
                on_delta(&delta);
            }
        }
    }
    Ok(())
}

async fn wait_cancelled(cancel: &std::sync::atomic::AtomicBool) {
    while !cancel.load(std::sync::atomic::Ordering::Relaxed) {
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

fn extract_sse_delta_content(data_payload: &str) -> Result<Option<String>, AIError> {
    let trimmed = data_payload.trim();
    if trimmed.is_empty() || trimmed == "[DONE]" {
        return Ok(None);
    }
    if let Some(err_msg) = extract_api_error_from_body(trimmed, false) {
        return Err(AIError::ApiError(err_msg));
    }
    let chunk: StreamChatChunk = serde_json::from_str(trimmed)
        .map_err(|e| AIError::ApiError(format!("Failed to parse stream chunk: {e}")))?;
    let piece = chunk.choices.first().and_then(|c| {
        c.delta
            .content
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| c.message.as_ref().and_then(|m| m.content.as_deref()).filter(|s| !s.is_empty()))
            .map(ToString::to_string)
    });
    Ok(piece)
}

#[derive(Debug, Deserialize)]
struct ChatResponse {
    choices: Vec<Choice>,
}

#[derive(Debug, Deserialize)]
struct Choice {
    message: Message,
}

#[derive(Debug, Deserialize)]
struct Message {
    #[serde(default)]
    content: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ErrorResponse {
    code: Option<i32>,
    #[serde(default)]
    message: String,
    #[serde(default)]
    data: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct NestedErrorEnvelope {
    error: NestedErrorDetail,
}

#[derive(Debug, Deserialize)]
struct NestedErrorDetail {
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    code: Option<serde_json::Value>,
    #[serde(rename = "type", default)]
    error_type: Option<String>,
}

fn extract_api_error_from_body(body: &str, is_http_error: bool) -> Option<String> {
    if let Ok(nested) = serde_json::from_str::<NestedErrorEnvelope>(body) {
        let msg = nested.error.message.unwrap_or_default();
        let code_part = nested
            .error
            .code
            .map(|v| format!(" (code {})", v))
            .or_else(|| nested.error.error_type.map(|t| format!(" ({})", t)))
            .unwrap_or_default();
        if !msg.trim().is_empty() || !code_part.is_empty() {
            return Some(format!("API error{}: {}", code_part, msg.trim()));
        }
    }
    if let Ok(error_response) = serde_json::from_str::<ErrorResponse>(body) {
        if let Some(code) = error_response.code {
            // Ignore nominal success codes (0 or 200) on HTTP 200 responses.
            if is_http_error || !matches!(code, 0 | 200) {
                let detail = error_response
                    .data
                    .map(|value| format!(" | data: {}", value))
                    .unwrap_or_default();
                return Some(format!(
                    "API error code {}: {}{}",
                    code, error_response.message, detail
                ));
            }
        } else if is_http_error && !error_response.message.trim().is_empty() {
            return Some(error_response.message);
        }
    }
    None
}

fn parse_chat_response(body: &str) -> Result<ChatResponse, AIError> {
    if let Some(err_msg) = extract_api_error_from_body(body, false) {
        return Err(AIError::ApiError(err_msg));
    }
    serde_json::from_str::<ChatResponse>(body).map_err(|parse_err| {
        if let Some(err_msg) = extract_api_error_from_body(body, true) {
            AIError::ApiError(err_msg)
        } else {
            AIError::ApiError(format!("Failed to parse response: {}", parse_err))
        }
    })
}

#[derive(Debug, Deserialize)]
struct ModelsResponse {
    data: Vec<ModelEntry>,
}

#[derive(Debug, Deserialize)]
struct ModelEntry {
    id: String,
}

/// Fetch available models from a provider's /models endpoint (OpenAI-compatible).
pub async fn fetch_models(base_url: &str, api_key: &str) -> Result<Vec<String>, AIError> {
    let validated_base = validate_ai_base_url(base_url)?;
    let url = format!("{}/models", validated_base);
    println!("[AI] Fetching models from: {}", url);

    let response = crate::http_client::shared_client()
        .get(&url)
        .timeout(Duration::from_secs(30))
        .header("Authorization", format!("Bearer {}", api_key))
        .send()
        .await?;

    if !response.status().is_success() {
        let status = response.status();
        let error_text = crate::http_client::read_response_text_bounded(response, 64 * 1024).await?;
        eprintln!("[AI] Fetch models failed with status {}", status);
        return Err(AIError::ApiError(error_text));
    }

    let body =
        crate::http_client::read_response_text_bounded(response, MAX_AI_RESPONSE_BYTES).await?;
    let models_resp: ModelsResponse = serde_json::from_str(&body)
        .map_err(|e| AIError::ApiError(format!("Failed to parse models response: {}", e)))?;

    let mut model_ids: Vec<String> = models_resp.data.into_iter().map(|m| m.id).collect();
    model_ids.sort();

    println!("[AI] Fetched {} models", model_ids.len());
    Ok(model_ids)
}

pub struct AIService {
    config: AIConfig,
}

impl AIService {
    pub fn new(config: AIConfig) -> Self {
        Self { config }
    }

    pub async fn generate_tags(
        &self,
        content: &str,
        language: &str,
    ) -> Result<(Vec<String>, Option<String>, Option<String>, Vec<String>), AIError> {
        if !self.config.enabled {
            return Ok((Vec::new(), None, None, Vec::new()));
        }

        let api_key = self.config.get_current_api_key();

        // Only try if API key exists.
        if api_key.is_empty() {
            return Ok((Vec::new(), None, None, Vec::new()));
        }

        // Sanitize and truncate content (考虑 UTF-8 字符边界)
        let max_len = 1000; // 增加到1000字符，因为不用担心token限制
        let truncated = if content.len() <= max_len {
            content
        } else {
            // 找到最后一个有效的字符边界
            let mut end = max_len;
            while end > 0 && !content.is_char_boundary(end) {
                end -= 1;
            }
            &content[..end]
        };
        let sanitized = truncated.replace('\0', "").trim().to_string();

        if sanitized.is_empty() {
            return Ok((Vec::new(), None, None, Vec::new()));
        }

        // 获取提示词：优先使用用户自定义，否则使用系统提示词
        let system_prompt = if let Some(custom) = &self.config.custom_prompt {
            custom.as_str()
        } else {
            get_system_prompt(language)
        };

        let content_label = match language {
            "en-US" | "en" => "Content",
            _ => "内容",
        };
        let prompt = format!("{}\n\n{}：{}", system_prompt, content_label, sanitized);

        let model = self.config.get_current_model();
        let request = ChatRequest {
            model: model.clone(),
            messages: vec![ChatMessage {
                role: "user".to_string(),
                content: prompt.clone(),
            }],
            max_tokens: MAX_AI_TAG_RESPONSE_TOKENS,
            temperature: 0.7,
            stream: None,
        };

        let validated_base = validate_ai_base_url(self.config.current_provider.base_url())?;
        let url = format!("{}/chat/completions", validated_base);
        println!(
            "[AI] request: model={}, language={}, prompt_len={}",
            model,
            language,
            prompt.len()
        );

        let mut attempt = 1;
        let response = loop {
            let send_result = crate::http_client::shared_client()
                .post(&url)
                .timeout(Duration::from_secs(45))
                .header("Authorization", format!("Bearer {}", api_key))
                .header("Content-Type", "application/json")
                .json(&request)
                .send()
                .await;

            match send_result {
                Ok(response) => {
                    let status = response.status();
                    if (status == reqwest::StatusCode::TOO_MANY_REQUESTS || status.is_server_error())
                        && attempt < AI_REQUEST_MAX_ATTEMPTS
                    {
                        let backoff_ms = 400_u64 * attempt as u64;
                        eprintln!(
                            "[AI] transient HTTP {} (attempt {}/{}), retry in {}ms",
                            status, attempt, AI_REQUEST_MAX_ATTEMPTS, backoff_ms
                        );
                        tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
                        attempt += 1;
                        continue;
                    }
                    break response;
                }
                Err(err) => {
                    let retryable = err.is_timeout() || err.is_connect() || err.is_body();
                    if !retryable || attempt >= AI_REQUEST_MAX_ATTEMPTS {
                        return Err(AIError::RequestError(err));
                    }

                    let backoff_ms = 300_u64 * attempt as u64;
                    eprintln!(
                        "[AI] request send failed (attempt {}/{}), retry in {}ms: {}",
                        attempt, AI_REQUEST_MAX_ATTEMPTS, backoff_ms, err
                    );
                    tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
                    attempt += 1;
                }
            }
        };

        let status = response.status();
        println!("[AI] response status: {}", status);

        if !status.is_success() {
            let error_text =
                crate::http_client::read_response_text_bounded(response, 64 * 1024).await?;
            eprintln!("[AI] request failed with status {}", status);
            let formatted = extract_api_error_from_body(&error_text, true).unwrap_or(error_text);
            return Err(AIError::ApiError(formatted));
        }

        let response_text =
            crate::http_client::read_response_text_bounded(response, MAX_AI_RESPONSE_BYTES).await?;
        println!("[AI] response size: {} bytes", response_text.len());

        let chat_response = parse_chat_response(&response_text)?;

        if let Some(choice) = chat_response.choices.first() {
            let raw_text = choice.message.content.as_deref().unwrap_or("").trim();
            println!("[AI] generated response length: {}", raw_text.len());

            let (tags, code_language, ai_title, ai_queries) = parse_ai_tag_output(raw_text);

            println!(
                "[AI] parsed tags count={}, code_language={:?}, has_title={}, queries_count={}",
                tags.len(),
                code_language,
                ai_title.is_some(),
                ai_queries.len()
            );
            Ok((tags, code_language, ai_title, ai_queries))
        } else {
            Ok((Vec::new(), None, None, Vec::new()))
        }
    }

    /// Perform a live connectivity probe regardless of `config.enabled` so Settings can
    /// verify credentials before the user flips the enable toggle.
    pub async fn test_connection(&self) -> Result<(), AIError> {
        let api_key = self.config.get_current_api_key();
        if api_key.trim().is_empty() {
            return Err(AIError::ConfigError("API key is empty".to_string()));
        }
        let validated_base = validate_ai_base_url(self.config.current_provider.base_url())?;
        let url = format!("{}/chat/completions", validated_base);
        let request = ChatRequest {
            model: self.config.get_current_model(),
            messages: vec![ChatMessage {
                role: "user".to_string(),
                content: "Reply OK".to_string(),
            }],
            max_tokens: 8,
            temperature: 0.0,
            stream: None,
        };
        let response = crate::http_client::shared_client()
            .post(&url)
            .timeout(Duration::from_secs(30))
            .header("Authorization", format!("Bearer {}", api_key))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await?;

        let status = response.status();
        let body = crate::http_client::read_response_text_bounded(response, 256 * 1024).await?;
        if !status.is_success() {
            let formatted = extract_api_error_from_body(&body, true).unwrap_or(body);
            return Err(AIError::ApiError(format!("HTTP {}: {}", status, formatted)));
        }
        let chat_response = parse_chat_response(&body)?;
        if chat_response.choices.is_empty() {
            return Err(AIError::ApiError("Empty choices from model".to_string()));
        }
        Ok(())
    }

    pub async fn generate_structured_text(
        &self,
        system_prompt: &str,
        user_prompt: &str,
        max_tokens: u32,
        temperature: f32,
    ) -> Result<String, AIError> {
        if !self.config.enabled {
            return Err(AIError::ConfigError("AI feature is disabled".to_string()));
        }

        let api_key = self.config.get_current_api_key();
        if api_key.is_empty() {
            return Err(AIError::ConfigError("API key is empty".to_string()));
        }

        let model = self.config.get_current_model();
        let request = ChatRequest {
            model,
            messages: vec![
                ChatMessage {
                    role: "system".to_string(),
                    content: system_prompt.to_string(),
                },
                ChatMessage {
                    role: "user".to_string(),
                    content: user_prompt.to_string(),
                },
            ],
            max_tokens: max_tokens.clamp(128, 2200),
            temperature: temperature.clamp(0.0, 1.2),
            stream: None,
        };

        let validated_base = validate_ai_base_url(self.config.current_provider.base_url())?;
        let url = format!("{}/chat/completions", validated_base);
        let response = crate::http_client::shared_client()
            .post(&url)
            .timeout(Duration::from_secs(120))
            .header("Authorization", format!("Bearer {}", api_key))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await?;

        if !response.status().is_success() {
            let error_text =
                crate::http_client::read_response_text_bounded(response, 64 * 1024).await?;
            let formatted = extract_api_error_from_body(&error_text, true).unwrap_or(error_text);
            return Err(AIError::ApiError(formatted));
        }

        let response_text =
            crate::http_client::read_response_text_bounded(response, MAX_AI_RESPONSE_BYTES).await?;
        let chat_response = parse_chat_response(&response_text)?;

        let output = chat_response
            .choices
            .first()
            .and_then(|choice| choice.message.content.as_deref())
            .map(|c| c.trim().to_string())
            .unwrap_or_default();

        if output.is_empty() {
            return Err(AIError::ApiError("Empty response from model".to_string()));
        }

        Ok(output)
    }

    /// Stream chat completions via SSE (`stream: true`), invoking `on_delta` for each chunk.
    /// Gracefully falls back to standard JSON parsing if a provider ignores `stream: true`.
    pub async fn generate_structured_text_stream<F>(
        &self,
        system_prompt: &str,
        user_prompt: &str,
        max_tokens: u32,
        temperature: f32,
        cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
        mut on_delta: F,
    ) -> Result<String, AIError>
    where
        F: FnMut(&str) + Send,
    {
        use std::sync::atomic::Ordering;

        if !self.config.enabled {
            return Err(AIError::ConfigError("AI feature is disabled".to_string()));
        }
        let api_key = self.config.get_current_api_key();
        if api_key.is_empty() {
            return Err(AIError::ConfigError("API key is empty".to_string()));
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(AIError::ApiError("Cancelled".to_string()));
        }

        let request = ChatRequest {
            model: self.config.get_current_model(),
            messages: vec![
                ChatMessage { role: "system".to_string(), content: system_prompt.to_string() },
                ChatMessage { role: "user".to_string(), content: user_prompt.to_string() },
            ],
            max_tokens: max_tokens.clamp(128, 2200),
            temperature: temperature.clamp(0.0, 1.2),
            stream: Some(true),
        };

        let validated_base = validate_ai_base_url(self.config.current_provider.base_url())?;
        let url = format!("{}/chat/completions", validated_base);
        let mut response = crate::http_client::shared_client()
            .post(&url)
            .timeout(Duration::from_secs(120))
            .header("Authorization", format!("Bearer {}", api_key))
            .header("Content-Type", "application/json")
            .header("Accept", "text/event-stream, application/json")
            .json(&request)
            .send()
            .await?;

        if !response.status().is_success() {
            let error_text =
                crate::http_client::read_response_text_bounded(response, 64 * 1024).await?;
            let formatted = extract_api_error_from_body(&error_text, true).unwrap_or(error_text);
            return Err(AIError::ApiError(formatted));
        }

        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        if content_type.contains("application/json") {
            let body = crate::http_client::read_response_text_bounded(response, MAX_AI_RESPONSE_BYTES).await?;
            if cancel.load(Ordering::Relaxed) {
                return Err(AIError::ApiError("Cancelled".to_string()));
            }
            let chat_response = parse_chat_response(&body)?;
            let output = chat_response
                .choices
                .first()
                .and_then(|c| c.message.content.as_deref())
                .map(|c| c.trim().to_string())
                .unwrap_or_default();
            if output.is_empty() {
                return Err(AIError::ApiError("Empty response from model".to_string()));
            }
            on_delta(&output);
            return Ok(output);
        }

        let mut raw_buf = Vec::new();
        let mut byte_line_buf = Vec::new();
        let mut accumulated = String::new();
        let mut saw_sse_data = false;
        let mut total_bytes = 0usize;

        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(AIError::ApiError("Cancelled".to_string()));
            }
            let next_chunk = tokio::select! {
                biased;
                _ = wait_cancelled(&cancel) => {
                    return Err(AIError::ApiError("Cancelled".to_string()));
                }
                res = response.chunk() => res?,
            };
            let Some(chunk) = next_chunk else {
                break;
            };
            total_bytes += chunk.len();
            if total_bytes > MAX_AI_RESPONSE_BYTES {
                break;
            }
            if !saw_sse_data {
                raw_buf.extend_from_slice(&chunk);
            }
            byte_line_buf.extend_from_slice(&chunk);
            drain_sse_lines_from_bytes(
                &mut byte_line_buf,
                &mut saw_sse_data,
                &mut accumulated,
                &mut on_delta,
            )?;
        }
        if !byte_line_buf.is_empty() {
            byte_line_buf.push(b'\n');
            drain_sse_lines_from_bytes(
                &mut byte_line_buf,
                &mut saw_sse_data,
                &mut accumulated,
                &mut on_delta,
            )?;
        }
        if !saw_sse_data && !raw_buf.is_empty() {
            let body = String::from_utf8_lossy(&raw_buf);
            let chat_response = parse_chat_response(&body)?;
            let output = chat_response
                .choices
                .first()
                .and_then(|c| c.message.content.as_deref())
                .map(|c| c.trim().to_string())
                .unwrap_or_default();
            if !output.is_empty() {
                on_delta(&output);
                return Ok(output);
            }
        }

        let final_text = accumulated.trim().to_string();
        if final_text.is_empty() {
            return Err(AIError::ApiError("Empty response from model".to_string()));
        }
        Ok(final_text)
    }

    pub async fn translate_text(
        &self,
        content: &str,
        source_lang: &str,
        target_lang: &str,
    ) -> Result<String, AIError> {
        if !self.config.enabled {
            return Err(AIError::ConfigError("AI feature is disabled".to_string()));
        }
        let api_key = self.config.get_current_api_key();
        if api_key.is_empty() {
            return Err(AIError::ConfigError("API key is empty".to_string()));
        }

        let target_display = match target_lang {
            "zh-CN" | "zh" => "Simplified Chinese",
            "en-US" | "en" => "English",
            "ja" => "Japanese",
            "ko" => "Korean",
            "fr" => "French",
            "de" => "German",
            "es" => "Spanish",
            "ru" => "Russian",
            other => other,
        };

        let source_display = match source_lang {
            "auto" => "the original language",
            "en" => "English",
            "zh-CN" | "zh" => "Chinese",
            "ja" => "Japanese",
            "ko" => "Korean",
            "fr" => "French",
            "de" => "German",
            "es" => "Spanish",
            "ru" => "Russian",
            other => other,
        };

        let system_prompt = format!(
            "You are a professional, accurate translation engine. Translate the provided text from {} into {}.\nStrict rules:\n- Output ONLY the direct translation, nothing else.\n- Do not include quotes, markdown wrappers, conversational prefixes, notes, or explanations.\n- Accurately preserve numbers, technical terms, code identifiers, formatting, and line breaks.",
            source_display, target_display
        );

        let bounded_input: String = content.chars().take(MAX_TRANSLATE_INPUT_CHARS).collect();
        let char_count = bounded_input.chars().count().min(u32::MAX as usize) as u32;
        let max_tokens = char_count.saturating_mul(2).clamp(128, 2048);
        self.generate_structured_text(&system_prompt, &bounded_input, max_tokens, 0.3)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_ai_base_url_against_ssrf_and_fragment_injection() {
        assert_eq!(
            validate_ai_base_url("https://api.openai.com/v1/").unwrap(),
            "https://api.openai.com/v1"
        );
        assert_eq!(
            validate_ai_base_url("http://127.0.0.1:11434/v1").unwrap(),
            "http://127.0.0.1:11434/v1"
        );
        assert!(validate_ai_base_url("http://example.com/v1").is_err());
        assert!(validate_ai_base_url("https://api.openai.com/v1#evil").is_err());
        assert!(validate_ai_base_url("http://169.254.169.254/latest/meta-data").is_err());
        assert!(validate_ai_base_url("https://0.0.0.0/v1").is_err());
        assert!(validate_ai_base_url("https://[fd00:ec2::254]/v1").is_err());
        assert_eq!(
            validate_ai_base_url("http://[::1]:11434/v1").unwrap(),
            "http://[::1]:11434/v1"
        );
    }

    #[test]
    fn parse_ai_tag_output_preserves_first_line_when_lang_omitted() {
        let (tags, lang, title, queries) =
            parse_ai_tag_output("TITLE: Deploy Script\nTAGS: rust, ci\nQUERIES: deploy|build");
        assert_eq!(lang, None);
        assert_eq!(title.as_deref(), Some("Deploy Script"));
        assert_eq!(tags, vec!["rust", "ci"]);
        assert_eq!(queries, vec!["deploy", "build"]);

        let (tags2, lang2, title2, _) =
            parse_ai_tag_output("LANG: rust\nTITLE: Safe Helper\nTAGS: safety");
        assert_eq!(lang2.as_deref(), Some("rust"));
        assert_eq!(title2.as_deref(), Some("Safe Helper"));
        assert_eq!(tags2, vec!["safety"]);
    }

    #[test]
    fn parse_ai_tag_output_strips_fences_handles_midbody_lang_and_filters_none_tags() {
        let fenced = "```text\nTITLE: Release Notes\nLANG: markdown\nTAGS: none, N/A, release\nQUERIES: changelog|none\n```";
        let (tags, lang, title, queries) = parse_ai_tag_output(fenced);
        assert_eq!(lang.as_deref(), Some("markdown"));
        assert_eq!(title.as_deref(), Some("Release Notes"));
        assert_eq!(tags, vec!["release"]);
        assert_eq!(queries, vec!["changelog"]);

        let (empty_tags, _, _, _) = parse_ai_tag_output("TAGS: none\n");
        assert!(empty_tags.is_empty());

        for non_code in ["plaintext", "PLAINTEXT", "plain", "text", "txt"] {
            let (_, parsed_lang, _, _) =
                parse_ai_tag_output(&format!("LANG: {non_code}\nTITLE: Memo\nTAGS: note"));
            assert_eq!(parsed_lang, None, "non-code LANG '{non_code}' must be stripped");
        }
    }

    #[test]
    fn extract_sse_delta_content_handles_chunks_done_and_errors() {
        assert_eq!(extract_sse_delta_content("[DONE]").unwrap(), None);
        assert_eq!(
            extract_sse_delta_content(r#"{"choices":[{"delta":{"content":"hello"}}]}"#).unwrap(),
            Some("hello".to_string())
        );
        assert_eq!(
            extract_sse_delta_content(r#"{"choices":[{"delta":{}}]}"#).unwrap(),
            None
        );
        assert!(extract_sse_delta_content(r#"{"error":{"message":"quota exceeded"}}"#).is_err());
    }

    #[test]
    fn drain_sse_lines_preserves_multibyte_cjk_split_across_byte_chunks() {
        let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"你好世界🚀\"}}]}\n\ndata: [DONE]\n";
        let mut buf = Vec::new();
        let mut saw = false;
        let mut acc = String::new();
        let mut deltas = Vec::new();
        for &b in sse.as_bytes() {
            buf.push(b);
            drain_sse_lines_from_bytes(&mut buf, &mut saw, &mut acc, &mut |d| {
                deltas.push(d.to_string());
            })
            .unwrap();
        }
        assert!(saw);
        assert_eq!(acc, "你好世界🚀");
        assert!(!acc.contains('\u{FFFD}'));
        assert_eq!(deltas, vec!["你好世界🚀"]);
    }
}
