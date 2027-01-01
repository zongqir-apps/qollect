mod dispatch_external;
mod dispatch_filter;
mod dispatch_items;
mod dispatch_paste;
mod projection;
mod stream_query;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Weak};

use parking_lot::RwLock;
use qollect_core::core::clipboard_manager::ClipboardManager;
use qollect_core::core::models::{ClipboardItem, TagFacet};
use qollect_core::core::safe_open::FileEntryPreview;
use qollect_core::events::{CoreEvent, CoreEventSink, SharedEventSink};
use tokio::sync::{watch, Mutex};

use crate::actions::{PresenterAction, ShellEffect};
use crate::error::PresenterResult;
use crate::i18n::Locale;
use crate::model::{
    PasteQueueMode, StreamFilterState, SurfaceMode, UiLayoutPrefs, ViewSnapshot,
    DEFAULT_PAGE_SIZE, UI_PREFS_CONFIG_KEY,
};
use crate::ports::{
    DEEP_IDLE_MEMORY_TRIM_DELAY, IDLE_MEMORY_TRIM_DELAY, NoopSystemIntegrationPort,
    SystemIntegrationPort, WORKING_SET_EMPTY_IDLE_DELAY,
};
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
    pub(super) single_click_paste: bool,
    pub(super) glass_opacity_pct: Option<u8>,
    pub(super) ui_scale_pct: u8,
    pub(super) surface_mode: SurfaceMode,
    pub(super) is_panel_visible: bool,
    pub(super) preview_open: bool,
    pub(super) dirty_while_hidden: bool,
    pub(super) truncated_on_hide: bool,
    pub(super) history_filter: StreamFilterState,
    pub(super) collection_filter: StreamFilterState,
    pub(super) raw_items: Vec<ClipboardItem>,
    pub(super) available_tags: Vec<String>,
    pub(super) tag_facets: Vec<TagFacet>,
    pub(super) tag_facets_dirty: bool,
    pub(super) tag_facets_surface: Option<SurfaceMode>,
    pub(super) focused_index: Option<usize>,
    pub(super) selected_ids: Vec<String>,
    pub(super) selection_anchor_id: Option<String>,
    pub(super) queue_mode: PasteQueueMode,
    pub(super) has_more: bool,
    pub(super) scroll_to_top_seq: u64,
    pub(super) today_count: usize,
    pub(super) latest_capture_seq: u64,
    pub(super) data_cleared_seq: u64,
    pub(super) search_seq: u64,
    pub(super) last_error: Option<String>,
    pub(super) cached_full_focused: Option<ClipboardItem>,
    pub(super) cached_file_entries: Option<(String, Vec<FileEntryPreview>)>,
    pub(super) cached_image_meta: Option<(String, Option<qollect_core::core::safe_open::ImageFileMeta>)>,
    pub(super) active_preview_transform: Option<(String, TransformRuleId)>,
    pub(super) session_unfavorited_ids: Vec<(String, usize)>,
}

impl Default for PresenterState {
    fn default() -> Self {
        Self {
            revision: 0,
            language: qollect_core::locale::get_system_language(),
            auto_paste_enabled: true,
            single_click_paste: false,
            glass_opacity_pct: None,
            ui_scale_pct: crate::model::DEFAULT_UI_SCALE_PCT,
            surface_mode: SurfaceMode::History,
            is_panel_visible: false,
            preview_open: false,
            dirty_while_hidden: false,
            truncated_on_hide: false,
            history_filter: StreamFilterState::default(),
            collection_filter: StreamFilterState::default(),
            raw_items: Vec::new(),
            available_tags: Vec::new(),
            tag_facets: Vec::new(),
            tag_facets_dirty: true,
            tag_facets_surface: None,
            focused_index: None,
            selected_ids: Vec::new(),
            selection_anchor_id: None,
            queue_mode: PasteQueueMode::Off,
            has_more: false,
            scroll_to_top_seq: 0,
            today_count: 0,
            latest_capture_seq: 0,
            data_cleared_seq: 0,
            search_seq: 0,
            last_error: None,
            cached_full_focused: None,
            cached_file_entries: None,
            cached_image_meta: None,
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
    state.cached_image_meta = None;
    state.active_preview_transform = None;
    state.session_unfavorited_ids.clear();
    if state.queue_mode == PasteQueueMode::Off {
        state.selected_ids.clear();
        state.selection_anchor_id = None;
    }
    if state.selected_ids.is_empty() {
        if state.history_filter.page_limit > DEFAULT_PAGE_SIZE {
            state.history_filter.page_limit = DEFAULT_PAGE_SIZE;
        }
        if state.collection_filter.page_limit > DEFAULT_PAGE_SIZE {
            state.collection_filter.page_limit = DEFAULT_PAGE_SIZE;
        }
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
    pub(super) fn mark_tag_facets_dirty(&mut self) {
        self.tag_facets_dirty = true;
    }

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
    pub(super) hud_position_mode: RwLock<String>,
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
            hud_position_mode: RwLock::new("center".to_string()),
            idle_trim_generation: Arc::new(AtomicU64::new(0)),
            idle_trim_visible: Arc::new(AtomicBool::new(false)),
            snapshot_tx,
            _snapshot_rx: snapshot_rx,
            now_fn,
        })
    }

    /// Inject the platform OS side-effect adapter during desktop host startup
    /// and immediately replay persisted HUD placement settings to the new port.
    pub fn set_system_port(&self, port: Arc<dyn SystemIntegrationPort>) {
        let mode = self.hud_position_mode.read().clone();
        let last_pos = {
            let prefs = self.ui_prefs.read();
            prefs.last_hud_x.zip(prefs.last_hud_y)
        };
        port.set_hud_position_mode(&mode);
        if let Some((x, y)) = last_pos {
            port.record_last_hud_position(x, y);
        }
        *self.system_port.write() = port;
    }

