use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};

use parking_lot::RwLock;
use qollect_core::core::clipboard_manager::ClipboardManager;
use qollect_core::core::models::{ClipboardItem, WindowMetadata};
use qollect_core::email::{EmailRelayConfig, EmailService};
use qollect_core::share::service::{prepare_share_data, ShareMethod};
use qollect_core::events::{CoreEvent, CoreEventSink, SharedEventSink};
use tokio::sync::{watch, Mutex};

use crate::actions::{PresenterAction, ShellEffect};
use crate::format::{
    build_card_snippet, classify_timeline_bucket, classify_timeline_tone, extract_quick_entities,
    format_card_time, format_exact_local_time, parse_color_swatch, parse_file_summary,
    parse_link_summary, truncate_for_preview_render, TimelineBucket, CARD_SNIPPET_MAX_CHARS,
};
use crate::model::{
    CardViewModel, PasteQueueMode, PreviewViewModel, StreamFilterState, SurfaceMode,
    TimelineGroupOffsets, ViewSnapshot, WindowDensity, DEFAULT_PAGE_SIZE, MAX_PAGE_LIMIT,
};
use crate::transforms::{
    apply_transform, resolve_matching_transforms, TransformContext, TransformRuleId,
};

pub const SEARCH_DEBOUNCE_DELAY_MS: u64 = 120;

pub type ClockFn = Arc<dyn Fn() -> i64 + Send + Sync>;

struct PresenterState {
    revision: u64,
    language: String,
    surface_mode: SurfaceMode,
    density: WindowDensity,
    is_panel_visible: bool,
    history_filter: StreamFilterState,
    collection_filter: StreamFilterState,
    raw_items: Vec<ClipboardItem>,
    available_tags: Vec<String>,
    focused_index: Option<usize>,
    selected_ids: Vec<String>,
    queue_mode: PasteQueueMode,
    has_more: bool,
    search_seq: u64,
    last_error: Option<String>,
    cached_full_focused: Option<ClipboardItem>,
    active_preview_transform: Option<(String, TransformRuleId)>,
}

impl Default for PresenterState {
    fn default() -> Self {
        Self {
            revision: 0,
            language: qollect_core::locale::get_system_language(),
            surface_mode: SurfaceMode::History,
            density: WindowDensity::Normal,
            is_panel_visible: false,
            history_filter: StreamFilterState::default(),
            collection_filter: StreamFilterState::default(),
            raw_items: Vec::new(),
            available_tags: Vec::new(),
            focused_index: None,
            selected_ids: Vec::new(),
            queue_mode: PasteQueueMode::Off,
            has_more: false,
            search_seq: 0,
            last_error: None,
            cached_full_focused: None,
            active_preview_transform: None,
        }
    }
}

impl PresenterState {
    fn active_filter(&self) -> &StreamFilterState {
        match self.surface_mode {
            SurfaceMode::History => &self.history_filter,
            SurfaceMode::Collection => &self.collection_filter,
        }
    }

    fn active_filter_mut(&mut self) -> &mut StreamFilterState {
        match self.surface_mode {
            SurfaceMode::History => &mut self.history_filter,
            SurfaceMode::Collection => &mut self.collection_filter,
        }
    }
}

/// Late-bound `CoreEventSink` bridge so `ClipboardManager` (constructed first) can push
/// `CoreEvent::ClipboardChanged` notifications directly into `QollectPresenter` (constructed second),
/// while optionally teeing events to a secondary host sink (e.g., Tauri IPC or test recorder).
pub struct PresenterEventBridge {
    presenter: RwLock<Option<Weak<QollectPresenter>>>,
    chained_sink: Option<SharedEventSink>,
    refresh_scheduled: Arc<AtomicBool>,
}

