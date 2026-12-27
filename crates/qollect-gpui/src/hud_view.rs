use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::base::{VirtualListScrollHandle, v_virtual_list};
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, Size as ComponentSize,
    badge::Badge,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    kbd::Kbd,
    tag::Tag,
    v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::TestSupportExt as _;
use gpui_kit::{
    App, Context, Entity, FocusHandle, Hsla, ObjectFit, Pixels, RetainAllImageCache, Role,
    ScrollStrategy, SharedString, Subscription, Window, div, img, px, rgba, size,
};
use qollect_presenter::{
    CardViewModel, ColorSwatch, ContentTypeFilter, PasteQueueMode, PresenterAction,
    PreviewViewModel, QollectPresenter, QuickEntity, QuickEntityKind, ShellEffect, SurfaceMode,
    TimelineBucket, ViewSnapshot, WindowDensity,
};

use crate::host::HudShellHost;
use crate::keymap::{
    HUD_KEY_CONTEXT, HUD_SEARCH_SCOPE_CONTEXT, HudConfirmMergePaste, HudConfirmPaste,
    HudConfirmPlainPaste, HudCycleQueueMode, HudDeleteCard, HudFocusSearch, HudJumpLast7Days,
    HudJumpOlder, HudJumpToday, HudJumpYesterday, HudMoveDown, HudMoveUp, HudQuickNote,
    HudQuickTag, HudSelectAllCards, HudSmartEscape, HudToggleDensity, HudToggleFavorite,
    HudToggleSurface, HudToggleWorkbenchPin,
};

const CARD_ESTIMATED_HEIGHT_PX: f32 = 92.0;
const MAX_HUD_CACHED_IMAGES: usize = 128;

#[derive(Clone)]
enum QuickOverlayKind {
    Note { item_id: String },
    Tags { item_ids: Vec<String> },
}

struct QuickOverlayEditor {
    kind: QuickOverlayKind,
    input: Entity<InputState>,
    _subscription: Subscription,
}

/// Thin disposable GPUI HUD view (<900 LOC).
/// Owns zero SQL, zero filtering algorithms, and zero business rules — it strictly renders
/// `Arc<ViewSnapshot>` from `QollectPresenter` and dispatches `PresenterAction`s.
pub struct QollectHudView {
    presenter: Arc<QollectPresenter>,
    shell_host: Arc<dyn HudShellHost>,
    snapshot: Arc<ViewSnapshot>,
    focus_handle: FocusHandle,
    search_input: Entity<InputState>,
    _search_subscription: Subscription,
    scroll_handle: VirtualListScrollHandle,
    image_cache: Entity<RetainAllImageCache>,
    overlay_editor: Option<QuickOverlayEditor>,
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
        let placeholder = search_placeholder(initial_snapshot.surface_mode, &initial_snapshot.language);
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

        let focus_handle = cx.focus_handle();
        let image_cache = RetainAllImageCache::new(cx);
        search_input.update(cx, |input, cx| {
            input.focus(window, cx);
        });

