use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use qollect_core::ai::AIConfig;
use qollect_core::chat_context_capture::ChatContextCaptureState;
use qollect_core::config::GeneralConfig;
use qollect_core::core::app_lock::AppLockState;
use qollect_core::core::clipboard_manager::ClipboardManager;
use qollect_core::input_capture::InputCaptureState;
use qollect_core::ocr::OcrService;
use qollect_core::repository::clipboard_repo::ClipboardRepository;
use qollect_core::repository::config_repo::ConfigRepository;
use qollect_presenter::{PresenterAction, PresenterEventBridge, QollectPresenter};

pub const APP_IDENTIFIER: &str = "com.qollect.clipboard";

pub fn resolve_default_app_data_dir() -> PathBuf {
    if let Ok(raw) = std::env::var("QOLLECT_DATA_DIR") {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    qollect_host::resolve_default_app_data_dir(APP_IDENTIFIER)
}

pub struct BootstrappedRuntime {
    pub runtime: tokio::runtime::Runtime,
    pub data_dir: PathBuf,
    pub manager: Arc<ClipboardManager>,
    pub presenter: Arc<QollectPresenter>,
    pub app_lock: Arc<AppLockState>,
    pub input_capture: Arc<InputCaptureState>,
    pub chat_capture: Arc<ChatContextCaptureState>,
    pub general_config: GeneralConfig,
    pub start_minimized: bool,
}

impl BootstrappedRuntime {
    /// Boot `qollect-core` + `qollect-presenter` inside a dedicated multi-thread Tokio reactor
    /// completely decoupled from GPUI's foreground UI event loop.
    pub fn start(data_dir: Option<PathBuf>) -> Result<Self, String> {
        let start_minimized =
            qollect_host::should_start_minimized_from_args(std::env::args().skip(1));
        Self::start_with_visibility(data_dir, !start_minimized)
    }

    pub fn start_with_visibility(
        data_dir: Option<PathBuf>,
        initial_visible: bool,
    ) -> Result<Self, String> {
        qollect_core::crash_log::install_panic_hook();

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("qollect-core-rt")
            .build()
            .map_err(|e| format!("Failed to create Tokio runtime: {e}"))?;

        qollect_core::async_rt::init_runtime_handle(runtime.handle().clone());

        let app_dir = data_dir.unwrap_or_else(resolve_default_app_data_dir);
        std::fs::create_dir_all(&app_dir)
            .map_err(|e| format!("Failed to create app data dir {app_dir:?}: {e}"))?;

        qollect_core::config::secure_store::init_secure_store(&app_dir);
        qollect_core::crash_log::refresh_log_paths();

        qollect_host::start_external_window_tracker();

        let (manager, presenter, app_lock, input_capture, chat_capture, general_config) =
            runtime.block_on(init_core_and_presenter(&app_dir, initial_visible))?;

        Ok(Self {
            runtime,
            data_dir: app_dir,
            manager,
            presenter,
            app_lock,
            input_capture,
            chat_capture,
            general_config,
            start_minimized: !initial_visible,
        })
    }
}

async fn init_core_and_presenter(
    app_dir: &Path,
    initial_visible: bool,
) -> Result<
    (
        Arc<ClipboardManager>,
        Arc<QollectPresenter>,
        Arc<AppLockState>,
        Arc<InputCaptureState>,
        Arc<ChatContextCaptureState>,
        GeneralConfig,
    ),
    String,
> {
    let db_path = app_dir.join("qollect.db");
    if let Err(err) = qollect_core::core::db_obfuscate::deobfuscate_db(&db_path) {
        eprintln!("[qollect-gpui] DB deobfuscate warning: {err}");
    }

    let mut repo_opt = None;
    let mut last_err = String::new();
    for attempt in 1..=6usize {
        if attempt > 1 {
            let _ = qollect_core::core::db_obfuscate::deobfuscate_db(&db_path);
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
    let repository =
        repo_opt.ok_or_else(|| format!("Failed to open SQLite database {db_path:?}: {last_err}"))?;

    let config_repo = Arc::new(ConfigRepository::new(repository.pool().clone()));
    config_repo
        .init_table()
        .await
        .map_err(|e| format!("Failed to initialize config table: {e}"))?;

    let platform = qollect_core::platform::create_platform()
        .map_err(|e| format!("Failed to initialize OS clipboard backend: {e}"))?;

    let ai_cfg = config_repo
        .load_ai_config()
        .await
        .ok()
        .flatten()
        .unwrap_or_else(AIConfig::default);
    let ocr_service = config_repo
        .load_ocr_config()
        .await
        .ok()
        .flatten()
        .filter(|cfg| cfg.enabled)
        .and_then(|cfg| OcrService::new(cfg).ok());
    let general_cfg = config_repo
        .load_general_config()
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
    // `app_lock` UI is intentionally excluded in GPUI v1; never freeze background capture due to
    // any stale `lock_password_hash` carried over from a legacy database.
    let app_lock = Arc::new(AppLockState::new(false));
    qollect_core::platform::clipboard_trait::set_ignore_sensitive_clipboard(
        general_cfg.ignore_sensitive_clipboard_enabled,
    );
    qollect_core::crash_log::record_lifecycle_event("STARTUP", "qollect-gpui bootstrap initialized");
    let bridge = PresenterEventBridge::new();
    let manager = Arc::new(ClipboardManager::new(
        platform,
        repository,
        config_repo,
        app_dir.to_path_buf(),
        Arc::new(Mutex::new(ai_cfg)),
        Arc::new(Mutex::new(ocr_service)),
        bridge.as_event_sink(),
        Arc::clone(&app_lock),
    ));
    // GPUI intentionally omits legacy auto-translation UI; suppress background auto-translate
    // so legacy DB configs with `auto_translate_enabled = true` never burn tokens silently.
    manager.set_auto_translate_suppressed(true);

    let presenter = QollectPresenter::new(Arc::clone(&manager));
    bridge.bind(&presenter);

    if let Err(err) = manager.start_monitoring().await {
        eprintln!("[qollect-gpui] Warning: clipboard listener registration failed: {err}");
    }

    let input_capture = Arc::new(InputCaptureState::new(general_cfg.input_capture_enabled));
    let chat_capture = Arc::new(ChatContextCaptureState::new_with_targets(
        general_cfg.chat_context_capture_enabled,
        general_cfg.chat_context_wechat_enabled,
        general_cfg.chat_context_wecom_enabled,
        general_cfg.chat_context_capture_mode.clone(),
    ));
    qollect_core::input_capture::start_input_capture_monitor(
        Arc::clone(&manager),
        Arc::clone(&input_capture),
    );
    qollect_core::chat_context_capture::start_chat_context_monitor(
        Arc::clone(&manager),
        Arc::clone(&chat_capture),
    );

    presenter.dispatch(PresenterAction::Initialize).await?;
    let _ = presenter
        .dispatch(PresenterAction::SetPanelVisible(initial_visible))
        .await;

    Ok((
        manager,
        presenter,
        app_lock,
        input_capture,
        chat_capture,
        general_cfg,
    ))
}
