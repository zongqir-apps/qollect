//! UI-facing Settings DTOs and request payloads.

use qollect_core::ai::{AIConfig, AIProvider};
use qollect_core::config::{CollectorConfig, GeneralConfig};
use qollect_core::email::EmailRelayConfig;
use qollect_core::ocr::{OcrConfig, OcrEngineMode};
use qollect_core::updater::UpdateManifest;

pub const SECRET_MASK_SENTINEL: &str = "********";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneralSettingsDto {
    pub language: String,
    pub theme_mode: String,
    pub toggle_window_shortcut_enabled: bool,
    pub toggle_window_shortcut: String,
    pub auto_paste_on_double_click: bool,
    pub copy_qollect_source_items: bool,
    pub auto_cleanup_enabled: bool,
    pub cleanup_max_items: u32,
    pub cleanup_max_age_days: u32,
    pub startup_favorites_view_enabled: bool,
    pub autostart_enabled: bool,
    pub filter_noise_digits_enabled: bool,
    pub ignore_sensitive_clipboard_enabled: bool,
    pub collapse_duplicate_items_enabled: bool,
    pub excluded_apps: Vec<String>,
    pub hud_position_mode: String,
    pub single_click_action: String,
}

impl From<GeneralConfig> for GeneralSettingsDto {
    fn from(c: GeneralConfig) -> Self {
        Self {
            language: c.language,
            theme_mode: c.theme_mode,
            toggle_window_shortcut_enabled: c.toggle_window_shortcut_enabled,
            toggle_window_shortcut: c.toggle_window_shortcut,
            auto_paste_on_double_click: c.auto_paste_on_double_click,
            copy_qollect_source_items: c.copy_qollect_source_items,
            auto_cleanup_enabled: c.auto_cleanup_enabled,
            cleanup_max_items: c.cleanup_max_items,
            cleanup_max_age_days: c.cleanup_max_age_days,
            startup_favorites_view_enabled: c.startup_favorites_view_enabled,
            autostart_enabled: c.autostart_enabled,
            filter_noise_digits_enabled: c.filter_noise_digits_enabled,
            ignore_sensitive_clipboard_enabled: c.ignore_sensitive_clipboard_enabled,
            collapse_duplicate_items_enabled: c.collapse_duplicate_items_enabled,
            excluded_apps: c.excluded_apps,
            hud_position_mode: c.hud_position_mode,
            single_click_action: c.single_click_action,
        }
    }
}

impl From<&GeneralSettingsDto> for GeneralConfig {
    fn from(d: &GeneralSettingsDto) -> Self {
        Self {
            language: d.language.clone(),
            theme_mode: d.theme_mode.clone(),
            toggle_window_shortcut_enabled: d.toggle_window_shortcut_enabled,
            toggle_window_shortcut: d.toggle_window_shortcut.clone(),
            auto_paste_on_double_click: d.auto_paste_on_double_click,
            copy_qollect_source_items: d.copy_qollect_source_items,
            auto_cleanup_enabled: d.auto_cleanup_enabled,
            cleanup_max_items: d.cleanup_max_items,
            cleanup_max_age_days: d.cleanup_max_age_days,
            startup_favorites_view_enabled: d.startup_favorites_view_enabled,
            autostart_enabled: d.autostart_enabled,
            filter_noise_digits_enabled: d.filter_noise_digits_enabled,
            ignore_sensitive_clipboard_enabled: d.ignore_sensitive_clipboard_enabled,
            collapse_duplicate_items_enabled: d.collapse_duplicate_items_enabled,
            excluded_apps: d.excluded_apps.clone(),
            hud_position_mode: d.hud_position_mode.clone(),
            single_click_action: d.single_click_action.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AiProviderKind {
    SiliconFlow,
    Volcano,
    Alibaba,
    OpenAI,
    Gemini,
    Custom,
}

impl AiProviderKind {
    pub const ALL: [Self; 6] = [
        Self::SiliconFlow,
        Self::Volcano,
        Self::Alibaba,
        Self::OpenAI,
        Self::Gemini,
        Self::Custom,
    ];

    pub fn next(self) -> Self {
        match self {
            Self::SiliconFlow => Self::Volcano,
            Self::Volcano => Self::Alibaba,
            Self::Alibaba => Self::OpenAI,
            Self::OpenAI => Self::Gemini,
            Self::Gemini => Self::Custom,
            Self::Custom => Self::SiliconFlow,
        }
    }

    pub fn label(self) -> &'static str {
        crate::i18n::settings::provider_display_name(self, crate::i18n::Locale::ZhCn)
    }

    pub fn label_for(self, locale: crate::i18n::Locale) -> &'static str {
        crate::i18n::settings::provider_display_name(self, locale)
    }

    pub fn is_custom(self) -> bool {
        matches!(self, Self::Custom)
    }

    pub fn default_model(self) -> String {
        self.to_core("").default_model()
    }

    pub fn default_base_url(self) -> &'static str {
        match self {
            Self::SiliconFlow => "https://api.siliconflow.cn/v1",
            Self::Volcano => "https://ark.cn-beijing.volces.com/api/v3",
            Self::Alibaba => "https://dashscope.aliyuncs.com/compatible-mode/v1",
            Self::OpenAI => "https://api.openai.com/v1",
            Self::Gemini => "https://generativelanguage.googleapis.com/v1beta/openai",
            Self::Custom => "",
        }
    }

