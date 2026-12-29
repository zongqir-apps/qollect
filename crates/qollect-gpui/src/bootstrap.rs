use std::path::{Path, PathBuf};
use std::sync::Arc;

use qollect_presenter::{AppRuntime, QollectPresenter, StartupConfigSnapshot};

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

/// Thin desktop bootstrap wrapper delegating runtime/DB/listener lifecycle to `qollect_presenter::AppRuntime`.
pub struct BootstrappedRuntime {
    inner: AppRuntime,
    pub start_minimized: bool,
}

impl BootstrappedRuntime {
    pub fn start(data_dir: Option<PathBuf>) -> Result<Self, String> {
        let start_minimized =
            qollect_host::should_start_minimized_from_args(std::env::args().skip(1));
        Self::start_with_visibility(data_dir, !start_minimized)
    }

    pub fn start_with_visibility(
        data_dir: Option<PathBuf>,
        initial_visible: bool,
    ) -> Result<Self, String> {
        let app_dir = data_dir.unwrap_or_else(resolve_default_app_data_dir);
        qollect_host::start_external_window_tracker();
        let inner = AppRuntime::start(app_dir, initial_visible).map_err(|e| e.to_string())?;
        Ok(Self {
            inner,
            start_minimized: !initial_visible,
        })
    }

    pub fn presenter(&self) -> &Arc<QollectPresenter> {
        self.inner.presenter()
    }

    pub fn data_dir(&self) -> &Path {
        self.inner.data_dir()
    }

    pub fn startup_config(&self) -> &StartupConfigSnapshot {
        self.inner.startup_config()
    }
}
