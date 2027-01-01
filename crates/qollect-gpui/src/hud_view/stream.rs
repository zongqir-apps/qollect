use super::*;

impl QollectHudView {
    fn render_quick_paste_badge(&self, id_prefix: &'static str, ix: usize, is_focused: bool, palette: &MacHudPalette) -> gpui_kit::AnyElement {
        div().id((id_prefix, ix)).test_support().flex_shrink_0().min_w(spx(12.)).pr(spx(2.))
            .flex().items_center().justify_end().opacity(if is_focused { 0.62 } else { 0.38 })
            .text_size(spx(10.5)).text_color(palette.text_tertiary).child((ix + 1).to_string()).into_any_element()
    }

    fn render_source_app_chip(&self, id: (&'static str, usize), source_app: &str, max_w_px: Option<f32>, palette: &MacHudPalette, cx: &mut Context<Self>) -> impl IntoElement {
        let src = source_app.to_string();
        div().id(id).test_support().min_w_0().truncate().when_some(max_w_px, |d, w| d.max_w(spx(w)))
            .text_size(spx(TEXT_MICRO)).text_color(palette.text_tertiary).cursor_pointer()
            .tooltip(text_tooltip(hud_text(self.locale()).tip_filter_source))
            .hover(|s| s.text_color(palette.accent))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |t, _, w, cx| {
                cx.stop_propagation();
                t.dispatch_intent(PresenterAction::SetSourceFilter(Some(src.clone())), w, cx);
            }))
            .child(format!("· {source_app}"))
    }

    pub(super) fn sync_item_sizes_cache(&mut self, is_compact: bool) {
        let is_collection = self.snapshot.surface_mode == SurfaceMode::Collection;
        let scale_pct = self.snapshot.ui_scale_pct;
        let picker_key = if is_collection { self.overlays.color_picker_item_id.clone() } else { None };
        let key = (self.snapshot.revision, picker_key, is_collection, is_compact, scale_pct);
        if self.stream.cached_sizes_key == key { return; }
        let picker_id = key.1.as_deref();
        let offsets = &self.snapshot.timeline_offsets;
        let scale = crate::theme::ui_scale_factor(scale_pct);
        let item_w = crate::theme::scale_px(if is_compact { 300. } else { 420. }, scale);
        self.stream.cached_item_sizes = Rc::new(
            self.snapshot.cards.iter().enumerate().map(|(ix, c)| {
                let hdr = if !is_collection && timeline_bucket_at(ix, offsets).is_some() { (DATE_GROUP_HEADER_PX * scale).ceil() } else { 0.0 };
                size(px(item_w), px(estimate_row_height_px_scaled(c, is_collection, is_collection && picker_id == Some(c.id.as_ref()), is_compact, scale) + hdr))
            }).collect(),
        );
        self.stream.cached_sizes_key = key;
    }

    pub(super) fn render_virtual_stream(
        &self,
        is_compact: bool,
        corner_r: f32,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let h = hud_text(self.locale());
        let card_count = self.snapshot.cards.len();
        if card_count == 0 {
            let has_filters = self.snapshot.active_filter.has_user_applied_filters();
            let err_opt = self.snapshot.last_error.clone();
            let (empty_msg, empty_hint) = if err_opt.is_some() {
                (h.empty_err_title, h.empty_err_hint)
            } else if has_filters {
                (h.empty_filter_title, h.empty_filter_hint)
            } else if self.snapshot.surface_mode == SurfaceMode::Collection {
                (h.empty_coll_title, h.empty_coll_hint)
            } else {
                (h.empty_hist_title, h.empty_hist_hint)
            };
            let badge_sz = if is_compact { 40.0 } else { 44.0 };
            return v_flex()
                .id("hud-empty-state")
                .role(Role::Status)
                .test_support()
                .aria_label(empty_msg)
                .size_full()
                .px(spx(20.))
                .rounded_b(px(corner_r))
                .items_center()
                .justify_center()
                .gap(spx(8.))
                .child(
                    div().w(spx(badge_sz)).h(spx(badge_sz)).rounded(spx(RADIUS_PILL))
                        .bg(if has_filters { palette.accent_soft_bg } else { palette.icon_circle_bg })
                        .flex().items_center().justify_center()
                        .child(lucide_icon(if has_filters { "search-x" } else if self.snapshot.surface_mode == SurfaceMode::Collection { "star" } else { "inbox" }, 20.0, if has_filters { palette.accent } else { palette.text_tertiary })),
                )
                .child(div().text_size(spx(TEXT_BODY)).font_medium().text_color(palette.text_primary).child(empty_msg))
                .child(div().text_size(spx(TEXT_META)).text_color(palette.text_tertiary).child(empty_hint))
                .when_some(err_opt, |col, err| col.child(div().text_size(spx(TEXT_META)).text_color(palette.danger_fg).child(err)))
                .when(has_filters, |col| {
                    col.child(
                        div().id("btn-empty-clear-filters").mt(spx(2.)).px(spx(12.)).py(spx(5.)).rounded(spx(RADIUS_MD))
                            .bg(palette.accent_soft_bg).text_size(spx(TEXT_CONTROL)).text_color(palette.accent).cursor_pointer()
                            .on_click(cx.listener(|t, _, w, cx| t.dispatch_intent(PresenterAction::ClearActiveFilters, w, cx)))
                            .child(h.btn_clear_filters),
                    )
                })
                .into_any_element();
        }

        let item_sizes = Rc::clone(&self.stream.cached_item_sizes);
        let entity = cx.entity();

        div()
            .relative()
            .size_full()
            .pb(spx(3.))
            .rounded_b(px(corner_r))
            .overflow_hidden()
            .on_scroll(cx.listener(|this, _, _, cx| {
                this.stream.middle_down = None;
                this.stream.left_drag_origin = None;
                if this.stream.hovered_card_id.take().is_some() {
                    cx.notify();
                }
            }))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                if ev.pressed_button != Some(MouseButton::Left) { this.stream.left_drag_origin = None; return; }
                let Some((id, origin, tone)) = this.stream.left_drag_origin.as_ref() else { return; };
                if !crate::host::exceeded_drag_threshold(f32::from(ev.position.x - origin.x), f32::from(ev.position.y - origin.y)) { return; }
                let (drag_id, drag_tone) = (id.clone(), *tone);
                this.stream.left_drag_origin = None;
                this.stream.suppress_next_card_click = true;
                this.start_card_native_drag(drag_id, drag_tone, window, cx);
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, _| { this.stream.left_drag_origin = None; }))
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
                        if past_top != view.stream.scrolled_past_top {
                            view.stream.scrolled_past_top = past_top;
                            cx.notify();
                        }
                        let snapshot = Arc::clone(&view.snapshot);
                        let pal = MacHudPalette::resolve(cx.theme().is_dark(), view.glass_opacity);
                        let is_coll = snapshot.surface_mode == SurfaceMode::Collection;
                        let mut rows = Vec::with_capacity(visible_range.len());
                        for ix in visible_range {
                            if let Some(card) = snapshot.cards.get(ix) {
                                if is_coll {
                                    rows.push(view.render_collection_card(ix, card, is_compact, &pal, cx));
                                } else {
                                    let row = view.render_history_row(ix, card, is_compact, &pal, cx);
                                    if let Some(b) = timeline_bucket_at(ix, &snapshot.timeline_offsets) {
                                        rows.push(v_flex().w_full().child(render_date_group_header(ix, b, view.locale(), &pal)).child(row).into_any_element());
                                    } else {
                                        rows.push(row);
                                    }
                                }
                            }
                        }
                        rows
                    },
                )
                .track_scroll(&self.stream.scroll_handle),
            )
            .when(self.stream.auto_load_pending_for_len.is_some(), |el| {
                el.child(
                    h_flex().id("hud-loading-more").absolute().bottom(spx(6.)).left_0().right_0().justify_center()
                        .child(div().px(spx(10.)).py(spx(2.)).rounded(spx(RADIUS_PILL)).bg(palette.drawer_bg).border_1().border_color(palette.hairline)
                            .text_size(spx(TEXT_MICRO)).text_color(palette.text_tertiary).child(h.loading_more)),
                )
            })
            .into_any_element()
    }

    /// 1:1 gapless history stream row matching screenshots #1, #3, #4, #5 (hover pill, full-width image banner, card tint).
    pub(super) fn render_history_row(
        &self, ix: usize, card: &CardViewModel, is_compact: bool, palette: &MacHudPalette, cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let card_id = &card.id;
        let (id_fav, id_note) = (Arc::clone(card_id), Arc::clone(card_id));
        let show_hover_pill = self.stream.hovered_card_id.as_deref() == Some(card.id.as_ref());
        let scale = crate::theme::ui_scale_factor(self.snapshot.ui_scale_pct);
        let row_height = estimate_row_height_px_scaled(card, false, false, is_compact, scale);
        let type_icon = MacHudPalette::card_type_icon_name(card);
        let is_image_row = card.item_type == "image" && card.thumbnail_path.is_some();
        let snippet_line = collapse_whitespace_plain(&card.snippet, 200);
        let tags = manual_tags(card);
        let has_extra = card.user_note.is_some() || !tags.is_empty() || (!is_image_row && !card.quick_entities.is_empty());
        let custom_tint = palette.card_bg_tint(card.card_background.as_deref());
        let bg = if card.is_selected { palette.row_selected_bg } else if let Some(t) = custom_tint { t } else if card.is_collection_favorite { palette.favorite_row_bg } else if card.is_focused { palette.row_focused_bg } else { palette.transparent_bg() };
        let row_border = if card.is_collection_favorite && custom_tint.is_none() { palette.favorite_row_border } else { palette.hairline };
        let h = hud_text(self.locale());
        let headline = card.ai_title.as_deref()
            .or_else(|| card.link_summary.as_ref().map(|l| l.domain.as_str()))
            .or_else(|| card.file_summary.as_ref().map(|f| f.primary_name.as_str()))
            .unwrap_or(if is_image_row { h.placeholder_image } else { card.snippet.as_str() });

        let pill = h_flex().flex_shrink_0().h(spx(22.)).px(spx(2.)).items_center().gap(spx(1.5)).rounded(spx(RADIUS_MD)).bg(palette.drawer_bg).border_1().border_color(palette.hairline).shadow(palette.collection_card_shadows())
            .children(self.render_card_hover_actions(false, ix, card, false, false, palette, cx))
            .child(self.render_hover_pill_btn(("btn-card-fav", ix), "star", if card.is_collection_favorite { h.tip_unfavorite } else { h.tip_add_favorite }, card.is_collection_favorite.then_some(palette.favorite_soft_bg), if card.is_collection_favorite { palette.favorite_gold } else { palette.icon_muted }, palette, cx.listener(move |t, _, w, cx| {
                cx.stop_propagation();
                t.dispatch_intent(PresenterAction::ToggleCollectionFavorite { item_id: Some(id_fav.to_string()) }, w, cx);
            })));

        let show_source = self.should_show_source_chip(card);
        let (badge_bg, badge_fg) = palette.type_badge_colors(&card.item_type, card.code_language.as_deref());
        let flash_seq = self.ephemeral.copy_flash.as_ref().filter(|(id, _)| id.as_str() == card.id.as_ref()).map(|(_, s)| *s);
        let new_flash_seq = self.ephemeral.new_card_flash.as_ref().filter(|(id, _)| id.as_str() == card.id.as_ref()).map(|(_, s)| *s);
        let row_el = self.attach_card_pointer_handlers(
            v_flex().id(("hud-card", ix)).test_support().aria_label(SharedString::from(headline.to_string()))
                .relative().w_full().h(px(row_height))
                .px(spx(if is_compact { 13. } else { 14. })).py(spx(if is_compact { 6.5 } else { 7. })).gap(spx(if is_compact { 4.5 } else { 5. }))
                .bg(bg).border_b_1().border_color(row_border).cursor_pointer().overflow_hidden()
                .when(card.is_focused && !card.is_selected, |el| {
                    el.child(div().absolute().left_0().top(spx(if is_compact { 5. } else { 6. })).bottom(spx(if is_compact { 5. } else { 6. })).w(px(2.5)).rounded_r(px(2.)).bg(palette.accent))
                })
                .hover(move |s| s.bg(custom_tint.unwrap_or(if card.is_collection_favorite { palette.favorite_row_bg } else { palette.row_hover_bg }))),
            ix, card_id, card_drag_badge_tone(card), cx,
        )
            .child(
                h_flex().w_full().min_w_0().h(spx(if is_compact { 19. } else { 22. })).items_center().justify_between().gap(spx(4.))
                    .child(
                        h_flex().flex_1().min_w_0().items_center().gap(spx(5.)).overflow_hidden()
                            .when(!self.snapshot.selected_ids.is_empty(), |row| row.child(self.render_select_checkbox("card-select-chk", ix, card, palette, cx)))
                            .child({
                                let is_plain_rich = card.has_rich_format && card.item_type == "text" && card.code_language.is_none();
                                let (pill_bg, icon_fg) = if is_plain_rich {
                                    palette.rich_text_badge_colors()
                                } else {
                                    (badge_bg, badge_fg)
                                };
                                div().id(("hud-card-type-icon", ix)).flex_shrink_0()
                                    .w(spx(17.)).h(spx(17.)).rounded(spx(RADIUS_PILL))
                                    .bg(pill_bg).flex().items_center().justify_center()
                                    .when(card.has_rich_format, |el| {
                                        el.tooltip(text_tooltip(h.tip_rich_format_badge))
                                    })
                                    .child(lucide_icon(type_icon, 10.0, icon_fg))
                            })
                            .child(div().flex_shrink_0().text_size(spx(TEXT_MICRO)).text_color(palette.text_tertiary).child(card.time_label.clone()))
                            .when(show_source, |row| {
                                row.child(self.render_source_app_chip(("hud-card-source-app", ix), &card.source_app, None, palette, cx))
                            })
                            .when(card.is_collection_favorite && !show_hover_pill, |row| {
                                row.child(div().flex_shrink_0().child(lucide_icon("star", 10.0, palette.favorite_gold)))
                            }),
                    )
                    .when(show_hover_pill, |hdr| hdr.child(h_flex().flex_shrink_0().items_center().gap(spx(5.)).child(pill)))
                    .when(!show_hover_pill && ix < 9, |hdr| hdr.child(self.render_quick_paste_badge("card-shortcut-badge", ix, card.is_focused, palette))),
            )
            .child(if let Some(thumb_path) = card.thumbnail_path.as_deref().filter(|_| is_image_row) {
                self.render_card_thumbnail(ix, thumb_path, card.image_ocr_preview.as_deref(), is_compact, palette)
            } else {
                render_rich_card_body(ix, card, &snippet_line, self.snapshot.active_filter.committed_query.as_str(), TEXT_BODY, self.locale(), palette, cx)
            })
            .when(has_extra, |col| {
                col.child(
                    h_flex().w_full().h(spx(19.)).items_center().gap(spx(4.)).overflow_hidden()
                        .when_some(card.user_note.clone(), |row, note| row.child(self.render_note_pill("card-note-pill", ix, id_note, note, None, palette, cx)))
                        .children(tags.iter().take(2).enumerate().map(|(t_ix, label)| self.render_tag_pill("card-tag-pill", ix * 10 + t_ix, label, None, true, palette, cx)))
                        .when(tags.len() > 2, |row| row.child(div().px(spx(4.)).py(spx(1.)).rounded(spx(RADIUS_PILL)).bg(palette.chip_bg).text_size(spx(TEXT_MICRO)).text_color(palette.text_tertiary).child(format!("+{}", tags.len() - 2))))
                        .children(card.quick_entities.iter().take(1).enumerate().map(|(e_ix, entity)| self.render_quick_entity_button(("card-entity", ix * 10 + e_ix), entity, true, palette, cx))),
                )
            });
        if let Some(seq) = flash_seq {
            let accent = palette.accent;
            row_el.with_animation(
                ("hud-card-flash", seq),
                Animation::new(anim_duration(ANIM_FLASH_MS)).with_easing(ease_out_quint()),
                move |el, d| {
                    let mut c = accent;
                    c.a = (1.0 - d) * 0.45;
                    el.shadow(vec![gpui_kit::BoxShadow::new(px(0.), px(0.), c).spread_radius(px(1.5)).inset()])
                },
            ).into_any_element()
        } else if let Some(seq) = new_flash_seq {
            let accent = palette.accent;
            row_el.with_animation(
                ("hud-new-card-flash", seq),
                Animation::new(anim_duration(ANIM_NEW_CARD_MS)).with_easing(ease_out_quint()),
                move |el, d| {
                    let mut c = accent;
                    c.a = (1.0 - d) * 0.14;
                    el.bg(c)
                },
            ).into_any_element()
        } else {
            row_el.into_any_element()
        }
    }

    fn attach_card_pointer_handlers<E: InteractiveElement + StatefulInteractiveElement>(
        &self, el: E, ix: usize, card_id: &Arc<str>, badge_tone: crate::host::NativeDragBadgeTone, cx: &mut Context<Self>,
    ) -> E {
        let (hover_id, mid_down, mid_up, click_id, drag_down_id) = (Arc::clone(card_id), Arc::clone(card_id), Arc::clone(card_id), Arc::clone(card_id), Arc::clone(card_id));
        el.on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
            let changed = if *hovered {
                if this.stream.hovered_card_id.as_deref() != Some(hover_id.as_ref()) {
                    this.stream.hovered_card_id = Some(Arc::clone(&hover_id));
                    true
                } else { false }
            } else if this.stream.hovered_card_id.as_deref() == Some(hover_id.as_ref()) {
                this.stream.hovered_card_id = None;
                true
            } else { false };
            if changed { cx.notify(); }
        }))
        .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, _, _| {
            let m = ev.modifiers;
            if ev.click_count == 1 && !m.shift && !m.control && !m.alt && this.snapshot.selected_ids.is_empty() {
                this.stream.left_drag_origin = Some((drag_down_id.to_string(), ev.position, badge_tone));
                this.stream.suppress_next_card_click = false;
            } else {
                this.stream.left_drag_origin = None;
            }
        }))
        .on_mouse_down(MouseButton::Middle, cx.listener(move |this, ev: &MouseDownEvent, _, _| {
            this.stream.middle_down = Some((mid_down.to_string(), ev.position));
        }))
        .on_mouse_up(MouseButton::Middle, cx.listener(move |this, ev: &MouseUpEvent, window, cx| {
            if let Some((down_id, pos)) = this.stream.middle_down.take() {
                let (dx, dy) = (f32::from(ev.position.x - pos.x), f32::from(ev.position.y - pos.y));
                if down_id == mid_up.as_ref() && dx * dx + dy * dy <= 36.0 {
                    cx.stop_propagation();
                    this.dispatch_intent(PresenterAction::QuickPasteById { item_id: mid_up.to_string(), plain_text_only: true }, window, cx);
                }
            }
        }))
        .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
            cx.stop_propagation();
            this.overlays.dismiss_card_chrome();
            this.focus_root(window, cx);
            if this.snapshot.focused_index != Some(ix) {
                this.dispatch_intent(PresenterAction::FocusIndex(ix), window, cx);
            }
            let Some(card) = this.snapshot.cards.get(ix) else { return; };
            let is_sel = this.snapshot.selected_ids.iter().any(|id| id.as_str() == card.id.as_ref());
            let is_coll = this.snapshot.surface_mode == SurfaceMode::Collection;
            let tfs = quick_transforms_for_card(card, &this.snapshot.language);
            this.overlays.context_menu = Some(CardContextMenuState::from_card(ix, card, is_sel, is_coll, tfs, ev.position));
            cx.notify();
        }))
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            this.stream.left_drag_origin = None;
            if std::mem::take(&mut this.stream.suppress_next_card_click) { return; }
            this.overlays.dismiss_card_chrome();
            this.search.tag_filter_focused = false;
            this.focus_root(window, cx);
            if event.modifiers().shift {
                this.dispatch_intent(PresenterAction::SelectRangeTo { item_id: click_id.to_string() }, window, cx);
            } else if event.modifiers().control || event.modifiers().alt {
                this.dispatch_intent(PresenterAction::ToggleSelectItem(click_id.to_string()), window, cx);
            } else if event.click_count() >= 2 {
                let act = if this.snapshot.queue_mode != PasteQueueMode::Off && !this.snapshot.selected_ids.is_empty() {
                    PresenterAction::ConfirmPaste { plain_text_only: false }
                } else {
                    PresenterAction::QuickPasteById { item_id: click_id.to_string(), plain_text_only: false }
                };
                this.dispatch_intent(act, window, cx);
            } else if !this.snapshot.selected_ids.is_empty() {
                this.dispatch_intent(PresenterAction::ToggleSelectItem(click_id.to_string()), window, cx);
            } else if this.snapshot.single_click_paste {
                this.dispatch_intent(PresenterAction::QuickPasteById { item_id: click_id.to_string(), plain_text_only: false }, window, cx);
            } else {
                this.dispatch_intent(PresenterAction::FocusIndex(ix), window, cx);
            }
        }))
    }

    fn render_select_checkbox(&self, id_prefix: &'static str, ix: usize, card: &CardViewModel, palette: &MacHudPalette, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let id_chk = Arc::clone(&card.id);
        div().id((id_prefix, ix)).flex_shrink_0().w(spx(16.)).h(spx(16.)).rounded(spx(RADIUS_XS))
            .when(!card.is_selected, |el| el.border_1().border_color(palette.input_border))
            .bg(if card.is_selected { palette.accent } else { palette.transparent_bg() })
            .flex().items_center().justify_center().cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |t, _, w, cx| {
                cx.stop_propagation();
                t.dispatch_intent(PresenterAction::ToggleSelectItem(id_chk.to_string()), w, cx);
            }))
            .child(if let Some(q) = card.queue_badge {
                div().text_size(spx(TEXT_MICRO)).font_medium().text_color(palette.text_on_accent).child(q.to_string()).into_any_element()
            } else if card.is_selected {
                lucide_icon("check", 10.0, palette.text_on_accent).into_any_element()
            } else {
                div().into_any_element()
            })
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_card_hover_actions(
        &self, is_collection: bool, ix: usize, card: &CardViewModel, color_picker_open: bool, color_active_bg: bool, palette: &MacHudPalette, cx: &mut Context<Self>,
    ) -> Vec<gpui_kit::AnyElement> {
        let h = hud_text(self.locale());
        let (id_paste, id_open, id_rev, id_col, id_pin) = (Arc::clone(&card.id), Arc::clone(&card.id), Arc::clone(&card.id), Arc::clone(&card.id), Arc::clone(&card.id));
        let (p_id, v_id, o_id, r_id) = if is_collection {
            ("btn-coll-paste", "btn-coll-preview", "btn-coll-open", "btn-coll-rev")
        } else {
            ("btn-card-paste", "btn-card-preview", "btn-card-open", "btn-card-reveal")
        };
        let mut btns = vec![
            self.render_hover_pill_btn((p_id, ix), "clipboard-paste", h.tip_quick_paste, None, palette.icon_muted, palette, cx.listener(move |t, _, w, cx| {
                cx.stop_propagation();
                t.dispatch_intent(PresenterAction::QuickPasteById { item_id: id_paste.to_string(), plain_text_only: false }, w, cx);
            })),
            self.render_hover_pill_btn((v_id, ix), "eye", h.tip_open_preview, None, palette.icon_muted, palette, cx.listener(move |t, _, w, cx| {
                cx.stop_propagation();
                t.dispatch_intent(PresenterAction::FocusIndex(ix), w, cx);
                t.open_preview_drawer(w, cx);
                t.focus_root(w, cx);
                cx.notify();
            })),
        ];
        if is_collection && ix > 0 {
            btns.push(self.render_hover_pill_btn(("btn-coll-pin-top", ix), "arrow-up-to-line", h.tip_pin_fav_top, None, palette.icon_muted, palette, cx.listener(move |t, _, w, cx| {
                cx.stop_propagation();
                t.dispatch_intent(PresenterAction::PinFavoriteToTop { item_id: id_pin.to_string() }, w, cx);
            })));
        }
        if card.item_type == "link" || card.item_type == "file" {
            let tip = if card.item_type == "link" { h.tip_open_link } else { h.tip_open_file };
            btns.push(self.render_hover_pill_btn((o_id, ix), "external-link", tip, None, palette.icon_muted, palette, cx.listener(move |t, _, w, cx| {
                cx.stop_propagation();
                t.dispatch_intent(PresenterAction::OpenItemTarget { item_id: id_open.to_string() }, w, cx);
            })));
        }
        if card.item_type == "image" || card.item_type == "file" {
            btns.push(self.render_hover_pill_btn((r_id, ix), "folder-open", h.tip_reveal_folder, None, palette.icon_muted, palette, cx.listener(move |t, _, w, cx| {
                cx.stop_propagation();
                t.dispatch_intent(PresenterAction::RevealItemInFolder { item_id: id_rev.to_string() }, w, cx);
            })));
        }
        if is_collection {
            btns.push(self.render_hover_pill_btn(("btn-coll-color", ix), "palette", h.tip_card_color, color_active_bg.then_some(palette.accent_soft_bg), if color_picker_open || color_active_bg { palette.accent } else { palette.icon_muted }, palette, cx.listener(move |t, _, _, cx| {
                cx.stop_propagation();
                t.overlays.color_picker_item_id = if t.overlays.color_picker_item_id.as_deref() == Some(id_col.as_ref()) { None } else { Some(id_col.to_string()) };
                cx.notify();
            })));
        }
        btns
    }

    #[allow(clippy::too_many_arguments)]
    fn render_note_pill(&self, id_prefix: &'static str, ix: usize, item_id: Arc<str>, note: String, max_w: Option<f32>, palette: &MacHudPalette, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        div().id((id_prefix, ix)).when_some(max_w, |el, w| el.max_w(spx(w)).truncate())
            .px(spx(if max_w.is_some() { 5. } else { 6. })).py(spx(1.)).rounded(spx(RADIUS_PILL))
            .bg(palette.accent_soft_bg).text_size(spx(TEXT_MICRO)).text_color(palette.accent)
            .cursor_pointer().flex_shrink_0()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |t, _, w, cx| {
                cx.stop_propagation();
                t.dispatch_intent(PresenterAction::OpenQuickNoteById { item_id: item_id.to_string() }, w, cx);
            }))
            .child(note).into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_tag_pill(&self, id_prefix: &'static str, id_ix: usize, label: &str, max_w: Option<f32>, test_hook: bool, palette: &MacHudPalette, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let tag_val = label.to_string();
        let pill = h_flex().id((id_prefix, id_ix))
            .when_some(max_w, |el, w| el.max_w(spx(w)).overflow_hidden())
            .px(spx(5.)).py(spx(1.)).items_center().rounded(spx(RADIUS_PILL))
            .bg(palette.chip_bg).text_size(spx(TEXT_MICRO)).text_color(palette.text_secondary)
            .cursor_pointer().flex_shrink_0()
            .when(max_w.is_none(), |el| el.hover(|s| s.bg(palette.accent_soft_bg)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |t, _, w, cx| {
                cx.stop_propagation();
                t.dispatch_intent(PresenterAction::ToggleTagFilter(tag_val.clone()), w, cx);
            }))
            .child(if max_w.is_some() { div().min_w_0().truncate().child(label.to_string()).into_any_element() } else { label.to_string().into_any_element() });
        if test_hook { pill.test_support().into_any_element() } else { pill.into_any_element() }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_hover_pill_btn(
        &self, id: impl Into<ElementId>, icon: &'static str, tip: &'static str, active_bg: Option<Hsla>, color: Hsla, palette: &MacHudPalette,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> gpui_kit::AnyElement {
        div().id(id).test_support().w(spx(19.)).h(spx(19.)).rounded(spx(RADIUS_SM))
            .bg(active_bg.unwrap_or_else(|| palette.transparent_bg()))
            .flex().items_center().justify_center().cursor_pointer().tooltip(text_tooltip(tip)).hover(|s| s.bg(palette.hover_pill_bg))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(on_click).child(lucide_icon(icon, 10.5, color)).into_any_element()
    }

    /// Distinct Collection card layout (soft bordered rounded cards with tags, tint & true 2-line preview).
    pub(super) fn render_collection_card(
        &self,
        ix: usize,
        card: &CardViewModel,
        is_compact: bool,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let card_id = &card.id;
        let (id_fav, id_note) = (Arc::clone(card_id), Arc::clone(card_id));
        let type_icon = MacHudPalette::card_type_icon_name(card);
        let is_image = card.item_type == "image" && card.thumbnail_path.is_some();
        let text_body = if is_image {
            card.image_ocr_preview.as_deref().unwrap_or("")
        } else {
            card.snippet.as_str()
        };
        let two_line = collapse_whitespace_plain(text_body, 160);
        let tags = manual_tags(card);
        let custom_tint = palette.card_bg_tint(card.card_background.as_deref());
        let card_bg = custom_tint
            .unwrap_or(if card.is_focused { palette.row_focused_bg } else { palette.collection_card_bg });
        let color_picker_open = self.overlays.color_picker_item_id.as_deref() == Some(card.id.as_ref());
        let show_hover_pill = color_picker_open || self.stream.hovered_card_id.as_deref() == Some(card.id.as_ref());
        let fav_color = if card.is_collection_favorite { palette.favorite_gold } else { palette.icon_muted };
        let h = hud_text(self.locale());
        let show_source = self.should_show_source_chip(card);
        let scale = crate::theme::ui_scale_factor(self.snapshot.ui_scale_pct);
        let card_height = estimate_row_height_px_scaled(card, true, color_picker_open, is_compact, scale);
        self.attach_card_pointer_handlers(
            div()
                .id(("hud-card", ix)).test_support()
                .aria_label(SharedString::from(if two_line.is_empty() { h.placeholder_image.to_string() } else { two_line.clone() }))
                .w_full().h(px(card_height)).px(spx(if is_compact { 8. } else { 10. })).py(spx(if is_compact { 3. } else { 4. })),
            ix, card_id, card_drag_badge_tone(card), cx,
        )
            .child(
                v_flex().size_full().px(spx(if is_compact { 8. } else { 10. })).py(spx(if is_compact { 5. } else { 8. })).gap(spx(if is_compact { 3. } else { 5. })).rounded(spx(RADIUS_LG))
                    .bg(if card.is_selected { palette.row_selected_bg } else { card_bg }).border_1()
                    .border_color(if card.is_selected || card.is_focused { palette.accent_focus_border() } else { palette.collection_card_border })
                    .shadow(palette.collection_card_shadows()).cursor_pointer().overflow_hidden()
                    .child(
                        h_flex().w_full().items_center().justify_between().gap(spx(4.))
                            .child(
                                h_flex().flex_1().min_w_0().items_center().gap(spx(5.)).overflow_hidden()
                                    .when(!self.snapshot.selected_ids.is_empty(), |row| {
                                        row.child(self.render_select_checkbox("coll-select-chk", ix, card, palette, cx))
                                    })
                                    .child({
                                        let icon_fg = if card.has_rich_format {
                                            palette.rich_text_badge_colors().1
                                        } else {
                                            palette.text_tertiary
                                        };
                                        div().id(("coll-card-type-icon", ix)).flex_shrink_0()
                                            .flex().items_center().justify_center()
                                            .when(card.has_rich_format, |el| {
                                                el.tooltip(text_tooltip(h.tip_rich_format_badge))
                                            })
                                            .child(lucide_icon(type_icon, 11.0, icon_fg))
                                    })
                                    .child(div().flex_shrink_0().text_size(spx(TEXT_MICRO)).text_color(palette.text_tertiary).child(card.time_label.clone()))
                                    .when(show_source, |r| {
                                        r.child(self.render_source_app_chip(("coll-card-source-app", ix), &card.source_app, Some(96.0), palette, cx))
                                    })
                                    .when_some(card.user_note.clone(), |r, note| {
                                        r.child(self.render_note_pill("coll-note-pill", ix, id_note, note, Some(72.0), palette, cx))
                                    })
                                    .children(tags.iter().take(1).enumerate().map(|(t_ix, lbl)| {
                                        self.render_tag_pill("coll-tag", ix * 10 + t_ix, lbl, Some(76.0), false, palette, cx)
                                    }))
                                    .when(tags.len() > 1, |r| {
                                        r.child(div().flex_shrink_0().px(spx(4.)).py(spx(1.)).rounded(spx(RADIUS_PILL)).bg(palette.chip_bg).text_size(spx(TEXT_MICRO)).text_color(palette.text_tertiary).child(format!("+{}", tags.len() - 1)))
                                    }),
                            )
                            .child(
                                h_flex().flex_shrink_0().items_center().gap(spx(3.))
                                    .when(show_hover_pill, |hdr| {
                                        hdr.child(
                                            h_flex().items_center().gap(spx(2.))
                                                .children(self.render_card_hover_actions(true, ix, card, color_picker_open, color_picker_open || custom_tint.is_some(), palette, cx)),
                                        )
                                    })
                                    .when(!show_hover_pill && ix < 9, |hdr| {
                                        hdr.child(self.render_quick_paste_badge("coll-shortcut-badge", ix, card.is_focused, palette))
                                    })
                                    .child(
                                        div().id(("btn-card-fav", ix)).test_support().cursor_pointer().tooltip(text_tooltip(if card.is_collection_favorite { h.tip_unfavorite } else { h.tip_restore_favorite }))
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                cx.stop_propagation();
                                                this.dispatch_intent(PresenterAction::ToggleCollectionFavorite { item_id: Some(id_fav.to_string()) }, window, cx);
                                            }))
                                            .child(lucide_icon("star", 11.5, fav_color)),
                                    ),
                            ),
                    )
                    .when(color_picker_open, |col| col.child(self.render_card_color_strip(ix, card.id.as_ref(), card.card_background.as_deref(), palette, cx)))
                    .child(if let Some(thumb) = card.thumbnail_path.as_deref().filter(|_| card.item_type == "image") {
                        h_flex().flex_1().w_full().min_w_0().gap(spx(8.)).items_center().overflow_hidden()
                            .child(
                                div().w(spx(if is_compact { 48. } else { 56. })).h(spx(if is_compact { 38. } else { 46. })).rounded(spx(RADIUS_SM)).bg(palette.input_bg).border_1().border_color(palette.thumb_inner_border()).overflow_hidden().flex_shrink_0()
                                    .when(self.should_render_thumbnails(), |el| {
                                        el.child(img(PathBuf::from(thumb)).image_cache(&self.image_cache).id(("coll-thumb", ix)).size_full().object_fit(ObjectFit::Cover))
                                    }),
                            )
                            .when(!two_line.is_empty(), |r| r.child(div().flex_1().min_w_0().max_h(spx(36.)).overflow_hidden().text_size(spx(TEXT_CONTROL)).line_height(spx(18.)).text_color(palette.text_secondary).child(two_line)))
                            .into_any_element()
                    } else if card.link_summary.is_some() || card.file_summary.is_some() {
                        render_rich_card_body(ix, card, &two_line, self.snapshot.active_filter.committed_query.as_str(), TEXT_SUBTITLE, self.locale(), palette, cx)
                    } else {
                        let is_code = card.code_language.is_some() || card.color_swatch.is_some();
                        let query = self.snapshot.active_filter.committed_query.as_str();
                        h_flex().flex_1().w_full().min_w_0().items_start().gap(spx(6.)).overflow_hidden()
                            .when_some(card.color_swatch.as_ref(), |row, swatch| row.child(render_swatch_chip(swatch, cx)))
                            .child(if two_line.is_empty() {
                                div().flex_1().min_w_0().max_h(spx(36.)).overflow_hidden().text_size(spx(TEXT_SUBTITLE)).line_height(spx(18.)).text_color(palette.text_tertiary).child(h.placeholder_blank_record.to_string()).into_any_element()
                            } else {
                                render_highlighted_text(ix, &two_line, query, TEXT_SUBTITLE, is_code, true, palette, cx)
                            })
                            .when_some(card.code_language.clone(), |r, lang| {
                                r.child(div().flex_shrink_0().px(spx(4.5)).py(spx(0.5)).rounded(spx(RADIUS_PILL)).bg(palette.chip_bg).text_size(spx(TEXT_MICRO)).text_color(palette.text_tertiary).child(lang.to_uppercase()))
                            })
                            .into_any_element()
                    }),
            )
            .into_any_element()
    }

    fn should_show_source_chip(&self, card: &CardViewModel) -> bool {
        !card.source_app.is_empty()
            && !card.source_app.eq_ignore_ascii_case("unknown")
            && !self.snapshot.active_filter.source_app.as_deref().is_some_and(|f| f.eq_ignore_ascii_case(&card.source_app))
    }

    pub(crate) fn render_quick_entity_button(
        &self, id: (&'static str, usize), entity: &QuickEntity, compact: bool, palette: &MacHudPalette, cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let icon = match entity.kind {
            QuickEntityKind::VerificationCode => "key-round", QuickEntityKind::MeetingId => "video",
            QuickEntityKind::Url => "link", QuickEntityKind::Email => "mail",
        };
        let is_otp = entity.kind == QuickEntityKind::VerificationCode;
        let display_text = if !compact && entity.kind == QuickEntityKind::Url {
            entity.value.strip_prefix("https://").or_else(|| entity.value.strip_prefix("http://")).unwrap_or(&entity.label).to_string()
        } else { entity.label.clone() };
        let value_to_paste = entity.value.clone();
        let (pill_bg, pill_fg, icon_fg, hover_bg) = if is_otp {
            (palette.accent_soft_bg, palette.accent, palette.accent, palette.hover_pill_bg)
        } else {
            (palette.chip_bg, palette.text_secondary, palette.icon_muted, palette.accent_soft_bg)
        };
        h_flex().id(id).test_support().max_w(spx(if compact { 184. } else { 280. }))
            .px(spx(7.)).py(spx(1.)).gap(spx(3.5)).items_center().rounded(spx(RADIUS_PILL))
            .bg(pill_bg).border_1().border_color(if is_otp { palette.accent_soft_bg } else { palette.hairline })
            .text_size(spx(TEXT_MICRO)).text_color(pill_fg).overflow_hidden().cursor_pointer().hover(move |s| s.bg(hover_bg))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                cx.stop_propagation();
                let copy_only = ev.modifiers().shift || ev.modifiers().control || ev.modifiers().alt;
                this.dispatch_intent(PresenterAction::PasteQuickEntity { value: value_to_paste.clone(), auto_paste: !copy_only }, window, cx);
            }))
            .child(lucide_icon(icon, 9.5, icon_fg)).child(div().min_w_0().truncate().child(display_text)).into_any_element()
    }

    // 3. Indented Preview Drawer lives in `crate::preview` (`src/preview/mod.rs`).

}


