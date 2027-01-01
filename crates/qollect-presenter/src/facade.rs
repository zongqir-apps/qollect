//! Async-first & lifecycle facade methods on `QollectPresenter` so thin UI shells
//! never import `qollect_core`, `tokio`, block foreign executors, or access `ClipboardManager` directly.

use std::future::Future;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use crate::actions::{PresenterAction, ShellEffect};
use crate::error::{PresenterError, PresenterResult};
use crate::i18n::errors::ErrorMessageKey;
use crate::model::{UiLayoutPrefs, ViewSnapshot};
use crate::presenter::{PreparedShareModal, QollectPresenter};
use crate::settings::SettingsPresenter;

/// Platform-agnostic resolved drag-out payload prepared by `QollectPresenter` for thin UI shells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedDragData {
    Text {
        plain: String,
        html: Option<Vec<u8>>,
        url: Option<String>,
    },
    Files(Vec<String>),
}

/// Race two futures on Tokio's `select!` so UI shells don't need a direct `tokio` dependency.
pub async fn wait_either<F1: Future, F2: Future>(f1: F1, f2: F2) {
    tokio::pin!(f1);
    tokio::pin!(f2);
    tokio::select! {
        _ = &mut f1 => {}
        _ = &mut f2 => {}
    }
}

pub async fn wait_event_or_watch<T, F1, F2>(f1: F1, f2: F2) -> Option<T>
where
    F1: Future<Output = Option<T>>,
    F2: Future<Output = ()>,
{
    tokio::pin!(f1);
    tokio::pin!(f2);
    tokio::select! {
        ev = &mut f1 => ev,
        _ = &mut f2 => None,
    }
}

impl QollectPresenter {
    /// Execute a `PresenterAction` on the core Tokio runtime without blocking GPUI's UI thread.
    pub async fn dispatch_async(
        self: &Arc<Self>,
        action: PresenterAction,
    ) -> PresenterResult<(Arc<ViewSnapshot>, Vec<ShellEffect>)> {
        let presenter = Arc::clone(self);
        qollect_core::async_rt::run_on_tokio(async move {
            let effects = presenter.dispatch(action).await?;
            Ok::<_, PresenterError>((presenter.snapshot(), effects))
        })
        .await
        .map_err(PresenterError::internal)?
    }

    pub async fn load_full_item_content_async(
        self: &Arc<Self>,
        item_id: String,
    ) -> PresenterResult<String> {
        let presenter = Arc::clone(self);
        qollect_core::async_rt::run_on_tokio(async move {
            presenter.load_full_item_content(&item_id).await
        })
        .await
        .map_err(PresenterError::internal)?
    }

