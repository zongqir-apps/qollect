use super::*;

impl QollectHudView {
    pub(super) fn render_top_bar(&self, is_mini: bool, palette: &MacHudPalette, cx: &mut Context<Self>) -> impl IntoElement {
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
                                this.presenter.update_ui_prefs_async(move |prefs| {
                                    prefs.glass_opacity = Some(next);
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
            .when(self.type_filter_open, |col| {
                col.child(
                    div().child(self.render_type_filter_strip(palette, cx))
                        .with_animation("hud-type-strip-anim", Animation::new(Duration::from_millis(ANIM_FAST_MS)).with_easing(ease_out_quint()), |el, d| el.opacity(0.35 + 0.65 * d)),
                )
            })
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
                                    .text_size(px(10.5)).font_medium().text_color(palette.accent).cursor_pointer()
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
                    col.child(
                        div().child(render_tag_filter_panel(
                            &self.snapshot.tag_facets,
                            &self.snapshot.active_filter.selected_tags,
                            self.snapshot.active_filter.tag_match_all,
                            &self.tag_filter_search,
                            palette,
                            cx,
                            |view, ev, window, cx| view.handle_tag_filter_event(ev, window, cx),
                        ))
                        .with_animation("hud-tag-panel-anim", Animation::new(Duration::from_millis(ANIM_FAST_MS)).with_easing(ease_out_quint()), |el, d| el.opacity(0.35 + 0.65 * d)),
                    )
                },
            )
            .when(self.tray_pin_hint_visible, |col| {
                col.child(
                    h_flex()
                        .id("hud-tray-pin-hint")
                        .test_support()
                        .w_full()
                        .px(px(if is_mini { 8. } else { 12. }))
                        .py(px(4.))
                        .gap(px(6.))
                        .items_center()
                        .justify_between()
                        .bg(palette.accent_soft_bg)
                        .border_t_1()
                        .border_color(palette.hairline)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(10.5))
                                .text_color(palette.text_secondary)
                                .child("想鼠标一点就开？点右下角 ^ 把 Qollect 图标拖到任务栏即可（或随时按当前热键）"),
                        )
                        .child(
                            div()
                                .id("btn-dismiss-tray-hint")
                                .test_support()
                                .flex_shrink_0()
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.tray_pin_hint_visible = false;
                                    this.presenter.update_ui_prefs_async(|prefs| {
                                        prefs.tray_pin_hint_dismissed = true;
                                    });
                                    cx.notify();
                                }))
                                .child(lucide_icon("x", 11.0, palette.text_tertiary)),
                        ),
                )
            })
            .child(div().w_full().h(px(1.)).bg(palette.hairline))
    }

    pub(super) fn render_type_filter_strip(&self, palette: &MacHudPalette, cx: &mut Context<Self>) -> impl IntoElement {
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

    pub(super) fn render_hidden_status_beacon(&self) -> impl IntoElement {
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
