//! Framework-agnostic `SettingsPresenter` service methods backed by `QollectPresenter`.

use std::path::PathBuf;
use std::sync::Arc;

use qollect_core::ai::AIService;
use qollect_core::config::GeneralConfig;
use qollect_core::core::clipboard_manager::ClipboardManager;
use qollect_core::email::{EmailRelayConfig, EmailService};
use qollect_core::ocr::{OcrConfig, OcrEngineMode};
use qollect_core::updater::{DownloadProgress, UpdateCheckOutcome, UpdateManifest};

use crate::actions::PresenterAction;
use crate::ports::SystemIntegrationPort;
use crate::presenter::QollectPresenter;

use super::dto::*;

/// Framework-agnostic Settings controller backed by `QollectPresenter`.
#[derive(Clone)]
pub struct SettingsPresenter {
    pub(crate) presenter: Arc<QollectPresenter>,
}

impl SettingsPresenter {
    pub fn new(presenter: Arc<QollectPresenter>) -> Self {
        Self { presenter }
    }

    async fn load_snapshot_inner(
        mgr: Arc<ClipboardManager>,
        port: Arc<dyn SystemIntegrationPort>,
        data_dir_display: String,
        presenter_opacity_pct: u8,
        presenter_ui_scale_pct: u8,
    ) -> SettingsSnapshot {
        let port_for_auto = Arc::clone(&port);
        let (
            general_res,
            email_res,
            ai_res,
            ocr_res,
            collector_res,
            share_relay_res,
            (active_count, db_bytes),
            autostart_res,
        ) = tokio::join!(
            mgr.load_general_config(),
            mgr.load_email_relay_config(),
            mgr.load_ai_config(),
            mgr.load_ocr_config(),
            mgr.load_collector_config(),
            mgr.load_share_relay_config(),
            mgr.get_storage_summary(),
            tokio::task::spawn_blocking(move || {
                port_for_auto
                    .has_native_autostart()
                    .then(|| port_for_auto.is_autostart_enabled())
            }),
        );
        let general = general_res.unwrap_or_default();
        let autostart_actual = autostart_res
            .ok()
            .flatten()
            .unwrap_or(general.autostart_enabled);
        let email = email_res.unwrap_or_default().masked_for_client();
        let ai = ai_res.unwrap_or_default();
        let ocr = ocr_res.unwrap_or_default();
        let collector = collector_res.unwrap_or_default();
        let share_relay = share_relay_res.unwrap_or_default();
        let glass_opacity_pct = presenter_opacity_pct;
        let ui_scale_pct = presenter_ui_scale_pct;
        SettingsSnapshot {
            general: GeneralSettingsDto::from(general),
            autostart_actual,
            glass_opacity_pct,
            ui_scale_pct,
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
            capabilities: PlatformCapabilitiesDto::current(),
        }
    }

    pub async fn load_snapshot_async(&self) -> SettingsSnapshot {
        let mgr = Arc::clone(self.presenter.manager());
        let data_dir_display = mgr.data_dir().to_string_lossy().to_string();
        let port = self.presenter.system_port();
        let prefs = self.presenter.load_ui_prefs();
        let opacity_pct = prefs
            .glass_opacity
            .map(|v| (v.clamp(0.40, 1.00) * 100.0).round() as u8)
            .unwrap_or(98);
        let ui_scale_pct = prefs
            .ui_scale_pct
            .map(crate::model::normalize_ui_scale_pct)
            .unwrap_or(crate::model::DEFAULT_UI_SCALE_PCT);
        let fallback_dir = data_dir_display.clone();
        qollect_core::async_rt::run_on_tokio(Self::load_snapshot_inner(
            mgr,
            port,
            data_dir_display,
            opacity_pct,
            ui_scale_pct,
        ))
            .await
            .unwrap_or_else(|_| SettingsSnapshot {
                general: GeneralSettingsDto::from(GeneralConfig::default()),
                autostart_actual: false,
                glass_opacity_pct: opacity_pct,
                ui_scale_pct,
                email: EmailRelayConfig::default().masked_for_client(),
                ai: AiSettingsDto::from_core(&qollect_core::ai::AIConfig::default()),
                ocr: OcrSettingsDto::from(OcrConfig::default()),
                collector: CollectorSettingsDto::from_core(&Default::default()),
                share_relay: crate::share_settings::ShareRelaySettingsDto::from_core(
                    &Default::default(),
                ),
                storage: StorageSummaryDto {
                    active_count: 0,
                    db_bytes: 0,
                    data_dir_display: fallback_dir,
                },
                capabilities: PlatformCapabilitiesDto::current(),
            })
    }

    pub fn load_snapshot_sync(&self) -> SettingsSnapshot {
        let mgr = Arc::clone(self.presenter.manager());
        let data_dir_display = mgr.data_dir().to_string_lossy().to_string();
        let port = self.presenter.system_port();
        let prefs = self.presenter.load_ui_prefs();
        let opacity_pct = prefs
            .glass_opacity
            .map(|v| (v.clamp(0.40, 1.00) * 100.0).round() as u8)
            .unwrap_or(98);
        let ui_scale_pct = prefs
            .ui_scale_pct
            .map(crate::model::normalize_ui_scale_pct)
            .unwrap_or(crate::model::DEFAULT_UI_SCALE_PCT);
        qollect_core::async_rt::block_on(Self::load_snapshot_inner(
            mgr,
            port,
            data_dir_display,
            opacity_pct,
            ui_scale_pct,
        ))
    }

    pub fn parse_excluded_apps(raw: &str) -> Vec<String> {
        qollect_core::config::parse_excluded_apps_list(raw)
    }

    pub async fn set_glass_opacity_pct_async(&self, pct: u8) {
        let presenter = Arc::clone(&self.presenter);
        let opacity = (pct.clamp(40, 100) as f32) / 100.0;
        let _ = qollect_core::async_rt::run_on_tokio(async move {
            presenter.set_glass_opacity_live(opacity).await;
        })
        .await;
    }

    pub async fn set_ui_scale_pct_async(&self, pct: u8) -> u8 {
        let presenter = Arc::clone(&self.presenter);
        let norm = crate::model::normalize_ui_scale_pct(pct);
        qollect_core::async_rt::run_on_tokio(async move {
            presenter.set_ui_scale_pct_live(norm).await
        })
        .await
        .unwrap_or(norm)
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
            presenter.apply_general_config_update(&cfg_save).await;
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

