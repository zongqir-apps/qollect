use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::base::{VirtualListScrollHandle, input::TextareaState, v_virtual_list};
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, Size as ComponentSize,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState, Textarea},
    v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::TestSupportExt as _;
use gpui_kit::{
    App, ClickEvent, Context, ElementId, Entity, FocusHandle, Hsla, ObjectFit, RetainAllImageCache,
    Role, ScrollDelta, ScrollEvent, ScrollStrategy, SharedString, Subscription, Window,
    WindowControlArea, div, img, px, rgba, size,
};
use qollect_presenter::{
    CardViewModel, ColorSwatch, ContentTypeFilter, PresenterAction, PreviewViewModel,
    QollectPresenter, QuickEntity, QuickEntityKind, ShellEffect, SurfaceMode, TimelineBucket,
    ViewSnapshot, WindowDensity,
};

use crate::host::HudShellHost;
use crate::keymap::{
    HUD_KEY_CONTEXT, HUD_SEARCH_SCOPE_CONTEXT, HudConfirmMergePaste, HudConfirmPaste,
    HudConfirmPlainPaste, HudCycleQueueMode, HudDeleteCard, HudFocusSearch, HudJumpLast7Days,
    HudJumpOlder, HudJumpToday, HudJumpYesterday, HudMoveDown, HudMoveUp, HudQuickNote,
    HudQuickTag, HudSelectAllCards, HudSmartEscape, HudToggleDensity, HudToggleFavorite,
    HudToggleSurface, HudToggleWorkbenchPin,
};
use crate::theme::{
    DEFAULT_GLASS_OPACITY, MAX_GLASS_OPACITY, MIN_GLASS_OPACITY, MacHudPalette, lucide_icon,
};

const HISTORY_ROW_COMPACT_PX: f32 = 62.0;
const HISTORY_ROW_IMAGE_PX: f32 = 88.0;
const HISTORY_ROW_EXTRA_PX: f32 = 84.0;
const COLLECTION_CARD_HEIGHT_PX: f32 = 96.0;
const MAX_HUD_CACHED_IMAGES: usize = 128;

#[derive(Clone)]
enum QuickOverlayKind {
    CreateNote,
    Note { item_id: String },
    Tags { item_ids: Vec<String> },
}

struct QuickOverlayEditor {
    kind: QuickOverlayKind,
    input: Entity<InputState>,
    _subscription: Subscription,
}