        // Poll `watch::Receiver::has_changed` exclusively on GPUI's own executor so Tokio worker
        // threads never wake GPUI's thread-bound foreground scheduler directly.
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
            scroll_handle: VirtualListScrollHandle::new(),
            image_cache,
            overlay_editor: None,
            toast_message: None,
            suppress_search_change: false,
        }
    }

    pub fn snapshot(&self) -> &Arc<ViewSnapshot> {
        &self.snapshot
    }

    pub fn has_active_overlay(&self) -> bool {
        self.overlay_editor.is_some()
    }

    pub fn cached_image_count(&self, cx: &App) -> usize {
        self.image_cache.read(cx).len()
    }

    /// Execute a `PresenterAction` off the UI thread on GPUI's `background_executor` (driving
    /// Tokio SQLite I/O via `qollect_core::async_rt::block_on`) and apply the resulting
    /// `Arc<ViewSnapshot>` + `Vec<ShellEffect>` back on GPUI's foreground window thread.
    pub fn dispatch_intent(
        &mut self,
        action: PresenterAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let presenter = Arc::clone(&self.presenter);
        let bg_task = cx.background_executor().spawn(async move {
            qollect_core::async_rt::block_on(async move {
                presenter
                    .dispatch(action)
                    .await
                    .map(|effects| (presenter.snapshot(), effects))
            })
        });

        cx.spawn_in(window, async move |this, cx| {
            let outcome = bg_task.await;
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
        self.snapshot = next_snapshot;

        if density_changed {
            let (win_w, win_h) = crate::host::window_size_for_density(self.snapshot.density);
            window.resize(size(px(win_w), px(win_h)));
        }

        // Release decoded RGBA buffers & Direct3D VRAM textures immediately on tray hide
        // or when scrolling past the bounded cache soft cap.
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
            let placeholder = search_placeholder(self.snapshot.surface_mode, &self.snapshot.language);
            self.suppress_search_change = true;
            self.search_input.update(cx, |input, cx| {
                input.set_placeholder(placeholder, window, cx);
                if input.value().as_ref() != expected_input {
                    input.set_value(expected_input, window, cx);
                }
            });
            self.suppress_search_change = false;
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
                ShellEffect::HideWindow => {
                    self.shell_host.on_hide_window();
                }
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
        input.update(cx, |state, cx| {
            state.focus(window, cx);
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
        self.search_input.update(cx, |input, cx| {
            input.focus(window, cx);
        });
        match kind {
            QuickOverlayKind::Note { item_id } => {
                let note = (!raw.trim().is_empty()).then(|| raw.trim().to_string());
                self.dispatch_intent(
                    PresenterAction::UpdateItemNote { item_id, note },
                    window,
                    cx,
                );
            }
            QuickOverlayKind::Tags { item_ids } => {
                let tags: Vec<String> = raw
                    .split([',', '，'])
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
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
        cx.notify();
    }

    fn close_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.overlay_editor = None;
        self.search_input.update(cx, |input, cx| {
            input.focus(window, cx);
        });
        cx.notify();
    }

    fn render_top_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let is_history = self.snapshot.surface_mode == SurfaceMode::History;
        let is_mini = self.snapshot.density == WindowDensity::Mini;
        let pinned_only = self.snapshot.active_filter.workbench_pinned_only;
        let queue_label = match self.snapshot.queue_mode {
            PasteQueueMode::Off => "队列: 关",
            PasteQueueMode::Fifo => "队列: FIFO",
            PasteQueueMode::Lifo => "队列: LIFO",
        };

        v_flex()
            .w_full()
            .gap_2()
            .p_3()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new("tab-history")
                                    .with_size(ComponentSize::Small)
                                    .label("历史流")
                                    .when(is_history, |b| b.primary())
                                    .when(!is_history, |b| b.ghost())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.dispatch_intent(
                                            PresenterAction::SetSurfaceMode(SurfaceMode::History),
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                Button::new("tab-collection")
                                    .with_size(ComponentSize::Small)
                                    .label("收藏夹")
                                    .when(!is_history, |b| b.primary())
                                    .when(is_history, |b| b.ghost())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.dispatch_intent(
                                            PresenterAction::SetSurfaceMode(
                                                SurfaceMode::Collection,
                                            ),
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(Kbd::label("Tab")),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new("btn-workbench-pin-filter")
                                    .with_size(ComponentSize::Small)
                                    .label(if pinned_only { "工作台钉选✓" } else { "工作台钉选" })
                                    .when(pinned_only, |b| b.info())
                                    .when(!pinned_only, |b| b.ghost())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.dispatch_intent(
                                            PresenterAction::ToggleWorkbenchPinnedFilter,
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                Button::new("btn-queue-mode")
                                    .with_size(ComponentSize::Small)
                                    .label(queue_label)
                                    .when(self.snapshot.queue_mode != PasteQueueMode::Off, |b| {
                                        b.warning()
                                    })
                                    .when(self.snapshot.queue_mode == PasteQueueMode::Off, |b| {
                                        b.ghost()
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.dispatch_intent(
                                            PresenterAction::CyclePasteQueueMode,
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                Button::new("btn-density-toggle")
                                    .with_size(ComponentSize::Small)
                                    .ghost()
                                    .label(if is_mini { "双栏预览" } else { "极简窗" })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let target = match this.snapshot.density {
                                            WindowDensity::Normal => WindowDensity::Mini,
                                            WindowDensity::Mini => WindowDensity::Normal,
                                        };
                                        this.dispatch_intent(
                                            PresenterAction::SetWindowDensity(target),
                                            window,
                                            cx,
                                        );
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .id("hud-search-scope")
                    .key_context(HUD_SEARCH_SCOPE_CONTEXT)
                    .w_full()
                    .child(
                        Input::new(&self.search_input)
                            .id("hud-search-input")
                            .aria_label("Search clipboard history")
                            .cleanable(true)
                            .w_full(),
                    ),
            )
            .child(self.render_filter_chips(cx))
    }

    fn render_filter_chips(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let active_type = self.snapshot.active_filter.type_filter;
        let has_filters = self.snapshot.active_filter.has_user_applied_filters();
        let selected_count = self.snapshot.selected_ids.len();

        let type_specs = [
            ("filter-type-all", "全部", ContentTypeFilter::All),
            ("filter-type-text", "文本", ContentTypeFilter::Text),
            ("filter-type-image", "图片", ContentTypeFilter::Image),
            ("filter-type-link", "链接", ContentTypeFilter::Link),
            ("filter-type-file", "文件", ContentTypeFilter::File),
            ("filter-type-code", "代码", ContentTypeFilter::Code),
        ];

        h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .gap_1()
            .children(type_specs.into_iter().map(|(id, label, filter_val)| {
                let is_active = active_type == filter_val;
                Button::new(id)
                    .with_size(ComponentSize::XSmall)
                    .label(label)
                    .when(is_active, |b| b.secondary())
                    .when(!is_active, |b| b.ghost())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.dispatch_intent(
                            PresenterAction::SetTypeFilter(filter_val),
                            window,
                            cx,
                        );
                    }))
            }))
            .children(
                self.snapshot
                    .available_tags
                    .iter()
                    .take(6)
                    .enumerate()
                    .map(|(ix, tag)| {
                        let tag_str = tag.clone();
                        let active = self
                            .snapshot
                            .active_filter
                            .selected_tags
                            .iter()
                            .any(|t| t == &tag_str);
                        Button::new(("filter-tag", ix))
                            .with_size(ComponentSize::XSmall)
                            .label(format!("#{tag_str}"))
                            .when(active, |b| b.primary())
                            .when(!active, |b| b.ghost())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.dispatch_intent(
                                    PresenterAction::ToggleTagFilter(tag_str.clone()),
                                    window,
                                    cx,
                                );
                            }))
                    }),
            )
            .when(has_filters, |row| {
                row.child(
                    Button::new("btn-clear-filters")
                        .with_size(ComponentSize::XSmall)
                        .danger()
                        .label("清空筛选")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.dispatch_intent(PresenterAction::ClearActiveFilters, window, cx);
                        })),
                )
            })
            .when(selected_count > 0, |row| {
                row.child(
                    Button::new("btn-merge-selected")
                        .with_size(ComponentSize::XSmall)
                        .primary()
                        .label(format!("合并粘贴 ({selected_count})"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.dispatch_intent(
                                PresenterAction::ConfirmMergeSelectedPaste { separator: None },
                                window,
                                cx,
                            );
                        })),
                )
            })
    }

    fn render_overlay_bar(&self, overlay: &QuickOverlayEditor, cx: &mut Context<Self>) -> impl IntoElement {
        let title = match &overlay.kind {
            QuickOverlayKind::Note { .. } => "编辑备注",
            QuickOverlayKind::Tags { item_ids } => {
                if item_ids.len() > 1 {
                    "批量标签"
                } else {
                    "编辑标签"
                }
            }
        };
        let kind_for_save = overlay.kind.clone();
        let input_entity = overlay.input.clone();

        h_flex()
            .id("hud-quick-overlay")
            .w_full()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .bg(cx.theme().secondary)
            .border_b_1()
            .border_color(cx.theme().border)
            .child(Tag::primary().with_size(ComponentSize::Small).child(title))
            .child(
                Input::new(&overlay.input)
                    .id("hud-overlay-input")
                    .aria_label(title)
                    .w_full(),
            )
            .child(
                Button::new("btn-overlay-save")
                    .with_size(ComponentSize::Small)
                    .primary()
                    .label("保存")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let raw = input_entity.read(cx).value().to_string();
                        this.commit_overlay_value(kind_for_save.clone(), raw, window, cx);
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

    fn render_virtual_stream(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let card_count = self.snapshot.cards.len();
        if card_count == 0 {
            let empty_msg = if self.snapshot.active_filter.has_user_applied_filters() {
                "无匹配剪贴板记录 (按 Esc 清空筛选)"
            } else if self.snapshot.surface_mode == SurfaceMode::Collection {
                "收藏夹暂无条目 (在历史流按 Alt+F 加入收藏)"
            } else {
                "暂无剪贴板历史记录"
            };
            return div()
                .id("hud-empty-state")
                .role(Role::Status)
                .test_support()
                .aria_label(empty_msg)
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(cx.theme().muted_foreground)
                .child(empty_msg)
                .into_any_element();
        }

        let item_sizes = Rc::new(vec![
            size(px(320.), px(CARD_ESTIMATED_HEIGHT_PX));
            card_count
        ]);
        let entity = cx.entity();

        v_flex()
            .size_full()
            .overflow_hidden()
            .child(
                div().flex_1().w_full().overflow_hidden().child(
                    v_virtual_list(
                        entity,
                        "hud-card-virtual-list",
                        item_sizes,
                        |view, visible_range: Range<usize>, _window, cx| {
                            let mut rows = Vec::with_capacity(visible_range.len());
                            for ix in visible_range {
                                if let Some(card) = view.snapshot.cards.get(ix).cloned() {
                                    rows.push(view.render_card_row(ix, &card, cx));
                                }
                            }
                            rows
                        },
                    )
                    .track_scroll(&self.scroll_handle),
                ),
            )
            .when(self.snapshot.has_more, |col| {
                col.child(
                    div()
                        .w_full()
                        .p_2()
                        .border_t_1()
                        .border_color(cx.theme().border)
                        .child(
                            Button::new("btn-load-more")
                                .with_size(ComponentSize::Small)
                                .ghost()
                                .w_full()
                                .label("加载更多历史记录")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.dispatch_intent(PresenterAction::LoadMore, window, cx);
                                })),
                        ),
                )
            })
            .into_any_element()
    }

    fn render_card_row(
        &self,
        ix: usize,
        card: &CardViewModel,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let card_id = card.id.clone();
        let card_id_for_fav = card.id.clone();
        let card_id_for_select = card.id.clone();
        let border_col = if card.is_focused {
            cx.theme().primary
        } else if card.is_selected {
            cx.theme().warning
        } else {
            cx.theme().border
        };
        let bg_col = if card.is_focused {
            cx.theme().secondary
        } else {
            cx.theme().background
        };

        let headline = card
            .ai_title
            .as_deref()
            .or_else(|| card.link_summary.as_ref().map(|l| l.domain.as_str()))
            .or_else(|| card.file_summary.as_ref().map(|f| f.primary_name.as_str()))
            .unwrap_or(card.snippet.as_str());
        let headline_shared = SharedString::from(headline.to_string());

        div()
            .id(("hud-card", ix))
            .test_support()
            .aria_label(headline_shared.clone())
            .w_full()
            .px_2()
            .py_1()
            .on_click(cx.listener(move |this, event: &gpui_kit::ClickEvent, window, cx| {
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
                    this.dispatch_intent(PresenterAction::FocusIndex(ix), window, cx);
                }
            }))
            .child(
                v_flex()
                    .w_full()
                    .p_2()
                    .gap_1()
                    .rounded(cx.theme().radius)
                    .border_1()
                    .border_color(border_col)
                    .bg(bg_col)
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .when_some(card.queue_badge, |row, badge_num| {
                                        row.child(Badge::new().count(badge_num))
                                    })
                                    .child(
                                        Tag::secondary()
                                            .with_size(ComponentSize::Small)
                                            .child(card.item_type.clone()),
                                    )
                                    .when_some(card.code_language.clone(), |row, lang| {
                                        row.child(
                                            Tag::info()
                                                .with_size(ComponentSize::Small)
                                                .child(lang),
                                        )
                                    })
                                    .when(card.is_workbench_pinned, |row| {
                                        row.child(
                                            Tag::warning()
                                                .with_size(ComponentSize::Small)
                                                .child("工作台"),
                                        )
                                    })
                                    .when(!card.source_app.is_empty(), |row| {
                                        row.child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .child(card.source_app.clone()),
                                        )
                                    }),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(card.time_label.clone()),
                                    )
                                    .child(
                                        Button::new(("btn-card-fav", ix))
                                            .with_size(ComponentSize::XSmall)
                                            .ghost()
                                            .label(if card.is_collection_favorite {
                                                "★"
                                            } else {
                                                "☆"
                                            })
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                cx.stop_propagation();
                                                this.dispatch_intent(
                                                    PresenterAction::ToggleCollectionFavorite {
                                                        item_id: Some(card_id_for_fav.clone()),
                                                    },
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap_2()
                            .when_some(card.thumbnail_path.as_deref(), |row, thumb_path| {
                                row.child(self.render_card_thumbnail(ix, thumb_path, cx))
                            })
                            .when_some(card.color_swatch.as_ref(), |row, swatch| {
                                row.child(render_swatch_chip(swatch, cx))
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .truncate()
                                    .text_sm()
                                    .text_color(cx.theme().foreground)
                                    .child(if card.snippet.is_empty() && card.item_type == "image" {
                                        "[截图 / 无 OCR 文字]".to_string()
                                    } else {
                                        card.snippet.clone()
                                    }),
                            ),
                    )
                    .when(
                        card.user_note.is_some()
                            || !card.tags.is_empty()
                            || !card.quick_entities.is_empty(),
                        |col| {
                            let mut quick_btns = Vec::new();
                            for (e_ix, entity) in card.quick_entities.iter().take(2).enumerate() {
                                quick_btns.push(self.render_quick_entity_button(
                                    ("card-entity", ix * 10 + e_ix),
                                    entity,
                                    cx,
                                ));
                            }
                            col.child(
                                h_flex()
                                    .w_full()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_1()
                                    .when_some(card.user_note.clone(), |row, note| {
                                        row.child(
                                            Tag::success()
                                                .with_size(ComponentSize::Small)
                                                .child(format!("备注: {note}")),
                                        )
                                    })
                                    .children(card.tags.iter().take(3).map(|t| {
                                        Tag::secondary()
                                            .with_size(ComponentSize::Small)
                                            .outline()
                                            .child(format!("#{t}"))
                                    }))
                                    .children(quick_btns)
                                    .child(
                                        Button::new(("btn-card-paste", ix))
                                            .with_size(ComponentSize::XSmall)
                                            .ghost()
                                            .label("粘贴")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                cx.stop_propagation();
                                                let _ = &card_id;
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
                                            })),
                                    ),
                            )
                        },
                    ),
            )
            .into_any_element()
    }

    fn render_card_thumbnail(
        &self,
        ix: usize,
        thumb_path: &str,
        cx: &App,
    ) -> gpui_kit::AnyElement {
        let fg_muted = cx.theme().muted_foreground;
        let is_visible = self.snapshot.is_panel_visible;
        div()
            .id(("hud-card-thumb-box", ix))
            .test_support()
            .w(px(56.))
            .h(px(40.))
            .rounded(px(6.))
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().secondary)
            .overflow_hidden()
            .when(is_visible, |box_el| {
                box_el.child(
                    img(PathBuf::from(thumb_path))
                        .image_cache(&self.image_cache)
                        .id(("hud-card-thumb", ix))
                        .size_full()
                        .rounded(px(6.))
                        .object_fit(ObjectFit::Cover)
                        .with_fallback(move || {
                            div()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_xs()
                                .text_color(fg_muted)
                                .child("IMG")
                                .into_any_element()
                        }),
                )
            })
            .into_any_element()
    }

    fn render_quick_entity_button(
        &self,
        id: impl Into<gpui_kit::ElementId>,
        entity: &QuickEntity,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let prefix = match entity.kind {
            QuickEntityKind::VerificationCode => "验证码",
            QuickEntityKind::MeetingId => "会议号",
            QuickEntityKind::Url => "链接",
            QuickEntityKind::Email => "邮箱",
        };
        let value_to_paste = entity.value.clone();
        Button::new(id)
            .with_size(ComponentSize::XSmall)
            .primary()
            .label(format!("{prefix}: {}", entity.label))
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
            .into_any_element()
    }

    fn render_preview_pane(
        &self,
        preview_opt: Option<&PreviewViewModel>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(preview) = preview_opt else {
            return div()
                .id("hud-preview-empty")
                .test_support()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("选择左侧条目查看完整内容预览")
                .into_any_element();
        };

        let item_id = preview.id.clone();
        let item_id_pin = preview.id.clone();

        v_flex()
            .id("hud-preview-pane")
            .test_support()
            .size_full()
            .p_3()
            .gap_3()
            .overflow_hidden()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .pb_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        Tag::primary()
                                            .with_size(ComponentSize::Small)
                                            .child(preview.item_type.clone()),
                                    )
                                    .when(!preview.source_app.is_empty(), |row| {
                                        row.child(
                                            div()
                                                .text_sm()
                                                .text_color(cx.theme().foreground)
                                                .child(preview.source_app.clone()),
                                        )
                                    }),
                            )
                            .when(!preview.window_title.is_empty(), |col| {
                                col.child(
                                    div()
                                        .text_xs()
                                        .truncate()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(preview.window_title.clone()),
                                )
                            }),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new("btn-preview-paste")
                                    .with_size(ComponentSize::Small)
                                    .primary()
                                    .label("粘贴")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.dispatch_intent(
                                            PresenterAction::ConfirmPaste {
                                                plain_text_only: false,
                                            },
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                Button::new("btn-preview-plain")
                                    .with_size(ComponentSize::Small)
                                    .secondary()
                                    .label("纯文本")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.dispatch_intent(
                                            PresenterAction::ConfirmPaste {
                                                plain_text_only: true,
                                            },
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                Button::new("btn-preview-fav")
                                    .with_size(ComponentSize::Small)
                                    .ghost()
                                    .label(if preview.is_collection_favorite {
                                        "取消收藏"
                                    } else {
                                        "收藏"
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.dispatch_intent(
                                            PresenterAction::ToggleCollectionFavorite {
                                                item_id: Some(item_id.clone()),
                                            },
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                Button::new("btn-preview-pin")
                                    .with_size(ComponentSize::Small)
                                    .ghost()
                                    .label(if preview.is_workbench_pinned {
                                        "撤出工作台"
                                    } else {
                                        "钉入工作台"
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.dispatch_intent(
                                            PresenterAction::ToggleWorkbenchPin {
                                                item_id: Some(item_id_pin.clone()),
                                            },
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                Button::new("btn-preview-note")
                                    .with_size(ComponentSize::Small)
                                    .ghost()
                                    .label("备注")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.dispatch_intent(
                                            PresenterAction::RequestQuickNote,
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                Button::new("btn-preview-tag")
                                    .with_size(ComponentSize::Small)
                                    .ghost()
                                    .label("标签")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.dispatch_intent(
                                            PresenterAction::RequestQuickTag,
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                Button::new("btn-preview-delete")
                                    .with_size(ComponentSize::Small)
                                    .danger()
                                    .label("删除")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.dispatch_intent(
                                            PresenterAction::DeleteFocusedOrSelected,
                                            window,
                                            cx,
                                        );
                                    })),
                            ),
                    ),
            )
            .when_some(preview.color_swatch.as_ref(), |col, swatch| {
                let hex_val = swatch.hex.clone();
                let rgb_val = swatch.rgb.clone();
                let hsl_val = swatch.hsl.clone();
                col.child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(render_swatch_chip(swatch, cx))
                        .child(
                            Button::new("btn-swatch-hex")
                                .with_size(ComponentSize::XSmall)
                                .secondary()
                                .label(swatch.hex.clone())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.dispatch_intent(
                                        PresenterAction::PasteQuickEntity {
                                            value: hex_val.clone(),
                                        },
                                        window,
                                        cx,
                                    );
                                })),
                        )
                        .child(
                            Button::new("btn-swatch-rgb")
                                .with_size(ComponentSize::XSmall)
                                .ghost()
                                .label(swatch.rgb.clone())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.dispatch_intent(
                                        PresenterAction::PasteQuickEntity {
                                            value: rgb_val.clone(),
                                        },
                                        window,
                                        cx,
                                    );
                                })),
                        )
                        .child(
                            Button::new("btn-swatch-hsl")
                                .with_size(ComponentSize::XSmall)
                                .ghost()
                                .label(swatch.hsl.clone())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.dispatch_intent(
                                        PresenterAction::PasteQuickEntity {
                                            value: hsl_val.clone(),
                                        },
                                        window,
                                        cx,
                                    );
                                })),
                        ),
                )
            })
            .when(!preview.quick_entities.is_empty(), |col| {
                let mut preview_btns = Vec::with_capacity(preview.quick_entities.len());
                for (ix, entity) in preview.quick_entities.iter().enumerate() {
                    preview_btns.push(self.render_quick_entity_button(
                        ("preview-entity", ix),
                        entity,
                        cx,
                    ));
                }
                col.child(
                    h_flex()
                        .flex_wrap()
                        .items_center()
                        .gap_1()
                        .children(preview_btns),
                )
            })
            .when(preview.is_render_truncated, |col| {
                col.child(
                    Tag::warning()
                        .with_size(ComponentSize::Small)
                        .child("大文本保护：当前仅渲染前 2,000 字符，粘贴时自动还原完整正文"),
                )
            })
            .child(self.render_preview_content_body(preview, cx))
            .into_any_element()
    }

    fn render_preview_content_body(
        &self,
        preview: &PreviewViewModel,
        cx: &App,
    ) -> gpui_kit::AnyElement {
        let preview_img_path = preview
            .raw_image_path
            .as_deref()
            .or(preview.thumbnail_path.as_deref())
            .filter(|p| !p.trim().is_empty());

        if let Some(img_path) = preview_img_path {
            let fg_muted = cx.theme().muted_foreground;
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
                .gap_2()
                .overflow_hidden()
                .child(
                    div()
                        .id("hud-preview-image-box")
                        .test_support()
                        .flex_1()
                        .w_full()
                        .min_h(px(180.))
                        .p_2()
                        .rounded(cx.theme().radius)
                        .border_1()
                        .border_color(cx.theme().border)
                        .bg(cx.theme().secondary)
                        .overflow_hidden()
                        .when(is_visible, |box_el| {
                            box_el.child(
                                img(PathBuf::from(img_path))
                                    .image_cache(&self.image_cache)
                                    .id("hud-preview-image")
                                    .size_full()
                                    .rounded(cx.theme().radius)
                                    .object_fit(ObjectFit::Contain)
                                    .with_loading(move || {
                                        div()
                                            .size_full()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_xs()
                                            .text_color(fg_muted)
                                            .child("正在解码原图纹理...")
                                            .into_any_element()
                                    })
                                    .with_fallback(move || {
                                        div()
                                            .id("hud-preview-image-fallback")
                                            .size_full()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_xs()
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
                            .max_h(px(140.))
                            .p_2()
                            .gap_1()
                            .rounded(cx.theme().radius)
                            .border_1()
                            .border_color(cx.theme().border)
                            .bg(cx.theme().secondary)
                            .overflow_hidden()
                            .child(
                                Tag::info()
                                    .with_size(ComponentSize::Small)
                                    .child("OCR 识别文本"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().foreground)
                                    .child(ocr),
                            ),
                    )
                })
                .into_any_element();
        }

        div()
            .id("hud-preview-body")
            .test_support()
            .aria_label(SharedString::from(preview.body_text.clone()))
            .flex_1()
            .w_full()
            .p_3()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().secondary)
            .overflow_hidden()
            .text_sm()
            .text_color(cx.theme().foreground)
            .child(if preview.body_text.is_empty() {
                preview
                    .ocr_text
                    .clone()
                    .unwrap_or_else(|| "[二进制图片 / 无文本内容]".to_string())
            } else {
                preview.body_text.clone()
            })
            .into_any_element()
    }

    fn render_footer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let count_text = format!(
            "条目: {}{}",
            self.snapshot.cards.len(),
            if self.snapshot.has_more { "+" } else { "" }
        );
        let status_label = SharedString::from(format!(
            "{:?}|cards={}|selected={}|density={:?}",
            self.snapshot.surface_mode,
            self.snapshot.cards.len(),
            self.snapshot.selected_ids.len(),
            self.snapshot.density
        ));

        h_flex()
            .w_full()
            .px_3()
            .py_1()
            .border_t_1()
            .border_color(cx.theme().border)
            .items_center()
            .justify_between()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("hud-status-summary")
                            .role(Role::Status)
                            .test_support()
                            .aria_label(status_label)
                            .child(count_text),
                    )
                    .when_some(self.toast_message.clone(), |row, msg| {
                        row.child(Tag::danger().with_size(ComponentSize::Small).child(msg))
                    }),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .child(Kbd::label("↑↓"))
                    .child("导航")
                    .child(Kbd::label("Enter"))
                    .child("粘贴")
                    .child(Kbd::label("F2"))
                    .child("备注")
                    .child(Kbd::label("Esc"))
                    .child("返回/隐藏"),
            )
    }
}

