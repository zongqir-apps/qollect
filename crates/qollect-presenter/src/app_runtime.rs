//! Headless runtime bootstrap for `qollect-core` + `qollect-presenter`.
//! Keeps Tokio, SQLite recovery, config hydration, and OS clipboard listener wiring
//! completely outside UI shells (`qollect-gpui` or any future frontend).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use qollect_core::ai::AIConfig;
use qollect_core::core::clipboard_manager::ClipboardManager;
use qollect_core::ocr::OcrService;
use qollect_core::repository::clipboard_repo::ClipboardRepository;
use qollect_core::repository::config_repo::ConfigRepository;

use crate::error::{PresenterError, PresenterResult};
use crate::i18n::errors::ErrorMessageKey;
use crate::presenter::{PresenterEventBridge, QollectPresenter};

/// Minimal startup settings snapshot needed by a desktop shell before opening windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartupConfigSnapshot {
    pub theme_mode: String,
    pub language: String,
    pub toggle_window_shortcut_enabled: bool,
    pub toggle_window_shortcut: String,
    pub hud_position_mode: String,
    pub is_paused: bool,
}

/// Owns the background Tokio runtime plus initialized `QollectPresenter`.
pub struct AppRuntime {
    _runtime: tokio::runtime::Runtime,
    data_dir: PathBuf,
    presenter: Arc<QollectPresenter>,
    startup_config: StartupConfigSnapshot,
}

impl AppRuntime {
    /// Boot `qollect-core` + `qollect-presenter` on a dedicated multi-thread Tokio runtime.
    pub fn start(app_dir: PathBuf, initial_visible: bool) -> PresenterResult<Self> {
        std::fs::create_dir_all(&app_dir).map_err(|e| {
            PresenterError::validation_detail(
                ErrorMessageKey::StartupInitFailed,
                format!("data dir {app_dir:?}: {e}"),
            )
        })?;

        qollect_core::config::secure_store::init_secure_store(&app_dir);
        qollect_core::crash_log::refresh_log_paths();
        qollect_core::crash_log::install_panic_hook();

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("qollect-core-rt")
            .build()
            .map_err(|e| {
                let err = PresenterError::validation_detail(
                    ErrorMessageKey::StartupInitFailed,
                    format!("Tokio runtime: {e}"),
                );
                qollect_core::crash_log::record_lifecycle_event("FATAL_STARTUP", &err.to_string());
                err
            })?;

        qollect_core::async_rt::init_runtime_handle(runtime.handle().clone());

        let (presenter, startup_config) =
            match runtime.block_on(init_core_and_presenter(&app_dir, initial_visible)) {
                Ok(res) => res,
                Err(err) => {
                    qollect_core::crash_log::record_lifecycle_event(
                        "FATAL_STARTUP",
                        &err.to_string(),
                    );
                    return Err(err);
                }
            };

        Ok(Self {
            _runtime: runtime,
            data_dir: app_dir,
            presenter,
            startup_config,
        })
    }

    pub fn presenter(&self) -> &Arc<QollectPresenter> {
        &self.presenter
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn startup_config(&self) -> &StartupConfigSnapshot {
        &self.startup_config
    }
}

async fn init_core_and_presenter(
    app_dir: &Path,
    initial_visible: bool,
) -> PresenterResult<(Arc<QollectPresenter>, StartupConfigSnapshot)> {
    let db_path = app_dir.join("qollect.db");
    if let Err(err) = qollect_core::repository::restore_legacy_obfuscated_sqlite_header(&db_path) {
        eprintln!("[qollect-presenter] Legacy DB header recovery warning: {err}");
    }

    let mut repo_opt = None;
    let mut last_err = String::new();
    for attempt in 1..=6usize {
        if attempt > 1 {
            let _ = qollect_core::repository::restore_legacy_obfuscated_sqlite_header(&db_path);
        }
        match ClipboardRepository::new(db_path.clone()).await {
            Ok(repo) => {
                repo_opt = Some(repo);
                break;
            }
            Err(err) => {
                last_err = err.to_string();
                if attempt < 6 {
                    tokio::time::sleep(Duration::from_millis(200 * attempt as u64)).await;
                }
            }
        }
    }
    let repository = repo_opt.ok_or_else(|| {
        PresenterError::storage(format!("open SQLite database {db_path:?}: {last_err}"))
    })?;

    let config_repo = Arc::new(ConfigRepository::new(repository.pool().clone()));
    config_repo
        .init_table()
        .await
        .map_err(|e| PresenterError::storage(format!("init config table: {e}")))?;

    let platform = qollect_core::platform::create_platform()
        .map_err(|e| PresenterError::clipboard(format!("init OS clipboard backend: {e}")))?;

    let (ai_res, ocr_res, general_res) = tokio::join!(
        config_repo.load_ai_config(),
        config_repo.load_ocr_config(),
        config_repo.load_general_config(),
    );
    let ai_cfg = ai_res
        .ok()
        .flatten()
        .unwrap_or_else(AIConfig::default);
    let ocr_service = ocr_res
        .ok()
        .flatten()
        .filter(|cfg| cfg.enabled)
        .and_then(|cfg| OcrService::new_with_ai(cfg, Some(&ai_cfg)).ok());
    let general_cfg = general_res
        .ok()
        .flatten()
        .unwrap_or_default();
    qollect_core::platform::clipboard_trait::set_ignore_sensitive_clipboard(
        general_cfg.ignore_sensitive_clipboard_enabled,
    );
    qollect_core::crash_log::record_lifecycle_event("STARTUP", "qollect runtime initialized");

    let bridge = PresenterEventBridge::new();
    let manager = Arc::new(ClipboardManager::new(
        platform,
        repository,
        config_repo,
        app_dir.to_path_buf(),
        Arc::new(Mutex::new(ai_cfg)),
        Arc::new(Mutex::new(ocr_service)),
        bridge.as_event_sink(),
    ));

    let presenter = QollectPresenter::new(Arc::clone(&manager));
    bridge.bind(&presenter);
    manager.spawn_startup_integrity_check();

    if let Err(err) = manager.start_monitoring().await {
        eprintln!("[qollect-presenter] Warning: clipboard listener registration failed: {err}");
    }

    presenter
        .initialize_for_startup(initial_visible, &general_cfg)
        .await?;

    let startup_config = StartupConfigSnapshot {
        theme_mode: general_cfg.theme_mode,
        language: general_cfg.language,
        toggle_window_shortcut_enabled: general_cfg.toggle_window_shortcut_enabled,
        toggle_window_shortcut: general_cfg.toggle_window_shortcut,
        hud_position_mode: general_cfg.hud_position_mode,
        is_paused: manager.is_paused(),
    };

    Ok((presenter, startup_config))
}
