//! In-place Note/QuickNote overlays, card color strip, thumbnails, and rich card body helpers.

use std::path::PathBuf;

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{
    ActiveTheme as _, h_flex,
    input::{Input, Textarea},
    kbd::Kbd,
    v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::TestSupportExt as _;
use gpui_kit::{Animation, AnimationExt as _, App, Context, Hsla, MouseButton, ObjectFit, WindowControlArea, div, ease_out_quint, img, px, rgba};
use qollect_presenter::{
    CardViewModel, ColorSwatch, Locale, PresenterAction, TransformContext, TransformRuleId,
    hud_text, resolve_matching_transforms,
};

use crate::hud_view::{ItemNoteInlineEditor, QollectHudView, QuickNoteModal};
use crate::keymap::{HUD_QUICK_NOTE_CONTEXT, HudSaveQuickNote, HudSmartEscape};
use crate::theme::{
    CARD_BG_PRESETS, MacHudPalette, QuickNoteThemeId, card_bg_swatch_check_color, lucide_icon,
    text_tooltip,
};

impl QollectHudView {
    /// Compact 1-row inline note editor rendered directly inside the preview drawer slot
    /// (zero dark backdrop scrim so the card content remains visible while editing).
    pub(crate) fn render_inline_note_editor(
        &self,
        overlay: &ItemNoteInlineEditor,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let h = hud_text(self.locale());
        let item_id_for_save = overlay.item_id.clone();
        let input_for_save = overlay.input.clone();
        let item_id_for_key = overlay.item_id.clone();
        let input_for_key = overlay.input.clone();
        h_flex()
            .id("hud-quick-overlay")
            .key_context(HUD_QUICK_NOTE_CONTEXT)
            .mx(px(14.))
            .mb(px(4.))
            .px(px(8.))
            .py(px(4.))
            .gap(px(6.))
            .items_center()
            .rounded(px(8.))
            .bg(palette.input_bg)
            .border_1()
            .border_color(palette.accent)
            .on_action(cx.listener(|t, _: &HudSmartEscape, w, cx| {
                cx.stop_propagation();
                t.close_overlay(w, cx);
            }))
            .on_action(cx.listener(move |t, _: &HudSaveQuickNote, w, cx| {
                cx.stop_propagation();
                let val = input_for_key.read(cx).value().to_string();
                t.commit_note_overlay(item_id_for_key.clone(), val, w, cx);
            }))
            .child(lucide_icon("sticky-note", 11.5, palette.accent))
            .child(
                div().flex_1().min_w_0().h(px(22.)).flex().items_center().child(
                    Input::new(&overlay.input)
                        .id("hud-overlay-input")
                        .aria_label(h.aria_note)
                        .appearance(false)
                        .bordered(false)
                        .w_full(),
                ),
            )
            .child(
                div()
                    .id("btn-overlay-save")
                    .test_support()
                    .w(px(22.))
                    .h(px(22.))
                    .rounded(px(6.))
                    .bg(palette.accent)
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .tooltip(text_tooltip(h.tip_save_note))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |t, _, w, cx| {
                        cx.stop_propagation();
                        let val = input_for_save.read(cx).value().to_string();
                        t.commit_note_overlay(item_id_for_save.clone(), val, w, cx);
                    }))
                    .child(lucide_icon("check", 12.0, palette.text_on_accent)),
            )
            .child(
                div()
                    .id("btn-overlay-cancel")
                    .test_support()
                    .w(px(22.))
                    .h(px(22.))
                    .rounded(px(6.))
                    .bg(palette.chip_bg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .tooltip(text_tooltip(h.tip_cancel_esc))
                    .hover(|s| s.bg(palette.hover_pill_bg))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(|t, _, w, cx| {
                        cx.stop_propagation();
                        t.close_overlay(w, cx);
                    }))
                    .child(lucide_icon("x", 11.5, palette.text_secondary)),
            )
            .with_animation(
                "hud-inline-note-anim",
                Animation::new(std::time::Duration::from_millis(crate::theme::ANIM_DRAWER_MS)).with_easing(ease_out_quint()),
                |el, d| el.opacity(0.35 + 0.65 * d),
            )
    }

    /// Fallback bottom-docked floating bar for `F2` item note editing when the preview drawer
    /// is closed (zero full-screen dark scrim so the card list stays readable).
    pub(crate) fn render_docked_note_bar(
        &self,
        overlay: &ItemNoteInlineEditor,
        corner_r: f32,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id("hud-docked-note-bar")
            .occlude()
            .absolute()
            .bottom(px(8.))
            .left(px(0.))
            .right(px(0.))
            .rounded_b(px(corner_r))
            .px(px(2.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .w_full()
                    .py(px(6.))
                    .rounded(px(10.))
                    .bg(palette.drawer_bg)
                    .border_1()
                    .border_color(palette.input_border)
                    .shadow(palette.drawer_shadows())
                    .child(self.render_inline_note_editor(overlay, palette, cx)),
            )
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
                    .rounded(px(99.))
                    .bg(swatch_bg)
                    .border_1()
                    .border_color(if is_active { palette.accent } else { palette.input_border })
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
                    .when(is_active, |dot| dot.child(lucide_icon("check", 9.0, check_fg)))
            }))
    }

    pub(crate) fn render_card_thumbnail(
        &self,
        ix: usize,
        thumb_path: &str,
        palette: &MacHudPalette,
    ) -> gpui_kit::AnyElement {
        let h = hud_text(self.locale());
        let fg_muted = palette.text_tertiary;
        let is_visible = self.snapshot.is_panel_visible;
        div()
            .id(("hud-card-thumb-box", ix))
            .test_support()
            .w_full()
            .h(px(80.))
            .rounded(px(8.))
            .border_1()
            .border_color(palette.hairline)
            .bg(palette.input_bg)
            .overflow_hidden()
            .when(is_visible, |box_el| {
                box_el.child(
                    img(PathBuf::from(thumb_path))
                        .image_cache(&self.image_cache)
                        .id(("hud-card-thumb-img", ix))
                        .size_full()
                        .rounded(px(8.))
                        .object_fit(ObjectFit::Cover)
                        .with_loading(move || {
                            div()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(12.))
                                .text_color(fg_muted)
                                .child(h.overlay_loading_img)
                                .into_any_element()
                        })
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
                        }),
                )
            })
            .into_any_element()
    }

    /// Full-window in-place QuickNoteOverlay 1:1 matching `QuickNoteOverlay.jsx`.
    pub(crate) fn render_quick_note_overlay(
        &self,
        modal: &QuickNoteModal,
        corner_r: f32,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let h = hud_text(self.locale());
        let (card_bg, card_fg, card_muted) = modal.theme.resolve(palette.is_dark, self.glass_opacity);
        let has_content = !modal.textarea.read(cx).value().trim().is_empty();
        let circle_bg = palette.quick_note_circle_bg();
        let header_title = if modal.editing_item_id.is_some() {
            h.title_edit_raw
        } else {
            h.title_quick_note_fav
        };
        let circle_btn = |id: &'static str, icon: &'static str| {
            div()
                .id(id)
                .test_support()
                .w(px(28.))
                .h(px(28.))
                .rounded(px(99.))
                .bg(circle_bg)
                .border_1()
                .border_color(palette.input_border)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(lucide_icon(icon, 13.5, card_muted))
        };

        v_flex()
            .id("hud-quick-note-modal")
            .key_context(HUD_QUICK_NOTE_CONTEXT)
            .test_support()
            .occlude()
            .absolute()
            .inset_0()
            .size_full()
            .rounded(px(corner_r))
            .bg(card_bg)
            .text_color(card_fg)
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
                h_flex()
                    .w_full()
                    .h(px(44.))
                    .px(px(14.))
                    .items_center()
                    .justify_between()
                    .child(div().text_size(px(12.)).font_medium().text_color(card_muted).child(header_title))
                    .child(div().flex_1().h_full().window_control_area(WindowControlArea::Drag))
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(6.))
                            .when(modal.editing_item_id.is_none(), |row| {
                                row.child(
                                    circle_btn("btn-quick-note-palette", "palette")
                                        .tooltip(text_tooltip(h.tip_switch_note_color))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            if let Some(m) = this.quick_note_modal.as_mut() {
                                                m.color_panel_open = !m.color_panel_open;
                                                cx.notify();
                                            }
                                        })),
                                )
                            })
                            .child(
                                circle_btn("btn-quick-note-close", "x")
                                    .tooltip(text_tooltip(h.tip_close_esc))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.close_overlay(window, cx);
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .px(px(14.))
                    .py(px(4.))
                    .overflow_hidden()
                    .child(Textarea::new(&modal.textarea).appearance(false).bordered(false).h_full()),
            )
            .child(
                h_flex()
                    .w_full()
                    .h(px(46.))
                    .px(px(14.))
                    .items_center()
                    .justify_between()
                    .border_t_1()
                    .border_color(palette.hairline)
                    .child(div().text_size(px(10.5)).text_color(card_muted).child(h.quick_note_hint))
                    .child(
                        div()
                            .id("btn-quick-note-save")
                            .test_support()
                            .h(px(28.))
                            .px(px(16.))
                            .rounded(px(99.))
                            .bg(palette.accent)
                            .opacity(if has_content { 1.0 } else { 0.52 })
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(12.))
                            .font_medium()
                            .text_color(palette.text_on_accent)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.submit_quick_note_modal(window, cx);
                            }))
                            .child(h.btn_save),
                    ),
            )
            .when(modal.color_panel_open && modal.editing_item_id.is_none(), |overlay| {
                overlay.child(
                    h_flex()
                        .id("hud-quick-note-palette-panel")
                        .test_support()
                        .absolute()
                        .top(px(46.))
                        .right(px(48.))
                        .px(px(8.))
                        .py(px(7.))
                        .gap(px(7.))
                        .rounded(px(99.))
                        .bg(palette.drawer_bg)
                        .border_1()
                        .border_color(palette.input_border)
                        .shadow(palette.drawer_shadows())
                        .children(QuickNoteThemeId::ALL.into_iter().map(|theme_id| {
                            let is_active = modal.theme == theme_id;
                            let check_fg = palette.quick_note_check_fg(theme_id);
                            div()
                                .id(("quick-note-dot", theme_id as usize))
                                .test_support()
                                .w(px(20.))
                                .h(px(20.))
                                .rounded(px(99.))
                                .bg(theme_id.swatch(palette.is_dark))
                                .border_1()
                                .border_color(if is_active { palette.accent } else { palette.hairline })
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.last_quick_note_theme = theme_id;
                                    let bg_str = theme_id.id().to_string();
                                    this.presenter.update_ui_prefs_async(move |prefs| {
                                        prefs.quick_note_bg = Some(bg_str);
                                    });
                                    if let Some(m) = this.quick_note_modal.as_mut() {
                                        m.theme = theme_id;
                                        m.color_panel_open = false;
                                    }
                                    cx.notify();
                                }))
                                .when(is_active, |dot| dot.child(lucide_icon("check", 11.0, check_fg)))
                        })),
                )
            })
            .with_animation(
                "hud-quick-note-anim",
                Animation::new(std::time::Duration::from_millis(crate::theme::ANIM_FAST_MS)).with_easing(ease_out_quint()),
                |el, d| el.opacity(0.35 + 0.65 * d),
            )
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
                .text_size(px(10.5))
                .font_medium()
                .text_color(palette.date_divider_fg())
                .child(qollect_presenter::timeline_bucket_label(locale, bucket)),
        )
        .child(div().flex_1().h(px(1.)).bg(palette.hairline))
        .into_any_element()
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
    let spans = qollect_presenter::split_search_highlight_spans(text, query);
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
            .child(text.to_string())
            .into_any_element();
    }
    let mut marked_first = false;
    let hi_bg = palette.search_highlight_bg();
    let accent = palette.accent;
    h_flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .overflow_hidden()
        .when(multi_line, |d| d.max_h(px(36.)).line_height(px(18.)))
        .text_size(px(body_px))
        .when(is_code, |d| d.font_family(cx.theme().mono_font_family.clone()))
        .text_color(palette.text_primary)
        .children(spans.into_iter().map(|(seg, hit)| {
            if hit {
                let base = div()
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .rounded(px(3.))
                    .px(px(1.5))
                    .bg(hi_bg)
                    .text_color(accent)
                    .font_medium()
                    .child(seg.to_string());
                if !marked_first {
                    marked_first = true;
                    base.id(("card-search-hit", ix)).test_support().into_any_element()
                } else {
                    base.into_any_element()
                }
            } else {
                div().flex_shrink_0().whitespace_nowrap().child(seg.to_string()).into_any_element()
            }
        }))
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_rich_card_body(
    ix: usize,
    card: &CardViewModel,
    fallback: &str,
    highlight_query: &str,
    body_px: f32,
    locale: Locale,
    palette: &MacHudPalette,
    cx: &App,
) -> gpui_kit::AnyElement {
    let has_query = !highlight_query.trim().is_empty();
    if let Some(ref link) = card.link_summary {
        let primary = card.ai_title.as_deref().unwrap_or(&link.domain).to_string();
        let sub = if card.ai_title.is_some() {
            format!("{}{}", link.domain, link.path)
        } else {
            link.path.clone()
        };
        let primary_el = if has_query && qollect_presenter::split_search_highlight_spans(&primary, highlight_query).iter().any(|(_, h)| *h) {
            render_highlighted_text(ix, &primary, highlight_query, body_px, false, false, palette, cx)
        } else {
            div().flex_shrink_0().max_w(px(160.)).truncate().text_size(px(body_px)).font_medium().text_color(palette.text_primary).child(primary).into_any_element()
        };
        return h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap(px(5.))
            .overflow_hidden()
            .child(primary_el)
            .when(!sub.is_empty(), |r| r.child(div().flex_1().min_w_0().truncate().text_size(px((body_px - 1.0).max(10.5))).text_color(palette.text_tertiary).child(sub)))
            .into_any_element();
    }
    if let Some(ref f) = card.file_summary {
        let icon = qollect_presenter::file_icon_for_ext(f.primary_ext.as_deref(), f.primary_is_dir);
        let name_el = if has_query {
            render_highlighted_text(ix, &f.primary_name, highlight_query, body_px, false, false, palette, cx)
        } else {
            div().flex_1().min_w_0().truncate().text_size(px(body_px)).text_color(palette.text_primary).child(f.primary_name.clone()).into_any_element()
        };
        return h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap(px(6.))
            .overflow_hidden()
            .child(lucide_icon(icon, 13.0, palette.accent))
            .child(name_el)
            .when_some(f.primary_ext.clone(), |r, ext| {
                r.child(div().flex_shrink_0().px(px(4.5)).py(px(0.5)).rounded(px(99.)).bg(palette.chip_bg).text_size(px(10.5)).text_color(palette.text_tertiary).child(ext))
            })
            .when(f.total_count > 1, |r| {
                r.child(div().flex_shrink_0().px(px(5.)).py(px(0.5)).rounded(px(99.)).bg(palette.accent_soft_bg).text_size(px(10.5)).text_color(palette.accent).child(format!("+{}", f.total_count - 1)))
            })
            .into_any_element();
    }
    let is_code = card.code_language.is_some();
    let text_el = if fallback.is_empty() {
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_size(px(body_px))
            .when(is_code, |d| d.font_family(cx.theme().mono_font_family.clone()))
            .text_color(palette.text_tertiary)
            .child(hud_text(locale).placeholder_blank_record.to_string())
            .into_any_element()
    } else {
        render_highlighted_text(ix, fallback, highlight_query, body_px, is_code, false, palette, cx)
    };
    h_flex()
        .w_full()
        .min_w_0()
        .items_center()
        .gap(px(6.))
        .overflow_hidden()
        .when_some(card.color_swatch.as_ref(), |row, swatch| row.child(render_swatch_chip(swatch, cx)))
        .child(text_el)
        .when_some(card.code_language.clone(), |r, lang| {
            r.child(div().flex_shrink_0().px(px(4.5)).py(px(0.5)).rounded(px(99.)).bg(palette.chip_bg).text_size(px(10.5)).text_color(palette.text_tertiary).child(lang.to_uppercase()))
        })
        .into_any_element()
}