    /// Hydrate a self-contained drag-out payload (`CF_HDROP` for managed images & existing files,
    /// or `CF_UNICODETEXT` + optional `CF_HTML` / `URL` for text items) off the UI thread.
    pub async fn load_drag_data_async(
        self: &Arc<Self>,
        item_id: String,
    ) -> PresenterResult<Option<ResolvedDragData>> {
        let mgr = Arc::clone(self.manager());
        qollect_core::async_rt::run_on_tokio(async move {
            let Some(item) = mgr
                .get_item_by_id(&item_id)
                .await
                .map_err(PresenterError::storage)?
            else {
                return Ok(None);
            };
            if item.type_ == "image" {
                let raw_path = item.image_paths.as_deref().and_then(|s| {
                    serde_json::from_str::<serde_json::Value>(s)
                        .ok()
                        .and_then(|v| {
                            v.get("original")
                                .or_else(|| v.get("raw"))
                                .and_then(|p| p.as_str())
                                .map(ToString::to_string)
                        })
                        .or_else(|| (!s.trim().is_empty()).then(|| s.trim().to_string()))
                });
                let Some(rel_or_abs) = raw_path else {
                    return Ok(None);
                };
                let image_dir = mgr.image_dir().to_path_buf();
                let resolved = tokio::task::spawn_blocking(move || {
                    let candidate = if Path::new(&rel_or_abs).is_absolute() {
                        std::path::PathBuf::from(&rel_or_abs)
                    } else {
                        image_dir.join(&rel_or_abs)
                    };
                    let candidate_str = candidate.to_string_lossy();
                    let canonical =
                        qollect_core::core::safe_open::canonicalize_non_unc_path(&candidate_str).ok()?;
                    if !qollect_core::core::safe_open::is_path_within_dir(&canonical, &image_dir)
                        || !canonical.is_file()
                    {
                        return None;
                    }
                    let raw = canonical.to_string_lossy();
                    // Windows Shell / Explorer `CF_HDROP` rejects `\\?\` verbatim prefixes returned by `fs::canonicalize`.
                    Some(raw.strip_prefix(r"\\?\").unwrap_or(&raw).to_string())
                })
                .await
                .ok()
                .flatten();
                return Ok(resolved.map(|p| ResolvedDragData::Files(vec![p])));
            }
            if item.type_ == "file" {
                let raw = item.content.unwrap_or_default();
                let existing = tokio::task::spawn_blocking(move || {
                    raw.lines()
                        .map(str::trim)
                        .filter(|p| !p.is_empty() && !p.contains('\0') && Path::new(p).exists())
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                })
                .await
                .unwrap_or_default();
                if existing.is_empty() {
                    return Ok(None);
                }
                return Ok(Some(ResolvedDragData::Files(existing)));
            }
            let Some(plain) = item.content.filter(|s| !s.is_empty()) else {
                return Ok(None);
            };
            let html = mgr.get_rich_html_bytes(&item.id).await;
            let url = (item.type_ == "link").then(|| plain.trim().to_string());
            Ok(Some(ResolvedDragData::Text { plain, html, url }))
        })
        .await
        .map_err(PresenterError::internal)?
    }

    pub async fn ingest_dropped_files_async(
        self: &Arc<Self>,
        paths: Vec<std::path::PathBuf>,
    ) -> PresenterResult<usize> {
        let mgr = Arc::clone(self.manager());
        qollect_core::async_rt::run_on_tokio(async move {
            mgr.ingest_dropped_files(paths)
                .await
                .map_err(PresenterError::internal)
        })
        .await
        .map_err(PresenterError::internal)?
    }

    pub async fn prepare_share_modal_async(
        self: &Arc<Self>,
        item_id: String,
    ) -> PresenterResult<PreparedShareModal> {
        let presenter = Arc::clone(self);
        qollect_core::async_rt::run_on_tokio(
            async move { presenter.prepare_share_modal(&item_id).await },
        )
        .await
        .map_err(PresenterError::internal)?
    }

    pub async fn upload_share_item_async(
        self: &Arc<Self>,
        item_id: String,
    ) -> PresenterResult<PreparedShareModal> {
        let presenter = Arc::clone(self);
        qollect_core::async_rt::run_on_tokio(
            async move { presenter.upload_share_item(&item_id).await },
        )
        .await
        .map_err(PresenterError::internal)?
    }

    pub async fn copy_plain_text_async(self: &Arc<Self>, text: String) -> PresenterResult<()> {
        let mgr = Arc::clone(self.manager());
        qollect_core::async_rt::run_on_tokio(async move {
            mgr.copy_plain_text(&text)
                .await
                .map_err(|e| PresenterError::validation_detail(ErrorMessageKey::CopyFailed, e))
        })
        .await
        .map_err(PresenterError::internal)?
    }

    pub async fn set_ui_scale_pct_async(self: &Arc<Self>, raw_pct: u8) -> u8 {
        let presenter = Arc::clone(self);
        let norm = crate::model::normalize_ui_scale_pct(raw_pct);
        qollect_core::async_rt::run_on_tokio(async move {
            presenter.set_ui_scale_pct_live(norm).await
        })
        .await
        .unwrap_or(norm)
    }

    pub async fn run_ai_assistant_async(
        self: &Arc<Self>,
        source: String,
        preset: &'static str,
        custom_prompt: Option<String>,
    ) -> PresenterResult<String> {
        let mgr = Arc::clone(self.manager());
        qollect_core::async_rt::run_on_tokio(async move {
            mgr.run_ai_assistant_action(&source, preset, custom_prompt.as_deref())
                .await
                .map_err(PresenterError::network)
        })
        .await
        .map_err(PresenterError::internal)?
    }

    pub async fn run_ai_assistant_stream_async<F>(
        self: &Arc<Self>,
        source: String,
        preset: &'static str,
        custom_prompt: Option<String>,
        cancel: Arc<std::sync::atomic::AtomicBool>,
        on_delta: F,
    ) -> PresenterResult<String>
    where
        F: FnMut(&str) + Send + 'static,
    {
        let mgr = Arc::clone(self.manager());
        qollect_core::async_rt::run_on_tokio(async move {
            mgr.run_ai_assistant_action_stream(&source, preset, custom_prompt.as_deref(), cancel, on_delta)
                .await
                .map_err(PresenterError::network)
        })
        .await
        .map_err(PresenterError::internal)?
    }

    pub async fn generate_ai_tags_async(
        self: &Arc<Self>,
        item_id: String,
    ) -> PresenterResult<Vec<String>> {
        let mgr = Arc::clone(self.manager());
        qollect_core::async_rt::run_on_tokio(async move {
            mgr.generate_ai_tags_for_item(&item_id)
                .await
                .map_err(PresenterError::network)
        })
        .await
        .map_err(PresenterError::internal)?
    }

    /// [CORE MANDATORY FEATURE — DO NOT REMOVE] Load masked SMTP email relay config for thin UI shells.
    pub async fn load_email_relay_config_masked_async(
        self: &Arc<Self>,
    ) -> qollect_core::email::EmailRelayConfig {
        let mgr = Arc::clone(self.manager());
        qollect_core::async_rt::run_on_tokio(async move {
            mgr.load_email_relay_config()
                .await
                .unwrap_or_default()
                .masked_for_client()
        })
        .await
        .unwrap_or_default()
    }

    pub fn save_image_copy_and_reveal_sync(&self, image_path: &str) -> PresenterResult<String> {
        let dst = self
            .manager()
            .save_image_copy_to_downloads(image_path)
            .map_err(PresenterError::storage)?;
        let _ = qollect_core::core::safe_open::reveal_path_in_explorer(&dst);
        Ok(dst
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("image")
            .to_string())
    }

    pub fn open_local_file_sync(&self, path: &str) -> PresenterResult<()> {
        qollect_core::core::safe_open::open_local_file_safely(path)
            .map_err(PresenterError::internal)
    }

    pub fn open_external_url_sync(&self, url: &str) -> PresenterResult<()> {
        qollect_core::core::safe_open::open_http_url(url).map_err(PresenterError::internal)
    }

    pub fn reveal_local_path_sync(&self, path: &str) -> PresenterResult<()> {
        qollect_core::core::safe_open::reveal_path_in_explorer(Path::new(path))
            .map_err(PresenterError::internal)
    }

    pub fn load_ui_prefs(&self) -> UiLayoutPrefs {
        self.ui_prefs.read().clone()
    }

    pub fn update_ui_prefs_async(&self, mutate: impl FnOnce(&mut UiLayoutPrefs)) {
        let (updated, seq) = self.mutate_ui_prefs(mutate);
        self.persist_ui_prefs_in_background(updated, seq);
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

    /// Run staged idle memory trimming using cumulative offsets off the UI thread,
    /// aborting early whenever `is_still_idle()` turns false.
    pub fn schedule_idle_memory_trim(
        &self,
        stage_offsets: Vec<Duration>,
        is_still_idle: Arc<dyn Fn() -> bool + Send + Sync>,
        on_after_shrink: Arc<dyn Fn(usize) + Send + Sync>,
    ) {
        let mgr = Arc::clone(self.manager());
        qollect_core::async_rt::spawn(async move {
            let mut prev = Duration::ZERO;
            for (stage_idx, offset) in stage_offsets.into_iter().enumerate() {
                let wait = offset.saturating_sub(prev);
                prev = prev.max(offset);
                if !wait.is_zero() {
                    tokio::time::sleep(wait).await;
                }
                if !is_still_idle() {
                    return;
                }
                if stage_idx >= 1 {
                    mgr.shrink_database_memory().await;
                }
                on_after_shrink(stage_idx);
            }
        });
    }

    /// Gracefully stop clipboard monitoring, checkpoint/close SQLite (bounded to 3s),
    /// and record shutdown lifecycle event.
    pub fn shutdown_sync(&self) {
        qollect_core::platform::stop_platform_clipboard_listener();
        let mgr = Arc::clone(self.manager());
        qollect_core::async_rt::block_on(async move {
            let _ = tokio::time::timeout(Duration::from_secs(3), mgr.prepare_shutdown()).await;
        });
        qollect_core::crash_log::record_lifecycle_event("SHUTDOWN", "qollect graceful exit");
    }

    /// Return a cloned `SettingsPresenter` bound to this presenter instance.
    pub fn settings(self: &Arc<Self>) -> SettingsPresenter {
        SettingsPresenter::new(Arc::clone(self))
    }
}
