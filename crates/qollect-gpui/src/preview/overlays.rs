//! In-place Note/QuickNote overlays, card color strip, thumbnails, and rich card body helpers.

use std::path::PathBuf;

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, h_flex,
    input::{Input, Textarea},
    kbd::Kbd,
    v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::TestSupportExt as _;
use gpui_kit::{Animation, AnimationExt as _, App, Context, FontWeight, HighlightStyle, Hsla, MouseButton, ObjectFit, SharedString, StyledText, Window, WindowControlArea, div, ease_out_quint, img, px, rgba};
use qollect_presenter::{
    CardViewModel, ColorSwatch, Locale, PresenterAction, TransformContext, TransformRuleId,
    hud_text, resolve_matching_transforms,
};

use crate::hud_view::{ItemNoteInlineEditor, QollectHudView, QuickNoteModal, collapse_whitespace_snippet};
use crate::keymap::{HUD_QUICK_NOTE_CONTEXT, HudSaveQuickNote, HudSmartEscape};
use crate::modals::{modal_backdrop, modal_card, modal_card_max_height, modal_close_btn, modal_header};
use crate::theme::{
    CARD_BG_PRESETS, MacHudPalette, QuickNoteThemeId, RADIUS_LG, RADIUS_MD, RADIUS_PILL, RADIUS_SM,
    RADIUS_XS, TEXT_META, TEXT_MICRO, anim_duration, card_bg_swatch_check_color, lucide_icon,
    rect_action_btn, text_tooltip,
};

impl QollectHudView {
    /// Compact 1-row inline note editor rendered directly inside the preview drawer slot
    /// (zero dark backdrop scrim so the card content remains visible while editing).
    pub(crate) fn render_inline_note_editor(
        &self, overlay: &ItemNoteInlineEditor, is_compact: bool, palette: &MacHudPalette, cx: &mut Context<Self>,
    ) -> impl IntoElement {
        self.render_note_editor_row(overlay, false, is_compact, palette, cx)
    }

