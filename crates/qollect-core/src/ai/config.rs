use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use thiserror::Error;

/// Validate an AI OpenAI-compatible base URL via the shared HTTP validator.
pub fn validate_ai_base_url(raw: &str) -> Result<String, AIError> {
    crate::http_client::validate_endpoint_url(raw, true).map_err(AIError::ConfigError)
}

#[derive(Debug, Error)]
pub enum AIError {
    #[error("HTTP request failed: {0}")]
    RequestError(#[from] reqwest::Error),
    #[error("API error: {0}")]
    ApiError(String),
    #[error("Invalid configuration: {0}")]
    ConfigError(String),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum AIProvider {
    SiliconFlow,
    Volcano,
    Alibaba,
    OpenAI,
    Gemini,
    Custom { name: String, base_url: String },
}

impl AIProvider {
    pub fn base_url(&self) -> &str {
        match self {
            AIProvider::SiliconFlow => "https://api.siliconflow.cn/v1",
            AIProvider::Volcano => "https://ark.cn-beijing.volces.com/api/v3",
            AIProvider::Alibaba => "https://dashscope.aliyuncs.com/compatible-mode/v1",
            AIProvider::OpenAI => "https://api.openai.com/v1",
            AIProvider::Gemini => "https://generativelanguage.googleapis.com/v1beta/openai",
            AIProvider::Custom { base_url, .. } => base_url,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            AIProvider::SiliconFlow => "SiliconFlow",
            AIProvider::Volcano => "Volcano",
            AIProvider::Alibaba => "Alibaba",
            AIProvider::OpenAI => "OpenAI",
            AIProvider::Gemini => "Gemini",
            AIProvider::Custom { name, .. } => name,
        }
    }

    /// Get available models for this provider (fallback list)
    pub fn available_models(&self) -> Vec<String> {
        match self {
            AIProvider::SiliconFlow => vec![
                "Qwen/Qwen2.5-7B-Instruct".to_string(),
                "Qwen/Qwen2.5-14B-Instruct".to_string(),
                "Qwen/Qwen2.5-32B-Instruct".to_string(),
                "Qwen/Qwen2.5-72B-Instruct".to_string(),
                "deepseek-ai/DeepSeek-V2.5".to_string(),
                "THUDM/glm-4-9b-chat".to_string(),
            ],
            AIProvider::Volcano => vec![
                "doubao-seed-1-8-251228".to_string(),
                "ep-20250101-xxxxx".to_string(),
            ],
            AIProvider::Alibaba => vec![
                "qwen-turbo".to_string(),
                "qwen-plus".to_string(),
                "qwen-max".to_string(),
                "qwen-max-longcontext".to_string(),
            ],
            AIProvider::OpenAI => vec![
                "gpt-4o".to_string(),
                "gpt-4o-mini".to_string(),
                "gpt-4-turbo".to_string(),
                "gpt-3.5-turbo".to_string(),
            ],
            AIProvider::Gemini => vec![
                "gemini-2.0-flash".to_string(),
                "gemini-1.5-flash".to_string(),
                "gemini-1.5-pro".to_string(),
            ],
            AIProvider::Custom { .. } => vec![
                "gpt-3.5-turbo".to_string(),
                "gpt-4".to_string(),
                "gpt-4-turbo".to_string(),
            ],
        }
    }

    /// Get default model
    pub fn default_model(&self) -> String {
        match self {
            AIProvider::SiliconFlow => "Qwen/Qwen2.5-7B-Instruct".to_string(),
            AIProvider::Volcano => "doubao-seed-1-8-251228".to_string(),
            AIProvider::Alibaba => "qwen-turbo".to_string(),
            AIProvider::OpenAI => "gpt-4o-mini".to_string(),
            AIProvider::Gemini => "gemini-2.0-flash".to_string(),
            AIProvider::Custom { .. } => "gpt-3.5-turbo".to_string(),
        }
    }
}

/// AI 供应商的凭证信息
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AICredentials {
    pub api_key: String,
    pub model: String,
}

impl AICredentials {
    pub fn new(api_key: String, model: String) -> Self {
        Self { api_key, model }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AIConfig {
    pub current_provider: AIProvider,
    pub credentials: HashMap<String, AICredentials>, // key 是 provider 的字符串表示
    pub enabled: bool,
    #[serde(default)]
    pub custom_prompt: Option<String>, // 用户自定义提示词（未来功能）
}

impl AIConfig {
    /// 获取当前供应商的凭证
    pub fn get_current_credentials(&self) -> Option<&AICredentials> {
        self.credentials
            .get(&self.provider_key(&self.current_provider))
    }

    /// 获取当前供应商的 API Key
    pub fn get_current_api_key(&self) -> String {
        self.get_current_credentials()
            .map(|c| c.api_key.clone())
            .unwrap_or_default()
    }

    /// 获取当前供应商的模型
    pub fn get_current_model(&self) -> String {
        self.get_current_credentials()
            .map(|c| c.model.clone())
            .unwrap_or_else(|| self.current_provider.default_model())
    }

    /// 设置当前供应商的凭证
    pub fn set_current_credentials(&mut self, api_key: String, model: String) {
        let key = self.provider_key(&self.current_provider);
        self.credentials
            .insert(key, AICredentials::new(api_key, model));
    }

    /// 生成供应商的唯一键
    fn provider_key(&self, provider: &AIProvider) -> String {
        match provider {
            AIProvider::SiliconFlow => "siliconflow".to_string(),
            AIProvider::Volcano => "volcano".to_string(),
            AIProvider::Alibaba => "alibaba".to_string(),
            AIProvider::OpenAI => "openai".to_string(),
            AIProvider::Gemini => "gemini".to_string(),
            AIProvider::Custom { name, .. } => format!("custom_{}", name),
        }
    }
}

impl Default for AIConfig {
    fn default() -> Self {
        Self {
            current_provider: AIProvider::SiliconFlow,
            credentials: HashMap::new(),
            enabled: false,
            custom_prompt: None,
        }
    }
}

// 用于反序列化旧格式配置的临时结构
#[derive(Debug, Deserialize)]
struct LegacyAIConfig {
    provider: AIProvider,
    api_key: String,
    model: String,
    enabled: bool,
}

impl AIConfig {
    /// 从旧格式配置迁移
    pub fn from_legacy(json_str: &str) -> Result<Self, serde_json::Error> {
        // 尝试解析为新格式
        if let Ok(config) = serde_json::from_str::<AIConfig>(json_str) {
            return Ok(config);
        }

        // 如果失败，尝试解析为旧格式并迁移
        let legacy: LegacyAIConfig = serde_json::from_str(json_str)?;

        let mut config = AIConfig {
            current_provider: legacy.provider.clone(),
            credentials: HashMap::new(),
            enabled: legacy.enabled,
            custom_prompt: None,
            ..Default::default()
        };

        // 将旧的 api_key 和 model 迁移到 credentials
        if !legacy.api_key.is_empty() {
            config.set_current_credentials(legacy.api_key, legacy.model);
        }

        Ok(config)
    }
}
