use super::*;

impl QollectHudView {
    pub(super) fn sync_item_sizes_cache(&mut self) {
        let is_collection = self.snapshot.surface_mode == SurfaceMode::Collection;
        let key = (self.snapshot.revision, self.color_picker_item_id.clone(), is_collection);
        if self.cached_sizes_key == key { return; }
        let picker_id = key.1.as_deref();
        let offsets = &self.snapshot.timeline_offsets;
        self.cached_item_sizes = Rc::new(
            self.snapshot.cards.iter().enumerate().map(|(ix, c)| {
                let hdr = if !is_collection && timeline_bucket_at(ix, offsets).is_some() { DATE_GROUP_HEADER_PX } else { 0.0 };
                size(px(340.), px(estimate_row_height_px(c, is_collection, picker_id == Some(c.id.as_ref())) + hdr))
            }).collect(),
        );
        self.cached_sizes_key = key;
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
                .px(px(20.))
                .rounded_b(px(corner_r))
                .items_center()
                .justify_center()
                .gap(px(8.))
                .child(
                    div().w(px(badge_sz)).h(px(badge_sz)).rounded(px(RADIUS_PILL))
                        .bg(if has_filters { palette.accent_soft_bg } else { palette.icon_circle_bg })
                        .flex().items_center().justify_center()
                        .child(lucide_icon(if has_filters { "search-x" } else if self.snapshot.surface_mode == SurfaceMode::Collection { "star" } else { "inbox" }, 20.0, if has_filters { palette.accent } else { palette.text_tertiary })),
                )
                .child(div().text_size(px(13.)).font_medium().text_color(palette.text_primary).child(empty_msg))
                .child(div().text_size(px(11.5)).text_color(palette.text_tertiary).child(empty_hint))
                .when_some(err_opt, |col, err| col.child(div().text_size(px(11.5)).text_color(palette.danger_fg).child(err)))
                .when(has_filters, |col| {
                    col.child(
                        div().id("btn-empty-clear-filters").mt(px(2.)).px(px(12.)).py(px(5.)).rounded(px(RADIUS_MD))
                            .bg(palette.accent_soft_bg).text_size(px(12.)).text_color(palette.accent).cursor_pointer()
                            .on_click(cx.listener(|t, _, w, cx| t.dispatch_intent(PresenterAction::ClearActiveFilters, w, cx)))
                            .child(h.btn_clear_filters),
                    )
                })
                .into_any_element();
        }

