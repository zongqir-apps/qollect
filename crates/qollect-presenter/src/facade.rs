//! Synchronous & lifecycle facade methods on `QollectPresenter` so thin UI shells
//! never import `qollect_core`, `tokio`, or access `ClipboardManager` directly.

use std::future::Future;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use crate::actions::{PresenterAction, ShellEffect};
use crate::model::{UiLayoutPrefs, ViewSnapshot, load_ui_layout_prefs, update_ui_layout_prefs};
use crate::presenter::{PreparedShareModal, QollectPresenter};
use crate::settings::SettingsPresenter;

/// Race two futures on Tokio's `select!` so UI shells don't need a direct `tokio` dependency.
pub async fn wait_either<F1: Future, F2: Future>(f1: F1, f2: F2) {
    tokio::pin!(f1);
    tokio::pin!(f2);
    tokio::select! {
        _ = &mut f1 => {}
        _ = &mut f2 => {}
    }
}

impl QollectPresenter {
    /// Execute a `PresenterAction` on the core Tokio runtime and return the updated snapshot + effects.
    pub fn dispatch_sync(
        &self,
        action: PresenterAction,
    ) -> Result<(Arc<ViewSnapshot>, Vec<ShellEffect>), String> {
        qollect_core::async_rt::block_on(async move {
            let effects = self.dispatch(action).await?;
            Ok((self.snapshot(), effects))
        })
    }

    pub fn load_full_item_content_sync(&self, item_id: &str) -> Result<String, String> {
        qollect_core::async_rt::block_on(self.load_full_item_content(item_id))
    }

    pub fn prepare_share_modal_sync(&self, item_id: &str) -> Result<PreparedShareModal, String> {
        qollect_core::async_rt::block_on(self.prepare_share_modal(item_id))
    }

    pub fn copy_plain_text_sync(&self, text: &str) -> Result<(), String> {
        let mgr = self.manager();
        qollect_core::async_rt::block_on(async move {
            mgr.copy_plain_text(text)
                .await
                .map_err(|e| format!("复制失败: {e}"))
        })
    }

    pub fn run_ai_assistant_sync(
        &self,
        source: &str,
        preset: &str,
        custom_prompt: Option<&str>,
    ) -> Result<String, String> {
        let mgr = self.manager();
        qollect_core::async_rt::block_on(mgr.run_ai_assistant_action(source, preset, custom_prompt))
    }

    pub fn generate_ai_tags_sync(&self, item_id: &str) -> Result<Vec<String>, String> {
        let mgr = self.manager();
        qollect_core::async_rt::block_on(mgr.generate_ai_tags_for_item(item_id))
    }

    pub fn save_image_copy_and_reveal_sync(&self, image_path: &str) -> Result<String, String> {
        let dst = self.manager().save_image_copy_to_downloads(image_path)?;
        let _ = qollect_core::core::safe_open::reveal_path_in_explorer(&dst);
        Ok(dst
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("image")
            .to_string())
    }

    pub fn open_local_file_sync(&self, path: &str) -> Result<(), String> {
        qollect_core::core::safe_open::open_local_file_safely(path)
    }

    pub fn reveal_local_path_sync(&self, path: &str) -> Result<(), String> {
        qollect_core::core::safe_open::reveal_path_in_explorer(Path::new(path))
    }

    pub fn load_ui_prefs(&self) -> UiLayoutPrefs {
        load_ui_layout_prefs(self.manager().data_dir())
    }

    pub fn update_ui_prefs_async(&self, mutate: impl FnOnce(&mut UiLayoutPrefs) + Send + 'static) {
        let dir = self.manager().data_dir().to_path_buf();
        qollect_core::async_rt::spawn(async move {
            let _ = tokio::task::spawn_blocking(move || {
                update_ui_layout_prefs(&dir, mutate);
            })
            .await;
        });
    }

    pub fn is_paused(&self) -> bool {
        self.manager().is_paused()
    }

    /// Flip recording pause state and return the resulting `is_paused` value.
    pub fn toggle_pause(&self) -> bool {
        let mgr = self.manager();
        if mgr.is_paused() {
            mgr.resume();
            false
        } else {
            mgr.pause();
            true
        }
    }

    /// Run staged idle memory trimming off the UI thread, aborting early whenever `is_still_idle()` turns false.
    pub fn schedule_idle_memory_trim(
        &self,
        stages: Vec<Duration>,
        is_still_idle: Arc<dyn Fn() -> bool + Send + Sync>,
        on_after_shrink: Arc<dyn Fn() + Send + Sync>,
    ) {
        let mgr = Arc::clone(self.manager());
        qollect_core::async_rt::spawn(async move {
            for delay in stages {
                tokio::time::sleep(delay).await;
                if !is_still_idle() {
                    return;
                }
                mgr.shrink_database_memory().await;
                on_after_shrink();
            }
        });
    }

    /// Gracefully stop clipboard monitoring, checkpoint/close SQLite, and record shutdown lifecycle event.
    pub fn shutdown_sync(&self) {
        qollect_core::platform::stop_platform_clipboard_listener();
        let mgr = Arc::clone(self.manager());
        qollect_core::async_rt::block_on(async move {
            mgr.prepare_shutdown().await;
        });
        qollect_core::crash_log::record_lifecycle_event("SHUTDOWN", "qollect graceful exit");
    }

    /// Return a cloned `SettingsPresenter` bound to this presenter instance.
    pub fn settings(self: &Arc<Self>) -> SettingsPresenter {
        SettingsPresenter::new(Arc::clone(self))
    }
}
