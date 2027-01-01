use std::{ops::Range, path::PathBuf, rc::Rc, sync::Arc, time::{Duration, Instant}};
use gpui_kit::base::{StyledExt as _, input::TextareaState, v_virtual_list};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, input::{Input, InputEvent, InputState}, v_flex};
use gpui_kit::{Animation, AnimationExt as _, App, ClickEvent, Context, ElementId, Entity, FocusHandle, Hsla, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, Role, ScrollStrategy, SharedString, Subscription, TestSupportExt as _, Window, WindowControlArea, div, ease_out_quint, img, prelude::*, px, size};
use qollect_presenter::{CardViewModel, ContentTypeFilter, Locale, PasteQueueMode, PresenterAction, PreviewViewModel, QollectPresenter, QuickEntity, QuickEntityKind, ShellEffect, SurfaceMode, TimelineBucket, UndoAction, ViewSnapshot, extract_trailing_tag_prefix_with_known_tags, hud_text};
use crate::context_menu::{CardContextMenuState, ContextMenuCommand, render_card_context_menu};
use crate::host::HudShellHost;
use crate::keymap::{HUD_KEY_CONTEXT, HUD_SEARCH_EMPTY_CONTEXT, HUD_SEARCH_SCOPE_CONTEXT, HudClosePreview, HudConfirmMergePaste, HudConfirmPaste, HudConfirmPlainPaste, HudCopyOnly, HudCycleQueueMode, HudDeleteCard, HudFocusSearch, HudJumpLast7Days, HudJumpOlder, HudJumpToday, HudJumpYesterday, HudMoveDown, HudMoveFirst, HudMoveLast, HudMovePageDown, HudMovePageUp, HudMoveUp, HudOpenPreview, HudOpenSettings, HudQuickNote, HudQuickPaste1, HudQuickPaste2, HudQuickPaste3, HudQuickPaste4, HudQuickPaste5, HudQuickPaste6, HudQuickPaste7, HudQuickPaste8, HudQuickPaste9, HudQuickPlainPaste1, HudQuickPlainPaste2, HudQuickPlainPaste3, HudQuickPlainPaste4, HudQuickPlainPaste5, HudQuickPlainPaste6, HudQuickPlainPaste7, HudQuickPlainPaste8, HudQuickPlainPaste9, HudQuickTag, HudSaveQuickNote, HudSelectAllCards, HudSelectDown, HudSelectUp, HudSmartEscape, HudToggleFavorite, HudTogglePreview, HudToggleShortcutHelp, HudToggleSurface, HudZoomIn, HudZoomOut, HudZoomReset};
use crate::modals::{AiModalEvent, AiModalState, EmailModalEvent, EmailModalState, LightboxEvent, LightboxLocalOutcome, LightboxState, MultiSelectBarEvent, ShareModalEvent, ShareModalPhase, ShareModalState, TagFilterEvent, TagPickerEvent, TagPickerState, parse_display_tag, render_multi_select_bar, render_tag_filter_panel};
use crate::preview::overlays::{quick_transforms_for_card, render_date_group_header, render_highlighted_text, render_rich_card_body, render_swatch_chip};
use crate::settings::SettingsRuntimeHandles;
use crate::theme::{ANIM_DRAWER_MS, ANIM_FAST_MS, ANIM_FLASH_MS, ANIM_NEW_CARD_MS, DEFAULT_GLASS_OPACITY, MacHudPalette, QuickNoteThemeId, RADIUS_LG, RADIUS_MD, RADIUS_PILL, RADIUS_SM, RADIUS_XS, TEXT_BODY, TEXT_CONTROL, TEXT_META, TEXT_MICRO, TEXT_SUBTITLE, anim_duration, lucide_icon, spx, text_tooltip};

mod actions;
mod chrome;
mod ephemeral;
mod image_cache;
mod overlay;
mod state;
mod stream;
mod view_state;

pub(crate) use crate::preview::PreviewDrawerState;
pub(crate) use ephemeral::{HudEphemeralState, enqueue_coalesced_intent};
pub(crate) use image_cache::BoundedImageCache;
pub(crate) use overlay::{ActiveModal, HudOverlayState};
pub(crate) use view_state::{SearchBarState, StreamViewportState};

pub(crate) const NORMAL_TITLE_BAR_HEIGHT_PX: f32 = 34.0;
pub(crate) const PREVIEW_DRAWER_INDENT_PX: f32 = 58.0;

pub(crate) fn preview_drawer_geometry(is_compact: bool) -> (f32, f32) {
    if is_compact { (0.0, 0.0) } else { (NORMAL_TITLE_BAR_HEIGHT_PX, PREVIEW_DRAWER_INDENT_PX) }
}

