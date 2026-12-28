//! Pure UI-facing Settings DTOs and `SettingsPresenter` controller.
//! Centralizes config validation, secret masking, multi-provider credential isolation,
//! Collector/AI/OCR testing, DB maintenance, and updater orchestration inside `qollect-presenter`.

use std::path::PathBuf;
use std::sync::Arc;

use qollect_core::ai::{AIConfig, AIProvider, AIService};
use qollect_core::config::{CollectorConfig, GeneralConfig};
use qollect_core::core::clipboard_manager::ClipboardManager;
use qollect_core::ocr::OcrConfig;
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
        match self {
            Self::SiliconFlow => "硅基流动 (SiliconFlow)",
            Self::Volcano => "火山引擎 (Volcano)",
            Self::Alibaba => "阿里云百炼 (Alibaba)",
            Self::OpenAI => "OpenAI",
            Self::Gemini => "Google Gemini",
            Self::Custom => "自定义 OpenAI 兼容",
        }
    }

    pub fn is_custom(self) -> bool {
        matches!(self, Self::Custom)
    }

    pub fn default_model(self) -> String {
        self.to_core("").default_model()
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OcrSettingsDto {
    pub enabled: bool,
    pub auto_ocr: bool,
    pub language: String,
}

impl From<OcrConfig> for OcrSettingsDto {
    fn from(c: OcrConfig) -> Self {
        Self {
            enabled: c.enabled,
            auto_ocr: c.auto_ocr,
            language: c.language,
        }
    }
}

impl From<&OcrSettingsDto> for OcrConfig {
    fn from(d: &OcrSettingsDto) -> Self {
        Self {
            enabled: d.enabled,
            auto_ocr: d.auto_ocr,
            language: d.language.clone(),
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
    pub ai: AiSettingsDto,
    pub ocr: OcrSettingsDto,
    pub collector: CollectorSettingsDto,
    pub storage: StorageSummaryDto,
}

/// Framework-agnostic Settings controller backed by `QollectPresenter`.
#[derive(Clone)]
pub struct SettingsPresenter {
    presenter: Arc<QollectPresenter>,
}

impl SettingsPresenter {
    pub fn new(presenter: Arc<QollectPresenter>) -> Self {
        Self { presenter }
    }

    pub fn load_snapshot_sync(&self) -> SettingsSnapshot {
        let mgr = self.presenter.manager();
        let data_dir_display = mgr.data_dir().to_string_lossy().to_string();
        qollect_core::async_rt::block_on(async move {
            let general = mgr.load_general_config().await.unwrap_or_default();
            let ai = mgr.load_ai_config().await.unwrap_or_default();
            let ocr = mgr.load_ocr_config().await.unwrap_or_default();
            let collector = mgr.load_collector_config().await.unwrap_or_default();
            let (active_count, db_bytes) = mgr.get_storage_summary().await;
            SettingsSnapshot {
                general: GeneralSettingsDto::from(general),
                ai: AiSettingsDto::from_core(&ai),
                ocr: OcrSettingsDto::from(ocr),
                collector: CollectorSettingsDto::from_core(&collector),
                storage: StorageSummaryDto {
                    active_count,
                    db_bytes,
                    data_dir_display,
                },
            }
        })
    }

    pub fn save_general_sync(&self, dto: &GeneralSettingsDto) -> Result<GeneralSettingsDto, String> {
        let mut cfg = GeneralConfig::from(dto);
        cfg.validate();
        qollect_core::platform::clipboard_trait::set_ignore_sensitive_clipboard(
            cfg.ignore_sensitive_clipboard_enabled,
        );
        let mgr = Arc::clone(self.presenter.manager());
        let presenter = Arc::clone(&self.presenter);
        let cfg_save = cfg.clone();
        qollect_core::async_rt::block_on(async move {
            mgr.save_general_config(&cfg_save)
                .await
                .map_err(|e| e.to_string())?;
            let _ = presenter.dispatch(PresenterAction::RefreshFromCore).await;
            Ok::<_, String>(())
        })?;
        Ok(GeneralSettingsDto::from(cfg))
    }

    pub fn validate_and_save_cleanup_policy_sync(
        &self,
        base: &GeneralSettingsDto,
        max_items_raw: &str,
        max_days_raw: &str,
    ) -> Result<GeneralSettingsDto, String> {
        let items = max_items_raw
            .trim()
            .parse::<u32>()
            .map_err(|_| "最大保留条数必须为整数（范围 100 ~ 999999）".to_string())?;
        if !(100..=999_999).contains(&items) {
            return Err("最大保留条数须在 100 ~ 999999 之间（禁止填 0 防误删）".to_string());
        }
        let days = max_days_raw
            .trim()
            .parse::<u32>()
            .map_err(|_| "最长保留天数必须为整数（范围 1 ~ 3650）".to_string())?;
        if !(1..=3650).contains(&days) {
            return Err("最长保留天数须在 1 ~ 3650 天之间（禁止填 0 防误删）".to_string());
        }
        let mut next = base.clone();
        next.cleanup_max_items = items;
        next.cleanup_max_age_days = days;
        self.save_general_sync(&next)
    }

    pub fn save_or_test_ai_sync(
        &self,
        req: AiSaveRequest,
        test_only: bool,
    ) -> Result<(AiSettingsDto, String), String> {
        let mgr = Arc::clone(self.presenter.manager());
        qollect_core::async_rt::block_on(async move {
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
                svc.test_connection().await.map_err(|e| e.to_string())?;
                Ok((AiSettingsDto::from_core(&cfg), "AI 连通性测试通过".to_string()))
            } else {
                mgr.save_ai_config(&cfg).await.map_err(|e| e.to_string())?;
                Ok((
                    AiSettingsDto::from_core(&cfg),
                    "AI 配置已保存并实时生效".to_string(),
                ))
            }
        })
    }

    pub fn save_or_test_ocr_sync(
        &self,
        dto: OcrSettingsDto,
        test_only: bool,
    ) -> Result<(OcrSettingsDto, String), String> {
        let cfg = OcrConfig::from(&dto);
        let mgr = Arc::clone(self.presenter.manager());
        qollect_core::async_rt::block_on(async move {
            if test_only {
                let msg = ClipboardManager::test_ocr_config(&cfg)?;
                Ok((OcrSettingsDto::from(cfg), msg))
            } else {
                mgr.save_ocr_config(&cfg).await.map_err(|e| e.to_string())?;
                Ok((
                    OcrSettingsDto::from(cfg),
                    "本地 OCR 配置已保存并热加载".to_string(),
                ))
            }
        })
    }

    pub fn save_or_test_collector_sync(
        &self,
        req: CollectorSaveRequest,
        test_only: bool,
    ) -> Result<(CollectorSettingsDto, String), String> {
        let mgr = Arc::clone(self.presenter.manager());
        qollect_core::async_rt::block_on(async move {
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
                return Err("远程 Collector 端点必须使用 HTTPS（仅本机允许 HTTP）".to_string());
            }
            if test_only {
                qollect_core::collector::test_connection(&cfg).await?;
                Ok((
                    CollectorSettingsDto::from_core(&cfg),
                    "Collector 端点连通性测试通过".to_string(),
                ))
            } else {
                mgr.save_collector_config(&cfg)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok((
                    CollectorSettingsDto::from_core(&cfg),
                    "自托管分析收集配置已保存".to_string(),
                ))
            }
        })
    }

    pub fn sync_collector_now_sync(&self) -> Result<CollectorSyncSummary, String> {
        let mgr = Arc::clone(self.presenter.manager());
        let res = qollect_core::async_rt::block_on(mgr.sync_collector_items())?;
        Ok(CollectorSyncSummary {
            uploaded: res.uploaded,
            today_uploaded: res.today_uploaded,
            pending: res.pending,
        })
    }

    pub fn compact_database_sync(&self) -> Result<StorageSummaryDto, String> {
        let mgr = Arc::clone(self.presenter.manager());
        let data_dir_display = mgr.data_dir().to_string_lossy().to_string();
        let (active_count, db_bytes) = qollect_core::async_rt::block_on(async move {
            mgr.compact_database().await?;
            Ok::<_, String>(mgr.get_storage_summary().await)
        })?;
        Ok(StorageSummaryDto {
            active_count,
            db_bytes,
            data_dir_display,
        })
    }

    pub fn open_data_folder_sync(&self) -> Result<(), String> {
        let dir = self.presenter.manager().data_dir();
        qollect_core::core::safe_open::open_directory_safely(dir)
    }

    pub fn clear_all_data_sync(&self) -> Result<StorageSummaryDto, String> {
        let mgr = Arc::clone(self.presenter.manager());
        let presenter = Arc::clone(&self.presenter);
        let data_dir_display = mgr.data_dir().to_string_lossy().to_string();
        let (active_count, db_bytes) = qollect_core::async_rt::block_on(async move {
            mgr.clear_all_data().await?;
            let _ = presenter.dispatch(PresenterAction::RefreshFromCore).await;
            Ok::<_, String>(mgr.get_storage_summary().await)
        })?;
        Ok(StorageSummaryDto {
            active_count,
            db_bytes,
            data_dir_display,
        })
    }

    pub fn check_for_update_sync(&self, current_version: &str) -> Result<UpdateCheckResult, String> {
        let outcome = qollect_core::async_rt::block_on(qollect_core::updater::check_for_update(
            current_version,
        ))?;
        Ok(match outcome {
            UpdateCheckOutcome::Available(manifest) => {
                UpdateCheckResult::Available(UpdateManifestDto::from(manifest))
            }
            UpdateCheckOutcome::UpToDate { current } => UpdateCheckResult::UpToDate { current },
        })
    }

    pub fn download_and_verify_update_sync(
        &self,
        manifest: &UpdateManifestDto,
        on_progress: impl Fn(UpdateDownloadProgress) + Send + Sync,
    ) -> Result<PathBuf, String> {
        let dest_dir = self.presenter.manager().data_dir().join("updates");
        let core_manifest = UpdateManifest::from(manifest);
        qollect_core::async_rt::block_on(qollect_core::updater::download_and_verify_installer(
            &core_manifest,
            &dest_dir,
            |p: DownloadProgress| {
                on_progress(UpdateDownloadProgress {
                    downloaded_bytes: p.downloaded_bytes,
                    total_bytes: p.total_bytes,
                });
            },
        ))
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
            let mgr = Arc::new(ClipboardManager::new(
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
        let settings = rig.presenter.settings();
        let base = settings.load_snapshot_sync().general;

        assert!(settings.validate_and_save_cleanup_policy_sync(&base, "0", "30").is_err());
        assert!(settings.validate_and_save_cleanup_policy_sync(&base, "abc", "30").is_err());
        assert!(settings.validate_and_save_cleanup_policy_sync(&base, "500", "0").is_err());
        assert!(settings.validate_and_save_cleanup_policy_sync(&base, "500", "9999").is_err());

        let saved = settings
            .validate_and_save_cleanup_policy_sync(&base, "1200", "45")
            .expect("valid cleanup policy");
        assert_eq!(saved.cleanup_max_items, 1200);
        assert_eq!(saved.cleanup_max_age_days, 45);
        let reloaded = settings.load_snapshot_sync().general;
        assert_eq!(reloaded.cleanup_max_items, 1200);
        assert_eq!(reloaded.cleanup_max_age_days, 45);
    }

    #[test]
    fn ai_secret_mask_preservation_and_multi_provider_isolation() {
        let rig = build_rig();
        let settings = rig.presenter.settings();

        let (sf, _) = settings
            .save_or_test_ai_sync(
                AiSaveRequest {
                    enabled: true,
                    provider: AiProviderKind::SiliconFlow,
                    custom_base_url: String::new(),
                    api_key_input: "sk-sf-secret".to_string(),
                    model_input: String::new(),
                },
                false,
            )
            .unwrap();
        assert!(sf.has_api_key);
        assert_eq!(sf.model, AiProviderKind::SiliconFlow.default_model());

        let (oa, _) = settings
            .save_or_test_ai_sync(
                AiSaveRequest {
                    enabled: true,
                    provider: AiProviderKind::OpenAI,
                    custom_base_url: String::new(),
                    api_key_input: "sk-openai-secret".to_string(),
                    model_input: "gpt-4o-mini".to_string(),
                },
                false,
            )
            .unwrap();
        assert!(oa.has_api_key);
        assert!(oa.profile_for(AiProviderKind::SiliconFlow).unwrap().has_api_key);

        // Blank or sentinel mask preserves existing target provider key without clobbering others.
        let (sf_keep, _) = settings
            .save_or_test_ai_sync(
                AiSaveRequest {
                    enabled: true,
                    provider: AiProviderKind::SiliconFlow,
                    custom_base_url: String::new(),
                    api_key_input: SECRET_MASK_SENTINEL.to_string(),
                    model_input: "Qwen/Qwen2.5-14B-Instruct".to_string(),
                },
                false,
            )
            .unwrap();
        assert!(sf_keep.has_api_key);
        assert_eq!(sf_keep.model, "Qwen/Qwen2.5-14B-Instruct");
        let stored = qollect_core::async_rt::block_on(rig.presenter.manager().load_ai_config())
            .unwrap();
        assert_eq!(stored.get_current_api_key(), "sk-sf-secret");
        assert!(
            sf_keep
                .profile_for(AiProviderKind::OpenAI)
                .unwrap()
                .has_api_key
        );
    }

    #[test]
    fn collector_enforces_https_and_preserves_masked_token() {
        let rig = build_rig();
        let settings = rig.presenter.settings();

        let err = settings
            .save_or_test_collector_sync(
                CollectorSaveRequest {
                    enabled: true,
                    endpoint_input: "http://remote.example.com/v1/clipboard-events".to_string(),
                    token_input: "tok-123".to_string(),
                },
                false,
            )
            .unwrap_err();
        assert!(err.contains("HTTPS"));

        let (saved, _) = settings
            .save_or_test_collector_sync(
                CollectorSaveRequest {
                    enabled: true,
                    endpoint_input: "https://collector.example.com/ingest".to_string(),
                    token_input: "tok-secret".to_string(),
                },
                false,
            )
            .unwrap();
        assert!(saved.has_token);

        let (kept, _) = settings
            .save_or_test_collector_sync(
                CollectorSaveRequest {
                    enabled: true,
                    endpoint_input: "https://collector.example.com/ingest/".to_string(),
                    token_input: String::new(),
                },
                false,
            )
            .unwrap();
        assert!(kept.has_token);
        let stored =
            qollect_core::async_rt::block_on(rig.presenter.manager().load_collector_config())
                .unwrap();
        assert_eq!(stored.token, "tok-secret");
        assert_eq!(stored.endpoint, "https://collector.example.com/ingest");
    }

    #[test]
    fn general_settings_save_updates_sensitive_flag_and_refreshes_presenter() {
        let rig = build_rig();
        let settings = rig.presenter.settings();
        let mut dto = settings.load_snapshot_sync().general;
        dto.language = "en-US".to_string();
        dto.ignore_sensitive_clipboard_enabled = false;
        dto.theme_mode = "invalid-mode".to_string();

        let saved = settings.save_general_sync(&dto).unwrap();
        assert_eq!(saved.theme_mode, "system");
        assert!(!saved.ignore_sensitive_clipboard_enabled);
        assert_eq!(rig.presenter.snapshot().language, "en-US");
    }
}
