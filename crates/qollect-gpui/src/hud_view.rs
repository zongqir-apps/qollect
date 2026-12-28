use std::collections::HashSet;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::base::{StyledExt as _, VirtualListScrollHandle, input::TextareaState, v_virtual_list};
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, h_flex,
    input::{Input, InputEvent, InputState},
    v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::TestSupportExt as _;
use gpui_kit::{
    App, ClickEvent, Context, ElementId, Entity, FocusHandle, Hsla, MouseButton, MouseDownEvent,
    ObjectFit, RetainAllImageCache, Role, ScrollDelta, ScrollEvent, ScrollStrategy, SharedString,
    Subscription, Window, WindowControlArea, div, img, px, size,
};
use qollect_presenter::{
    CardViewModel, ContentTypeFilter, PasteQueueMode, PreparedShareModal, PresenterAction,
    PreviewViewModel, QollectPresenter, QuickEntity, QuickEntityKind, ShellEffect, SurfaceMode,
    TimelineBucket, ViewSnapshot, WindowDensity, extract_trailing_tag_prefix_with_known_tags,
    load_ui_layout_prefs, update_ui_layout_prefs,
};

use crate::context_menu::{
    CardContextMenuState, ContextMenuCommand, render_card_context_menu,
};
use crate::host::HudShellHost;
use crate::modals::{
    AiModalEvent, AiModalState, EmailModalEvent, EmailModalState, LightboxEvent,
    LightboxState, MultiSelectBarEvent, ShareModalEvent, ShareModalPhase, ShareModalState,
    TagFilterEvent, TagPickerEvent, TagPickerState, parse_display_tag, render_ai_modal,
    render_email_modal, render_lightbox_modal, render_multi_select_bar,
    render_share_modal, render_tag_filter_panel, render_tag_picker_modal,
};
use crate::preview::overlays::{quick_transforms_for_card, render_rich_card_body, render_swatch_chip};
use crate::settings::SettingsRuntimeHandles;
use crate::keymap::{
    HUD_KEY_CONTEXT, HUD_SEARCH_SCOPE_CONTEXT, HudConfirmMergePaste, HudConfirmPaste,
    HudConfirmPlainPaste, HudCopyOnly, HudCycleQueueMode, HudDeleteCard, HudFocusSearch,
    HudJumpLast7Days, HudJumpOlder, HudJumpToday, HudJumpYesterday, HudMoveDown, HudMoveUp,
    HudOpenSettings, HudQuickNote, HudQuickTag, HudSaveQuickNote, HudSelectAllCards,
    HudSmartEscape, HudToggleDensity, HudToggleFavorite, HudToggleShortcutHelp, HudToggleSurface,
};
use crate::theme::{
    DEFAULT_GLASS_OPACITY, MAX_GLASS_OPACITY, MIN_GLASS_OPACITY, MacHudPalette, QuickNoteThemeId,
    lucide_icon, rgba_alpha, text_tooltip,
};

const HISTORY_ROW_COMPACT_PX: f32 = 60.0;
const HISTORY_ROW_IMAGE_PX: f32 = 122.0;
const HISTORY_ROW_EXTRA_PX: f32 = 84.0;
const COLOR_PICKER_STRIP_PX: f32 = 30.0;
const COLLECTION_CARD_HEIGHT_PX: f32 = 96.0;
const MAX_HUD_CACHED_IMAGES: usize = 12;
const COMPACT_WIDTH_THRESHOLD_PX: f32 = 380.0;

pub(crate) struct QuickNoteOverlayEditor {
    pub(crate) item_id: String,
    pub(crate) input: Entity<InputState>,
    _subscription: Subscription,
}

pub(crate) struct QuickNoteModal {
    pub(crate) editing_item_id: Option<String>,
    pub(crate) textarea: Entity<TextareaState>,
    pub(crate) theme: QuickNoteThemeId,
    pub(crate) color_panel_open: bool,
}

/// Thin disposable GPUI HUD view — zero SQL, zero filtering logic, zero unsafe code.
/// 1:1 minimalist recreation of Qollect's bright borderless stream + indented preview drawer.
pub struct QollectHudView {
    pub(crate) presenter: Arc<QollectPresenter>,
    shell_host: Arc<dyn HudShellHost>,
    settings_handles: Option<SettingsRuntimeHandles>,
    pub(crate) snapshot: Arc<ViewSnapshot>,
    focus_handle: FocusHandle,
    search_input: Entity<InputState>,
    _search_subscription: Subscription,
    tag_filter_search: Entity<InputState>,
    _tag_filter_search_sub: Subscription,
    _blur_subscription: Option<Subscription>,
    last_shown_at: Instant,
    pub(crate) preview_textarea: Entity<TextareaState>,
    synced_preview_text: String,
    last_preview_source_text: String,
    pub(crate) glass_opacity: f32,
    scroll_handle: VirtualListScrollHandle,
    pub(crate) image_cache: Entity<RetainAllImageCache>,
    overlay_editor: Option<QuickNoteOverlayEditor>,
    tag_picker: Option<TagPickerState>,
    pub(crate) quick_note_modal: Option<QuickNoteModal>,
    context_menu: Option<CardContextMenuState>,
    email_modal: Option<EmailModalState>,
    pub(crate) share_modal: Option<ShareModalState>,
    pub(crate) ai_modal: Option<AiModalState>,
    pub(crate) lightbox: Option<LightboxState>,
    share_seq: u64,
    ai_seq: u64,
    pub(crate) pending_delete_id: Option<String>,
    pending_delete_seq: u64,
    pub(crate) in_flight_ocr_ids: HashSet<String>,
    pub(crate) in_flight_ai_tag_ids: HashSet<String>,
    pub(crate) last_quick_note_theme: QuickNoteThemeId,
    pub(crate) color_picker_item_id: Option<String>,
    pub(crate) preview_drawer_open: bool,
    type_filter_open: bool,
    tag_filter_open: bool,
    pub(crate) more_actions_open: bool,
    pub(crate) shortcut_help_open: bool,
    search_focused: bool,
    scrolled_past_top: bool,
    last_scroll_to_top_seq: u64,
    pub(crate) expanded_preview_id: Option<String>,
    auto_load_pending_for_len: Option<usize>,
    toast_message: Option<SharedString>,
    toast_seq: u64,
    suppress_search_change: bool,
}

