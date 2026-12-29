mod dispatch_filter;
mod dispatch_items;
mod dispatch_paste;
mod projection;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Weak};

use parking_lot::RwLock;
use qollect_core::core::clipboard_manager::ClipboardManager;
use qollect_core::core::models::{ClipboardItem, TagFacet};
use qollect_core::core::safe_open::{FileEntryPreview, inspect_file_entries};
use qollect_core::events::{CoreEvent, CoreEventSink, SharedEventSink};
use qollect_core::share::{
    lookup_cached_share, prepare_offline_qr, read_share_payload_for_item, upload_encrypted_share,
    validate_share_relay_url, LOCAL_QR_TEXT_LIMIT,
};
use tokio::sync::{watch, Mutex};

use crate::actions::{PresenterAction, ShellEffect};
use crate::error::{PresenterError, PresenterResult};
use crate::i18n::{self, Locale, errors::ErrorMessageKey};
use crate::model::{
    PasteQueueMode, PreviewViewModel, StreamFilterState, SurfaceMode, UiLayoutPrefs, ViewSnapshot,
    WindowDensity, DEFAULT_PAGE_SIZE, MAX_PAGE_LIMIT, UI_PREFS_CONFIG_KEY,
};
use crate::ports::{
    DEEP_IDLE_MEMORY_TRIM_DELAY, IDLE_MEMORY_TRIM_DELAY, NoopSystemIntegrationPort,
    SystemIntegrationPort, WORKING_SET_EMPTY_IDLE_DELAY,
};
use self::projection::project_preview_model;
use crate::transforms::TransformRuleId;

pub const SEARCH_DEBOUNCE_DELAY_MS: u64 = 40;
pub const HIDDEN_RETAINED_ITEMS: usize = 16;

pub type ClockFn = Arc<dyn Fn() -> i64 + Send + Sync>;

/// Prepared share outcome for the native GPUI Share Modal (offline QR or opt-in E2EE relay).
#[derive(Debug, Clone)]
pub enum PreparedShareModal {
    LocalQr {
        qr_png_bytes: Vec<u8>,
        text: String,
    },
    NeedsCloudConfirm {
        content_type: String,
        filename: Option<String>,
        payload_bytes: usize,
        relay_endpoint: String,
    },
    CloudReady {
        qr_png_bytes: Vec<u8>,
        download_url: String,
        ttl_seconds: u64,
        filename: Option<String>,
    },
}


pub(super) struct PresenterState {
    pub(super) revision: u64,
    pub(super) language: String,
    pub(super) auto_paste_enabled: bool,
    pub(super) surface_mode: SurfaceMode,
    pub(super) density: WindowDensity,
    pub(super) is_panel_visible: bool,
    pub(super) dirty_while_hidden: bool,
    pub(super) truncated_on_hide: bool,
    pub(super) history_filter: StreamFilterState,
    pub(super) collection_filter: StreamFilterState,
    pub(super) raw_items: Vec<ClipboardItem>,
    pub(super) available_tags: Vec<String>,
    pub(super) tag_facets: Vec<TagFacet>,
    pub(super) focused_index: Option<usize>,
    pub(super) selected_ids: Vec<String>,
    pub(super) queue_mode: PasteQueueMode,
    pub(super) has_more: bool,
    pub(super) scroll_to_top_seq: u64,
    pub(super) today_count: usize,
    pub(super) latest_capture_seq: u64,
    pub(super) search_seq: u64,
    pub(super) last_error: Option<String>,
    pub(super) cached_full_focused: Option<ClipboardItem>,
    pub(super) cached_file_entries: Option<(String, Vec<FileEntryPreview>)>,
    pub(super) active_preview_transform: Option<(String, TransformRuleId)>,
    pub(super) session_unfavorited_ids: Vec<(String, usize)>,
}

impl Default for PresenterState {
    fn default() -> Self {
        Self {
            revision: 0,
            language: qollect_core::locale::get_system_language(),
            auto_paste_enabled: true,
            surface_mode: SurfaceMode::History,
            density: WindowDensity::Normal,
            is_panel_visible: false,
            dirty_while_hidden: false,
            truncated_on_hide: false,
            history_filter: StreamFilterState::default(),
            collection_filter: StreamFilterState::default(),
            raw_items: Vec::new(),
            available_tags: Vec::new(),
            tag_facets: Vec::new(),
            focused_index: None,
            selected_ids: Vec::new(),
            queue_mode: PasteQueueMode::Off,
            has_more: false,
            scroll_to_top_seq: 0,
            today_count: 0,
            latest_capture_seq: 0,
            search_seq: 0,
            last_error: None,
            cached_full_focused: None,
            cached_file_entries: None,
            active_preview_transform: None,
            session_unfavorited_ids: Vec::new(),
        }
    }
}