pub(super) const HISTORY_ROW_COMPACT_PX: f32 = 60.0;
pub(super) const HISTORY_ROW_MINI_PX: f32 = 56.0;
pub(super) const HISTORY_ROW_IMAGE_PX: f32 = 122.0;
pub(super) const HISTORY_ROW_IMAGE_MINI_PX: f32 = 96.0;
pub(super) const HISTORY_ROW_EXTRA_PX: f32 = 84.0;
pub(super) const HISTORY_ROW_EXTRA_MINI_PX: f32 = 78.0;
pub(super) const COLOR_PICKER_STRIP_PX: f32 = 30.0;
pub(super) const COLLECTION_CARD_COMPACT_PX: f32 = 70.0;
pub(super) const COLLECTION_CARD_COMPACT_MINI_PX: f32 = 58.0;
pub(super) const COLLECTION_CARD_HEIGHT_PX: f32 = 96.0;
pub(super) const COLLECTION_CARD_HEIGHT_MINI_PX: f32 = 80.0;
pub(super) const DATE_GROUP_HEADER_PX: f32 = 22.0;
const MAX_HUD_CACHED_IMAGES: usize = 12;
const COMPACT_WIDTH_THRESHOLD_PX: f32 = 380.0;
const WAKE_TYPE_TO_SEARCH_GRACE: Duration = Duration::from_millis(45);
pub(crate) const HIDDEN_IMAGE_CACHE_GRACE: Duration = Duration::from_secs(30);

#[inline]
pub(crate) fn is_compact_hud_width(viewport_w: f32, ui_scale: f32) -> bool {
    (viewport_w / ui_scale.max(0.5)) < COMPACT_WIDTH_THRESHOLD_PX
}

pub(super) struct HudToastState {
    pub(super) message: SharedString,
    pub(super) undo: Option<UndoAction>,
}

pub(crate) struct ItemNoteInlineEditor {
    pub(crate) item_id: String,
    pub(crate) input: Entity<InputState>,
    pub(super) _subscription: Subscription,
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
    pub(super) shell_host: Arc<dyn HudShellHost>,
    pub(super) settings_handles: Option<SettingsRuntimeHandles>,
    pub(crate) snapshot: Arc<ViewSnapshot>,
    pub(super) focus_handle: FocusHandle,
    pub(super) _blur_subscription: Option<Subscription>,
    pub(crate) image_cache: Entity<BoundedImageCache>,
    pub(super) hidden_image_cache_grace: Duration,
    pub(crate) overlays: HudOverlayState,
    pub(crate) ephemeral: HudEphemeralState,
    pub(crate) preview: PreviewDrawerState,
    pub(crate) search: SearchBarState,
    pub(crate) stream: StreamViewportState,
    pub(super) last_shown_at: Instant,
    pub(crate) glass_opacity: f32,
    pub(crate) last_quick_note_theme: QuickNoteThemeId,
    pub(super) tray_pin_hint_visible: bool,
    pub(crate) queue_auto_pinned: bool,
}