impl Default for PresenterEventBridge {
    fn default() -> Self {
        Self {
            presenter: RwLock::new(None),
            chained_sink: None,
            refresh_scheduled: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl PresenterEventBridge {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn with_chained(chained_sink: SharedEventSink) -> Arc<Self> {
        Arc::new(Self {
            presenter: RwLock::new(None),
            chained_sink: Some(chained_sink),
            refresh_scheduled: Arc::new(AtomicBool::new(false)),
        })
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
        if let Some(ref chained) = self.chained_sink {
            chained.emit(event.clone());
        }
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
    manager: Arc<ClipboardManager>,
    state: Mutex<PresenterState>,
    snapshot_tx: watch::Sender<Arc<ViewSnapshot>>,
    _snapshot_rx: watch::Receiver<Arc<ViewSnapshot>>,
    now_fn: ClockFn,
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
            snapshot_tx,
            _snapshot_rx: snapshot_rx,
            now_fn,
        })
    }

    /// Build a direct `SharedEventSink` bound to an already-constructed `QollectPresenter`.
    pub fn attach_core_event_sink(presenter: &Arc<Self>) -> SharedEventSink {
        let bridge = PresenterEventBridge::new();
        bridge.bind(presenter);
        bridge.as_event_sink()
    }

    /// Lock-free synchronous snapshot read for 120fps GPU render callbacks.
    pub fn snapshot(&self) -> Arc<ViewSnapshot> {
        self.snapshot_tx.borrow().clone()
    }

    pub async fn load_email_relay_config_masked(&self) -> EmailRelayConfig {
        self.manager
            .load_email_relay_config()
            .await
            .unwrap_or_default()
            .masked_for_client()
    }

    /// Subscribe to reactive `Arc<ViewSnapshot>` updates.
    pub fn subscribe(&self) -> watch::Receiver<Arc<ViewSnapshot>> {
        self.snapshot_tx.subscribe()
    }

    pub fn manager(&self) -> &Arc<ClipboardManager> {
        &self.manager
    }

    /// Dispatch a user or system intent, mutate presenter/core state atomically, broadcast a new
    /// `Arc<ViewSnapshot>` if state changed, and return declarative `ShellEffect`s for the thin UI shell.
    pub async fn dispatch(&self, action: PresenterAction) -> Result<Vec<ShellEffect>, String> {
        let mut state = self.state.lock().await;
        let mut effects = Vec::new();
        state.last_error = None;

        match action {
            PresenterAction::Initialize => {
                if let Ok(Some(cfg)) = self.manager.config_repo().load_general_config().await {
                    if !cfg.language.trim().is_empty() {
                        state.language = cfg.language;
                    }
                    if cfg.startup_favorites_view_enabled {
                        state.surface_mode = SurfaceMode::Collection;
                    }
                }
                self.reload_stream_into_state(&mut state, true).await?;
                self.publish_snapshot(&mut state).await;
            }

            PresenterAction::RefreshFromCore => {
                self.reload_stream_into_state(&mut state, true).await?;
                self.publish_snapshot(&mut state).await;
            }

            PresenterAction::SetPanelVisible(visible) => {
                state.is_panel_visible = visible;
                if visible {
                    self.reload_stream_into_state(&mut state, true).await?;
                    effects.push(ShellEffect::FocusSearchInput);
                }
                self.publish_snapshot(&mut state).await;
            }

            PresenterAction::SetWindowDensity(density) => {
                if state.density != density {
                    state.density = density;
                    self.publish_snapshot(&mut state).await;
                }
            }

            PresenterAction::ToggleSurfaceMode => {
                let target = match state.surface_mode {
                    SurfaceMode::History => SurfaceMode::Collection,
                    SurfaceMode::Collection => SurfaceMode::History,
                };
                self.switch_surface_mode(&mut state, target).await?;
                effects.push(ShellEffect::FocusSearchInput);
                self.publish_snapshot(&mut state).await;
            }

            PresenterAction::SetSurfaceMode(target) => {
                if state.surface_mode != target {
                    self.switch_surface_mode(&mut state, target).await?;
                    self.publish_snapshot(&mut state).await;
                }
            }

            PresenterAction::MoveFocusDown => {
                let total = state.raw_items.len();
                if total > 0 {
                    let next = match state.focused_index {
                        None => 0,
                        Some(curr) => (curr + 1).min(total - 1),
                    };
                    if state.focused_index != Some(next) {
                        state.focused_index = Some(next);
                        effects.push(ShellEffect::ScrollToCardIndex(next));
                        self.publish_snapshot(&mut state).await;
                    }
                }
            }

            PresenterAction::MoveFocusUp => {
                let total = state.raw_items.len();
                if total > 0 {
                    let next = match state.focused_index {
                        None => total - 1,
                        Some(curr) => curr.saturating_sub(1),
                    };
                    if state.focused_index != Some(next) {
                        state.focused_index = Some(next);
                        effects.push(ShellEffect::ScrollToCardIndex(next));
                        self.publish_snapshot(&mut state).await;
                    }
                }
            }

            PresenterAction::FocusIndex(idx) => {
                if idx < state.raw_items.len() && state.focused_index != Some(idx) {
                    state.focused_index = Some(idx);
                    self.publish_snapshot(&mut state).await;
                }
            }

            PresenterAction::JumpToTimelineBucket(bucket) => {
                if state.surface_mode == SurfaceMode::History {
                    let now_secs = (self.now_fn)();
                    let offsets = compute_timeline_offsets(&state.raw_items, now_secs);
                    if let Some(target_idx) = offsets.index_for(bucket) {
                        state.focused_index = Some(target_idx);
                        effects.push(ShellEffect::ScrollToCardIndex(target_idx));
                        self.publish_snapshot(&mut state).await;
                    }
                }
            }

            PresenterAction::FocusSearchInput => {
                effects.push(ShellEffect::FocusSearchInput);
            }

            PresenterAction::UpdateSearchInput(raw_input) => {
                state.search_seq = state.search_seq.wrapping_add(1);
                let seq = state.search_seq;
                state.active_filter_mut().input_query = raw_input;
                effects.push(ShellEffect::ScheduleSearchCommit {
                    seq,
                    delay_ms: SEARCH_DEBOUNCE_DELAY_MS,
                });
                self.publish_snapshot(&mut state).await;
            }

            PresenterAction::CommitDebouncedSearch { seq } => {
                if seq == state.search_seq {
                    let trimmed = state.active_filter().input_query.trim().to_string();
                    {
                        let filter = state.active_filter_mut();
                        filter.committed_query = trimmed.clone();
                        filter.page_limit = DEFAULT_PAGE_SIZE;
                        filter.record_recent_search(&trimmed);
                    }
                    self.reload_stream_into_state(&mut state, false).await?;
                    self.publish_snapshot(&mut state).await;
                }
            }

            PresenterAction::SearchImmediate(raw_query) => {
                state.search_seq = state.search_seq.wrapping_add(1);
                let trimmed = raw_query.trim().to_string();
                {
                    let filter = state.active_filter_mut();
                    filter.input_query = raw_query;
                    filter.committed_query = trimmed.clone();
                    filter.page_limit = DEFAULT_PAGE_SIZE;
                    filter.record_recent_search(&trimmed);
                }
                self.reload_stream_into_state(&mut state, false).await?;
                self.publish_snapshot(&mut state).await;
            }

            PresenterAction::SetTypeFilter(type_filter) => {
                {
                    let filter = state.active_filter_mut();
                    if filter.type_filter == type_filter {
                        return Ok(effects);
                    }
                    filter.type_filter = type_filter;
                    filter.page_limit = DEFAULT_PAGE_SIZE;
                }
                self.reload_stream_into_state(&mut state, false).await?;
                self.publish_snapshot(&mut state).await;
            }

            PresenterAction::ToggleTagFilter(tag) => {
                let normalized = tag.trim().to_string();
                if normalized.is_empty() {
                    return Ok(effects);
                }
                {
                    let filter = state.active_filter_mut();
                    if let Some(pos) = filter.selected_tags.iter().position(|t| t == &normalized) {
                        filter.selected_tags.remove(pos);
                    } else {
                        filter.selected_tags.push(normalized);
                    }
                    filter.page_limit = DEFAULT_PAGE_SIZE;
                }
                self.reload_stream_into_state(&mut state, false).await?;
                self.publish_snapshot(&mut state).await;
            }

            PresenterAction::ToggleWorkbenchPinnedFilter => {
                {
                    let filter = state.active_filter_mut();
                    filter.workbench_pinned_only = !filter.workbench_pinned_only;
                    filter.page_limit = DEFAULT_PAGE_SIZE;
                }
                self.reload_stream_into_state(&mut state, false).await?;
                self.publish_snapshot(&mut state).await;
            }

            PresenterAction::ClearActiveFilters => {
                state.search_seq = state.search_seq.wrapping_add(1);
                state.active_filter_mut().clear_active_filters();
                self.reload_stream_into_state(&mut state, false).await?;
                self.publish_snapshot(&mut state).await;
            }

            PresenterAction::LoadMore => {
                let current_limit = state.active_filter().page_limit;
                if state.has_more && current_limit < MAX_PAGE_LIMIT {
                    state.active_filter_mut().page_limit =
                        (current_limit + DEFAULT_PAGE_SIZE).min(MAX_PAGE_LIMIT);
                    self.reload_stream_into_state(&mut state, true).await?;
                    self.publish_snapshot(&mut state).await;
                }
            }

            PresenterAction::ToggleSelectItem(item_id) => {
                if state.raw_items.iter().any(|item| item.id == item_id) {
                    if let Some(pos) = state.selected_ids.iter().position(|id| id == &item_id) {
                        state.selected_ids.remove(pos);
                    } else {
                        state.selected_ids.push(item_id);
                    }
                    self.publish_snapshot(&mut state).await;
                }
            }

            PresenterAction::SelectAllVisible => {
                if !state.raw_items.is_empty() {
                    state.selected_ids = state
                        .raw_items
                        .iter()
                        .map(|item| item.id.clone())
                        .collect();
                    state.focused_index = Some(0);
                    self.publish_snapshot(&mut state).await;
                }
            }

            PresenterAction::ClearSelection => {
                if !state.selected_ids.is_empty() {
                    state.selected_ids.clear();
                    self.publish_snapshot(&mut state).await;
                }
            }

            PresenterAction::HandleEscape => {
                if !state.selected_ids.is_empty() {
                    state.selected_ids.clear();
                    self.publish_snapshot(&mut state).await;
                } else if state.active_filter().has_user_applied_filters() {
                    state.search_seq = state.search_seq.wrapping_add(1);
                    state.active_filter_mut().clear_active_filters();
                    self.reload_stream_into_state(&mut state, false).await?;
                    self.publish_snapshot(&mut state).await;
                } else {
                    state.is_panel_visible = false;
                    effects.push(ShellEffect::HideWindow);
                    self.publish_snapshot(&mut state).await;
                }
            }

            PresenterAction::CyclePasteQueueMode => {
                state.queue_mode = match state.queue_mode {
                    PasteQueueMode::Off => PasteQueueMode::Fifo,
                    PasteQueueMode::Fifo => PasteQueueMode::Lifo,
                    PasteQueueMode::Lifo => PasteQueueMode::Off,
                };
                self.publish_snapshot(&mut state).await;
            }

            PresenterAction::SetPasteQueueMode(mode) => {
                if state.queue_mode != mode {
                    state.queue_mode = mode;
                    self.publish_snapshot(&mut state).await;
                }
            }

            PresenterAction::ConfirmPaste { plain_text_only } => {
                if state.queue_mode != PasteQueueMode::Off && !state.selected_ids.is_empty() {
                    let next_id = match state.queue_mode {
                        PasteQueueMode::Fifo => state.selected_ids.remove(0),
                        PasteQueueMode::Lifo => {
                            state.selected_ids.pop().expect("non-empty selected_ids")
                        }
                        PasteQueueMode::Off => unreachable!(),
                    };
                    let item = self.resolve_full_item_by_id(&state, &next_id).await?;
                    self.write_item_to_clipboard(&item, plain_text_only, true)
                        .await?;
                    if state.selected_ids.is_empty() {
                        state.is_panel_visible = false;
                        effects.push(ShellEffect::HideWindow);
                    }
                    effects.push(ShellEffect::TriggerForegroundAutoPaste);
                    self.publish_snapshot(&mut state).await;
                } else if let Some(target_idx) = state
                    .focused_index
                    .filter(|&idx| idx < state.raw_items.len())
                    .or_else(|| (!state.raw_items.is_empty()).then_some(0))
                {
                    let target_id = state.raw_items[target_idx].id.clone();
                    let item = self.resolve_full_item_by_id(&state, &target_id).await?;
                    self.write_item_to_clipboard(&item, plain_text_only, false)
                        .await?;
                    state.is_panel_visible = false;
                    effects.push(ShellEffect::HideWindow);
                    effects.push(ShellEffect::TriggerForegroundAutoPaste);
                    self.publish_snapshot(&mut state).await;
                }
            }

            PresenterAction::ConfirmMergeSelectedPaste { separator } => {
                if !state.selected_ids.is_empty() {
                    let sep = separator.unwrap_or_else(|| "\n".to_string());
                    let mut pieces = Vec::with_capacity(state.selected_ids.len());
                    let ids = state.selected_ids.clone();
                    for id in &ids {
                        if let Ok(full) = self.resolve_full_item_by_id(&state, id).await {
                            if let Some(text) = full.content.or(full.ocr_text) {
                                if !text.is_empty() {
                                    pieces.push(text);
                                }
                            }
                        }
                    }
                    if !pieces.is_empty() {
                        let merged = pieces.join(&sep);
                        self.manager
                            .copy_plain_text(&merged)
                            .await
                            .map_err(|e| e.to_string())?;
                        state.selected_ids.clear();
                        state.is_panel_visible = false;
                        effects.push(ShellEffect::HideWindow);
                        effects.push(ShellEffect::TriggerForegroundAutoPaste);
                        self.publish_snapshot(&mut state).await;
                    }
                }
            }

            PresenterAction::PasteQuickEntity { value } => {
                if !value.is_empty() {
                    self.manager
                        .copy_plain_text(&value)
                        .await
                        .map_err(|e| e.to_string())?;
                    state.is_panel_visible = false;
                    effects.push(ShellEffect::HideWindow);
                    effects.push(ShellEffect::TriggerForegroundAutoPaste);
                    self.publish_snapshot(&mut state).await;
                }
            }

            PresenterAction::TogglePreviewTransform { rule_id } => {
                let Some(focused_id) = resolve_action_target_id(&state, None) else {
                    state.active_preview_transform = None;
                    return Ok(effects);
                };
                state.active_preview_transform = match rule_id {
                    None => None,
                    Some(target_rule) => {
                        let already_active = state
                            .active_preview_transform
                            .as_ref()
                            .is_some_and(|(id, rule)| id == &focused_id && *rule == target_rule);
                        if already_active {
                            None
                        } else {
                            Some((focused_id, target_rule))
                        }
                    }
                };
                self.publish_snapshot(&mut state).await;
            }

            PresenterAction::ApplyTransformAndPaste {
                item_id,
                rule_id,
                paste_immediately,
            } => {
                let target_id = resolve_action_target_id(&state, item_id)
                    .or_else(|| resolve_action_target_id_with_top_fallback(&state));
                if let Some(id) = target_id {
                    let full = self.resolve_full_item_by_id(&state, &id).await?;
                    let source_text = if full.type_ == "image" {
                        full.ocr_text.as_deref().unwrap_or_default()
                    } else {
                        full.content.as_deref().unwrap_or_default()
                    };
                    let ctx = TransformContext::new(
                        &state.language,
                        full.code_language.as_deref(),
                        (self.now_fn)(),
                    );
                    if let Some(transformed) = apply_transform(rule_id, source_text, &ctx) {
                        self.manager
                            .copy_plain_text(&transformed)
                            .await
                            .map_err(|e| e.to_string())?;
                        let label = rule_id.label(&state.language);
                        if paste_immediately {
                            state.is_panel_visible = false;
                            effects.push(ShellEffect::HideWindow);
                            effects.push(ShellEffect::TriggerForegroundAutoPaste);
                            effects.push(ShellEffect::ToastFeedback {
                                message: format!("已转换并粘贴：{label}"),
                            });
                        } else {
                            effects.push(ShellEffect::ToastFeedback {
                                message: format!("已复制转换结果：{label}"),
                            });
                        }
                        self.publish_snapshot(&mut state).await;
                    }
                }
            }

            PresenterAction::ToggleCollectionFavorite { item_id } => {
                if let Some(target_id) = resolve_action_target_id(&state, item_id) {
                    self.manager
                        .toggle_favorite(&target_id)
                        .await
                        .map_err(|e| e.to_string())?;
                    state.cached_full_focused = None;
                    self.reload_stream_into_state(&mut state, true).await?;
                    self.publish_snapshot(&mut state).await;
                }
            }

            PresenterAction::ToggleWorkbenchPin { item_id } => {
                if let Some(target_id) = resolve_action_target_id(&state, item_id) {
                    let mut full = self.resolve_full_item_by_id(&state, &target_id).await?;
                    full.is_pinned = !full.is_pinned;
                    full.content_updated = false;
                    if full.is_pinned {
                        full.pinned_at = Some((self.now_fn)());
                        if full.workbench_id.is_none() {
                            if let Ok(default_wb) =
                                self.manager.ensure_default_workbench_id().await
                            {
                                full.workbench_id = Some(default_wb);
                            }
                        }
                    } else {
                        full.pinned_at = None;
                    }
                    self.manager
                        .update_item(&full)
                        .await
                        .map_err(|e| e.to_string())?;
                    state.cached_full_focused = None;
                    self.reload_stream_into_state(&mut state, true).await?;
                    self.publish_snapshot(&mut state).await;
                }
            }

            PresenterAction::CopyItemOnly {
                item_id,
                plain_text_only,
            } => {
                let full = self.resolve_full_item_by_id(&state, &item_id).await?;
                if plain_text_only {
                    let plain = if full.type_ == "image" {
                        full.ocr_text.clone().unwrap_or_default()
                    } else {
                        full.content.clone().unwrap_or_default()
                    };
                    self.manager
                        .copy_plain_text(&plain)
                        .await
                        .map_err(|e| e.to_string())?;
                } else {
                    self.manager
                        .copy_to_clipboard_ext(&full, true)
                        .await
                        .map_err(|e| e.to_string())?;
                }
                effects.push(ShellEffect::ToastFeedback {
                    message: if plain_text_only {
                        "已复制纯文本".to_string()
                    } else {
                        "已复制到剪贴板".to_string()
                    },
                });
            }

            PresenterAction::DeleteItem { item_id } => {
                self.manager
                    .delete_item(&item_id)
                    .await
                    .map_err(|e| e.to_string())?;
                state.selected_ids.retain(|id| id != &item_id);
                state.cached_full_focused = None;
                self.reload_stream_into_state(&mut state, true).await?;
                effects.push(ShellEffect::ToastFeedback {
                    message: "已删除".to_string(),
                });
                self.publish_snapshot(&mut state).await;
            }

            PresenterAction::UpdateItemContent { item_id, content } => {
                let trimmed = content.trim();
                if !trimmed.is_empty() {
                    let mut full = self.resolve_full_item_by_id(&state, &item_id).await?;
                    full.content = Some(content);
                    full.content_updated = true;
                    self.manager
                        .update_item(&full)
                        .await
                        .map_err(|e| e.to_string())?;
                    state.cached_full_focused = None;
                    self.reload_stream_into_state(&mut state, true).await?;
                    effects.push(ShellEffect::ToastFeedback {
                        message: "已保存修改".to_string(),
                    });
                    self.publish_snapshot(&mut state).await;
                }
            }

            PresenterAction::SendItemEmail {
                item_id,
                recipients,
                custom_subject,
                body_note,
            } => {
                let cfg = self
                    .manager
                    .load_email_relay_config()
                    .await
                    .map_err(|e| e.to_string())?;
                if !cfg.enabled {
                    return Err("邮件中继尚未启用，请先在弹窗中配置 SMTP 并开启".to_string());
                }
                let full = self.resolve_full_item_by_id(&state, &item_id).await?;
                let sent_to = EmailService::send_item(
                    &cfg,
                    &full,
                    self.manager.image_dir(),
                    recipients,
                    custom_subject,
                    body_note,
                )
                .await?;
                effects.push(ShellEffect::ToastFeedback {
                    message: format!("已发送邮件至 {sent_to}"),
                });
            }

            PresenterAction::SaveEmailRelayConfig { mut config } => {
                let stored = self
                    .manager
                    .load_email_relay_config()
                    .await
                    .unwrap_or_default();
                config.resolve_password_with_stored(&stored.password);
                config.validate()?;
                self.manager
                    .save_email_relay_config(&config)
                    .await
                    .map_err(|e| e.to_string())?;
                effects.push(ShellEffect::ToastFeedback {
                    message: "SMTP 发件配置已保存".to_string(),
                });
            }

            PresenterAction::TestEmailRelayConnection {
                mut config,
                test_recipient,
            } => {
                let stored = self
                    .manager
                    .load_email_relay_config()
                    .await
                    .unwrap_or_default();
                config.resolve_password_with_stored(&stored.password);
                let msg = EmailService::test_connection(&config, test_recipient).await?;
                effects.push(ShellEffect::ToastFeedback { message: msg });
            }

            PresenterAction::ShareItem { item_id } => {
                let full = self.resolve_full_item_by_id(&state, &item_id).await?;
                let image_dir = self.manager.image_dir().to_path_buf();
                let (img_bytes, img_ext) = if full.type_ == "image" {
                    let (orig, thumb) =
                        extract_image_paths(full.image_paths.as_deref(), &image_dir);
                    if let Some(p) = orig.or(thumb) {
                        let ext = Path::new(&p)
                            .extension()
                            .and_then(|e| e.to_str())
                            .unwrap_or("png")
                            .to_string();
                        (std::fs::read(&p).ok(), Some(ext))
                    } else {
                        (None, None)
                    }
                } else {
                    (None, None)
                };
                let prepared = prepare_share_data(
                    &full.type_,
                    full.content.as_deref(),
                    img_bytes,
                    img_ext.as_deref(),
                )
                .map_err(|e| e.to_string())?;
                match prepared.method {
                    ShareMethod::LocalQr => {
                        if let Some(txt) = prepared.text.as_deref() {
                            let _ = self.manager.copy_plain_text(txt).await;
                        }
                        effects.push(ShellEffect::ToastFeedback {
                            message: "已生成本地分享内容并复制文本".to_string(),
                        });
                    }
                    ShareMethod::NeedUpload | ShareMethod::CloudUpload => {
                        if let Some(url) = prepared.url.as_deref().or(prepared.text.as_deref()) {
                            let _ = self.manager.copy_plain_text(url).await;
                        }
                        effects.push(ShellEffect::ToastFeedback {
                            message: "内容较长或为文件，已就绪分享数据（可用「发到邮箱」直接寄出）"
                                .to_string(),
                        });
                    }
                }
            }

            PresenterAction::DeleteFocusedOrSelected => {
                if !state.selected_ids.is_empty() {
                    let ids = std::mem::take(&mut state.selected_ids);
                    for id in &ids {
                        self.manager
                            .delete_item(id)
                            .await
                            .map_err(|e| e.to_string())?;
                    }
                    state.cached_full_focused = None;
                    self.reload_stream_into_state(&mut state, true).await?;
                    self.publish_snapshot(&mut state).await;
                } else if let Some(target_id) = resolve_action_target_id(&state, None) {
                    let prev_idx = state.focused_index.unwrap_or(0);
                    self.manager
                        .delete_item(&target_id)
                        .await
                        .map_err(|e| e.to_string())?;
                    state.cached_full_focused = None;
                    self.reload_stream_into_state(&mut state, false).await?;
                    if state.raw_items.is_empty() {
                        state.focused_index = None;
                    } else {
                        state.focused_index = Some(prev_idx.min(state.raw_items.len() - 1));
                    }
                    self.publish_snapshot(&mut state).await;
                }
            }

            PresenterAction::CreateQuickNote {
                content,
                card_bg,
                auto_favorite,
            } => {
                let trimmed = content.trim();
                if !trimmed.is_empty() {
                    let now = (self.now_fn)();
                    let meta = WindowMetadata {
                        source_app: "Quick Input".to_string(),
                        window_title: String::new(),
                        source_url: None,
                        is_self: false,
                    };
                    let mut item = ClipboardItem::new_text(trimmed.to_string(), meta);
                    item.created_at = now;
                    item.updated_at = now;
                    item.is_favorite = auto_favorite;
                    if let Some(bg_id) = card_bg.as_deref().and_then(normalize_card_bg_id) {
                        item.metadata = Some(with_card_background_in_metadata(
                            item.metadata.as_deref(),
                            bg_id,
                        ));
                    }
                    self.manager
                        .insert_item(&item)
                        .await
                        .map_err(|e| e.to_string())?;
                    if auto_favorite {
                        let _ = self.manager.set_favorite(&item.id, true).await;
                    }
                    state.cached_full_focused = None;
                    self.reload_stream_into_state(&mut state, false).await?;
                    state.focused_index = (!state.raw_items.is_empty()).then_some(0);
                    effects.push(ShellEffect::ToastFeedback {
                        message: if auto_favorite {
                            "已保存到收藏夹".to_string()
                        } else {
                            "已保存快捷记录".to_string()
                        },
                    });
                    self.publish_snapshot(&mut state).await;
                }
            }

            PresenterAction::SetItemCardBackground {
                item_id,
                background_id,
            } => {
                let full = self.resolve_full_item_by_id(&state, &item_id).await?;
                let next_metadata =
                    with_card_background_in_metadata(full.metadata.as_deref(), &background_id);
                self.manager
                    .update_item_metadata_only(&item_id, &next_metadata)
                    .await
                    .map_err(|e| e.to_string())?;
                state.cached_full_focused = None;
                self.reload_stream_into_state(&mut state, true).await?;
                self.publish_snapshot(&mut state).await;
            }

            PresenterAction::RevealItemInFolder { item_id } => {
                let full = self.resolve_full_item_by_id(&state, &item_id).await?;
                let image_dir = self.manager.image_dir().to_path_buf();
                let target_path = match full.type_.as_str() {
                    "image" => {
                        let (orig, thumb) =
                            extract_image_paths(full.image_paths.as_deref(), &image_dir);
                        orig.or(thumb)
                            .ok_or_else(|| "找不到图片文件路径".to_string())?
                    }
                    "file" => full
                        .content
                        .as_deref()
                        .and_then(|raw| raw.lines().map(str::trim).find(|l| !l.is_empty()))
                        .map(ToString::to_string)
                        .ok_or_else(|| "文件路径为空".to_string())?,
                    _ => return Err("仅支持在文件夹中显示图片或文件".to_string()),
                };
                let is_image = full.type_ == "image";
                let reveal_result = tokio::task::spawn_blocking(move || {
                    let canonical =
                        qollect_core::core::safe_open::canonicalize_non_unc_path(&target_path)?;
                    if is_image
                        && !qollect_core::core::safe_open::is_path_within_dir(
                            &canonical, &image_dir,
                        )
                    {
                        return Err("图片路径超出受管目录范围".to_string());
                    }
                    qollect_core::core::safe_open::reveal_path_in_explorer(&canonical)
                })
                .await
                .map_err(|e| format!("打开目录任务失败: {e}"))?;
                if let Err(err) = reveal_result {
                    effects.push(ShellEffect::ToastFeedback { message: err });
                }
            }

            PresenterAction::OpenItemTarget { item_id } => {
                let full = self.resolve_full_item_by_id(&state, &item_id).await?;
                let open_res = match full.type_.as_str() {
                    "link" => {
                        let url = full.content.unwrap_or_default();
                        tokio::task::spawn_blocking(move || {
                            qollect_core::core::safe_open::open_http_url(&url)
                        })
                        .await
                        .map_err(|e| e.to_string())?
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
                        .map_err(|e| e.to_string())?
                    }
                    _ => Ok(()),
                };
                if let Err(err) = open_res {
                    effects.push(ShellEffect::ToastFeedback { message: err });
                }
            }

            PresenterAction::UpdateItemNote { item_id, note } => {
                let mut full = self.resolve_full_item_by_id(&state, &item_id).await?;
                let normalized_note = note
                    .map(|n| n.trim().to_string())
                    .filter(|n| !n.is_empty());
                full.user_note = normalized_note;
                full.content_updated = false;
                self.manager
                    .update_item(&full)
                    .await
                    .map_err(|e| e.to_string())?;
                state.cached_full_focused = None;
                self.reload_stream_into_state(&mut state, true).await?;
                self.publish_snapshot(&mut state).await;
            }

            PresenterAction::SetItemTags { item_id, tags } => {
                let mut full = self.resolve_full_item_by_id(&state, &item_id).await?;
                let mut normalized_tags: Vec<String> = Vec::new();
                for raw_tag in tags {
                    let clean = raw_tag.trim();
                    if !clean.is_empty() && !normalized_tags.iter().any(|t| t == clean) {
                        normalized_tags.push(clean.to_string());
                    }
                }
                full.tags = if normalized_tags.is_empty() {
                    None
                } else {
                    Some(
                        serde_json::to_string(&normalized_tags)
                            .map_err(|e| format!("Failed to serialize tags: {e}"))?,
                    )
                };
                full.content_updated = false;
                self.manager
                    .update_item(&full)
                    .await
                    .map_err(|e| e.to_string())?;
                state.cached_full_focused = None;
                self.reload_stream_into_state(&mut state, true).await?;
                self.publish_snapshot(&mut state).await;
            }

            PresenterAction::RequestQuickNote => {
                if let Some(target_id) = resolve_action_target_id_with_top_fallback(&state) {
                    effects.push(ShellEffect::OpenQuickNoteOverlay { item_id: target_id });
                }
            }

            PresenterAction::RequestQuickTag => {
                if !state.selected_ids.is_empty() {
                    effects.push(ShellEffect::OpenQuickTagOverlay {
                        item_ids: state.selected_ids.clone(),
                    });
                } else if let Some(target_id) = resolve_action_target_id_with_top_fallback(&state)
                {
                    effects.push(ShellEffect::OpenQuickTagOverlay {
                        item_ids: vec![target_id],
                    });
                }
            }
        }

        Ok(effects)
    }

    async fn switch_surface_mode(
        &self,
        state: &mut PresenterState,
        target: SurfaceMode,
    ) -> Result<(), String> {
        state.surface_mode = target;
        state.selected_ids.clear();
        state.focused_index = None;
        state.cached_full_focused = None;
        self.reload_stream_into_state(state, false).await
    }

    async fn reload_stream_into_state(
        &self,
        state: &mut PresenterState,
        preserve_focus_id: bool,
    ) -> Result<(), String> {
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

        let mut fetched = match surface {
            SurfaceMode::History => {
                if filter.has_committed_user_filters() {
                    let core_filters = filter.to_core_search_filters(SurfaceMode::History);
                    self.manager
                        .search_items_with_filters_ui(
                            filter.committed_query.trim(),
                            core_filters,
                            limit + 1,
                        )
                        .await
                        .map_err(|e| e.to_string())?
                } else {
                    self.manager
                        .get_recent_light((limit + 1) as i32)
                        .await
                        .map_err(|e| e.to_string())?
                }
            }
            SurfaceMode::Collection => {
                if filter.has_committed_user_filters() {
                    let core_filters = filter.to_core_search_filters(SurfaceMode::Collection);
                    self.manager
                        .search_items_with_filters_ui(
                            filter.committed_query.trim(),
                            core_filters,
                            limit + 1,
                        )
                        .await
                        .map_err(|e| e.to_string())?
                } else {
                    self.manager
                        .get_collection_favorite_items()
                        .await
                        .map_err(|e| e.to_string())?
                }
            }
        };

        let has_more = fetched.len() > limit;
        if fetched.len() > limit {
            fetched.truncate(limit);
        }

        let available_tags = self
            .manager
            .get_user_tags(
                None,
                80,
                surface == SurfaceMode::Collection,
                filter.workbench_pinned_only,
            )
            .await
            .unwrap_or_default();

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
        state.has_more = has_more;
        Ok(())
    }

    async fn resolve_full_item_by_id(
        &self,
        state: &PresenterState,
        item_id: &str,
    ) -> Result<ClipboardItem, String> {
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
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Clipboard item not found: {item_id}"))
    }

    async fn write_item_to_clipboard(
        &self,
        item: &ClipboardItem,
        plain_text_only: bool,
        skip_touch: bool,
    ) -> Result<(), String> {
        if plain_text_only && item.type_ != "image" && item.type_ != "file" {
            let text = item
                .content
                .as_deref()
                .or(item.ocr_text.as_deref())
                .unwrap_or_default();
            self.manager
                .copy_plain_text(text)
                .await
                .map_err(|e| e.to_string())
        } else {
            self.manager
                .copy_to_clipboard_ext(item, skip_touch)
                .await
                .map_err(|e| e.to_string())
        }
    }

    async fn hydrate_preview(
        &self,
        state: &mut PresenterState,
    ) -> Option<PreviewViewModel> {
        if state.density == WindowDensity::Mini {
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
        ))
    }