impl QollectHudView {
    pub fn new(
        presenter: Arc<QollectPresenter>,
        shell_host: Arc<dyn HudShellHost>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_snapshot = presenter.snapshot();
        let placeholder =
            search_placeholder(initial_snapshot.surface_mode, &initial_snapshot.language);
        let initial_query = initial_snapshot.active_filter.input_query.clone();

        let search_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder)
                .default_value(initial_query)
        });

        let ui_prefs = load_ui_layout_prefs(presenter.manager().data_dir());
        let saved_glass = ui_prefs
            .glass_opacity
            .unwrap_or(DEFAULT_GLASS_OPACITY)
            .clamp(MIN_GLASS_OPACITY, MAX_GLASS_OPACITY);
        let saved_qn_theme = match ui_prefs.quick_note_bg.as_deref() {
            Some("default") => QuickNoteThemeId::Default,
            Some("amber") | Some("sand") => QuickNoteThemeId::Amber,
            Some("mint") => QuickNoteThemeId::Mint,
            Some("rose") => QuickNoteThemeId::Rose,
            _ => QuickNoteThemeId::Sky,
        };

        let search_subscription = cx.subscribe_in(
            &search_input,
            window,
            |this, state, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    if this.suppress_search_change { return; }
                    let current = state.read(cx).value().to_string();
                    if current != this.snapshot.active_filter.input_query {
                        this.dispatch_intent(PresenterAction::UpdateSearchInput(current), window, cx);
                    }
                }
                InputEvent::PressEnter { secondary, shift } => {
                    if this.has_active_modal() {
                        return;
                    }
                    let current = state.read(cx).value().to_string();
                    // 1) If typing trailing `#prefix`, Enter completes the top matching tag instead of pasting.
                    if let Some(prefix) = extract_trailing_tag_prefix_with_known_tags(
                        &current,
                        &this.snapshot.available_tags,
                    )
                    .map(str::to_lowercase)
                    {
                        if let Some(first_tag) = this.snapshot.tag_facets.iter()
                            .find(|f| prefix.is_empty() || f.tag.to_lowercase().contains(&prefix))
                            .map(|f| f.tag.clone())
                        {
                            this.dispatch_intent(PresenterAction::ApplyInlineTagSuggestion { tag: first_tag }, window, cx);
                            return;
                        }
                    }
                    // 2) If inside 120ms debounce window (live input != committed query), commit search first instead of pasting stale card!
                    if current.trim() != this.snapshot.active_filter.committed_query.trim() {
                        this.dispatch_intent(PresenterAction::SearchImmediate(current), window, cx);
                        return;
                    }
                    this.dispatch_intent(PresenterAction::ConfirmPaste { plain_text_only: *secondary || *shift }, window, cx);
                }
                InputEvent::Focus => { this.search_focused = true; cx.notify(); }
                InputEvent::Blur => { this.search_focused = false; cx.notify(); }
            },
        );

        let tag_filter_search = cx.new(|cx| InputState::new(window, cx).placeholder("筛标签..."));
        let tag_filter_search_sub = cx.subscribe_in(
            &tag_filter_search,
            window,
            |_, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            },
        );

        let initial_preview_text = initial_snapshot
            .preview
            .as_ref()
            .map(resolve_preview_display_text)
            .unwrap_or_default();
        let preview_textarea = cx.new(|cx| {
            TextareaState::new(window, cx)
                .soft_wrap(true)
                .default_value(initial_preview_text.clone())
        });

        let preview_drawer_open = initial_snapshot.density == WindowDensity::Normal;
        let focus_handle = cx.focus_handle();
        let image_cache = RetainAllImageCache::new(cx);
        focus_handle.focus(window, cx);

        let mut entity_watch_rx = presenter.subscribe();
        let _ = entity_watch_rx.borrow_and_update();
        // Event-driven watch (0Hz idle polling): wakes immediately on presenter snapshot changes.
        cx.spawn_in(window, async move |this, cx| {
            while entity_watch_rx.changed().await.is_ok() {
                let next_snap = entity_watch_rx.borrow_and_update().clone();
                if this
                    .update_in(cx, |view, window, cx| {
                        view.apply_snapshot(next_snap, window, cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        Self {
            presenter,
            shell_host,
            settings_handles: None,
            snapshot: initial_snapshot,
            focus_handle,
            search_input,
            _search_subscription: search_subscription,
            tag_filter_search,
            _tag_filter_search_sub: tag_filter_search_sub,
            _blur_subscription: None,
            last_shown_at: Instant::now(),
            preview_textarea,
            synced_preview_text: initial_preview_text.clone(),
            last_preview_source_text: initial_preview_text,
            glass_opacity: saved_glass,
            scroll_handle: VirtualListScrollHandle::new(),
            image_cache,
            overlay_editor: None,
            tag_picker: None,
            quick_note_modal: None,
            context_menu: None,
            email_modal: None,
            share_modal: None,
            ai_modal: None,
            lightbox: None,
            share_seq: 0,
            ai_seq: 0,
            pending_delete_id: None,
            pending_delete_seq: 0,
            in_flight_ocr_ids: HashSet::new(),
            in_flight_ai_tag_ids: HashSet::new(),
            last_quick_note_theme: saved_qn_theme,
            color_picker_item_id: None,
            preview_drawer_open,
            type_filter_open: false,
            tag_filter_open: false,
            more_actions_open: false,
            shortcut_help_open: false,
            search_focused: false,
            scrolled_past_top: false,
            last_scroll_to_top_seq: 0,
            expanded_preview_id: None,
            auto_load_pending_for_len: None,
            toast_message: None,
            toast_seq: 0,
            suppress_search_change: false,
        }
    }

    pub fn presenter(&self) -> &Arc<QollectPresenter> {
        &self.presenter
    }

    pub fn snapshot(&self) -> Arc<ViewSnapshot> {
        Arc::clone(&self.snapshot)
    }

    pub fn mark_shown_now(&mut self) {
        self.last_shown_at = Instant::now();
    }

    /// Install non-pinned blur-auto-hide observer on real desktop windows.
    /// Exempts pinned HUD, active Settings window, blocking modals, active paste queue, and 260ms grace period.
    pub fn enable_blur_auto_hide(
        &mut self,
        settings_handles: Option<SettingsRuntimeHandles>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sub = cx.observe_window_activation(window, move |this, window, cx| {
            if window.is_window_active() {
                return;
            }
            let queue_active = this.snapshot.queue_mode != PasteQueueMode::Off
                && !this.snapshot.selected_ids.is_empty();
            if !this.shell_host.is_window_visible()
                || this.shell_host.is_always_on_top()
                || this.last_shown_at.elapsed() < Duration::from_millis(260)
                || this.has_blocking_modal()
                || queue_active
                || settings_handles.as_ref().is_some_and(|h| h.is_open())
            {
                return;
            }
            this.shell_host.mark_blur_hidden();
            this.shell_host.on_hide_window();
            this.dispatch_intent(PresenterAction::SetPanelVisible(false), window, cx);
        });
        self._blur_subscription = Some(sub);
    }

    fn has_blocking_modal(&self) -> bool {
        self.shortcut_help_open
            || self.lightbox.is_some()
            || self.ai_modal.is_some()
            || self.share_modal.is_some()
            || self.email_modal.is_some()
            || self.quick_note_modal.is_some()
            || self.tag_picker.is_some()
            || self.overlay_editor.is_some()
    }

    fn has_active_modal(&self) -> bool {
        self.context_menu.is_some() || self.has_blocking_modal()
    }

    pub fn set_settings_handles(&mut self, handles: SettingsRuntimeHandles) {
        self.settings_handles = Some(handles);
    }

    /// Schedule one silent update check 30s after startup (desktop app only, skipped in tests).
    pub fn schedule_startup_update_check(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(handles) = self.settings_handles.clone() else {
            return;
        };
        let current_ver = env!("QOLLECT_APP_VERSION").to_string();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(30)).await;
            let res = cx
                .background_executor()
                .spawn(async move {
                    qollect_core::async_rt::block_on(async move {
                        qollect_core::updater::check_for_update(&current_ver).await
                    })
                })
                .await;
            if let Ok(qollect_core::updater::UpdateCheckOutcome::Available(manifest)) = res {
                handles.set_available_update(Some(manifest));
                let _ = this.update(cx, |_, cx| cx.notify());
            }
        })
        .detach();
    }

    pub fn cached_image_count(&self, cx: &App) -> usize {
        self.image_cache.read(cx).len()
    }

    pub fn focus_search_box(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.preview_drawer_open {
            self.preview_drawer_open = false;
            self.more_actions_open = false;
            cx.notify();
        }
        self.search_input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// Return focus to the HUD root (`HUD_KEY_CONTEXT`) so OS IME stays detached unless searching.
    pub fn focus_root(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
    }

    pub fn dispatch_intent(
        &mut self,
        action: PresenterAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let presenter = Arc::clone(&self.presenter);
        cx.spawn_in(window, async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    qollect_core::async_rt::block_on(async move {
                        let effects = presenter.dispatch(action).await?;
                        let snap = presenter.snapshot();
                        Ok::<_, String>((snap, effects))
                    })
                })
                .await;

            let _ = this.update_in(cx, |view, window, cx| match outcome {
                Ok((snap, effects)) => {
                    view.apply_snapshot(snap, window, cx);
                    view.execute_shell_effects(effects, window, cx);
                }
                Err(err) => {
                    view.auto_load_pending_for_len = None;
                    view.show_toast(err, window, cx);
                }
            });
        })
        .detach();
    }

    fn apply_snapshot(
        &mut self,
        next_snapshot: Arc<ViewSnapshot>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if next_snapshot.revision < self.snapshot.revision {
            return;
        }
        let was_visible = self.snapshot.is_panel_visible;
        let surface_changed = next_snapshot.surface_mode != self.snapshot.surface_mode;
        let density_changed = next_snapshot.density != self.snapshot.density;
        let expected_input = next_snapshot.active_filter.input_query.clone();
        if Some(next_snapshot.cards.len()) != self.auto_load_pending_for_len {
            self.auto_load_pending_for_len = None;
        }
        self.snapshot = next_snapshot;

        if density_changed {
            let data_dir = self.presenter.manager().data_dir().to_path_buf();
            if self.snapshot.density == WindowDensity::Mini {
                let vp = window.viewport_size();
                let (w, h) = (f32::from(vp.width), f32::from(vp.height));
                if w >= 360.0 && h >= 400.0 {
                    let dir = data_dir.clone();
                    qollect_core::async_rt::spawn(async move {
                        let _ = tokio::task::spawn_blocking(move || {
                            update_ui_layout_prefs(&dir, |prefs| {
                                prefs.normal_width = Some(w);
                                prefs.normal_height = Some(h);
                            });
                        }).await;
                    });
                }
            }
            let (win_w, win_h) = match self.snapshot.density {
                WindowDensity::Normal => {
                    let prefs = load_ui_layout_prefs(&data_dir);
                    (
                        prefs.normal_width.unwrap_or(480.0).clamp(360.0, 1280.0),
                        prefs.normal_height.unwrap_or(560.0).clamp(400.0, 1080.0),
                    )
                }
                WindowDensity::Mini => crate::host::window_size_for_density(WindowDensity::Mini),
            };
            window.resize(size(px(win_w), px(win_h)));
            self.shell_host.clamp_to_work_area(win_w, win_h);
            self.preview_drawer_open = self.snapshot.density == WindowDensity::Normal;
            self.more_actions_open = false;
            self.type_filter_open = false;
            self.tag_filter_open = false;
            self.auto_load_pending_for_len = None;
            if self.snapshot.density == WindowDensity::Mini {
                self.focus_root(window, cx);
            }
        }

        if surface_changed {
            self.type_filter_open = false;
            self.tag_filter_open = false;
            self.more_actions_open = false;
            self.auto_load_pending_for_len = None;
            self.scrolled_past_top = false;
            self.scroll_handle.scroll_to_item(0, ScrollStrategy::Top);
        }

        if self.snapshot.cards.is_empty() {
            self.scrolled_past_top = false;
        }
        if self.snapshot.scroll_to_top_seq != self.last_scroll_to_top_seq {
            self.last_scroll_to_top_seq = self.snapshot.scroll_to_top_seq;
            self.scroll_handle.scroll_to_item(0, ScrollStrategy::Top);
            self.scrolled_past_top = false;
        }

        if !was_visible && self.snapshot.is_panel_visible {
            self.last_shown_at = Instant::now();
        }

        if was_visible && !self.snapshot.is_panel_visible {
            if self.snapshot.density == WindowDensity::Normal {
                let vp = window.viewport_size();
                let (w, h) = (f32::from(vp.width), f32::from(vp.height));
                if w >= 360.0 && h >= 400.0 {
                    let dir = self.presenter.manager().data_dir().to_path_buf();
                    qollect_core::async_rt::spawn(async move {
                        let _ = tokio::task::spawn_blocking(move || {
                            update_ui_layout_prefs(&dir, |prefs| {
                                prefs.normal_width = Some(w);
                                prefs.normal_height = Some(h);
                            });
                        }).await;
                    });
                }
            }
            self.type_filter_open = false;
            self.tag_filter_open = false;
            self.context_menu = None;
            self.color_picker_item_id = None;
            self.shortcut_help_open = false;
            self.lightbox = None;
            self.share_modal = None;
            self.ai_modal = None;
            self.focus_root(window, cx);
        }

        let should_evict_images = !self.snapshot.is_panel_visible
            || self.image_cache.read(cx).len() > MAX_HUD_CACHED_IMAGES;
        if should_evict_images {
            self.image_cache.update(cx, |cache, cx| {
                if !cache.is_empty() {
                    cache.clear(window, cx);
                }
            });
        }

        let current_box_val = self.search_input.read(cx).value().to_string();
        if surface_changed || current_box_val != expected_input {
            let placeholder =
                search_placeholder(self.snapshot.surface_mode, &self.snapshot.language);
            self.suppress_search_change = true;
            self.search_input.update(cx, |input, cx| {
                input.set_placeholder(placeholder, window, cx);
                if input.value().as_ref() != expected_input {
                    input.set_value(expected_input, window, cx);
                }
            });
            self.suppress_search_change = false;
        }

        let next_preview_id = self.snapshot.preview.as_ref().map(|p| p.id.clone());
        let next_preview_text = self
            .snapshot
            .preview
            .as_ref()
            .map(resolve_preview_display_text)
            .unwrap_or_default();
        // Reset expanded state when switching item OR when underlying content / active transform changed
        // (fixes stuck preview text after smart transform, Edit Raw, or AI Replace Original).
        let source_text_changed = next_preview_text != self.last_preview_source_text;
        if self.expanded_preview_id != next_preview_id || source_text_changed {
            self.expanded_preview_id = None;
            self.last_preview_source_text = next_preview_text.clone();
        }
        if !self.snapshot.is_panel_visible && self.synced_preview_text.len() > 2048 {
            self.synced_preview_text.clear();
            self.synced_preview_text.shrink_to_fit();
            self.last_preview_source_text.clear();
            self.preview_textarea.update(cx, |ta, cx| ta.set_value("", window, cx));
        } else if self.expanded_preview_id.is_none() && next_preview_text != self.synced_preview_text {
            self.synced_preview_text = next_preview_text.clone();
            self.preview_textarea.update(cx, |ta, cx| {
                ta.set_value(next_preview_text, window, cx);
            });
        }

        cx.notify();
    }

    fn execute_shell_effects(&mut self, effects: Vec<ShellEffect>, window: &mut Window, cx: &mut Context<Self>) {
        for effect in effects {
            match effect {
                ShellEffect::HideWindow => self.shell_host.on_hide_window(),
                ShellEffect::TriggerForegroundAutoPaste => self.shell_host.on_trigger_foreground_auto_paste(),
                ShellEffect::ScrollToCardIndex(idx) => {
                    self.scroll_handle.scroll_to_item(idx, ScrollStrategy::Top);
                    cx.notify();
                }
                ShellEffect::FocusSearchInput => self.focus_search_box(window, cx),
                ShellEffect::ScheduleSearchCommit { seq, delay_ms } => {
                    cx.spawn_in(window, async move |this, cx| {
                        cx.background_executor().timer(Duration::from_millis(delay_ms)).await;
                        let _ = this.update_in(cx, |view, window, cx| {
                            view.dispatch_intent(PresenterAction::CommitDebouncedSearch { seq }, window, cx);
                        });
                    }).detach();
                }
                ShellEffect::OpenQuickNoteOverlay { item_id } => {
                    let existing = self.snapshot.cards.iter().find(|c| c.id == item_id)
                        .and_then(|c| c.user_note.clone()).unwrap_or_default();
                    self.open_note_overlay(item_id, existing, window, cx);
                }
                ShellEffect::OpenQuickTagOverlay { item_ids } => {
                    let existing_tags = item_ids.first()
                        .and_then(|id| self.snapshot.cards.iter().find(|c| &c.id == id))
                        .map(|c| c.tags.clone()).unwrap_or_default();
                    self.overlay_editor = None;
                    self.tag_picker = Some(TagPickerState::new(item_ids, &existing_tags, window, cx, |view, w, cx| {
                        let added = view.tag_picker.as_mut().map(|p| p.add_draft_tokens(w, cx)).unwrap_or(false);
                        if added { cx.notify(); } else { view.handle_tag_picker_event(TagPickerEvent::Save, w, cx); }
                    }));
                    cx.notify();
                }
                ShellEffect::ToastFeedback { message } => self.show_toast(message, window, cx),
            }
        }
    }

    fn open_note_overlay(&mut self, item_id: String, initial_text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.tag_picker = None;
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("输入备注，回车保存 (留空清除)...").default_value(initial_text));
        let id_for_sub = item_id.clone();
        let sub = cx.subscribe_in(&input, window, move |this, state, event: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = event {
                let raw = state.read(cx).value().to_string();
                this.commit_note_overlay(id_for_sub.clone(), raw, window, cx);
            }
        });
        input.update(cx, |inp, cx| inp.focus(window, cx));
        self.overlay_editor = Some(QuickNoteOverlayEditor { item_id, input, _subscription: sub });
        cx.notify();
    }

    pub(crate) fn commit_note_overlay(&mut self, item_id: String, raw: String, window: &mut Window, cx: &mut Context<Self>) {
        self.overlay_editor = None;
        let note = (!raw.trim().is_empty()).then_some(raw);
        self.dispatch_intent(PresenterAction::UpdateItemNote { item_id, note }, window, cx);
        self.focus_root(window, cx);
        cx.notify();
    }

    fn handle_tag_picker_event(&mut self, ev: TagPickerEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            TagPickerEvent::Close => { self.tag_picker = None; self.focus_root(window, cx); cx.notify(); }
            TagPickerEvent::ToggleTag(tag) | TagPickerEvent::PromoteAiTag(tag) => {
                if let Some(p) = self.tag_picker.as_mut() { p.toggle_tag(&tag); cx.notify(); }
            }
            TagPickerEvent::TriggerAiAutoTag => {
                if let Some(id) = self.tag_picker.as_ref().and_then(|p| p.item_ids.first().cloned()) {
                    self.tag_picker = None;
                    self.focus_root(window, cx);
                    self.trigger_ai_tags_for_item_id(id, window, cx);
                }
            }
            TagPickerEvent::Save => {
                if let Some(picker) = self.tag_picker.take() {
                    let tags = picker.build_final_tags(cx);
                    if picker.is_batch_mode {
                        self.dispatch_intent(
                            PresenterAction::BatchAddItemTags {
                                item_ids: picker.item_ids,
                                tags,
                            },
                            window,
                            cx,
                        );
                    } else if let Some(item_id) = picker.item_ids.into_iter().next() {
                        self.dispatch_intent(
                            PresenterAction::SetItemTags { item_id, tags },
                            window,
                            cx,
                        );
                    }
                    self.focus_root(window, cx);
                    cx.notify();
                }
            }
        }
    }

    fn handle_tag_filter_event(&mut self, ev: TagFilterEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            TagFilterEvent::ToggleTag(tag) => self.dispatch_intent(PresenterAction::ToggleTagFilter(tag), window, cx),
            TagFilterEvent::ToggleMatchMode => self.dispatch_intent(PresenterAction::ToggleTagMatchMode, window, cx),
            TagFilterEvent::ClearTags => self.dispatch_intent(PresenterAction::ClearTagFilters, window, cx),
        }
    }

    pub(crate) fn show_toast(&mut self, message: String, window: &mut Window, cx: &mut Context<Self>) {
        self.toast_seq = self.toast_seq.wrapping_add(1);
        let seq = self.toast_seq;
        self.toast_message = Some(SharedString::from(message));
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(2600)).await;
            let _ = this.update(cx, |view, cx| {
                if view.toast_seq == seq { view.toast_message = None; cx.notify(); }
            });
        }).detach();
    }

    fn open_quick_note_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let draft = load_ui_layout_prefs(self.presenter.manager().data_dir()).quick_note_draft;
        self.open_text_editor_modal(None, draft, window, cx);
    }

    pub(crate) fn open_text_editor_modal(&mut self, editing_item_id: Option<String>, initial_text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.overlay_editor = None;
        self.context_menu = None;
        self.email_modal = None;
        self.color_picker_item_id = None;
        let textarea = cx.new(|cx| TextareaState::new(window, cx).soft_wrap(true).placeholder("输入文本内容...").default_value(initial_text));
        textarea.update(cx, |ta, cx| ta.focus(window, cx));
        self.quick_note_modal = Some(QuickNoteModal { editing_item_id, textarea, theme: self.last_quick_note_theme, color_panel_open: false });
        cx.notify();
    }

    pub(crate) fn submit_quick_note_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(modal) = self.quick_note_modal.as_ref() else { return; };
        let content = modal.textarea.read(cx).value().to_string();
        if content.trim().is_empty() { return; }
        let editing_id = modal.editing_item_id.clone();
        let is_new = editing_id.is_none();
        let card_bg = modal.theme.card_bg_id().map(ToString::to_string);
        let action = if let Some(item_id) = editing_id {
            PresenterAction::UpdateItemContent { item_id, content }
        } else {
            PresenterAction::CreateQuickNote { content, card_bg, auto_favorite: true }
        };
        let presenter = Arc::clone(&self.presenter);
        let data_dir = self.presenter.manager().data_dir().to_path_buf();
        cx.spawn_in(window, async move |this, cx| {
            let outcome = cx.background_executor().spawn(async move {
                qollect_core::async_rt::block_on(async move {
                    let effects = presenter.dispatch(action).await?;
                    Ok::<_, String>((presenter.snapshot(), effects))
                })
            }).await;
            let _ = this.update_in(cx, |view, window, cx| match outcome {
                Ok((snap, effects)) => {
                    view.quick_note_modal = None;
                    if is_new {
                        let dir = data_dir.clone();
                        qollect_core::async_rt::spawn(async move {
                            let _ = tokio::task::spawn_blocking(move || {
                                update_ui_layout_prefs(&dir, |prefs| {
                                    prefs.quick_note_draft.clear();
                                });
                            }).await;
                        });
                    }
                    view.apply_snapshot(snap, window, cx);
                    view.execute_shell_effects(effects, window, cx);
                    view.focus_root(window, cx);
                    cx.notify();
                }
                Err(err) => {
                    // Keep modal & user content intact on failure so nothing is ever lost.
                    view.show_toast(format!("保存失败：{err}"), window, cx);
                }
            });
        }).detach();
    }

    pub(crate) fn open_email_modal_for_item(&mut self, item_id: String, item_summary: String, window: &mut Window, cx: &mut Context<Self>) {
        self.context_menu = None;
        self.overlay_editor = None;
        self.quick_note_modal = None;
        let presenter = Arc::clone(&self.presenter);
        cx.spawn_in(window, async move |this, cx| {
            let cfg = cx.background_executor().spawn(async move {
                qollect_core::async_rt::block_on(async move { presenter.load_email_relay_config_masked().await })
            }).await;
            let _ = this.update_in(cx, |view, window, cx| {
                view.email_modal = Some(EmailModalState::new(item_id, item_summary, &cfg, window, cx));
                cx.notify();
            });
        }).detach();
    }

    fn handle_email_modal_event(&mut self, ev: EmailModalEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            EmailModalEvent::Close => {
                if self.email_modal.as_ref().is_some_and(|m| m.is_sending) {
                    self.show_toast("邮件正在发送中，请稍候...".to_string(), window, cx);
                    return;
                }
                self.email_modal = None;
                self.focus_root(window, cx);
                cx.notify();
            }
            EmailModalEvent::ToggleMode => {
                if let Some(m) = self.email_modal.as_mut() {
                    m.config_mode = !m.config_mode;
                    if m.config_mode {
                        m.smtp_host.update(cx, |i, cx| i.focus(window, cx));
                    } else {
                        m.recipients.update(cx, |i, cx| i.focus(window, cx));
                    }
                    cx.notify();
                }
            }
            EmailModalEvent::ToggleEnabled => { if let Some(m) = self.email_modal.as_mut() { m.enabled = !m.enabled; cx.notify(); } }
            EmailModalEvent::CycleEncryption => {
                if let Some(m) = self.email_modal.as_mut() {
                    let (next_enc, next_port) = match m.encryption.as_str() {
                        "tls" => ("starttls", "587"),
                        "starttls" => ("none", "25"),
                        _ => ("tls", "465"),
                    };
                    m.encryption = next_enc.to_string();
                    let cur_port = m.smtp_port.read(cx).value().trim().to_string();
                    if matches!(cur_port.as_str(), "" | "465" | "587" | "25") {
                        m.smtp_port.update(cx, |p, cx| p.set_value(next_port, window, cx));
                    }
                    cx.notify();
                }
            }
            EmailModalEvent::SaveConfig => {
                let Some(cfg) = self.email_modal.as_ref().map(|m| m.build_config(cx)) else { return };
                let presenter = Arc::clone(&self.presenter);
                cx.spawn_in(window, async move |this, cx| {
                    let outcome = cx.background_executor().spawn(async move {
                        qollect_core::async_rt::block_on(async move {
                            let effects = presenter.dispatch(PresenterAction::SaveEmailRelayConfig { config: cfg }).await?;
                            let refreshed = presenter.load_email_relay_config_masked().await;
                            Ok::<_, String>((presenter.snapshot(), effects, refreshed))
                        })
                    }).await;
                    let _ = this.update_in(cx, |v, w, cx| match outcome {
                        Ok((snap, effects, refreshed)) => {
                            if let Some(m) = v.email_modal.as_mut() {
                                m.base_config = refreshed.clone();
                                m.config_mode = false;
                                if m.recipients.read(cx).value().trim().is_empty() {
                                    let recips = if !refreshed.default_recipients.is_empty() {
                                        refreshed.default_recipients.join(", ")
                                    } else {
                                        refreshed.from_address.clone()
                                    };
                                    if !recips.is_empty() {
                                        m.recipients.update(cx, |inp, cx| inp.set_value(recips, w, cx));
                                    }
                                }
                                m.password.update(cx, |p, cx| p.set_value("", w, cx));
                                m.recipients.update(cx, |inp, cx| inp.focus(w, cx));
                            }
                            v.apply_snapshot(snap, w, cx);
                            v.execute_shell_effects(effects, w, cx);
                            cx.notify();
                        }
                        Err(err) => v.show_toast(err, w, cx),
                    });
                }).detach();
            }
            EmailModalEvent::TestConnection => {
                if let Some(cfg) = self.email_modal.as_ref().map(|m| m.build_config(cx)) {
                    let test_recipient = (!cfg.from_address.is_empty()).then(|| cfg.from_address.clone());
                    self.dispatch_intent(
                        PresenterAction::TestEmailRelayConnection {
                            config: cfg,
                            test_recipient,
                        },
                        window,
                        cx,
                    );
                }
            }
            EmailModalEvent::SendNow => {
                if self.email_modal.as_ref().is_some_and(|m| m.is_sending) {
                    return;
                }
                let Some(action) = self.email_modal.as_ref().map(|m| m.build_send_action(cx)) else { return };
                if let Some(m) = self.email_modal.as_mut() {
                    m.is_sending = true;
                    m.send_error = None;
                }
                cx.notify();
                let presenter = Arc::clone(&self.presenter);
                cx.spawn_in(window, async move |this, cx| {
                    let outcome = cx.background_executor().spawn(async move {
                        qollect_core::async_rt::block_on(async move {
                            let effects = presenter.dispatch(action).await?;
                            Ok::<_, String>((presenter.snapshot(), effects))
                        })
                    }).await;
                    let _ = this.update_in(cx, |v, w, cx| match outcome {
                        Ok((snap, effects)) => {
                            v.email_modal = None;
                            v.apply_snapshot(snap, w, cx);
                            v.execute_shell_effects(effects, w, cx);
                            v.focus_root(w, cx);
                            cx.notify();
                        }
                        Err(err) => {
                            if let Some(m) = v.email_modal.as_mut() {
                                m.is_sending = false;
                                m.send_error = Some(err);
                            }
                            cx.notify();
                        }
                    });
                }).detach();
            }
        }
    }

    pub(crate) fn open_share_modal_for_item(
        &mut self, item_id: String, summary: String, window: &mut Window, cx: &mut Context<Self>,
    ) {
        self.share_seq = self.share_seq.wrapping_add(1);
        let seq = self.share_seq;
        self.share_modal = Some(ShareModalState::loading(seq, item_id.clone(), summary));
        self.focus_root(window, cx);
        cx.notify();
        let presenter = Arc::clone(&self.presenter);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx.background_executor().spawn(async move {
                qollect_core::async_rt::block_on(async move { presenter.prepare_share_modal(&item_id).await })
            }).await;
            let _ = this.update_in(cx, |view, _, cx| {
                let Some(modal) = view.share_modal.as_mut().filter(|m| m.seq == seq) else { return };
                modal.phase = match res {
                    Ok(PreparedShareModal::LocalQr { qr_png_bytes, text }) => ShareModalPhase::LocalQr {
                        qr_image: ShareModalState::make_png_image(qr_png_bytes), text,
                    },
                    Ok(PreparedShareModal::CloudReady { qr_png_bytes, download_url, ttl_seconds, filename }) => {
                        ShareModalPhase::CloudReady {
                            qr_image: ShareModalState::make_png_image(qr_png_bytes), download_url, ttl_seconds, filename,
                        }
                    }
                    Ok(PreparedShareModal::NeedsPrivacyConfirm {
                        content_type, filename, payload_bytes, relay_base_url, can_fallback_local_qr, ..
                    }) => ShareModalPhase::NeedsPrivacyConfirm {
                        content_type, filename, payload_bytes, relay_base_url, can_fallback_local_qr,
                    },
                    Err(message) => ShareModalPhase::Error { message },
                };
                cx.notify();
            });
        }).detach();
    }

    fn handle_share_modal_event(&mut self, ev: ShareModalEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            ShareModalEvent::Close => {
                self.share_seq = self.share_seq.wrapping_add(1);
                self.share_modal = None;
                self.focus_root(window, cx);
                cx.notify();
            }
            ShareModalEvent::RetryPrepare => {
                if let Some((id, sum)) = self.share_modal.as_ref().map(|m| (m.item_id.clone(), m.item_summary.clone())) {
                    self.open_share_modal_for_item(id, sum, window, cx);
                }
            }
            ShareModalEvent::UseLocalQr => {
                let Some(m) = self.share_modal.as_mut() else { return };
                let (item_id, seq) = (m.item_id.clone(), m.seq);
                m.phase = ShareModalPhase::Loading;
                cx.notify();
                let presenter = Arc::clone(&self.presenter);
                cx.spawn_in(window, async move |this, cx| {
                    let res = cx.background_executor().spawn(async move {
                        qollect_core::async_rt::block_on(async move { presenter.prepare_local_qr_fallback(&item_id).await })
                    }).await;
                    let _ = this.update_in(cx, |view, _, cx| {
                        let Some(modal) = view.share_modal.as_mut().filter(|m| m.seq == seq) else { return };
                        modal.phase = match res {
                            Ok(PreparedShareModal::LocalQr { qr_png_bytes, text }) => ShareModalPhase::LocalQr {
                                qr_image: ShareModalState::make_png_image(qr_png_bytes), text,
                            },
                            Err(message) => ShareModalPhase::Error { message },
                            _ => ShareModalPhase::Error { message: "生成离线二维码失败".into() },
                        };
                        cx.notify();
                    });
                }).detach();
            }
            ShareModalEvent::SwitchToEmail => {
                if let Some((id, sum)) = self.share_modal.take().map(|m| (m.item_id, m.item_summary)) {
                    self.open_email_modal_for_item(id, sum, window, cx);
                }
            }
            ShareModalEvent::CopyPayload => {
                let payload = self.share_modal.as_ref().and_then(|m| match &m.phase {
                    ShareModalPhase::LocalQr { text, .. } => Some((text.clone(), "已复制分享文本")),
                    ShareModalPhase::CloudReady { download_url, .. } => Some((download_url.clone(), "已复制端到端加密分享链接")),
                    _ => None,
                });
                if let Some((val, msg)) = payload {
                    let mgr = Arc::clone(self.presenter.manager());
                    cx.spawn_in(window, async move |this, cx| {
                        let _ = cx.background_executor().spawn(async move {
                            qollect_core::async_rt::block_on(async move { mgr.copy_plain_text(&val).await })
                        }).await;
                        let _ = this.update_in(cx, |v, w, cx| v.show_toast(msg.to_string(), w, cx));
                    }).detach();
                }
            }
            ShareModalEvent::ConfirmUpload => {
                let Some(m) = self.share_modal.as_mut() else { return };
                let (item_id, seq, filename, payload_bytes) = match &m.phase {
                    ShareModalPhase::NeedsPrivacyConfirm { filename, payload_bytes, .. } => {
                        (m.item_id.clone(), m.seq, filename.clone(), *payload_bytes)
                    }
                    _ => return,
                };
                m.phase = ShareModalPhase::Uploading { filename: filename.clone(), payload_bytes };
                cx.notify();
                let presenter = Arc::clone(&self.presenter);
                cx.spawn_in(window, async move |this, cx| {
                    let res = cx.background_executor().spawn(async move {
                        qollect_core::async_rt::block_on(async move { presenter.execute_cloud_share_upload(&item_id).await })
                    }).await;
                    let _ = this.update_in(cx, |view, _, cx| {
                        let Some(modal) = view.share_modal.as_mut().filter(|m| m.seq == seq) else { return };
                        modal.phase = match res {
                            Ok(u) => ShareModalPhase::CloudReady {
                                qr_image: ShareModalState::make_png_image(u.qr_png_bytes),
                                download_url: u.download_url, ttl_seconds: u.ttl_seconds, filename,
                            },
                            Err(message) => ShareModalPhase::Error { message },
                        };
                        cx.notify();
                    });
                }).detach();
            }
        }
    }

    pub(crate) fn arm_or_confirm_delete(
        &mut self,
        specific_id: Option<String>,
        from_context_menu: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = specific_id.clone().unwrap_or_else(|| {
            if !self.snapshot.selected_ids.is_empty() {
                format!("__batch_{}", self.snapshot.selected_ids.len())
            } else {
                self.snapshot
                    .focused_index
                    .and_then(|idx| self.snapshot.cards.get(idx))
                    .map(|c| c.id.clone())
                    .or_else(|| self.snapshot.preview.as_ref().map(|p| p.id.clone()))
                    .unwrap_or_else(|| "__focused".into())
            }
        });
        if self.pending_delete_id.as_deref() == Some(key.as_str()) {
            self.pending_delete_id = None;
            self.context_menu = None;
            match specific_id {
                Some(item_id) => self.dispatch_intent(PresenterAction::DeleteItem { item_id }, window, cx),
                None => self.dispatch_intent(PresenterAction::DeleteFocusedOrSelected, window, cx),
            }
            return;
        }
        self.pending_delete_seq = self.pending_delete_seq.wrapping_add(1);
        let seq = self.pending_delete_seq;
        self.pending_delete_id = Some(key);
        if !from_context_menu {
            self.show_toast("再按一次 Del / 再点一次删除以确认".to_string(), window, cx);
        }
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(2600)).await;
            let _ = this.update(cx, |v, cx| {
                if v.pending_delete_seq == seq {
                    v.pending_delete_id = None;
                    cx.notify();
                }
            });
        }).detach();
    }

    pub(crate) fn open_ai_assistant_for_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.snapshot.preview.as_ref() else { return };
        if p.item_type == "file" {
            self.show_toast("文件条目不支持 AI 文本处理".to_string(), window, cx);
            return;
        }
        let source = if p.item_type == "image" {
            p.ocr_text.clone().unwrap_or_default()
        } else {
            p.body_text.clone()
        };
        if source.trim().is_empty() {
            self.show_toast("当前条目没有可供 AI 处理的文本".to_string(), window, cx);
            return;
        }
        self.ai_seq = self.ai_seq.wrapping_add(1);
        let seq = self.ai_seq;
        let item_id = p.id.clone();
        self.ai_modal = Some(AiModalState::new(seq, item_id, source, window, cx, |view, w, cx| {
            view.handle_ai_modal_event(AiModalEvent::RunCustom, w, cx);
        }));
        cx.notify();
    }

    fn run_ai_modal_task(&mut self, preset: &'static str, custom: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.ai_seq = self.ai_seq.wrapping_add(1);
        let seq = self.ai_seq;
        let Some(m) = self.ai_modal.as_mut() else { return };
        m.seq = seq;
        m.active_preset = preset;
        m.last_custom_prompt = custom.clone();
        m.is_loading = true;
        m.error = None;
        let source = m.source_text.clone();
        let mgr = Arc::clone(self.presenter.manager());
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx.background_executor().spawn(async move {
                qollect_core::async_rt::block_on(async move {
                    mgr.run_ai_assistant_action(&source, preset, custom.as_deref()).await
                })
            }).await;
            let _ = this.update_in(cx, |v, w, cx| {
                let Some(modal) = v.ai_modal.as_mut().filter(|m| m.seq == seq) else { return };
                modal.is_loading = false;
                match res {
                    Ok(out) => modal.set_output(Some(out), w, cx),
                    Err(e) => modal.error = Some(e),
                }
                cx.notify();
            });
        }).detach();
    }

    fn handle_ai_modal_event(&mut self, ev: AiModalEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            AiModalEvent::Close => {
                self.ai_seq = self.ai_seq.wrapping_add(1);
                self.ai_modal = None;
                self.focus_root(window, cx);
                cx.notify();
            }
            AiModalEvent::RunPreset(key) => self.run_ai_modal_task(key, None, window, cx),
            AiModalEvent::RunCustom => {
                let custom = self.ai_modal.as_ref().map(|m| m.prompt_input.read(cx).value().trim().to_string()).filter(|s| !s.is_empty());
                if let Some(instr) = custom {
                    self.run_ai_modal_task("custom", Some(instr), window, cx);
                } else {
                    let active = self.ai_modal.as_ref().map(|m| m.active_preset).unwrap_or("extract");
                    self.run_ai_modal_task(active, None, window, cx);
                }
            }
            AiModalEvent::Retry => {
                if let Some((preset, custom)) = self.ai_modal.as_ref().map(|m| (m.active_preset, m.last_custom_prompt.clone())) {
                    self.run_ai_modal_task(preset, custom, window, cx);
                }
            }
            AiModalEvent::CopyOutput => {
                let live_out = self
                    .ai_modal
                    .as_ref()
                    .filter(|m| m.output.is_some())
                    .map(|m| m.output_textarea.read(cx).value().to_string())
                    .filter(|s| !s.trim().is_empty());
                if let Some(out) = live_out {
                    let mgr = Arc::clone(self.presenter.manager());
                    cx.spawn_in(window, async move |this, cx| {
                        let _ = cx.background_executor().spawn(async move { qollect_core::async_rt::block_on(async move { mgr.copy_plain_text(&out).await }) }).await;
                        let _ = this.update_in(cx, |v, w, cx| v.show_toast("已复制 AI 生成结果".to_string(), w, cx));
                    }).detach();
                }
            }
            AiModalEvent::ReplaceOriginal => {
                let live_pair = self.ai_modal.as_ref().filter(|m| m.output.is_some()).and_then(|m| {
                    let text = m.output_textarea.read(cx).value().to_string();
                    (!text.trim().is_empty()).then(|| (m.item_id.clone(), text))
                });
                if let Some((item_id, out)) = live_pair {
                    self.ai_modal = None;
                    self.dispatch_intent(PresenterAction::UpdateItemContent { item_id, content: out }, window, cx);
                    self.show_toast("已用 AI 结果替换原文".to_string(), window, cx);
                    self.focus_root(window, cx);
                }
            }
            AiModalEvent::SaveAsFavorite => {
                let live_out = self
                    .ai_modal
                    .as_ref()
                    .filter(|m| m.output.is_some())
                    .map(|m| m.output_textarea.read(cx).value().to_string())
                    .filter(|s| !s.trim().is_empty());
                if let Some(out) = live_out {
                    self.ai_modal = None;
                    self.dispatch_intent(PresenterAction::CreateQuickNote { content: out, card_bg: Some("sky".into()), auto_favorite: true }, window, cx);
                    self.show_toast("已保存 AI 结果到收藏夹".to_string(), window, cx);
                    self.focus_root(window, cx);
                }
            }
        }
    }

    pub(crate) fn trigger_ai_tags_for_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.snapshot.preview.as_ref().map(|p| p.id.clone()) {
            self.trigger_ai_tags_for_item_id(id, window, cx);
        }
    }

    fn trigger_ai_tags_for_item_id(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.in_flight_ai_tag_ids.insert(id.clone()) {
            self.show_toast("该条目的 AI 标签正在生成中，请勿重复点击".to_string(), window, cx);
            return;
        }
        self.show_toast("正在用 AI 生成标签与标题...".to_string(), window, cx);
        let mgr = Arc::clone(self.presenter.manager());
        let id_done = id.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx.background_executor().spawn(async move {
                qollect_core::async_rt::block_on(async move { mgr.generate_ai_tags_for_item(&id).await })
            }).await;
            let _ = this.update_in(cx, |v, w, cx| {
                v.in_flight_ai_tag_ids.remove(&id_done);
                match res {
                    Ok(tags) => {
                        v.show_toast(format!("AI 已生成 {} 个标签", tags.len()), w, cx);
                        v.dispatch_intent(PresenterAction::RefreshFromCore, w, cx);
                    }
                    Err(e) => v.show_toast(e, w, cx),
                }
            });
        }).detach();
    }

    pub(crate) fn trigger_ocr_for_item_id(&mut self, item_id: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.in_flight_ocr_ids.insert(item_id.clone()) {
            self.show_toast("图片文字识别进行中，请稍候...".to_string(), window, cx);
            return;
        }
        self.show_toast("正在识别图片文字...".to_string(), window, cx);
        let presenter = Arc::clone(&self.presenter);
        let id_done = item_id.clone();
        cx.spawn_in(window, async move |this, cx| {
            let outcome = cx.background_executor().spawn(async move {
                qollect_core::async_rt::block_on(async move {
                    let effects = presenter.dispatch(PresenterAction::RecognizeItemOcr { item_id }).await?;
                    Ok::<_, String>((presenter.snapshot(), effects))
                })
            }).await;
            let _ = this.update_in(cx, |v, w, cx| {
                v.in_flight_ocr_ids.remove(&id_done);
                match outcome {
                    Ok((snap, effects)) => {
                        v.apply_snapshot(snap, w, cx);
                        v.execute_shell_effects(effects, w, cx);
                    }
                    Err(err) => v.show_toast(err, w, cx),
                }
                cx.notify();
            });
        }).detach();
    }

    fn handle_lightbox_event(&mut self, ev: LightboxEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            LightboxEvent::Close => {
                self.lightbox = None;
                self.image_cache.update(cx, |cache, cx| {
                    if !cache.is_empty() {
                        cache.clear(window, cx);
                    }
                });
                self.focus_root(window, cx);
            }
            LightboxEvent::ZoomIn => if let Some(lb) = self.lightbox.as_mut() { lb.adjust_zoom(0.25); }
            LightboxEvent::ZoomOut => if let Some(lb) = self.lightbox.as_mut() { lb.adjust_zoom(-0.25); }
            LightboxEvent::ZoomReset => if let Some(lb) = self.lightbox.as_mut() { lb.zoom = 1.0; lb.pan_x = 0.0; lb.pan_y = 0.0; }
            LightboxEvent::DoubleClickZoom => if let Some(lb) = self.lightbox.as_mut() { lb.toggle_double_zoom(); }
            LightboxEvent::DragStart(x, y) => if let Some(lb) = self.lightbox.as_mut() {
                if lb.zoom > 1.0 {
                    lb.drag_origin = Some((x, y, lb.pan_x, lb.pan_y));
                }
            }
            LightboxEvent::DragMove(x, y) => {
                if let Some(lb) = self.lightbox.as_mut() {
                    if lb.zoom > 1.0 {
                        if let Some((ox, oy, px0, py0)) = lb.drag_origin {
                            let vp = window.viewport_size();
                            let base_w = (f32::from(vp.width) - 40.0).max(260.0);
                            let base_h = (f32::from(vp.height) - 120.0).max(220.0);
                            let max_x = ((base_w * lb.zoom).clamp(180.0, 3200.0) - base_w) * 0.5;
                            let max_y = ((base_h * lb.zoom).clamp(160.0, 2800.0) - base_h) * 0.5;
                            lb.pan_x = px0 + (x - ox);
                            lb.pan_y = py0 + (y - oy);
                            lb.clamp_pan(max_x, max_y);
                        } else { return; }
                    } else {
                        lb.drag_origin = None;
                        return;
                    }
                }
            }
            LightboxEvent::DragEnd => if let Some(lb) = self.lightbox.as_mut() { lb.drag_origin = None; }
            LightboxEvent::RevealInFolder => {
                if let Some(id) = self.lightbox.as_ref().map(|l| l.item_id.clone()) {
                    self.dispatch_intent(PresenterAction::RevealItemInFolder { item_id: id }, window, cx);
                }
            }
            LightboxEvent::SaveCopy => {
                if let Some(path) = self.lightbox.as_ref().map(|l| l.image_path.clone()) {
                    self.save_image_to_downloads(path, window, cx);
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn save_image_to_downloads(&self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let mgr = Arc::clone(self.presenter.manager());
        cx.spawn_in(window, async move |this, cx| {
            let res = cx.background_executor().spawn(async move {
                let dst = mgr.save_image_copy_to_downloads(&path)?;
                let _ = qollect_core::core::safe_open::reveal_path_in_explorer(&dst);
                Ok::<_, String>(dst.file_name().and_then(|n| n.to_str()).unwrap_or("image").to_string())
            }).await;
            let _ = this.update_in(cx, |v, w, cx| match res {
                Ok(name) => v.show_toast(format!("已保存到下载目录: {name}"), w, cx),
                Err(e) => v.show_toast(e, w, cx),
            });
        }).detach();
    }

    fn handle_multi_select_event(&mut self, ev: MultiSelectBarEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            MultiSelectBarEvent::MergePaste => self.dispatch_intent(PresenterAction::CopyMergedSelected { separator: None }, window, cx),
            MultiSelectBarEvent::MergeAsNote => self.dispatch_intent(PresenterAction::MergeSelectedAsQuickNote { separator: None }, window, cx),
            MultiSelectBarEvent::CycleQueue => self.dispatch_intent(PresenterAction::CyclePasteQueueMode, window, cx),
            MultiSelectBarEvent::BatchFavorite => {
                let ids = self.snapshot.selected_ids.clone();
                if !ids.is_empty() {
                    let all_fav = ids.iter().all(|id| {
                        self.snapshot
                            .cards
                            .iter()
                            .find(|c| &c.id == id)
                            .is_some_and(|c| c.is_collection_favorite)
                    });
                    self.dispatch_intent(
                        PresenterAction::BatchSetFavorite {
                            item_ids: ids,
                            favorite: !all_fav,
                        },
                        window,
                        cx,
                    );
                }
            }
            MultiSelectBarEvent::BatchTag => self.dispatch_intent(PresenterAction::RequestQuickTag, window, cx),
            MultiSelectBarEvent::BatchDelete => self.arm_or_confirm_delete(None, false, window, cx),
            MultiSelectBarEvent::ClearSelection => { self.pending_delete_id = None; self.dispatch_intent(PresenterAction::ClearSelection, window, cx); }
        }
    }

    pub(crate) fn expand_truncated_preview(&mut self, item_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let presenter = Arc::clone(&self.presenter);
        let id_load = item_id.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx.background_executor().spawn(async move {
                qollect_core::async_rt::block_on(async move { presenter.load_full_item_content(&id_load).await })
            }).await;
            let _ = this.update_in(cx, |v, w, cx| match res {
                Ok(full) => {
                    v.expanded_preview_id = Some(item_id);
                    v.synced_preview_text = full.clone();
                    v.preview_textarea.update(cx, |ta, cx| ta.set_value(full, w, cx));
                    cx.notify();
                }
                Err(e) => v.show_toast(e, w, cx),
            });
        }).detach();
    }

    fn handle_context_menu_command(
        &mut self,
        cmd: ContextMenuCommand,
        menu: &CardContextMenuState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let item_id = menu.item_id.clone();
        let is_multi = self.snapshot.selected_ids.len() >= 2 && self.snapshot.selected_ids.contains(&item_id);
        if cmd == ContextMenuCommand::Delete {
            self.arm_or_confirm_delete(if is_multi { None } else { Some(item_id) }, true, window, cx);
            return;
        }
        self.pending_delete_id = None;
        self.context_menu = None;
        match cmd {
            ContextMenuCommand::Copy => self.dispatch_intent(PresenterAction::CopyItemOnly { item_id, plain_text_only: false }, window, cx),
            ContextMenuCommand::CopyPlainText => self.dispatch_intent(PresenterAction::CopyItemOnly { item_id, plain_text_only: true }, window, cx),
            ContextMenuCommand::ToggleMultiSelect => self.dispatch_intent(PresenterAction::ToggleSelectItem(item_id), window, cx),
            ContextMenuCommand::QuickPaste => self.dispatch_intent(PresenterAction::QuickPasteById { item_id, plain_text_only: false }, window, cx),
            ContextMenuCommand::ApplyTransform(rule_id) => self.dispatch_intent(
                PresenterAction::ApplyTransformAndPaste {
                    item_id: Some(item_id),
                    rule_id,
                    paste_immediately: false,
                },
                window,
                cx,
            ),
            ContextMenuCommand::MergeSelectedPaste => self.dispatch_intent(PresenterAction::CopyMergedSelected { separator: None }, window, cx),
            ContextMenuCommand::CycleQueueMode => self.dispatch_intent(PresenterAction::CyclePasteQueueMode, window, cx),
            ContextMenuCommand::ClearSelection => self.dispatch_intent(PresenterAction::ClearSelection, window, cx),
            ContextMenuCommand::EditTags => {
                if is_multi {
                    self.dispatch_intent(PresenterAction::RequestQuickTag, window, cx);
                } else {
                    self.dispatch_intent(PresenterAction::OpenQuickTagById { item_id }, window, cx);
                }
            }
            ContextMenuCommand::EditNote => self.dispatch_intent(PresenterAction::OpenQuickNoteById { item_id }, window, cx),
            ContextMenuCommand::EditContent => {
                let presenter = Arc::clone(&self.presenter);
                let id_for_load = item_id.clone();
                cx.spawn_in(window, async move |this, cx| {
                    let res = cx.background_executor().spawn(async move {
                        qollect_core::async_rt::block_on(async move { presenter.load_full_item_content(&id_for_load).await })
                    }).await;
                    let _ = this.update_in(cx, |view, window, cx| match res {
                        Ok(full_text) => view.open_text_editor_modal(Some(item_id), full_text, window, cx),
                        Err(err) => view.show_toast(err, window, cx),
                    });
                }).detach();
            }
            ContextMenuCommand::SendEmail => {
                let summary = if menu.snippet.trim().is_empty() { format!("[{}]", menu.item_type) } else { collapse_whitespace_snippet(&menu.snippet, 48) };
                self.open_email_modal_for_item(item_id, summary, window, cx);
            }
            ContextMenuCommand::Share => {
                let summary = if menu.snippet.trim().is_empty() { format!("[{}]", menu.item_type) } else { collapse_whitespace_snippet(&menu.snippet, 48) };
                self.open_share_modal_for_item(item_id, summary, window, cx);
            }
            ContextMenuCommand::OpenTarget => self.dispatch_intent(PresenterAction::OpenItemTarget { item_id }, window, cx),
            ContextMenuCommand::RevealInFolder => self.dispatch_intent(PresenterAction::RevealItemInFolder { item_id }, window, cx),
            ContextMenuCommand::Delete => unreachable!(),
        }
        cx.notify();
    }

    pub(crate) fn close_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pending_delete_id = None;
        if let Some(m) = self.quick_note_modal.as_mut() {
            if m.color_panel_open {
                m.color_panel_open = false;
                cx.notify();
                return;
            }
        }
        if self.email_modal.as_ref().is_some_and(|m| m.is_sending) {
            self.show_toast("邮件正在发送中，请稍候...".to_string(), window, cx);
            return;
        }
        if let Some(m) = self.quick_note_modal.as_ref().filter(|m| m.editing_item_id.is_none()) {
            let draft = m.textarea.read(cx).value().to_string();
            let dir = self.presenter.manager().data_dir().to_path_buf();
            qollect_core::async_rt::spawn(async move {
                let _ = tokio::task::spawn_blocking(move || {
                    update_ui_layout_prefs(&dir, |prefs| {
                        prefs.quick_note_draft = draft;
                    });
                }).await;
            });
        }
        let closed_lightbox = self.lightbox.take().is_some();
        if closed_lightbox {
            self.image_cache.update(cx, |cache, cx| {
                if !cache.is_empty() {
                    cache.clear(window, cx);
                }
            });
        }
        let closed = closed_lightbox
            || self.shortcut_help_open
            || self.context_menu.take().is_some()
            || self.ai_modal.take().is_some()
            || self.share_modal.take().is_some()
            || self.email_modal.take().is_some()
            || self.quick_note_modal.take().is_some()
            || self.tag_picker.take().is_some()
            || self.overlay_editor.take().is_some()
            || self.color_picker_item_id.take().is_some();
        self.shortcut_help_open = false;
        if closed {
            self.share_seq = self.share_seq.wrapping_add(1);
            self.ai_seq = self.ai_seq.wrapping_add(1);
            self.focus_root(window, cx);
            cx.notify();
        }
    }

    fn maybe_trigger_auto_load_more(&mut self, visible_end: usize, window: &mut Window, cx: &mut Context<Self>) {
        let total = self.snapshot.cards.len();
        if self.snapshot.has_more
            && total > 0
            && visible_end.saturating_add(8) >= total
            && self.auto_load_pending_for_len != Some(total)
        {
            self.auto_load_pending_for_len = Some(total);
            self.dispatch_intent(PresenterAction::LoadMore, window, cx);
        }
    }

    // -----------------------------------------------------------------------
    // 1. Minimal 1:1 Titlebar + Search Row (zero redundant pills/text)
    // -----------------------------------------------------------------------

    fn render_top_bar(&self, is_mini: bool, palette: &MacHudPalette, cx: &mut Context<Self>) -> impl IntoElement {
        let is_collection = self.snapshot.surface_mode == SurfaceMode::Collection;
        let is_always_on_top = self.shell_host.is_always_on_top();
        let has_type_filter = self.snapshot.active_filter.type_filter != ContentTypeFilter::All;
        let update_badge = self.settings_handles.as_ref().and_then(|h| h.available_update());

        let title_h = if is_mini { 28.0 } else { 34.0 };
        let title_px = if is_mini { 8.0 } else { 10.0 };
        let search_px = if is_mini { 8.0 } else { 12.0 };
        let search_pb = if is_mini { 6.0 } else { 8.0 };
        let search_gap = if is_mini { 4.0 } else { 6.0 };
        let ctrl_h = if is_mini { 24.0 } else { 29.0 };
        let ctrl_r = if is_mini { 7.0 } else { 9.0 };
        let ctrl_icon = if is_mini { 11.5 } else { 13.0 };

        v_flex()
            .w_full()
            .child(
                h_flex().w_full().h(px(title_h)).px(px(title_px)).items_center().justify_between()
                    .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                        let dy = match event.delta {
                            ScrollDelta::Lines(d) => d.y,
                            ScrollDelta::Pixels(d) => f32::from(d.y) / 24.0,
                        };
                        if dy.abs() > f32::EPSILON {
                            let step = if dy > 0.0 { 0.04 } else { -0.04 };
                            let next = (this.glass_opacity + step).clamp(MIN_GLASS_OPACITY, MAX_GLASS_OPACITY);
                            if (next - this.glass_opacity).abs() > 0.001 {
                                this.glass_opacity = next;
                                let dir = this.presenter.manager().data_dir().to_path_buf();
                                qollect_core::async_rt::spawn(async move {
                                    let _ = tokio::task::spawn_blocking(move || {
                                        update_ui_layout_prefs(&dir, |prefs| {
                                            prefs.glass_opacity = Some(next);
                                        });
                                    }).await;
                                });
                                let pct = (next * 100.0).round() as i32;
                                this.show_toast(format!("窗口透明度 {pct}%"), window, cx);
                            }
                        }
                    }))
                    .child(self.render_icon_btn_sized(
                        "btn-density-toggle", if is_mini { "expand" } else { "minimize-2" },
                        if is_mini { "放大至 480×560 (Ctrl+M)" } else { "缩小至 320×450 (Ctrl+M)" },
                        false, palette.icon_muted, is_mini, palette,
                        cx.listener(|this, _, window, cx| {
                            let target = match this.snapshot.density {
                                WindowDensity::Normal => WindowDensity::Mini,
                                WindowDensity::Mini => WindowDensity::Normal,
                            };
                            this.dispatch_intent(PresenterAction::SetWindowDensity(target), window, cx);
                        }),
                    ))
                    .child(div().id("hud-titlebar-drag-area").flex_1().h_full().window_control_area(WindowControlArea::Drag))
                    .child(
                        h_flex().items_center().gap(px(if is_mini { 1. } else { 2. }))
                            .child(self.render_icon_btn_sized(
                                "btn-quick-note-create", "square-pen", "快捷记录笔记", self.quick_note_modal.is_some(),
                                palette.icon_muted, is_mini, palette,
                                cx.listener(|this, _, window, cx| this.open_quick_note_modal(window, cx)),
                            ))
                            .when(self.settings_handles.is_some(), |row| {
                                let tip = match update_badge.as_ref() {
                                    Some(u) => format!("设置 (Ctrl+,) · 发现新版 v{}", u.version),
                                    None => "设置 (Ctrl+,)".to_string(),
                                };
                                row.child(
                                    div().relative()
                                        .child(self.render_icon_btn_sized(
                                            "btn-open-settings", "settings", tip, false, palette.icon_muted, is_mini, palette,
                                            cx.listener(|this, _, _, cx| {
                                                if let Some(ref handles) = this.settings_handles {
                                                    handles.open_or_focus(cx);
                                                }
                                            }),
                                        ))
                                        .when(update_badge.is_some(), |w| {
                                            w.child(div().id("hud-update-dot").absolute().top(px(3.)).right(px(3.)).w(px(6.)).h(px(6.)).rounded(px(99.)).bg(palette.accent))
                                        }),
                                )
                            })
                            .child(self.render_icon_btn_sized(
                                "btn-always-on-top", "pin", if is_always_on_top { "取消置顶（失焦自动隐藏）" } else { "置顶固定窗口" }, is_always_on_top,
                                if is_always_on_top { palette.accent } else { palette.icon_muted }, is_mini, palette,
                                cx.listener(|this, _, _, cx| {
                                    let next = !this.shell_host.is_always_on_top();
                                    this.shell_host.set_always_on_top(next);
                                    cx.notify();
                                }),
                            ))
                            .child(self.render_icon_btn_sized(
                                "btn-hide-to-tray", "x", "隐藏到托盘 (Esc)", false, palette.icon_muted, is_mini, palette,
                                cx.listener(|this, _, window, cx| {
                                    this.shell_host.on_hide_window();
                                    this.dispatch_intent(PresenterAction::SetPanelVisible(false), window, cx);
                                }),
                            )),
                    ),
            )
            .child(
                h_flex().w_full().px(px(search_px)).pb(px(search_pb)).items_center().gap(px(search_gap))
                    .child(
                        div().id("hud-search-scope").key_context(HUD_SEARCH_SCOPE_CONTEXT)
                            .flex_1().min_w_0().h(px(ctrl_h)).px(px(if is_mini { 4. } else { 6. })).flex().items_center()
                            .rounded(px(ctrl_r)).bg(palette.input_bg).border_1().border_color(palette.input_border)
                            .child(if is_mini {
                                Input::new(&self.search_input).id("hud-search-input").aria_label("Search clipboard history").appearance(false).bordered(false).cleanable(true).xsmall().w_full()
                            } else {
                                Input::new(&self.search_input).id("hud-search-input").aria_label("Search clipboard history").appearance(false).bordered(false).cleanable(true).small().w_full()
                            }),
                    )
                    .child(
                        div().id("tab-collection").test_support().w(px(ctrl_h)).h(px(ctrl_h)).rounded(px(ctrl_r))
                            .border_1().border_color(if is_collection { palette.favorite_gold } else { palette.input_border })
                            .bg(if is_collection { palette.favorite_soft_bg } else { rgba_alpha(0x000000, 0.0) })
                            .flex().items_center().justify_center().cursor_pointer().tooltip(text_tooltip(if is_collection { "返回历史流 (Tab)" } else { "查看收藏夹 (Tab)" })).hover(|s| s.bg(palette.hover_pill_bg))
                            .on_click(cx.listener(|this, _, window, cx| this.dispatch_intent(PresenterAction::ToggleSurfaceMode, window, cx)))
                            .child(lucide_icon("star", ctrl_icon, if is_collection { palette.favorite_gold } else { palette.icon_muted })),
                    )
                    .when(!self.snapshot.tag_facets.is_empty() || !self.snapshot.active_filter.selected_tags.is_empty(), |row| {
                        let tag_on = self.tag_filter_open || !self.snapshot.active_filter.selected_tags.is_empty();
                        row.child(
                            div().id("btn-tag-filter-menu").test_support().w(px(ctrl_h)).h(px(ctrl_h)).rounded(px(ctrl_r))
                                .border_1().border_color(if tag_on { palette.accent } else { palette.input_border })
                                .bg(if tag_on { palette.accent_soft_bg } else { rgba_alpha(0x000000, 0.0) })
                                .flex().items_center().justify_center().cursor_pointer().tooltip(text_tooltip("按标签筛选")).hover(|s| s.bg(palette.hover_pill_bg))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.tag_filter_open = !this.tag_filter_open;
                                    if this.tag_filter_open { this.type_filter_open = false; }
                                    cx.notify();
                                }))
                                .child(lucide_icon("tag", ctrl_icon - 0.5, if tag_on { palette.accent } else { palette.icon_muted })),
                        )
                    })
                    .child(
                        div().id("btn-type-filter-menu").test_support().w(px(ctrl_h)).h(px(ctrl_h)).rounded(px(ctrl_r))
                            .border_1().border_color(if has_type_filter || self.type_filter_open { palette.accent } else { palette.input_border })
                            .bg(if has_type_filter || self.type_filter_open { palette.accent_soft_bg } else { rgba_alpha(0x000000, 0.0) })
                            .flex().items_center().justify_center().cursor_pointer().tooltip(text_tooltip("按内容类型筛选")).hover(|s| s.bg(palette.hover_pill_bg))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.type_filter_open = !this.type_filter_open;
                                if this.type_filter_open { this.tag_filter_open = false; }
                                cx.notify();
                            }))
                            .child(lucide_icon("layers", ctrl_icon, if has_type_filter || self.type_filter_open { palette.accent } else { palette.icon_muted })),
                    ),
            )
            .when_some(
                extract_trailing_tag_prefix_with_known_tags(
                    &self.snapshot.active_filter.input_query,
                    &self.snapshot.available_tags,
                )
                .map(str::to_lowercase),
                |col, prefix| {
                    let matches: Vec<_> = self.snapshot.tag_facets.iter()
                        .filter(|f| prefix.is_empty() || f.tag.to_lowercase().contains(&prefix))
                        .take(8)
                        .cloned()
                        .collect();
                    if matches.is_empty() { return col; }
                    col.child(
                        h_flex().id("hud-inline-tag-suggest").w_full().px(px(12.)).pb(px(6.)).items_center().gap(px(4.)).overflow_hidden()
                            .child(lucide_icon("tag", 10.5, palette.accent))
                            .children(matches.into_iter().enumerate().map(|(ix, f)| {
                                let tag = f.tag.clone();
                                h_flex().id(("inline-tag-sug", ix)).px(px(7.)).py(px(1.5)).gap(px(3.)).items_center().rounded(px(99.))
                                    .bg(palette.accent_soft_bg).text_size(px(10.5)).text_color(palette.accent).cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                    .on_click(cx.listener(move |t, _, w, cx| {
                                        t.dispatch_intent(PresenterAction::ApplyInlineTagSuggestion { tag: tag.clone() }, w, cx);
                                    }))
                                    .when(f.is_ai_only, |r| r.child(lucide_icon("sparkles", 9.0, palette.accent)))
                                    .child(f.tag)
                                    .child(div().text_size(px(10.5)).text_color(palette.text_tertiary).child(f.count.to_string()))
                            })),
                    )
                },
            )
            .when(
                self.search_focused
                    && self.snapshot.active_filter.input_query.trim().is_empty()
                    && !self.snapshot.active_filter.recent_searches.is_empty(),
                |col| {
                    col.child(
                        h_flex().w_full().px(px(if is_mini { 8. } else { 12. })).pb(px(5.)).items_center().justify_between().gap(px(4.))
                            .child(
                                h_flex().flex_1().min_w_0().items_center().gap(px(4.)).overflow_hidden()
                                    .child(lucide_icon("clock", 10.5, palette.text_tertiary))
                                    .children(self.snapshot.active_filter.recent_searches.iter().take(4).enumerate().map(|(ix, q)| {
                                        let query = q.clone();
                                        let rem = q.clone();
                                        h_flex().id(("recent-search", ix)).px(px(6.)).py(px(1.5)).gap(px(3.)).items_center().rounded(px(99.))
                                            .bg(palette.chip_bg).text_size(px(10.5)).text_color(palette.text_secondary)
                                            .cursor_pointer().hover(|s| s.bg(palette.accent_soft_bg))
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                            .on_click(cx.listener(move |t, _, w, cx| t.dispatch_intent(PresenterAction::SearchImmediate(query.clone()), w, cx)))
                                            .child(q.clone())
                                            .child(
                                                div().id(("recent-search-del", ix)).cursor_pointer()
                                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                                    .on_click(cx.listener(move |t, _, w, cx| {
                                                        cx.stop_propagation();
                                                        t.dispatch_intent(PresenterAction::RemoveRecentSearch(rem.clone()), w, cx);
                                                    }))
                                                    .child(lucide_icon("x", 8.5, palette.text_tertiary)),
                                            )
                                    })),
                            )
                            .child(
                                div().id("btn-clear-recent-searches").flex_shrink_0().px(px(5.)).py(px(1.)).rounded(px(5.))
                                    .text_size(px(10.5)).text_color(palette.text_tertiary).cursor_pointer().hover(|s| s.bg(palette.hover_pill_bg))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                    .on_click(cx.listener(|t, _, w, cx| t.dispatch_intent(PresenterAction::ClearRecentSearches, w, cx)))
                                    .child("清空"),
                            ),
                    )
                },
            )
            .when(self.type_filter_open, |col| col.child(self.render_type_filter_strip(palette, cx)))
            .when(
                (!self.tag_filter_open || self.snapshot.tag_facets.is_empty())
                    && !self.snapshot.active_filter.selected_tags.is_empty(),
                |col| {
                    let match_all = self.snapshot.active_filter.tag_match_all;
                    let multi = self.snapshot.active_filter.selected_tags.len() >= 2;
                    col.child(
                        h_flex().w_full().px(px(12.)).pb(px(6.)).flex_wrap().items_center().gap(px(4.))
                            .when(multi, |r| r.child(
                                div().id("btn-active-tag-mode").px(px(5.)).py(px(1.5)).rounded(px(5.)).bg(palette.chip_bg)
                                    .text_size(px(10.5)).font_semibold().text_color(palette.accent).cursor_pointer()
                                    .on_click(cx.listener(|t, _, w, cx| t.dispatch_intent(PresenterAction::ToggleTagMatchMode, w, cx)))
                                    .child(if match_all { "AND" } else { "OR" }),
                            ))
                            .children(self.snapshot.active_filter.selected_tags.iter().enumerate().map(|(ix, tag)| {
                                let rem = tag.clone();
                                h_flex().id(("active-tag-chip", ix)).px(px(6.)).py(px(1.5)).gap(px(3.)).items_center().rounded(px(99.))
                                    .bg(palette.accent_soft_bg).text_size(px(10.5)).text_color(palette.accent).cursor_pointer()
                                    .on_click(cx.listener(move |t, _, w, cx| t.dispatch_intent(PresenterAction::ToggleTagFilter(rem.clone()), w, cx)))
                                    .child(tag.clone())
                                    .child(lucide_icon("x", 9.0, palette.accent))
                            })),
                    )
                },
            )
            .when(
                self.tag_filter_open && !self.snapshot.tag_facets.is_empty(),
                |col| {
                    col.child(render_tag_filter_panel(
                        &self.snapshot.tag_facets,
                        &self.snapshot.active_filter.selected_tags,
                        self.snapshot.active_filter.tag_match_all,
                        &self.tag_filter_search,
                        palette,
                        cx,
                        |view, ev, window, cx| view.handle_tag_filter_event(ev, window, cx),
                    ))
                },
            )
            .child(div().w_full().h(px(1.)).bg(palette.hairline))
    }

    fn render_type_filter_strip(&self, palette: &MacHudPalette, cx: &mut Context<Self>) -> impl IntoElement {
        let active_type = self.snapshot.active_filter.type_filter;
        let specs = [
            ("filter-type-all", "layout-grid", "全部类型", ContentTypeFilter::All),
            ("filter-type-text", "type", "文本", ContentTypeFilter::Text),
            ("filter-type-image", "image", "图片", ContentTypeFilter::Image),
            ("filter-type-link", "link", "链接", ContentTypeFilter::Link),
            ("filter-type-file", "file", "文件", ContentTypeFilter::File),
            ("filter-type-code", "code", "代码", ContentTypeFilter::Code),
        ];
        h_flex().w_full().px(px(12.)).pb(px(6.)).items_center().gap(px(4.))
            .children(specs.into_iter().map(|(id, icon, tip, filter_val)| {
                let active = active_type == filter_val;
                div().id(id).test_support().w(px(26.)).h(px(24.)).rounded(px(6.))
                    .flex().items_center().justify_center().cursor_pointer().tooltip(text_tooltip(tip))
                    .bg(if active { palette.accent_soft_bg } else { palette.chip_bg })
                    .hover(|s| s.bg(palette.hover_pill_bg))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.type_filter_open = false;
                        this.dispatch_intent(PresenterAction::SetTypeFilter(filter_val), window, cx);
                    }))
                    .child(lucide_icon(icon, 12.5, if active { palette.accent } else { palette.text_secondary }))
            }))
    }

    // Note/QuickNote overlays live in `crate::preview::overlays`.

    // -----------------------------------------------------------------------
    // 2. Seamless Gapless History Stream vs Distinct Collection Card Stream
    // -----------------------------------------------------------------------

    fn render_virtual_stream(
        &self,
        is_compact: bool,
        corner_r: f32,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let card_count = self.snapshot.cards.len();
        if card_count == 0 {
            let has_filters = self.snapshot.active_filter.has_user_applied_filters();
            let err_opt = self.snapshot.last_error.clone();
            let empty_msg = if err_opt.is_some() {
                "加载记录失败"
            } else if has_filters {
                "无匹配记录"
            } else if self.snapshot.surface_mode == SurfaceMode::Collection {
                "收藏夹暂无条目"
            } else {
                "暂无剪贴板记录"
            };
            return v_flex()
                .id("hud-empty-state")
                .role(Role::Status)
                .test_support()
                .aria_label(empty_msg)
                .size_full()
                .rounded_b(px(corner_r))
                .items_center()
                .justify_center()
                .gap(px(8.))
                .child(lucide_icon(if has_filters { "search-x" } else { "inbox" }, 22.0, palette.text_tertiary))
                .child(div().text_size(px(13.)).text_color(palette.text_tertiary).child(empty_msg))
                .when_some(err_opt, |col, err| col.child(div().px(px(20.)).text_size(px(12.)).text_color(palette.danger_fg).child(err)))
                .when(has_filters, |col| {
                    col.child(
                        div().id("btn-empty-clear-filters").px(px(12.)).py(px(5.)).rounded(px(99.))
                            .bg(palette.accent_soft_bg).text_size(px(12.)).text_color(palette.accent).cursor_pointer()
                            .on_click(cx.listener(|t, _, w, cx| t.dispatch_intent(PresenterAction::ClearActiveFilters, w, cx)))
                            .child("清除全部筛选"),
                    )
                })
                .into_any_element();
        }

        let is_collection = self.snapshot.surface_mode == SurfaceMode::Collection;
        let picker_id = self.color_picker_item_id.as_deref();
        let item_sizes: Rc<Vec<_>> = Rc::new(
            self.snapshot
                .cards
                .iter()
                .map(|c| {
                    let h = estimate_row_height_px(c, is_collection, picker_id == Some(c.id.as_str()));
                    size(px(340.), px(h))
                })
                .collect(),
        );
        let entity = cx.entity();

        div()
            .size_full()
            .pb(px(3.))
            .rounded_b(px(corner_r))
            .overflow_hidden()
            .child(
                v_virtual_list(
                    entity,
                    "hud-card-virtual-list",
                    item_sizes,
                    move |view, visible_range: Range<usize>, window, cx| {
                        // Infinite scroll: automatically fetch next page near bottom with zero button clutter
                        view.maybe_trigger_auto_load_more(visible_range.end, window, cx);
                        // Track scroll depth to reveal floating Back-to-Top (`↑`) button
                        let past_top = visible_range.start >= 4;
                        if past_top != view.scrolled_past_top {
                            view.scrolled_past_top = past_top;
                            cx.notify();
                        }
                        let pal = MacHudPalette::resolve(cx.theme().is_dark(), view.glass_opacity);
                        let is_coll = view.snapshot.surface_mode == SurfaceMode::Collection;
                        let mut rows = Vec::with_capacity(visible_range.len());
                        for ix in visible_range {
                            if let Some(card) = view.snapshot.cards.get(ix).cloned() {
                                if is_coll {
                                    rows.push(view.render_collection_card(ix, &card, &pal, cx));
                                } else {
                                    rows.push(view.render_history_row(ix, &card, is_compact, &pal, cx));
                                }
                            }
                        }
                        rows
                    },
                )
                .track_scroll(&self.scroll_handle),
            )
            .into_any_element()
    }

    /// 1:1 gapless history stream row matching screenshots #1, #3, #4, #5 (hover pill, full-width image banner, card tint).
    fn render_history_row(
        &self, ix: usize, card: &CardViewModel, is_compact: bool, palette: &MacHudPalette, cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let (id_fav, id_sel, id_chk, id_paste, id_col, id_rev, id_open) = (
            card.id.clone(), card.id.clone(), card.id.clone(), card.id.clone(), card.id.clone(), card.id.clone(), card.id.clone(),
        );
        let color_picker_open = self.color_picker_item_id.as_deref() == Some(card.id.as_str());
        let row_height = estimate_row_height_px(card, false, color_picker_open);
        let type_icon = MacHudPalette::type_icon_name(&card.item_type, card.code_language.as_deref());
        let group_name = SharedString::from(format!("hud-row-group-{ix}"));
        let is_image_row = card.item_type == "image" && card.thumbnail_path.is_some();
        let can_reveal = card.item_type == "image" || card.item_type == "file";
        let can_open = card.item_type == "link" || card.item_type == "file";
        let snippet_line = collapse_whitespace_snippet(&card.snippet, 76);
        let has_extra = card.user_note.is_some() || !card.tags.is_empty() || (!is_image_row && !card.quick_entities.is_empty());
        let custom_tint = palette.card_bg_tint(card.card_background.as_deref());
        let card_for_ctx = card.clone();
        let bg = if card.is_selected { palette.row_selected_bg } else if let Some(t) = custom_tint { t } else if card.is_collection_favorite { palette.favorite_row_bg } else if card.is_focused { palette.row_focused_bg } else { rgba_alpha(0x000000, 0.0) };
        let row_border = if card.is_collection_favorite && custom_tint.is_none() { palette.favorite_row_border } else { palette.hairline };
        let headline = card.ai_title.as_deref()
            .or_else(|| card.link_summary.as_ref().map(|l| l.domain.as_str()))
            .or_else(|| card.file_summary.as_ref().map(|f| f.primary_name.as_str()))
            .unwrap_or(if is_image_row { "[图片]" } else { card.snippet.as_str() });

        let mut pill = h_flex().flex_shrink_0().h(px(23.)).px(px(2.5)).items_center().gap(px(1.5)).rounded(px(9.)).bg(palette.drawer_bg).border_1().border_color(palette.input_border);
        pill = pill.child(self.render_hover_pill_btn(("btn-card-paste", ix), "clipboard-paste", "快速粘贴", false, palette.icon_muted, palette, cx.listener(move |t, _, w, cx| {
            cx.stop_propagation();
            t.dispatch_intent(PresenterAction::QuickPasteById { item_id: id_paste.clone(), plain_text_only: false }, w, cx);
        })));
        if can_open {
            pill = pill.child(self.render_hover_pill_btn(("btn-card-open", ix), "external-link", if card.item_type == "link" { "打开链接" } else { "打开文件" }, false, palette.icon_muted, palette, cx.listener(move |t, _, w, cx| {
                cx.stop_propagation();
                t.dispatch_intent(PresenterAction::OpenItemTarget { item_id: id_open.clone() }, w, cx);
            })));
        }
        if can_reveal {
            pill = pill.child(self.render_hover_pill_btn(("btn-card-reveal", ix), "folder-open", "在文件夹中显示", false, palette.icon_muted, palette, cx.listener(move |t, _, w, cx| {
                cx.stop_propagation();
                t.dispatch_intent(PresenterAction::RevealItemInFolder { item_id: id_rev.clone() }, w, cx);
            })));
        }
        pill = pill
            .child(self.render_hover_pill_btn(("btn-card-color", ix), "palette", "设置卡片颜色", color_picker_open || custom_tint.is_some(), if color_picker_open { palette.accent } else { palette.icon_muted }, palette, cx.listener(move |t, _, _, cx| {
                cx.stop_propagation();
                t.color_picker_item_id = if t.color_picker_item_id.as_deref() == Some(id_col.as_str()) { None } else { Some(id_col.clone()) };
                cx.notify();
            })))
            .child(self.render_hover_pill_btn(("btn-card-fav", ix), "star", if card.is_collection_favorite { "取消收藏" } else { "加入收藏" }, card.is_collection_favorite, if card.is_collection_favorite { palette.favorite_gold } else { palette.icon_muted }, palette, cx.listener(move |t, _, w, cx| {
                cx.stop_propagation();
                t.dispatch_intent(PresenterAction::ToggleCollectionFavorite { item_id: Some(id_fav.clone()) }, w, cx);
            })));

        let card_id_for_select = id_sel;
        v_flex()
            .id(("hud-card", ix))
            .group(group_name.clone())
            .test_support()
            .aria_label(SharedString::from(headline.to_string()))
            .w_full()
            .h(px(row_height))
            .px(px(14.))
            .py(px(7.))
            .gap(px(5.))
            .bg(bg)
            .border_b_1()
            .border_color(row_border)
            .cursor_pointer()
            .hover(move |s| s.bg(custom_tint.unwrap_or(if card.is_collection_favorite { palette.favorite_row_bg } else { palette.row_hover_bg })))
            .overflow_hidden()
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                this.color_picker_item_id = None;
                this.type_filter_open = false;
                this.tag_filter_open = false;
                this.focus_root(window, cx);
                if this.snapshot.focused_index != Some(ix) {
                    this.dispatch_intent(PresenterAction::FocusIndex(ix), window, cx);
                }
                let is_sel = this.snapshot.selected_ids.contains(&card_for_ctx.id);
                let tfs = quick_transforms_for_card(&card_for_ctx, &this.snapshot.language);
                this.context_menu = Some(CardContextMenuState::from_card(ix, &card_for_ctx, is_sel, tfs, ev.position));
                cx.notify();
            }))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.focus_root(window, cx);
                if event.modifiers().shift {
                    this.dispatch_intent(PresenterAction::SelectRangeTo { item_id: card_id_for_select.clone() }, window, cx);
                } else if event.modifiers().control || event.modifiers().alt {
                    this.dispatch_intent(PresenterAction::ToggleSelectItem(card_id_for_select.clone()), window, cx);
                } else if event.click_count() >= 2 {
                    this.dispatch_intent(PresenterAction::QuickPasteById { item_id: card_id_for_select.clone(), plain_text_only: false }, window, cx);
                } else if !this.snapshot.selected_ids.is_empty() {
                    this.dispatch_intent(PresenterAction::ToggleSelectItem(card_id_for_select.clone()), window, cx);
                } else {
                    this.preview_drawer_open = true;
                    this.dispatch_intent(PresenterAction::FocusIndex(ix), window, cx);
                }
            }))
            .child(
                // Header row: Left [select/queue badge + icon + time + fav star], Right (hover): [· sourceApp + bordered icon pill]
                h_flex()
                    .w_full()
                    .min_w_0()
                    .h(px(22.))
                    .items_center()
                    .justify_between()
                    .gap(px(4.))
                    .child(
                        h_flex()
                            .min_w_0()
                            .items_center()
                            .gap(px(5.))
                            .overflow_hidden()
                            .when(!self.snapshot.selected_ids.is_empty(), |row| {
                                row.child(
                                    div()
                                        .id(("card-select-chk", ix))
                                        .flex_shrink_0().w(px(16.)).h(px(16.)).rounded(px(4.))
                                        .border_1().border_color(if card.is_selected { palette.accent } else { palette.input_border })
                                        .bg(if card.is_selected { palette.accent } else { rgba_alpha(0x000000, 0.0) })
                                        .flex().items_center().justify_center().cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                        .on_click(cx.listener(move |t, _, w, cx| {
                                            cx.stop_propagation();
                                            t.dispatch_intent(PresenterAction::ToggleSelectItem(id_chk.clone()), w, cx);
                                        }))
                                        .child(if let Some(q) = card.queue_badge {
                                            div().text_size(px(10.5)).font_semibold().text_color(palette.text_on_accent).child(q.to_string()).into_any_element()
                                        } else if card.is_selected {
                                            lucide_icon("check", 10.0, palette.text_on_accent).into_any_element()
                                        } else {
                                            div().into_any_element()
                                        }),
                                )
                            })
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .w(px(18.))
                                    .h(px(18.))
                                    .rounded(px(99.))
                                    .bg(palette.icon_circle_bg)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(lucide_icon(type_icon, 10.0, palette.text_tertiary)),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(12.))
                                    .text_color(palette.text_tertiary)
                                    .child(card.time_label.clone()),
                            )
                            .when(card.is_collection_favorite, |row| {
                                row.child(lucide_icon("star", 10.0, palette.favorite_gold))
                            }),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(px(5.))
                            .opacity(if color_picker_open { 1.0 } else { 0.0 })
                            .group_hover(group_name, |s| s.opacity(1.0))
                            .when(
                                !card.source_app.is_empty()
                                    && !(is_compact && (can_open || can_reveal)),
                                |row| {
                                    row.child(
                                        div()
                                            .max_w(px(if is_compact { 58. } else { 96. }))
                                            .truncate()
                                            .text_size(px(12.))
                                            .text_color(palette.text_tertiary)
                                            .child(format!("· {}", card.source_app)),
                                    )
                                },
                            )
                            .child(pill),
                    ),
            )
            .when(color_picker_open, |col| {
                col.child(self.render_card_color_strip(
                    ix,
                    &card.id,
                    card.card_background.as_deref(),
                    palette,
                    cx,
                ))
            })
            .child(if let Some(thumb_path) = card.thumbnail_path.as_deref().filter(|_| is_image_row) {
                self.render_card_thumbnail(ix, thumb_path, palette)
            } else {
                let body_px = if is_compact { 12.0 } else { 13.0 };
                render_rich_card_body(card, &snippet_line, body_px, palette, cx)
            })
            .when(has_extra, |col| {
                let mut quick_btns = Vec::new();
                for (e_ix, entity) in card.quick_entities.iter().take(1).enumerate() {
                    quick_btns.push(self.render_quick_entity_button(
                        ("card-entity", ix * 10 + e_ix),
                        entity,
                        true,
                        palette,
                        cx,
                    ));
                }
                let card_id_for_note = card.id.clone();
                col.child(
                    h_flex()
                        .w_full()
                        .h(px(19.))
                        .items_center()
                        .gap(px(4.))
                        .overflow_hidden()
                        .when_some(card.user_note.clone(), |row, note| {
                            row.child(
                                div()
                                    .id(("card-note-pill", ix))
                                    .px(px(6.)).py(px(1.)).rounded(px(99.))
                                    .bg(palette.accent_soft_bg).text_size(px(10.5)).text_color(palette.accent)
                                    .cursor_pointer().flex_shrink_0()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                    .on_click(cx.listener(move |t, _, w, cx| {
                                        cx.stop_propagation();
                                        t.dispatch_intent(PresenterAction::OpenQuickNoteById { item_id: card_id_for_note.clone() }, w, cx);
                                    }))
                                    .child(note),
                            )
                        })
                        .children(card.tags.iter().take(2).enumerate().map(|(t_ix, raw_tag)| {
                            let (label, is_ai) = parse_display_tag(raw_tag);
                            let tag_val = label.to_string();
                            h_flex()
                                .id(("card-tag-pill", ix * 10 + t_ix))
                                .px(px(5.)).py(px(1.)).gap(px(2.5)).items_center().rounded(px(99.))
                                .bg(if is_ai { palette.input_bg } else { palette.chip_bg })
                                .border_1().border_color(if is_ai { palette.hairline } else { palette.chip_bg })
                                .text_size(px(10.5)).text_color(palette.text_secondary)
                                .cursor_pointer().flex_shrink_0().hover(|s| s.bg(palette.accent_soft_bg))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(move |t, _, w, cx| {
                                    cx.stop_propagation();
                                    t.dispatch_intent(PresenterAction::ToggleTagFilter(tag_val.clone()), w, cx);
                                }))
                                .when(is_ai, |r| r.child(lucide_icon("sparkles", 8.5, palette.text_tertiary)))
                                .child(label.to_string())
                        }))
                        .when(card.tags.len() > 2, |row| {
                            row.child(div().px(px(4.)).py(px(1.)).rounded(px(99.)).bg(palette.chip_bg).text_size(px(10.5)).text_color(palette.text_tertiary).child(format!("+{}", card.tags.len() - 2)))
                        })
                        .children(quick_btns),
                )
            })
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_hover_pill_btn(
        &self, id: impl Into<ElementId>, icon: &'static str, tip: &'static str, active: bool, color: Hsla, palette: &MacHudPalette,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> gpui_kit::AnyElement {
        div().id(id).test_support().w(px(19.)).h(px(19.)).rounded(px(7.)).border_1()
            .border_color(if active { palette.accent } else { palette.hairline })
            .bg(if active { palette.accent_soft_bg } else { palette.drawer_bg })
            .flex().items_center().justify_center().cursor_pointer().tooltip(text_tooltip(tip)).hover(|s| s.bg(palette.hover_pill_bg))
            .on_click(on_click).child(lucide_icon(icon, 10.5, color)).into_any_element()
    }

    /// Distinct Collection card layout (soft bordered rounded cards with tags, tint & true 2-line preview).
    fn render_collection_card(
        &self,
        ix: usize,
        card: &CardViewModel,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let (card_id_for_fav, card_id_for_coll_paste, card_id_for_chk, card_id_for_color, card_id_for_note, card_id_for_quick, card_id_for_open, card_id_for_rev) = (
            card.id.clone(), card.id.clone(), card.id.clone(), card.id.clone(),
            card.id.clone(), card.id.clone(), card.id.clone(), card.id.clone(),
        );
        let type_icon =
            MacHudPalette::type_icon_name(&card.item_type, card.code_language.as_deref());
        let is_image = card.item_type == "image" && card.thumbnail_path.is_some();
        let can_open = card.item_type == "link" || card.item_type == "file";
        let can_reveal = card.item_type == "image" || card.item_type == "file";
        let text_body = if is_image {
            card.image_ocr_preview.as_deref().unwrap_or("")
        } else {
            card.snippet.as_str()
        };
        let two_line = collapse_whitespace_snippet(text_body, 96);
        let card_bg = palette
            .card_bg_tint(card.card_background.as_deref())
            .unwrap_or(if card.is_focused { palette.row_focused_bg } else { palette.collection_card_bg });
        let card_for_ctx = card.clone();
        let color_picker_open = self.color_picker_item_id.as_deref() == Some(card.id.as_str());
        let group_name = SharedString::from(format!("coll-card-group-{ix}"));
        let fav_color = if card.is_collection_favorite { palette.favorite_gold } else { palette.icon_muted };
        div()
            .id(("hud-card", ix)).group(group_name.clone()).test_support()
            .aria_label(SharedString::from(if two_line.is_empty() { "[图片]".to_string() } else { two_line.clone() }))
            .w_full().h(px(COLLECTION_CARD_HEIGHT_PX + if color_picker_open { COLOR_PICKER_STRIP_PX } else { 0.0 })).px(px(10.)).py(px(4.))
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                this.type_filter_open = false;
                this.tag_filter_open = false;
                this.focus_root(window, cx);
                if this.snapshot.focused_index != Some(ix) {
                    this.dispatch_intent(PresenterAction::FocusIndex(ix), window, cx);
                }
                let is_sel = this.snapshot.selected_ids.contains(&card_for_ctx.id);
                let tfs = quick_transforms_for_card(&card_for_ctx, &this.snapshot.language);
                this.context_menu = Some(CardContextMenuState::from_card(ix, &card_for_ctx, is_sel, tfs, ev.position));
                cx.notify();
            }))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.focus_root(window, cx);
                if event.modifiers().shift {
                    this.dispatch_intent(PresenterAction::SelectRangeTo { item_id: card_id_for_coll_paste.clone() }, window, cx);
                } else if event.modifiers().control || event.modifiers().alt {
                    this.dispatch_intent(PresenterAction::ToggleSelectItem(card_id_for_coll_paste.clone()), window, cx);
                } else if event.click_count() >= 2 {
                    this.dispatch_intent(PresenterAction::QuickPasteById { item_id: card_id_for_coll_paste.clone(), plain_text_only: false }, window, cx);
                } else if !this.snapshot.selected_ids.is_empty() {
                    this.dispatch_intent(PresenterAction::ToggleSelectItem(card_id_for_coll_paste.clone()), window, cx);
                } else {
                    this.preview_drawer_open = true;
                    this.dispatch_intent(PresenterAction::FocusIndex(ix), window, cx);
                }
            }))
            .child(
                v_flex().size_full().px(px(10.)).py(px(8.)).gap(px(5.)).rounded(px(10.))
                    .bg(if card.is_selected { palette.row_selected_bg } else { card_bg }).border_1()
                    .border_color(if card.is_selected || card.is_focused { palette.accent } else { palette.collection_card_border })
                    .shadow(palette.collection_card_shadows()).cursor_pointer().overflow_hidden()
                    .child(
                        h_flex().w_full().items_center().justify_between().gap(px(4.))
                            .child(
                                h_flex().min_w_0().items_center().gap(px(5.)).overflow_hidden()
                                    .when(!self.snapshot.selected_ids.is_empty(), |row| {
                                        row.child(
                                            div()
                                                .id(("coll-select-chk", ix))
                                                .flex_shrink_0().w(px(16.)).h(px(16.)).rounded(px(4.))
                                                .border_1().border_color(if card.is_selected { palette.accent } else { palette.input_border })
                                                .bg(if card.is_selected { palette.accent } else { rgba_alpha(0x000000, 0.0) })
                                                .flex().items_center().justify_center().cursor_pointer()
                                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                                .on_click(cx.listener(move |t, _, w, cx| {
                                                    cx.stop_propagation();
                                                    t.dispatch_intent(PresenterAction::ToggleSelectItem(card_id_for_chk.clone()), w, cx);
                                                }))
                                                .child(if let Some(q) = card.queue_badge {
                                                    div().text_size(px(10.5)).font_semibold().text_color(palette.text_on_accent).child(q.to_string()).into_any_element()
                                                } else if card.is_selected {
                                                    lucide_icon("check", 10.0, palette.text_on_accent).into_any_element()
                                                } else {
                                                    div().into_any_element()
                                                }),
                                        )
                                    })
                                    .child(lucide_icon(type_icon, 11.0, fav_color))
                                    .child(div().flex_shrink_0().text_size(px(12.)).text_color(palette.text_tertiary).child(card.time_label.clone()))
                                    .when_some(card.user_note.clone(), |r, note| {
                                        r.child(
                                            div().id(("coll-note-pill", ix)).max_w(px(90.)).truncate().px(px(5.)).py(px(1.)).rounded(px(99.))
                                                .bg(palette.accent_soft_bg).text_size(px(10.5)).text_color(palette.accent).cursor_pointer()
                                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                                .on_click(cx.listener(move |t, _, w, cx| {
                                                    cx.stop_propagation();
                                                    t.dispatch_intent(PresenterAction::OpenQuickNoteById { item_id: card_id_for_note.clone() }, w, cx);
                                                }))
                                                .child(note),
                                        )
                                    })
                                    .children(card.tags.iter().take(2).enumerate().map(|(t_ix, raw_t)| {
                                        let (lbl, is_ai) = parse_display_tag(raw_t);
                                        let tv = lbl.to_string();
                                        h_flex().id(("coll-tag", ix * 10 + t_ix)).px(px(5.)).py(px(1.)).gap(px(2.)).items_center().rounded(px(99.)).bg(palette.chip_bg)
                                            .text_size(px(10.5)).text_color(palette.text_secondary).cursor_pointer().flex_shrink_0()
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                            .on_click(cx.listener(move |t, _, w, cx| { cx.stop_propagation(); t.dispatch_intent(PresenterAction::ToggleTagFilter(tv.clone()), w, cx); }))
                                            .when(is_ai, |r| r.child(lucide_icon("sparkles", 8.5, palette.text_tertiary)))
                                            .child(lbl.to_string())
                                    }))
                                    .when(card.tags.len() > 2, |r| r.child(div().px(px(4.)).py(px(1.)).rounded(px(99.)).bg(palette.chip_bg).text_size(px(10.5)).text_color(palette.text_tertiary).child(format!("+{}", card.tags.len() - 2)))),
                            )
                            .child(
                                h_flex().flex_shrink_0().items_center().gap(px(3.))
                                    .when(!card.source_app.is_empty(), |r| {
                                        r.child(div().max_w(px(58.)).truncate().opacity(0.0).group_hover(group_name.clone(), |s| s.opacity(1.0)).text_size(px(10.5)).text_color(palette.text_tertiary).child(format!("· {}", card.source_app)))
                                    })
                                    .child(
                                        h_flex().items_center().gap(px(2.)).opacity(if color_picker_open { 1.0 } else { 0.0 }).group_hover(group_name, |s| s.opacity(1.0))
                                            .child(self.render_hover_pill_btn(("btn-coll-paste", ix), "clipboard-paste", "快速粘贴", false, palette.icon_muted, palette, cx.listener(move |t, _, w, cx| {
                                                cx.stop_propagation();
                                                t.dispatch_intent(PresenterAction::QuickPasteById { item_id: card_id_for_quick.clone(), plain_text_only: false }, w, cx);
                                            })))
                                            .when(can_open, |r| {
                                                r.child(self.render_hover_pill_btn(("btn-coll-open", ix), "external-link", if card.item_type == "link" { "打开链接" } else { "打开文件" }, false, palette.icon_muted, palette, cx.listener(move |t, _, w, cx| {
                                                    cx.stop_propagation();
                                                    t.dispatch_intent(PresenterAction::OpenItemTarget { item_id: card_id_for_open.clone() }, w, cx);
                                                })))
                                            })
                                            .when(can_reveal, |r| {
                                                r.child(self.render_hover_pill_btn(("btn-coll-rev", ix), "folder-open", "在文件夹中显示", false, palette.icon_muted, palette, cx.listener(move |t, _, w, cx| {
                                                    cx.stop_propagation();
                                                    t.dispatch_intent(PresenterAction::RevealItemInFolder { item_id: card_id_for_rev.clone() }, w, cx);
                                                })))
                                            })
                                            .child(self.render_hover_pill_btn(("btn-coll-color", ix), "palette", "设置卡片颜色", color_picker_open, if color_picker_open { palette.accent } else { palette.icon_muted }, palette, cx.listener(move |t, _, _, cx| {
                                                cx.stop_propagation();
                                                t.color_picker_item_id = if t.color_picker_item_id.as_deref() == Some(card_id_for_color.as_str()) { None } else { Some(card_id_for_color.clone()) };
                                                cx.notify();
                                            }))),
                                    )
                                    .child(
                                        div().id(("btn-card-fav", ix)).test_support().cursor_pointer().tooltip(text_tooltip(if card.is_collection_favorite { "取消收藏" } else { "恢复收藏" }))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                cx.stop_propagation();
                                                this.dispatch_intent(PresenterAction::ToggleCollectionFavorite { item_id: Some(card_id_for_fav.clone()) }, window, cx);
                                            }))
                                            .child(lucide_icon("star", 11.5, fav_color)),
                                    ),
                            ),
                    )
                    .when(color_picker_open, |col| col.child(self.render_card_color_strip(ix, &card.id, card.card_background.as_deref(), palette, cx)))
                    .child(if let Some(thumb) = card.thumbnail_path.as_deref().filter(|_| card.item_type == "image") {
                        h_flex().flex_1().w_full().min_w_0().gap(px(8.)).items_center().overflow_hidden()
                            .child(
                                div().w(px(56.)).h(px(46.)).rounded(px(6.)).bg(palette.input_bg).overflow_hidden().flex_shrink_0()
                                    .when(self.snapshot.is_panel_visible, |el| {
                                        el.child(img(PathBuf::from(thumb)).image_cache(&self.image_cache).id(("coll-thumb", ix)).size_full().object_fit(ObjectFit::Cover))
                                    }),
                            )
                            .when(!two_line.is_empty(), |r| r.child(div().flex_1().min_w_0().max_h(px(36.)).overflow_hidden().text_size(px(12.)).line_height(px(18.)).text_color(palette.text_secondary).child(two_line)))
                            .into_any_element()
                    } else if card.link_summary.is_some() || card.file_summary.is_some() {
                        render_rich_card_body(card, &two_line, 12.5, palette, cx)
                    } else {
                        let is_code = card.code_language.is_some();
                        h_flex().flex_1().w_full().min_w_0().items_start().gap(px(6.)).overflow_hidden()
                            .when_some(card.color_swatch.as_ref(), |row, swatch| row.child(render_swatch_chip(swatch, cx)))
                            .child(
                                div().flex_1().min_w_0().max_h(px(36.)).overflow_hidden().text_size(px(12.5)).line_height(px(18.))
                                    .when(is_code, |d| d.font_family("Consolas"))
                                    .text_color(if two_line.is_empty() { palette.text_tertiary } else { palette.text_primary })
                                    .child(if two_line.is_empty() { "（空白记录）".to_string() } else { two_line }),
                            )
                            .when_some(card.code_language.clone(), |r, lang| {
                                r.child(div().flex_shrink_0().px(px(4.5)).py(px(0.5)).rounded(px(99.)).bg(palette.chip_bg).text_size(px(10.5)).text_color(palette.text_tertiary).child(lang.to_uppercase()))
                            })
                            .into_any_element()
                    }),
            )
            .into_any_element()
    }

    pub(crate) fn render_quick_entity_button(
        &self,
        id: (&'static str, usize),
        entity: &QuickEntity,
        compact: bool,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let icon = match entity.kind {
            QuickEntityKind::VerificationCode => "key-round",
            QuickEntityKind::MeetingId => "video",
            QuickEntityKind::Url => "link",
            QuickEntityKind::Email => "mail",
        };
        let is_otp = entity.kind == QuickEntityKind::VerificationCode;
        let display_text = if !compact && entity.kind == QuickEntityKind::Url {
            entity
                .value
                .strip_prefix("https://")
                .or_else(|| entity.value.strip_prefix("http://"))
                .unwrap_or(&entity.label)
                .to_string()
        } else {
            entity.label.clone()
        };
        let value_to_paste = entity.value.clone();
        let pill_bg = if is_otp { palette.accent_soft_bg } else { palette.chip_bg };
        let pill_fg = if is_otp { palette.accent } else { palette.text_secondary };
        let icon_fg = if is_otp { palette.accent } else { palette.icon_muted };
        let hover_bg = if is_otp { palette.hover_pill_bg } else { palette.accent_soft_bg };
        h_flex()
            .id(id)
            .test_support()
            .max_w(px(if compact { 184. } else { 280. }))
            .px(px(7.))
            .py(px(1.))
            .gap(px(3.5))
            .items_center()
            .rounded(px(99.))
            .bg(pill_bg)
            .border_1()
            .border_color(if is_otp { palette.accent_soft_bg } else { palette.hairline })
            .text_size(px(10.5))
            .text_color(pill_fg)
            .overflow_hidden()
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.dispatch_intent(
                    PresenterAction::PasteQuickEntity {
                        value: value_to_paste.clone(),
                    },
                    window,
                    cx,
                );
            }))
            .child(lucide_icon(icon, 9.5, icon_fg))
            .child(div().min_w_0().truncate().child(display_text))
            .into_any_element()
    }

    // 3. Indented Preview Drawer lives in `crate::preview` (`src/preview/mod.rs`).

    fn render_hidden_status_beacon(&self) -> impl IntoElement {
        let status_label = SharedString::from(format!(
            "{:?}|cards={}|selected={}|density={:?}",
            self.snapshot.surface_mode, self.snapshot.cards.len(), self.snapshot.selected_ids.len(), self.snapshot.density
        ));
        div().id("hud-status-summary").role(Role::Status).test_support().aria_label(status_label).h(px(0.)).overflow_hidden()
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_icon_btn_sized(
        &self,
        id: impl Into<ElementId>,
        icon: &'static str,
        tip: impl Into<String>,
        active: bool,
        icon_color: Hsla,
        compact: bool,
        palette: &MacHudPalette,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> gpui_kit::AnyElement {
        let (box_px, r_px, icon_px) = if compact { (22.0, 6.0, 11.5) } else { (26.0, 8.0, 13.0) };
        div().id(id).test_support().w(px(box_px)).h(px(box_px)).rounded(px(r_px)).flex().items_center().justify_center().cursor_pointer()
            .tooltip(text_tooltip(tip))
            .when(active, |el| el.bg(palette.accent_soft_bg)).hover(|s| s.bg(palette.hover_pill_bg))
            .on_click(on_click).child(lucide_icon(icon, icon_px, icon_color)).into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_icon_btn_tip(
        &self,
        id: impl Into<ElementId>,
        icon: &'static str,
        tip: impl Into<String>,
        active: bool,
        icon_color: Hsla,
        palette: &MacHudPalette,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> gpui_kit::AnyElement {
        self.render_icon_btn_sized(id, icon, tip, active, icon_color, false, palette, on_click)
    }
}

impl Render for QollectHudView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = MacHudPalette::resolve(cx.theme().is_dark(), self.glass_opacity);
        let vp_w = f32::from(window.viewport_size().width);
        let is_compact = if vp_w > 0.0 {
            vp_w < COMPACT_WIDTH_THRESHOLD_PX
        } else {
            self.snapshot.density == WindowDensity::Mini
        };
        let show_drawer = self.preview_drawer_open && self.snapshot.preview.is_some();
        let os_r = qollect_host::hud_window_corner_radius_px();
        let corner_r = if is_compact { os_r.min(10.0) } else { os_r };
        let drawer_top = if is_compact { 28.0 } else { 34.0 };
        let drawer_indent = if is_compact { 28.0 } else { 58.0 };

        v_flex()
            .id("qollect-hud-root")
            .key_context(HUD_KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .rounded(px(corner_r))
            .border_1()
            .border_color(palette.window_border)
            .overflow_hidden()
            .bg(palette.window_bg)
            .text_color(palette.text_primary)
            .on_action(cx.listener(|t, _: &HudMoveDown, w, cx| { if !t.has_active_modal() { t.dispatch_intent(PresenterAction::MoveFocusDown, w, cx); } }))
            .on_action(cx.listener(|t, _: &HudMoveUp, w, cx| { if !t.has_active_modal() { t.dispatch_intent(PresenterAction::MoveFocusUp, w, cx); } }))
            .on_action(cx.listener(|t, _: &HudConfirmPaste, w, cx| { if !t.has_active_modal() { t.dispatch_intent(PresenterAction::ConfirmPaste { plain_text_only: false }, w, cx); } }))
            .on_action(cx.listener(|t, _: &HudConfirmPlainPaste, w, cx| { if !t.has_active_modal() { t.dispatch_intent(PresenterAction::ConfirmPaste { plain_text_only: true }, w, cx); } }))
            .on_action(cx.listener(|t, _: &HudCopyOnly, w, cx| { if !t.has_active_modal() { t.dispatch_intent(PresenterAction::CopyFocusedOrSelected, w, cx); } }))
            .on_action(cx.listener(|t, _: &HudOpenSettings, _, cx| {
                if !t.has_active_modal() {
                    if let Some(ref handles) = t.settings_handles { handles.open_or_focus(cx); }
                }
            }))
            .on_action(cx.listener(|t, _: &HudToggleShortcutHelp, w, cx| {
                if t.shortcut_help_open {
                    t.shortcut_help_open = false;
                    t.focus_root(w, cx);
                } else if !t.has_active_modal() {
                    t.shortcut_help_open = true;
                }
                cx.notify();
            }))
            .on_action(cx.listener(|t, _: &HudToggleSurface, w, cx| {
                if t.has_active_modal() { return; }
                let q = t.snapshot.active_filter.input_query.clone();
                if t.search_focused && !q.trim().is_empty() {
                    if let Some(prefix) = extract_trailing_tag_prefix_with_known_tags(
                        &q,
                        &t.snapshot.available_tags,
                    )
                    .map(str::to_lowercase)
                    {
                        if let Some(first_tag) = t.snapshot.tag_facets.iter()
                            .find(|f| prefix.is_empty() || f.tag.to_lowercase().contains(&prefix))
                            .map(|f| f.tag.clone())
                        {
                            t.dispatch_intent(PresenterAction::ApplyInlineTagSuggestion { tag: first_tag }, w, cx);
                        }
                    }
                    return;
                }
                t.dispatch_intent(PresenterAction::ToggleSurfaceMode, w, cx);
            }))
            .on_action(cx.listener(|t, _: &HudFocusSearch, w, cx| { if !t.has_active_modal() { t.dispatch_intent(PresenterAction::FocusSearchInput, w, cx); } }))
            .on_action(cx.listener(|t, _: &HudSmartEscape, w, cx| {
                if t.has_active_modal() || t.color_picker_item_id.is_some() {
                    t.close_overlay(w, cx);
                } else if t.type_filter_open || t.tag_filter_open || t.more_actions_open {
                    t.type_filter_open = false;
                    t.tag_filter_open = false;
                    t.more_actions_open = false;
                    t.focus_root(w, cx);
                    cx.notify();
                } else if t.preview_drawer_open {
                    t.preview_drawer_open = false;
                    t.focus_root(w, cx);
                    cx.notify();
                } else {
                    t.dispatch_intent(PresenterAction::HandleEscape, w, cx);
                }
            }))
            .on_action(cx.listener(|t, _: &HudSaveQuickNote, w, cx| t.submit_quick_note_modal(w, cx)))
            .on_action(cx.listener(|t, _: &HudSelectAllCards, w, cx| { if !t.has_active_modal() { t.dispatch_intent(PresenterAction::SelectAllVisible, w, cx); } }))
            .on_action(cx.listener(|t, _: &HudCycleQueueMode, w, cx| { if !t.has_active_modal() { t.dispatch_intent(PresenterAction::CyclePasteQueueMode, w, cx); } }))
            .on_action(cx.listener(|t, _: &HudConfirmMergePaste, w, cx| { if !t.has_active_modal() { t.dispatch_intent(PresenterAction::ConfirmMergeSelectedPaste { separator: None }, w, cx); } }))
            .on_action(cx.listener(|t, _: &HudToggleFavorite, w, cx| { if !t.has_active_modal() { t.dispatch_intent(PresenterAction::ToggleCollectionFavorite { item_id: None }, w, cx); } }))
            .on_action(cx.listener(|t, _: &HudDeleteCard, w, cx| { if !t.has_active_modal() { t.arm_or_confirm_delete(None, false, w, cx); } }))
            .on_action(cx.listener(|t, _: &HudQuickNote, w, cx| { if !t.has_active_modal() { t.dispatch_intent(PresenterAction::RequestQuickNote, w, cx); } }))
            .on_action(cx.listener(|t, _: &HudQuickTag, w, cx| { if !t.has_active_modal() { t.dispatch_intent(PresenterAction::RequestQuickTag, w, cx); } }))
            .on_action(cx.listener(|t, _: &HudToggleDensity, w, cx| {
                if t.has_active_modal() { return; }
                let next = match t.snapshot.density {
                    WindowDensity::Normal => WindowDensity::Mini,
                    WindowDensity::Mini => WindowDensity::Normal,
                };
                t.dispatch_intent(PresenterAction::SetWindowDensity(next), w, cx);
            }))
            .on_action(cx.listener(|t, _: &HudJumpToday, w, cx| { if !t.has_active_modal() { t.dispatch_intent(PresenterAction::JumpToTimelineBucket(TimelineBucket::Today), w, cx); } }))
            .on_action(cx.listener(|t, _: &HudJumpYesterday, w, cx| { if !t.has_active_modal() { t.dispatch_intent(PresenterAction::JumpToTimelineBucket(TimelineBucket::Yesterday), w, cx); } }))
            .on_action(cx.listener(|t, _: &HudJumpLast7Days, w, cx| { if !t.has_active_modal() { t.dispatch_intent(PresenterAction::JumpToTimelineBucket(TimelineBucket::Last7Days), w, cx); } }))
            .on_action(cx.listener(|t, _: &HudJumpOlder, w, cx| { if !t.has_active_modal() { t.dispatch_intent(PresenterAction::JumpToTimelineBucket(TimelineBucket::Older), w, cx); } }))
            .child(self.render_top_bar(is_compact, &palette, cx))
            .child(div().flex_1().w_full().overflow_hidden().child(self.render_virtual_stream(is_compact, corner_r, &palette, cx)))
            .when(!self.snapshot.selected_ids.is_empty(), |root| {
                let batch_key = format!("__batch_{}", self.snapshot.selected_ids.len());
                let armed = self.pending_delete_id.as_deref() == Some(batch_key.as_str());
                root.child(render_multi_select_bar(
                    self.snapshot.selected_ids.len(),
                    self.snapshot.queue_mode,
                    armed,
                    corner_r,
                    &palette,
                    cx,
                    |view, ev, window, cx| view.handle_multi_select_event(ev, window, cx),
                ))
            })
            .when(show_drawer, |root| {
                let preview = self.snapshot.preview.as_ref().unwrap();
                root.child(
                    div().id("hud-preview-backdrop-strip").absolute().top(px(drawer_top)).bottom_0().left_0().w(px(drawer_indent)).rounded_bl(px(corner_r)).cursor_pointer()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.preview_drawer_open = false;
                            this.more_actions_open = false;
                            this.focus_root(window, cx);
                            cx.notify();
                        })),
                )
                .child(self.render_indented_preview_drawer(preview, is_compact, corner_r, &palette, cx))
            })
            .when_some(self.overlay_editor.as_ref(), |root, overlay| {
                root.child(self.render_overlay_bar(overlay, corner_r, &palette, cx))
            })
            .when_some(self.tag_picker.as_ref(), |root, picker| {
                root.child(render_tag_picker_modal(
                    picker,
                    &self.snapshot.tag_facets,
                    corner_r,
                    &palette,
                    cx,
                    |view, ev, window, cx| view.handle_tag_picker_event(ev, window, cx),
                ))
            })
            .when_some(self.quick_note_modal.as_ref(), |root, modal| {
                root.child(self.render_quick_note_overlay(modal, corner_r, &palette, cx))
            })
            .when_some(self.email_modal.as_ref(), |root, modal| {
                root.child(render_email_modal(modal, corner_r, &palette, cx, |view, ev, window, cx| {
                    view.handle_email_modal_event(ev, window, cx);
                }))
            })
            .when_some(self.share_modal.as_ref(), |root, modal| {
                root.child(render_share_modal(modal, corner_r, &palette, cx, |view, ev, window, cx| {
                    view.handle_share_modal_event(ev, window, cx);
                }))
            })
            .when_some(self.ai_modal.as_ref(), |root, modal| {
                root.child(render_ai_modal(modal, corner_r, &palette, cx, |view, ev, window, cx| {
                    view.handle_ai_modal_event(ev, window, cx);
                }))
            })
            .when_some(self.lightbox.as_ref(), |root, lb| {
                root.child(render_lightbox_modal(lb, &self.image_cache, corner_r, &palette, window, cx, |view, ev, window, cx| {
                    view.handle_lightbox_event(ev, window, cx);
                }))
            })
            .when(self.shortcut_help_open, |root| {
                root.child(crate::preview::overlays::render_shortcut_help_overlay(corner_r, &palette, cx))
            })
            .when_some(self.context_menu.as_ref(), |root, menu| {
                let effective_sel = if self.snapshot.selected_ids.contains(&menu.item_id) { self.snapshot.selected_ids.len() } else { 0 };
                root.child(render_card_context_menu(
                    menu,
                    effective_sel,
                    self.pending_delete_id.as_deref(),
                    &palette,
                    window,
                    cx,
                    |view, _, cx| {
                        view.pending_delete_id = None;
                        view.context_menu = None;
                        cx.notify();
                    },
                    |view, cmd, menu, window, cx| {
                        view.handle_context_menu_command(cmd, menu, window, cx);
                    },
                ))
            })
            .when(
                self.scrolled_past_top && !self.snapshot.cards.is_empty() && !show_drawer && !self.has_blocking_modal(),
                |root| {
                    let bottom_px = if self.snapshot.selected_ids.is_empty() { 14.0 } else { 52.0 };
                    root.child(
                        div().id("btn-scroll-to-top").test_support().occlude().absolute().bottom(px(bottom_px)).right(px(14.))
                            .w(px(32.)).h(px(32.)).rounded(px(99.)).bg(palette.drawer_bg).border_1().border_color(palette.input_border)
                            .shadow(palette.drawer_shadows()).flex().items_center().justify_center().cursor_pointer().hover(|s| s.bg(palette.hover_pill_bg))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(|t, _, _, cx| {
                                cx.stop_propagation();
                                t.scroll_handle.scroll_to_item(0, ScrollStrategy::Top);
                                t.scrolled_past_top = false;
                                cx.notify();
                            }))
                            .child(lucide_icon("arrow-up", 14.0, palette.text_secondary)),
                    )
                },
            )
            .when_some(self.toast_message.clone(), |root, msg| {
                let toast_bg = if palette.is_dark { rgba_alpha(0x2C2C32, 0.96) } else { rgba_alpha(0x1D1D1F, 0.88) };
                root.child(
                    div().id("hud-toast-banner").absolute().bottom(px(12.)).left(px(14.)).right(px(14.)).flex().justify_center()
                        .child(div().px(px(12.)).py(px(5.)).rounded(px(99.)).bg(toast_bg).border_1().border_color(palette.input_border)
                            .text_size(px(12.)).text_color(palette.text_on_accent).shadow(palette.drawer_shadows()).child(msg)),
                )
            })
            .child(self.render_hidden_status_beacon())
    }
}

