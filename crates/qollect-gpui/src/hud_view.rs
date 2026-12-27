use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::base::{StyledExt as _, VirtualListScrollHandle, input::TextareaState, v_virtual_list};
use gpui_kit::component::{
    ActiveTheme as _, h_flex,
    input::{Input, InputEvent, InputState, Textarea},
    v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::TestSupportExt as _;
use gpui_kit::{
    App, ClickEvent, Context, ElementId, Entity, FocusHandle, Hsla, MouseButton, MouseDownEvent,
    ObjectFit, RetainAllImageCache, Role, ScrollDelta, ScrollEvent, ScrollStrategy, SharedString,
    Subscription, Window, WindowControlArea, div, img, px, rgba, size,
};
use qollect_presenter::{
    CardViewModel, ColorSwatch, ContentTypeFilter, PreparedShareModal, PresenterAction,
    PreviewViewModel, QollectPresenter, QuickEntity, QuickEntityKind, ShellEffect, SurfaceMode,
    TimelineBucket, ViewSnapshot, WindowDensity, extract_trailing_tag_prefix,
};

use crate::context_menu::{
    CardContextMenuState, ContextMenuCommand, render_card_context_menu,
};
use crate::host::HudShellHost;
use crate::modals::{
    AiModalEvent, AiModalState, EmailModalEvent, EmailModalState, FilePreviewAction, LightboxEvent,
    LightboxState, MultiSelectBarEvent, ShareModalEvent, ShareModalPhase, ShareModalState,
    TagFilterEvent, TagPickerEvent, TagPickerState, parse_display_tag, render_ai_modal,
    render_email_modal, render_file_preview_stage, render_lightbox_modal, render_multi_select_bar,
    render_share_modal, render_tag_filter_panel, render_tag_picker_modal,
};
use crate::settings::SettingsRuntimeHandles;
use crate::keymap::{
    HUD_KEY_CONTEXT, HUD_QUICK_NOTE_CONTEXT, HUD_SEARCH_SCOPE_CONTEXT, HudConfirmMergePaste,
    HudConfirmPaste, HudConfirmPlainPaste, HudCycleQueueMode, HudDeleteCard, HudFocusSearch,
    HudJumpLast7Days, HudJumpOlder, HudJumpToday, HudJumpYesterday, HudMoveDown, HudMoveUp,
    HudQuickNote, HudQuickTag, HudSaveQuickNote, HudSelectAllCards, HudSmartEscape,
    HudToggleDensity, HudToggleFavorite, HudToggleSurface, HudToggleWorkbenchPin,
};
use crate::theme::{
    CARD_BG_PRESETS, DEFAULT_GLASS_OPACITY, MAX_GLASS_OPACITY, MIN_GLASS_OPACITY, MacHudPalette,
    QuickNoteThemeId, lucide_icon, rgba_alpha,
};

const HISTORY_ROW_COMPACT_PX: f32 = 58.0;
const HISTORY_ROW_IMAGE_PX: f32 = 122.0;
const HISTORY_ROW_EXTRA_PX: f32 = 82.0;
const COLOR_PICKER_STRIP_PX: f32 = 30.0;
const COLLECTION_CARD_HEIGHT_PX: f32 = 96.0;
const MAX_HUD_CACHED_IMAGES: usize = 32;

struct QuickNoteOverlayEditor {
    item_id: String,
    input: Entity<InputState>,
    _subscription: Subscription,
}

struct QuickNoteModal {
    editing_item_id: Option<String>,
    textarea: Entity<TextareaState>,
    theme: QuickNoteThemeId,
    color_panel_open: bool,
}

/// Thin disposable GPUI HUD view — zero SQL, zero filtering logic, zero unsafe code.
/// 1:1 minimalist recreation of Qollect's bright borderless stream + indented preview drawer.
pub struct QollectHudView {
    presenter: Arc<QollectPresenter>,
    shell_host: Arc<dyn HudShellHost>,
    settings_handles: Option<SettingsRuntimeHandles>,
    snapshot: Arc<ViewSnapshot>,
    focus_handle: FocusHandle,
    search_input: Entity<InputState>,
    _search_subscription: Subscription,
    tag_filter_search: Entity<InputState>,
    _tag_filter_search_sub: Subscription,
    preview_textarea: Entity<TextareaState>,
    synced_preview_text: String,
    glass_opacity: f32,
    scroll_handle: VirtualListScrollHandle,
    image_cache: Entity<RetainAllImageCache>,
    overlay_editor: Option<QuickNoteOverlayEditor>,
    tag_picker: Option<TagPickerState>,
    quick_note_modal: Option<QuickNoteModal>,
    context_menu: Option<CardContextMenuState>,
    email_modal: Option<EmailModalState>,
    share_modal: Option<ShareModalState>,
    ai_modal: Option<AiModalState>,
    lightbox: Option<LightboxState>,
    share_seq: u64,
    ai_seq: u64,
    pending_delete_id: Option<String>,
    pending_delete_seq: u64,
    last_quick_note_theme: QuickNoteThemeId,
    color_picker_item_id: Option<String>,
    preview_drawer_open: bool,
    type_filter_open: bool,
    tag_filter_open: bool,
    more_actions_open: bool,
    search_focused: bool,
    scrolled_past_top: bool,
    expanded_preview_id: Option<String>,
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

        let search_subscription = cx.subscribe_in(
            &search_input,
            window,
            |this, state, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    if this.suppress_search_change {
                        return;
                    }
                    let current = state.read(cx).value().to_string();
                    if current != this.snapshot.active_filter.input_query {
                        this.dispatch_intent(
                            PresenterAction::UpdateSearchInput(current),
                            window,
                            cx,
                        );
                    }
                }
                InputEvent::PressEnter { secondary, shift } => {
                    this.dispatch_intent(
                        PresenterAction::ConfirmPaste {
                            plain_text_only: *secondary || *shift,
                        },
                        window,
                        cx,
                    );
                }
                InputEvent::Focus => {
                    this.search_focused = true;
                    cx.notify();
                }
                InputEvent::Blur => {
                    this.search_focused = false;
                    cx.notify();
                }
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
        search_input.update(cx, |input, cx| {
            input.focus(window, cx);
        });

        let mut entity_watch_rx = presenter.subscribe();
        let _ = entity_watch_rx.borrow_and_update();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                if !entity_watch_rx.has_changed().unwrap_or(false) {
                    if this.update(cx, |_, _| {}).is_err() {
                        break;
                    }
                    continue;
                }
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
            preview_textarea,
            synced_preview_text: initial_preview_text,
            glass_opacity: DEFAULT_GLASS_OPACITY,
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
            last_quick_note_theme: QuickNoteThemeId::Sky,
            color_picker_item_id: None,
            preview_drawer_open,
            type_filter_open: false,
            tag_filter_open: false,
            more_actions_open: false,
            search_focused: false,
            scrolled_past_top: false,
            expanded_preview_id: None,
            auto_load_pending_for_len: None,
            toast_message: None,
            toast_seq: 0,
            suppress_search_change: false,
        }
    }

    pub fn snapshot(&self) -> Arc<ViewSnapshot> {
        Arc::clone(&self.snapshot)
    }

    pub fn set_settings_handles(&mut self, handles: SettingsRuntimeHandles) {
        self.settings_handles = Some(handles);
    }

    pub fn cached_image_count(&self, cx: &App) -> usize {
        self.image_cache.read(cx).len()
    }

    pub fn focus_search_box(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_input.update(cx, |input, cx| {
            input.focus(window, cx);
        });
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
        let surface_changed = next_snapshot.surface_mode != self.snapshot.surface_mode;
        let density_changed = next_snapshot.density != self.snapshot.density;
        let expected_input = next_snapshot.active_filter.input_query.clone();
        if Some(next_snapshot.cards.len()) != self.auto_load_pending_for_len {
            self.auto_load_pending_for_len = None;
        }
        self.snapshot = next_snapshot;

        if density_changed {
            let (win_w, win_h) = crate::host::window_size_for_density(self.snapshot.density);
            window.resize(size(px(win_w), px(win_h)));
            self.preview_drawer_open = self.snapshot.density == WindowDensity::Normal;
            self.more_actions_open = false;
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
        if self.expanded_preview_id != next_preview_id {
            self.expanded_preview_id = None;
        }
        let next_preview_text = self
            .snapshot
            .preview
            .as_ref()
            .map(resolve_preview_display_text)
            .unwrap_or_default();
        if self.expanded_preview_id.is_none() && next_preview_text != self.synced_preview_text {
            self.synced_preview_text = next_preview_text.clone();
            self.preview_textarea.update(cx, |ta, cx| {
                ta.set_value(next_preview_text, window, cx);
            });
        }

        cx.notify();
    }

    fn execute_shell_effects(
        &mut self,
        effects: Vec<ShellEffect>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for effect in effects {
            match effect {
                ShellEffect::HideWindow => self.shell_host.on_hide_window(),
                ShellEffect::TriggerForegroundAutoPaste => {
                    self.shell_host.on_trigger_foreground_auto_paste();
                }
                ShellEffect::ScrollToCardIndex(idx) => {
                    self.scroll_handle.scroll_to_item(idx, ScrollStrategy::Top);
                    cx.notify();
                }
                ShellEffect::FocusSearchInput => {
                    self.search_input.update(cx, |input, cx| {
                        input.focus(window, cx);
                    });
                }
                ShellEffect::ScheduleSearchCommit { seq, delay_ms } => {
                    cx.spawn_in(window, async move |this, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(delay_ms))
                            .await;
                        let _ = this.update_in(cx, |view, window, cx| {
                            view.dispatch_intent(
                                PresenterAction::CommitDebouncedSearch { seq },
                                window,
                                cx,
                            );
                        });
                    })
                    .detach();
                }
                ShellEffect::OpenQuickNoteOverlay { item_id } => {
                    let existing = self
                        .snapshot
                        .cards
                        .iter()
                        .find(|c| c.id == item_id)
                        .and_then(|c| c.user_note.clone())
                        .unwrap_or_default();
                    self.open_note_overlay(item_id, existing, window, cx);
                }
                ShellEffect::OpenQuickTagOverlay { item_ids } => {
                    let existing_tags = item_ids
                        .first()
                        .and_then(|first_id| self.snapshot.cards.iter().find(|c| &c.id == first_id))
                        .map(|c| c.tags.clone())
                        .unwrap_or_default();
                    self.overlay_editor = None;
                    self.tag_picker = Some(TagPickerState::new(
                        item_ids,
                        &existing_tags,
                        window,
                        cx,
                        |view, w, cx| {
                            let added = view
                                .tag_picker
                                .as_mut()
                                .map(|p| p.add_draft_tokens(w, cx))
                                .unwrap_or(false);
                            if added {
                                cx.notify();
                            } else {
                                view.handle_tag_picker_event(TagPickerEvent::Save, w, cx);
                            }
                        },
                    ));
                    cx.notify();
                }
                ShellEffect::ToastFeedback { message } => {
                    self.show_toast(message, window, cx);
                }
            }
        }
    }

    fn open_note_overlay(
        &mut self,
        item_id: String,
        initial_text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tag_picker = None;
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("输入备注，回车保存 (留空清除)...")
                .default_value(initial_text)
        });
        let id_for_sub = item_id.clone();
        let sub = cx.subscribe_in(
            &input,
            window,
            move |this, state, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    let raw = state.read(cx).value().to_string();
                    this.commit_note_overlay(id_for_sub.clone(), raw, window, cx);
                }
            },
        );
        input.update(cx, |inp, cx| inp.focus(window, cx));
        self.overlay_editor = Some(QuickNoteOverlayEditor { item_id, input, _subscription: sub });
        cx.notify();
    }

    fn commit_note_overlay(
        &mut self,
        item_id: String,
        raw: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.overlay_editor = None;
        let note = (!raw.trim().is_empty()).then_some(raw);
        self.dispatch_intent(PresenterAction::UpdateItemNote { item_id, note }, window, cx);
        self.focus_search_box(window, cx);
        cx.notify();
    }

    fn handle_tag_picker_event(
        &mut self,
        ev: TagPickerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match ev {
            TagPickerEvent::Close => {
                self.tag_picker = None;
                self.focus_search_box(window, cx);
                cx.notify();
            }
            TagPickerEvent::ToggleTag(tag) | TagPickerEvent::PromoteAiTag(tag) => {
                if let Some(p) = self.tag_picker.as_mut() {
                    p.toggle_tag(&tag);
                    cx.notify();
                }
            }
            TagPickerEvent::TriggerAiAutoTag => {
                if let Some(id) = self.tag_picker.as_ref().and_then(|p| p.item_ids.first().cloned()) {
                    self.tag_picker = None;
                    self.trigger_ai_tags_for_item_id(id, window, cx);
                }
            }
            TagPickerEvent::Save => {
                if let Some(picker) = self.tag_picker.take() {
                    let tags = picker.build_final_tags(cx);
                    for item_id in picker.item_ids {
                        self.dispatch_intent(
                            PresenterAction::SetItemTags { item_id, tags: tags.clone() },
                            window,
                            cx,
                        );
                    }
                    self.focus_search_box(window, cx);
                    cx.notify();
                }
            }
        }
    }

    fn handle_tag_filter_event(
        &mut self,
        ev: TagFilterEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match ev {
            TagFilterEvent::ToggleTag(tag) => {
                self.dispatch_intent(PresenterAction::ToggleTagFilter(tag), window, cx);
            }
            TagFilterEvent::ToggleMatchMode => {
                self.dispatch_intent(PresenterAction::ToggleTagMatchMode, window, cx);
            }
            TagFilterEvent::ClearTags => {
                self.dispatch_intent(PresenterAction::ClearTagFilters, window, cx);
            }
        }
    }

    fn show_toast(&mut self, message: String, window: &mut Window, cx: &mut Context<Self>) {
        self.toast_seq = self.toast_seq.wrapping_add(1);
        let seq = self.toast_seq;
        self.toast_message = Some(SharedString::from(message));
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(2600))
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.toast_seq == seq {
                    view.toast_message = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn open_quick_note_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_text_editor_modal(None, String::new(), window, cx);
    }

    fn open_text_editor_modal(
        &mut self,
        editing_item_id: Option<String>,
        initial_text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.overlay_editor = None;
        self.context_menu = None;
        self.email_modal = None;
        self.color_picker_item_id = None;
        let textarea = cx.new(|cx| {
            TextareaState::new(window, cx)
                .soft_wrap(true)
                .placeholder("输入文本内容...")
                .default_value(initial_text)
        });
        textarea.update(cx, |ta, cx| ta.focus(window, cx));
        self.quick_note_modal = Some(QuickNoteModal {
            editing_item_id,
            textarea,
            theme: self.last_quick_note_theme,
            color_panel_open: false,
        });
        cx.notify();
    }

    fn submit_quick_note_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(modal) = self.quick_note_modal.as_ref() else {
            return;
        };
        let content = modal.textarea.read(cx).value().to_string();
        if content.trim().is_empty() {
            return;
        }
        let editing_id = modal.editing_item_id.clone();
        let card_bg = modal.theme.card_bg_id().map(ToString::to_string);
        self.quick_note_modal = None;
        let action = if let Some(item_id) = editing_id {
            PresenterAction::UpdateItemContent { item_id, content }
        } else {
            PresenterAction::CreateQuickNote {
                content,
                card_bg,
                auto_favorite: true,
            }
        };
        self.dispatch_intent(action, window, cx);
        self.focus_search_box(window, cx);
        cx.notify();
    }

    fn open_email_modal_for_item(
        &mut self,
        item_id: String,
        item_summary: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        self.overlay_editor = None;
        self.quick_note_modal = None;
        let presenter = Arc::clone(&self.presenter);
        cx.spawn_in(window, async move |this, cx| {
            let cfg = cx
                .background_executor()
                .spawn(async move {
                    qollect_core::async_rt::block_on(async move {
                        presenter.load_email_relay_config_masked().await
                    })
                })
                .await;
            let _ = this.update_in(cx, |view, window, cx| {
                view.email_modal = Some(EmailModalState::new(
                    item_id,
                    item_summary,
                    &cfg,
                    window,
                    cx,
                ));
                cx.notify();
            });
        })
        .detach();
    }

    fn handle_email_modal_event(
        &mut self,
        ev: EmailModalEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match ev {
            EmailModalEvent::Close => {
                self.email_modal = None;
                self.focus_search_box(window, cx);
                cx.notify();
            }
            EmailModalEvent::ToggleMode => {
                if let Some(m) = self.email_modal.as_mut() {
                    m.config_mode = !m.config_mode;
                    cx.notify();
                }
            }
            EmailModalEvent::ToggleEnabled => {
                if let Some(m) = self.email_modal.as_mut() {
                    m.enabled = !m.enabled;
                    cx.notify();
                }
            }
            EmailModalEvent::CycleEncryption => {
                if let Some(m) = self.email_modal.as_mut() {
                    m.encryption = match m.encryption.as_str() {
                        "tls" => "starttls".to_string(),
                        "starttls" => "none".to_string(),
                        _ => "tls".to_string(),
                    };
                    cx.notify();
                }
            }
            EmailModalEvent::SaveConfig => {
                if let Some(cfg) = self.email_modal.as_ref().map(|m| m.build_config(cx)) {
                    if let Some(m) = self.email_modal.as_mut() {
                        m.config_mode = false;
                    }
                    self.dispatch_intent(
                        PresenterAction::SaveEmailRelayConfig { config: cfg },
                        window,
                        cx,
                    );
                }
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
                if let Some(action) = self.email_modal.as_ref().map(|m| m.build_send_action(cx)) {
                    self.email_modal = None;
                    self.dispatch_intent(action, window, cx);
                    self.focus_search_box(window, cx);
                    cx.notify();
                }
            }
        }
    }

    fn open_share_modal_for_item(
        &mut self,
        item_id: String,
        summary: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.share_seq = self.share_seq.wrapping_add(1);
        let seq = self.share_seq;
        self.share_modal = Some(ShareModalState::loading(seq, item_id.clone(), summary));
        cx.notify();
        let presenter = Arc::clone(&self.presenter);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    qollect_core::async_rt::block_on(async move {
                        presenter.prepare_share_modal(&item_id).await
                    })
                })
                .await;
            let _ = this.update_in(cx, |view, _, cx| {
                let Some(modal) = view.share_modal.as_mut().filter(|m| m.seq == seq) else { return };
                modal.phase = match res {
                    Ok(PreparedShareModal::LocalQr { qr_png_bytes, text }) => ShareModalPhase::LocalQr {
                        qr_image: ShareModalState::make_png_image(qr_png_bytes),
                        text,
                    },
                    Ok(PreparedShareModal::CloudReady { qr_png_bytes, download_url, ttl_seconds, filename }) => {
                        ShareModalPhase::CloudReady {
                            qr_image: ShareModalState::make_png_image(qr_png_bytes),
                            download_url,
                            ttl_seconds,
                            filename,
                        }
                    }
                    Ok(PreparedShareModal::NeedsPrivacyConfirm { content_type, filename, payload_bytes, relay_base_url, .. }) => {
                        ShareModalPhase::NeedsPrivacyConfirm { content_type, filename, payload_bytes, relay_base_url }
                    }
                    Err(message) => ShareModalPhase::Error { message },
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn handle_share_modal_event(&mut self, ev: ShareModalEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            ShareModalEvent::Close => {
                self.share_seq = self.share_seq.wrapping_add(1);
                self.share_modal = None;
                self.focus_search_box(window, cx);
                cx.notify();
            }
            ShareModalEvent::RetryPrepare => {
                if let Some((id, sum)) = self.share_modal.as_ref().map(|m| (m.item_id.clone(), m.item_summary.clone())) {
                    self.open_share_modal_for_item(id, sum, window, cx);
                }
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
                        qollect_core::async_rt::block_on(async move {
                            presenter.execute_cloud_share_upload(&item_id).await
                        })
                    }).await;
                    let _ = this.update_in(cx, |view, _, cx| {
                        let Some(modal) = view.share_modal.as_mut().filter(|m| m.seq == seq) else { return };
                        modal.phase = match res {
                            Ok(u) => ShareModalPhase::CloudReady {
                                qr_image: ShareModalState::make_png_image(u.qr_png_bytes),
                                download_url: u.download_url,
                                ttl_seconds: u.ttl_seconds,
                                filename,
                            },
                            Err(message) => ShareModalPhase::Error { message },
                        };
                        cx.notify();
                    });
                }).detach();
            }
        }
    }

    fn arm_or_confirm_delete(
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
                self.snapshot.preview.as_ref().map(|p| p.id.clone()).unwrap_or_else(|| "__focused".into())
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

    fn open_ai_assistant_for_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.snapshot.preview.as_ref() else { return };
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
        let Some(m) = self.ai_modal.as_mut() else { return };
        m.active_preset = preset;
        m.is_loading = true;
        m.error = None;
        let seq = m.seq;
        let source = m.source_text.clone();
        let mgr = Arc::clone(self.presenter.manager());
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx.background_executor().spawn(async move {
                qollect_core::async_rt::block_on(async move {
                    mgr.run_ai_assistant_action(&source, preset, custom.as_deref()).await
                })
            }).await;
            let _ = this.update_in(cx, |v, _, cx| {
                let Some(modal) = v.ai_modal.as_mut().filter(|m| m.seq == seq) else { return };
                modal.is_loading = false;
                match res {
                    Ok(out) => modal.output = Some(out),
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
                self.focus_search_box(window, cx);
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
            AiModalEvent::CopyOutput | AiModalEvent::PasteOutput => {
                let paste = matches!(ev, AiModalEvent::PasteOutput);
                if let Some(out) = self.ai_modal.as_ref().and_then(|m| m.output.clone()) {
                    if paste {
                        self.ai_modal = None;
                        self.dispatch_intent(PresenterAction::PasteQuickEntity { value: out }, window, cx);
                    } else {
                        let mgr = Arc::clone(self.presenter.manager());
                        cx.spawn_in(window, async move |this, cx| {
                            let _ = cx.background_executor().spawn(async move { qollect_core::async_rt::block_on(async move { mgr.copy_plain_text(&out).await }) }).await;
                            let _ = this.update_in(cx, |v, w, cx| v.show_toast("已复制 AI 生成结果".to_string(), w, cx));
                        }).detach();
                    }
                }
            }
            AiModalEvent::SaveAsFavorite => {
                if let Some(out) = self.ai_modal.as_ref().and_then(|m| m.output.clone()) {
                    self.ai_modal = None;
                    self.dispatch_intent(PresenterAction::CreateQuickNote { content: out, card_bg: Some("sky".into()), auto_favorite: true }, window, cx);
                    self.show_toast("已保存 AI 结果到收藏夹".to_string(), window, cx);
                }
            }
        }
    }

    fn trigger_ai_tags_for_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.snapshot.preview.as_ref().map(|p| p.id.clone()) {
            self.trigger_ai_tags_for_item_id(id, window, cx);
        }
    }

    fn trigger_ai_tags_for_item_id(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.show_toast("正在用 AI 生成标签与标题...".to_string(), window, cx);
        let mgr = Arc::clone(self.presenter.manager());
        cx.spawn_in(window, async move |this, cx| {
            let res = cx.background_executor().spawn(async move {
                qollect_core::async_rt::block_on(async move { mgr.generate_ai_tags_for_item(&id).await })
            }).await;
            let _ = this.update_in(cx, |v, w, cx| match res {
                Ok(tags) => {
                    v.show_toast(format!("AI 已生成 {} 个标签", tags.len()), w, cx);
                    v.dispatch_intent(PresenterAction::RefreshFromCore, w, cx);
                }
                Err(e) => v.show_toast(e, w, cx),
            });
        }).detach();
    }

    fn handle_lightbox_event(&mut self, ev: LightboxEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            LightboxEvent::Close => { self.lightbox = None; self.focus_search_box(window, cx); }
            LightboxEvent::ZoomIn => if let Some(lb) = self.lightbox.as_mut() { lb.adjust_zoom(0.25); }
            LightboxEvent::ZoomOut => if let Some(lb) = self.lightbox.as_mut() { lb.adjust_zoom(-0.25); }
            LightboxEvent::ZoomReset => if let Some(lb) = self.lightbox.as_mut() { lb.zoom = 1.0; }
            LightboxEvent::RevealInFolder => {
                if let Some(id) = self.lightbox.as_ref().map(|l| l.item_id.clone()) {
                    self.dispatch_intent(PresenterAction::RevealItemInFolder { item_id: id }, window, cx);
                }
            }
            LightboxEvent::SaveCopy => {
                if let Some(path) = self.lightbox.as_ref().map(|l| l.image_path.clone()) {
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
            }
        }
        cx.notify();
    }

    fn handle_multi_select_event(&mut self, ev: MultiSelectBarEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            MultiSelectBarEvent::MergePaste => self.dispatch_intent(PresenterAction::ConfirmMergeSelectedPaste { separator: None }, window, cx),
            MultiSelectBarEvent::CycleQueue => self.dispatch_intent(PresenterAction::CyclePasteQueueMode, window, cx),
            MultiSelectBarEvent::BatchTag => self.dispatch_intent(PresenterAction::RequestQuickTag, window, cx),
            MultiSelectBarEvent::BatchDelete => self.arm_or_confirm_delete(None, false, window, cx),
            MultiSelectBarEvent::ClearSelection => { self.pending_delete_id = None; self.dispatch_intent(PresenterAction::ClearSelection, window, cx); }
        }
    }

    fn expand_truncated_preview(&mut self, item_id: String, window: &mut Window, cx: &mut Context<Self>) {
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
        let is_multi = self.snapshot.selected_ids.len() >= 2;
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
            ContextMenuCommand::MergeSelectedPaste => self.dispatch_intent(PresenterAction::ConfirmMergeSelectedPaste { separator: None }, window, cx),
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

    fn close_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pending_delete_id = None;
        let closed = self.context_menu.take().is_some()
            || self.lightbox.take().is_some()
            || self.ai_modal.take().is_some()
            || self.share_modal.take().is_some()
            || self.email_modal.take().is_some()
            || self.quick_note_modal.take().is_some()
            || self.tag_picker.take().is_some()
            || self.overlay_editor.take().is_some()
            || self.color_picker_item_id.take().is_some();
        if closed {
            self.share_seq = self.share_seq.wrapping_add(1);
            self.ai_seq = self.ai_seq.wrapping_add(1);
            self.focus_search_box(window, cx);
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

    fn render_top_bar(&self, palette: &MacHudPalette, cx: &mut Context<Self>) -> impl IntoElement {
        let is_collection = self.snapshot.surface_mode == SurfaceMode::Collection;
        let is_mini = self.snapshot.density == WindowDensity::Mini;
        let is_always_on_top = self.shell_host.is_always_on_top();
        let has_type_filter = self.snapshot.active_filter.type_filter != ContentTypeFilter::All;

        v_flex()
            .w_full().bg(palette.window_bg)
            .child(
                h_flex().w_full().h(px(36.)).px(px(10.)).items_center().justify_between()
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
                                let pct = (next * 100.0).round() as i32;
                                this.show_toast(format!("窗口透明度 {pct}%"), window, cx);
                            }
                        }
                    }))
                    .child(self.render_icon_btn(
                        "btn-density-toggle", if is_mini { "expand" } else { "minimize-2" },
                        false, palette.text_secondary, palette,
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
                        h_flex().items_center().gap(px(2.))
                            .child(self.render_icon_btn(
                                "btn-quick-note-create", "square-pen", self.quick_note_modal.is_some(),
                                palette.text_secondary, palette,
                                cx.listener(|this, _, window, cx| this.open_quick_note_modal(window, cx)),
                            ))
                            .when(self.settings_handles.is_some(), |row| {
                                row.child(self.render_icon_btn(
                                    "btn-open-settings", "settings", false, palette.text_secondary, palette,
                                    cx.listener(|this, _, _, cx| {
                                        if let Some(ref handles) = this.settings_handles {
                                            handles.open_or_focus(cx);
                                        }
                                    }),
                                ))
                            })
                            .child(self.render_icon_btn(
                                "btn-always-on-top", "pin", is_always_on_top,
                                if is_always_on_top { palette.accent } else { palette.text_secondary }, palette,
                                cx.listener(|this, _, _, cx| {
                                    let next = !this.shell_host.is_always_on_top();
                                    this.shell_host.set_always_on_top(next);
                                    cx.notify();
                                }),
                            ))
                            .child(self.render_icon_btn(
                                "btn-minimize-hud", "minus", false, palette.text_secondary, palette,
                                cx.listener(|this, _, window, cx| {
                                    this.shell_host.on_hide_window();
                                    this.dispatch_intent(PresenterAction::SetPanelVisible(false), window, cx);
                                }),
                            ))
                            .child(self.render_icon_btn(
                                "btn-hide-to-tray", "x", false, palette.text_secondary, palette,
                                cx.listener(|this, _, window, cx| {
                                    this.shell_host.on_hide_window();
                                    this.dispatch_intent(PresenterAction::SetPanelVisible(false), window, cx);
                                }),
                            )),
                    ),
            )
            .child(
                h_flex().w_full().px(px(12.)).pb(px(8.)).items_center().gap(px(6.))
                    .child(
                        div().id("hud-search-scope").key_context(HUD_SEARCH_SCOPE_CONTEXT)
                            .flex_1().min_w_0().h(px(30.)).px(px(8.)).flex().items_center()
                            .rounded(px(7.)).bg(palette.input_bg).border_1().border_color(palette.input_border)
                            .child(Input::new(&self.search_input).id("hud-search-input").aria_label("Search clipboard history").appearance(false).bordered(false).cleanable(true).w_full()),
                    )
                    .child(
                        div().id("tab-collection").test_support().w(px(30.)).h(px(30.)).rounded(px(7.))
                            .border_1().border_color(if is_collection { palette.favorite_gold } else { palette.input_border })
                            .bg(if is_collection { palette.favorite_soft_bg } else { palette.window_bg })
                            .flex().items_center().justify_center().cursor_pointer().hover(|s| s.bg(palette.hover_pill_bg))
                            .on_click(cx.listener(|this, _, window, cx| this.dispatch_intent(PresenterAction::ToggleSurfaceMode, window, cx)))
                            .child(lucide_icon("star", 13.5, if is_collection { palette.favorite_gold } else { palette.text_secondary })),
                    )
                    .when(!self.snapshot.tag_facets.is_empty() || !self.snapshot.active_filter.selected_tags.is_empty(), |row| {
                        let tag_on = self.tag_filter_open || !self.snapshot.active_filter.selected_tags.is_empty();
                        row.child(
                            div().id("btn-tag-filter-menu").test_support().w(px(30.)).h(px(30.)).rounded(px(7.))
                                .border_1().border_color(if tag_on { palette.accent } else { palette.input_border })
                                .bg(if tag_on { palette.accent_soft_bg } else { palette.window_bg })
                                .flex().items_center().justify_center().cursor_pointer().hover(|s| s.bg(palette.hover_pill_bg))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.tag_filter_open = !this.tag_filter_open;
                                    cx.notify();
                                }))
                                .child(lucide_icon("tag", 13.0, if tag_on { palette.accent } else { palette.text_secondary })),
                        )
                    })
                    .child(
                        div().id("btn-type-filter-menu").test_support().w(px(30.)).h(px(30.)).rounded(px(7.))
                            .border_1().border_color(if has_type_filter || self.type_filter_open { palette.accent } else { palette.input_border })
                            .bg(if has_type_filter || self.type_filter_open { palette.accent_soft_bg } else { palette.window_bg })
                            .flex().items_center().justify_center().cursor_pointer().hover(|s| s.bg(palette.hover_pill_bg))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.type_filter_open = !this.type_filter_open;
                                cx.notify();
                            }))
                            .child(lucide_icon("layers", 13.5, if has_type_filter || self.type_filter_open { palette.accent } else { palette.text_secondary })),
                    ),
            )
            .when_some(
                extract_trailing_tag_prefix(&self.snapshot.active_filter.input_query).map(str::to_lowercase),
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
                                    .child(div().text_size(px(9.5)).text_color(palette.text_tertiary).child(f.count.to_string()))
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
                        h_flex().w_full().px(px(12.)).pb(px(6.)).items_center().gap(px(4.)).overflow_hidden()
                            .child(lucide_icon("clock", 10.5, palette.text_tertiary))
                            .children(self.snapshot.active_filter.recent_searches.iter().take(4).enumerate().map(|(ix, q)| {
                                let query = q.clone();
                                div().id(("recent-search", ix)).px(px(7.)).py(px(1.5)).rounded(px(99.))
                                    .bg(palette.chip_bg).text_size(px(11.)).text_color(palette.text_secondary)
                                    .cursor_pointer().hover(|s| s.bg(palette.accent_soft_bg))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                    .on_click(cx.listener(move |t, _, w, cx| {
                                        t.dispatch_intent(PresenterAction::SearchImmediate(query.clone()), w, cx);
                                    }))
                                    .child(q.clone())
                            })),
                    )
                },
            )
            .when(self.type_filter_open || has_type_filter, |col| col.child(self.render_type_filter_strip(palette, cx)))
            .when(
                !self.tag_filter_open && !self.snapshot.active_filter.selected_tags.is_empty(),
                |col| {
                    let match_all = self.snapshot.active_filter.tag_match_all;
                    let multi = self.snapshot.active_filter.selected_tags.len() >= 2;
                    col.child(
                        h_flex().w_full().px(px(12.)).pb(px(6.)).flex_wrap().items_center().gap(px(4.))
                            .when(multi, |r| r.child(
                                div().id("btn-active-tag-mode").px(px(5.)).py(px(1.5)).rounded(px(5.)).bg(palette.chip_bg)
                                    .text_size(px(9.5)).font_semibold().text_color(palette.accent).cursor_pointer()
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
            ("filter-type-all", "layout-grid", ContentTypeFilter::All),
            ("filter-type-text", "type", ContentTypeFilter::Text),
            ("filter-type-image", "image", ContentTypeFilter::Image),
            ("filter-type-link", "link", ContentTypeFilter::Link),
            ("filter-type-file", "file", ContentTypeFilter::File),
            ("filter-type-code", "code", ContentTypeFilter::Code),
        ];
        h_flex().w_full().px(px(12.)).pb(px(6.)).items_center().gap(px(4.))
            .children(specs.into_iter().map(|(id, icon, filter_val)| {
                let active = active_type == filter_val;
                div().id(id).test_support().w(px(26.)).h(px(24.)).rounded(px(6.))
                    .flex().items_center().justify_center().cursor_pointer()
                    .bg(if active { palette.accent_soft_bg } else { palette.chip_bg })
                    .hover(|s| s.bg(palette.hover_pill_bg))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.type_filter_open = false;
                        this.dispatch_intent(PresenterAction::SetTypeFilter(filter_val), window, cx);
                    }))
                    .child(lucide_icon(icon, 12.5, if active { palette.accent } else { palette.text_secondary }))
            }))
    }

    /// Unified soft centered floating modal for Note (`F2`) editing.
    fn render_overlay_bar(&self, overlay: &QuickNoteOverlayEditor, palette: &MacHudPalette, cx: &mut Context<Self>) -> impl IntoElement {
        let item_id_for_save = overlay.item_id.clone();
        let input_for_save = overlay.input.clone();
        div()
            .id("hud-quick-overlay").occlude().absolute().inset_0().size_full()
            .bg(rgba_alpha(0x000000, if palette.is_dark { 0.36 } else { 0.16 }))
            .flex().items_center().justify_center().px(px(16.))
            .on_mouse_down(MouseButton::Left, cx.listener(|t, _, w, cx| { cx.stop_propagation(); t.close_overlay(w, cx); }))
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(
                v_flex().w_full().max_w(px(320.)).p(px(14.)).gap(px(10.)).rounded(px(12.))
                    .bg(palette.drawer_bg).border_1().border_color(palette.input_border).shadow(palette.drawer_shadows())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        h_flex().w_full().items_center().justify_between()
                            .child(div().text_size(px(12.5)).font_semibold().text_color(palette.text_primary).child("备注"))
                            .child(
                                div().id("btn-overlay-cancel").test_support().w(px(24.)).h(px(24.)).rounded(px(99.))
                                    .bg(palette.chip_bg).flex().items_center().justify_center().cursor_pointer()
                                    .hover(|s| s.bg(palette.hover_pill_bg))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                    .on_click(cx.listener(|t, _, w, cx| { cx.stop_propagation(); t.close_overlay(w, cx); }))
                                    .child(lucide_icon("x", 12.0, palette.text_secondary)),
                            ),
                    )
                    .child(
                        div().w_full().h(px(32.)).px(px(9.)).rounded(px(8.)).bg(palette.input_bg).border_1().border_color(palette.input_border).flex().items_center()
                            .child(Input::new(&overlay.input).id("hud-overlay-input").aria_label("备注").appearance(false).bordered(false).w_full()),
                    )
                    .child(
                        h_flex().w_full().items_center().justify_end().pt(px(2.))
                            .child(
                                div().id("btn-overlay-save").test_support().h(px(26.)).px(px(14.)).rounded(px(99.))
                                    .bg(palette.accent).flex().items_center().justify_center().cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                    .on_click(cx.listener(move |t, _, w, cx| {
                                        cx.stop_propagation();
                                        let val = input_for_save.read(cx).value().to_string();
                                        t.commit_note_overlay(item_id_for_save.clone(), val, w, cx);
                                    }))
                                    .child(lucide_icon("check", 13.0, palette.text_on_accent)),
                            ),
                    ),
            )
    }

    // -----------------------------------------------------------------------
    // 2. Seamless Gapless History Stream vs Distinct Collection Card Stream
    // -----------------------------------------------------------------------

    fn render_virtual_stream(
        &self,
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
                .bg(palette.window_bg)
                .items_center()
                .justify_center()
                .gap(px(8.))
                .child(lucide_icon(if has_filters { "search-x" } else { "inbox" }, 22.0, palette.text_tertiary))
                .child(div().text_size(px(12.5)).text_color(palette.text_tertiary).child(empty_msg))
                .when_some(err_opt, |col, err| col.child(div().px(px(20.)).text_size(px(11.)).text_color(palette.danger_fg).child(err)))
                .when(has_filters, |col| {
                    col.child(
                        div().id("btn-empty-clear-filters").px(px(12.)).py(px(5.)).rounded(px(99.))
                            .bg(palette.accent_soft_bg).text_size(px(11.5)).text_color(palette.accent).cursor_pointer()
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
            .bg(palette.window_bg)
            .overflow_hidden()
            .child(
                v_virtual_list(
                    entity,
                    "hud-card-virtual-list",
                    item_sizes,
                    |view, visible_range: Range<usize>, window, cx| {
                        // Infinite scroll: automatically fetch next page near bottom with zero button clutter
                        view.maybe_trigger_auto_load_more(visible_range.end, window, cx);
                        // Track scroll depth to reveal floating Back-to-Top (`↑`) button
                        let past_top = visible_range.start >= 4;
                        if past_top != view.scrolled_past_top {
                            view.scrolled_past_top = past_top;
                            cx.notify();
                        }
                        // Bound decoded GPU image cache strictly to 32 active frames while scrolling
                        if view.image_cache.read(cx).len() > MAX_HUD_CACHED_IMAGES {
                            view.image_cache.update(cx, |cache, cx| cache.clear(window, cx));
                        }
                        let pal = MacHudPalette::resolve(cx.theme().is_dark(), view.glass_opacity);
                        let is_coll = view.snapshot.surface_mode == SurfaceMode::Collection;
                        let mut rows = Vec::with_capacity(visible_range.len());
                        for ix in visible_range {
                            if let Some(card) = view.snapshot.cards.get(ix).cloned() {
                                if is_coll {
                                    rows.push(view.render_collection_card(ix, &card, &pal, cx));
                                } else {
                                    rows.push(view.render_history_row(ix, &card, &pal, cx));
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
        &self,
        ix: usize,
        card: &CardViewModel,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let card_id_for_fav = card.id.clone();
        let card_id_for_select = card.id.clone();
        let card_id_for_color = card.id.clone();
        let card_id_for_reveal = card.id.clone();
        let card_id_for_open = card.id.clone();
        let color_picker_open = self.color_picker_item_id.as_deref() == Some(card.id.as_str());
        let row_height = estimate_row_height_px(card, false, color_picker_open);
        let type_icon =
            MacHudPalette::type_icon_name(&card.item_type, card.code_language.as_deref());
        let group_name = SharedString::from(format!("hud-row-group-{ix}"));
        let is_image_row = card.item_type == "image" && card.thumbnail_path.is_some();
        let can_reveal = card.item_type == "image" || card.item_type == "file";
        let can_open = card.item_type == "link" || card.item_type == "file";
        let snippet_line = collapse_whitespace_snippet(&card.snippet, 76);
        let has_extra = !is_image_row
            && (card.user_note.is_some() || !card.tags.is_empty() || !card.quick_entities.is_empty());
        let custom_tint = palette.card_bg_tint(card.card_background.as_deref());

        let card_for_ctx = card.clone();
        let bg = if card.is_selected {
            palette.row_selected_bg
        } else if let Some(tint) = custom_tint {
            tint
        } else if card.is_collection_favorite {
            palette.favorite_row_bg
        } else if card.is_focused {
            palette.row_focused_bg
        } else {
            palette.window_bg
        };
        let row_border = if card.is_collection_favorite && custom_tint.is_none() {
            palette.favorite_row_border
        } else {
            palette.hairline
        };

        let headline = card
            .ai_title
            .as_deref()
            .or_else(|| card.link_summary.as_ref().map(|l| l.domain.as_str()))
            .or_else(|| card.file_summary.as_ref().map(|f| f.primary_name.as_str()))
            .unwrap_or(if is_image_row {
                "[图片]"
            } else {
                card.snippet.as_str()
            });

        let mut pill = h_flex()
            .flex_shrink_0()
            .h(px(23.))
            .px(px(2.))
            .items_center()
            .gap(px(1.5))
            .rounded(px(7.))
            .bg(palette.drawer_bg)
            .border_1()
            .border_color(palette.input_border);
        if can_open {
            pill = pill.child(self.render_hover_pill_btn(
                ("btn-card-open", ix),
                "external-link",
                false,
                palette.text_secondary,
                palette,
                cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.dispatch_intent(
                        PresenterAction::OpenItemTarget {
                            item_id: card_id_for_open.clone(),
                        },
                        window,
                        cx,
                    );
                }),
            ));
        }
        if can_reveal {
            pill = pill.child(self.render_hover_pill_btn(
                ("btn-card-reveal", ix),
                "folder-open",
                false,
                palette.text_secondary,
                palette,
                cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.dispatch_intent(
                        PresenterAction::RevealItemInFolder {
                            item_id: card_id_for_reveal.clone(),
                        },
                        window,
                        cx,
                    );
                }),
            ));
        }
        pill = pill
            .child(self.render_hover_pill_btn(
                ("btn-card-color", ix),
                "palette",
                color_picker_open || custom_tint.is_some(),
                if color_picker_open {
                    palette.accent
                } else {
                    palette.text_secondary
                },
                palette,
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if this.color_picker_item_id.as_deref() == Some(card_id_for_color.as_str()) {
                        this.color_picker_item_id = None;
                    } else {
                        this.color_picker_item_id = Some(card_id_for_color.clone());
                    }
                    cx.notify();
                }),
            ))
            .child(self.render_hover_pill_btn(
                ("btn-card-fav", ix),
                "star",
                card.is_collection_favorite,
                if card.is_collection_favorite {
                    palette.favorite_gold
                } else {
                    palette.text_secondary
                },
                palette,
                cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.dispatch_intent(
                        PresenterAction::ToggleCollectionFavorite {
                            item_id: Some(card_id_for_fav.clone()),
                        },
                        window,
                        cx,
                    );
                }),
            ));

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
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                cx.stop_propagation();
                this.color_picker_item_id = None;
                this.context_menu = Some(CardContextMenuState::from_card(ix, &card_for_ctx, ev.position));
                cx.notify();
            }))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if event.modifiers().shift {
                    this.dispatch_intent(PresenterAction::SelectRangeTo { item_id: card_id_for_select.clone() }, window, cx);
                } else if event.modifiers().control || event.modifiers().alt {
                    this.dispatch_intent(PresenterAction::ToggleSelectItem(card_id_for_select.clone()), window, cx);
                } else if event.click_count() >= 2 {
                    this.dispatch_intent(PresenterAction::QuickPasteById { item_id: card_id_for_select.clone(), plain_text_only: false }, window, cx);
                } else {
                    if this.snapshot.density == WindowDensity::Normal {
                        this.preview_drawer_open = true;
                    }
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
                                        .flex_shrink_0().w(px(16.)).h(px(16.)).rounded(px(4.))
                                        .border_1().border_color(if card.is_selected { palette.accent } else { palette.input_border })
                                        .bg(if card.is_selected { palette.accent } else { palette.window_bg })
                                        .flex().items_center().justify_center()
                                        .child(if let Some(q) = card.queue_badge {
                                            div().text_size(px(9.5)).font_semibold().text_color(palette.text_on_accent).child(q.to_string()).into_any_element()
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
                                    .text_size(px(11.5))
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
                                    && !(self.snapshot.density == WindowDensity::Mini && (can_open || can_reveal)),
                                |row| {
                                    row.child(
                                        div()
                                            .max_w(px(if self.snapshot.density == WindowDensity::Mini { 58. } else { 96. }))
                                            .truncate()
                                            .text_size(px(11.))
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
                // Full-width rounded image preview banner (1:1 matching legacy `CompactCard` & screenshot #4/#5)
                self.render_card_thumbnail(ix, thumb_path, palette)
            } else {
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap(px(8.))
                    .overflow_hidden()
                    .when_some(card.color_swatch.as_ref(), |row, swatch| {
                        row.child(render_swatch_chip(swatch, cx))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.))
                            .text_color(if snippet_line.is_empty() {
                                palette.text_tertiary
                            } else {
                                palette.text_primary
                            })
                            .child(if snippet_line.is_empty() {
                                "（空白记录）".to_string()
                            } else {
                                snippet_line
                            }),
                    )
                    .into_any_element()
            })
            .when(has_extra, |col| {
                let mut quick_btns = Vec::new();
                for (e_ix, entity) in card.quick_entities.iter().take(2).enumerate() {
                    quick_btns.push(self.render_quick_entity_button(
                        ("card-entity", ix * 10 + e_ix),
                        entity,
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
                                    .px(px(5.)).py(px(1.)).rounded(px(4.))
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
                                .text_size(px(10.)).text_color(palette.text_secondary)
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
                            row.child(div().px(px(4.)).py(px(1.)).rounded(px(99.)).bg(palette.chip_bg).text_size(px(9.5)).text_color(palette.text_tertiary).child(format!("+{}", card.tags.len() - 2)))
                        })
                        .children(quick_btns),
                )
            })
            .into_any_element()
    }

    fn render_hover_pill_btn(
        &self, id: impl Into<ElementId>, icon: &'static str, active: bool, color: Hsla, palette: &MacHudPalette,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> gpui_kit::AnyElement {
        div().id(id).test_support().w(px(19.)).h(px(19.)).rounded(px(5.)).border_1()
            .border_color(if active { palette.accent } else { palette.hairline })
            .bg(if active { palette.accent_soft_bg } else { palette.drawer_bg })
            .flex().items_center().justify_center().cursor_pointer().hover(|s| s.bg(palette.hover_pill_bg))
            .on_click(on_click).child(lucide_icon(icon, 10.5, color)).into_any_element()
    }

    fn render_card_color_strip(
        &self,
        row_ix: usize,
        item_id: &str,
        active_bg: Option<&str>,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active_norm = active_bg.unwrap_or("default");
        h_flex()
            .id(("card-color-strip", row_ix))
            .w_full()
            .h(px(24.))
            .justify_end()
            .items_center()
            .gap(px(6.))
            .children(CARD_BG_PRESETS.iter().enumerate().map(|(c_ix, (bg_id, hex))| {
                let is_active = active_norm == *bg_id;
                let id_for_click = item_id.to_string();
                let bg_for_click = (*bg_id).to_string();
                div()
                    .id(("card-bg-dot", row_ix * 10 + c_ix))
                    .test_support()
                    .w(px(16.))
                    .h(px(16.))
                    .rounded(px(99.))
                    .bg(rgba_alpha(*hex, 1.0))
                    .border_1()
                    .border_color(if is_active {
                        palette.accent
                    } else {
                        palette.input_border
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.color_picker_item_id = None;
                        this.dispatch_intent(
                            PresenterAction::SetItemCardBackground {
                                item_id: id_for_click.clone(),
                                background_id: bg_for_click.clone(),
                            },
                            window,
                            cx,
                        );
                    }))
                    .when(is_active, |dot| {
                        dot.child(lucide_icon("check", 9.0, palette.text_primary))
                    })
            }))
    }

    /// Distinct Collection card layout (soft bordered rounded cards with tags, tint & 2-line preview).
    fn render_collection_card(
        &self,
        ix: usize,
        card: &CardViewModel,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let card_id_for_fav = card.id.clone();
        let type_icon =
            MacHudPalette::type_icon_name(&card.item_type, card.code_language.as_deref());
        let is_image = card.item_type == "image" && card.thumbnail_path.is_some();
        let text_body = if is_image {
            card.image_ocr_preview.as_deref().unwrap_or("[图片]")
        } else {
            card.snippet.as_str()
        };
        let two_line = collapse_whitespace_snippet(text_body, 92);
        let card_bg = palette
            .card_bg_tint(card.card_background.as_deref())
            .unwrap_or(if card.is_focused {
                palette.row_focused_bg
            } else {
                palette.collection_card_bg
            });

        let card_for_ctx = card.clone();
        let card_id_for_coll_paste = card.id.clone();
        div()
            .id(("hud-card", ix))
            .test_support()
            .aria_label(SharedString::from(two_line.clone()))
            .w_full()
            .h(px(COLLECTION_CARD_HEIGHT_PX))
            .px(px(10.))
            .py(px(4.))
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                cx.stop_propagation();
                this.context_menu = Some(CardContextMenuState::from_card(ix, &card_for_ctx, ev.position));
                cx.notify();
            }))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if event.modifiers().shift {
                    this.dispatch_intent(PresenterAction::SelectRangeTo { item_id: card_id_for_coll_paste.clone() }, window, cx);
                } else if event.modifiers().control || event.modifiers().alt {
                    this.dispatch_intent(PresenterAction::ToggleSelectItem(card_id_for_coll_paste.clone()), window, cx);
                } else if event.click_count() >= 2 {
                    this.dispatch_intent(
                        PresenterAction::QuickPasteById {
                            item_id: card_id_for_coll_paste.clone(),
                            plain_text_only: false,
                        },
                        window,
                        cx,
                    );
                } else {
                    if this.snapshot.density == WindowDensity::Normal {
                        this.preview_drawer_open = true;
                    }
                    this.dispatch_intent(PresenterAction::FocusIndex(ix), window, cx);
                }
            }))
            .child(
                v_flex().size_full().px(px(10.)).py(px(8.)).gap(px(5.)).rounded(px(10.))
                    .bg(if card.is_selected { palette.row_selected_bg } else { card_bg }).border_1()
                    .border_color(if card.is_selected || card.is_focused { palette.accent } else { palette.collection_card_border })
                    .shadow(palette.collection_card_shadows()).cursor_pointer().overflow_hidden()
                    .child(
                        h_flex().w_full().items_center().justify_between()
                            .child(
                                h_flex().items_center().gap(px(5.))
                                    .child(lucide_icon(type_icon, 11.0, palette.favorite_gold))
                                    .child(div().text_size(px(11.)).text_color(palette.text_tertiary).child(card.time_label.clone()))
                                    .children(card.tags.iter().take(2).enumerate().map(|(t_ix, raw_t)| {
                                        let (lbl, is_ai) = parse_display_tag(raw_t);
                                        let tv = lbl.to_string();
                                        h_flex().id(("coll-tag", ix * 10 + t_ix)).px(px(5.)).py(px(1.)).gap(px(2.)).items_center().rounded(px(99.)).bg(palette.chip_bg)
                                            .text_size(px(10.)).text_color(palette.text_secondary).cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                            .on_click(cx.listener(move |t, _, w, cx| {
                                                cx.stop_propagation();
                                                t.dispatch_intent(PresenterAction::ToggleTagFilter(tv.clone()), w, cx);
                                            }))
                                            .when(is_ai, |r| r.child(lucide_icon("sparkles", 8.5, palette.text_tertiary)))
                                            .child(lbl.to_string())
                                    })),
                            )
                            .child(
                                div().id(("btn-card-fav", ix)).test_support().cursor_pointer()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.dispatch_intent(PresenterAction::ToggleCollectionFavorite { item_id: Some(card_id_for_fav.clone()) }, window, cx);
                                    }))
                                    .child(lucide_icon("star", 11.5, palette.favorite_gold)),
                            ),
                    )
                    .child(if let Some(thumb) = card.thumbnail_path.as_deref().filter(|_| card.item_type == "image") {
                        h_flex().flex_1().w_full().min_w_0().gap(px(8.)).items_center().overflow_hidden()
                            .child(
                                div().w(px(56.)).h(px(46.)).rounded(px(6.)).bg(palette.input_bg).overflow_hidden().flex_shrink_0()
                                    .when(self.snapshot.is_panel_visible, |el| {
                                        el.child(img(PathBuf::from(thumb)).image_cache(&self.image_cache).id(("coll-thumb", ix)).size_full().object_fit(ObjectFit::Cover))
                                    }),
                            )
                            .child(div().flex_1().min_w_0().max_h(px(36.)).overflow_hidden().text_size(px(12.)).line_height(px(18.)).text_color(palette.text_secondary).child(two_line))
                            .into_any_element()
                    } else {
                        div().flex_1().min_w_0().max_h(px(36.)).overflow_hidden()
                            .text_size(px(12.5)).line_height(px(18.)).text_color(palette.text_primary)
                            .child(two_line)
                            .into_any_element()
                    }),
            )
            .into_any_element()
    }

    fn render_card_thumbnail(&self, ix: usize, thumb_path: &str, palette: &MacHudPalette) -> gpui_kit::AnyElement {
        let fg_muted = palette.text_tertiary;
        let is_visible = self.snapshot.is_panel_visible;
        div()
            .id(("hud-card-thumb-box", ix)).test_support().w_full().h(px(80.)).rounded(px(8.))
            .border_1().border_color(palette.hairline).bg(palette.input_bg).overflow_hidden()
            .when(is_visible, |box_el| {
                box_el.child(
                    img(PathBuf::from(thumb_path)).image_cache(&self.image_cache).id(("hud-card-thumb-img", ix))
                        .size_full().rounded(px(8.)).object_fit(ObjectFit::Cover)
                        .with_loading(move || div().size_full().flex().items_center().justify_center().text_size(px(11.)).text_color(fg_muted).child("加载图片...").into_any_element())
                        .with_fallback(move || div().size_full().flex().items_center().justify_center().text_size(px(11.)).text_color(fg_muted).child("[图片]").into_any_element()),
                )
            })
            .into_any_element()
    }

    /// Full-window in-place QuickNoteOverlay 1:1 matching `QuickNoteOverlay.jsx` & screenshots #1/#2.
    fn render_quick_note_overlay(
        &self,
        modal: &QuickNoteModal,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (card_bg, card_fg, card_muted) = modal.theme.resolve(palette.is_dark, self.glass_opacity);
        let has_content = !modal.textarea.read(cx).value().trim().is_empty();
        let circle_bg = if palette.is_dark { rgba_alpha(0xFFFFFF, 0.08) } else { rgba_alpha(0xFFFFFF, 0.56) };

        let header_title = if modal.editing_item_id.is_some() {
            "编辑原文"
        } else {
            "快捷记录 · 自动保存到收藏夹"
        };
        let circle_btn = |id: &'static str, icon: &'static str| {
            div()
                .id(id).test_support().w(px(28.)).h(px(28.)).rounded(px(99.))
                .bg(circle_bg).border_1().border_color(palette.input_border)
                .flex().items_center().justify_center().cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(lucide_icon(icon, 13.5, card_muted))
        };

        v_flex()
            .id("hud-quick-note-modal").key_context(HUD_QUICK_NOTE_CONTEXT).test_support()
            .occlude().absolute().inset_0().size_full().bg(card_bg).text_color(card_fg)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_action(cx.listener(|this, _: &HudSaveQuickNote, window, cx| {
                cx.stop_propagation();
                this.submit_quick_note_modal(window, cx);
            }))
            .on_action(cx.listener(|this, _: &HudSmartEscape, window, cx| {
                cx.stop_propagation();
                this.close_overlay(window, cx);
            }))
            .child(
                h_flex().w_full().h(px(44.)).px(px(14.)).items_center().justify_between()
                    .child(div().text_size(px(12.)).font_semibold().text_color(card_muted).child(header_title))
                    .child(div().flex_1().h_full().window_control_area(WindowControlArea::Drag))
                    .child(
                        h_flex().items_center().gap(px(6.))
                            .child(circle_btn("btn-quick-note-palette", "palette").on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                if let Some(m) = this.quick_note_modal.as_mut() {
                                    m.color_panel_open = !m.color_panel_open;
                                    cx.notify();
                                }
                            })))
                            .child(circle_btn("btn-quick-note-close", "x").on_click(cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.close_overlay(window, cx);
                            }))),
                    ),
            )
            .child(
                div().flex_1().w_full().px(px(14.)).py(px(4.)).overflow_hidden().child(
                    Textarea::new(&modal.textarea).appearance(false).bordered(false).h_full(),
                ),
            )
            .child(
                h_flex().w_full().h(px(46.)).px(px(14.)).items_center().justify_between()
                    .border_t_1().border_color(palette.hairline)
                    .child(div().text_size(px(10.5)).text_color(card_muted).child("Ctrl+Enter 保存 · Enter 换行 · Esc 返回"))
                    .child(
                        div()
                            .id("btn-quick-note-save").test_support().h(px(28.)).px(px(16.)).rounded(px(99.))
                            .bg(palette.accent).opacity(if has_content { 1.0 } else { 0.52 })
                            .flex().items_center().justify_center().text_size(px(11.5)).font_semibold()
                            .text_color(palette.text_on_accent).cursor_pointer()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.submit_quick_note_modal(window, cx);
                            }))
                            .child("保存"),
                    ),
            )
            .when(modal.color_panel_open, |overlay| {
                overlay.child(
                    h_flex()
                        .id("hud-quick-note-palette-panel").test_support()
                        .absolute().top(px(46.)).right(px(48.)).px(px(8.)).py(px(7.)).gap(px(7.))
                        .rounded(px(99.)).bg(palette.drawer_bg).border_1().border_color(palette.input_border)
                        .shadow(palette.drawer_shadows())
                        .children(QuickNoteThemeId::ALL.into_iter().map(|theme_id| {
                            let is_active = modal.theme == theme_id;
                            div()
                                .id(("quick-note-dot", theme_id as usize)).test_support()
                                .w(px(20.)).h(px(20.)).rounded(px(99.))
                                .bg(theme_id.swatch(palette.is_dark))
                                .border_1().border_color(if is_active { palette.accent } else { palette.hairline })
                                .flex().items_center().justify_center().cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.last_quick_note_theme = theme_id;
                                    if let Some(m) = this.quick_note_modal.as_mut() {
                                        m.theme = theme_id;
                                        m.color_panel_open = false;
                                    }
                                    cx.notify();
                                }))
                                .when(is_active, |dot| dot.child(lucide_icon("check", 11.0, palette.text_on_accent)))
                        })),
                )
            })
    }

    fn render_quick_entity_button(
        &self,
        id: (&'static str, usize),
        entity: &QuickEntity,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let prefix = match entity.kind {
            QuickEntityKind::VerificationCode => "验证码",
            QuickEntityKind::MeetingId => "会议号",
            QuickEntityKind::Url => "链接",
            QuickEntityKind::Email => "邮箱",
        };
        let label = format!("{prefix} {}", entity.value);
        let value_to_paste = entity.value.clone();
        div()
            .id(id)
            .test_support()
            .px(px(6.))
            .py(px(1.))
            .rounded(px(4.))
            .bg(palette.accent_soft_bg)
            .text_size(px(10.5))
            .text_color(palette.accent)
            .cursor_pointer()
            .hover(|s| s.bg(palette.hover_pill_bg))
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
            .child(label)
            .into_any_element()
    }

    // -----------------------------------------------------------------------
    // 3. Indented White Overlay Preview Drawer (1:1 matching reference screenshot #2)
    // -----------------------------------------------------------------------

    fn render_indented_preview_drawer(
        &self,
        preview: &PreviewViewModel,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let item_id = preview.id.clone();
        let type_label = MacHudPalette::type_display_label(&preview.item_type, preview.code_language.as_deref());

        v_flex()
            .id("hud-preview-pane").test_support().occlude().absolute()
            .top(px(36.)).bottom_0().left(px(58.)).right_0()
            .rounded_tl(px(12.)).bg(palette.drawer_bg)
            .border_l_1().border_t_1().border_color(palette.hairline)
            .shadow(palette.drawer_shadows()).overflow_hidden()
            .child(
                h_flex().w_full().h(px(42.)).px(px(12.)).items_center().justify_between()
                    .border_b_1().border_color(palette.hairline)
                    .child(
                        h_flex().min_w_0().flex_1().items_center().gap(px(8.)).overflow_hidden()
                            .child(self.render_icon_btn("btn-preview-back", "arrow-left", false, palette.text_secondary, palette, cx.listener(|this, _, _, cx| {
                                this.preview_drawer_open = false;
                                this.more_actions_open = false;
                                cx.notify();
                            })))
                            .child(
                                h_flex().items_center().gap(px(6.))
                                    .child(div().px(px(8.)).py(px(2.)).rounded(px(99.)).bg(palette.accent_soft_bg).text_size(px(11.5)).text_color(palette.accent).child(type_label))
                                    .when(!preview.source_app.is_empty(), |row| {
                                        row.child(div().w(px(1.)).h(px(11.)).bg(palette.input_border))
                                            .child(div().truncate().text_size(px(12.)).text_color(palette.text_secondary).child(preview.source_app.clone()))
                                    }),
                            ),
                    )
                    .child(
                        h_flex().flex_shrink_0().items_center().gap(px(4.))
                            .child(self.render_icon_btn("btn-preview-paste", "copy", false, palette.text_secondary, palette, cx.listener(|this, _, window, cx| {
                                this.dispatch_intent(PresenterAction::ConfirmPaste { plain_text_only: false }, window, cx);
                            })))
                            .child(self.render_icon_btn(
                                "btn-preview-fav", "star", preview.is_collection_favorite,
                                if preview.is_collection_favorite { palette.favorite_gold } else { palette.text_secondary },
                                palette,
                                cx.listener(move |this, _, window, cx| {
                                    this.dispatch_intent(PresenterAction::ToggleCollectionFavorite { item_id: Some(item_id.clone()) }, window, cx);
                                }),
                            ))
                            .child(
                                div().id("btn-preview-delete").test_support().w(px(26.)).h(px(26.)).rounded(px(6.))
                                    .flex().items_center().justify_center().cursor_pointer()
                                    .hover(|s| s.bg(palette.danger_hover_bg))
                                    .on_click(cx.listener(|this, _, window, cx| this.arm_or_confirm_delete(None, false, window, cx)))
                                    .child(lucide_icon("trash", 13.5, if self.pending_delete_id.is_some() { palette.danger_fg } else { palette.text_secondary })),
                            ),
                    ),
            )
            .child(
                h_flex().w_full().px(px(16.)).pt(px(8.)).pb(px(4.)).items_center().justify_between()
                    .child(
                        h_flex().flex_wrap().items_center().gap(px(4.))
                            .when(!preview.source_app.is_empty(), |row| {
                                row.child(div().px(px(7.)).py(px(1.5)).rounded(px(5.)).bg(palette.chip_bg).text_size(px(11.)).text_color(palette.text_secondary).child(preview.source_app.clone()))
                            })
                            .children(preview.tags.iter().enumerate().map(|(t_ix, raw_t)| {
                                let (lbl, is_ai) = parse_display_tag(raw_t);
                                let filter_tag = lbl.to_string();
                                let item_id_rem = preview.id.clone();
                                let remaining_tags: Vec<String> = preview.tags.iter().enumerate().filter(|(i, _)| *i != t_ix).map(|(_, s)| s.clone()).collect();
                                h_flex().id(("preview-tag-chip", t_ix)).px(px(6.)).py(px(1.5)).gap(px(3.)).items_center().rounded(px(99.))
                                    .bg(if is_ai { palette.input_bg } else { palette.chip_bg }).border_1().border_color(palette.hairline)
                                    .text_size(px(10.5)).text_color(palette.text_secondary).cursor_pointer()
                                    .on_click(cx.listener(move |t, _, w, cx| {
                                        t.preview_drawer_open = false;
                                        t.dispatch_intent(PresenterAction::ToggleTagFilter(filter_tag.clone()), w, cx);
                                    }))
                                    .when(is_ai, |r| r.child(lucide_icon("sparkles", 9.0, palette.text_tertiary)))
                                    .child(lbl.to_string())
                                    .child(
                                        div().id(("preview-tag-del", t_ix)).cursor_pointer().hover(|s| s.text_color(palette.danger_fg))
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                            .on_click(cx.listener(move |t, _, w, cx| {
                                                cx.stop_propagation();
                                                t.dispatch_intent(PresenterAction::SetItemTags { item_id: item_id_rem.clone(), tags: remaining_tags.clone() }, w, cx);
                                            }))
                                            .child(lucide_icon("x", 9.0, palette.text_tertiary)),
                                    )
                            })),
                    )
                    .child(self.render_icon_btn("btn-preview-tag", "plus", false, palette.text_tertiary, palette, cx.listener(|this, _, window, cx| {
                        this.dispatch_intent(PresenterAction::RequestQuickTag, window, cx);
                    }))),
            )
            .when_some(preview.color_swatch.as_ref(), |col, swatch| {
                let specs = [("btn-swatch-hex", swatch.hex.clone()), ("btn-swatch-rgb", swatch.rgb.clone()), ("btn-swatch-hsl", swatch.hsl.clone())];
                col.child(
                    h_flex().px(px(16.)).pb(px(4.)).items_center().gap(px(6.))
                        .child(render_swatch_chip(swatch, cx))
                        .children(specs.into_iter().map(|(id, val)| {
                            let click_val = val.clone();
                            div().id(id).test_support().px(px(6.)).py(px(2.)).rounded(px(5.))
                                .bg(palette.chip_bg).text_size(px(11.)).text_color(palette.text_secondary)
                                .cursor_pointer().hover(|s| s.bg(palette.accent_soft_bg))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.dispatch_intent(PresenterAction::PasteQuickEntity { value: click_val.clone() }, window, cx);
                                }))
                                .child(val)
                        })),
                )
            })
            .when(!preview.quick_entities.is_empty(), |col| {
                let mut btns = Vec::with_capacity(preview.quick_entities.len());
                for (ix, entity) in preview.quick_entities.iter().enumerate() {
                    btns.push(self.render_quick_entity_button(("preview-entity", ix), entity, palette, cx));
                }
                col.child(h_flex().px(px(16.)).pb(px(4.)).flex_wrap().items_center().gap(px(4.)).children(btns))
            })
            .child(self.render_drawer_body(preview, palette, cx))
            .child(
                h_flex().w_full().px(px(16.)).pb(px(6.)).justify_end().gap(px(8.))
                    .text_size(px(11.)).text_color(palette.text_tertiary)
                    .child(preview.time_label.clone())
                    .when(!preview.source_app.is_empty(), |row| row.child(preview.source_app.clone())),
            )
            .when(!preview.available_transforms.is_empty(), |col| col.child(self.render_drawer_transforms(preview, palette, cx)))
            .when(self.more_actions_open, |col| {
                let id_edit = preview.id.clone();
                let id_email = preview.id.clone();
                let id_open = preview.id.clone();
                let id_reveal = preview.id.clone();
                let sum_email = collapse_whitespace_snippet(&preview.body_text, 48);
                let is_text = matches!(preview.item_type.as_str(), "text" | "link" | "code");
                let can_open = matches!(preview.item_type.as_str(), "link" | "file");
                let can_reveal = matches!(preview.item_type.as_str(), "image" | "file");
                col.child(
                    h_flex().w_full().px(px(14.)).py(px(5.)).gap(px(5.)).items_center().justify_end()
                        .border_t_1().border_color(palette.hairline).bg(palette.input_bg)
                        .child(self.render_icon_btn("btn-preview-plain", "clipboard-type", false, palette.text_secondary, palette, cx.listener(|this, _, window, cx| {
                            this.more_actions_open = false;
                            this.dispatch_intent(PresenterAction::ConfirmPaste { plain_text_only: true }, window, cx);
                        })))
                        .when(is_text, |row| {
                            row.child(self.render_icon_btn("btn-preview-edit-raw", "pencil", false, palette.text_secondary, palette, cx.listener(move |this, _, window, cx| {
                                this.more_actions_open = false;
                                let p = Arc::clone(&this.presenter);
                                let id = id_edit.clone();
                                let id2 = id.clone();
                                cx.spawn_in(window, async move |t, cx| {
                                    let r = cx.background_executor().spawn(async move { qollect_core::async_rt::block_on(async move { p.load_full_item_content(&id).await }) }).await;
                                    let _ = t.update_in(cx, |v, w, cx| match r {
                                        Ok(full) => v.open_text_editor_modal(Some(id2), full, w, cx),
                                        Err(e) => v.show_toast(e, w, cx),
                                    });
                                }).detach();
                            })))
                        })
                        .child(self.render_icon_btn("btn-preview-email", "mail", false, palette.text_secondary, palette, cx.listener(move |this, _, window, cx| {
                            this.more_actions_open = false;
                            this.open_email_modal_for_item(id_email.clone(), sum_email.clone(), window, cx);
                        })))
                        .when(can_open, |row| {
                            row.child(self.render_icon_btn("btn-preview-open-target", "external-link", false, palette.text_secondary, palette, cx.listener(move |this, _, window, cx| {
                                this.more_actions_open = false;
                                this.dispatch_intent(PresenterAction::OpenItemTarget { item_id: id_open.clone() }, window, cx);
                            })))
                        })
                        .when(can_reveal, |row| {
                            row.child(self.render_icon_btn("btn-preview-reveal", "folder-open", false, palette.text_secondary, palette, cx.listener(move |this, _, window, cx| {
                                this.more_actions_open = false;
                                this.dispatch_intent(PresenterAction::RevealItemInFolder { item_id: id_reveal.clone() }, window, cx);
                            })))
                        }),
                )
            })
            .child(
                h_flex().w_full().h(px(38.)).px(px(12.)).items_center().justify_between()
                    .border_t_1().border_color(palette.hairline)
                    .child(
                        h_flex().items_center().gap(px(4.))
                            .child(self.render_icon_btn(
                                "btn-preview-ai-assistant", "bot", self.ai_modal.is_some(),
                                if self.ai_modal.is_some() { palette.accent } else { palette.text_secondary },
                                palette,
                                cx.listener(|this, _, window, cx| this.open_ai_assistant_for_preview(window, cx)),
                            ))
                            .child(self.render_icon_btn(
                                "btn-preview-ai-tags", "sparkles", false,
                                palette.text_secondary,
                                palette,
                                cx.listener(|this, _, window, cx| this.trigger_ai_tags_for_preview(window, cx)),
                            ))
                            .child(self.render_icon_btn(
                                "btn-preview-note", "sticky-note", preview.user_note.is_some(),
                                if preview.user_note.is_some() { palette.accent } else { palette.text_secondary },
                                palette,
                                cx.listener(|this, _, window, cx| this.dispatch_intent(PresenterAction::RequestQuickNote, window, cx)),
                            ))
                            .child({
                                let share_id = preview.id.clone();
                                let share_sum = collapse_whitespace_snippet(&preview.body_text, 48);
                                self.render_icon_btn(
                                    "btn-preview-share", "share-2", self.share_modal.is_some(),
                                    if self.share_modal.is_some() { palette.accent } else { palette.text_secondary },
                                    palette,
                                    cx.listener(move |this, _, window, cx| {
                                        this.open_share_modal_for_item(share_id.clone(), share_sum.clone(), window, cx);
                                    }),
                                )
                            }),
                    )
                    .child(self.render_icon_btn(
                        "btn-preview-more", "ellipsis", self.more_actions_open,
                        if self.more_actions_open { palette.accent } else { palette.text_secondary },
                        palette,
                        cx.listener(|this, _, _, cx| {
                            this.more_actions_open = !this.more_actions_open;
                            cx.notify();
                        }),
                    )),
            )
    }

    fn render_drawer_transforms(&self, preview: &PreviewViewModel, palette: &MacHudPalette, cx: &mut Context<Self>) -> impl IntoElement {
        let target_id = preview.id.clone();
        let active_rule = preview.active_transform_id;
        let mut controls: Vec<gpui_kit::AnyElement> = Vec::new();
        for (ix, opt) in preview.available_transforms.iter().take(5).enumerate() {
            let rule_id = opt.id;
            let shift_item_id = target_id.clone();
            let paste_item_id = target_id.clone();
            let is_prev = active_rule == Some(rule_id);
            controls.push(
                h_flex().items_center().rounded(px(6.)).bg(if is_prev { palette.accent_soft_bg } else { palette.chip_bg }).overflow_hidden()
                    .child(
                        div().id(("preview-transform-toggle", ix)).test_support().px(px(7.)).py(px(2.5))
                            .text_size(px(11.)).text_color(if is_prev { palette.accent } else { palette.text_primary })
                            .cursor_pointer().hover(|s| s.bg(palette.accent_soft_bg))
                            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                                if ev.modifiers().shift {
                                    this.dispatch_intent(PresenterAction::ApplyTransformAndPaste { item_id: Some(shift_item_id.clone()), rule_id, paste_immediately: true }, window, cx);
                                } else {
                                    this.dispatch_intent(PresenterAction::PreviewAndCopyTransform { rule_id }, window, cx);
                                }
                            }))
                            .child(opt.label.clone()),
                    )
                    .child(
                        div().id(("preview-transform-paste", ix)).test_support().px(px(5.)).py(px(2.5))
                            .border_l_1().border_color(palette.hairline).cursor_pointer().hover(|s| s.bg(palette.hover_pill_bg))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.dispatch_intent(PresenterAction::ApplyTransformAndPaste { item_id: Some(paste_item_id.clone()), rule_id, paste_immediately: true }, window, cx);
                            }))
                            .child(lucide_icon("corner-down-left", 10.0, if is_prev { palette.accent } else { palette.text_tertiary })),
                    )
                    .into_any_element(),
            );
        }
        h_flex().id("hud-preview-transforms").test_support().w_full().px(px(14.)).pb(px(6.)).flex_wrap().items_center().gap(px(5.)).children(controls)
    }

    fn render_drawer_body(&self, preview: &PreviewViewModel, palette: &MacHudPalette, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let preview_img_path = preview.raw_image_path.as_deref().or(preview.thumbnail_path.as_deref()).filter(|p| !p.trim().is_empty());
        if let Some(img_path) = preview_img_path {
            let fg_muted = palette.text_tertiary;
            let is_visible = self.snapshot.is_panel_visible;
            let ocr_clean = preview.ocr_text.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(ToString::to_string);
            let lb_id = preview.id.clone();
            let lb_path = img_path.to_string();
            let ocr_item_id = preview.id.clone();
            return v_flex().id("hud-preview-image-stage").test_support().flex_1().w_full().px(px(14.)).py(px(4.)).gap_2().overflow_hidden()
                .child(
                    div().id("hud-preview-image-box").test_support().flex_1().w_full().min_h(px(160.)).rounded(px(8.)).bg(palette.input_bg).overflow_hidden().cursor_pointer()
                        .on_click(cx.listener(move |t, _, _, cx| {
                            t.lightbox = Some(LightboxState::new(lb_id.clone(), lb_path.clone()));
                            cx.notify();
                        }))
                        .when(is_visible, |box_el| {
                            box_el.child(
                                img(PathBuf::from(img_path)).image_cache(&self.image_cache).id("hud-preview-image").size_full().rounded(px(8.)).object_fit(ObjectFit::Contain)
                                    .with_loading(move || div().size_full().flex().items_center().justify_center().text_size(px(12.)).text_color(fg_muted).child("正在解码原图...").into_any_element())
                                    .with_fallback(move || div().id("hud-preview-image-fallback").size_full().flex().items_center().justify_center().text_size(px(12.)).text_color(fg_muted).child("原图文件不存在或已被清理").into_any_element()),
                            )
                        }),
                )
                .child(
                    h_flex().w_full().items_center().justify_end().gap(px(5.))
                        .child(self.render_icon_btn("btn-preview-run-ocr", "scan-text", ocr_clean.is_some(), if ocr_clean.is_some() { palette.accent } else { palette.text_secondary }, palette, cx.listener(move |t, _, w, cx| {
                            t.show_toast("正在识别图片文字...".to_string(), w, cx);
                            t.dispatch_intent(PresenterAction::RecognizeItemOcr { item_id: ocr_item_id.clone() }, w, cx);
                        })))
                        .when_some(ocr_clean.clone(), |row, ocr_copy| {
                            row.child(self.render_icon_btn("btn-preview-copy-ocr", "copy", false, palette.accent, palette, cx.listener(move |t, _, w, cx| {
                                let mgr = Arc::clone(t.presenter.manager());
                                let txt = ocr_copy.clone();
                                cx.spawn_in(w, async move |this, cx| {
                                    let _ = cx.background_executor().spawn(async move { qollect_core::async_rt::block_on(async move { mgr.copy_plain_text(&txt).await }) }).await;
                                    let _ = this.update_in(cx, |v, w, cx| v.show_toast("已复制 OCR 文本".to_string(), w, cx));
                                }).detach();
                            })))
                        }),
                )
                .when_some(ocr_clean, |col, ocr| {
                    col.child(
                        v_flex().id("hud-preview-ocr-drawer").role(Role::Region).test_support().aria_label(SharedString::from(ocr.clone()))
                            .w_full().max_h(px(110.)).p(px(8.)).gap(px(4.)).rounded(px(8.)).bg(palette.input_bg).overflow_hidden()
                            .child(div().text_size(px(10.5)).text_color(palette.accent).child("OCR"))
                            .child(div().text_size(px(12.)).text_color(palette.text_primary).child(ocr)),
                    )
                })
                .into_any_element();
        }
        if preview.item_type == "file" {
            return render_file_preview_stage(&preview.body_text, palette, cx, |view, act, window, cx| match act {
                FilePreviewAction::Open(p) => {
                    if let Err(e) = qollect_core::core::safe_open::open_local_file_safely(&p) {
                        view.show_toast(e, window, cx);
                    }
                }
                FilePreviewAction::Reveal(p) => {
                    if let Err(e) = qollect_core::core::safe_open::reveal_path_in_explorer(std::path::Path::new(&p)) {
                        view.show_toast(e, window, cx);
                    }
                }
                FilePreviewAction::CopyPath(p) => {
                    let mgr = Arc::clone(view.presenter.manager());
                    cx.spawn_in(window, async move |this, cx| {
                        let _ = cx.background_executor().spawn(async move { qollect_core::async_rt::block_on(async move { mgr.copy_plain_text(&p).await }) }).await;
                        let _ = this.update_in(cx, |v, w, cx| v.show_toast("已复制文件路径".to_string(), w, cx));
                    }).detach();
                }
            });
        }
        let display_text = resolve_preview_display_text(preview);
        let is_truncated = preview.is_render_truncated && self.expanded_preview_id.as_deref() != Some(preview.id.as_str());
        let expand_id = preview.id.clone();
        v_flex().id("hud-preview-body").test_support().aria_label(SharedString::from(display_text)).flex_1().w_full().px(px(12.)).py(px(4.)).gap(px(4.)).overflow_hidden()
            .child(div().flex_1().w_full().overflow_hidden().child(Textarea::new(&self.preview_textarea).readonly(true).appearance(false).bordered(false).h_full()))
            .when(is_truncated, |col| {
                col.child(
                    h_flex().id("btn-preview-expand-full").w_full().py(px(3.)).gap(px(4.)).rounded(px(6.)).bg(palette.accent_soft_bg)
                        .items_center().justify_center().text_size(px(10.5)).text_color(palette.accent).cursor_pointer()
                        .on_click(cx.listener(move |t, _, w, cx| t.expand_truncated_preview(expand_id.clone(), w, cx)))
                        .child(lucide_icon("chevrons-down", 12.0, palette.accent))
                        .child("展开"),
                )
            })
            .into_any_element()
    }

    fn render_hidden_status_beacon(&self) -> impl IntoElement {
        let status_label = SharedString::from(format!(
            "{:?}|cards={}|selected={}|density={:?}",
            self.snapshot.surface_mode, self.snapshot.cards.len(), self.snapshot.selected_ids.len(), self.snapshot.density
        ));
        div().id("hud-status-summary").role(Role::Status).test_support().aria_label(status_label).h(px(0.)).overflow_hidden()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_icon_btn(
        &self,
        id: impl Into<ElementId>,
        icon: &'static str,
        active: bool,
        icon_color: Hsla,
        palette: &MacHudPalette,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> gpui_kit::AnyElement {
        div().id(id).test_support().w(px(26.)).h(px(26.)).rounded(px(6.)).flex().items_center().justify_center().cursor_pointer()
            .when(active, |el| el.bg(palette.accent_soft_bg)).hover(|s| s.bg(palette.hover_pill_bg))
            .on_click(on_click).child(lucide_icon(icon, 13.5, icon_color)).into_any_element()
    }
}

impl Render for QollectHudView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = MacHudPalette::resolve(cx.theme().is_dark(), self.glass_opacity);
        let show_drawer = self.snapshot.density == WindowDensity::Normal
            && self.preview_drawer_open
            && self.snapshot.preview.is_some();

        v_flex()
            .id("qollect-hud-root")
            .key_context(HUD_KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .relative()
            .size_full().bg(palette.window_bg).text_color(palette.text_primary)
            .on_action(cx.listener(|t, _: &HudMoveDown, w, cx| t.dispatch_intent(PresenterAction::MoveFocusDown, w, cx)))
            .on_action(cx.listener(|t, _: &HudMoveUp, w, cx| t.dispatch_intent(PresenterAction::MoveFocusUp, w, cx)))
            .on_action(cx.listener(|t, _: &HudConfirmPaste, w, cx| t.dispatch_intent(PresenterAction::ConfirmPaste { plain_text_only: false }, w, cx)))
            .on_action(cx.listener(|t, _: &HudConfirmPlainPaste, w, cx| t.dispatch_intent(PresenterAction::ConfirmPaste { plain_text_only: true }, w, cx)))
            .on_action(cx.listener(|t, _: &HudToggleSurface, w, cx| t.dispatch_intent(PresenterAction::ToggleSurfaceMode, w, cx)))
            .on_action(cx.listener(|t, _: &HudFocusSearch, w, cx| t.dispatch_intent(PresenterAction::FocusSearchInput, w, cx)))
            .on_action(cx.listener(|t, _: &HudSmartEscape, w, cx| {
                if t.context_menu.is_some() || t.lightbox.is_some() || t.ai_modal.is_some() || t.share_modal.is_some() || t.email_modal.is_some() || t.quick_note_modal.is_some() || t.tag_picker.is_some() || t.overlay_editor.is_some() || t.color_picker_item_id.is_some() {
                    t.close_overlay(w, cx);
                } else {
                    t.dispatch_intent(PresenterAction::HandleEscape, w, cx);
                }
            }))
            .on_action(cx.listener(|t, _: &HudSaveQuickNote, w, cx| t.submit_quick_note_modal(w, cx)))
            .on_action(cx.listener(|t, _: &HudSelectAllCards, w, cx| t.dispatch_intent(PresenterAction::SelectAllVisible, w, cx)))
            .on_action(cx.listener(|t, _: &HudCycleQueueMode, w, cx| t.dispatch_intent(PresenterAction::CyclePasteQueueMode, w, cx)))
            .on_action(cx.listener(|t, _: &HudConfirmMergePaste, w, cx| t.dispatch_intent(PresenterAction::ConfirmMergeSelectedPaste { separator: None }, w, cx)))
            .on_action(cx.listener(|t, _: &HudToggleFavorite, w, cx| t.dispatch_intent(PresenterAction::ToggleCollectionFavorite { item_id: None }, w, cx)))
            .on_action(cx.listener(|t, _: &HudToggleWorkbenchPin, w, cx| t.dispatch_intent(PresenterAction::ToggleWorkbenchPin { item_id: None }, w, cx)))
            .on_action(cx.listener(|t, _: &HudDeleteCard, w, cx| t.arm_or_confirm_delete(None, false, w, cx)))
            .on_action(cx.listener(|t, _: &HudQuickNote, w, cx| t.dispatch_intent(PresenterAction::RequestQuickNote, w, cx)))
            .on_action(cx.listener(|t, _: &HudQuickTag, w, cx| t.dispatch_intent(PresenterAction::RequestQuickTag, w, cx)))
            .on_action(cx.listener(|t, _: &HudToggleDensity, w, cx| {
                let next = match t.snapshot.density {
                    WindowDensity::Normal => WindowDensity::Mini,
                    WindowDensity::Mini => WindowDensity::Normal,
                };
                t.dispatch_intent(PresenterAction::SetWindowDensity(next), w, cx);
            }))
            .on_action(cx.listener(|t, _: &HudJumpToday, w, cx| t.dispatch_intent(PresenterAction::JumpToTimelineBucket(TimelineBucket::Today), w, cx)))
            .on_action(cx.listener(|t, _: &HudJumpYesterday, w, cx| t.dispatch_intent(PresenterAction::JumpToTimelineBucket(TimelineBucket::Yesterday), w, cx)))
            .on_action(cx.listener(|t, _: &HudJumpLast7Days, w, cx| t.dispatch_intent(PresenterAction::JumpToTimelineBucket(TimelineBucket::Last7Days), w, cx)))
            .on_action(cx.listener(|t, _: &HudJumpOlder, w, cx| t.dispatch_intent(PresenterAction::JumpToTimelineBucket(TimelineBucket::Older), w, cx)))
            .child(self.render_top_bar(&palette, cx))
            .child(div().flex_1().w_full().overflow_hidden().child(self.render_virtual_stream(&palette, cx)))
            .when(!self.snapshot.selected_ids.is_empty(), |root| {
                let batch_key = format!("__batch_{}", self.snapshot.selected_ids.len());
                let armed = self.pending_delete_id.as_deref() == Some(batch_key.as_str());
                root.child(render_multi_select_bar(
                    self.snapshot.selected_ids.len(),
                    self.snapshot.queue_mode,
                    armed,
                    &palette,
                    cx,
                    |view, ev, window, cx| view.handle_multi_select_event(ev, window, cx),
                ))
            })
            .when(show_drawer, |root| {
                let preview = self.snapshot.preview.as_ref().unwrap();
                root.child(
                    div().id("hud-preview-backdrop-strip").absolute().top(px(36.)).bottom_0().left_0().w(px(58.)).cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.preview_drawer_open = false;
                            this.more_actions_open = false;
                            cx.notify();
                        })),
                )
                .child(self.render_indented_preview_drawer(preview, &palette, cx))
            })
            .when_some(self.overlay_editor.as_ref(), |root, overlay| {
                root.child(self.render_overlay_bar(overlay, &palette, cx))
            })
            .when_some(self.tag_picker.as_ref(), |root, picker| {
                root.child(render_tag_picker_modal(
                    picker,
                    &self.snapshot.tag_facets,
                    &palette,
                    cx,
                    |view, ev, window, cx| view.handle_tag_picker_event(ev, window, cx),
                ))
            })
            .when_some(self.quick_note_modal.as_ref(), |root, modal| {
                root.child(self.render_quick_note_overlay(modal, &palette, cx))
            })
            .when_some(self.email_modal.as_ref(), |root, modal| {
                root.child(render_email_modal(modal, &palette, cx, |view, ev, window, cx| {
                    view.handle_email_modal_event(ev, window, cx);
                }))
            })
            .when_some(self.share_modal.as_ref(), |root, modal| {
                root.child(render_share_modal(modal, &palette, cx, |view, ev, window, cx| {
                    view.handle_share_modal_event(ev, window, cx);
                }))
            })
            .when_some(self.ai_modal.as_ref(), |root, modal| {
                root.child(render_ai_modal(modal, &palette, cx, |view, ev, window, cx| {
                    view.handle_ai_modal_event(ev, window, cx);
                }))
            })
            .when_some(self.lightbox.as_ref(), |root, lb| {
                root.child(render_lightbox_modal(lb, &self.image_cache, &palette, cx, |view, ev, window, cx| {
                    view.handle_lightbox_event(ev, window, cx);
                }))
            })
            .when_some(self.context_menu.as_ref(), |root, menu| {
                root.child(render_card_context_menu(
                    menu,
                    self.snapshot.selected_ids.len(),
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
                self.scrolled_past_top && !show_drawer && self.lightbox.is_none() && self.ai_modal.is_none() && self.quick_note_modal.is_none() && self.share_modal.is_none() && self.email_modal.is_none() && self.tag_picker.is_none() && self.overlay_editor.is_none(),
                |root| {
                    root.child(
                        div().id("btn-scroll-to-top").test_support().occlude().absolute().bottom(px(14.)).right(px(14.))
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
                root.child(
                    div().id("hud-toast-banner").absolute().bottom(px(12.)).left(px(14.)).right(px(14.)).flex().justify_center()
                        .child(div().px(px(12.)).py(px(5.)).rounded(px(99.)).bg(rgba_alpha(0x1D1D1F, 0.88))
                            .text_size(px(11.5)).text_color(palette.text_on_accent).shadow(palette.drawer_shadows()).child(msg)),
                )
            })
            .child(self.render_hidden_status_beacon())
    }
}

fn estimate_row_height_px(card: &CardViewModel, is_collection: bool, color_picker_open: bool) -> f32 {
    if is_collection { return COLLECTION_CARD_HEIGHT_PX; }
    let extra = if color_picker_open { COLOR_PICKER_STRIP_PX } else { 0.0 };
    if card.item_type == "image" && card.thumbnail_path.is_some() { return HISTORY_ROW_IMAGE_PX + extra; }
    if card.user_note.is_some() || !card.tags.is_empty() || !card.quick_entities.is_empty() { return HISTORY_ROW_EXTRA_PX + extra; }
    HISTORY_ROW_COMPACT_PX + extra
}

fn collapse_whitespace_snippet(raw: &str, max_chars: usize) -> String {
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

fn resolve_preview_display_text(preview: &PreviewViewModel) -> String {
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

fn swatch_to_hsla(s: &ColorSwatch) -> Hsla {
    rgba(((s.r as u32) << 24) | ((s.g as u32) << 16) | ((s.b as u32) << 8) | (s.a as u32)).into()
}

fn render_swatch_chip(swatch: &ColorSwatch, cx: &App) -> impl IntoElement {
    div().w(px(15.)).h(px(15.)).rounded(px(4.)).border_1().border_color(cx.theme().border).bg(swatch_to_hsla(swatch))
}