impl QollectHudView {
    pub fn new(
        presenter: Arc<QollectPresenter>,
        shell_host: Arc<dyn HudShellHost>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_snapshot = presenter.snapshot();
        crate::theme::set_reduced_motion(presenter.prefers_reduced_motion());
        crate::theme::apply_ui_scale(initial_snapshot.ui_scale_pct, cx);
        let initial_locale = Locale::from_tag(&initial_snapshot.language);
        let placeholder = search_placeholder(initial_snapshot.surface_mode, initial_locale);
        let initial_query = initial_snapshot.active_filter.input_query.clone();

        let search_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder)
                .default_value(initial_query)
        });

        let ui_prefs = presenter.load_ui_prefs();
        let saved_qn_theme = QuickNoteThemeId::from_saved(ui_prefs.quick_note_bg.as_deref());

        let search_subscription = cx.subscribe_in(
            &search_input,
            window,
            |this, state, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    if this.search.is_change_suppressed() {
                        return;
                    }
                    let current = state.read(cx).value().to_string();
                    if current != this.snapshot.active_filter.input_query {
                        this.dispatch_intent(PresenterAction::UpdateSearchInput(current), window, cx);
                    }
                }
                InputEvent::PressEnter { secondary, shift } => {
                    if this.has_active_modal() || state.read(cx).is_composing() {
                        return;
                    }
                    let current = state.read(cx).value().to_string();
                    // 1) If typing trailing `#prefix`, Enter completes the top visible manual tag instead of pasting.
                    if let Some(first_tag) = this.top_inline_tag_match(&current) {
                        this.dispatch_intent(PresenterAction::ApplyInlineTagSuggestion { tag: first_tag }, window, cx);
                        return;
                    }
                    // 2) If inside 40ms debounce window (live input != committed query), commit & paste top match directly.
                    if current.trim() != this.snapshot.active_filter.committed_query.trim() {
                        this.dispatch_intent(PresenterAction::SearchAndConfirmPaste { query: current, plain_text_only: *secondary || *shift }, window, cx);
                        return;
                    }
                    this.dispatch_intent(PresenterAction::ConfirmPaste { plain_text_only: *secondary || *shift }, window, cx);
                }
                InputEvent::Focus => {
                    this.search.on_focus();
                    cx.notify();
                }
                InputEvent::Blur => {
                    this.search.on_blur();
                    cx.notify();
                }
            },
        );

        let tag_filter_search = cx.new(|cx| InputState::new(window, cx).placeholder(hud_text(initial_locale).ph_tag_filter_search));
        let tag_filter_search_sub = cx.subscribe_in(&tag_filter_search, window, |this, state, ev: &InputEvent, window, cx| match ev {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => {
                if state.read(cx).is_composing() { return; }
                let q = state.read(cx).value().trim().to_lowercase();
                if let Some(tag) = this.snapshot.tag_facets.iter()
                    .find(|f| !f.is_ai_only && (q.is_empty() || f.tag.to_lowercase().contains(&q)))
                    .map(|f| f.tag.clone())
                {
                    this.dispatch_intent(PresenterAction::ToggleTagFilter(tag), window, cx);
                }
            }
            InputEvent::Focus => {
                this.search.tag_filter_focused = true;
                cx.notify();
            }
            InputEvent::Blur => {
                this.search.tag_filter_focused = false;
                cx.notify();
            }
        });

        let preview_find_input = cx.new(|cx| InputState::new(window, cx).placeholder(hud_text(initial_locale).ph_preview_find));
        let preview_find_sub = cx.subscribe_in(&preview_find_input, window, |this, state, ev: &InputEvent, _w, cx| match ev {
            InputEvent::Change => {
                this.preview.find_idx = 0;
                cx.notify();
            }
            InputEvent::PressEnter { shift, .. } => {
                if !state.read(cx).is_composing() {
                    this.step_preview_find_match(!*shift, cx);
                }
            }
            _ => {}
        });

        let initial_preview_text = initial_snapshot
            .preview
            .as_ref()
            .map(|p| resolve_preview_display_text(p, initial_locale))
            .unwrap_or_default();
        let init_lang = initial_snapshot.preview.as_ref().and_then(|p| p.code_language.as_deref()); let last_synced_preview_lang = init_lang.map(str::to_ascii_lowercase);
        let preview_textarea = crate::preview::highlighter::new_preview_editor_state(init_lang, initial_preview_text.clone(), window, cx);

        // List-first startup: never obscure 86% of the HUD with an unrequested preview drawer.
        let preview_drawer_open = false;
        let focus_handle = cx.focus_handle();
        let image_cache = BoundedImageCache::new(MAX_HUD_CACHED_IMAGES, cx);
        let start_search_focused = initial_snapshot.is_panel_visible;
        if start_search_focused {
            search_input.update(cx, |inp, cx| inp.focus(window, cx));
        } else {
            focus_handle.focus(window, cx);
        }
        let presenter_for_preview = Arc::clone(&presenter);
        cx.background_executor()
            .spawn(async move {
                let _ = presenter_for_preview
                    .dispatch_async(PresenterAction::SetPreviewOpen(false))
                    .await;
            })
            .detach();

        let mut entity_watch_rx = presenter.subscribe();
        let _ = entity_watch_rx.borrow_and_update();
        // Event-driven watch (0Hz idle polling): wakes immediately on presenter snapshot changes.
        // Wait inside `background_executor` so Tokio's `watch` waker never fires on GPUI's local UI executor.
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let (next_rx, next_snap) = cx
                    .background_executor()
                    .spawn(async move {
                        let changed = entity_watch_rx.changed().await.is_ok();
                        let snap = changed.then(|| entity_watch_rx.borrow_and_update().clone());
                        (entity_watch_rx, snap)
                    })
                    .await;
                entity_watch_rx = next_rx;
                let Some(next_snap) = next_snap else {
                    break;
                };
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

        let initial_capture_seq = initial_snapshot.latest_capture_seq;
        let initial_cleared_seq = initial_snapshot.data_cleared_seq;
        let saved_glass_opacity = ui_prefs.glass_opacity.unwrap_or(DEFAULT_GLASS_OPACITY);
        let last_synced_preview_id = initial_snapshot.preview.as_ref().map(|p| p.id.clone());
        Self {
            presenter,
            shell_host,
            settings_handles: None,
            snapshot: initial_snapshot,
            focus_handle,
            _blur_subscription: None,
            image_cache,
            hidden_image_cache_grace: HIDDEN_IMAGE_CACHE_GRACE,
            overlays: HudOverlayState::default(),
            ephemeral: HudEphemeralState::with_initial_seqs(initial_capture_seq, initial_cleared_seq),
            preview: PreviewDrawerState {
                open: preview_drawer_open,
                textarea: preview_textarea,
                synced_text: initial_preview_text.clone(),
                last_synced_id: last_synced_preview_id,
                last_synced_lang: last_synced_preview_lang,
                last_source_text: initial_preview_text,
                expanded_id: None,
                find_open: false,
                find_input: preview_find_input,
                _find_sub: preview_find_sub,
                find_idx: 0,
                image_backdrop: crate::preview::ImageBackdropMode::Auto,
                inline_copied_key: None,
                inline_copied_seq: 0,
                url_params_expanded_id: None,
            },
            search: SearchBarState::new(
                search_input,
                search_subscription,
                tag_filter_search,
                tag_filter_search_sub,
                start_search_focused,
            ),
            stream: StreamViewportState::new(),
            last_shown_at: Instant::now(),
            glass_opacity: saved_glass_opacity,
            last_quick_note_theme: saved_qn_theme,
            tray_pin_hint_visible: cfg!(target_os = "windows") && !ui_prefs.tray_pin_hint_dismissed,
            queue_auto_pinned: false,
        }
    }

    pub fn presenter(&self) -> &Arc<QollectPresenter> { &self.presenter }
    pub fn snapshot(&self) -> Arc<ViewSnapshot> { Arc::clone(&self.snapshot) }
    pub fn mark_shown_now(&mut self) { self.last_shown_at = Instant::now(); self.ephemeral.wake_seq.bump(); }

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
            let blocked = this.has_blocking_modal()
                || queue_active
                || settings_handles.as_ref().is_some_and(|h| h.is_open());
            if this.shell_host.try_blur_auto_hide(blocked) {
                this.dispatch_intent(PresenterAction::SetPanelVisible(false), window, cx);
            }
        });
        self._blur_subscription = Some(sub);
    }

    pub(crate) fn has_blocking_modal(&self) -> bool { self.overlays.has_blocking_modal() }
    pub(crate) fn has_active_modal(&self) -> bool { self.overlays.has_active_modal() }
    pub fn set_settings_handles(&mut self, handles: SettingsRuntimeHandles) { self.settings_handles = Some(handles); }
    pub fn cached_image_count(&self, cx: &App) -> usize { self.image_cache.read(cx).len(cx) }
    #[inline] pub(crate) fn should_render_thumbnails(&self) -> bool { self.snapshot.is_panel_visible || self.shell_host.is_native_hud_visible() }

    fn focus_search_box_inner(&mut self, reveal_recent: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.preview.open {
            self.preview.open = false;
            self.overlays.more_actions_open = false;
            self.dispatch_intent(PresenterAction::SetPreviewOpen(false), window, cx);
        }
        self.search.focus_box(reveal_recent, window, cx);
        cx.notify();
    }

    pub fn focus_search_box_for_wake(&mut self, window: &mut Window, cx: &mut Context<Self>) { self.focus_search_box_inner(false, window, cx); }
    pub fn focus_search_box(&mut self, window: &mut Window, cx: &mut Context<Self>) { self.focus_search_box_inner(true, window, cx); }

    pub(crate) fn flash_copied_item(&mut self, item_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let seq = self.ephemeral.copy_flash_seq.bump();
        self.ephemeral.copy_flash = Some((item_id, seq));
        cx.notify();
        self.schedule_ui_timer(Duration::from_millis(200), window, cx, move |v, _, cx| {
            if v.ephemeral.copy_flash_seq.matches(seq) { v.ephemeral.copy_flash = None; cx.notify(); }
        });
    }

    pub(super) fn top_inline_tag_match(&self, raw_query: &str) -> Option<String> {
        let prefix = extract_trailing_tag_prefix_with_known_tags(
            raw_query,
            &self.snapshot.available_tags,
        )?
        .to_lowercase();
        self.snapshot
            .tag_facets
            .iter()
            .find(|f| !f.is_ai_only && (prefix.is_empty() || f.tag.to_lowercase().contains(&prefix)))
            .map(|f| f.tag.clone())
    }

    pub fn focus_root(&mut self, window: &mut Window, cx: &mut Context<Self>) { self.focus_handle.focus(window, cx); }
    fn dispatch_if_no_modal(&mut self, action: PresenterAction, w: &mut Window, cx: &mut Context<Self>) {
        if !self.has_active_modal() { self.dispatch_intent(action, w, cx); }
    }

    fn handle_ui_zoom(&mut self, delta: Option<i8>, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlays.modal.lightbox().is_some() {
            let ev = match delta { Some(d) if d > 0 => LightboxEvent::ZoomIn, Some(d) if d < 0 => LightboxEvent::ZoomOut, _ => LightboxEvent::ZoomReset };
            self.handle_lightbox_event(ev, window, cx);
            return;
        }
        if self.has_active_modal() { return; }
        let target = delta.map_or(qollect_presenter::DEFAULT_UI_SCALE_PCT, |d| qollect_presenter::step_ui_scale_pct(self.snapshot.ui_scale_pct, d));
        self.show_toast(qollect_presenter::i18n::hud::ui_scale_toast(self.locale(), target), window, cx);
        if target == self.snapshot.ui_scale_pct { return; }
        crate::theme::apply_ui_scale(target, cx);
        let presenter = Arc::clone(&self.presenter);
        self.run_tokio_bg(window, cx, async move { presenter.set_ui_scale_pct_async(target).await }, |_, _, _, _| {});
    }

}