    async fn publish_snapshot(&self, state: &mut PresenterState) {
        let now_secs = (self.now_fn)();
        let preview = self.hydrate_preview(state).await;
        let image_dir = self.manager.image_dir();

        let timeline_offsets = if state.surface_mode == SurfaceMode::History {
            compute_timeline_offsets(&state.raw_items, now_secs)
        } else {
            TimelineGroupOffsets::default()
        };

        let total_selected = state.selected_ids.len();
        let cards: Vec<CardViewModel> = state
            .raw_items
            .iter()
            .enumerate()
            .map(|(idx, item)| {
                let selection_pos = state.selected_ids.iter().position(|id| id == &item.id);
                let queue_badge = match (state.queue_mode, selection_pos) {
                    (PasteQueueMode::Fifo, Some(pos)) => Some(pos + 1),
                    (PasteQueueMode::Lifo, Some(pos)) => Some(total_selected - pos),
                    _ => None,
                };

                project_card_model(
                    item,
                    idx,
                    state.focused_index == Some(idx),
                    selection_pos.is_some(),
                    queue_badge,
                    now_secs,
                    &state.language,
                    image_dir,
                )
            })
            .collect();

        state.revision = state.revision.wrapping_add(1);
        let snapshot = Arc::new(ViewSnapshot {
            revision: state.revision,
            language: state.language.clone(),
            surface_mode: state.surface_mode,
            density: state.density,
            is_panel_visible: state.is_panel_visible,
            active_filter: state.active_filter().clone(),
            available_tags: state.available_tags.clone(),
            cards,
            focused_index: state.focused_index,
            selected_ids: state.selected_ids.clone(),
            queue_mode: state.queue_mode,
            preview,
            timeline_offsets,
            has_more: state.has_more,
            last_error: state.last_error.clone(),
        });

        let _ = self.snapshot_tx.send_replace(snapshot);
    }
}

