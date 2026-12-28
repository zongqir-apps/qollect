use std::{collections::HashSet, ops::Range, path::PathBuf, rc::Rc, sync::Arc, time::{Duration, Instant}};
use gpui_kit::base::{StyledExt as _, VirtualListScrollHandle, input::TextareaState, v_virtual_list};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, input::{Input, InputEvent, InputState}, v_flex};
use gpui_kit::{App, ClickEvent, Context, ElementId, Entity, FocusHandle, Hsla, MouseButton, MouseDownEvent, ObjectFit, RetainAllImageCache, Role, ScrollDelta, ScrollEvent, ScrollStrategy, SharedString, Subscription, TestSupportExt as _, Window, WindowControlArea, div, img, prelude::*, px, size};
use qollect_presenter::{CardViewModel, ContentTypeFilter, PasteQueueMode, PreparedShareModal, PresenterAction, PreviewViewModel, QollectPresenter, QuickEntity, QuickEntityKind, ShellEffect, SurfaceMode, TimelineBucket, UpdateCheckResult, ViewSnapshot, WindowDensity, extract_trailing_tag_prefix_with_known_tags};
use crate::context_menu::{CardContextMenuState, ContextMenuCommand, render_card_context_menu};
use crate::host::HudShellHost;
use crate::keymap::{HUD_KEY_CONTEXT, HUD_SEARCH_SCOPE_CONTEXT, HudConfirmMergePaste, HudConfirmPaste, HudConfirmPlainPaste, HudCopyOnly, HudCycleQueueMode, HudDeleteCard, HudFocusSearch, HudJumpLast7Days, HudJumpOlder, HudJumpToday, HudJumpYesterday, HudMoveDown, HudMoveUp, HudOpenSettings, HudQuickNote, HudQuickTag, HudSaveQuickNote, HudSelectAllCards, HudSmartEscape, HudToggleDensity, HudToggleFavorite, HudToggleShortcutHelp, HudToggleSurface};
use crate::modals::{AiModalEvent, AiModalState, LightboxEvent, LightboxState, MultiSelectBarEvent, ShareModalEvent, ShareModalPhase, ShareModalState, TagFilterEvent, TagPickerEvent, TagPickerState, parse_display_tag, render_ai_modal, render_lightbox_modal, render_multi_select_bar, render_share_modal, render_tag_filter_panel, render_tag_picker_modal};
use crate::preview::overlays::{quick_transforms_for_card, render_rich_card_body, render_swatch_chip};
use crate::settings::SettingsRuntimeHandles;
use crate::theme::{DEFAULT_GLASS_OPACITY, MAX_GLASS_OPACITY, MIN_GLASS_OPACITY, MacHudPalette, QuickNoteThemeId, lucide_icon, rgba_alpha, text_tooltip};

mod actions;
mod chrome;
mod state;
mod stream;

pub(super) const HISTORY_ROW_COMPACT_PX: f32 = 60.0;
pub(super) const HISTORY_ROW_IMAGE_PX: f32 = 122.0;
pub(super) const HISTORY_ROW_EXTRA_PX: f32 = 84.0;
pub(super) const COLOR_PICKER_STRIP_PX: f32 = 30.0;
pub(super) const COLLECTION_CARD_HEIGHT_PX: f32 = 96.0;
const MAX_HUD_CACHED_IMAGES: usize = 12;
const COMPACT_WIDTH_THRESHOLD_PX: f32 = 380.0;

pub(crate) struct QuickNoteOverlayEditor {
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
    pub(super) search_input: Entity<InputState>,
    pub(super) _search_subscription: Subscription,
    pub(super) tag_filter_search: Entity<InputState>,
    pub(super) _tag_filter_search_sub: Subscription,
    pub(super) _blur_subscription: Option<Subscription>,
    pub(super) last_shown_at: Instant,
    pub(crate) preview_textarea: Entity<TextareaState>,
    pub(super) synced_preview_text: String,
    pub(super) last_preview_source_text: String,
    pub(crate) glass_opacity: f32,
    pub(super) scroll_handle: VirtualListScrollHandle,
    pub(crate) image_cache: Entity<RetainAllImageCache>,
    pub(super) overlay_editor: Option<QuickNoteOverlayEditor>,
    pub(super) tag_picker: Option<TagPickerState>,
    pub(crate) quick_note_modal: Option<QuickNoteModal>,
    pub(super) context_menu: Option<CardContextMenuState>,
    pub(crate) share_modal: Option<ShareModalState>,
    pub(crate) ai_modal: Option<AiModalState>,
    pub(crate) lightbox: Option<LightboxState>,
    pub(super) share_seq: u64,
    pub(super) ai_seq: u64,
    pub(crate) pending_delete_id: Option<String>,
    pub(super) pending_delete_seq: u64,
    pub(crate) in_flight_ocr_ids: HashSet<String>,
    pub(crate) in_flight_ai_tag_ids: HashSet<String>,
    pub(crate) last_quick_note_theme: QuickNoteThemeId,
    pub(crate) color_picker_item_id: Option<String>,
    pub(crate) preview_drawer_open: bool,
    pub(super) type_filter_open: bool,
    pub(super) tag_filter_open: bool,
    pub(crate) more_actions_open: bool,
    pub(crate) shortcut_help_open: bool,
    pub(super) search_focused: bool,
    pub(super) scrolled_past_top: bool,
    pub(super) last_scroll_to_top_seq: u64,
    pub(crate) expanded_preview_id: Option<String>,
    pub(super) auto_load_pending_for_len: Option<usize>,
    pub(super) toast_message: Option<SharedString>,
    pub(super) toast_seq: u64,
    pub(super) suppress_search_change: bool,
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

        let ui_prefs = presenter.load_ui_prefs();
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

    pub(super) fn has_blocking_modal(&self) -> bool {
        self.shortcut_help_open
            || self.lightbox.is_some()
            || self.ai_modal.is_some()
            || self.share_modal.is_some()
            || self.quick_note_modal.is_some()
            || self.tag_picker.is_some()
            || self.overlay_editor.is_some()
    }

    pub(super) fn has_active_modal(&self) -> bool {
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
        let settings = handles.settings().clone();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(30)).await;
            let res = cx
                .background_executor()
                .spawn(async move { settings.check_for_update_sync(&current_ver) })
                .await;
            if let Ok(UpdateCheckResult::Available(manifest)) = res {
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