impl Render for QollectHudView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = MacHudPalette::resolve(cx.theme().is_dark(), self.glass_opacity);
        let scale = crate::theme::ui_scale_factor(self.snapshot.ui_scale_pct);
        let shadow_pad = self.shell_host.transparent_shadow_pad_dip();
        let vp_w = (f32::from(window.viewport_size().width) - shadow_pad * 2.0).max(0.0);
        let is_compact = vp_w > 0.0 && is_compact_hud_width(vp_w, scale);
        self.sync_item_sizes_cache(is_compact);
        let show_drawer = self.preview.open && self.snapshot.preview.is_some();
        let os_r = self.presenter.window_corner_radius_px();
        let corner_r = if is_compact { os_r.min(10.0) } else { os_r };
        let (drawer_top, drawer_indent) = preview_drawer_geometry(is_compact);

        let mut root = v_flex()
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
            .shadow(palette.window_rim_shadows())
            .text_color(palette.text_primary)
            .on_drop(cx.listener(|t, paths: &gpui_kit::ExternalPaths, w, cx| {
                if t.shell_host.is_native_drag_active() || paths.paths().is_empty() { return; }
                let (presenter, dropped) = (Arc::clone(&t.presenter), paths.paths().to_vec());
                cx.spawn_in(w, async move |_, cx| { let _ = cx.background_executor().spawn(async move { presenter.ingest_dropped_files_async(dropped).await }).await; }).detach();
            }))
            .on_action(cx.listener(|t, _: &HudOpenSettings, _, cx| {
                if !t.has_active_modal() {
                    if let Some(ref handles) = t.settings_handles { handles.open_or_focus(cx); }
                }
            }))
            .on_action(cx.listener(|t, _: &HudToggleShortcutHelp, w, cx| {
                if t.overlays.modal.is_shortcut_help() {
                    t.overlays.modal = ActiveModal::None;
                    t.focus_root(w, cx);
                } else if !t.has_active_modal() {
                    t.overlays.open_modal(ActiveModal::ShortcutHelp);
                }
                cx.notify();
            }))
            .on_action(cx.listener(|t, _: &HudToggleSurface, w, cx| {
                if t.has_active_modal() { return; }
                if t.search.focused && t.search.input.read(cx).is_composing() { return; }
                let q = t.snapshot.active_filter.input_query.clone();
                if t.search.focused && !q.trim().is_empty() {
                    if let Some(first_tag) = t.top_inline_tag_match(&q) {
                        t.dispatch_intent(PresenterAction::ApplyInlineTagSuggestion { tag: first_tag }, w, cx);
                        return;
                    }
                }
                t.dispatch_intent(PresenterAction::ToggleSurfaceMode, w, cx);
            }))
            .on_action(cx.listener(|t, _: &HudTogglePreview, w, cx| t.toggle_preview_drawer(w, cx)))
            .on_action(cx.listener(|t, _: &HudOpenPreview, w, cx| {
                if !t.has_active_modal() && !t.preview.open && (t.snapshot.preview.is_some() || !t.snapshot.cards.is_empty()) {
                    t.open_preview_drawer(w, cx);
                    t.focus_root(w, cx);
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|t, _: &HudClosePreview, w, cx| {
                if !t.has_active_modal() && t.preview.open {
                    t.close_preview_drawer(w, cx);
                }
            }))
            .on_action(cx.listener(|t, _: &HudSmartEscape, w, cx| {
                if t.has_active_modal() || t.overlays.color_picker_item_id.is_some() {
                    t.close_overlay(w, cx);
                } else if t.overlays.has_transient_popover() {
                    t.overlays.dismiss_popovers();
                    t.search.tag_filter_focused = false;
                    t.focus_root(w, cx);
                    cx.notify();
                } else if t.preview.find_open {
                    t.preview.find_open = false;
                    t.focus_root(w, cx);
                    cx.notify();
                } else if t.preview.open {
                    t.close_preview_drawer(w, cx);
                } else if t.snapshot.selected_ids.is_empty()
                    && !t.snapshot.active_filter.has_user_applied_filters()
                    && t.search.input.read(cx).value().trim().is_empty()
                    && !t.search.input.read(cx).is_composing()
                {
                    t.focus_root(w, cx);
                    t.shell_host.on_hide_window();
                    t.dispatch_intent(PresenterAction::SetPanelVisible(false), w, cx);
                } else {
                    t.dispatch_intent(PresenterAction::HandleEscape, w, cx);
                }
            }))
            .on_action(cx.listener(|t, _: &HudSaveQuickNote, w, cx| t.submit_quick_note_modal(w, cx)))
            .on_action(cx.listener(|t, _: &HudDeleteCard, w, cx| { if !t.has_active_modal() { t.arm_or_confirm_delete(None, false, w, cx); } }))
            .on_action(cx.listener(|t, _: &HudZoomIn, w, cx| t.handle_ui_zoom(Some(1), w, cx)))
            .on_action(cx.listener(|t, _: &HudZoomOut, w, cx| t.handle_ui_zoom(Some(-1), w, cx)))
            .on_action(cx.listener(|t, _: &HudZoomReset, w, cx| t.handle_ui_zoom(None, w, cx)));
        macro_rules! bind_hud_actions { ($($a:ty => $act:expr),+ $(,)?) => { $(
            root = root.on_action(cx.listener(|t, _: &$a, w, cx| t.dispatch_if_no_modal($act, w, cx)));
        )+ }; }
        root = root.on_action(cx.listener(|t, _: &HudCopyOnly, w, cx| {
            if let Some(lb) = t.overlays.modal.lightbox() {
                let item_id = lb.item_id.clone();
                t.dispatch_intent(PresenterAction::CopyItemOnly { item_id, plain_text_only: false }, w, cx);
            } else {
                t.dispatch_if_no_modal(PresenterAction::CopyFocusedOrSelected, w, cx);
            }
        }));
        root = root.on_action(cx.listener(|t, _: &HudFocusSearch, w, cx| {
            if t.has_active_modal() { return; }
            if t.preview.open {
                t.open_preview_find(w, cx);
            } else {
                t.dispatch_intent(PresenterAction::FocusSearchInput, w, cx);
            }
        }));
        bind_hud_actions!(
            HudMoveDown => PresenterAction::MoveFocusDown, HudMoveUp => PresenterAction::MoveFocusUp,
            HudMovePageDown => PresenterAction::MoveFocusPageDown, HudMovePageUp => PresenterAction::MoveFocusPageUp,
            HudMoveFirst => PresenterAction::MoveFocusFirst, HudMoveLast => PresenterAction::MoveFocusLast,
            HudSelectDown => PresenterAction::ExtendSelectionDown, HudSelectUp => PresenterAction::ExtendSelectionUp,
            HudConfirmPaste => PresenterAction::ConfirmPaste { plain_text_only: false },
            HudConfirmPlainPaste => PresenterAction::ConfirmPaste { plain_text_only: true },
            HudSelectAllCards => PresenterAction::SelectAllVisible, HudCycleQueueMode => PresenterAction::CyclePasteQueueMode,
            HudConfirmMergePaste => PresenterAction::ConfirmMergeSelectedPaste { separator: None },
            HudToggleFavorite => PresenterAction::ToggleCollectionFavorite { item_id: None },
            HudQuickNote => PresenterAction::RequestQuickNote, HudQuickTag => PresenterAction::RequestQuickTag,
            HudJumpToday => PresenterAction::JumpToTimelineBucket(TimelineBucket::Today),
            HudJumpYesterday => PresenterAction::JumpToTimelineBucket(TimelineBucket::Yesterday),
            HudJumpLast7Days => PresenterAction::JumpToTimelineBucket(TimelineBucket::Last7Days),
            HudJumpOlder => PresenterAction::JumpToTimelineBucket(TimelineBucket::Older),
        );
        macro_rules! bind_quick_paste { ($(($a:ty, $i:expr, $plain:expr)),+ $(,)?) => { $(
            root = root.on_action(cx.listener(|t, _: &$a, w, cx| t.dispatch_if_no_modal(PresenterAction::QuickPasteVisibleIndex { index: $i, plain_text_only: $plain }, w, cx)));
        )+ }; }
        bind_quick_paste!(
            (HudQuickPaste1, 0, false), (HudQuickPaste2, 1, false), (HudQuickPaste3, 2, false),
            (HudQuickPaste4, 3, false), (HudQuickPaste5, 4, false), (HudQuickPaste6, 5, false),
            (HudQuickPaste7, 6, false), (HudQuickPaste8, 7, false), (HudQuickPaste9, 8, false),
            (HudQuickPlainPaste1, 0, true), (HudQuickPlainPaste2, 1, true), (HudQuickPlainPaste3, 2, true),
            (HudQuickPlainPaste4, 3, true), (HudQuickPlainPaste5, 4, true), (HudQuickPlainPaste6, 5, true),
            (HudQuickPlainPaste7, 6, true), (HudQuickPlainPaste8, 7, true), (HudQuickPlainPaste9, 8, true),
        );
        let (wake_seq, wake_active) = (self.ephemeral.wake_seq.get(), self.ephemeral.wake_seq.get() > 0 && !crate::theme::is_reduced_motion());
        let wake_anim = Animation::new(if wake_active { anim_duration(160) } else { Duration::from_millis(1) }).with_easing(ease_out_quint());
        let card = root
            .on_key_down(cx.listener(|t, ev: &KeyDownEvent, w, cx| {
                if t.handle_overlay_key_down(ev, w, cx) { return; }
                if t.has_active_modal() || t.search.focused || t.preview.find_open || t.last_shown_at.elapsed() < WAKE_TYPE_TO_SEARCH_GRACE { return; }
                let m = &ev.keystroke.modifiers;
                if m.control || m.alt || m.platform { return; }
                let Some(ch) = ev.keystroke.key_char.as_deref() else { return; };
                if ch.is_empty() || ch == "/" || ch == "?" || ch.trim().is_empty() || ch.chars().any(char::is_control) { return; }
                cx.stop_propagation();
                let mut next = t.search.input.read(cx).value().to_string();
                next.push_str(ch);
                t.focus_search_box(w, cx);
                t.search.set_value_silently(next.clone(), None, w, cx);
                t.dispatch_intent(PresenterAction::UpdateSearchInput(next), w, cx);
            }))
            .child(self.render_top_bar(is_compact, &palette, cx))
            .child(div().flex_1().w_full().overflow_hidden().child(self.render_virtual_stream(is_compact, corner_r, &palette, cx))
                .with_animation(("hud-wake-stream-anim", wake_seq), wake_anim, move |el, d| if wake_active { el.opacity(0.75 + 0.25 * d).pt(spx((1.0 - d) * 12.0)) } else { el }))
            .when(!self.snapshot.selected_ids.is_empty(), |root| {
                let batch_key = format!("__batch_{}", self.snapshot.selected_ids.len());
                let armed = self.ephemeral.pending_delete_id.as_deref() == Some(batch_key.as_str());
                root.child(render_multi_select_bar(
                    self.snapshot.selected_ids.len(),
                    self.snapshot.queue_mode,
                    armed,
                    self.locale(),
                    corner_r,
                    &palette,
                    cx,
                    |view, ev, window, cx| view.handle_multi_select_event(ev, window, cx),
                ))
            })
            .when_some(
                self.overlays.modal.note_editor().filter(|o| {
                    !(show_drawer
                        && self.snapshot.preview.as_ref().map(|p| p.id.as_str())
                            == Some(o.item_id.as_str()))
                }),
                |root, overlay| root.child(self.render_docked_note_bar(overlay, is_compact, corner_r, &palette, cx)),
            )
            .when_some(
                if show_drawer {
                    self.snapshot.preview.as_ref()
                } else {
                    None
                },
                |root, preview| {
                    root.when(!is_compact && drawer_indent > 0.0, |r| {
                        r.child(
                            div().id("hud-preview-backdrop-strip").absolute().top(spx(drawer_top)).bottom_0().left_0().w(spx(drawer_indent))
                                .rounded_bl(px(corner_r)).bg(palette.drawer_strip_scrim()).cursor_pointer()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.close_preview_drawer(window, cx);
                                })),
                        )
                    })
                    .child(self.render_indented_preview_drawer(preview, is_compact, corner_r, &palette, window, cx))
                },
            )
            .when_some(self.render_active_modal(corner_r, &palette, window, cx), |root, el| root.child(el))
            .when_some(self.overlays.context_menu.as_ref(), |root, menu| {
                let effective_sel = if self.snapshot.selected_ids.contains(&menu.item_id) { self.snapshot.selected_ids.len() } else { 0 };
                root.child(render_card_context_menu(
                    menu,
                    effective_sel,
                    self.ephemeral.pending_delete_id.as_deref(),
                    self.locale(),
                    &palette,
                    window,
                    cx,
                    |view, _, cx| {
                        view.ephemeral.pending_delete_id = None;
                        view.overlays.context_menu = None;
                        cx.notify();
                    },
                    |view, ix, cx| {
                        if let Some(m) = view.overlays.context_menu.as_mut() {
                            if m.selected_row != ix { m.selected_row = ix; cx.notify(); }
                        }
                    },
                    |view, cmd, menu, window, cx| {
                        view.handle_context_menu_command(cmd, menu, window, cx);
                    },
                ))
            })
            .when(
                self.stream.scrolled_past_top
                    && self.ephemeral.toast.is_none()
                    && !self.snapshot.cards.is_empty()
                    && !show_drawer
                    && !self.has_blocking_modal(),
                |root| {
                    let bottom_px = if self.snapshot.selected_ids.is_empty() { 14.0 } else { 52.0 };
                    root.child(
                        div().id("btn-scroll-to-top").test_support().occlude().absolute().bottom(spx(bottom_px)).right(spx(14.))
                            .w(spx(32.)).h(spx(32.)).rounded(spx(RADIUS_PILL)).bg(palette.drawer_bg).border_1().border_color(palette.input_border)
                            .shadow(palette.drawer_shadows()).flex().items_center().justify_center().cursor_pointer().hover(|s| s.bg(palette.hover_pill_bg))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(|t, _, _, cx| {
                                cx.stop_propagation();
                                t.stream.scroll_to_top();
                                cx.notify();
                            }))
                            .child(lucide_icon("arrow-up", 14.0, palette.text_secondary)),
                    )
                },
            )
            .when_some(self.ephemeral.toast.as_ref().map(|t| (t.message.clone(), t.undo.clone())), |root, (msg, undo_opt)| {
                let toast_bg = palette.toast_bg(false);
                let bottom_offset = if self.snapshot.selected_ids.is_empty() { 16.0 } else { 52.0 };
                root.child(
                    div().id("hud-toast-banner").absolute().bottom(spx(bottom_offset)).left(spx(14.)).right(spx(14.)).flex().justify_center()
                        .child(
                            h_flex().px(spx(12.)).py(spx(5.)).gap(spx(8.)).items_center().rounded(spx(RADIUS_PILL))
                                .bg(toast_bg).border_1().border_color(palette.input_border)
                                .text_size(spx(TEXT_CONTROL)).text_color(palette.text_on_accent).shadow(palette.drawer_shadows())
                                .child(msg)
                                .when_some(undo_opt, |row, undo| {
                                    row.child(
                                        div().id("btn-toast-undo").test_support().px(spx(7.)).py(spx(1.5)).rounded(spx(RADIUS_PILL))
                                            .bg(palette.toast_action_bg(false)).text_size(spx(TEXT_META)).font_medium()
                                            .text_color(palette.text_on_accent).cursor_pointer()
                                            .hover(|s| s.bg(palette.toast_action_bg(true)))
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                            .on_click(cx.listener(move |v, _, w, cx| {
                                                cx.stop_propagation();
                                                v.ephemeral.toast = None;
                                                let action = match undo.clone() {
                                                    UndoAction::RestoreDeleted(item_ids) => PresenterAction::RestoreDeletedItems { item_ids },
                                                    UndoAction::RestoreFavorite(item_ids) => PresenterAction::BatchSetFavorite { item_ids, favorite: true },
                                                };
                                                v.dispatch_intent(action, w, cx);
                                            }))
                                            .child(hud_text(self.locale()).btn_undo),
                                    )
                                }),
                        )
                        .with_animation(("hud-toast-anim", self.ephemeral.toast_seq.get()), Animation::new(anim_duration(ANIM_DRAWER_MS)).with_easing(ease_out_quint()), move |el, d| {
                            el.opacity(0.35 + 0.65 * d).bottom(spx((bottom_offset - 6.0) + 6.0 * d))
                        }),
                )
            })
            .child(self.render_hidden_status_beacon());

        if shadow_pad > 0.0 {
            div().size_full().p(px(shadow_pad)).child(div().size_full().rounded(px(corner_r)).shadow(palette.window_drop_shadows()).child(card)).into_any_element()
        } else {
            card.into_any_element()
        }
    }
}