    fn render_note_editor_row(
        &self, overlay: &ItemNoteInlineEditor, docked: bool, is_compact: bool, palette: &MacHudPalette, cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let h = hud_text(self.locale());
        let (id_save, inp_save, id_key, inp_key) = (overlay.item_id.clone(), overlay.input.clone(), overlay.item_id.clone(), overlay.input.clone());
        let btn_sz = if is_compact { 20.0 } else { 22.0 };
        let row_h = if is_compact { 20.0 } else { 22.0 };
        h_flex().id("hud-quick-overlay").key_context(HUD_QUICK_NOTE_CONTEXT)
            .when(!docked, |el| el.mx(px(if is_compact { 10. } else { 14. })).mt(px(4.)).mb(px(4.)).bg(palette.field_surface_bg()).border_1().border_color(palette.accent_focus_border()).rounded(px(RADIUS_MD)))
            .px(px(if is_compact { 8. } else { 10. })).py(px(if docked { 5. } else { 4. })).gap(px(if is_compact { 5. } else { 6. })).items_center()
            .on_action(cx.listener(|t, _: &HudSmartEscape, w, cx| { cx.stop_propagation(); t.close_overlay(w, cx); }))
            .on_action(cx.listener(move |t, _: &HudSaveQuickNote, w, cx| {
                cx.stop_propagation();
                let val = inp_key.read(cx).value().to_string();
                t.commit_note_overlay(id_key.clone(), val, w, cx);
            }))
            .child(lucide_icon("sticky-note", if is_compact { 11.0 } else { 11.5 }, palette.text_tertiary))
            .child(div().flex_1().min_w_0().h(px(row_h)).flex().items_center().child(
                if is_compact {
                    Input::new(&overlay.input).id("hud-overlay-input").aria_label(h.aria_note).appearance(false).bordered(false).xsmall().w_full()
                } else {
                    Input::new(&overlay.input).id("hud-overlay-input").aria_label(h.aria_note).appearance(false).bordered(false).small().w_full()
                },
            ))
            .child(
                h_flex().flex_shrink_0().items_center().gap(px(2.))
                    .child(
                        div().id("btn-overlay-save").test_support().w(px(btn_sz)).h(px(btn_sz)).rounded(px(RADIUS_SM)).bg(palette.accent_soft_bg)
                            .flex().items_center().justify_center().cursor_pointer().tooltip(text_tooltip(h.tip_save_note))
                            .hover(|s| s.bg(palette.accent_soft_hover_bg()))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |t, _, w, cx| {
                                cx.stop_propagation();
                                let val = inp_save.read(cx).value().to_string();
                                t.commit_note_overlay(id_save.clone(), val, w, cx);
                            }))
                            .child(lucide_icon("check", if is_compact { 11.0 } else { 12.0 }, palette.accent)),
                    )
                    .child(
                        div().id("btn-overlay-cancel").test_support().w(px(btn_sz)).h(px(btn_sz)).rounded(px(RADIUS_SM))
                            .flex().items_center().justify_center().cursor_pointer().tooltip(text_tooltip(h.tip_cancel_esc))
                            .hover(|s| s.bg(palette.hover_pill_bg))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(|t, _, w, cx| { cx.stop_propagation(); t.close_overlay(w, cx); }))
                            .child(lucide_icon("x", if is_compact { 11.0 } else { 11.5 }, palette.icon_muted)),
                    ),
            )
            .with_animation("hud-inline-note-anim", Animation::new(crate::theme::anim_duration(crate::theme::ANIM_DRAWER_MS)).with_easing(ease_out_quint()), |el, d| el.opacity(0.35 + 0.65 * d))
    }

    /// In-flow docked bottom note editor for `F2` / context-menu note editing when the drawer is closed.
    /// Docked cleanly below the virtual stream so it never overlaps or exposes half-clipped card text.
    pub(crate) fn render_docked_note_bar(
        &self, overlay: &ItemNoteInlineEditor, is_compact: bool, corner_r: f32, palette: &MacHudPalette, cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div().id("hud-docked-note-bar").test_support().w_full().flex_shrink_0()
            .rounded_b(px(corner_r)).bg(palette.drawer_bg)
            .border_t_1().border_color(palette.window_border)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(self.render_note_editor_row(overlay, true, is_compact, palette, cx))
    }

    pub(crate) fn render_card_color_strip(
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
                let swatch_bg = palette.card_bg_preset_swatch(bg_id, *hex);
                let check_fg = card_bg_swatch_check_color(bg_id, palette.is_dark);
                div()
                    .id(("card-bg-dot", row_ix * 10 + c_ix))
                    .test_support()
                    .w(px(16.))
                    .h(px(16.))
                    .rounded(px(RADIUS_PILL))
                    .bg(swatch_bg)
                    .border_1()
                    .border_color(if is_active { palette.accent_focus_border() } else { palette.input_border })
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.overlays.color_picker_item_id = None;
                        this.dispatch_intent(
                            PresenterAction::SetItemCardBackground {
                                item_id: id_for_click.clone(),
                                background_id: bg_for_click.clone(),
                            },
                            window,
                            cx,
                        );
                    }))
                    .when(is_active, |dot| dot.child(lucide_icon("check", 9.0, check_fg)))
            }))
    }

    pub(crate) fn render_card_thumbnail(
        &self,
        ix: usize,
        thumb_path: &str,
        ocr_preview: Option<&str>,
        is_compact: bool,
        palette: &MacHudPalette,
    ) -> gpui_kit::AnyElement {
        let h = hud_text(self.locale());
        let fg_muted = palette.text_tertiary;
        let is_visible = self.should_render_thumbnails();
        let ocr_clean = ocr_preview
            .map(|s| collapse_whitespace_snippet(s, 120))
            .filter(|s| !s.is_empty());
        let make_img = |fit: ObjectFit| {
            img(PathBuf::from(thumb_path))
                .image_cache(&self.image_cache)
                .id(("hud-card-thumb-img", ix))
                .size_full()
                .rounded(px(RADIUS_MD))
                .object_fit(fit)
                .with_loading(|| div().size_full().into_any_element())
                .with_fallback(move || {
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(12.))
                        .text_color(fg_muted)
                        .child(h.placeholder_image)
                        .into_any_element()
                })
        };
        let thumb_h = if is_compact { 64.0 } else { 80.0 };
        if let Some(ocr_text) = ocr_clean {
            return h_flex()
                .w_full()
                .h(px(thumb_h))
                .gap(px(if is_compact { 8. } else { 10. }))
                .items_center()
                .overflow_hidden()
                .child(
                    div()
                        .id(("hud-card-thumb-box", ix))
                        .test_support()
                        .w(px(if is_compact { 86. } else { 116. }))
                        .h(px(thumb_h))
                        .flex_shrink_0()
                        .rounded(px(RADIUS_MD))
                        .border_1()
                        .border_color(palette.thumb_inner_border())
                        .bg(palette.input_bg)
                        .overflow_hidden()
                        .when(is_visible, |box_el| box_el.child(make_img(ObjectFit::Cover))),
                )
                .child(
                    div()
                        .id(("hud-card-ocr-preview", ix))
                        .test_support()
                        .aria_label(SharedString::from(ocr_text.clone()))
                        .flex_1()
                        .min_w_0()
                        .max_h(px(54.))
                        .overflow_hidden()
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(palette.text_secondary)
                        .child(ocr_text),
                )
                .into_any_element();
        }
        div()
            .id(("hud-card-thumb-box", ix))
            .test_support()
            .w_full()
            .h(px(thumb_h))
            .rounded(px(RADIUS_MD))
            .border_1()
            .border_color(palette.thumb_inner_border())
            .bg(palette.input_bg)
            .overflow_hidden()
            .when(is_visible, |box_el| box_el.child(make_img(ObjectFit::Contain)))
            .into_any_element()
    }

    /// Opaque L0/L1 neutral QuickNoteOverlay aligned with the main HUD design language.
    /// Mineral paper tints affect only the L1 editor surface; chrome and typography stay neutral.
    pub(crate) fn render_quick_note_overlay(
        &self, modal: &QuickNoteModal, corner_r: f32, palette: &MacHudPalette, cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let h = hud_text(self.locale());
        let (shell_bg, editor_bg) = (palette.quick_note_shell_bg(), palette.quick_note_editor_bg(modal.theme.card_bg_id()));
        let has_content = !modal.textarea.read(cx).value().trim().is_empty();
        let header_title = if modal.editing_item_id.is_some() { h.title_edit_raw } else { h.title_quick_note_fav };
        v_flex().id("hud-quick-note-modal").key_context(HUD_QUICK_NOTE_CONTEXT).test_support().occlude()
            .absolute().inset_0().size_full().rounded(px(corner_r)).bg(shell_bg).text_color(palette.text_primary)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_action(cx.listener(|this, _: &HudSaveQuickNote, window, cx| { cx.stop_propagation(); this.submit_quick_note_modal(window, cx); }))
            .on_action(cx.listener(|this, _: &HudSmartEscape, window, cx| { cx.stop_propagation(); this.close_overlay(window, cx); }))
            .child(
                h_flex().w_full().h(px(40.)).px(px(12.)).items_center().justify_between()
                    .child(div().text_size(px(12.5)).font_medium().text_color(palette.text_secondary).child(header_title))
                    .child(div().flex_1().h_full().window_control_area(WindowControlArea::Drag))
                    .child(
                        h_flex().items_center().gap(px(2.))
                            .when(modal.editing_item_id.is_none(), |row| {
                                row.child(
                                    div().id("btn-quick-note-palette").test_support().w(px(26.)).h(px(26.)).rounded(px(RADIUS_MD))
                                        .flex().items_center().justify_center().cursor_pointer().tooltip(text_tooltip(h.tip_switch_note_color))
                                        .when(modal.color_panel_open, |el| el.bg(palette.hover_pill_bg)).hover(|s| s.bg(palette.hover_pill_bg))
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            if let Some(m) = this.overlays.modal.quick_note_mut() { m.color_panel_open = !m.color_panel_open; cx.notify(); }
                                        }))
                                        .child(div().w(px(12.)).h(px(12.)).rounded(px(RADIUS_PILL)).bg(modal.theme.swatch(palette.is_dark)).border_1().border_color(palette.input_border)),
                                )
                            })
                            .child(self.render_icon_btn_sized("btn-quick-note-close", "x", h.tip_close_esc, false, palette.icon_muted, false, palette,
                                cx.listener(|this, _, window, cx| { cx.stop_propagation(); this.close_overlay(window, cx); }))),
                    ),
            )
            .child(
                div().flex_1().w_full().px(px(12.)).pb(px(10.)).overflow_hidden().child(
                    div().size_full().p(px(12.)).rounded(px(RADIUS_LG)).bg(editor_bg).border_1()
                        .border_color(palette.collection_card_border).shadow(palette.collection_card_shadows()).overflow_hidden()
                        .child(Textarea::new(&modal.textarea).appearance(false).bordered(false).h_full()),
                ),
            )
            .child(
                h_flex().w_full().h(px(44.)).px(px(12.)).pb(px(4.)).items_center().justify_end().child(
                    rect_action_btn("btn-quick-note-save", h.btn_save, has_content, palette)
                        .when(!has_content, |el| el.cursor_default())
                        .tooltip(text_tooltip(h.quick_note_hint))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|this, _, window, cx| { cx.stop_propagation(); this.submit_quick_note_modal(window, cx); })),
                ),
            )
            .when(modal.color_panel_open && modal.editing_item_id.is_none(), |overlay| {
                overlay.child(
                    div().id("hud-quick-note-palette-backdrop").occlude().absolute().inset_0().size_full()
                        .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            if let Some(m) = this.overlays.modal.quick_note_mut() { m.color_panel_open = false; cx.notify(); }
                        }))
                        .on_mouse_down(MouseButton::Right, cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            if let Some(m) = this.overlays.modal.quick_note_mut() { m.color_panel_open = false; cx.notify(); }
                        }))
                        .child(
                            h_flex().id("hud-quick-note-palette-panel").test_support().absolute().top(px(40.)).right(px(40.))
                                .px(px(8.)).py(px(7.)).gap(px(7.)).rounded(px(RADIUS_LG)).bg(palette.drawer_bg)
                                .border_1().border_color(palette.input_border).shadow(palette.drawer_shadows())
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .children(QuickNoteThemeId::ALL.into_iter().map(|theme_id| {
                                    let is_active = modal.theme == theme_id;
                                    let check_fg = palette.quick_note_check_fg(theme_id);
                                    div().id(("quick-note-dot", theme_id as usize)).test_support().w(px(18.)).h(px(18.)).rounded(px(RADIUS_PILL))
                                        .bg(theme_id.swatch(palette.is_dark)).border_1()
                                        .border_color(if is_active { palette.accent_focus_border() } else { palette.input_border })
                                        .flex().items_center().justify_center().cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.last_quick_note_theme = theme_id;
                                            let bg_str = theme_id.id().to_string();
                                            this.presenter.update_ui_prefs_async(move |prefs| { prefs.quick_note_bg = Some(bg_str); });
                                            if let Some(m) = this.overlays.modal.quick_note_mut() { m.theme = theme_id; m.color_panel_open = false; }
                                            cx.notify();
                                        }))
                                        .when(is_active, |dot| dot.child(lucide_icon("check", 10.5, check_fg)))
                                })),
                        ),
                )
            })
            .with_animation("hud-quick-note-anim", Animation::new(crate::theme::anim_duration(crate::theme::ANIM_FAST_MS)).with_easing(ease_out_quint()), |el, d| el.opacity(0.35 + 0.65 * d))
    }
}