        let item_sizes = Rc::clone(&self.cached_item_sizes);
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
                        let snapshot = Arc::clone(&view.snapshot);
                        let pal = MacHudPalette::resolve(cx.theme().is_dark(), view.glass_opacity);
                        let is_coll = snapshot.surface_mode == SurfaceMode::Collection;
                        let mut rows = Vec::with_capacity(visible_range.len());
                        for ix in visible_range {
                            if let Some(card) = snapshot.cards.get(ix) {
                                if is_coll {
                                    rows.push(view.render_collection_card(ix, card, &pal, cx));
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
                .track_scroll(&self.scroll_handle),
            )
            .into_any_element()
    }

    /// 1:1 gapless history stream row matching screenshots #1, #3, #4, #5 (hover pill, full-width image banner, card tint).
    pub(super) fn render_history_row(
        &self, ix: usize, card: &CardViewModel, is_compact: bool, palette: &MacHudPalette, cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let card_id = &card.id;
        let (id_fav, id_sel, id_chk, id_paste, id_col, id_rev, id_open) = (Arc::clone(card_id), Arc::clone(card_id), Arc::clone(card_id), Arc::clone(card_id), Arc::clone(card_id), Arc::clone(card_id), Arc::clone(card_id));
        let color_picker_open = self.color_picker_item_id.as_deref() == Some(card.id.as_ref());
        let row_height = estimate_row_height_px(card, false, color_picker_open);
        let type_icon = MacHudPalette::type_icon_name(&card.item_type, card.code_language.as_deref());
        let group_name = SharedString::from(format!("hud-row-group-{ix}"));
        let is_image_row = card.item_type == "image" && card.thumbnail_path.is_some();
        let can_reveal = card.item_type == "image" || card.item_type == "file";
        let can_open = card.item_type == "link" || card.item_type == "file";
        let snippet_line = collapse_whitespace_snippet(&card.snippet, 76);
        let has_extra = card.user_note.is_some() || !card.tags.is_empty() || (!is_image_row && !card.quick_entities.is_empty());
        let custom_tint = palette.card_bg_tint(card.card_background.as_deref());
        let bg = if card.is_selected { palette.row_selected_bg } else if let Some(t) = custom_tint { t } else if card.is_collection_favorite { palette.favorite_row_bg } else if card.is_focused { palette.row_focused_bg } else { palette.transparent_bg() };
        let row_border = if card.is_collection_favorite && custom_tint.is_none() { palette.favorite_row_border } else { palette.hairline };
        let h = hud_text(self.locale());
        let headline = card.ai_title.as_deref()
            .or_else(|| card.link_summary.as_ref().map(|l| l.domain.as_str()))
            .or_else(|| card.file_summary.as_ref().map(|f| f.primary_name.as_str()))
            .unwrap_or(if is_image_row { h.placeholder_image } else { card.snippet.as_str() });

        let mut pill = h_flex().flex_shrink_0().h(px(23.)).px(px(2.5)).items_center().gap(px(1.5)).rounded(px(RADIUS_MD)).bg(palette.drawer_bg).border_1().border_color(palette.input_border);
        pill = pill.child(self.render_hover_pill_btn(("btn-card-paste", ix), "clipboard-paste", h.tip_quick_paste, false, palette.icon_muted, palette, cx.listener(move |t, _, w, cx| {
            cx.stop_propagation();
            t.dispatch_intent(PresenterAction::QuickPasteById { item_id: id_paste.to_string(), plain_text_only: false }, w, cx);
        })));
        if can_open {
            pill = pill.child(self.render_hover_pill_btn(("btn-card-open", ix), "external-link", if card.item_type == "link" { h.tip_open_link } else { h.tip_open_file }, false, palette.icon_muted, palette, cx.listener(move |t, _, w, cx| {
                cx.stop_propagation();
                t.dispatch_intent(PresenterAction::OpenItemTarget { item_id: id_open.to_string() }, w, cx);
            })));
        }
        if can_reveal {
            pill = pill.child(self.render_hover_pill_btn(("btn-card-reveal", ix), "folder-open", h.tip_reveal_folder, false, palette.icon_muted, palette, cx.listener(move |t, _, w, cx| {
                cx.stop_propagation();
                t.dispatch_intent(PresenterAction::RevealItemInFolder { item_id: id_rev.to_string() }, w, cx);
            })));
        }
        pill = pill
            .child(self.render_hover_pill_btn(("btn-card-color", ix), "palette", h.tip_card_color, color_picker_open || custom_tint.is_some(), if color_picker_open { palette.accent } else { palette.icon_muted }, palette, cx.listener(move |t, _, _, cx| {
                cx.stop_propagation();
                t.color_picker_item_id = if t.color_picker_item_id.as_deref() == Some(id_col.as_ref()) { None } else { Some(id_col.to_string()) };
                cx.notify();
            })))
            .child(self.render_hover_pill_btn(("btn-card-fav", ix), "star", if card.is_collection_favorite { h.tip_unfavorite } else { h.tip_add_favorite }, card.is_collection_favorite, if card.is_collection_favorite { palette.favorite_gold } else { palette.icon_muted }, palette, cx.listener(move |t, _, w, cx| {
                cx.stop_propagation();
                t.dispatch_intent(PresenterAction::ToggleCollectionFavorite { item_id: Some(id_fav.to_string()) }, w, cx);
            })));

        let card_id_for_select = id_sel;
        let (mid_id_down, mid_id_up) = (Arc::clone(card_id), Arc::clone(card_id));
        let (badge_bg, badge_fg) = palette.type_badge_colors(&card.item_type, card.code_language.as_deref());
        let flash_seq = self.copy_flash.as_ref().filter(|(id, _)| id.as_str() == card.id.as_ref()).map(|(_, s)| *s);
        let new_flash_seq = self.new_card_flash.as_ref().filter(|(id, _)| id.as_str() == card.id.as_ref()).map(|(_, s)| *s);
        let row_el = v_flex()
            .id(("hud-card", ix))
            .group(group_name.clone())
            .test_support()
            .aria_label(SharedString::from(headline.to_string()))
            .relative()
            .w_full()
            .h(px(row_height))
            .px(px(14.))
            .py(px(7.))
            .gap(px(5.))
            .bg(bg)
            .border_b_1()
            .border_color(row_border)
            .when(card.is_focused && !card.is_selected, |el| {
                el.child(div().absolute().left_0().top(px(6.)).bottom(px(6.)).w(px(2.5)).rounded_r(px(2.)).bg(palette.accent))
            })
            .cursor_pointer()
            .hover(move |s| s.bg(custom_tint.unwrap_or(if card.is_collection_favorite { palette.favorite_row_bg } else { palette.row_hover_bg })))
            .overflow_hidden()
            .on_mouse_down(MouseButton::Middle, cx.listener(move |this, ev: &MouseDownEvent, _, _| {
                this.middle_down = Some((mid_id_down.to_string(), ev.position));
            }))
            .on_mouse_up(MouseButton::Middle, cx.listener(move |this, ev: &MouseUpEvent, window, cx| {
                if let Some((down_id, pos)) = this.middle_down.take() {
                    let dx = f32::from(ev.position.x - pos.x);
                    let dy = f32::from(ev.position.y - pos.y);
                    if down_id == mid_id_up.as_ref() && dx * dx + dy * dy <= 36.0 {
                        cx.stop_propagation();
                        this.dispatch_intent(PresenterAction::QuickPasteById { item_id: mid_id_up.to_string(), plain_text_only: true }, window, cx);
                    }
                }
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                this.color_picker_item_id = None;
                this.type_filter_open = false;
                this.tag_filter_open = false;
                this.focus_root(window, cx);
                if this.snapshot.focused_index != Some(ix) {
                    this.dispatch_intent(PresenterAction::FocusIndex(ix), window, cx);
                }
                let Some(card) = this.snapshot.cards.get(ix) else { return; };
                let is_sel = this.snapshot.selected_ids.iter().any(|id| id.as_str() == card.id.as_ref());
                let tfs = quick_transforms_for_card(card, &this.snapshot.language);
                this.context_menu = Some(CardContextMenuState::from_card(ix, card, is_sel, tfs, ev.position));
                cx.notify();
            }))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.focus_root(window, cx);
                if event.modifiers().shift {
                    this.dispatch_intent(PresenterAction::SelectRangeTo { item_id: card_id_for_select.to_string() }, window, cx);
                } else if event.modifiers().control || event.modifiers().alt {
                    this.dispatch_intent(PresenterAction::ToggleSelectItem(card_id_for_select.to_string()), window, cx);
                } else if event.click_count() >= 2 {
                    this.dispatch_intent(PresenterAction::QuickPasteById { item_id: card_id_for_select.to_string(), plain_text_only: false }, window, cx);
                } else if !this.snapshot.selected_ids.is_empty() {
                    this.dispatch_intent(PresenterAction::ToggleSelectItem(card_id_for_select.to_string()), window, cx);
                } else {
                    this.open_preview_drawer(window, cx);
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
                                        .flex_shrink_0().w(px(16.)).h(px(16.)).rounded(px(RADIUS_XS))
                                        .border_1().border_color(if card.is_selected { palette.accent } else { palette.input_border })
                                        .bg(if card.is_selected { palette.accent } else { palette.transparent_bg() })
                                        .flex().items_center().justify_center().cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                        .on_click(cx.listener(move |t, _, w, cx| {
                                            cx.stop_propagation();
                                            t.dispatch_intent(PresenterAction::ToggleSelectItem(id_chk.to_string()), w, cx);
                                        }))
                                        .child(if let Some(q) = card.queue_badge {
                                            div().text_size(px(TEXT_MICRO)).font_medium().text_color(palette.text_on_accent).child(q.to_string()).into_any_element()
                                        } else if card.is_selected {
                                            lucide_icon("check", 10.0, palette.text_on_accent).into_any_element()
                                        } else {
                                            div().into_any_element()
                                        }),
                                )
                            })
                            .when(ix < 9, |row| row.child(div().text_size(px(10.0)).text_color(palette.text_tertiary).font_family(cx.theme().mono_font_family.clone()).child((ix + 1).to_string())))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .w(px(18.))
                                    .h(px(18.))
                                    .rounded(px(RADIUS_PILL))
                                    .bg(badge_bg)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(lucide_icon(type_icon, 10.0, badge_fg)),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(TEXT_MICRO))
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
                                            .text_size(px(TEXT_MICRO))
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
                self.render_card_thumbnail(ix, thumb_path, card.image_ocr_preview.as_deref(), is_compact, palette)
            } else {
                let body_px = if is_compact { 12.5 } else { 13.0 };
                render_rich_card_body(ix, card, &snippet_line, self.snapshot.active_filter.committed_query.as_str(), body_px, self.locale(), palette, cx)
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
                let card_id_for_note = Arc::clone(card_id);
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
                                    .px(px(6.)).py(px(1.)).rounded(px(RADIUS_PILL))
                                    .bg(palette.accent_soft_bg).text_size(px(TEXT_MICRO)).text_color(palette.accent)
                                    .cursor_pointer().flex_shrink_0()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                    .on_click(cx.listener(move |t, _, w, cx| {
                                        cx.stop_propagation();
                                        t.dispatch_intent(PresenterAction::OpenQuickNoteById { item_id: card_id_for_note.to_string() }, w, cx);
                                    }))
                                    .child(note),
                            )
                        })
                        .children(card.tags.iter().take(2).enumerate().map(|(t_ix, raw_tag)| {
                            let (label, is_ai) = parse_display_tag(raw_tag);
                            let tag_val = label.to_string();
                            h_flex()
                                .id(("card-tag-pill", ix * 10 + t_ix))
                                .px(px(5.)).py(px(1.)).gap(px(2.5)).items_center().rounded(px(RADIUS_PILL))
                                .bg(if is_ai { palette.input_bg } else { palette.chip_bg })
                                .border_1().border_color(if is_ai { palette.hairline } else { palette.chip_bg })
                                .text_size(px(TEXT_MICRO)).text_color(palette.text_secondary)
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
                            row.child(div().px(px(4.)).py(px(1.)).rounded(px(RADIUS_PILL)).bg(palette.chip_bg).text_size(px(TEXT_MICRO)).text_color(palette.text_tertiary).child(format!("+{}", card.tags.len() - 2)))
                        })
                        .children(quick_btns),
                )
            });
        if let Some(seq) = flash_seq {
            let accent = palette.accent;
            row_el.with_animation(
                ("hud-card-flash", seq),
                Animation::new(Duration::from_millis(ANIM_FLASH_MS)).with_easing(ease_out_quint()),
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
                Animation::new(Duration::from_millis(ANIM_NEW_CARD_MS)).with_easing(ease_out_quint()),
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

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_hover_pill_btn(
        &self, id: impl Into<ElementId>, icon: &'static str, tip: &'static str, active: bool, color: Hsla, palette: &MacHudPalette,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> gpui_kit::AnyElement {
        div().id(id).test_support().w(px(19.)).h(px(19.)).rounded(px(RADIUS_SM)).border_1()
            .border_color(if active { palette.accent } else { palette.hairline })
            .bg(if active { palette.accent_soft_bg } else { palette.drawer_bg })
            .flex().items_center().justify_center().cursor_pointer().tooltip(text_tooltip(tip)).hover(|s| s.bg(palette.hover_pill_bg))
            .on_click(on_click).child(lucide_icon(icon, 10.5, color)).into_any_element()
    }

    /// Distinct Collection card layout (soft bordered rounded cards with tags, tint & true 2-line preview).
    pub(super) fn render_collection_card(
        &self,
        ix: usize,
        card: &CardViewModel,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let card_id = &card.id;
        let (card_id_for_fav, card_id_for_coll_paste, card_id_for_chk, card_id_for_color, card_id_for_note, card_id_for_quick, card_id_for_open, card_id_for_rev) = (Arc::clone(card_id), Arc::clone(card_id), Arc::clone(card_id), Arc::clone(card_id), Arc::clone(card_id), Arc::clone(card_id), Arc::clone(card_id), Arc::clone(card_id));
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
        let color_picker_open = self.color_picker_item_id.as_deref() == Some(card.id.as_ref());
        let group_name = SharedString::from(format!("coll-card-group-{ix}"));
        let fav_color = if card.is_collection_favorite { palette.favorite_gold } else { palette.icon_muted };
        let (mid_coll_down, mid_coll_up) = (Arc::clone(card_id), Arc::clone(card_id));
        let h = hud_text(self.locale());
        let card_height = estimate_row_height_px(card, true, color_picker_open);
        div()
            .id(("hud-card", ix)).group(group_name.clone()).test_support()
            .aria_label(SharedString::from(if two_line.is_empty() { h.placeholder_image.to_string() } else { two_line.clone() }))
            .w_full().h(px(card_height)).px(px(10.)).py(px(4.))
            .on_mouse_down(MouseButton::Middle, cx.listener(move |this, ev: &MouseDownEvent, _, _| {
                this.middle_down = Some((mid_coll_down.to_string(), ev.position));
            }))
            .on_mouse_up(MouseButton::Middle, cx.listener(move |this, ev: &MouseUpEvent, window, cx| {
                if let Some((down_id, pos)) = this.middle_down.take() {
                    let dx = f32::from(ev.position.x - pos.x);
                    let dy = f32::from(ev.position.y - pos.y);
                    if down_id == mid_coll_up.as_ref() && dx * dx + dy * dy <= 36.0 {
                        cx.stop_propagation();
                        this.dispatch_intent(PresenterAction::QuickPasteById { item_id: mid_coll_up.to_string(), plain_text_only: true }, window, cx);
                    }
                }
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                this.type_filter_open = false;
                this.tag_filter_open = false;
                this.focus_root(window, cx);
                if this.snapshot.focused_index != Some(ix) {
                    this.dispatch_intent(PresenterAction::FocusIndex(ix), window, cx);
                }
                let Some(card) = this.snapshot.cards.get(ix) else { return; };
                let is_sel = this.snapshot.selected_ids.iter().any(|id| id.as_str() == card.id.as_ref());
                let tfs = quick_transforms_for_card(card, &this.snapshot.language);
                this.context_menu = Some(CardContextMenuState::from_card(ix, card, is_sel, tfs, ev.position));
                cx.notify();
            }))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.focus_root(window, cx);
                if event.modifiers().shift {
                    this.dispatch_intent(PresenterAction::SelectRangeTo { item_id: card_id_for_coll_paste.to_string() }, window, cx);
                } else if event.modifiers().control || event.modifiers().alt {
                    this.dispatch_intent(PresenterAction::ToggleSelectItem(card_id_for_coll_paste.to_string()), window, cx);
                } else if event.click_count() >= 2 {
                    this.dispatch_intent(PresenterAction::QuickPasteById { item_id: card_id_for_coll_paste.to_string(), plain_text_only: false }, window, cx);
                } else if !this.snapshot.selected_ids.is_empty() {
                    this.dispatch_intent(PresenterAction::ToggleSelectItem(card_id_for_coll_paste.to_string()), window, cx);
                } else {
                    this.open_preview_drawer(window, cx);
                    this.dispatch_intent(PresenterAction::FocusIndex(ix), window, cx);
                }
            }))
            .child(
                v_flex().size_full().px(px(10.)).py(px(8.)).gap(px(5.)).rounded(px(RADIUS_LG))
                    .bg(if card.is_selected { palette.row_selected_bg } else { card_bg }).border_1()
                    .border_color(if card.is_selected || card.is_focused { palette.accent_focus_border() } else { palette.collection_card_border })
                    .shadow(palette.collection_card_shadows()).cursor_pointer().overflow_hidden()
                    .child(
                        h_flex().w_full().items_center().justify_between().gap(px(4.))
                            .child(
                                h_flex().min_w_0().items_center().gap(px(5.)).overflow_hidden()
                                    .when(!self.snapshot.selected_ids.is_empty(), |row| {
                                        row.child(
                                            div()
                                                .id(("coll-select-chk", ix))
                                                .flex_shrink_0().w(px(16.)).h(px(16.)).rounded(px(RADIUS_XS))
                                                .border_1().border_color(if card.is_selected { palette.accent } else { palette.input_border })
                                                .bg(if card.is_selected { palette.accent } else { palette.transparent_bg() })
                                                .flex().items_center().justify_center().cursor_pointer()
                                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                                .on_click(cx.listener(move |t, _, w, cx| {
                                                    cx.stop_propagation();
                                                    t.dispatch_intent(PresenterAction::ToggleSelectItem(card_id_for_chk.to_string()), w, cx);
                                                }))
                                                .child(if let Some(q) = card.queue_badge {
                                                    div().text_size(px(TEXT_MICRO)).font_medium().text_color(palette.text_on_accent).child(q.to_string()).into_any_element()
                                                } else if card.is_selected {
                                                    lucide_icon("check", 10.0, palette.text_on_accent).into_any_element()
                                                } else {
                                                    div().into_any_element()
                                                }),
                                        )
                                    })
                                    .when(ix < 9, |r| r.child(div().flex_shrink_0().text_size(px(10.0)).text_color(palette.text_tertiary).font_family(cx.theme().mono_font_family.clone()).child((ix + 1).to_string())))
                                    .child(lucide_icon(type_icon, 11.0, palette.text_tertiary))
                                    .child(div().flex_shrink_0().text_size(px(11.)).text_color(palette.text_tertiary).child(card.time_label.clone()))
                                    .when_some(card.user_note.clone(), |r, note| {
                                        r.child(
                                            div().id(("coll-note-pill", ix)).max_w(px(72.)).truncate().px(px(5.)).py(px(1.)).rounded(px(RADIUS_PILL))
                                                .bg(palette.accent_soft_bg).text_size(px(TEXT_MICRO)).text_color(palette.accent).cursor_pointer()
                                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                                .on_click(cx.listener(move |t, _, w, cx| {
                                                    cx.stop_propagation();
                                                    t.dispatch_intent(PresenterAction::OpenQuickNoteById { item_id: card_id_for_note.to_string() }, w, cx);
                                                }))
                                                .child(note),
                                        )
                                    })
                                    .children(card.tags.iter().take(1).enumerate().map(|(t_ix, raw_t)| {
                                        let (lbl, is_ai) = parse_display_tag(raw_t);
                                        let tv = lbl.to_string();
                                        h_flex().id(("coll-tag", ix * 10 + t_ix)).max_w(px(76.)).px(px(5.)).py(px(1.)).gap(px(2.)).items_center().rounded(px(RADIUS_PILL)).bg(palette.chip_bg)
                                            .text_size(px(TEXT_MICRO)).text_color(palette.text_secondary).cursor_pointer().flex_shrink_0().overflow_hidden()
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                            .on_click(cx.listener(move |t, _, w, cx| { cx.stop_propagation(); t.dispatch_intent(PresenterAction::ToggleTagFilter(tv.clone()), w, cx); }))
                                            .when(is_ai, |r| r.child(lucide_icon("sparkles", 8.5, palette.text_tertiary)))
                                            .child(div().min_w_0().truncate().child(lbl.to_string()))
                                    }))
                                    .when(card.tags.len() > 1, |r| r.child(div().flex_shrink_0().px(px(4.)).py(px(1.)).rounded(px(RADIUS_PILL)).bg(palette.chip_bg).text_size(px(TEXT_MICRO)).text_color(palette.text_tertiary).child(format!("+{}", card.tags.len() - 1)))),
                            )
                            .child(
                                h_flex().flex_shrink_0().items_center().gap(px(3.))
                                    .when(!card.source_app.is_empty(), |r| {
                                        r.child(div().max_w(px(58.)).truncate().opacity(0.0).group_hover(group_name.clone(), |s| s.opacity(1.0)).text_size(px(TEXT_MICRO)).text_color(palette.text_tertiary).child(format!("· {}", card.source_app)))
                                    })
                                    .child(
                                        h_flex().items_center().gap(px(2.)).opacity(if color_picker_open { 1.0 } else { 0.0 }).group_hover(group_name, |s| s.opacity(1.0))
                                            .child(self.render_hover_pill_btn(("btn-coll-paste", ix), "clipboard-paste", h.tip_quick_paste, false, palette.icon_muted, palette, cx.listener(move |t, _, w, cx| {
                                                cx.stop_propagation();
                                                t.dispatch_intent(PresenterAction::QuickPasteById { item_id: card_id_for_quick.to_string(), plain_text_only: false }, w, cx);
                                            })))
                                            .when(can_open, |r| {
                                                r.child(self.render_hover_pill_btn(("btn-coll-open", ix), "external-link", if card.item_type == "link" { h.tip_open_link } else { h.tip_open_file }, false, palette.icon_muted, palette, cx.listener(move |t, _, w, cx| {
                                                    cx.stop_propagation();
                                                    t.dispatch_intent(PresenterAction::OpenItemTarget { item_id: card_id_for_open.to_string() }, w, cx);
                                                })))
                                            })
                                            .when(can_reveal, |r| {
                                                r.child(self.render_hover_pill_btn(("btn-coll-rev", ix), "folder-open", h.tip_reveal_folder, false, palette.icon_muted, palette, cx.listener(move |t, _, w, cx| {
                                                    cx.stop_propagation();
                                                    t.dispatch_intent(PresenterAction::RevealItemInFolder { item_id: card_id_for_rev.to_string() }, w, cx);
                                                })))
                                            })
                                            .child(self.render_hover_pill_btn(("btn-coll-color", ix), "palette", h.tip_card_color, color_picker_open, if color_picker_open { palette.accent } else { palette.icon_muted }, palette, cx.listener(move |t, _, _, cx| {
                                                cx.stop_propagation();
                                                t.color_picker_item_id = if t.color_picker_item_id.as_deref() == Some(card_id_for_color.as_ref()) { None } else { Some(card_id_for_color.to_string()) };
                                                cx.notify();
                                            }))),
                                    )
                                    .child(
                                        div().id(("btn-card-fav", ix)).test_support().cursor_pointer().tooltip(text_tooltip(if card.is_collection_favorite { h.tip_unfavorite } else { h.tip_restore_favorite }))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                cx.stop_propagation();
                                                this.dispatch_intent(PresenterAction::ToggleCollectionFavorite { item_id: Some(card_id_for_fav.to_string()) }, window, cx);
                                            }))
                                            .child(lucide_icon("star", 11.5, fav_color)),
                                    ),
                            ),
                    )
                    .when(color_picker_open, |col| col.child(self.render_card_color_strip(ix, card.id.as_ref(), card.card_background.as_deref(), palette, cx)))
                    .child(if let Some(thumb) = card.thumbnail_path.as_deref().filter(|_| card.item_type == "image") {
                        h_flex().flex_1().w_full().min_w_0().gap(px(8.)).items_center().overflow_hidden()
                            .child(
                                div().w(px(56.)).h(px(46.)).rounded(px(RADIUS_SM)).bg(palette.input_bg).border_1().border_color(palette.thumb_inner_border()).overflow_hidden().flex_shrink_0()
                                    .when(self.snapshot.is_panel_visible, |el| {
                                        el.child(img(PathBuf::from(thumb)).image_cache(&self.image_cache).id(("coll-thumb", ix)).size_full().object_fit(ObjectFit::Cover))
                                    }),
                            )
                            .when(!two_line.is_empty(), |r| r.child(div().flex_1().min_w_0().max_h(px(36.)).overflow_hidden().text_size(px(12.)).line_height(px(18.)).text_color(palette.text_secondary).child(two_line)))
                            .into_any_element()
                    } else if card.link_summary.is_some() || card.file_summary.is_some() {
                        render_rich_card_body(ix, card, &two_line, self.snapshot.active_filter.committed_query.as_str(), 12.5, self.locale(), palette, cx)
                    } else {
                        let is_code = card.code_language.is_some();
                        let query = self.snapshot.active_filter.committed_query.as_str();
                        h_flex().flex_1().w_full().min_w_0().items_start().gap(px(6.)).overflow_hidden()
                            .when_some(card.color_swatch.as_ref(), |row, swatch| row.child(render_swatch_chip(swatch, cx)))
                            .child(if two_line.is_empty() {
                                div().flex_1().min_w_0().max_h(px(36.)).overflow_hidden().text_size(px(12.5)).line_height(px(18.)).text_color(palette.text_tertiary).child(h.placeholder_blank_record.to_string()).into_any_element()
                            } else {
                                render_highlighted_text(ix, &two_line, query, 12.5, is_code, true, palette, cx)
                            })
                            .when_some(card.code_language.clone(), |r, lang| {
                                r.child(div().flex_shrink_0().px(px(4.5)).py(px(0.5)).rounded(px(RADIUS_PILL)).bg(palette.chip_bg).text_size(px(TEXT_MICRO)).text_color(palette.text_tertiary).child(lang.to_uppercase()))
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
            .rounded(px(RADIUS_PILL))
            .bg(pill_bg)
            .border_1()
            .border_color(if is_otp { palette.accent_soft_bg } else { palette.hairline })
            .text_size(px(TEXT_MICRO))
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

}


fn timeline_bucket_at(ix: usize, o: &qollect_presenter::TimelineGroupOffsets) -> Option<TimelineBucket> {
    if o.today == Some(ix) { Some(TimelineBucket::Today) } else if o.yesterday == Some(ix) { Some(TimelineBucket::Yesterday) } else if o.last_7_days == Some(ix) { Some(TimelineBucket::Last7Days) } else if o.older == Some(ix) { Some(TimelineBucket::Older) } else { None }
}

fn estimate_row_height_px(card: &CardViewModel, is_collection: bool, color_picker_open: bool) -> f32 {
    let extra = if color_picker_open { COLOR_PICKER_STRIP_PX } else { 0.0 };
    if is_collection {
        let is_image = card.item_type == "image" && card.thumbnail_path.is_some();
        let is_short_text = !is_image
            && card.snippet.chars().count() <= 26
            && !card.snippet.contains('\n');
        let base = if is_short_text { COLLECTION_CARD_COMPACT_PX } else { COLLECTION_CARD_HEIGHT_PX };
        return base + extra;
    }
    let img_extra = if card.user_note.is_some() || !card.tags.is_empty() { 24.0 } else { 0.0 };
    if card.item_type == "image" && card.thumbnail_path.is_some() { return HISTORY_ROW_IMAGE_PX + img_extra + extra; }
    if card.user_note.is_some() || !card.tags.is_empty() || !card.quick_entities.is_empty() { return HISTORY_ROW_EXTRA_PX + extra; }
    HISTORY_ROW_COMPACT_PX + extra
}