fn collapse_whitespace(raw: &str, max_chars: usize, append_ellipsis: bool) -> String {
    let src = if append_ellipsis { raw } else { raw.trim().trim_end_matches('…') };
    let mut out = String::with_capacity(src.len().min(max_chars + 16));
    let (mut prev_ws, mut chars) = (false, 0usize);
    for ch in src.chars() {
        if ch.is_whitespace() {
            if !prev_ws && !out.is_empty() { out.push(' '); prev_ws = true; chars += 1; }
        } else { out.push(ch); prev_ws = false; chars += 1; }
        if chars >= max_chars { if append_ellipsis { out.push('…'); } break; }
    }
    out.trim().to_string()
}

pub(crate) fn collapse_whitespace_snippet(raw: &str, max_chars: usize) -> String { collapse_whitespace(raw, max_chars, true) }
pub(crate) fn collapse_whitespace_plain(raw: &str, max_chars: usize) -> String { collapse_whitespace(raw, max_chars, false) }

pub(crate) fn resolve_preview_display_text(preview: &PreviewViewModel, locale: Locale) -> String {
    if let Some(ref transformed) = preview.transformed_preview_text {
        transformed.clone()
    } else if preview.item_type == "image" {
        preview.ocr_text.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(ToString::to_string)
            .unwrap_or_else(|| hud_text(locale).preview_binary_empty.to_string())
    } else if preview.body_text.is_empty() {
        preview.ocr_text.clone().unwrap_or_else(|| hud_text(locale).preview_binary_empty.to_string())
    } else {
        preview.body_text.clone()
    }
}

fn search_placeholder(mode: SurfaceMode, locale: Locale) -> SharedString {
    SharedString::from(qollect_presenter::i18n::hud::search_placeholder(locale, mode))
}

#[cfg(test)]
pub(crate) use stream::{estimate_row_height_px, estimate_row_height_px_scaled};

#[cfg(test)]
impl QollectHudView {
    pub(crate) fn image_cache_contains_path(&self, path: &std::path::Path, cx: &App) -> bool {
        let res = gpui_kit::Resource::from(path.to_path_buf());
        self.image_cache.read(cx).contains(&res)
    }

    pub(crate) fn set_hidden_image_cache_grace_for_test(&mut self, grace: Duration) {
        self.hidden_image_cache_grace = grace;
    }
}