pub(crate) fn quick_transforms_for_card(
    card: &CardViewModel,
    language: &str,
) -> Vec<(TransformRuleId, String)> {
    if card.item_type == "file" {
        return Vec::new();
    }
    let text = if card.item_type == "image" {
        card.image_ocr_preview.as_deref().unwrap_or_default()
    } else {
        card.snippet.as_str()
    };
    if text.trim().is_empty() {
        return Vec::new();
    }
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let ctx = TransformContext::new(language, card.code_language.as_deref(), now_secs);
    resolve_matching_transforms(text, &ctx)
        .into_iter()
        .take(4)
        .map(|opt| (opt.id, opt.label))
        .collect()
}

pub(crate) fn render_date_group_header(
    ix: usize,
    bucket: qollect_presenter::TimelineBucket,
    locale: Locale,
    palette: &MacHudPalette,
) -> gpui_kit::AnyElement {
    h_flex()
        .id(("hud-date-group", ix))
        .test_support()
        .w_full()
        .h(px(22.))
        .px(px(14.))
        .items_center()
        .gap(px(8.))
        .child(
            div()
                .flex_shrink_0()
                .text_size(px(TEXT_MICRO))
                .font_medium()
                .text_color(palette.date_divider_fg())
                .child(qollect_presenter::timeline_bucket_label(locale, bucket)),
        )
        .child(div().flex_1().h(px(1.)).bg(palette.hairline))
        .into_any_element()
}