fn estimate_row_height_px(card: &CardViewModel, is_collection: bool, color_picker_open: bool) -> f32 {
    let extra = if color_picker_open { COLOR_PICKER_STRIP_PX } else { 0.0 };
    if is_collection { return COLLECTION_CARD_HEIGHT_PX + extra; }
    let img_extra = if card.user_note.is_some() || !card.tags.is_empty() { 24.0 } else { 0.0 };
    if card.item_type == "image" && card.thumbnail_path.is_some() { return HISTORY_ROW_IMAGE_PX + img_extra + extra; }
    if card.user_note.is_some() || !card.tags.is_empty() || !card.quick_entities.is_empty() { return HISTORY_ROW_EXTRA_PX + extra; }
    HISTORY_ROW_COMPACT_PX + extra
}

pub(crate) fn collapse_whitespace_snippet(raw: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(raw.len().min(max_chars + 16));
    let (mut prev_ws, mut chars) = (false, 0usize);
    for ch in raw.chars() {
        if ch.is_whitespace() {
            if !prev_ws && !out.is_empty() { out.push(' '); prev_ws = true; chars += 1; }
        } else { out.push(ch); prev_ws = false; chars += 1; }
        if chars >= max_chars { out.push('…'); break; }
    }
    out.trim().to_string()
}

pub(crate) fn resolve_preview_display_text(preview: &PreviewViewModel) -> String {
    if let Some(ref transformed) = preview.transformed_preview_text { transformed.clone() }
    else if preview.body_text.is_empty() { preview.ocr_text.clone().unwrap_or_else(|| "[二进制图片 / 无文本内容]".to_string()) }
    else { preview.body_text.clone() }
}

fn search_placeholder(mode: SurfaceMode, language: &str) -> SharedString {
    match (mode, language.to_ascii_lowercase().starts_with("zh")) {
        (SurfaceMode::History, true) => SharedString::from("搜索内容、#标签、备注..."),
        (SurfaceMode::Collection, true) => SharedString::from("搜索收藏内容、#标签..."),
        (SurfaceMode::History, false) => SharedString::from("Search content, #tags, notes..."),
        (SurfaceMode::Collection, false) => SharedString::from("Search favorites, #tags..."),
    }
}