pub(super) fn extract_mergeable_text(item: &ClipboardItem) -> Option<String> {
    if item.type_ == "image" {
        item.ocr_text
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
    } else {
        item.content
            .as_deref()
            .or(item.ocr_text.as_deref())
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
    }
}

pub(super) fn reset_on_panel_hidden(state: &mut PresenterState) {
    state.is_panel_visible = false;
    state.cached_full_focused = None;
    state.cached_file_entries = None;
    state.active_preview_transform = None;
    state.session_unfavorited_ids.clear();
    if state.history_filter.page_limit > DEFAULT_PAGE_SIZE {
        state.history_filter.page_limit = DEFAULT_PAGE_SIZE;
    }
    if state.collection_filter.page_limit > DEFAULT_PAGE_SIZE {
        state.collection_filter.page_limit = DEFAULT_PAGE_SIZE;
    }
    state.truncated_on_hide = state.raw_items.len() > HIDDEN_RETAINED_ITEMS;
    if state.truncated_on_hide {
        state.raw_items.truncate(HIDDEN_RETAINED_ITEMS);
        state.raw_items.shrink_to_fit();
    }
    state.focused_index = if state.raw_items.is_empty() {
        None
    } else if state.focused_index.is_some_and(|idx| idx < state.raw_items.len()) {
        state.focused_index
    } else {
        Some(0)
    };
}

impl PresenterState {
    pub(super) fn active_filter(&self) -> &StreamFilterState {
        match self.surface_mode {
            SurfaceMode::History => &self.history_filter,
            SurfaceMode::Collection => &self.collection_filter,
        }
    }

    pub(super) fn active_filter_mut(&mut self) -> &mut StreamFilterState {
        match self.surface_mode {
            SurfaceMode::History => &mut self.history_filter,
            SurfaceMode::Collection => &mut self.collection_filter,
        }
    }
}

/// Late-bound `CoreEventSink` bridge so `ClipboardManager` (constructed first) can push
/// `CoreEvent::ClipboardChanged` notifications directly into `QollectPresenter` (constructed second).

pub struct PresenterEventBridge {
    presenter: RwLock<Option<Weak<QollectPresenter>>>,
    refresh_scheduled: Arc<AtomicBool>,
}