impl Render for QollectHudView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_normal = self.snapshot.density == WindowDensity::Normal;

        v_flex()
            .id("qollect-hud-root")
            .key_context(HUD_KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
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
            .child(self.render_top_bar(cx))
            .when_some(self.overlay_editor.as_ref(), |root, overlay| {
                root.child(self.render_overlay_bar(overlay, cx))
            })
            .child(
                h_flex()
                    .flex_1()
                    .w_full()
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .when(is_normal, |pane| {
                                pane.w(Pixels::from(360.0))
                                    .border_r_1()
                                    .border_color(cx.theme().border)
                            })
                            .when(!is_normal, |pane| pane.w_full())
                            .child(self.render_virtual_stream(cx)),
                    )
                    .when(is_normal, |split| {
                        split.child(
                            div()
                                .flex_1()
                                .h_full()
                                .overflow_hidden()
                                .child(self.render_preview_pane(self.snapshot.preview.as_ref(), cx)),
                        )
                    }),
            )
            .child(self.render_footer(cx))
    }
}

fn search_placeholder(mode: SurfaceMode, language: &str) -> SharedString {
    let is_zh = language.to_ascii_lowercase().starts_with("zh");
    match (mode, is_zh) {
        (SurfaceMode::History, true) => SharedString::from("搜索历史剪贴板、OCR、备注或 #标签..."),
        (SurfaceMode::Collection, true) => SharedString::from("在收藏夹中搜索 (独立筛选)..."),
        (SurfaceMode::History, false) => {
            SharedString::from("Search clipboard history, OCR, notes, or #tags...")
        }
        (SurfaceMode::Collection, false) => {
            SharedString::from("Search within Collection favorites...")
        }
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
        .w(px(16.))
        .h(px(16.))
        .rounded(px(4.))
        .border_1()
        .border_color(cx.theme().border)
        .bg(swatch_to_hsla(swatch))
}