    pub(super) fn apply_hud_position_mode(&self, mode: &str) {
        let normalized = match mode.trim() {
            "cursor" => "cursor",
            "caret" => "caret",
            "last" => "last",
            _ => "center",
        };
        *self.hud_position_mode.write() = normalized.to_string();
        self.system_port().set_hud_position_mode(normalized);
    }

    pub fn system_port(&self) -> Arc<dyn SystemIntegrationPort> {
        Arc::clone(&self.system_port.read())
    }

    pub fn window_corner_radius_px(&self) -> f32 {
        self.system_port().window_corner_radius_px()
    }

    pub fn prefers_reduced_motion(&self) -> bool {
        self.system_port().prefers_reduced_motion()
    }

    pub async fn set_glass_opacity_live(&self, opacity: f32) {
        let clamped = opacity.clamp(0.40, 1.00);
        let pct = (clamped * 100.0).round().clamp(40.0, 100.0) as u8;
        let (prefs_snap, seq) = self.mutate_ui_prefs(|p| {
            p.glass_opacity = Some(clamped);
        });
        self.save_ui_prefs_now(&prefs_snap, seq).await;
        let mut state = self.state.lock().await;
        if state.glass_opacity_pct != Some(pct) {
            state.glass_opacity_pct = Some(pct);
            self.publish_snapshot(&mut state).await;
        }
    }

    pub async fn set_ui_scale_pct_live(&self, raw_pct: u8) -> u8 {
        let pct = crate::model::normalize_ui_scale_pct(raw_pct);
        let (prefs_snap, seq) = self.mutate_ui_prefs(|p| {
            p.ui_scale_pct = Some(pct);
        });
        self.save_ui_prefs_now(&prefs_snap, seq).await;
        let mut state = self.state.lock().await;
        if state.ui_scale_pct != pct {
            state.ui_scale_pct = pct;
            self.publish_snapshot(&mut state).await;
        }
        pct
    }

    /// Cancel any pending staged idle memory trim (invoked whenever HUD becomes visible).
    pub fn cancel_idle_memory_trim(&self) {
        self.idle_trim_generation.fetch_add(1, Ordering::SeqCst);
        self.idle_trim_visible.store(true, Ordering::SeqCst);
    }

    /// Arm staged idle memory trim (`15s -> 60s -> 3600s`) using the injected [`SystemIntegrationPort`].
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

    pub(super) async fn current_locale(&self) -> Locale {
        Locale::from_tag(&self.state.lock().await.language)
    }

    /// Clear ephemeral plaintext search history, selections, and transient caches (for Clear All Data).
    pub(crate) async fn clear_ephemeral_ui_state(&self) {
        let mut state = self.state.lock().await;
        state.history_filter.clear_active_filters();
        state.collection_filter.clear_active_filters();
        state.history_filter.recent_searches.clear();
        state.collection_filter.recent_searches.clear();
        state.selected_ids.clear();
        state.selection_anchor_id = None;
        state.queue_mode = PasteQueueMode::Off;
        state.cached_full_focused = None;
        state.cached_file_entries = None;
        state.active_preview_transform = None;
        state.session_unfavorited_ids.clear();
        state.data_cleared_seq = state.data_cleared_seq.wrapping_add(1);
        state.mark_tag_facets_dirty();
    }

    /// Dispatch a user or system intent, mutate presenter/core state atomically, broadcast a new
    /// `Arc<ViewSnapshot>` if state changed, and return declarative `ShellEffect`s for the thin UI shell.
    pub async fn dispatch(&self, action: PresenterAction) -> PresenterResult<Vec<ShellEffect>> {
        // Keep slow/blocking I/O outside `self.state` mutex so search, focus movement, and hiding stay instant.
        if let Some(effects) = self.try_dispatch_external_io(&action).await? {
            return Ok(effects);
        }

        let mut state = self.state.lock().await;
        let was_visible = state.is_panel_visible;
        let mut effects = Vec::new();
        state.last_error = None;

        match action {
            action @ (PresenterAction::Initialize
            | PresenterAction::RefreshFromCore
            | PresenterAction::SetPanelVisible(_)
            | PresenterAction::SetPreviewOpen(_)
            | PresenterAction::ToggleSurfaceMode
            | PresenterAction::SetSurfaceMode(_)
            | PresenterAction::MoveFocusDown
            | PresenterAction::MoveFocusUp
            | PresenterAction::MoveFocusPageDown
            | PresenterAction::MoveFocusPageUp
            | PresenterAction::MoveFocusFirst
            | PresenterAction::MoveFocusLast
            | PresenterAction::FocusIndex(_)
            | PresenterAction::JumpToTimelineBucket(_)
            | PresenterAction::FocusSearchInput
            | PresenterAction::UpdateSearchInput(_)
            | PresenterAction::CommitDebouncedSearch { .. }
            | PresenterAction::SearchImmediate(_)
            | PresenterAction::RemoveRecentSearch(_)
            | PresenterAction::ClearRecentSearches
            | PresenterAction::SetTypeFilter(_)
            | PresenterAction::SetSourceFilter(_)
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
            | PresenterAction::ExtendSelectionDown
            | PresenterAction::ExtendSelectionUp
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
}

#[cfg(test)]
impl QollectPresenter {
    pub(crate) async fn raw_item_count(&self) -> usize {
        self.state.lock().await.raw_items.len()
    }
}
