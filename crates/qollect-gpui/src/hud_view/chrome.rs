use super::*;

impl QollectHudView {
    pub(super) fn render_top_bar(&self, is_mini: bool, palette: &MacHudPalette, cx: &mut Context<Self>) -> impl IntoElement {
        let loc = self.locale();
        let h = hud_text(loc);
        let is_collection = self.snapshot.surface_mode == SurfaceMode::Collection;
        let is_always_on_top = self.shell_host.is_always_on_top();
        let has_type_filter = self.snapshot.active_filter.type_filter != ContentTypeFilter::All;
        let has_source_filter = self.snapshot.active_filter.source_app.is_some();
        let has_manual_tags = self.snapshot.tag_facets.iter().any(|f| !f.is_ai_only);
        let has_committed_filters = self.snapshot.active_filter.has_committed_user_filters();
        let update_badge = self.settings_handles.as_ref().and_then(|h| h.available_update());

        let (title_h, title_px, search_px, search_pb) = if is_mini { (26.0, 6.0, 8.0, 5.0) } else { (NORMAL_TITLE_BAR_HEIGHT_PX, 10.0, 12.0, 8.0) };
        let (search_gap, ctrl_h, ctrl_r, ctrl_icon) = if is_mini { (4.0, 22.0, RADIUS_SM, 11.5) } else { (6.0, 29.0, RADIUS_MD, 13.0) };

        let is_density_mini = self.snapshot.density == WindowDensity::Mini;
        let calm = |el: gpui_kit::AnyElement, keep_bright: bool| if keep_bright { el } else { div().opacity(if is_mini { 0.82 } else { 0.86 }).group_hover("hud-titlebar-group", |s| s.opacity(1.0)).child(el).into_any_element() };
        v_flex()
            .w_full()
            .child(
                h_flex().group("hud-titlebar-group").w_full().h(px(title_h)).px(px(title_px)).items_center().justify_between()
                    .child(calm(self.render_icon_btn_sized(
                        "btn-density-toggle", if is_density_mini { "expand" } else { "minimize-2" },
                        if is_density_mini { h.tip_expand_normal } else { h.tip_shrink_mini },
                        false, palette.icon_muted, is_mini, palette,
                        cx.listener(|this, _, window, cx| {
                            let target = match this.snapshot.density {
                                WindowDensity::Normal => WindowDensity::Mini,
                                WindowDensity::Mini => WindowDensity::Normal,
                            };
                            this.dispatch_intent(PresenterAction::SetWindowDensity(target), window, cx);
                        }),
                    ), false))
                    .child(div().id("hud-titlebar-drag-area").test_support().flex_1().h_full().window_control_area(WindowControlArea::Drag))
                    .child(
                        h_flex().items_center().gap(px(if is_mini { 1. } else { 2. }))
                            .child(calm(self.render_icon_btn_sized(
                                "btn-quick-note-create", "square-pen", h.tip_quick_note, self.overlays.modal.quick_note().is_some(),
                                palette.icon_muted, is_mini, palette,
                                cx.listener(|this, _, window, cx| this.open_quick_note_modal(window, cx)),
                            ), self.overlays.modal.quick_note().is_some()))
                            .when(self.settings_handles.is_some(), |row| {
                                let has_update = update_badge.is_some();
                                let tip = match update_badge.as_ref() {
                                    Some(u) => qollect_presenter::i18n::hud::settings_update_tooltip(loc, &u.version),
                                    None => h.tip_settings.to_string(),
                                };
                                let btn = div()
                                    .relative()
                                    .child(self.render_icon_btn_sized(
                                        "btn-open-settings", "settings", tip, false, palette.icon_muted, is_mini, palette,
                                        cx.listener(|this, _, _, cx| {
                                            if let Some(ref handles) = this.settings_handles {
                                                handles.open_or_focus(cx);
                                            }
                                        }),
                                    ))
                                    .when(has_update, |d| {
                                        d.child(div().id("hud-update-dot").absolute().top(px(3.)).right(px(3.)).w(px(6.)).h(px(6.)).rounded(px(RADIUS_PILL)).bg(palette.accent))
                                    })
                                    .into_any_element();
                                row.child(calm(btn, has_update))
                            })
                            .child(calm(self.render_icon_btn_sized(
                                "btn-always-on-top", "pin", if is_always_on_top { h.tip_unpin } else { h.tip_pin }, is_always_on_top,
                                if is_always_on_top { palette.accent } else { palette.icon_muted }, is_mini, palette,
                                cx.listener(|this, _, _, cx| {
                                    this.queue_auto_pinned = false;
                                    let next = !this.shell_host.is_always_on_top();
                                    this.shell_host.set_always_on_top(next);
                                    cx.notify();
                                }),
                            ), is_always_on_top))
                            .child(calm(self.render_icon_btn_sized(
                                "btn-hide-to-tray", "x", h.tip_hide_tray, false, palette.icon_muted, is_mini, palette,
                                cx.listener(|this, _, window, cx| {
                                    this.shell_host.on_hide_window();
                                    this.dispatch_intent(PresenterAction::SetPanelVisible(false), window, cx);
                                }),
                            ), false)),
                    ),
            )
            .child(
                h_flex().w_full().px(px(search_px)).pb(px(search_pb)).items_center().gap(px(search_gap))
                    .child({
                        let search_active = self.search.focused || !self.snapshot.active_filter.input_query.is_empty();
                        let search_empty = self.search.input.read(cx).value().is_empty()
                            && !self.search.input.read(cx).is_composing();
                        div().id("hud-search-scope").key_context(if search_empty { HUD_SEARCH_EMPTY_CONTEXT } else { HUD_SEARCH_SCOPE_CONTEXT })
                            .flex_1().min_w_0().h(px(ctrl_h)).pl(px(if is_mini { 7. } else { 8. })).pr(px(if is_mini { 4. } else { 6. })).gap(px(if is_mini { 3. } else { 4. })).flex().items_center()
                            .rounded(px(ctrl_r)).bg(palette.search_well_bg(search_active)).border_1().border_color(palette.search_well_border(search_active))
                            .on_mouse_down(MouseButton::Left, cx.listener(|t, _, _, cx| {
                                if t.search.input.read(cx).value().trim().is_empty() && !t.search.recent_revealed {
                                    t.search.recent_revealed = true;
                                    cx.notify();
                                }
                            }))
                            .child(lucide_icon("search", if is_mini { 11.5 } else { 12.5 }, if search_active { palette.accent } else { palette.icon_muted }))
                            .child(if is_mini {
                                Input::new(&self.search.input).id("hud-search-input").aria_label("Search clipboard history").appearance(false).bordered(false).cleanable(true).xsmall().w_full()
                            } else {
                                Input::new(&self.search.input).id("hud-search-input").aria_label("Search clipboard history").appearance(false).bordered(false).cleanable(true).small().w_full()
                            })
                    })
                    .child(self.render_search_bar_toggle(
                        "tab-collection", "star",
                        if is_collection { h.tip_back_history } else { h.tip_open_collection },
                        is_collection, palette.favorite_soft_bg, palette.favorite_active_border(),
                        if is_collection { palette.favorite_gold } else { palette.icon_muted },
                        ctrl_h, ctrl_r, ctrl_icon, palette,
                        cx.listener(|this, _, window, cx| this.dispatch_intent(PresenterAction::ToggleSurfaceMode, window, cx)),
                    ))
                    .when(has_manual_tags || !self.snapshot.active_filter.selected_tags.is_empty(), |row| {
                        let tag_on = self.overlays.tag_filter_open || !self.snapshot.active_filter.selected_tags.is_empty();
                        row.child(self.render_search_bar_toggle(
                            "btn-tag-filter-menu", "tag", h.tip_filter_tag,
                            tag_on, palette.accent_soft_bg, palette.accent_focus_border(),
                            if tag_on { palette.accent } else { palette.icon_muted },
                            ctrl_h, ctrl_r, ctrl_icon - 0.5, palette,
                            cx.listener(|this, _, _, cx| {
                                this.overlays.tag_filter_open = !this.overlays.tag_filter_open;
                                if this.overlays.tag_filter_open {
                                    this.overlays.type_filter_open = false;
                                } else {
                                    this.search.tag_filter_focused = false;
                                }
                                cx.notify();
                            }),
                        ))
                    })
                    .child({
                        let type_on = has_type_filter || self.overlays.type_filter_open;
                        self.render_search_bar_toggle(
                            "btn-type-filter-menu", "layers", h.tip_filter_type,
                            type_on, palette.accent_soft_bg, palette.accent_focus_border(),
                            if type_on { palette.accent } else { palette.icon_muted },
                            ctrl_h, ctrl_r, ctrl_icon, palette,
                            cx.listener(|this, _, _, cx| {
                                this.overlays.type_filter_open = !this.overlays.type_filter_open;
                                if this.overlays.type_filter_open {
                                    this.overlays.tag_filter_open = false;
                                    this.search.tag_filter_focused = false;
                                }
                                cx.notify();
                            }),
                        )
                    }),
            )
            .when_some(
                extract_trailing_tag_prefix_with_known_tags(
                    &self.snapshot.active_filter.input_query,
                    &self.snapshot.available_tags,
                )
                .map(str::to_lowercase),
                |col, prefix| {
                    let matches: Vec<_> = self.snapshot.tag_facets.iter()
                        .filter(|f| !f.is_ai_only && (prefix.is_empty() || f.tag.to_lowercase().contains(&prefix)))
                        .take(8)
                        .cloned()
                        .collect();
                    if matches.is_empty() { return col; }
                    col.child(
                        h_flex().id("hud-inline-tag-suggest").w_full().px(px(12.)).pb(px(6.)).items_center().gap(px(4.)).overflow_hidden()
                            .child(lucide_icon("tag", 10.5, palette.accent))
                            .children(matches.into_iter().enumerate().map(|(ix, f)| {
                                let tag = f.tag.clone();
                                h_flex().id(("inline-tag-sug", ix)).px(px(7.)).py(px(1.5)).gap(px(3.)).items_center().rounded(px(RADIUS_PILL))
                                    .bg(palette.accent_soft_bg).text_size(px(TEXT_MICRO)).text_color(palette.accent).cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                    .on_click(cx.listener(move |t, _, w, cx| {
                                        t.dispatch_intent(PresenterAction::ApplyInlineTagSuggestion { tag: tag.clone() }, w, cx);
                                    }))
                                    .when(f.is_ai_only, |r| r.child(lucide_icon("sparkles", 9.0, palette.accent)))
                                    .child(f.tag)
                                    .child(div().text_size(px(TEXT_MICRO)).text_color(palette.text_tertiary).child(f.count.to_string()))
                            })),
                    )
                },
            )
            .when(
                self.search.focused
                    && self.search.recent_revealed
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
                                        h_flex().id(("recent-search", ix)).px(px(6.)).py(px(1.5)).gap(px(3.)).items_center().rounded(px(RADIUS_PILL))
                                            .bg(palette.chip_bg).text_size(px(TEXT_MICRO)).text_color(palette.text_secondary)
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
                                div().id("btn-clear-recent-searches").flex_shrink_0().px(px(5.)).py(px(1.)).rounded(px(RADIUS_XS))
                                    .text_size(px(TEXT_MICRO)).text_color(palette.text_tertiary).cursor_pointer().hover(|s| s.bg(palette.hover_pill_bg))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                    .on_click(cx.listener(|t, _, w, cx| t.dispatch_intent(PresenterAction::ClearRecentSearches, w, cx)))
                                    .child(h.btn_clear),
                            ),
                    )
                },
            )
            .when(self.overlays.type_filter_open, |col| {
                col.child(
                    div().child(self.render_type_filter_strip(palette, cx))
                        .with_animation("hud-type-strip-anim", Animation::new(anim_duration(ANIM_FAST_MS)).with_easing(ease_out_quint()), |el, d| el.opacity(0.35 + 0.65 * d)),
                )
            })
            .when(
                has_type_filter
                    || has_source_filter
                    || ((!self.overlays.tag_filter_open || !has_manual_tags) && !self.snapshot.active_filter.selected_tags.is_empty())
                    || has_committed_filters,
                |col| {
                    let af = &self.snapshot.active_filter;
                    let match_all = af.tag_match_all;
                    let multi_tags = af.selected_tags.len() >= 2;
                    let show_tags = (!self.overlays.tag_filter_open || !has_manual_tags) && !af.selected_tags.is_empty();
                    let type_lbl = qollect_presenter::i18n::hud::content_type_label(loc, af.type_filter);
                    let count_lbl = qollect_presenter::i18n::hud::filter_results_badge(loc, self.snapshot.cards.len(), self.snapshot.has_more);
                    col.child(
                        h_flex().id("hud-active-filters-bar").test_support().w_full().px(px(if is_mini { 8. } else { 12. })).pb(px(5.)).items_center().justify_between().gap(px(4.))
                            .child(
                                h_flex().flex_1().min_w_0().flex_wrap().items_center().gap(px(4.))
                                    .when(has_type_filter, |r| {
                                        r.child(
                                            h_flex().id("active-type-chip").test_support().px(px(6.)).py(px(1.5)).gap(px(3.)).items_center().rounded(px(RADIUS_PILL))
                                                .bg(palette.accent_soft_bg).text_size(px(TEXT_MICRO)).text_color(palette.accent).cursor_pointer()
                                                .on_click(cx.listener(|t, _, w, cx| t.dispatch_intent(PresenterAction::SetTypeFilter(ContentTypeFilter::All), w, cx)))
                                                .child(lucide_icon("layers", 9.0, palette.accent))
                                                .child(type_lbl)
                                                .child(lucide_icon("x", 9.0, palette.accent)),
                                        )
                                    })
                                    .when_some(af.source_app.clone(), |r, src| {
                                        r.child(
                                            h_flex().id("active-source-chip").test_support().px(px(6.)).py(px(1.5)).gap(px(3.)).items_center().rounded(px(RADIUS_PILL))
                                                .bg(palette.accent_soft_bg).text_size(px(TEXT_MICRO)).text_color(palette.accent).cursor_pointer()
                                                .on_click(cx.listener(|t, _, w, cx| t.dispatch_intent(PresenterAction::SetSourceFilter(None), w, cx)))
                                                .child(lucide_icon("app-window", 9.0, palette.accent))
                                                .child(src)
                                                .child(lucide_icon("x", 9.0, palette.accent)),
                                        )
                                    })
                                    .when(show_tags && multi_tags, |r| r.child(
                                        div().id("btn-active-tag-mode").px(px(5.)).py(px(1.5)).rounded(px(RADIUS_XS)).bg(palette.chip_bg)
                                            .text_size(px(TEXT_MICRO)).font_medium().text_color(palette.accent).cursor_pointer()
                                            .on_click(cx.listener(|t, _, w, cx| t.dispatch_intent(PresenterAction::ToggleTagMatchMode, w, cx)))
                                            .child(if match_all { "AND" } else { "OR" }),
                                    ))
                                    .when(show_tags, |r| {
                                        r.children(af.selected_tags.iter().enumerate().map(|(ix, tag)| {
                                            let rem = tag.clone();
                                            h_flex().id(("active-tag-chip", ix)).px(px(6.)).py(px(1.5)).gap(px(3.)).items_center().rounded(px(RADIUS_PILL))
                                                .bg(palette.accent_soft_bg).text_size(px(TEXT_MICRO)).text_color(palette.accent).cursor_pointer()
                                                .on_click(cx.listener(move |t, _, w, cx| t.dispatch_intent(PresenterAction::ToggleTagFilter(rem.clone()), w, cx)))
                                                .child(tag.clone())
                                                .child(lucide_icon("x", 9.0, palette.accent))
                                        }))
                                    }),
                            )
                            .child(div().id("hud-filter-count").test_support().flex_shrink_0().text_size(px(TEXT_MICRO)).text_color(palette.text_tertiary).child(count_lbl)),
                    )
                },
            )
            .when(
                self.overlays.tag_filter_open && has_manual_tags,
                |col| {
                    col.child(
                        div().child(render_tag_filter_panel(
                            &self.snapshot.tag_facets,
                            &self.snapshot.active_filter.selected_tags,
                            self.snapshot.active_filter.tag_match_all,
                            (&self.search.tag_filter_input, self.search.tag_filter_focused),
                            self.locale(),
                            palette,
                            cx,
                            |view, ev, window, cx| view.handle_tag_filter_event(ev, window, cx),
                        ))
                        .with_animation("hud-tag-panel-anim", Animation::new(anim_duration(ANIM_FAST_MS)).with_easing(ease_out_quint()), |el, d| el.opacity(0.35 + 0.65 * d)),
                    )
                },
            )
            .when(self.tray_pin_hint_visible, |col| {
                col.child(
                    h_flex().id("hud-tray-pin-hint").test_support().w_full()
                        .px(px(if is_mini { 8. } else { 12. })).py(px(4.)).gap(px(6.))
                        .items_center().justify_between().bg(palette.accent_soft_bg)
                        .border_t_1().border_color(palette.hairline)
                        .child(div().flex_1().min_w_0().text_size(px(TEXT_MICRO)).text_color(palette.text_secondary).child(h.tray_pin_hint))
                        .child(div().id("btn-dismiss-tray-hint").test_support().flex_shrink_0().cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tray_pin_hint_visible = false;
                                this.presenter.update_ui_prefs_async(|prefs| { prefs.tray_pin_hint_dismissed = true; });
                                cx.notify();
                            }))
                            .child(lucide_icon("x", 11.0, palette.text_tertiary))),
                )
            })
            .child(div().w_full().h(px(1.)).bg(palette.hairline))
    }

    pub(super) fn render_type_filter_strip(&self, palette: &MacHudPalette, cx: &mut Context<Self>) -> impl IntoElement {
        let active_type = self.snapshot.active_filter.type_filter;
        let h = hud_text(self.locale());
        let specs = [
            ("filter-type-all", "layout-grid", h.filter_all, ContentTypeFilter::All),
            ("filter-type-text", "type", h.filter_text, ContentTypeFilter::Text),
            ("filter-type-image", "image", h.filter_image, ContentTypeFilter::Image),
            ("filter-type-link", "link", h.filter_link, ContentTypeFilter::Link),
            ("filter-type-file", "file", h.filter_file, ContentTypeFilter::File),
            ("filter-type-code", "code", h.filter_code, ContentTypeFilter::Code),
        ];
        h_flex().w_full().px(px(12.)).pb(px(6.)).items_center().gap(px(4.))
            .children(specs.into_iter().map(|(id, icon, tip, filter_val)| {
                let active = active_type == filter_val;
                div().id(id).test_support().w(px(26.)).h(px(24.)).rounded(px(RADIUS_SM))
                    .flex().items_center().justify_center().cursor_pointer().tooltip(text_tooltip(tip))
                    .bg(if active { palette.accent_soft_bg } else { palette.chip_bg })
                    .hover(|s| s.bg(palette.hover_pill_bg))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.overlays.type_filter_open = false;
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
    fn render_search_bar_toggle(
        &self, id: &'static str, icon: &'static str, tip: &'static str, active: bool,
        active_bg: Hsla, active_border: Hsla, icon_color: Hsla, ctrl_h: f32, ctrl_r: f32, icon_px: f32,
        palette: &MacHudPalette, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> gpui_kit::AnyElement {
        div().id(id).test_support().w(px(ctrl_h)).h(px(ctrl_h)).rounded(px(ctrl_r))
            .when(active, |d| d.border_1().border_color(active_border))
            .bg(if active { active_bg } else { palette.transparent_bg() })
            .flex().items_center().justify_center().cursor_pointer().tooltip(text_tooltip(tip))
            .hover(|s| s.bg(palette.hover_pill_bg)).on_click(on_click)
            .child(lucide_icon(icon, icon_px, icon_color)).into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_icon_btn_sized_bg(
        &self, id: impl Into<ElementId>, icon: &'static str, tip: impl Into<String>, active: bool,
        active_bg: Hsla, icon_color: Hsla, compact: bool, palette: &MacHudPalette,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> gpui_kit::AnyElement {
        let (box_px, r_px, icon_px) = if compact { (22.0, RADIUS_SM, 11.5) } else { (26.0, RADIUS_MD, 13.0) };
        div().id(id).test_support().w(px(box_px)).h(px(box_px)).rounded(px(r_px)).flex().items_center().justify_center().cursor_pointer()
            .tooltip(text_tooltip(tip)).when(active, |el| el.bg(active_bg)).hover(|s| s.bg(palette.hover_pill_bg))
            .on_click(on_click).child(lucide_icon(icon, icon_px, icon_color)).into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_icon_btn_sized(
        &self, id: impl Into<ElementId>, icon: &'static str, tip: impl Into<String>, active: bool,
        icon_color: Hsla, compact: bool, palette: &MacHudPalette,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> gpui_kit::AnyElement {
        self.render_icon_btn_sized_bg(id, icon, tip, active, palette.accent_soft_bg, icon_color, compact, palette, on_click)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_icon_btn_tip(
        &self, id: impl Into<ElementId>, icon: &'static str, tip: impl Into<String>, active: bool,
        icon_color: Hsla, palette: &MacHudPalette, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> gpui_kit::AnyElement {
        self.render_icon_btn_sized(id, icon, tip, active, icon_color, false, palette, on_click)
    }
}
