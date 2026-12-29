//! Pure UI-facing Settings DTOs and `SettingsPresenter` controller.
//! Centralizes config validation, secret masking, multi-provider credential isolation,
//! Collector/AI/OCR testing, DB maintenance, and updater orchestration inside `qollect-presenter`.

use std::path::PathBuf;
use std::sync::Arc;

use qollect_core::ai::{AIConfig, AIProvider, AIService};
use qollect_core::config::{CollectorConfig, GeneralConfig};
use qollect_core::email::{EmailRelayConfig, EmailService};
use qollect_core::ocr::{OcrConfig, OcrEngineMode};
use qollect_core::updater::{DownloadProgress, UpdateCheckOutcome, UpdateManifest};

use crate::actions::PresenterAction;
use crate::presenter::QollectPresenter;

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

    fn from_core(provider: &AIProvider) -> Self {
        match provider {
            AIProvider::SiliconFlow => Self::SiliconFlow,
            AIProvider::Volcano => Self::Volcano,
            AIProvider::Alibaba => Self::Alibaba,
            AIProvider::OpenAI => Self::OpenAI,
            AIProvider::Gemini => Self::Gemini,
            AIProvider::Custom { .. } => Self::Custom,
        }
    }

    fn to_core(self, custom_base_url: &str) -> AIProvider {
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

    fn from_core(cfg: &AIConfig) -> Self {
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
    fn from_core(c: &CollectorConfig) -> Self {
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsSnapshot {
    pub general: GeneralSettingsDto,
    pub autostart_actual: bool,
    pub email: EmailRelayConfig,
    pub ai: AiSettingsDto,
    pub ocr: OcrSettingsDto,
    pub collector: CollectorSettingsDto,
    pub share_relay: crate::share_settings::ShareRelaySettingsDto,
    pub storage: StorageSummaryDto,
}

/// Framework-agnostic Settings controller backed by `QollectPresenter`.
#[derive(Clone)]
pub struct SettingsPresenter {
    pub(crate) presenter: Arc<QollectPresenter>,
}

impl SettingsPresenter {
    pub fn new(presenter: Arc<QollectPresenter>) -> Self {
        Self { presenter }
    }

    pub fn load_snapshot_sync(&self) -> SettingsSnapshot {
        let mgr = self.presenter.manager();
        let data_dir_display = mgr.data_dir().to_string_lossy().to_string();
        let port = self.presenter.system_port();
        qollect_core::async_rt::block_on(async move {
            let general = mgr.load_general_config().await.unwrap_or_default();
            let autostart_actual = if port.has_native_autostart() {
                port.is_autostart_enabled()
            } else {
                general.autostart_enabled
            };
            let email = mgr
                .load_email_relay_config()
                .await
                .unwrap_or_default()
                .masked_for_client();
            let ai = mgr.load_ai_config().await.unwrap_or_default();
            let ocr = mgr.load_ocr_config().await.unwrap_or_default();
            let collector = mgr.load_collector_config().await.unwrap_or_default();
            let share_relay = mgr.load_share_relay_config().await.unwrap_or_default();
            let (active_count, db_bytes) = mgr.get_storage_summary().await;
            SettingsSnapshot {
                general: GeneralSettingsDto::from(general),
                autostart_actual,
                email,
                ai: AiSettingsDto::from_core(&ai),
                ocr: OcrSettingsDto::from(ocr),
                collector: CollectorSettingsDto::from_core(&collector),
                share_relay: crate::share_settings::ShareRelaySettingsDto::from_core(&share_relay),
                storage: StorageSummaryDto {
                    active_count,
                    db_bytes,
                    data_dir_display,
                },
            }
        })
    }

    pub fn window_corner_radius_px(&self) -> f32 {
        self.presenter.window_corner_radius_px()
    }

    pub fn default_toggle_shortcut(&self) -> &'static str {
        crate::ports::DEFAULT_TOGGLE_SHORTCUT
    }

    pub fn validate_hotkey(&self, raw: &str) -> Result<String, String> {
        self.presenter.system_port().parse_and_validate_hotkey(raw)
    }

    pub fn suspend_hotkey_for_recording(&self) {
        self.presenter.system_port().suspend_global_hotkey();
    }

    pub fn restore_hotkey(&self, enabled: bool, shortcut: &str) {
        self.presenter
            .system_port()
            .restore_global_hotkey(enabled, shortcut);
    }

    pub fn launch_installer_and_quit(&self, installer_path: &std::path::Path) -> Result<(), String> {
        self.presenter
            .system_port()
            .launch_installer_and_quit(installer_path)
    }

    /// Atomically update OS autostart and persist `GeneralSettingsDto`, rolling back the OS change on DB failure.
    pub async fn toggle_autostart_async(
        &self,
        mut base: GeneralSettingsDto,
        enabled: bool,
    ) -> crate::error::PresenterResult<GeneralSettingsDto> {
        let port = self.presenter.system_port();
        port.set_autostart(enabled)
            .map_err(crate::error::PresenterError::internal)?;
        base.autostart_enabled = enabled;
        match self.save_general_async(base).await {
            Ok(saved) => Ok(saved),
            Err(err) => {
                let _ = port.set_autostart(!enabled);
                Err(err)
            }
        }
    }

    /// Validate, rebind OS global hotkey (with rollback on failure), and persist `GeneralSettingsDto`.
    pub async fn apply_hotkey_async(
        &self,
        mut base: GeneralSettingsDto,
        enabled: bool,
        raw_shortcut: String,
    ) -> crate::error::PresenterResult<GeneralSettingsDto> {
        let locale = crate::i18n::Locale::from_tag(&base.language);
        let s = crate::i18n::settings::settings_text(locale);
        let port = self.presenter.system_port();
        let trimmed = raw_shortcut.trim().to_ascii_lowercase();
        if trimmed.is_empty() {
            port.restore_global_hotkey(base.toggle_window_shortcut_enabled, &base.toggle_window_shortcut);
            return Err(crate::error::PresenterError::validation_detail(
                crate::i18n::errors::ErrorMessageKey::InvalidInput,
                s.toast_hk_empty,
            ));
        }
        let canonical = if enabled {
            match port.parse_and_validate_hotkey(&trimmed) {
                Ok(c) => c,
                Err(_) => {
                    port.restore_global_hotkey(
                        base.toggle_window_shortcut_enabled,
                        &base.toggle_window_shortcut,
                    );
                    return Err(crate::error::PresenterError::validation_detail(
                        crate::i18n::errors::ErrorMessageKey::InvalidInput,
                        crate::i18n::settings::unsupported_hotkey(locale, &trimmed),
                    ));
                }
            }
        } else {
            trimmed
        };
        let prev_enabled = base.toggle_window_shortcut_enabled;
        let prev_shortcut = base.toggle_window_shortcut.clone();
        if let Err(err) = port.rebind_global_hotkey(enabled, &canonical) {
            let _ = port.rebind_global_hotkey(prev_enabled, &prev_shortcut);
            return Err(crate::error::PresenterError::internal(err));
        }
        base.toggle_window_shortcut_enabled = enabled;
        base.toggle_window_shortcut = canonical;
        match self.save_general_async(base).await {
            Ok(saved) => Ok(saved),
            Err(err) => {
                let _ = port.rebind_global_hotkey(prev_enabled, &prev_shortcut);
                Err(err)
            }
        }
    }

    pub async fn save_general_async(
        &self,
        dto: GeneralSettingsDto,
    ) -> crate::error::PresenterResult<GeneralSettingsDto> {
        let mut cfg = GeneralConfig::from(&dto);
        cfg.validate();
        qollect_core::platform::clipboard_trait::set_ignore_sensitive_clipboard(
            cfg.ignore_sensitive_clipboard_enabled,
        );
        let mgr = Arc::clone(self.presenter.manager());
        let presenter = Arc::clone(&self.presenter);
        let cfg_save = cfg.clone();
        qollect_core::async_rt::run_on_tokio(async move {
            mgr.save_general_config(&cfg_save)
                .await
                .map_err(crate::error::PresenterError::storage)?;
            let _ = presenter.dispatch(PresenterAction::RefreshFromCore).await;
            Ok::<_, crate::error::PresenterError>(())
        })
        .await
        .map_err(crate::error::PresenterError::internal)??;
        Ok(GeneralSettingsDto::from(cfg))
    }

    pub async fn validate_and_save_cleanup_policy_async(
        &self,
        base: GeneralSettingsDto,
        max_items_raw: String,
        max_days_raw: String,
    ) -> crate::error::PresenterResult<GeneralSettingsDto> {
        let items = max_items_raw.trim().parse::<u32>().map_err(|_| {
            crate::error::PresenterError::validation(
                crate::i18n::errors::ErrorMessageKey::CleanupMaxItemsInvalid,
                None,
            )
        })?;
        if !(100..=999_999).contains(&items) {
            return Err(crate::error::PresenterError::validation(
                crate::i18n::errors::ErrorMessageKey::CleanupMaxItemsOutOfRange,
                None,
            ));
        }
        let days = max_days_raw.trim().parse::<u32>().map_err(|_| {
            crate::error::PresenterError::validation(
                crate::i18n::errors::ErrorMessageKey::CleanupMaxAgeInvalid,
                None,
            )
        })?;
        if !(1..=3650).contains(&days) {
            return Err(crate::error::PresenterError::validation(
                crate::i18n::errors::ErrorMessageKey::CleanupMaxAgeOutOfRange,
                None,
            ));
        }
        let mut next = base;
        next.cleanup_max_items = items;
        next.cleanup_max_age_days = days;
        self.save_general_async(next).await
    }

    pub async fn save_or_test_ai_async(
        &self,
        req: AiSaveRequest,
        test_only: bool,
    ) -> crate::error::PresenterResult<(AiSettingsDto, String)> {
        let locale = crate::i18n::Locale::from_tag(&self.presenter.snapshot().language);
        let mgr = Arc::clone(self.presenter.manager());
        qollect_core::async_rt::run_on_tokio(async move {
            let mut cfg = mgr.load_ai_config().await.unwrap_or_default();
            cfg.enabled = req.enabled;
            cfg.current_provider = req.provider.to_core(&req.custom_base_url);
            let key_raw = req.api_key_input.trim().to_string();
            let final_key = if key_raw.is_empty() || key_raw == SECRET_MASK_SENTINEL {
                cfg.get_current_api_key()
            } else {
                key_raw
            };
            let model_raw = req.model_input.trim().to_string();
            let final_model = if model_raw.is_empty() {
                cfg.current_provider.default_model()
            } else {
                model_raw
            };
            cfg.set_current_credentials(final_key, final_model);

            if test_only {
                let svc = AIService::new(cfg.clone());
                svc.test_connection()
                    .await
                    .map_err(crate::error::PresenterError::network)?;
                Ok((
                    AiSettingsDto::from_core(&cfg),
                    crate::i18n::settings::settings_text(locale).ai_test_ok.to_string(),
                ))
            } else {
                mgr.save_ai_config(&cfg)
                    .await
                    .map_err(crate::error::PresenterError::storage)?;
                Ok((
                    AiSettingsDto::from_core(&cfg),
                    crate::i18n::settings::settings_text(locale).ai_saved_ok.to_string(),
                ))
            }
        })
        .await
        .map_err(crate::error::PresenterError::internal)?
    }

    pub async fn save_or_test_ocr_async(
        &self,
        req: OcrSaveRequest,
        test_only: bool,
    ) -> crate::error::PresenterResult<(OcrSettingsDto, String)> {
        let locale = crate::i18n::Locale::from_tag(&self.presenter.snapshot().language);
        let mgr = Arc::clone(self.presenter.manager());
        qollect_core::async_rt::run_on_tokio(async move {
            let stored = mgr.load_ocr_config().await.unwrap_or_default();
            let raw_url = req.ai_vision_base_url.trim();
            let ai_vision_base_url = if raw_url.is_empty() {
                None
            } else {
                Some(
                    qollect_core::ai::validate_ai_base_url(raw_url)
                        .map_err(|e| crate::error::PresenterError::validation_detail(crate::i18n::errors::ErrorMessageKey::InvalidInput, e))?,
                )
            };
            let ai_vision_api_key = if req.clear_vision_api_key {
                None
            } else {
                let raw_key = req.ai_vision_api_key_input.trim();
                if raw_key.is_empty() || raw_key == SECRET_MASK_SENTINEL {
                    stored.ai_vision_api_key.filter(|k| !k.trim().is_empty())
                } else {
                    Some(raw_key.to_string())
                }
            };
            let raw_model = req.ai_vision_model.trim();
            let cfg = OcrConfig {
                enabled: req.enabled,
                engine: match req.engine {
                    OcrEngineKind::Native => OcrEngineMode::Native,
                    OcrEngineKind::AiVision => OcrEngineMode::AiVision,
                },
                ai_vision_base_url,
                ai_vision_api_key,
                ai_vision_model: (!raw_model.is_empty()).then(|| raw_model.to_string()),
                auto_ocr: req.auto_ocr,
                language: req.language,
            };
            if test_only {
                let msg = mgr.test_ocr_config_async(&cfg).await.map_err(crate::error::PresenterError::internal)?;
                Ok((OcrSettingsDto::from(cfg), msg))
            } else {
                mgr.save_ocr_config(&cfg).await.map_err(crate::error::PresenterError::storage)?;
                Ok((OcrSettingsDto::from(cfg), crate::i18n::settings::settings_text(locale).ocr_saved_ok.to_string()))
            }
        })
        .await
        .map_err(crate::error::PresenterError::internal)?
    }

    /// [CORE MANDATORY FEATURE — DO NOT REMOVE] Save or test intranet SMTP email relay config.
    pub async fn save_or_test_email_async(
        &self,
        mut cfg: EmailRelayConfig,
        test_only: bool,
    ) -> crate::error::PresenterResult<(EmailRelayConfig, String)> {
        let locale = crate::i18n::Locale::from_tag(&self.presenter.snapshot().language);
        let mgr = Arc::clone(self.presenter.manager());
        qollect_core::async_rt::run_on_tokio(async move {
            let stored = mgr.load_email_relay_config().await.unwrap_or_default();
            cfg.resolve_password_with_stored(&stored.password);
            if test_only {
                cfg.validate_connection_fields().map_err(|e| {
                    crate::error::PresenterError::validation_detail(
                        crate::i18n::errors::ErrorMessageKey::InvalidInput,
                        e,
                    )
                })?;
                let msg = EmailService::test_connection(&cfg, None).await.map_err(|e| {
                    crate::error::PresenterError::validation_detail(
                        crate::i18n::errors::ErrorMessageKey::EmailTestFailed,
                        e,
                    )
                })?;
                Ok((cfg.masked_for_client(), msg))
            } else {
                cfg.validate().map_err(|e| {
                    crate::error::PresenterError::validation_detail(
                        crate::i18n::errors::ErrorMessageKey::InvalidInput,
                        e,
                    )
                })?;
                mgr.save_email_relay_config(&cfg).await.map_err(|e| {
                    crate::error::PresenterError::validation_detail(
                        crate::i18n::errors::ErrorMessageKey::EmailConfigSaveFailed,
                        e,
                    )
                })?;
                Ok((
                    cfg.masked_for_client(),
                    crate::i18n::email::email_text(locale).saved_config.to_string(),
                ))
            }
        })
        .await
        .map_err(crate::error::PresenterError::internal)?
    }

    pub async fn save_or_test_collector_async(
        &self,
        req: CollectorSaveRequest,
        test_only: bool,
    ) -> crate::error::PresenterResult<(CollectorSettingsDto, String)> {
        let locale = crate::i18n::Locale::from_tag(&self.presenter.snapshot().language);
        let mgr = Arc::clone(self.presenter.manager());
        qollect_core::async_rt::run_on_tokio(async move {
            let mut cfg = mgr.load_collector_config().await.unwrap_or_default();
            cfg.enabled = req.enabled;
            cfg.endpoint = req.endpoint_input.trim().to_string();
            let token_raw = req.token_input.trim().to_string();
            cfg.token = if token_raw.is_empty() || token_raw == SECRET_MASK_SENTINEL {
                cfg.token
            } else {
                token_raw
            };
            cfg.validate();
            if cfg.enabled
                && !cfg.endpoint.is_empty()
                && !qollect_core::collector::is_allowed_collector_endpoint(&cfg.endpoint)
            {
                return Err(crate::error::PresenterError::validation(
                    crate::i18n::errors::ErrorMessageKey::CollectorHttpsRequired,
                    None,
                ));
            }
            if test_only {
                qollect_core::collector::test_connection(&cfg)
                    .await
                    .map_err(crate::error::PresenterError::network)?;
                Ok((
                    CollectorSettingsDto::from_core(&cfg),
                    crate::i18n::settings::settings_text(locale).col_test_ok.to_string(),
                ))
            } else {
                mgr.save_collector_config(&cfg)
                    .await
                    .map_err(crate::error::PresenterError::storage)?;
                Ok((
                    CollectorSettingsDto::from_core(&cfg),
                    crate::i18n::settings::settings_text(locale).col_saved_ok.to_string(),
                ))
            }
        })
        .await
        .map_err(crate::error::PresenterError::internal)?
    }

    pub async fn sync_collector_now_async(
        &self,
    ) -> crate::error::PresenterResult<CollectorSyncSummary> {
        let mgr = Arc::clone(self.presenter.manager());
        let res = qollect_core::async_rt::run_on_tokio(async move {
            mgr.sync_collector_items()
                .await
                .map_err(crate::error::PresenterError::network)
        })
        .await
        .map_err(crate::error::PresenterError::internal)??;
        Ok(CollectorSyncSummary {
            uploaded: res.uploaded,
            today_uploaded: res.today_uploaded,
            pending: res.pending,
        })
    }

    pub async fn compact_database_async(
        &self,
    ) -> crate::error::PresenterResult<StorageSummaryDto> {
        let mgr = Arc::clone(self.presenter.manager());
        let data_dir_display = mgr.data_dir().to_string_lossy().to_string();
        let (active_count, db_bytes) = qollect_core::async_rt::run_on_tokio(async move {
            mgr.compact_database()
                .await
                .map_err(crate::error::PresenterError::storage)?;
            Ok::<_, crate::error::PresenterError>(mgr.get_storage_summary().await)
        })
        .await
        .map_err(crate::error::PresenterError::internal)??;
        Ok(StorageSummaryDto {
            active_count,
            db_bytes,
            data_dir_display,
        })
    }

    pub fn open_data_folder_sync(&self) -> crate::error::PresenterResult<()> {
        let dir = self.presenter.manager().data_dir();
        qollect_core::core::safe_open::open_directory_safely(dir)
            .map_err(crate::error::PresenterError::internal)
    }

    pub async fn export_json_backup_async(
        &self,
        dest_path: PathBuf,
    ) -> crate::error::PresenterResult<BackupExportSummary> {
        let mgr = Arc::clone(self.presenter.manager());
        let stats = qollect_core::async_rt::run_on_tokio(async move {
            mgr.export_json_backup(&dest_path)
                .await
                .map_err(crate::error::PresenterError::storage)
        })
        .await
        .map_err(crate::error::PresenterError::internal)??;
        Ok(BackupExportSummary {
            exported_count: stats.exported_count,
            skipped_binary_count: stats.skipped_binary_count,
        })
    }

    pub async fn import_json_backup_async(
        &self,
        src_path: PathBuf,
    ) -> crate::error::PresenterResult<BackupImportSummary> {
        let mgr = Arc::clone(self.presenter.manager());
        let presenter = Arc::clone(&self.presenter);
        let data_dir_display = mgr.data_dir().to_string_lossy().to_string();
        let (stats, active_count, db_bytes) = qollect_core::async_rt::run_on_tokio(async move {
            let stats = mgr
                .import_json_backup(&src_path)
                .await
                .map_err(crate::error::PresenterError::storage)?;
            let _ = presenter.dispatch(PresenterAction::RefreshFromCore).await;
            let (count, bytes) = mgr.get_storage_summary().await;
            Ok::<_, crate::error::PresenterError>((stats, count, bytes))
        })
        .await
        .map_err(crate::error::PresenterError::internal)??;
        Ok(BackupImportSummary {
            imported_count: stats.imported_count,
            merged_count: stats.merged_count,
            skipped_count: stats.skipped_count,
            storage: StorageSummaryDto {
                active_count,
                db_bytes,
                data_dir_display,
            },
        })
    }

    pub async fn clear_all_data_async(
        &self,
    ) -> crate::error::PresenterResult<StorageSummaryDto> {
        let mgr = Arc::clone(self.presenter.manager());
        let presenter = Arc::clone(&self.presenter);
        let data_dir = mgr.data_dir().to_path_buf();
        let data_dir_display = data_dir.to_string_lossy().to_string();
        let (active_count, db_bytes) = qollect_core::async_rt::run_on_tokio(async move {
            mgr.clear_all_data()
                .await
                .map_err(crate::error::PresenterError::storage)?;
            let (scrubbed, seq) = presenter.mutate_ui_prefs(|prefs| {
                prefs.recent_searches.clear();
                prefs.collection_recent_searches.clear();
                prefs.quick_note_draft.clear();
            });
            presenter.save_ui_prefs_now(&scrubbed, seq).await;
            presenter.clear_ephemeral_ui_state().await;
            let _ = presenter.dispatch(PresenterAction::RefreshFromCore).await;
            Ok::<_, crate::error::PresenterError>(mgr.get_storage_summary().await)
        })
        .await
        .map_err(crate::error::PresenterError::internal)??;
        Ok(StorageSummaryDto {
            active_count,
            db_bytes,
            data_dir_display,
        })
    }

    pub async fn check_for_update_async(
        &self,
        current_version: String,
    ) -> crate::error::PresenterResult<UpdateCheckResult> {
        let outcome = qollect_core::async_rt::run_on_tokio(async move {
            qollect_core::updater::check_for_update(&current_version)
                .await
                .map_err(crate::error::PresenterError::network)
        })
        .await
        .map_err(crate::error::PresenterError::internal)??;
        Ok(match outcome {
            UpdateCheckOutcome::Available(manifest) => {
                UpdateCheckResult::Available(UpdateManifestDto::from(manifest))
            }
            UpdateCheckOutcome::UpToDate { current } => UpdateCheckResult::UpToDate { current },
        })
    }

    pub async fn download_and_verify_update_async(
        &self,
        manifest: UpdateManifestDto,
        on_progress: impl Fn(UpdateDownloadProgress) + Send + Sync + 'static,
    ) -> crate::error::PresenterResult<PathBuf> {
        let dest_dir = self.presenter.manager().data_dir().join("updates");
        let core_manifest = UpdateManifest::from(&manifest);
        qollect_core::async_rt::run_on_tokio(async move {
            qollect_core::updater::download_and_verify_installer(
                &core_manifest,
                &dest_dir,
                |p: DownloadProgress| {
                    on_progress(UpdateDownloadProgress {
                        downloaded_bytes: p.downloaded_bytes,
                        total_bytes: p.total_bytes,
                    });
                },
            )
            .await
            .map_err(crate::error::PresenterError::network)
        })
        .await
        .map_err(crate::error::PresenterError::internal)?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use parking_lot::Mutex;
    use qollect_core::core::models::{ClipboardContent, WindowMetadata};
    use qollect_core::platform::clipboard_trait::{
        ClipboardCallback, ClipboardError, PlatformClipboard,
    };
    use qollect_core::repository::clipboard_repo::ClipboardRepository;
    use qollect_core::repository::config_repo::ConfigRepository;
    use std::sync::OnceLock;

    struct DummyClipboard;

    #[async_trait]
    impl PlatformClipboard for DummyClipboard {
        fn register_listener(&self, _callback: ClipboardCallback) -> Result<(), ClipboardError> {
            Ok(())
        }
        async fn get_content(&self) -> Result<ClipboardContent, ClipboardError> {
            Ok(ClipboardContent::Text(String::new()))
        }
        async fn set_content(&self, _content: ClipboardContent) -> Result<(), ClipboardError> {
            Ok(())
        }
        fn get_active_window_info(&self) -> Result<WindowMetadata, ClipboardError> {
            Ok(WindowMetadata {
                source_app: "settings-test".to_string(),
                window_title: "Test".to_string(),
                source_url: None,
                is_self: false,
            })
        }
        async fn clear(&self) -> Result<(), ClipboardError> {
            Ok(())
        }
    }

    fn ensure_rt() -> &'static tokio::runtime::Runtime {
        static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
        let rt = RT.get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("build settings test tokio runtime")
        });
        qollect_core::async_rt::init_runtime_handle(rt.handle().clone());
        rt
    }

    struct Rig {
        dir: PathBuf,
        presenter: Arc<QollectPresenter>,
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn build_rig() -> Rig {
        let rt = ensure_rt();
        let dir = std::env::temp_dir().join(format!("qollect-settings-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("settings.db");
        let presenter = rt.block_on(async {
            let repo = ClipboardRepository::new(db_path).await.unwrap();
            let config_repo = Arc::new(ConfigRepository::new(repo.pool().clone()));
            config_repo.init_table().await.unwrap();
            let bridge = crate::presenter::PresenterEventBridge::new();
            let mgr = Arc::new(qollect_core::core::clipboard_manager::ClipboardManager::new(
                Arc::new(DummyClipboard),
                repo,
                config_repo,
                dir.clone(),
                Arc::new(Mutex::new(AIConfig::default())),
                Arc::new(Mutex::new(None)),
                bridge.as_event_sink(),
            ));
            let p = QollectPresenter::new(mgr);
            bridge.bind(&p);
            p
        });
        Rig { dir, presenter }
    }

    #[test]
    fn cleanup_policy_validation_enforces_bounds_and_persists_valid_values() {
        let rig = build_rig();
        let rt = ensure_rt();
        let settings = rig.presenter.settings();
        let base = settings.load_snapshot_sync().general;

        rt.block_on(async {
            assert!(settings.validate_and_save_cleanup_policy_async(base.clone(), "0".into(), "30".into()).await.is_err());
            assert!(settings.validate_and_save_cleanup_policy_async(base.clone(), "abc".into(), "30".into()).await.is_err());
            assert!(settings.validate_and_save_cleanup_policy_async(base.clone(), "500".into(), "0".into()).await.is_err());
            assert!(settings.validate_and_save_cleanup_policy_async(base.clone(), "500".into(), "9999".into()).await.is_err());

            let saved = settings
                .validate_and_save_cleanup_policy_async(base, "1200".into(), "45".into())
                .await
                .expect("valid cleanup policy");
            assert_eq!(saved.cleanup_max_items, 1200);
            assert_eq!(saved.cleanup_max_age_days, 45);
        });
        let reloaded = settings.load_snapshot_sync().general;
        assert_eq!(reloaded.cleanup_max_items, 1200);
        assert_eq!(reloaded.cleanup_max_age_days, 45);
    }

    #[test]
    fn ai_secret_mask_preservation_and_multi_provider_isolation() {
        let rig = build_rig();
        let rt = ensure_rt();
        let settings = rig.presenter.settings();

        rt.block_on(async {
            let (sf, _) = settings
                .save_or_test_ai_async(
                    AiSaveRequest {
                        enabled: true,
                        provider: AiProviderKind::SiliconFlow,
                        custom_base_url: String::new(),
                        api_key_input: "sk-sf-secret".to_string(),
                        model_input: String::new(),
                    },
                    false,
                )
                .await
                .unwrap();
            assert!(sf.has_api_key);
            assert_eq!(sf.model, AiProviderKind::SiliconFlow.default_model());

            let (oa, _) = settings
                .save_or_test_ai_async(
                    AiSaveRequest {
                        enabled: true,
                        provider: AiProviderKind::OpenAI,
                        custom_base_url: String::new(),
                        api_key_input: "sk-openai-secret".to_string(),
                        model_input: "gpt-4o-mini".to_string(),
                    },
                    false,
                )
                .await
                .unwrap();
            assert!(oa.has_api_key);
            assert!(oa.profile_for(AiProviderKind::SiliconFlow).unwrap().has_api_key);

            // Blank or sentinel mask preserves existing target provider key without clobbering others.
            let (sf_keep, _) = settings
                .save_or_test_ai_async(
                    AiSaveRequest {
                        enabled: true,
                        provider: AiProviderKind::SiliconFlow,
                        custom_base_url: String::new(),
                        api_key_input: SECRET_MASK_SENTINEL.to_string(),
                        model_input: "Qwen/Qwen2.5-14B-Instruct".to_string(),
                    },
                    false,
                )
                .await
                .unwrap();
            assert!(sf_keep.has_api_key);
            assert_eq!(sf_keep.model, "Qwen/Qwen2.5-14B-Instruct");
            let stored = rig.presenter.manager().load_ai_config().await.unwrap();
            assert_eq!(stored.get_current_api_key(), "sk-sf-secret");
            assert!(
                sf_keep
                    .profile_for(AiProviderKind::OpenAI)
                    .unwrap()
                    .has_api_key
            );
        });
    }

    #[test]
    fn collector_enforces_https_and_preserves_masked_token() {
        let rig = build_rig();
        let rt = ensure_rt();
        let settings = rig.presenter.settings();

        rt.block_on(async {
            let err = settings
                .save_or_test_collector_async(
                    CollectorSaveRequest {
                        enabled: true,
                        endpoint_input: "http://remote.example.com/v1/clipboard-events".to_string(),
                        token_input: "tok-123".to_string(),
                    },
                    false,
                )
                .await
                .unwrap_err();
            assert!(err.localized(crate::i18n::Locale::EnUs).contains("HTTPS"));

            let (saved, _) = settings
                .save_or_test_collector_async(
                    CollectorSaveRequest {
                        enabled: true,
                        endpoint_input: "https://collector.example.com/ingest".to_string(),
                        token_input: "tok-secret".to_string(),
                    },
                    false,
                )
                .await
                .unwrap();
            assert!(saved.has_token);

            let (kept, _) = settings
                .save_or_test_collector_async(
                    CollectorSaveRequest {
                        enabled: true,
                        endpoint_input: "https://collector.example.com/ingest/".to_string(),
                        token_input: String::new(),
                    },
                    false,
                )
                .await
                .unwrap();
            assert!(kept.has_token);
            let stored = rig.presenter.manager().load_collector_config().await.unwrap();
            assert_eq!(stored.token, "tok-secret");
            assert_eq!(stored.endpoint, "https://collector.example.com/ingest");
        });
    }

    #[test]
    fn general_settings_save_updates_sensitive_flag_and_refreshes_presenter() {
        let rig = build_rig();
        let rt = ensure_rt();
        let settings = rig.presenter.settings();
        let mut dto = settings.load_snapshot_sync().general;
        dto.language = "en-US".to_string();
        dto.ignore_sensitive_clipboard_enabled = false;
        dto.theme_mode = "invalid-mode".to_string();

        let saved = rt.block_on(settings.save_general_async(dto)).unwrap();
        assert_eq!(saved.theme_mode, "system");
        assert!(!saved.ignore_sensitive_clipboard_enabled);
        assert_eq!(rig.presenter.snapshot().language, "en-US");
    }

    #[test]
    fn clear_all_data_scrubs_ui_state_plaintext_and_preserves_layout_prefs() {
        let rig = build_rig();
        let rt = ensure_rt();
        let settings = rig.presenter.settings();
        rig.presenter.update_ui_prefs_async(|prefs| {
            prefs.density = crate::model::WindowDensity::Mini;
            prefs.glass_opacity = Some(0.82);
            prefs.recent_searches = vec!["secret keyword".to_string()];
            prefs.collection_recent_searches = vec!["fav secret".to_string()];
            prefs.quick_note_draft = "unsaved draft".to_string();
        });

        rt.block_on(async {
            settings.clear_all_data_async().await.expect("clear all data");
            tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        });

        let after = rig.presenter.load_ui_prefs();
        assert_eq!(after.density, crate::model::WindowDensity::Mini);
        assert_eq!(after.glass_opacity, Some(0.82));
        assert!(after.recent_searches.is_empty());
        assert!(after.collection_recent_searches.is_empty());
        assert!(after.quick_note_draft.is_empty());

        let persisted: crate::model::UiLayoutPrefs = rt.block_on(async {
            let raw = rig
                .presenter
                .manager()
                .config_repo()
                .load_raw_config_value(crate::model::UI_PREFS_CONFIG_KEY)
                .await
                .unwrap()
                .expect("ui_prefs persisted in SQLite app_config");
            serde_json::from_str(&raw).unwrap()
        });
        assert_eq!(persisted, after);
    }

    #[test]
    fn json_backup_export_and_import_via_settings_presenter() {
        let rig = build_rig();
        let rt = ensure_rt();
        let settings = rig.presenter.settings();
        let backup_file = rig.dir.join("export.json");

        rt.block_on(async {
            let meta = qollect_core::core::models::WindowMetadata {
                source_app: "Editor".to_string(),
                window_title: "note.md".to_string(),
                source_url: Some("https://example.org/docs".to_string()),
                is_self: false,
            };
            let mut item =
                qollect_core::core::models::ClipboardItem::new_text("backup payload".into(), meta);
            item.is_favorite = true;
            rig.presenter.manager().insert_item(&item).await.unwrap();

            let exp = settings
                .export_json_backup_async(backup_file.clone())
                .await
                .unwrap();
            assert_eq!(exp.exported_count, 1);

            settings.clear_all_data_async().await.unwrap();
            assert_eq!(rig.presenter.snapshot().cards.len(), 0);

            let imp = settings.import_json_backup_async(backup_file).await.unwrap();
            assert_eq!(imp.imported_count, 1);
            assert_eq!(imp.storage.active_count, 1);
            assert_eq!(rig.presenter.snapshot().cards.len(), 1);
            assert!(rig.presenter.snapshot().cards[0].is_collection_favorite);
        });
    }

    #[test]
    fn ocr_ai_vision_config_persists_and_refreshes_when_ai_config_updates() {
        let rig = build_rig();
        let rt = ensure_rt();
        let settings = rig.presenter.settings();

        rt.block_on(async {
            // Save AI credentials first so AiVision OCR can reuse them.
            let _ = settings
                .save_or_test_ai_async(
                    AiSaveRequest {
                        enabled: true,
                        provider: AiProviderKind::OpenAI,
                        custom_base_url: String::new(),
                        api_key_input: "sk-initial".to_string(),
                        model_input: "gpt-4o-mini".to_string(),
                    },
                    false,
                )
                .await
                .unwrap();

            let (saved_ocr, _) = settings
                .save_or_test_ocr_async(
                    OcrSaveRequest {
                        enabled: true,
                        engine: OcrEngineKind::AiVision,
                        ai_vision_base_url: "https://api.siliconflow.cn/v1/".to_string(),
                        ai_vision_api_key_input: "sk-ocr-secret".to_string(),
                        clear_vision_api_key: false,
                        ai_vision_model: "gpt-4o".to_string(),
                        auto_ocr: true,
                        language: "chi_sim+eng".to_string(),
                    },
                    false,
                )
                .await
                .unwrap();
            assert_eq!(saved_ocr.engine, OcrEngineKind::AiVision);
            assert_eq!(saved_ocr.ai_vision_base_url, "https://api.siliconflow.cn/v1");
            assert!(saved_ocr.has_vision_api_key);
            assert_eq!(saved_ocr.ai_vision_model, "gpt-4o");

            // Blank / masked API key preserves stored secret
            let (kept_ocr, _) = settings
                .save_or_test_ocr_async(
                    OcrSaveRequest {
                        enabled: true,
                        engine: OcrEngineKind::AiVision,
                        ai_vision_base_url: "https://api.siliconflow.cn/v1".to_string(),
                        ai_vision_api_key_input: SECRET_MASK_SENTINEL.to_string(),
                        clear_vision_api_key: false,
                        ai_vision_model: "Qwen/Qwen3-VL-32B-Instruct".to_string(),
                        auto_ocr: true,
                        language: "chi_sim+eng".to_string(),
                    },
                    false,
                )
                .await
                .unwrap();
            assert!(kept_ocr.has_vision_api_key);
        });

        let reloaded = settings.load_snapshot_sync().ocr;
        assert_eq!(reloaded.engine, OcrEngineKind::AiVision);
        assert_eq!(reloaded.ai_vision_base_url, "https://api.siliconflow.cn/v1");
        assert!(reloaded.has_vision_api_key);
        assert_eq!(reloaded.ai_vision_model, "Qwen/Qwen3-VL-32B-Instruct");

        rt.block_on(async {
            // Updating AI config rebuilds the cached AI Vision OCR service cleanly.
            let _ = settings
                .save_or_test_ai_async(
                    AiSaveRequest {
                        enabled: true,
                        provider: AiProviderKind::OpenAI,
                        custom_base_url: String::new(),
                        api_key_input: "sk-rotated".to_string(),
                        model_input: "gpt-4o-mini".to_string(),
                    },
                    false,
                )
                .await
                .unwrap();
            let stored_ai = rig.presenter.manager().load_ai_config().await.unwrap();
            assert_eq!(stored_ai.get_current_api_key(), "sk-rotated");
            let stored_ocr = rig.presenter.manager().load_ocr_config().await.unwrap();
            assert_eq!(stored_ocr.engine, OcrEngineMode::AiVision);
        });
    }

    #[test]
    fn email_relay_settings_mask_password_preserve_secret_and_validate_encryption() {
        let rig = build_rig();
        let rt = ensure_rt();
        let settings = rig.presenter.settings();

        rt.block_on(async {
            let mut cfg = EmailRelayConfig::default();
            cfg.enabled = true;
            cfg.smtp_host = "smtp.intranet.local".to_string();
            cfg.smtp_port = 465;
            cfg.encryption = "tls".to_string();
            cfg.allow_insecure_certs = true;
            cfg.from_address = "me@intranet.local".to_string();
            cfg.password = "smtp-secret-123".to_string();
            cfg.default_recipients = vec!["self@intranet.local".to_string()];

            let (masked, _) = settings.save_or_test_email_async(cfg, false).await.unwrap();
            assert_eq!(
                masked.password,
                qollect_core::email::MASKED_EMAIL_PASSWORD
            );

            // Re-saving with masked password keeps the stored secret intact.
            let mut updated = masked;
            updated.smtp_port = 587;
            updated.encryption = "starttls".to_string();
            let (masked2, _) = settings
                .save_or_test_email_async(updated, false)
                .await
                .unwrap();
            assert_eq!(
                masked2.password,
                qollect_core::email::MASKED_EMAIL_PASSWORD
            );

            let stored = rig
                .presenter
                .manager()
                .load_email_relay_config()
                .await
                .unwrap();
            assert_eq!(stored.password, "smtp-secret-123");
            assert_eq!(stored.smtp_port, 587);
            assert!(stored.allow_insecure_certs);

            // Invalid encryption mode rejected.
            let mut bad = stored;
            bad.encryption = "bogus".to_string();
            assert!(settings.save_or_test_email_async(bad, false).await.is_err());
        });
    }

    #[test]
    fn system_port_orchestrates_autostart_and_hotkey_rollback_and_smtp_helpers() {
        struct MockPort {
            autostart: Mutex<bool>,
            fail_autostart: Mutex<bool>,
            rebound: Mutex<Vec<(bool, String)>>,
            fail_next_rebind: Mutex<bool>,
        }

        impl crate::ports::SystemIntegrationPort for MockPort {
            fn has_native_autostart(&self) -> bool {
                true
            }
            fn is_autostart_enabled(&self) -> bool {
                *self.autostart.lock()
            }
            fn set_autostart(&self, enabled: bool) -> Result<(), String> {
                if *self.fail_autostart.lock() {
                    return Err("registry denied".to_string());
                }
                *self.autostart.lock() = enabled;
                Ok(())
            }
            fn parse_and_validate_hotkey(&self, raw: &str) -> Result<String, String> {
                let norm = raw.trim().to_ascii_lowercase();
                if norm == "bad" {
                    Err("invalid".to_string())
                } else {
                    Ok(norm)
                }
            }
            fn rebind_global_hotkey(&self, enabled: bool, shortcut: &str) -> Result<(), String> {
                let mut fail = self.fail_next_rebind.lock();
                if *fail {
                    *fail = false;
                    return Err("already registered".to_string());
                }
                self.rebound.lock().push((enabled, shortcut.to_string()));
                Ok(())
            }
        }

        let rig = build_rig();
        let rt = ensure_rt();
        let port = Arc::new(MockPort {
            autostart: Mutex::new(false),
            fail_autostart: Mutex::new(true),
            rebound: Mutex::new(Vec::new()),
            fail_next_rebind: Mutex::new(false),
        });
        rig.presenter.set_system_port(port.clone());
        let settings = rig.presenter.settings();
        let base = settings.load_snapshot_sync().general;

        // Autostart failure leaves DB untouched.
        let res = rt.block_on(settings.toggle_autostart_async(base.clone(), true));
        assert!(res.is_err());
        assert!(!settings.load_snapshot_sync().autostart_actual);

        *port.fail_autostart.lock() = false;
        let saved = rt
            .block_on(settings.toggle_autostart_async(base.clone(), true))
            .unwrap();
        assert!(saved.autostart_enabled);
        assert!(settings.load_snapshot_sync().autostart_actual);

        // Empty / invalid hotkey rejected.
        assert!(
            rt.block_on(settings.apply_hotkey_async(saved.clone(), true, "   ".into()))
                .is_err()
        );
        assert!(
            rt.block_on(settings.apply_hotkey_async(saved.clone(), true, "bad".into()))
                .is_err()
        );

        // Failed OS rebind rolls back to previous hotkey.
        *port.fail_next_rebind.lock() = true;
        assert!(
            rt.block_on(settings.apply_hotkey_async(saved.clone(), true, "ctrl+shift+v".into()))
                .is_err()
        );
        let last = port.rebound.lock().last().cloned();
        assert_eq!(
            last,
            Some((saved.toggle_window_shortcut_enabled, saved.toggle_window_shortcut.clone()))
        );

        // Valid rebind persists normalized hotkey.
        let hk_saved = rt
            .block_on(settings.apply_hotkey_async(saved, true, "CTRL+ALT+Q".into()))
            .unwrap();
        assert_eq!(hk_saved.toggle_window_shortcut, "ctrl+alt+q");

        // Pure SMTP helpers.
        assert_eq!(
            crate::ports::cycle_smtp_encryption("tls", "465"),
            ("starttls", Some("587"))
        );
        assert_eq!(
            crate::ports::cycle_smtp_encryption("starttls", "587"),
            ("none", Some("25"))
        );
        assert_eq!(
            crate::ports::cycle_smtp_encryption("none", "2525"),
            ("tls", None)
        );
        let mut base_em = EmailRelayConfig::default();
        base_em.password = "keep-me".to_string();
        let merged = crate::ports::build_merged_email_relay_config(
            &base_em,
            true,
            false,
            " smtp.local ",
            "587",
            "starttls",
            " user ",
            "",
            " a@b.c ",
            "x@y.z；m@n.o",
            false,
        );
        assert_eq!(merged.password, "keep-me");
        assert_eq!(merged.smtp_host, "smtp.local");
        assert_eq!(merged.smtp_port, 587);
        assert_eq!(merged.default_recipients, vec!["x@y.z", "m@n.o"]);
    }
}