fn timeline_bucket_at(ix: usize, o: &qollect_presenter::TimelineGroupOffsets) -> Option<TimelineBucket> {
    if o.today == Some(ix) { (ix > 0).then_some(TimelineBucket::Today) } else if o.yesterday == Some(ix) { Some(TimelineBucket::Yesterday) } else if o.last_7_days == Some(ix) { Some(TimelineBucket::Last7Days) } else if o.older == Some(ix) { Some(TimelineBucket::Older) } else { None }
}

fn manual_tags(card: &CardViewModel) -> Vec<&str> {
    card.tags.iter().filter_map(|t| { let (lbl, is_ai) = parse_display_tag(t); (!is_ai && !lbl.is_empty()).then_some(lbl) }).collect()
}

pub(crate) fn estimate_row_height_px_scaled(card: &CardViewModel, is_collection: bool, color_picker_open: bool, is_compact: bool, ui_scale: f32) -> f32 {
    (estimate_row_height_px(card, is_collection, color_picker_open, is_compact) * ui_scale).ceil()
}

pub(crate) fn estimate_row_height_px(card: &CardViewModel, is_collection: bool, color_picker_open: bool, is_compact: bool) -> f32 {
    if is_collection {
        let extra = if color_picker_open { COLOR_PICKER_STRIP_PX } else { 0.0 };
        let is_image = card.item_type == "image" && card.thumbnail_path.is_some();
        let is_short_text = !is_image
            && card.snippet.chars().count() <= 26
            && !card.snippet.contains('\n');
        let base = match (is_short_text, is_compact) {
            (true, true) => COLLECTION_CARD_COMPACT_MINI_PX,
            (true, false) => COLLECTION_CARD_COMPACT_PX,
            (false, true) => COLLECTION_CARD_HEIGHT_MINI_PX,
            (false, false) => COLLECTION_CARD_HEIGHT_PX,
        };
        return base + extra;
    }
    let has_manual_tags = !manual_tags(card).is_empty();
    let img_extra = if card.user_note.is_some() || has_manual_tags { 24.0 } else { 0.0 };
    if card.item_type == "image" && card.thumbnail_path.is_some() {
        let base = if is_compact { HISTORY_ROW_IMAGE_MINI_PX } else { HISTORY_ROW_IMAGE_PX };
        return base + img_extra;
    }
    if card.user_note.is_some() || has_manual_tags || !card.quick_entities.is_empty() {
        let base = if is_compact { HISTORY_ROW_EXTRA_MINI_PX } else { HISTORY_ROW_EXTRA_PX };
        return base;
    }
    if is_compact { HISTORY_ROW_MINI_PX } else { HISTORY_ROW_COMPACT_PX }
}

fn card_drag_badge_tone(card: &CardViewModel) -> crate::host::NativeDragBadgeTone {
    use crate::host::NativeDragBadgeTone as T;
    if card.code_language.is_some() { return T::Code; }
    match card.item_type.as_str() {
        "link" => T::Link, "image" => T::Image, "file" => T::File,
        _ if card.has_rich_format => T::RichText, _ => T::PlainText,
    }
}

impl QollectHudView {
    pub(super) fn start_card_native_drag(&mut self, item_id: String, badge_tone: crate::host::NativeDragBadgeTone, window: &mut Window, cx: &mut Context<Self>) {
        let (presenter, shell_host) = (Arc::clone(&self.presenter), Arc::clone(&self.shell_host));
        cx.spawn_in(window, async move |_, cx| {
            let Ok(Some(data)) = cx.background_executor().spawn(async move { presenter.load_drag_data_async(item_id).await }).await else { return; };
            let _ = shell_host.request_native_drag(data, badge_tone);
        }).detach();
    }
}