impl Default for PresenterEventBridge {
    fn default() -> Self {
        Self {
            presenter: RwLock::new(None),
            refresh_scheduled: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl PresenterEventBridge {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn bind(&self, presenter: &Arc<QollectPresenter>) {
        *self.presenter.write() = Some(Arc::downgrade(presenter));
    }

    pub fn as_event_sink(self: &Arc<Self>) -> SharedEventSink {
        Arc::clone(self) as SharedEventSink
    }
}

impl CoreEventSink for PresenterEventBridge {
    fn emit(&self, event: CoreEvent) {
        if !matches!(event, CoreEvent::ClipboardChanged) {
            return;
        }
        let Some(weak) = self.presenter.read().clone() else {
            return;
        };
        let Some(presenter) = weak.upgrade() else {
            return;
        };
        if self
            .refresh_scheduled
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            let refresh_scheduled = Arc::clone(&self.refresh_scheduled);
            // Spawn via qollect_core::async_rt::spawn so Win32/macOS raw OS clipboard threads work safely.
            qollect_core::async_rt::spawn(async move {
                // Clear flag right before running dispatch so bursty events coalesce into one query,
                // while any event arriving mid-query schedules at most one trailing refresh.
                refresh_scheduled.store(false, Ordering::Release);
                let _ = presenter.dispatch(PresenterAction::RefreshFromCore).await;
            });
        }
    }
}

/// Pure-Rust headless UI state machine for Qollect.
/// Owns navigation, search debounce sequencing, decoupled `History` vs `Collection` filter streams,
/// multi-select FIFO/LIFO paste queues, and atomic `Arc<ViewSnapshot>` projection.

pub struct QollectPresenter {
    pub(super) manager: Arc<ClipboardManager>,
    pub(super) state: Mutex<PresenterState>,
    pub(super) ui_prefs: Arc<RwLock<UiLayoutPrefs>>,
    pub(super) ui_prefs_seq: Arc<AtomicU64>,
    pub(super) ui_prefs_write_lock: Arc<Mutex<()>>,
    pub(super) system_port: RwLock<Arc<dyn SystemIntegrationPort>>,
    pub(super) idle_trim_generation: Arc<AtomicU64>,
    pub(super) idle_trim_visible: Arc<AtomicBool>,
    pub(super) snapshot_tx: watch::Sender<Arc<ViewSnapshot>>,
    _snapshot_rx: watch::Receiver<Arc<ViewSnapshot>>,
    pub(super) now_fn: ClockFn,
}


impl QollectPresenter {
    pub fn new(manager: Arc<ClipboardManager>) -> Arc<Self> {
        Self::with_clock(manager, Arc::new(|| chrono::Utc::now().timestamp()))
    }

    pub fn with_clock(manager: Arc<ClipboardManager>, now_fn: ClockFn) -> Arc<Self> {
        let initial_state = PresenterState::default();
        let initial_snapshot = Arc::new(ViewSnapshot {
            language: initial_state.language.clone(),
            ..ViewSnapshot::default()
        });
        let (snapshot_tx, snapshot_rx) = watch::channel(initial_snapshot);

        Arc::new(Self {
            manager,
            state: Mutex::new(initial_state),
            ui_prefs: Arc::new(RwLock::new(UiLayoutPrefs::default())),
            ui_prefs_seq: Arc::new(AtomicU64::new(0)),
            ui_prefs_write_lock: Arc::new(Mutex::new(())),
            system_port: RwLock::new(Arc::new(NoopSystemIntegrationPort)),
            idle_trim_generation: Arc::new(AtomicU64::new(0)),
            idle_trim_visible: Arc::new(AtomicBool::new(false)),
            snapshot_tx,
            _snapshot_rx: snapshot_rx,
            now_fn,
        })
    }

    /// Inject the platform OS side-effect adapter during desktop host startup.
    pub fn set_system_port(&self, port: Arc<dyn SystemIntegrationPort>) {
        *self.system_port.write() = port;
    }

    pub fn system_port(&self) -> Arc<dyn SystemIntegrationPort> {
        Arc::clone(&self.system_port.read())
    }

    pub fn window_corner_radius_px(&self) -> f32 {
        self.system_port().window_corner_radius_px()
    }

    /// Cancel any pending staged idle memory trim (invoked whenever HUD becomes visible).
    pub fn cancel_idle_memory_trim(&self) {
        self.idle_trim_generation.fetch_add(1, Ordering::SeqCst);
        self.idle_trim_visible.store(true, Ordering::SeqCst);
    }

    /// Arm staged idle memory trim (`15s -> 180s -> 3600s`) using the injected [`SystemIntegrationPort`].
    pub fn arm_idle_memory_trim(&self) {
        self.idle_trim_visible.store(false, Ordering::SeqCst);
        let target_gen = self.idle_trim_generation.fetch_add(1, Ordering::SeqCst) + 1;
        let gen_ref = Arc::clone(&self.idle_trim_generation);
        let vis_ref = Arc::clone(&self.idle_trim_visible);
        let port = self.system_port();
        self.schedule_idle_memory_trim(
            vec![
                IDLE_MEMORY_TRIM_DELAY,
                DEEP_IDLE_MEMORY_TRIM_DELAY,
                WORKING_SET_EMPTY_IDLE_DELAY,
            ],
            Arc::new(move || {
                gen_ref.load(Ordering::SeqCst) == target_gen && !vis_ref.load(Ordering::SeqCst)
            }),
            Arc::new(move |stage_idx| {
                if stage_idx >= 2 {
                    port.trim_working_set();
                } else {
                    port.trim_process_heap();
                }
            }),
        );
    }

    pub(super) fn mutate_ui_prefs(
        &self,
        mutate: impl FnOnce(&mut UiLayoutPrefs),
    ) -> (UiLayoutPrefs, u64) {
        let mut prefs = self.ui_prefs.write();
        mutate(&mut prefs);
        let seq = self.ui_prefs_seq.fetch_add(1, Ordering::AcqRel) + 1;
        (prefs.clone(), seq)
    }

    pub(super) fn persist_ui_prefs_in_background(&self, snapshot: UiLayoutPrefs, seq: u64) {
        let config_repo = Arc::clone(self.manager.config_repo());
        let seq_ref = Arc::clone(&self.ui_prefs_seq);
        let write_lock = Arc::clone(&self.ui_prefs_write_lock);
        qollect_core::async_rt::spawn(async move {
            let _guard = write_lock.lock().await;
            if seq_ref.load(Ordering::Acquire) != seq {
                return;
            }
            if let Ok(json) = serde_json::to_string(&snapshot) {
                let _ = config_repo
                    .save_raw_config_value(UI_PREFS_CONFIG_KEY, &json)
                    .await;
            }
        });
    }

    pub(super) async fn save_ui_prefs_now(&self, snapshot: &UiLayoutPrefs, seq: u64) {
        let _guard = self.ui_prefs_write_lock.lock().await;
        if self.ui_prefs_seq.load(Ordering::Acquire) != seq {
            return;
        }
        if let Ok(json) = serde_json::to_string(snapshot) {
            let _ = self
                .manager
                .config_repo()
                .save_raw_config_value(UI_PREFS_CONFIG_KEY, &json)
                .await;
        }
    }

    pub(super) async fn load_ui_prefs_from_db(&self) -> UiLayoutPrefs {
        let loaded = self
            .manager
            .config_repo()
            .load_raw_config_value(UI_PREFS_CONFIG_KEY)
            .await
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<UiLayoutPrefs>(&raw).ok())
            .unwrap_or_default();
        let mut guard = self.ui_prefs.write();
        *guard = loaded.clone();
        self.ui_prefs_seq.fetch_add(1, Ordering::AcqRel);
        loaded
    }

    pub(super) fn persist_recent_searches(
        &self,
        history_recent: Vec<String>,
        collection_recent: Vec<String>,
    ) {
        let (snapshot, seq) = self.mutate_ui_prefs(|prefs| {
            prefs.recent_searches = history_recent;
            prefs.collection_recent_searches = collection_recent;
        });
        self.persist_ui_prefs_in_background(snapshot, seq);
    }

    /// Lock-free synchronous snapshot read for 120fps GPU render callbacks.
    pub fn snapshot(&self) -> Arc<ViewSnapshot> {
        self.snapshot_tx.borrow().clone()
    }

    /// Subscribe to reactive `Arc<ViewSnapshot>` updates.
    pub fn subscribe(&self) -> watch::Receiver<Arc<ViewSnapshot>> {
        self.snapshot_tx.subscribe()
    }

    pub(crate) fn manager(&self) -> &Arc<ClipboardManager> {
        &self.manager
    }

    #[cfg(test)]
    pub(crate) async fn raw_item_count(&self) -> usize {
        self.state.lock().await.raw_items.len()
    }

    /// Resolve and validate the local path for `RevealItemInFolder` with strongly-typed errors.
    pub fn resolve_reveal_target_path(
        item_type: &str,
        image_paths: Option<&str>,
        content: Option<&str>,
        image_dir: &std::path::Path,
    ) -> PresenterResult<String> {
        match item_type {
            "image" => {
                let (orig, thumb) = projection::extract_image_paths(image_paths, image_dir);
                orig.or(thumb).ok_or(PresenterError::Validation {
                    key: ErrorMessageKey::ImagePathMissing,
                    detail: None,
                })
            }
            "file" => content
                .and_then(|raw| raw.lines().map(str::trim).find(|l| !l.is_empty()))
                .map(ToString::to_string)
                .ok_or(PresenterError::Validation {
                    key: ErrorMessageKey::FilePathEmpty,
                    detail: None,
                }),
            _ => Err(PresenterError::Validation {
                key: ErrorMessageKey::RevealUnsupportedType,
                detail: None,
            }),
        }
    }

    async fn current_locale(&self) -> Locale {
        Locale::from_tag(&self.state.lock().await.language)
    }

    /// Hydrate the complete, untruncated original text content of an item directly from SQLite.
    /// Prevents `EditContent` from ever overwriting full text with a truncated preview/snippet.
    pub async fn load_full_item_content(&self, item_id: &str) -> PresenterResult<String> {
        let item = self
            .manager
            .get_item_by_id(item_id)
            .await
            .map_err(|e| {
                PresenterError::validation_detail(ErrorMessageKey::ReadOriginalFailed, e)
            })?
            .ok_or_else(|| PresenterError::NotFound {
                item_id: item_id.to_string(),
            })?;
        Ok(item.content.unwrap_or_default())
    }

    /// Prepare offline QR for short text/link/code (`<= 450B`), or stage opt-in E2EE relay upload.
    pub async fn prepare_share_modal(
        &self,
        item_id: &str,
    ) -> PresenterResult<PreparedShareModal> {
        let full = self
            .manager
            .get_item_by_id(item_id)
            .await
            .map_err(PresenterError::storage)?
            .ok_or_else(|| {
                PresenterError::validation(ErrorMessageKey::ItemMissingOrDeleted, None)
            })?;
        let trimmed = full.content.as_deref().unwrap_or("").trim();
        if matches!(full.type_.as_str(), "text" | "link" | "code")
            && !trimmed.is_empty()
            && trimmed.len() <= LOCAL_QR_TEXT_LIMIT
        {
            let (qr_png_bytes, text) = prepare_offline_qr(&full.type_, full.content.as_deref())
                .map_err(|e| PresenterError::validation_detail(ErrorMessageKey::InvalidInput, e))?;
            return Ok(PreparedShareModal::LocalQr { qr_png_bytes, text });
        }

        let relay_cfg = self.manager.load_share_relay_config().await.unwrap_or_default();
        if !relay_cfg.is_configured() {
            return Err(PresenterError::validation(
                ErrorMessageKey::ShareRelayNotConfigured,
                None,
            ));
        }
        let base = validate_share_relay_url(relay_cfg.trimmed_endpoint())
            .map_err(|e| PresenterError::validation_detail(ErrorMessageKey::InvalidInput, e))?;
        let image_dir = self.manager.image_dir().to_path_buf();
        let item_for_io = full.clone();
        let payload = tokio::task::spawn_blocking(move || {
            read_share_payload_for_item(&item_for_io, &image_dir)
        })
        .await
        .map_err(PresenterError::internal)?
        .map_err(|e| PresenterError::validation_detail(ErrorMessageKey::InvalidInput, e))?;

        let cache_key = format!("{base}|{}:{}", full.id, full.updated_at);
        if let Some(hit) = lookup_cached_share(&cache_key) {
            return Ok(PreparedShareModal::CloudReady {
                qr_png_bytes: hit.qr_png_bytes,
                download_url: hit.download_url,
                ttl_seconds: hit.ttl_seconds,
                filename: payload.filename,
            });
        }

        Ok(PreparedShareModal::NeedsCloudConfirm {
            content_type: payload.content_type,
            filename: payload.filename,
            payload_bytes: payload.raw_bytes.len(),
            relay_endpoint: base,
        })
    }

    /// Encrypt locally with AES-256-GCM and upload to the user-configured HTTPS share relay.
    pub async fn upload_share_item(&self, item_id: &str) -> PresenterResult<PreparedShareModal> {
        let full = self
            .manager
            .get_item_by_id(item_id)
            .await
            .map_err(PresenterError::storage)?
            .ok_or_else(|| {
                PresenterError::validation(ErrorMessageKey::ItemMissingOrDeleted, None)
            })?;
        let relay_cfg = self.manager.load_share_relay_config().await.unwrap_or_default();
        if !relay_cfg.is_configured() {
            return Err(PresenterError::validation(
                ErrorMessageKey::ShareRelayNotConfigured,
                None,
            ));
        }
        let image_dir = self.manager.image_dir().to_path_buf();
        let item_for_io = full.clone();
        let payload = tokio::task::spawn_blocking(move || {
            read_share_payload_for_item(&item_for_io, &image_dir)
        })
        .await
        .map_err(PresenterError::internal)?
        .map_err(|e| PresenterError::validation_detail(ErrorMessageKey::InvalidInput, e))?;

        let cache_key = format!("{}:{}", full.id, full.updated_at);
        let uploaded = upload_encrypted_share(
            relay_cfg.trimmed_endpoint(),
            relay_cfg.trimmed_token(),
            Some(&cache_key),
            &payload.raw_bytes,
            &payload.content_type,
            payload.filename.clone(),
        )
        .await
        .map_err(PresenterError::network)?;

        Ok(PreparedShareModal::CloudReady {
            qr_png_bytes: uploaded.qr_png_bytes,
            download_url: uploaded.download_url,
            ttl_seconds: uploaded.ttl_seconds,
            filename: payload.filename,
        })
    }

    /// Clear ephemeral plaintext search history, selections, and transient caches (for Clear All Data).
    pub(crate) async fn clear_ephemeral_ui_state(&self) {
        let mut state = self.state.lock().await;
        state.history_filter.recent_searches.clear();
        state.collection_filter.recent_searches.clear();
        state.selected_ids.clear();
        state.cached_full_focused = None;
        state.cached_file_entries = None;
    }

    /// Dispatch a user or system intent, mutate presenter/core state atomically, broadcast a new
    /// `Arc<ViewSnapshot>` if state changed, and return declarative `ShellEffect`s for the thin UI shell.
    pub async fn dispatch(&self, action: PresenterAction) -> PresenterResult<Vec<ShellEffect>> {
        // Keep slow/blocking I/O outside `self.state` mutex so search, focus movement, and hiding stay instant.
        match action {
            PresenterAction::RecognizeItemOcr { item_id } => {
                let text = self
                    .manager
                    .recognize_image_and_update(&item_id)
                    .await
                    .map_err(PresenterError::internal)?;
                let chars = text.chars().count();
                let mut state = self.state.lock().await;
                let locale = Locale::from_tag(&state.language);
                state.last_error = None;
                state.cached_full_focused = None;
                self.reload_stream_into_state(&mut state, true).await?;
                let effects = vec![ShellEffect::ToastFeedback {
                    message: i18n::toasts::ocr_indexed(locale, chars),
                }];
                self.publish_snapshot(&mut state).await;
                return Ok(effects);
            }
            PresenterAction::ShareItem { item_id } => {
                let locale = self.current_locale().await;
                let prepared = self.prepare_share_modal(&item_id).await?;
                let copy_val = match prepared {
                    PreparedShareModal::LocalQr { text, .. } => text,
                    PreparedShareModal::CloudReady { download_url, .. } => download_url,
                    PreparedShareModal::NeedsCloudConfirm { .. } => {
                        return Err(PresenterError::validation(
                            ErrorMessageKey::InvalidInput,
                            Some("Confirm cloud share upload in the share modal".into()),
                        ));
                    }
                };
                let message = match self.manager.copy_plain_text(&copy_val).await {
                    Ok(()) => i18n::toasts::share_qr_copied(locale),
                    Err(err) => i18n::toasts::share_qr_copy_failed(locale, &err.to_string()),
                };
                return Ok(vec![ShellEffect::ToastFeedback { message }]);
            }
            PresenterAction::RevealItemInFolder { item_id } => {
                let locale = self.current_locale().await;
                let full = self
                    .manager
                    .get_item_by_id(&item_id)
                    .await
                    .map_err(PresenterError::storage)?
                    .ok_or_else(|| PresenterError::NotFound {
                        item_id: item_id.clone(),
                    })?;
                let image_dir = self.manager.image_dir().to_path_buf();
                let target_path = Self::resolve_reveal_target_path(
                    full.type_.as_str(),
                    full.image_paths.as_deref(),
                    full.content.as_deref(),
                    &image_dir,
                )?;
                let is_image = full.type_ == "image";
                let reveal_result = tokio::task::spawn_blocking(move || {
                    let canonical =
                        qollect_core::core::safe_open::canonicalize_non_unc_path(&target_path)?;
                    if is_image
                        && !qollect_core::core::safe_open::is_path_within_dir(
                            &canonical, &image_dir,
                        )
                    {
                        return Err(i18n::errors::format_error(
                            locale,
                            ErrorMessageKey::ImageOutsideManagedDir,
                            None,
                        ));
                    }
                    qollect_core::core::safe_open::reveal_path_in_explorer(&canonical)
                })
                .await
                .map_err(|e| {
                    PresenterError::validation_detail(ErrorMessageKey::RevealTaskFailed, e)
                })?;
                let mut effects = Vec::new();
                if let Err(err) = reveal_result {
                    effects.push(ShellEffect::ToastFeedback { message: err });
                }
                return Ok(effects);
            }
            PresenterAction::OpenItemTarget { item_id } => {
                let full = self
                    .manager
                    .get_item_by_id(&item_id)
                    .await
                    .map_err(PresenterError::storage)?
                    .ok_or_else(|| PresenterError::NotFound {
                        item_id: item_id.clone(),
                    })?;
                let open_res = match full.type_.as_str() {
                    "link" => {
                        let raw = full.content.unwrap_or_default();
                        let trimmed = raw.trim();
                        let url = if trimmed.contains("://") {
                            trimmed.to_string()
                        } else {
                            format!("https://{trimmed}")
                        };
                        tokio::task::spawn_blocking(move || {
                            qollect_core::core::safe_open::open_http_url(&url)
                        })
                        .await
                        .map_err(PresenterError::internal)?
                    }
                    "file" => {
                        let first = full
                            .content
                            .as_deref()
                            .and_then(|raw| raw.lines().map(str::trim).find(|l| !l.is_empty()))
                            .unwrap_or_default()
                            .to_string();
                        tokio::task::spawn_blocking(move || {
                            qollect_core::core::safe_open::open_local_file_safely(&first)
                        })
                        .await
                        .map_err(PresenterError::internal)?
                    }
                    _ => Ok(()),
                };
                let mut effects = Vec::new();
                if let Err(err) = open_res {
                    effects.push(ShellEffect::ToastFeedback { message: err });
                }
                return Ok(effects);
            }
            _ => {}
        }

        let mut state = self.state.lock().await;
        let was_visible = state.is_panel_visible;
        let mut effects = Vec::new();
        state.last_error = None;

        match action {
            action @ (PresenterAction::Initialize
            | PresenterAction::RefreshFromCore
            | PresenterAction::SetPanelVisible(_)
            | PresenterAction::SetWindowDensity(_)
            | PresenterAction::ToggleSurfaceMode
            | PresenterAction::SetSurfaceMode(_)
            | PresenterAction::MoveFocusDown
            | PresenterAction::MoveFocusUp
            | PresenterAction::FocusIndex(_)
            | PresenterAction::JumpToTimelineBucket(_)
            | PresenterAction::FocusSearchInput
            | PresenterAction::UpdateSearchInput(_)
            | PresenterAction::CommitDebouncedSearch { .. }
            | PresenterAction::SearchImmediate(_)
            | PresenterAction::RemoveRecentSearch(_)
            | PresenterAction::ClearRecentSearches
            | PresenterAction::SetTypeFilter(_)
            | PresenterAction::ToggleTagFilter(_)
            | PresenterAction::ToggleTagMatchMode
            | PresenterAction::ClearTagFilters
            | PresenterAction::ApplyInlineTagSuggestion { .. }
            | PresenterAction::ClearActiveFilters
            | PresenterAction::LoadMore) => {
                self.dispatch_filter_action(&mut state, &mut effects, action)
                    .await?;
            }
            action @ (PresenterAction::ToggleSelectItem(_)
            | PresenterAction::SelectAllVisible
            | PresenterAction::SelectRangeTo { .. }
            | PresenterAction::ClearSelection
            | PresenterAction::HandleEscape
            | PresenterAction::CyclePasteQueueMode
            | PresenterAction::SetPasteQueueMode(_)
            | PresenterAction::ConfirmPaste { .. }
            | PresenterAction::SearchAndConfirmPaste { .. }
            | PresenterAction::QuickPasteById { .. }
            | PresenterAction::QuickPasteVisibleIndex { .. }
            | PresenterAction::ConfirmMergeSelectedPaste { .. }
            | PresenterAction::CopyMergedSelected { .. }
            | PresenterAction::CopyFocusedOrSelected
            | PresenterAction::CopyItemOnly { .. }
            | PresenterAction::PasteQuickEntity { .. }
            | PresenterAction::TogglePreviewTransform { .. }
            | PresenterAction::PreviewAndCopyTransform { .. }
            | PresenterAction::ApplyTransformAndPaste { .. }) => {
                self.dispatch_paste_action(&mut state, &mut effects, action)
                    .await?;
            }
            action => {
                self.dispatch_item_action(&mut state, &mut effects, action)
                    .await?;
            }
        }

        if !was_visible && state.is_panel_visible {
            self.cancel_idle_memory_trim();
        } else if (was_visible && !state.is_panel_visible)
            || effects.iter().any(|e| matches!(e, ShellEffect::HideWindow))
        {
            self.arm_idle_memory_trim();
        }

        Ok(effects)
    }

    pub(super) async fn switch_surface_mode(
        &self,
        state: &mut PresenterState,
        target: SurfaceMode,
    ) -> PresenterResult<()> {
        state.surface_mode = target;
        state.selected_ids.clear();
        state.session_unfavorited_ids.clear();
        state.focused_index = None;
        state.cached_full_focused = None;
        self.reload_stream_into_state(state, false).await
    }

    pub(super) async fn reload_stream_into_state(
        &self,
        state: &mut PresenterState,
        preserve_focus_id: bool,
    ) -> PresenterResult<()> {
        let prev_focused_id = if preserve_focus_id {
            state
                .focused_index
                .and_then(|idx| state.raw_items.get(idx))
                .map(|item| item.id.clone())
        } else {
            None
        };

        let surface = state.surface_mode;
        let filter = state.active_filter().clone();
        let limit = filter.page_limit.clamp(1, MAX_PAGE_LIMIT);

        let tag_facets = self
            .manager
            .get_tag_facets(120, surface == SurfaceMode::Collection)
            .await
            .unwrap_or_default();
        let available_tags: Vec<String> = tag_facets.iter().map(|f| f.tag.clone()).collect();

        let text_query = filter.effective_text_query_with_known_tags(&available_tags);
        let mut fetched = match surface {
            SurfaceMode::History => {
                if filter.has_committed_user_filters() {
                    let core_filters = filter.to_core_search_filters_with_known_tags(
                        SurfaceMode::History,
                        &available_tags,
                    );
                    self.manager
                        .search_items_with_filters_ui(&text_query, core_filters, limit + 1)
                        .await
                        .map_err(PresenterError::storage)?
                } else {
                    self.manager
                        .get_recent_light((limit + 1) as i32)
                        .await
                        .map_err(PresenterError::storage)?
                }
            }
            SurfaceMode::Collection => {
                if filter.has_committed_user_filters() {
                    let core_filters = filter.to_core_search_filters_with_known_tags(
                        SurfaceMode::Collection,
                        &available_tags,
                    );
                    self.manager
                        .search_items_with_filters_ui(&text_query, core_filters, limit + 1)
                        .await
                        .map_err(PresenterError::storage)?
                } else {
                    self.manager
                        .get_collection_favorite_items()
                        .await
                        .map_err(PresenterError::storage)?
                }
            }
        };

        // Keep session-unfavorited cards in place during the current Collection view session
        // so accidental star clicks can be undone with a single click.
        if surface == SurfaceMode::Collection
            && !filter.has_committed_user_filters()
            && !state.session_unfavorited_ids.is_empty()
        {
            let mut ordered = state.session_unfavorited_ids.clone();
            ordered.sort_by_key(|(_, orig_idx)| *orig_idx);
            let mut still_valid = Vec::new();
            for (unfav_id, orig_idx) in ordered {
                if fetched.iter().any(|it| it.id == unfav_id) {
                    continue;
                }
                if let Ok(Some(item)) = self.manager.get_item_by_id(&unfav_id).await {
                    let pos = orig_idx.min(fetched.len());
                    fetched.insert(pos, item);
                    still_valid.push((unfav_id, orig_idx));
                }
            }
            state.session_unfavorited_ids = still_valid;
        }

        let has_more = fetched.len() > limit;
        if fetched.len() > limit {
            fetched.truncate(limit);
        }

        // Prune selected IDs that are no longer visible in the active stream.
        state
            .selected_ids
            .retain(|sel_id| fetched.iter().any(|item| &item.id == sel_id));

        state.focused_index = if fetched.is_empty() {
            None
        } else if let Some(prev_id) = prev_focused_id {
            fetched
                .iter()
                .position(|item| item.id == prev_id)
                .or_else(|| Some(0))
        } else {
            Some(0)
        };

        state.raw_items = fetched;
        state.available_tags = available_tags;
        state.tag_facets = tag_facets;
        state.has_more = has_more;
        state.today_count = self.manager.count_today_items().await;
        Ok(())
    }

    pub(super) async fn resolve_full_item_by_id(
        &self,
        state: &PresenterState,
        item_id: &str,
    ) -> PresenterResult<ClipboardItem> {
        if let Some(ref cached) = state.cached_full_focused {
            if cached.id == item_id && !cached.content_truncated && !cached.ocr_truncated {
                return Ok(cached.clone());
            }
        }
        if let Some(existing) = state.raw_items.iter().find(|i| i.id == item_id) {
            if !existing.content_truncated && !existing.ocr_truncated {
                return Ok(existing.clone());
            }
        }
        self.manager
            .get_item_by_id(item_id)
            .await
            .map_err(PresenterError::storage)?
            .ok_or_else(|| PresenterError::NotFound {
                item_id: item_id.to_string(),
            })
    }

    pub(super) async fn write_item_to_clipboard(
        &self,
        item: &ClipboardItem,
        plain_text_only: bool,
        skip_touch: bool,
    ) -> PresenterResult<()> {
        if plain_text_only && item.type_ != "image" && item.type_ != "file" {
            let text = item
                .content
                .as_deref()
                .or(item.ocr_text.as_deref())
                .unwrap_or_default();
            self.manager
                .copy_plain_text(text)
                .await
                .map_err(PresenterError::clipboard)?;
            if !skip_touch {
                let _ = self.manager.touch(&item.id).await;
            }
            Ok(())
        } else {
            self.manager
                .copy_to_clipboard_ext(item, skip_touch)
                .await
                .map_err(PresenterError::clipboard)
        }
    }

    pub(super) async fn hydrate_preview(
        &self,
        state: &mut PresenterState,
    ) -> Option<PreviewViewModel> {
        if !state.is_panel_visible {
            return None;
        }
        let idx = state.focused_index?;
        let light_item = state.raw_items.get(idx)?.clone();

        let full_item = if light_item.content_truncated || light_item.ocr_truncated {
            let reuse_cache = state
                .cached_full_focused
                .as_ref()
                .map(|c| c.id == light_item.id && c.updated_at == light_item.updated_at)
                .unwrap_or(false);
            if reuse_cache {
                state
                    .cached_full_focused
                    .clone()
                    .unwrap_or_else(|| light_item.clone())
            } else if let Ok(Some(loaded)) = self.manager.get_item_by_id(&light_item.id).await {
                state.cached_full_focused = Some(loaded.clone());
                loaded
            } else {
                light_item
            }
        } else {
            light_item
        };

        let file_entries = if full_item.type_ == "file" {
            let cache_hit = state
                .cached_file_entries
                .as_ref()
                .is_some_and(|(id, _)| id == &full_item.id);
            if cache_hit {
                state
                    .cached_file_entries
                    .as_ref()
                    .map(|(_, entries)| entries.clone())
                    .unwrap_or_default()
            } else {
                let raw_paths = full_item.content.clone().unwrap_or_default();
                let entries = tokio::task::spawn_blocking(move || inspect_file_entries(&raw_paths))
                    .await
                    .unwrap_or_default();
                state.cached_file_entries = Some((full_item.id.clone(), entries.clone()));
                entries
            }
        } else {
            Vec::new()
        };

        let active_transform_for_item = state
            .active_preview_transform
            .as_ref()
            .and_then(|(id, rule)| (id == &full_item.id).then_some(*rule));
        let now_secs = (self.now_fn)();

        Some(project_preview_model(
            &full_item,
            self.manager.image_dir(),
            &state.language,
            now_secs,
            active_transform_for_item,
            file_entries,
        ))
    }

}