/// When a search match starts far into a single-line snippet, shift the display window so the
/// first highlighted term remains visible even inside narrow Mini (`300px`) rows.
pub(crate) fn window_snippet_around_first_hit(text: &str, query: &str, lead_chars: usize) -> String {
    let spans = qollect_presenter::split_search_highlight_spans(text, query);
    let mut prefix_chars = 0usize;
    let mut hit_char_idx = None;
    for (seg, hit) in &spans {
        if *hit {
            hit_char_idx = Some(prefix_chars);
            break;
        }
        prefix_chars += seg.chars().count();
    }
    let Some(first_hit) = hit_char_idx else {
        return text.to_string();
    };
    if first_hit <= lead_chars + 8 {
        return text.to_string();
    }
    let start_char = first_hit.saturating_sub(lead_chars);
    let byte_start = text
        .char_indices()
        .nth(start_char)
        .map(|(idx, _)| idx)
        .unwrap_or(0);
    if byte_start == 0 {
        return text.to_string();
    }
    format!("…{}", text[byte_start..].trim_start())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_highlighted_text(
    ix: usize,
    text: &str,
    query: &str,
    body_px: f32,
    is_code: bool,
    multi_line: bool,
    palette: &MacHudPalette,
    cx: &App,
) -> gpui_kit::AnyElement {
    let windowed = if !multi_line && !query.trim().is_empty() {
        window_snippet_around_first_hit(text, query, 10)
    } else {
        text.to_string()
    };
    let spans = qollect_presenter::split_search_highlight_spans(&windowed, query);
    let has_hit = spans.iter().any(|(_, hit)| *hit);
    if !has_hit {
        return div()
            .flex_1()
            .min_w_0()
            .when(multi_line, |d| d.max_h(px(36.)).overflow_hidden().line_height(px(18.)))
            .when(!multi_line, |d| d.truncate())
            .text_size(px(body_px))
            .when(is_code, |d| d.font_family(cx.theme().mono_font_family.clone()))
            .text_color(palette.text_primary)
            .child(windowed)
            .into_any_element();
    }
    let hi_bg = palette.search_highlight_bg();
    let accent = palette.accent;
    let mut offset = 0usize;
    let mut runs = Vec::new();
    let hi_style = HighlightStyle {
        color: Some(accent),
        background_color: Some(hi_bg),
        font_weight: Some(FontWeight::MEDIUM),
        ..Default::default()
    };
    for (seg, hit) in spans {
        let next = offset + seg.len();
        if hit && next > offset {
            runs.push((offset..next, hi_style));
        }
        offset = next;
    }
    div()
        .id(("card-search-hit", ix))
        .test_support()
        .flex_1()
        .min_w_0()
        .when(multi_line, |d| d.max_h(px(36.)).overflow_hidden().line_height(px(18.)))
        .when(!multi_line, |d| d.truncate())
        .text_size(px(body_px))
        .when(is_code, |d| d.font_family(cx.theme().mono_font_family.clone()))
        .text_color(palette.text_primary)
        .child(StyledText::new(windowed).with_highlights(runs))
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_rich_card_body(
    ix: usize, card: &CardViewModel, fallback: &str, highlight_query: &str,
    body_px: f32, locale: Locale, palette: &MacHudPalette, cx: &App,
) -> gpui_kit::AnyElement {
    let has_query = !highlight_query.trim().is_empty();
    let chip = |lbl: String| div().flex_shrink_0().px(px(4.5)).py(px(0.5)).rounded(px(RADIUS_PILL)).bg(palette.chip_bg).text_size(px(TEXT_MICRO)).text_color(palette.text_tertiary).child(lbl);
    if let Some(ref link) = card.link_summary {
        let primary = card.ai_title.as_deref().unwrap_or(&link.domain).to_string();
        let sub = if card.ai_title.is_some() { format!("{}{}", link.domain, link.path) } else { link.path.clone() };
        let primary_el = if has_query && qollect_presenter::split_search_highlight_spans(&primary, highlight_query).iter().any(|(_, h)| *h) {
            div().flex_shrink_0().max_w(px(160.)).overflow_hidden().child(render_highlighted_text(ix, &primary, highlight_query, body_px, false, false, palette, cx)).into_any_element()
        } else {
            div().flex_shrink_0().max_w(px(160.)).truncate().text_size(px(body_px)).font_medium().text_color(palette.text_primary).child(primary).into_any_element()
        };
        return h_flex().w_full().min_w_0().items_center().gap(px(5.)).overflow_hidden().child(primary_el)
            .when(!sub.is_empty(), |r| r.child(div().flex_1().min_w_0().truncate().text_size(px((body_px - 1.0).max(TEXT_MICRO))).text_color(palette.text_tertiary).child(sub)))
            .into_any_element();
    }
    if let Some(ref f) = card.file_summary {
        let name_el = if has_query {
            render_highlighted_text(ix, &f.primary_name, highlight_query, body_px, false, false, palette, cx)
        } else {
            div().flex_1().min_w_0().truncate().text_size(px(body_px)).text_color(palette.text_primary).child(f.primary_name.clone()).into_any_element()
        };
        return h_flex().w_full().min_w_0().items_center().gap(px(6.)).overflow_hidden().child(name_el)
            .when_some(f.primary_ext.clone(), |r, ext| r.child(chip(ext)))
            .when(f.total_count > 1, |r| r.child(div().flex_shrink_0().px(px(5.)).py(px(0.5)).rounded(px(RADIUS_PILL)).bg(palette.accent_soft_bg).text_size(px(TEXT_MICRO)).text_color(palette.accent).child(format!("+{}", f.total_count - 1))))
            .into_any_element();
    }
    let is_code = card.code_language.is_some();
    let text_el = if fallback.is_empty() {
        div().flex_1().min_w_0().truncate().text_size(px(body_px))
            .when(is_code, |d| d.font_family(cx.theme().mono_font_family.clone()))
            .text_color(palette.text_tertiary).child(hud_text(locale).placeholder_blank_record.to_string()).into_any_element()
    } else {
        render_highlighted_text(ix, fallback, highlight_query, body_px, is_code, false, palette, cx)
    };
    h_flex().w_full().min_w_0().items_center().gap(px(6.)).overflow_hidden()
        .when_some(card.color_swatch.as_ref(), |row, swatch| row.child(render_swatch_chip(swatch, cx)))
        .child(text_el)
        .when_some(card.code_language.clone(), |r, lang| r.child(chip(lang.to_uppercase())))
        .into_any_element()
}

pub(crate) const CARD_PEEK_DELAY_MS: u64 = 1200;

/// Docked top/bottom auto-avoiding quick-peek card rendered inside the stream viewport (zero OS window).
pub(crate) fn render_docked_card_peek(
    card: &CardViewModel,
    content: &qollect_presenter::CardPeekContent,
    anchor_top: bool,
    seq: u64,
    palette: &MacHudPalette,
    cx: &App,
) -> gpui_kit::AnyElement {
    let is_plain = card.item_type == "text" && card.code_language.is_none();
    let icon_color = if is_plain { palette.icon_muted } else { palette.type_badge_colors(&card.item_type, card.code_language.as_deref()).1 };
    let icon = MacHudPalette::card_type_icon_name(card);
    let has_src = !card.source_app.is_empty() && !card.source_app.eq_ignore_ascii_case("unknown");
    let meta = if has_src { format!("{} · {}", card.time_label, card.source_app) } else { card.time_label.clone() };
    v_flex()
        .id("hud-docked-peek-card").test_support().absolute().left(px(8.)).right(px(8.))
        .when(anchor_top, |d| d.top(px(8.))).when(!anchor_top, |d| d.bottom(px(8.)))
        .px(px(12.)).py(px(9.)).gap(px(5.)).rounded(px(RADIUS_LG))
        .bg(palette.drawer_bg).border_1().border_color(palette.window_border).shadow(palette.peek_card_shadows())
        .child(
            h_flex().w_full().min_w_0().h(px(16.)).items_center().justify_between().gap(px(6.))
                .child(h_flex().flex_1().min_w_0().items_center().gap(px(5.)).overflow_hidden()
                    .child(lucide_icon(icon, 11.0, icon_color))
                    .child(div().min_w_0().truncate().text_size(px(TEXT_MICRO)).text_color(palette.text_tertiary).child(meta)))
                .when(content.footer.is_some(), |r| {
                    r.child(div().flex_shrink_0().px(px(5.)).py(px(0.5)).rounded(px(RADIUS_XS)).bg(palette.chip_bg).border_1().border_color(palette.hairline)
                        .font_family(cx.theme().mono_font_family.clone()).text_size(px(TEXT_MICRO)).text_color(palette.text_tertiary).child("Space"))
                }),
        )
        .child(
            div().w_full().max_h(px(108.)).overflow_hidden().text_size(px(12.)).line_height(px(18.)).text_color(palette.text_primary)
                .when(content.is_mono, |d| d.font_family(cx.theme().mono_font_family.clone()))
                .child(content.body.clone()),
        )
        .with_animation(("hud-peek-fade", seq), Animation::new(anim_duration(120)).with_easing(ease_out_quint()), |el, d| el.opacity(d))
        .into_any_element()
}

pub(crate) fn swatch_to_hsla(s: &ColorSwatch) -> Hsla {
    rgba(((s.r as u32) << 24) | ((s.g as u32) << 16) | ((s.b as u32) << 8) | (s.a as u32)).into()
}

pub(crate) fn render_swatch_chip(swatch: &ColorSwatch, cx: &App) -> impl IntoElement {
    div()
        .w(px(13.))
        .h(px(13.))
        .rounded(px(RADIUS_PILL))
        .border_1()
        .border_color(cx.theme().border)
        .bg(swatch_to_hsla(swatch))
}

/// Lightweight `?` / `F1` shortcut cheatsheet overlay (~45 LOC).
pub(crate) fn render_shortcut_help_overlay(
    locale: Locale,
    corner_r: f32,
    palette: &MacHudPalette,
    window: &Window,
    cx: &mut Context<QollectHudView>,
) -> impl IntoElement {
    let rows = qollect_presenter::i18n::hud::shortcut_help_rows(locale);
    let close_btn = modal_close_btn("btn-shortcut-help-close", None, palette).on_click(cx.listener(|t, _, w, cx| {
        t.overlays.modal = crate::hud_view::ActiveModal::None;
        t.focus_root(w, cx);
        cx.notify();
    }));
    modal_backdrop("hud-shortcut-help-backdrop", corner_r, palette)
        .on_action(cx.listener(|t, _: &HudSmartEscape, w, cx| {
            cx.stop_propagation();
            t.overlays.modal = crate::hud_view::ActiveModal::None;
            t.focus_root(w, cx);
            cx.notify();
        }))
        .on_click(cx.listener(|t, _, w, cx| {
            cx.stop_propagation();
            t.overlays.modal = crate::hud_view::ActiveModal::None;
            t.focus_root(w, cx);
            cx.notify();
        }))
        .child(
            modal_card("hud-shortcut-help-card", 330.0, palette)
                .max_h(px(modal_card_max_height(window)))
                .overflow_y_scroll()
                .gap(px(5.))
                .child(modal_header("keyboard", hud_text(locale).title_shortcut_help, close_btn, palette))
                .children(rows.into_iter().map(|(k, desc)| {
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .py(px(1.5))
                        .gap(px(8.))
                        .child(div().text_size(px(TEXT_META)).text_color(palette.text_secondary).child(desc))
                        .child(
                            Kbd::label(k)
                                .flex_shrink_0()
                                .text_size(px(TEXT_MICRO))
                                .bg(palette.chip_bg)
                                .border_color(palette.input_border)
                                .text_color(palette.text_primary),
                        )
                }))
                .with_animation(
                    "hud-shortcut-help-anim",
                    Animation::new(crate::theme::anim_duration(crate::theme::ANIM_FAST_MS)).with_easing(ease_out_quint()),
                    |el, d| el.opacity(0.35 + 0.65 * d).mt(px((1.0 - d) * 6.0)),
                ),
        )
}