/// Thin disposable GPUI HUD view — zero SQL, zero filtering logic, zero unsafe code.
/// 1:1 minimalist recreation of Qollect's bright borderless stream + indented preview drawer.
pub struct QollectHudView {
    presenter: Arc<QollectPresenter>,
    shell_host: Arc<dyn HudShellHost>,
    snapshot: Arc<ViewSnapshot>,
    focus_handle: FocusHandle,
    search_input: Entity<InputState>,
    _search_subscription: Subscription,
    preview_textarea: Entity<TextareaState>,
    synced_preview_text: String,
    glass_opacity: f32,
    scroll_handle: VirtualListScrollHandle,
    image_cache: Entity<RetainAllImageCache>,
    overlay_editor: Option<QuickOverlayEditor>,
    preview_drawer_open: bool,
    type_filter_open: bool,
    more_actions_open: bool,
    auto_load_pending_for_len: Option<usize>,
    toast_message: Option<SharedString>,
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
                InputEvent::Focus | InputEvent::Blur => {}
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
            snapshot: initial_snapshot,
            focus_handle,
            search_input,
            _search_subscription: search_subscription,
            preview_textarea,
            synced_preview_text: initial_preview_text,
            glass_opacity: DEFAULT_GLASS_OPACITY,
            scroll_handle: VirtualListScrollHandle::new(),
            image_cache,
            overlay_editor: None,
            preview_drawer_open,
            type_filter_open: false,
            more_actions_open: false,
            auto_load_pending_for_len: None,
            toast_message: None,
            suppress_search_change: false,
        }
    }

    pub fn snapshot(&self) -> Arc<ViewSnapshot> {
        Arc::clone(&self.snapshot)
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
                    view.toast_message = Some(SharedString::from(err));
                    cx.notify();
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

        let next_preview_text = self
            .snapshot
            .preview
            .as_ref()
            .map(resolve_preview_display_text)
            .unwrap_or_default();
        if next_preview_text != self.synced_preview_text {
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
                    self.open_quick_overlay(
                        QuickOverlayKind::Note { item_id },
                        existing,
                        "输入备注，回车保存 (留空清除)...",
                        window,
                        cx,
                    );
                }
                ShellEffect::OpenQuickTagOverlay { item_ids } => {
                    let existing = item_ids
                        .first()
                        .and_then(|first_id| self.snapshot.cards.iter().find(|c| &c.id == first_id))
                        .map(|c| c.tags.join(", "))
                        .unwrap_or_default();
                    self.open_quick_overlay(
                        QuickOverlayKind::Tags { item_ids },
                        existing,
                        "输入标签 (逗号分隔)，回车保存...",
                        window,
                        cx,
                    );
                }
                ShellEffect::ToastFeedback { message } => {
                    self.toast_message = Some(SharedString::from(message));
                    cx.notify();
                }
            }
        }
    }

    fn open_quick_overlay(
        &mut self,
        kind: QuickOverlayKind,
        initial_text: String,
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder)
                .default_value(initial_text)
        });
        let kind_for_sub = kind.clone();
        let sub = cx.subscribe_in(
            &input,
            window,
            move |this, state, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    let raw = state.read(cx).value().to_string();
                    this.commit_overlay_value(kind_for_sub.clone(), raw, window, cx);
                }
            },
        );
        input.update(cx, |inp, cx| {
            inp.focus(window, cx);
        });
        self.overlay_editor = Some(QuickOverlayEditor {
            kind,
            input,
            _subscription: sub,
        });
        cx.notify();
    }

    fn commit_overlay_value(
        &mut self,
        kind: QuickOverlayKind,
        raw: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.overlay_editor = None;
        match kind {
            QuickOverlayKind::CreateNote => {
                if !raw.trim().is_empty() {
                    self.dispatch_intent(
                        PresenterAction::CreateQuickNote { content: raw },
                        window,
                        cx,
                    );
                }
            }
            QuickOverlayKind::Note { item_id } => {
                let note = (!raw.trim().is_empty()).then_some(raw);
                self.dispatch_intent(PresenterAction::UpdateItemNote { item_id, note }, window, cx);
            }
            QuickOverlayKind::Tags { item_ids } => {
                let tags: Vec<String> = raw
                    .split([',', '，', ';', '；'])
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                for item_id in item_ids {
                    self.dispatch_intent(
                        PresenterAction::SetItemTags {
                            item_id,
                            tags: tags.clone(),
                        },
                        window,
                        cx,
                    );
                }
            }
        }
        self.focus_search_box(window, cx);
        cx.notify();
    }

    fn close_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlay_editor.take().is_some() {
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
        let pinned_only = self.snapshot.active_filter.workbench_pinned_only;
        let active_type = self.snapshot.active_filter.type_filter;
        let has_type_filter = active_type != ContentTypeFilter::All;

        v_flex()
            .w_full()
            .bg(palette.window_bg)
            .child(
                // Row 1 (36px): Left [expand/minimize], Drag space, Right [quick-note, pin, minus, x]
                h_flex()
                    .w_full()
                    .h(px(36.))
                    .px(px(10.))
                    .items_center()
                    .justify_between()
                    .on_scroll(cx.listener(|this, event: &ScrollEvent, _window, cx| {
                        let dy = match event.delta {
                            ScrollDelta::Lines(delta) => delta.y,
                            ScrollDelta::Pixels(delta) => f32::from(delta.y) / 24.0,
                        };
                        if dy.abs() > f32::EPSILON {
                            let step = if dy > 0.0 { 0.04 } else { -0.04 };
                            this.glass_opacity = (this.glass_opacity + step)
                                .clamp(MIN_GLASS_OPACITY, MAX_GLASS_OPACITY);
                            cx.notify();
                        }
                    }))
                    .child(self.render_icon_btn(
                        "btn-density-toggle",
                        if is_mini { "expand" } else { "minimize-2" },
                        false,
                        palette.text_secondary,
                        palette,
                        cx.listener(|this, _, window, cx| {
                            let target = match this.snapshot.density {
                                WindowDensity::Normal => WindowDensity::Mini,
                                WindowDensity::Mini => WindowDensity::Normal,
                            };
                            this.dispatch_intent(
                                PresenterAction::SetWindowDensity(target),
                                window,
                                cx,
                            );
                        }),
                    ))
                    .child(
                        div()
                            .id("hud-titlebar-drag-area")
                            .flex_1()
                            .h_full()
                            .window_control_area(WindowControlArea::Drag),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(2.))
                            .child(self.render_icon_btn(
                                "btn-quick-note-create",
                                "square-pen",
                                matches!(
                                    self.overlay_editor.as_ref().map(|e| &e.kind),
                                    Some(QuickOverlayKind::CreateNote)
                                ),
                                palette.text_secondary,
                                palette,
                                cx.listener(|this, _, window, cx| {
                                    this.open_quick_overlay(
                                        QuickOverlayKind::CreateNote,
                                        String::new(),
                                        "随手记一笔，回车保存...",
                                        window,
                                        cx,
                                    );
                                }),
                            ))
                            .child(self.render_icon_btn(
                                "btn-workbench-pin-filter",
                                "pin",
                                pinned_only,
                                if pinned_only {
                                    palette.accent
                                } else {
                                    palette.text_secondary
                                },
                                palette,
                                cx.listener(|this, _, window, cx| {
                                    this.dispatch_intent(
                                        PresenterAction::ToggleWorkbenchPinnedFilter,
                                        window,
                                        cx,
                                    );
                                }),
                            ))
                            .child(self.render_icon_btn(
                                "btn-minimize-hud",
                                "minus",
                                false,
                                palette.text_secondary,
                                palette,
                                cx.listener(|this, _, window, cx| {
                                    this.shell_host.on_hide_window();
                                    this.dispatch_intent(
                                        PresenterAction::SetPanelVisible(false),
                                        window,
                                        cx,
                                    );
                                }),
                            ))
                            .child(self.render_icon_btn(
                                "btn-hide-to-tray",
                                "x",
                                false,
                                palette.text_secondary,
                                palette,
                                cx.listener(|this, _, window, cx| {
                                    this.shell_host.on_hide_window();
                                    this.dispatch_intent(
                                        PresenterAction::SetPanelVisible(false),
                                        window,
                                        cx,
                                    );
                                }),
                            )),
                    ),
            )
            .child(
                // Row 2: Crisp white-bordered search input + ONLY 2 subtle icon boxes ([star] [layers])
                h_flex()
                    .w_full()
                    .px(px(12.))
                    .pb(px(8.))
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .id("hud-search-scope")
                            .key_context(HUD_SEARCH_SCOPE_CONTEXT)
                            .flex_1()
                            .min_w_0()
                            .h(px(30.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .rounded(px(7.))
                            .bg(palette.input_bg)
                            .border_1()
                            .border_color(palette.input_border)
                            .child(
                                Input::new(&self.search_input)
                                    .id("hud-search-input")
                                    .aria_label("Search clipboard history")
                                    .appearance(false)
                                    .bordered(false)
                                    .cleanable(true)
                                    .w_full(),
                            ),
                    )
                    .child(
                        div()
                            .id("tab-collection")
                            .test_support()
                            .w(px(30.))
                            .h(px(30.))
                            .rounded(px(7.))
                            .border_1()
                            .border_color(if is_collection {
                                palette.favorite_gold
                            } else {
                                palette.input_border
                            })
                            .bg(if is_collection {
                                palette.favorite_soft_bg
                            } else {
                                palette.window_bg
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(palette.hover_pill_bg))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.dispatch_intent(
                                    PresenterAction::ToggleSurfaceMode,
                                    window,
                                    cx,
                                );
                            }))
                            .child(lucide_icon(
                                "star",
                                13.5,
                                if is_collection {
                                    palette.favorite_gold
                                } else {
                                    palette.text_secondary
                                },
                            )),
                    )
                    .child(
                        div()
                            .id("btn-type-filter-menu")
                            .test_support()
                            .w(px(30.))
                            .h(px(30.))
                            .rounded(px(7.))
                            .border_1()
                            .border_color(if has_type_filter || self.type_filter_open {
                                palette.accent
                            } else {
                                palette.input_border
                            })
                            .bg(if has_type_filter || self.type_filter_open {
                                palette.accent_soft_bg
                            } else {
                                palette.window_bg
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(palette.hover_pill_bg))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.type_filter_open = !this.type_filter_open;
                                cx.notify();
                            }))
                            .child(lucide_icon(
                                "layers",
                                13.5,
                                if has_type_filter || self.type_filter_open {
                                    palette.accent
                                } else {
                                    palette.text_secondary
                                },
                            )),
                    ),
            )
            .when(self.type_filter_open || has_type_filter, |col| {
                col.child(self.render_type_filter_strip(palette, cx))
            })
            .when(is_collection && !self.snapshot.available_tags.is_empty(), |col| {
                // Distinct Collection layout: dedicated Collection Tag Rail only visible in Collection mode
                col.child(self.render_collection_tag_rail(palette, cx))
            })
            .child(div().w_full().h(px(1.)).bg(palette.hairline))
    }

    fn render_type_filter_strip(
        &self,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active_type = self.snapshot.active_filter.type_filter;
        let specs = [
            ("filter-type-all", "全部", ContentTypeFilter::All),
            ("filter-type-text", "文本", ContentTypeFilter::Text),
            ("filter-type-image", "图片", ContentTypeFilter::Image),
            ("filter-type-link", "链接", ContentTypeFilter::Link),
            ("filter-type-file", "文件", ContentTypeFilter::File),
            ("filter-type-code", "代码", ContentTypeFilter::Code),
        ];

        h_flex()
            .w_full()
            .px(px(12.))
            .pb(px(6.))
            .items_center()
            .gap(px(4.))
            .children(specs.into_iter().map(|(id, label, filter_val)| {
                let is_active = active_type == filter_val;
                div()
                    .id(id)
                    .test_support()
                    .px(px(7.))
                    .py(px(2.))
                    .rounded(px(5.))
                    .text_size(px(11.))
                    .cursor_pointer()
                    .bg(if is_active {
                        palette.accent_soft_bg
                    } else {
                        palette.chip_bg
                    })
                    .text_color(if is_active {
                        palette.accent
                    } else {
                        palette.text_secondary
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.type_filter_open = false;
                        this.dispatch_intent(PresenterAction::SetTypeFilter(filter_val), window, cx);
                    }))
                    .child(label)
            }))
    }

    fn render_collection_tag_rail(
        &self,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        h_flex()
            .w_full()
            .px(px(12.))
            .pb(px(6.))
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .children(self.snapshot.available_tags.iter().take(8).enumerate().map(
                |(ix, tag_name)| {
                    let is_selected = self
                        .snapshot
                        .active_filter
                        .selected_tags
                        .iter()
                        .any(|t| t == tag_name);
                    let tag_str = tag_name.clone();
                    div()
                        .id(("filter-tag", ix))
                        .test_support()
                        .px(px(7.))
                        .py(px(2.))
                        .rounded(px(10.))
                        .text_size(px(11.))
                        .cursor_pointer()
                        .bg(if is_selected {
                            palette.favorite_soft_bg
                        } else {
                            palette.chip_bg
                        })
                        .text_color(if is_selected {
                            palette.favorite_gold
                        } else {
                            palette.text_secondary
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.dispatch_intent(
                                PresenterAction::ToggleTagFilter(tag_str.clone()),
                                window,
                                cx,
                            );
                        }))
                        .child(format!("#{tag_name}"))
                },
            ))
    }

    fn render_overlay_bar(
        &self,
        overlay: &QuickOverlayEditor,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let label = match overlay.kind {
            QuickOverlayKind::CreateNote => "随手记",
            QuickOverlayKind::Note { .. } => "备注",
            QuickOverlayKind::Tags { .. } => "标签",
        };
        let kind_for_save = overlay.kind.clone();
        let input_for_save = overlay.input.clone();

        h_flex()
            .id("hud-quick-overlay")
            .w_full()
            .px(px(12.))
            .py(px(6.))
            .gap(px(6.))
            .items_center()
            .bg(palette.accent_soft_bg)
            .border_b_1()
            .border_color(palette.hairline)
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(palette.accent)
                    .child(label),
            )
            .child(
                div().flex_1().child(
                    Input::new(&overlay.input)
                        .id("hud-overlay-input")
                        .aria_label(label)
                        .w_full(),
                ),
            )
            .child(
                Button::new("btn-overlay-save")
                    .with_size(ComponentSize::Small)
                    .primary()
                    .label("保存")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let val = input_for_save.read(cx).value().to_string();
                        this.commit_overlay_value(kind_for_save.clone(), val, window, cx);
                    })),
            )
            .child(
                Button::new("btn-overlay-cancel")
                    .with_size(ComponentSize::Small)
                    .ghost()
                    .label("取消")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_overlay(window, cx);
                    })),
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
            let empty_msg = if self.snapshot.active_filter.has_user_applied_filters() {
                "无匹配记录"
            } else if self.snapshot.surface_mode == SurfaceMode::Collection {
                "收藏夹暂无条目"
            } else {
                "暂无剪贴板记录"
            };
            return div()
                .id("hud-empty-state")
                .role(Role::Status)
                .test_support()
                .aria_label(empty_msg)
                .size_full()
                .bg(palette.window_bg)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.5))
                .text_color(palette.text_tertiary)
                .child(empty_msg)
                .into_any_element();
        }

        let is_collection = self.snapshot.surface_mode == SurfaceMode::Collection;
        let item_sizes: Rc<Vec<_>> = Rc::new(
            self.snapshot
                .cards
                .iter()
                .map(|c| size(px(340.), px(estimate_row_height_px(c, is_collection))))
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

    /// 1:1 gapless, bright pure-white history stream row matching reference screenshot #1.
    fn render_history_row(
        &self,
        ix: usize,
        card: &CardViewModel,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let card_id_for_fav = card.id.clone();
        let card_id_for_select = card.id.clone();
        let row_height = estimate_row_height_px(card, false);
        let type_icon =
            MacHudPalette::type_icon_name(&card.item_type, card.code_language.as_deref());
        let group_name = SharedString::from(format!("hud-row-group-{ix}"));
        let snippet_line = collapse_single_line(&card.snippet);
        let has_extra = card.user_note.is_some() || !card.quick_entities.is_empty();

        let bg = if card.is_selected {
            palette.row_selected_bg
        } else if card.is_focused {
            palette.row_focused_bg
        } else {
            palette.window_bg
        };

        let headline = card
            .ai_title
            .as_deref()
            .or_else(|| card.link_summary.as_ref().map(|l| l.domain.as_str()))
            .or_else(|| card.file_summary.as_ref().map(|f| f.primary_name.as_str()))
            .unwrap_or(card.snippet.as_str());
        let headline_shared = SharedString::from(headline.to_string());

        v_flex()
            .id(("hud-card", ix))
            .group(group_name.clone())
            .test_support()
            .aria_label(headline_shared)
            .w_full()
            .h(px(row_height))
            .px(px(14.))
            .py(px(8.))
            .gap(px(5.))
            .bg(bg)
            .border_b_1()
            .border_color(palette.hairline)
            .cursor_pointer()
            .hover(|s| s.bg(palette.row_hover_bg))
            .overflow_hidden()
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if event.modifiers().alt {
                    this.dispatch_intent(
                        PresenterAction::ToggleSelectItem(card_id_for_select.clone()),
                        window,
                        cx,
                    );
                } else if event.click_count() >= 2 {
                    this.dispatch_intent(PresenterAction::FocusIndex(ix), window, cx);
                    this.dispatch_intent(
                        PresenterAction::ConfirmPaste {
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
                // Minimal row 1: subtle round T/type icon + clean timestamp (+ hover actions)
                h_flex()
                    .w_full()
                    .h(px(18.))
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                div()
                                    .w(px(17.))
                                    .h(px(17.))
                                    .rounded(px(99.))
                                    .bg(palette.icon_circle_bg)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(lucide_icon(type_icon, 10.0, palette.text_tertiary)),
                            )
                            .child(
                                div()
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
                            .items_center()
                            .gap(px(2.))
                            .opacity(0.0)
                            .group_hover(group_name, |s| s.opacity(1.0))
                            .child(
                                div()
                                    .id(("btn-card-fav", ix))
                                    .test_support()
                                    .w(px(20.))
                                    .h(px(20.))
                                    .rounded(px(4.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .hover(|s| s.bg(palette.hover_pill_bg))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.dispatch_intent(
                                            PresenterAction::ToggleCollectionFavorite {
                                                item_id: Some(card_id_for_fav.clone()),
                                            },
                                            window,
                                            cx,
                                        );
                                    }))
                                    .child(lucide_icon(
                                        "star",
                                        11.0,
                                        if card.is_collection_favorite {
                                            palette.favorite_gold
                                        } else {
                                            palette.text_tertiary
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .id(("btn-card-paste", ix))
                                    .test_support()
                                    .w(px(20.))
                                    .h(px(20.))
                                    .rounded(px(4.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .hover(|s| s.bg(palette.accent_soft_bg))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.dispatch_intent(
                                            PresenterAction::FocusIndex(ix),
                                            window,
                                            cx,
                                        );
                                        this.dispatch_intent(
                                            PresenterAction::ConfirmPaste {
                                                plain_text_only: false,
                                            },
                                            window,
                                            cx,
                                        );
                                    }))
                                    .child(lucide_icon("clipboard-paste", 11.0, palette.accent)),
                            ),
                    ),
            )
            .child(
                // Clean single-line text or crisp image thumbnail (matching reference screenshots #1 & #2)
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap(px(8.))
                    .overflow_hidden()
                    .when_some(card.thumbnail_path.as_deref(), |row, thumb_path| {
                        row.child(self.render_card_thumbnail(ix, thumb_path, palette))
                    })
                    .when_some(card.color_swatch.as_ref(), |row, swatch| {
                        row.child(render_swatch_chip(swatch, cx))
                    })
                    .when(card.thumbnail_path.is_none() || !snippet_line.is_empty(), |row| {
                        row.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(13.))
                                .text_color(palette.text_primary)
                                .child(if snippet_line.is_empty() && card.item_type == "image" {
                                    "[图片]".to_string()
                                } else {
                                    snippet_line
                                }),
                        )
                    }),
            )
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
                col.child(
                    h_flex()
                        .w_full()
                        .h(px(18.))
                        .items_center()
                        .gap(px(4.))
                        .overflow_hidden()
                        .when_some(card.user_note.clone(), |row, note| {
                            row.child(
                                div()
                                    .px(px(5.))
                                    .py(px(1.))
                                    .rounded(px(4.))
                                    .bg(palette.accent_soft_bg)
                                    .text_size(px(10.5))
                                    .text_color(palette.accent)
                                    .child(note),
                            )
                        })
                        .children(quick_btns),
                )
            })
            .into_any_element()
    }

    /// Distinct Collection card layout (soft bordered rounded cards with tags & 2-line preview).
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
        let two_line = format_two_line_snippet(&card.snippet);

        div()
            .id(("hud-card", ix))
            .test_support()
            .aria_label(SharedString::from(two_line.clone()))
            .w_full()
            .h(px(COLLECTION_CARD_HEIGHT_PX))
            .px(px(10.))
            .py(px(4.))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if event.click_count() >= 2 {
                    this.dispatch_intent(PresenterAction::FocusIndex(ix), window, cx);
                    this.dispatch_intent(
                        PresenterAction::ConfirmPaste {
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
                v_flex()
                    .size_full()
                    .px(px(10.))
                    .py(px(8.))
                    .gap(px(5.))
                    .rounded(px(10.))
                    .bg(if card.is_focused {
                        palette.row_focused_bg
                    } else {
                        palette.collection_card_bg
                    })
                    .border_1()
                    .border_color(if card.is_focused {
                        palette.accent
                    } else {
                        palette.collection_card_border
                    })
                    .shadow(palette.collection_card_shadows())
                    .cursor_pointer()
                    .overflow_hidden()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap(px(5.))
                                    .child(lucide_icon(type_icon, 11.0, palette.favorite_gold))
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(palette.text_tertiary)
                                            .child(card.time_label.clone()),
                                    )
                                    .children(card.tags.iter().take(2).map(|t| {
                                        div()
                                            .px(px(5.))
                                            .py(px(1.))
                                            .rounded(px(4.))
                                            .bg(palette.chip_bg)
                                            .text_size(px(10.))
                                            .text_color(palette.text_secondary)
                                            .child(format!("#{t}"))
                                    })),
                            )
                            .child(
                                div()
                                    .id(("btn-card-fav", ix))
                                    .test_support()
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.dispatch_intent(
                                            PresenterAction::ToggleCollectionFavorite {
                                                item_id: Some(card_id_for_fav.clone()),
                                            },
                                            window,
                                            cx,
                                        );
                                    }))
                                    .child(lucide_icon("star", 11.5, palette.favorite_gold)),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .max_h(px(36.))
                            .overflow_hidden()
                            .text_size(px(12.5))
                            .line_height(px(18.))
                            .text_color(palette.text_primary)
                            .child(two_line),
                    ),
            )
            .into_any_element()
    }

    fn render_card_thumbnail(
        &self,
        ix: usize,
        thumb_path: &str,
        palette: &MacHudPalette,
    ) -> gpui_kit::AnyElement {
        let fg_muted = palette.text_tertiary;
        let is_visible = self.snapshot.is_panel_visible;
        div()
            .id(("hud-card-thumb-box", ix))
            .test_support()
            .w(px(54.))
            .h(px(44.))
            .rounded(px(6.))
            .border_1()
            .border_color(palette.hairline)
            .bg(palette.chip_bg)
            .overflow_hidden()
            .when(is_visible, |box_el| {
                box_el.child(
                    img(PathBuf::from(thumb_path))
                        .image_cache(&self.image_cache)
                        .id(("hud-card-thumb-img", ix))
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .with_loading(move || {
                            div()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(10.))
                                .text_color(fg_muted)
                                .child("...")
                                .into_any_element()
                        })
                        .with_fallback(move || {
                            div()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(10.))
                                .text_color(fg_muted)
                                .child("图")
                                .into_any_element()
                        }),
                )
            })
            .into_any_element()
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
        let item_id_pin = preview.id.clone();
        let type_label =
            MacHudPalette::type_display_label(&preview.item_type, preview.code_language.as_deref());

        v_flex()
            .id("hud-preview-pane")
            .test_support()
            .absolute()
            .top(px(36.))
            .bottom_0()
            .left(px(58.))
            .right_0()
            .rounded_tl(px(12.))
            .bg(palette.drawer_bg)
            .border_l_1()
            .border_t_1()
            .border_color(palette.hairline)
            .shadow(palette.drawer_shadows())
            .overflow_hidden()
            .child(
                // Drawer header: [←] [soft blue pill 文本 | Paseo] ... [copy] [star] [trash]
                h_flex()
                    .w_full()
                    .h(px(42.))
                    .px(px(12.))
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(palette.hairline)
                    .child(
                        h_flex()
                            .min_w_0()
                            .flex_1()
                            .items_center()
                            .gap(px(8.))
                            .overflow_hidden()
                            .child(self.render_icon_btn(
                                "btn-preview-back",
                                "arrow-left",
                                false,
                                palette.text_secondary,
                                palette,
                                cx.listener(|this, _, _, cx| {
                                    this.preview_drawer_open = false;
                                    this.more_actions_open = false;
                                    cx.notify();
                                }),
                            ))
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .px(px(8.))
                                            .py(px(2.))
                                            .rounded(px(99.))
                                            .bg(palette.accent_soft_bg)
                                            .text_size(px(11.5))
                                            .text_color(palette.accent)
                                            .child(type_label),
                                    )
                                    .when(!preview.source_app.is_empty(), |row| {
                                        row.child(div().w(px(1.)).h(px(11.)).bg(palette.input_border))
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_size(px(12.))
                                                    .text_color(palette.text_secondary)
                                                    .child(preview.source_app.clone()),
                                            )
                                    }),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(px(4.))
                            .child(self.render_icon_btn(
                                "btn-preview-paste",
                                "copy",
                                false,
                                palette.text_secondary,
                                palette,
                                cx.listener(|this, _, window, cx| {
                                    this.dispatch_intent(
                                        PresenterAction::ConfirmPaste {
                                            plain_text_only: false,
                                        },
                                        window,
                                        cx,
                                    );
                                }),
                            ))
                            .child(self.render_icon_btn(
                                "btn-preview-fav",
                                "star",
                                preview.is_collection_favorite,
                                if preview.is_collection_favorite {
                                    palette.favorite_gold
                                } else {
                                    palette.text_secondary
                                },
                                palette,
                                cx.listener(move |this, _, window, cx| {
                                    this.dispatch_intent(
                                        PresenterAction::ToggleCollectionFavorite {
                                            item_id: Some(item_id.clone()),
                                        },
                                        window,
                                        cx,
                                    );
                                }),
                            ))
                            .child(
                                div()
                                    .id("btn-preview-delete")
                                    .test_support()
                                    .w(px(26.))
                                    .h(px(26.))
                                    .rounded(px(6.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(palette.danger_hover_bg))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.dispatch_intent(
                                            PresenterAction::DeleteFocusedOrSelected,
                                            window,
                                            cx,
                                        );
                                    }))
                                    .child(lucide_icon("trash", 13.5, palette.text_secondary)),
                            ),
                    ),
            )
            .child(
                // Subtle tag line (source/user tags on left, quiet `+` button on right)
                h_flex()
                    .w_full()
                    .px(px(16.))
                    .pt(px(8.))
                    .pb(px(4.))
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(4.))
                            .when(!preview.source_app.is_empty(), |row| {
                                row.child(
                                    div()
                                        .px(px(7.))
                                        .py(px(1.5))
                                        .rounded(px(5.))
                                        .bg(palette.chip_bg)
                                        .text_size(px(11.))
                                        .text_color(palette.text_secondary)
                                        .child(preview.source_app.clone()),
                                )
                            })
                            .children(preview.tags.iter().take(4).map(|t| {
                                div()
                                    .px(px(7.))
                                    .py(px(1.5))
                                    .rounded(px(5.))
                                    .bg(palette.chip_bg)
                                    .text_size(px(11.))
                                    .text_color(palette.text_secondary)
                                    .child(format!("#{t}"))
                            })),
                    )
                    .child(self.render_icon_btn(
                        "btn-preview-tag",
                        "plus",
                        false,
                        palette.text_tertiary,
                        palette,
                        cx.listener(|this, _, window, cx| {
                            this.dispatch_intent(PresenterAction::RequestQuickTag, window, cx);
                        }),
                    )),
            )
            .when_some(preview.color_swatch.as_ref(), |col, swatch| {
                let hex_val = swatch.hex.clone();
                let rgb_val = swatch.rgb.clone();
                let hsl_val = swatch.hsl.clone();
                col.child(
                    h_flex()
                        .px(px(16.))
                        .pb(px(4.))
                        .items_center()
                        .gap(px(6.))
                        .child(render_swatch_chip(swatch, cx))
                        .children(
                            [
                                ("btn-swatch-hex", hex_val),
                                ("btn-swatch-rgb", rgb_val),
                                ("btn-swatch-hsl", hsl_val),
                            ]
                            .into_iter()
                            .map(|(id, val)| {
                                let click_val = val.clone();
                                div()
                                    .id(id)
                                    .test_support()
                                    .px(px(6.))
                                    .py(px(2.))
                                    .rounded(px(5.))
                                    .bg(palette.chip_bg)
                                    .text_size(px(11.))
                                    .text_color(palette.text_secondary)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(palette.accent_soft_bg))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.dispatch_intent(
                                            PresenterAction::PasteQuickEntity {
                                                value: click_val.clone(),
                                            },
                                            window,
                                            cx,
                                        );
                                    }))
                                    .child(val)
                            }),
                        ),
                )
            })
            .when(!preview.quick_entities.is_empty(), |col| {
                let mut preview_btns = Vec::with_capacity(preview.quick_entities.len());
                for (ix, entity) in preview.quick_entities.iter().enumerate() {
                    preview_btns.push(self.render_quick_entity_button(
                        ("preview-entity", ix),
                        entity,
                        palette,
                        cx,
                    ));
                }
                col.child(
                    h_flex()
                        .px(px(16.))
                        .pb(px(4.))
                        .flex_wrap()
                        .items_center()
                        .gap(px(4.))
                        .children(preview_btns),
                )
            })
            .child(self.render_drawer_body(preview, palette))
            .child(
                // Subtle bottom-right exact timestamp + source app (1:1 matching screenshot #2)
                h_flex()
                    .w_full()
                    .px(px(16.))
                    .pb(px(6.))
                    .justify_end()
                    .gap(px(8.))
                    .text_size(px(11.))
                    .text_color(palette.text_tertiary)
                    .child(preview.time_label.clone())
                    .when(!preview.source_app.is_empty(), |row| {
                        row.child(preview.source_app.clone())
                    }),
            )
            .when(!preview.available_transforms.is_empty(), |col| {
                col.child(self.render_drawer_transforms(preview, palette, cx))
            })
            .when(self.more_actions_open, |col| {
                col.child(
                    h_flex()
                        .w_full()
                        .px(px(14.))
                        .py(px(6.))
                        .gap(px(6.))
                        .border_t_1()
                        .border_color(palette.hairline)
                        .bg(palette.input_bg)
                        .child(
                            div()
                                .id("btn-preview-plain")
                                .test_support()
                                .px(px(8.))
                                .py(px(3.))
                                .rounded(px(5.))
                                .bg(palette.window_bg)
                                .border_1()
                                .border_color(palette.input_border)
                                .text_size(px(11.))
                                .text_color(palette.text_secondary)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.more_actions_open = false;
                                    this.dispatch_intent(
                                        PresenterAction::ConfirmPaste {
                                            plain_text_only: true,
                                        },
                                        window,
                                        cx,
                                    );
                                }))
                                .child("纯文本粘贴"),
                        )
                        .child(
                            div()
                                .id("btn-preview-pin")
                                .test_support()
                                .px(px(8.))
                                .py(px(3.))
                                .rounded(px(5.))
                                .bg(palette.window_bg)
                                .border_1()
                                .border_color(palette.input_border)
                                .text_size(px(11.))
                                .text_color(palette.text_secondary)
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.more_actions_open = false;
                                    this.dispatch_intent(
                                        PresenterAction::ToggleWorkbenchPin {
                                            item_id: Some(item_id_pin.clone()),
                                        },
                                        window,
                                        cx,
                                    );
                                }))
                                .child(if preview.is_workbench_pinned {
                                    "撤出工作台"
                                } else {
                                    "钉入工作台"
                                }),
                        ),
                )
            })
            .child(
                // Minimal drawer footer (38px): Left [sparkles] [note], Right [··· 操作]
                h_flex()
                    .w_full()
                    .h(px(38.))
                    .px(px(12.))
                    .items_center()
                    .justify_between()
                    .border_t_1()
                    .border_color(palette.hairline)
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(4.))
                            .child(self.render_icon_btn(
                                "btn-preview-transforms-icon",
                                "sparkles",
                                preview.active_transform_id.is_some(),
                                if preview.active_transform_id.is_some() {
                                    palette.accent
                                } else {
                                    palette.text_secondary
                                },
                                palette,
                                cx.listener(|this, _, window, cx| {
                                    if let Some(first) = this
                                        .snapshot
                                        .preview
                                        .as_ref()
                                        .and_then(|p| p.available_transforms.first())
                                        .map(|t| t.id)
                                    {
                                        this.dispatch_intent(
                                            PresenterAction::TogglePreviewTransform {
                                                rule_id: Some(first),
                                            },
                                            window,
                                            cx,
                                        );
                                    }
                                }),
                            ))
                            .child(self.render_icon_btn(
                                "btn-preview-note",
                                "sticky-note",
                                preview.user_note.is_some(),
                                if preview.user_note.is_some() {
                                    palette.accent
                                } else {
                                    palette.text_secondary
                                },
                                palette,
                                cx.listener(|this, _, window, cx| {
                                    this.dispatch_intent(
                                        PresenterAction::RequestQuickNote,
                                        window,
                                        cx,
                                    );
                                }),
                            )),
                    )
                    .child(
                        h_flex()
                            .id("btn-preview-more")
                            .test_support()
                            .h(px(26.))
                            .px(px(8.))
                            .gap(px(4.))
                            .items_center()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(palette.input_border)
                            .text_size(px(11.5))
                            .text_color(palette.text_secondary)
                            .cursor_pointer()
                            .hover(|s| s.bg(palette.hover_pill_bg))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.more_actions_open = !this.more_actions_open;
                                cx.notify();
                            }))
                            .child(lucide_icon("ellipsis", 12.5, palette.text_secondary))
                            .child("操作"),
                    ),
            )
    }

    fn render_drawer_transforms(
        &self,
        preview: &PreviewViewModel,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let target_id = preview.id.clone();
        let active_rule = preview.active_transform_id;
        let mut controls: Vec<gpui_kit::AnyElement> = Vec::new();
        for (ix, opt) in preview.available_transforms.iter().take(5).enumerate() {
            let rule_id = opt.id;
            let paste_item_id = target_id.clone();
            let is_previewing = active_rule == Some(rule_id);
            controls.push(
                h_flex()
                    .items_center()
                    .rounded(px(6.))
                    .bg(if is_previewing {
                        palette.accent_soft_bg
                    } else {
                        palette.chip_bg
                    })
                    .overflow_hidden()
                    .child(
                        div()
                            .id(("preview-transform-paste", ix))
                            .test_support()
                            .px(px(7.))
                            .py(px(2.5))
                            .text_size(px(11.))
                            .text_color(if is_previewing {
                                palette.accent
                            } else {
                                palette.text_primary
                            })
                            .cursor_pointer()
                            .hover(|s| s.bg(palette.accent_soft_bg))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.dispatch_intent(
                                    PresenterAction::ApplyTransformAndPaste {
                                        item_id: Some(paste_item_id.clone()),
                                        rule_id,
                                        paste_immediately: true,
                                    },
                                    window,
                                    cx,
                                );
                            }))
                            .child(opt.label.clone()),
                    )
                    .child(
                        div()
                            .id(("preview-transform-toggle", ix))
                            .test_support()
                            .px(px(5.))
                            .py(px(2.5))
                            .border_l_1()
                            .border_color(palette.hairline)
                            .cursor_pointer()
                            .hover(|s| s.bg(palette.hover_pill_bg))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.dispatch_intent(
                                    PresenterAction::TogglePreviewTransform {
                                        rule_id: Some(rule_id),
                                    },
                                    window,
                                    cx,
                                );
                            }))
                            .child(lucide_icon(
                                "eye",
                                10.5,
                                if is_previewing {
                                    palette.accent
                                } else {
                                    palette.text_tertiary
                                },
                            )),
                    )
                    .into_any_element(),
            );
        }

        h_flex()
            .id("hud-preview-transforms")
            .test_support()
            .w_full()
            .px(px(14.))
            .pb(px(6.))
            .flex_wrap()
            .items_center()
            .gap(px(5.))
            .children(controls)
    }

    fn render_drawer_body(
        &self,
        preview: &PreviewViewModel,
        palette: &MacHudPalette,
    ) -> gpui_kit::AnyElement {
        let preview_img_path = preview
            .raw_image_path
            .as_deref()
            .or(preview.thumbnail_path.as_deref())
            .filter(|p| !p.trim().is_empty());

        if let Some(img_path) = preview_img_path {
            let fg_muted = palette.text_tertiary;
            let is_visible = self.snapshot.is_panel_visible;
            let ocr_clean = preview
                .ocr_text
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);

            return v_flex()
                .id("hud-preview-image-stage")
                .test_support()
                .flex_1()
                .w_full()
                .px(px(14.))
                .py(px(4.))
                .gap_2()
                .overflow_hidden()
                .child(
                    div()
                        .id("hud-preview-image-box")
                        .test_support()
                        .flex_1()
                        .w_full()
                        .min_h(px(160.))
                        .rounded(px(8.))
                        .bg(palette.input_bg)
                        .overflow_hidden()
                        .when(is_visible, |box_el| {
                            box_el.child(
                                img(PathBuf::from(img_path))
                                    .image_cache(&self.image_cache)
                                    .id("hud-preview-image")
                                    .size_full()
                                    .rounded(px(8.))
                                    .object_fit(ObjectFit::Contain)
                                    .with_loading(move || {
                                        div()
                                            .size_full()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_size(px(12.))
                                            .text_color(fg_muted)
                                            .child("正在解码原图...")
                                            .into_any_element()
                                    })
                                    .with_fallback(move || {
                                        div()
                                            .id("hud-preview-image-fallback")
                                            .size_full()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_size(px(12.))
                                            .text_color(fg_muted)
                                            .child("原图文件不存在或已被清理")
                                            .into_any_element()
                                    }),
                            )
                        }),
                )
                .when_some(ocr_clean, |col, ocr| {
                    col.child(
                        v_flex()
                            .id("hud-preview-ocr-drawer")
                            .role(Role::Region)
                            .test_support()
                            .aria_label(SharedString::from(ocr.clone()))
                            .w_full()
                            .max_h(px(120.))
                            .p(px(8.))
                            .gap(px(4.))
                            .rounded(px(8.))
                            .bg(palette.input_bg)
                            .overflow_hidden()
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(palette.accent)
                                    .child("OCR"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(palette.text_primary)
                                    .child(ocr),
                            ),
                    )
                })
                .into_any_element();
        }

        let display_text = resolve_preview_display_text(preview);

        // Seamless pure-white document body — no nested grey box, full scroll & text selection
        div()
            .id("hud-preview-body")
            .test_support()
            .aria_label(SharedString::from(display_text))
            .flex_1()
            .w_full()
            .px(px(12.))
            .py(px(4.))
            .overflow_hidden()
            .child(
                Textarea::new(&self.preview_textarea)
                    .readonly(true)
                    .appearance(false)
                    .bordered(false)
                    .h_full(),
            )
            .into_any_element()
    }

    /// Zero-height semantic status node for accessibility & headless UI tests (zero visual footer).
    fn render_hidden_status_beacon(&self) -> impl IntoElement {
        let status_label = SharedString::from(format!(
            "{:?}|cards={}|selected={}|density={:?}",
            self.snapshot.surface_mode,
            self.snapshot.cards.len(),
            self.snapshot.selected_ids.len(),
            self.snapshot.density
        ));
        div()
            .id("hud-status-summary")
            .role(Role::Status)
            .test_support()
            .aria_label(status_label)
            .h(px(0.))
            .overflow_hidden()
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
        div()
            .id(id)
            .test_support()
            .w(px(26.))
            .h(px(26.))
            .rounded(px(6.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .when(active, |el| el.bg(palette.accent_soft_bg))
            .hover(|s| s.bg(palette.hover_pill_bg))
            .on_click(on_click)
            .child(lucide_icon(icon, 13.5, icon_color))
            .into_any_element()
    }
}

impl Render for QollectHudView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = MacHudPalette::resolve(cx.theme().is_dark(), self.glass_opacity);
        let show_drawer = self.snapshot.density == WindowDensity::Normal
            && self.preview_drawer_open
            && self.snapshot.preview.is_some();

        v_flex()
            .id("qollect-hud-root")
            .key_context(HUD_KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .bg(palette.window_bg)
            .text_color(palette.text_primary)
            .on_action(cx.listener(|this, _: &HudMoveDown, window, cx| {
                this.dispatch_intent(PresenterAction::MoveFocusDown, window, cx);
            }))
            .on_action(cx.listener(|this, _: &HudMoveUp, window, cx| {
                this.dispatch_intent(PresenterAction::MoveFocusUp, window, cx);
            }))
            .on_action(cx.listener(|this, _: &HudConfirmPaste, window, cx| {
                this.dispatch_intent(
                    PresenterAction::ConfirmPaste {
                        plain_text_only: false,
                    },
                    window,
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &HudConfirmPlainPaste, window, cx| {
                this.dispatch_intent(
                    PresenterAction::ConfirmPaste {
                        plain_text_only: true,
                    },
                    window,
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &HudToggleSurface, window, cx| {
                this.dispatch_intent(PresenterAction::ToggleSurfaceMode, window, cx);
            }))
            .on_action(cx.listener(|this, _: &HudFocusSearch, window, cx| {
                this.dispatch_intent(PresenterAction::FocusSearchInput, window, cx);
            }))
            .on_action(cx.listener(|this, _: &HudSmartEscape, window, cx| {
                if this.overlay_editor.is_some() {
                    this.close_overlay(window, cx);
                } else {
                    this.dispatch_intent(PresenterAction::HandleEscape, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &HudSelectAllCards, window, cx| {
                this.dispatch_intent(PresenterAction::SelectAllVisible, window, cx);
            }))
            .on_action(cx.listener(|this, _: &HudCycleQueueMode, window, cx| {
                this.dispatch_intent(PresenterAction::CyclePasteQueueMode, window, cx);
            }))
            .on_action(cx.listener(|this, _: &HudConfirmMergePaste, window, cx| {
                this.dispatch_intent(
                    PresenterAction::ConfirmMergeSelectedPaste { separator: None },
                    window,
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &HudToggleFavorite, window, cx| {
                this.dispatch_intent(
                    PresenterAction::ToggleCollectionFavorite { item_id: None },
                    window,
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &HudToggleWorkbenchPin, window, cx| {
                this.dispatch_intent(
                    PresenterAction::ToggleWorkbenchPin { item_id: None },
                    window,
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &HudDeleteCard, window, cx| {
                this.dispatch_intent(PresenterAction::DeleteFocusedOrSelected, window, cx);
            }))
            .on_action(cx.listener(|this, _: &HudQuickNote, window, cx| {
                this.dispatch_intent(PresenterAction::RequestQuickNote, window, cx);
            }))
            .on_action(cx.listener(|this, _: &HudQuickTag, window, cx| {
                this.dispatch_intent(PresenterAction::RequestQuickTag, window, cx);
            }))
            .on_action(cx.listener(|this, _: &HudToggleDensity, window, cx| {
                let next = match this.snapshot.density {
                    WindowDensity::Normal => WindowDensity::Mini,
                    WindowDensity::Mini => WindowDensity::Normal,
                };
                this.dispatch_intent(PresenterAction::SetWindowDensity(next), window, cx);
            }))
            .on_action(cx.listener(|this, _: &HudJumpToday, window, cx| {
                this.dispatch_intent(
                    PresenterAction::JumpToTimelineBucket(TimelineBucket::Today),
                    window,
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &HudJumpYesterday, window, cx| {
                this.dispatch_intent(
                    PresenterAction::JumpToTimelineBucket(TimelineBucket::Yesterday),
                    window,
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &HudJumpLast7Days, window, cx| {
                this.dispatch_intent(
                    PresenterAction::JumpToTimelineBucket(TimelineBucket::Last7Days),
                    window,
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &HudJumpOlder, window, cx| {
                this.dispatch_intent(
                    PresenterAction::JumpToTimelineBucket(TimelineBucket::Older),
                    window,
                    cx,
                );
            }))
            .child(self.render_top_bar(&palette, cx))
            .when_some(self.overlay_editor.as_ref(), |root, overlay| {
                root.child(self.render_overlay_bar(overlay, &palette, cx))
            })
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .overflow_hidden()
                    .child(self.render_virtual_stream(&palette, cx)),
            )
            .when(show_drawer, |root| {
                let preview = self.snapshot.preview.as_ref().unwrap();
                root.child(
                    // Subtle click-to-dismiss peek strip on the left edge (58px)
                    div()
                        .id("hud-preview-backdrop-strip")
                        .absolute()
                        .top(px(36.))
                        .bottom_0()
                        .left_0()
                        .w(px(58.))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.preview_drawer_open = false;
                            this.more_actions_open = false;
                            cx.notify();
                        })),
                )
                .child(self.render_indented_preview_drawer(preview, &palette, cx))
            })
            .child(self.render_hidden_status_beacon())
    }
}

fn estimate_row_height_px(card: &CardViewModel, is_collection: bool) -> f32 {
    if is_collection {
        return COLLECTION_CARD_HEIGHT_PX;
    }
    if card.thumbnail_path.is_some() {
        return HISTORY_ROW_IMAGE_PX;
    }
    if card.user_note.is_some() || !card.quick_entities.is_empty() {
        return HISTORY_ROW_EXTRA_PX;
    }
    HISTORY_ROW_COMPACT_PX
}

fn collapse_single_line(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(140));
    let mut prev_ws = false;
    let mut chars = 0usize;
    for ch in raw.chars() {
        if ch.is_whitespace() {
            if !prev_ws && !out.is_empty() {
                out.push(' ');
                prev_ws = true;
                chars += 1;
            }
        } else {
            out.push(ch);
            prev_ws = false;
            chars += 1;
        }
        if chars >= 76 {
            out.push('…');
            break;
        }
    }
    out.trim().to_string()
}

fn format_two_line_snippet(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(180));
    let mut prev_ws = false;
    let mut chars = 0usize;
    for ch in raw.chars() {
        if ch.is_whitespace() {
            if !prev_ws && !out.is_empty() {
                out.push(' ');
                prev_ws = true;
                chars += 1;
            }
        } else {
            out.push(ch);
            prev_ws = false;
            chars += 1;
        }
        if chars >= 92 {
            out.push('…');
            break;
        }
    }
    out.trim().to_string()
}

fn resolve_preview_display_text(preview: &PreviewViewModel) -> String {
    if let Some(ref transformed) = preview.transformed_preview_text {
        transformed.clone()
    } else if preview.body_text.is_empty() {
        preview
            .ocr_text
            .clone()
            .unwrap_or_else(|| "[二进制图片 / 无文本内容]".to_string())
    } else {
        preview.body_text.clone()
    }
}

fn search_placeholder(mode: SurfaceMode, language: &str) -> SharedString {
    let is_zh = language.to_ascii_lowercase().starts_with("zh");
    match (mode, is_zh) {
        (SurfaceMode::History, true) => SharedString::from("搜索内容、标签、备注..."),
        (SurfaceMode::Collection, true) => SharedString::from("搜索收藏内容、标签..."),
        (SurfaceMode::History, false) => SharedString::from("Search content, tags, notes..."),
        (SurfaceMode::Collection, false) => SharedString::from("Search favorites..."),
    }
}

fn swatch_to_hsla(swatch: &ColorSwatch) -> Hsla {
    let packed = ((swatch.r as u32) << 24)
        | ((swatch.g as u32) << 16)
        | ((swatch.b as u32) << 8)
        | (swatch.a as u32);
    rgba(packed).into()
}

fn render_swatch_chip(swatch: &ColorSwatch, cx: &App) -> impl IntoElement {
    div()
        .w(px(15.))
        .h(px(15.))
        .rounded(px(4.))
        .border_1()
        .border_color(cx.theme().border)
        .bg(swatch_to_hsla(swatch))
}