fn resolve_action_target_id(state: &PresenterState, explicit_id: Option<String>) -> Option<String> {
    if let Some(id) = explicit_id {
        if !id.trim().is_empty() {
            return Some(id);
        }
    }
    state
        .focused_index
        .and_then(|idx| state.raw_items.get(idx))
        .map(|item| item.id.clone())
}

fn resolve_action_target_id_with_top_fallback(state: &PresenterState) -> Option<String> {
    resolve_action_target_id(state, None)
        .or_else(|| state.raw_items.first().map(|item| item.id.clone()))
}

fn effective_item_timestamp(item: &ClipboardItem) -> i64 {
    if item.updated_at > 0 {
        item.updated_at
    } else {
        item.created_at
    }
}

fn compute_timeline_offsets(items: &[ClipboardItem], now_secs: i64) -> TimelineGroupOffsets {
    let mut offsets = TimelineGroupOffsets::default();
    for (idx, item) in items.iter().enumerate() {
        match classify_timeline_bucket(effective_item_timestamp(item), now_secs) {
            TimelineBucket::Today => {
                if offsets.today.is_none() {
                    offsets.today = Some(idx);
                }
            }
            TimelineBucket::Yesterday => {
                if offsets.yesterday.is_none() {
                    offsets.yesterday = Some(idx);
                }
            }
            TimelineBucket::Last7Days => {
                if offsets.last_7_days.is_none() {
                    offsets.last_7_days = Some(idx);
                }
            }
            TimelineBucket::Older => {
                if offsets.older.is_none() {
                    offsets.older = Some(idx);
                }
            }
        }
    }
    offsets
}