    pub(super) fn from_core(provider: &AIProvider) -> Self {
        match provider {
            AIProvider::SiliconFlow => Self::SiliconFlow,
            AIProvider::Volcano => Self::Volcano,
            AIProvider::Alibaba => Self::Alibaba,
            AIProvider::OpenAI => Self::OpenAI,
            AIProvider::Gemini => Self::Gemini,
            AIProvider::Custom { .. } => Self::Custom,
        }
    }

    pub(super) fn to_core(self, custom_base_url: &str) -> AIProvider {
        match self {
            Self::SiliconFlow => AIProvider::SiliconFlow,
            Self::Volcano => AIProvider::Volcano,
            Self::Alibaba => AIProvider::Alibaba,
            Self::OpenAI => AIProvider::OpenAI,
            Self::Gemini => AIProvider::Gemini,
            Self::Custom => AIProvider::Custom {
                name: "Custom".to_string(),
                base_url: custom_base_url.trim().to_string(),
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiProviderProfileDto {
    pub provider: AiProviderKind,
    pub model: String,
    pub has_api_key: bool,
    pub custom_base_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiSettingsDto {
    pub enabled: bool,
    pub provider: AiProviderKind,
    pub custom_base_url: String,
    pub model: String,
    pub has_api_key: bool,
    pub profiles: Vec<AiProviderProfileDto>,
}

impl AiSettingsDto {
    pub fn profile_for(&self, provider: AiProviderKind) -> Option<&AiProviderProfileDto> {
        self.profiles.iter().find(|p| p.provider == provider)
    }

    pub(super) fn from_core(cfg: &AIConfig) -> Self {
        let provider = AiProviderKind::from_core(&cfg.current_provider);
        let custom_base_url = match &cfg.current_provider {
            AIProvider::Custom { base_url, .. } => base_url.clone(),
            _ => String::new(),
        };
        let profiles = AiProviderKind::ALL
            .into_iter()
            .map(|kind| {
                let mut probe = cfg.clone();
                probe.current_provider = kind.to_core(&custom_base_url);
                let has_api_key = !probe.get_current_api_key().trim().is_empty();
                let model = probe.get_current_model();
                AiProviderProfileDto {
                    provider: kind,
                    model,
                    has_api_key,
                    custom_base_url: if kind.is_custom() {
                        custom_base_url.clone()
                    } else {
                        String::new()
                    },
                }
            })
            .collect();
        Self {
            enabled: cfg.enabled,
            provider,
            custom_base_url,
            model: cfg.get_current_model(),
            has_api_key: !cfg.get_current_api_key().trim().is_empty(),
            profiles,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiSaveRequest {
    pub enabled: bool,
    pub provider: AiProviderKind,
    pub custom_base_url: String,
    pub api_key_input: String,
    pub model_input: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OcrEngineKind {
    #[default]
    Native,
    AiVision,
}

impl OcrEngineKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::AiVision => "ai_vision",
        }
    }

    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "ai_vision" | "ai-vision" | "ai" => Self::AiVision,
            _ => Self::Native,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OcrSettingsDto {
    pub enabled: bool,
    pub engine: OcrEngineKind,
    pub ai_vision_base_url: String,
    pub has_vision_api_key: bool,
    pub ai_vision_model: String,
    pub auto_ocr: bool,
    pub language: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OcrSaveRequest {
    pub enabled: bool,
    pub engine: OcrEngineKind,
    pub ai_vision_base_url: String,
    pub ai_vision_api_key_input: String,
    pub clear_vision_api_key: bool,
    pub ai_vision_model: String,
    pub auto_ocr: bool,
    pub language: String,
}

impl From<OcrConfig> for OcrSettingsDto {
    fn from(c: OcrConfig) -> Self {
        Self {
            enabled: c.enabled,
            engine: match c.engine {
                OcrEngineMode::Native => OcrEngineKind::Native,
                OcrEngineMode::AiVision => OcrEngineKind::AiVision,
            },
            ai_vision_base_url: c.ai_vision_base_url.unwrap_or_default(),
            has_vision_api_key: c.ai_vision_api_key.as_deref().is_some_and(|k| !k.trim().is_empty()),
            ai_vision_model: c.ai_vision_model.unwrap_or_default(),
            auto_ocr: c.auto_ocr,
            language: c.language,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectorSettingsDto {
    pub enabled: bool,
    pub endpoint: String,
    pub has_token: bool,
}

impl CollectorSettingsDto {
    pub(super) fn from_core(c: &CollectorConfig) -> Self {
        Self {
            enabled: c.enabled,
            endpoint: c.endpoint.clone(),
            has_token: !c.token.trim().is_empty(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectorSaveRequest {
    pub enabled: bool,
    pub endpoint_input: String,
    pub token_input: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CollectorSyncSummary {
    pub uploaded: i64,
    pub today_uploaded: i64,
    pub pending: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackupExportSummary {
    pub exported_count: usize,
    pub skipped_binary_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupImportSummary {
    pub imported_count: usize,
    pub merged_count: usize,
    pub skipped_count: usize,
    pub storage: StorageSummaryDto,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageSummaryDto {
    pub active_count: i64,
    pub db_bytes: u64,
    pub data_dir_display: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateManifestDto {
    pub version: String,
    pub tag: String,
    pub notes: String,
    pub url: String,
    pub sha256: String,
    pub size_bytes: Option<u64>,
}

impl From<UpdateManifest> for UpdateManifestDto {
    fn from(m: UpdateManifest) -> Self {
        Self {
            version: m.version,
            tag: m.tag,
            notes: m.notes,
            url: m.url,
            sha256: m.sha256,
            size_bytes: None,
        }
    }
}

impl From<&UpdateManifestDto> for UpdateManifest {
    fn from(d: &UpdateManifestDto) -> Self {
        Self {
            version: d.version.clone(),
            tag: d.tag.clone(),
            notes: d.notes.clone(),
            url: d.url.clone(),
            sha256: d.sha256.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheckResult {
    Available(UpdateManifestDto),
    UpToDate { current: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpdateDownloadProgress {
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlatformCapabilitiesDto {
    pub supports_auto_paste: bool,
    pub supports_native_ocr: bool,
    pub supports_sensitive_filter: bool,
}

impl PlatformCapabilitiesDto {
    pub fn current() -> Self {
        Self {
            supports_auto_paste: cfg!(target_os = "windows"),
            supports_native_ocr: cfg!(any(target_os = "windows", target_os = "macos")),
            supports_sensitive_filter: cfg!(any(target_os = "windows", target_os = "macos")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsSnapshot {
    pub general: GeneralSettingsDto,
    pub autostart_actual: bool,
    pub glass_opacity_pct: u8,
    pub ui_scale_pct: u8,
    pub email: EmailRelayConfig,
    pub ai: AiSettingsDto,
    pub ocr: OcrSettingsDto,
    pub collector: CollectorSettingsDto,
    pub share_relay: crate::share_settings::ShareRelaySettingsDto,
    pub storage: StorageSummaryDto,
    pub capabilities: PlatformCapabilitiesDto,
}