pub(crate) fn swatch_to_hsla(s: &ColorSwatch) -> Hsla {
    rgba(((s.r as u32) << 24) | ((s.g as u32) << 16) | ((s.b as u32) << 8) | (s.a as u32)).into()
}

pub(crate) fn render_swatch_chip(swatch: &ColorSwatch, cx: &App) -> impl IntoElement {
    div()
        .w(px(13.))
        .h(px(13.))
        .rounded(px(99.))
        .border_1()
        .border_color(cx.theme().border)
        .bg(swatch_to_hsla(swatch))
}

/// Lightweight `?` / `F1` shortcut cheatsheet overlay (~45 LOC).
pub(crate) fn render_shortcut_help_overlay(
    locale: Locale,
    corner_r: f32,
    palette: &MacHudPalette,
    cx: &mut Context<QollectHudView>,
) -> impl IntoElement {
    let rows = qollect_presenter::i18n::hud::shortcut_help_rows(locale);
    div()
        .id("hud-shortcut-help-backdrop")
        .test_support()
        .key_context(HUD_QUICK_NOTE_CONTEXT)
        .occlude()
        .absolute()
        .inset_0()
        .size_full()
        .rounded(px(corner_r))
        .bg(palette.modal_scrim())
        .flex()
        .items_center()
        .justify_center()
        .px(px(14.))
        .on_action(cx.listener(|t, _: &HudSmartEscape, w, cx| {
            cx.stop_propagation();
            t.shortcut_help_open = false;
            t.focus_root(w, cx);
            cx.notify();
        }))
        .on_mouse_down(MouseButton::Left, cx.listener(|t, _, w, cx| {
            cx.stop_propagation();
            t.shortcut_help_open = false;
            t.focus_root(w, cx);
            cx.notify();
        }))
        .child(
            v_flex()
                .w_full()
                .max_w(px(330.))
                .p(px(12.))
                .gap(px(5.))
                .rounded(px(12.))
                .bg(palette.drawer_bg)
                .border_1()
                .border_color(palette.input_border)
                .shadow(palette.drawer_shadows())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    h_flex()
                        .w_full()
                        .pb(px(3.))
                        .justify_between()
                        .items_center()
                        .child(
                            h_flex()
                                .gap(px(6.))
                                .items_center()
                                .child(lucide_icon("keyboard", 13.5, palette.accent))
                                .child(div().text_size(px(12.5)).font_medium().text_color(palette.text_primary).child(hud_text(locale).title_shortcut_help)),
                        )
                        .child(
                            div()
                                .id("btn-shortcut-help-close")
                                .w(px(22.))
                                .h(px(22.))
                                .rounded(px(99.))
                                .bg(palette.chip_bg)
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .on_click(cx.listener(|t, _, w, cx| {
                                    t.shortcut_help_open = false;
                                    t.focus_root(w, cx);
                                    cx.notify();
                                }))
                                .child(lucide_icon("x", 11.5, palette.text_secondary)),
                        ),
                )
                .children(rows.into_iter().map(|(k, desc)| {
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .py(px(1.5))
                        .gap(px(8.))
                        .child(div().text_size(px(11.)).text_color(palette.text_secondary).child(desc))
                        .child(
                            Kbd::label(k)
                                .flex_shrink_0()
                                .text_size(px(10.5))
                                .bg(palette.chip_bg)
                                .border_color(palette.input_border)
                                .text_color(palette.text_primary),
                        )
                }))
                .with_animation(
                    "hud-shortcut-help-anim",
                    Animation::new(std::time::Duration::from_millis(crate::theme::ANIM_FAST_MS)).with_easing(ease_out_quint()),
                    |el, d| el.opacity(0.35 + 0.65 * d).mt(px((1.0 - d) * 6.0)),
                ),
        )
}