fn normalize_card_bg_id(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "sand" | "amber" => Some("sand"),
        "mint" => Some("mint"),
        "sky" => Some("sky"),
        "rose" => Some("rose"),
        "violet" => Some("violet"),
        _ => None,
    }
}

fn with_card_background_in_metadata(metadata_json: Option<&str>, bg_id: &str) -> String {
    let mut map = metadata_json
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();

    if let Some(normalized) = normalize_card_bg_id(bg_id) {
        map.insert(
            "card_bg".to_string(),
            serde_json::Value::String(normalized.to_string()),
        );
    } else {
        map.remove("card_bg");
    }

    serde_json::Value::Object(map).to_string()
}

fn extract_metadata_fields(
    metadata_json: Option<&str>,
) -> (
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
) {
    let Some(raw) = metadata_json else {
        return (String::new(), String::new(), None, None, None);
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) else {
        return (String::new(), String::new(), None, None, None);
    };
    let source_app = val
        .get("source_app")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let window_title = val
        .get("window_title")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let source_url = val
        .get("source_url")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(ToString::to_string);
    let ai_title = val
        .pointer("/naming/title")
        .or_else(|| val.get("ai_title"))
        .or_else(|| val.pointer("/link_preview/title"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let card_background = val
        .get("card_bg")
        .and_then(|v| v.as_str())
        .and_then(normalize_card_bg_id)
        .map(ToString::to_string);

    (
        source_app,
        window_title,
        source_url,
        ai_title,
        card_background,
    )
}

fn resolve_managed_image_path(raw_path: &str, image_dir: &Path) -> Option<String> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let candidate = Path::new(trimmed);
    if candidate.is_absolute() {
        Some(trimmed.to_string())
    } else {
        Some(image_dir.join(candidate).to_string_lossy().to_string())
    }
}

fn extract_image_paths(
    image_paths_raw: Option<&str>,
    image_dir: &Path,
) -> (Option<String>, Option<String>) {
    let Some(raw_str) = image_paths_raw else {
        return (None, None);
    };
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(raw_str) {
        let original = val
            .get("original")
            .or_else(|| val.get("raw"))
            .and_then(|v| v.as_str())
            .and_then(|p| resolve_managed_image_path(p, image_dir));
        let thumbnail = val
            .get("thumbnail")
            .or_else(|| val.get("thumb"))
            .and_then(|v| v.as_str())
            .and_then(|p| resolve_managed_image_path(p, image_dir))
            .or_else(|| original.clone());
        (original, thumbnail)
    } else {
        let resolved = resolve_managed_image_path(raw_str, image_dir);
        (resolved.clone(), resolved)
    }
}

#[allow(clippy::too_many_arguments)]
fn project_card_model(
    item: &ClipboardItem,
    _idx: usize,
    is_focused: bool,
    is_selected: bool,
    queue_badge: Option<usize>,
    now_secs: i64,
    language: &str,
    image_dir: &Path,
) -> CardViewModel {
    let raw_text = item.content.as_deref().unwrap_or_default();
    let is_image = item.type_ == "image";

    let char_count = raw_text.chars().count();
    let line_count = if raw_text.is_empty() {
        0
    } else {
        raw_text.lines().count().max(1)
    };

    let ts = effective_item_timestamp(item);
    let (source_app, window_title, _source_url, ai_title, card_background) =
        extract_metadata_fields(item.metadata.as_deref());
    let (raw_image_path, thumbnail_path) =
        extract_image_paths(item.image_paths.as_deref(), image_dir);

    let color_swatch = if item.type_ == "text" {
        parse_color_swatch(raw_text)
    } else {
        None
    };

    // Match legacy `CompactCard.jsx` (`fallbackToOcrText: false`):
    // History image rows render a clean full-width image banner without OCR text clutter.
    let snippet = if is_image {
        String::new()
    } else {
        build_card_snippet(raw_text, CARD_SNIPPET_MAX_CHARS)
    };
    let image_ocr_preview = if is_image {
        item.ocr_text
            .as_deref()
            .map(|s| build_card_snippet(s, 140))
            .filter(|s| !s.is_empty())
    } else {
        None
    };

    let quick_entities = if item.type_ == "text" {
        extract_quick_entities(raw_text)
    } else {
        Vec::new()
    };

    let link_summary = if item.type_ == "link" {
        parse_link_summary(raw_text)
    } else {
        None
    };

    let file_summary = if item.type_ == "file" {
        parse_file_summary(raw_text)
    } else {
        None
    };

    CardViewModel {
        id: item.id.clone(),
        item_type: item.type_.clone(),
        snippet,
        ai_title,
        char_count,
        line_count,
        time_label: format_card_time(ts, now_secs, language),
        created_at: item.created_at,
        updated_at: item.updated_at,
        timeline_bucket: classify_timeline_bucket(ts, now_secs),
        timeline_tone: classify_timeline_tone(ts, now_secs),
        source_app,
        window_title,
        tags: item.get_tags(),
        user_note: item.user_note.clone(),
        code_language: item.code_language.clone(),
        is_collection_favorite: item.is_favorite,
        is_workbench_pinned: item.is_pinned,
        is_focused,
        is_selected,
        queue_badge,
        raw_image_path,
        thumbnail_path,
        image_ocr_preview,
        card_background,
        color_swatch,
        quick_entities,
        link_summary,
        file_summary,
    }
}

fn project_preview_model(
    item: &ClipboardItem,
    image_dir: &Path,
    language: &str,
    now_secs: i64,
    requested_transform: Option<TransformRuleId>,
) -> PreviewViewModel {
    let raw_body = item.content.as_deref().unwrap_or_default();
    let (body_text, is_render_truncated) = truncate_for_preview_render(raw_body);
    let (source_app, window_title, source_url, _ai_title, _card_bg) =
        extract_metadata_fields(item.metadata.as_deref());
    let (raw_image_path, thumbnail_path) =
        extract_image_paths(item.image_paths.as_deref(), image_dir);

    let color_swatch = if item.type_ == "text" {
        parse_color_swatch(raw_body)
    } else {
        None
    };
    let entity_source = if item.type_ == "image" {
        item.ocr_text.as_deref().unwrap_or_default()
    } else {
        raw_body
    };
    let quick_entities = extract_quick_entities(entity_source);

    let transform_ctx = TransformContext::new(language, item.code_language.as_deref(), now_secs);
    let available_transforms = if item.type_ == "file" {
        Vec::new()
    } else {
        resolve_matching_transforms(entity_source, &transform_ctx)
    };
    let active_transform_id = requested_transform
        .filter(|req| available_transforms.iter().any(|opt| opt.id == *req));
    let transformed_preview_text = active_transform_id.and_then(|rule_id| {
        let full_out = apply_transform(rule_id, entity_source, &transform_ctx)?;
        let (preview_out, _) = truncate_for_preview_render(&full_out);
        Some(preview_out)
    });

    PreviewViewModel {
        id: item.id.clone(),
        item_type: item.type_.clone(),
        body_text,
        is_render_truncated,
        ocr_text: item.ocr_text.clone(),
        code_language: item.code_language.clone(),
        user_note: item.user_note.clone(),
        tags: item.get_tags(),
        time_label: format_exact_local_time(effective_item_timestamp(item)),
        source_app,
        window_title,
        source_url,
        raw_image_path,
        thumbnail_path,
        color_swatch,
        quick_entities,
        available_transforms,
        active_transform_id,
        transformed_preview_text,
        is_collection_favorite: item.is_favorite,
        is_workbench_pinned: item.is_pinned,
    }
}
