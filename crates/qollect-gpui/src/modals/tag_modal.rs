//! Tag Picker modal (pill add/remove, frequent tag picker, AI tag promotion)
//! and searchable Tag Filter panel with counts & AND/OR toggle.

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{Sizable as _, h_flex, input::{Input, InputEvent, InputState}, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::TestSupportExt as _;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, Context, Entity, Subscription, Window,
    div, ease_out_quint, px,
};
use qollect_presenter::{Locale, TagFacet, hud_text};

use crate::keymap::{HUD_TAG_FILTER_CONTEXT, HudSaveQuickNote, HudSmartEscape};
use crate::modals::{
    field_input_box, modal_backdrop, modal_card, modal_card_max_height, modal_close_btn,
    modal_header,
};
use crate::theme::{MacHudPalette, RADIUS_PILL, RADIUS_SM, TEXT_CONTROL, TEXT_MICRO, lucide_icon, rect_action_btn, spx, text_tooltip};

/// Split raw DB tag (`"AI:沟通技巧"` or `"工作"`) into `(clean_label, is_ai)`.
pub fn parse_display_tag(raw: &str) -> (&str, bool) {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("AI:").or_else(|| trimmed.strip_prefix("ai:")).or_else(|| trimmed.strip_prefix("Ai:")) {
        (rest.trim(), true)
    } else {
        (trimmed, false)
    }
}

pub struct TagPickerState {
    pub item_ids: Vec<String>,
    pub is_batch_mode: bool,
    pub selected_tags: Vec<String>,
    pub ai_candidates: Vec<String>,
    pub input: Entity<InputState>,
    _sub: Subscription,
}

impl TagPickerState {
    pub fn new<V: 'static>(
        item_ids: Vec<String>,
        raw_existing_tags: &[String],
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<V>,
        on_enter: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        let is_batch_mode = item_ids.len() > 1;
        let (mut selected_tags, mut ai_candidates) = (Vec::new(), Vec::new());
        if !is_batch_mode {
            for raw in raw_existing_tags {
                let (label, is_ai) = parse_display_tag(raw);
                if label.is_empty() { continue; }
                if is_ai {
                    if !ai_candidates.iter().any(|t: &String| t.eq_ignore_ascii_case(label)) { ai_candidates.push(label.to_string()); }
                } else if !selected_tags.iter().any(|t: &String| t.eq_ignore_ascii_case(label)) {
                    selected_tags.push(label.to_string());
                }
            }
            ai_candidates.retain(|ai| !selected_tags.iter().any(|u| u.eq_ignore_ascii_case(ai)));
        }
        let h = hud_text(locale);
        let ph = if is_batch_mode { h.ph_tag_batch } else { h.ph_tag_single };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(ph));
        let sub = cx.subscribe_in(&input, window, move |view, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => on_enter(view, window, cx),
            _ => {}
        });
        input.update(cx, |i, cx| i.focus(window, cx));
        Self { item_ids, is_batch_mode, selected_tags, ai_candidates, input, _sub: sub }
    }

    pub fn add_draft_tokens(&mut self, window: &mut Window, cx: &mut gpui_kit::App) -> bool {
        let raw = self.input.read(cx).value().to_string();
        let mut added = false;
        for part in raw.split([',', '，', ';', '；']) {
            let clean = part.trim().trim_start_matches('#').trim();
            if !clean.is_empty() && !self.selected_tags.iter().any(|t| t.eq_ignore_ascii_case(clean)) {
                self.selected_tags.push(clean.to_string());
                self.ai_candidates.retain(|a| !a.eq_ignore_ascii_case(clean));
                added = true;
            }
        }
        if !raw.is_empty() { self.input.update(cx, |i, cx| i.set_value("", window, cx)); }
        added
    }

    pub fn toggle_tag(&mut self, tag: &str) {
        if let Some(pos) = self.selected_tags.iter().position(|t| t.eq_ignore_ascii_case(tag)) {
            self.selected_tags.remove(pos);
        } else {
            self.selected_tags.push(tag.to_string());
            self.ai_candidates.retain(|a| !a.eq_ignore_ascii_case(tag));
        }
    }

    pub fn build_final_tags(&self, cx: &gpui_kit::App) -> Vec<String> {
        let mut out = self.selected_tags.clone();
        for part in self.input.read(cx).value().split([',', '，', ';', '；']) {
            let clean = part.trim().trim_start_matches('#').trim();
            if !clean.is_empty() && !out.iter().any(|t| t.eq_ignore_ascii_case(clean)) { out.push(clean.to_string()); }
        }
        for ai in &self.ai_candidates {
            if !out.iter().any(|t| t.eq_ignore_ascii_case(ai)) { out.push(format!("AI:{ai}")); }
        }
        out
    }
}

#[derive(Debug, Clone)]
pub enum TagPickerEvent { Close, ToggleTag(String), PromoteAiTag(String), TriggerAiAutoTag, Save }

#[derive(Debug, Clone)]
pub enum TagFilterEvent { ToggleTag(String), ToggleMatchMode, ClearTags }

#[allow(clippy::too_many_arguments)]
pub fn render_tag_picker_modal<V: 'static, F>(
    picker: &TagPickerState, facets: &[TagFacet], locale: Locale, corner_r: f32, palette: &MacHudPalette, window: &Window, cx: &mut Context<V>, on_event: F,
) -> AnyElement
where
    F: Fn(&mut V, TagPickerEvent, &mut Window, &mut Context<V>) + Clone + 'static,
{
    let h = hud_text(locale);
    let q = picker.input.read(cx).value().trim().to_lowercase();
    let can_ai = !picker.is_batch_mode;
    let title = if picker.is_batch_mode { qollect_presenter::i18n::hud::batch_tag_title(locale, picker.item_ids.len()) } else { h.tag_title_single.to_string() };
    let suggested_cap = if q.is_empty() { 16 } else { 36 };
    let suggested: Vec<&TagFacet> = facets
        .iter()
        .filter(|f| !f.is_ai_only && (q.is_empty() || f.tag.to_lowercase().contains(&q)))
        .take(suggested_cap)
        .collect();
    let (on_bg, on_esc, on_ctrl_enter, on_x, on_ai, on_save) = (on_event.clone(), on_event.clone(), on_event.clone(), on_event.clone(), on_event.clone(), on_event.clone());
    let close_btn = modal_close_btn("btn-overlay-cancel", Some(h.tip_close_esc), palette)
        .on_click(cx.listener(move |v, _, w, cx| { cx.stop_propagation(); on_x(v, TagPickerEvent::Close, w, cx); }));

    modal_backdrop("hud-quick-overlay", corner_r, palette)
        .on_action(cx.listener(move |v, _: &HudSmartEscape, w, cx| { cx.stop_propagation(); on_esc(v, TagPickerEvent::Close, w, cx); }))
        .on_action(cx.listener(move |v, _: &HudSaveQuickNote, w, cx| { cx.stop_propagation(); on_ctrl_enter(v, TagPickerEvent::Save, w, cx); }))
        .on_click(cx.listener(move |v, _, w, cx| { cx.stop_propagation(); on_bg(v, TagPickerEvent::Close, w, cx); }))
        .child(
            modal_card("hud-tag-modal-card", 330.0, palette)
                .max_h(px(modal_card_max_height(window)))
                .overflow_y_scroll()
                .child(modal_header("tag", title, close_btn, palette))
                .when(!picker.selected_tags.is_empty(), |col| {
                    col.child(h_flex().w_full().flex_wrap().gap(spx(4.)).children(picker.selected_tags.iter().enumerate().map(|(ix, t)| {
                        let (rem, cb) = (t.clone(), on_event.clone());
                        h_flex().id(("tag-picked", ix)).px(spx(7.)).py(spx(2.)).gap(spx(3.)).items_center().rounded(spx(RADIUS_PILL))
                            .bg(palette.accent_soft_bg).text_size(spx(TEXT_CONTROL)).text_color(palette.accent).cursor_pointer()
                            .on_click(cx.listener(move |v, _, w, cx| { cx.stop_propagation(); cb(v, TagPickerEvent::ToggleTag(rem.clone()), w, cx); }))
                            .child(t.clone()).child(lucide_icon("x", 9.5, palette.accent))
                    })))
                })
                .child(field_input_box(&picker.input, "hud-overlay-input", Some(h.tag_title_single), palette))
                .when(!picker.ai_candidates.is_empty(), |col| {
                    col.child(h_flex().w_full().flex_wrap().items_center().gap(spx(4.)).child(lucide_icon("sparkles", 11.0, palette.accent))
                        .children(picker.ai_candidates.iter().enumerate().map(|(ix, ai)| {
                            let (p, cb) = (ai.clone(), on_event.clone());
                            h_flex().id(("tag-ai-cand", ix)).px(spx(7.)).py(spx(2.)).gap(spx(3.)).items_center().rounded(spx(RADIUS_PILL))
                                .bg(palette.input_bg).border_1().border_color(palette.hairline).text_size(spx(TEXT_MICRO)).text_color(palette.text_secondary).cursor_pointer()
                                .on_click(cx.listener(move |v, _, w, cx| { cx.stop_propagation(); cb(v, TagPickerEvent::PromoteAiTag(p.clone()), w, cx); }))
                                .child(lucide_icon("sparkles", 9.0, palette.text_tertiary)).child(ai.clone())
                        })))
                })
                .when(!suggested.is_empty(), |col| {
                    col.child(h_flex().id("tag-picker-suggest-scroll").w_full().max_h(spx(108.)).overflow_y_scroll().flex_wrap().gap(spx(4.)).children(suggested.into_iter().enumerate().map(|(ix, f)| {
                        let active = picker.selected_tags.iter().any(|t| t.eq_ignore_ascii_case(&f.tag));
                        let (tv, cb) = (f.tag.clone(), on_event.clone());
                        h_flex().id(("tag-suggest", ix)).px(spx(7.)).py(spx(2.)).gap(spx(3.)).items_center().rounded(spx(RADIUS_PILL))
                            .bg(if active { palette.accent_soft_bg } else { palette.chip_bg })
                            .text_size(spx(TEXT_MICRO)).text_color(if active { palette.accent } else { palette.text_secondary }).cursor_pointer()
                            .on_click(cx.listener(move |v, _, w, cx| { cx.stop_propagation(); cb(v, TagPickerEvent::ToggleTag(tv.clone()), w, cx); }))
                            .when(f.is_ai_only, |r| r.child(lucide_icon("sparkles", 9.0, palette.text_tertiary)))
                            .child(f.tag.clone()).child(div().text_size(spx(TEXT_MICRO)).text_color(palette.text_tertiary).child(f.count.to_string()))
                    })))
                })
                .child(
                    h_flex().w_full().items_center().justify_between().pt(spx(2.))
                        .child(div().when(can_ai, |w| w.child(
                            div().id("btn-tag-ai-gen").w(spx(26.)).h(spx(26.)).rounded(spx(RADIUS_SM)).flex().items_center().justify_center().cursor_pointer()
                                .tooltip(text_tooltip(h.tip_tag_ai_gen))
                                .hover(|s| s.bg(palette.hover_pill_bg))
                                .on_click(cx.listener(move |v, _, w, cx| { cx.stop_propagation(); on_ai(v, TagPickerEvent::TriggerAiAutoTag, w, cx); }))
                                .child(lucide_icon("sparkles", 13.0, palette.icon_muted)),
                        )))
                        .child(rect_action_btn("btn-overlay-save", h.btn_save, true, palette).h(spx(26.)).px(spx(12.))
                            .on_click(cx.listener(move |v, _, w, cx| { cx.stop_propagation(); on_save(v, TagPickerEvent::Save, w, cx); }))),
                )
                .with_animation(
                    "hud-tag-card-anim",
                    Animation::new(crate::theme::anim_duration(crate::theme::ANIM_FAST_MS)).with_easing(ease_out_quint()),
                    |el, d| el.opacity(0.35 + 0.65 * d).mt(spx((1.0 - d) * 6.0)),
                ),
        )
        .into_any_element()
}

pub fn render_tag_filter_panel<V: 'static, F>(
    facets: &[TagFacet], selected_tags: &[String], tag_match_all: bool, search: (&Entity<InputState>, bool),
    locale: Locale, palette: &MacHudPalette, cx: &mut Context<V>, on_event: F,
) -> AnyElement
where
    F: Fn(&mut V, TagFilterEvent, &mut Window, &mut Context<V>) + Clone + 'static,
{
    let h = hud_text(locale);
    let (search_input, search_focused) = search;
    let q = search_input.read(cx).value().trim().to_lowercase();
    let search_active = search_focused || !q.is_empty();
    let visible_cap = if q.is_empty() { 16 } else { 32 };
    let visible: Vec<&TagFacet> = facets
        .iter()
        .filter(|f| !f.is_ai_only && (q.is_empty() || f.tag.to_lowercase().contains(&q)))
        .take(visible_cap)
        .collect();
    let (on_mode, on_clear) = (on_event.clone(), on_event.clone());

    v_flex().id("hud-tag-filter-panel").key_context(HUD_TAG_FILTER_CONTEXT).w_full().px(spx(12.)).pb(spx(7.)).gap(spx(5.))
        .child(
            h_flex().w_full().items_center().gap(spx(5.))
                .child(h_flex().flex_1().min_w_0().h(spx(24.)).px(spx(7.)).gap(spx(4.)).items_center().rounded(spx(RADIUS_SM)).bg(palette.search_well_bg(search_active)).border_1().border_color(palette.search_well_border(search_active))
                    .child(lucide_icon("search", 10.5, if search_active { palette.accent } else { palette.icon_muted }))
                    .child(Input::new(search_input).id("hud-tag-filter-search").appearance(false).bordered(false).xsmall().w_full()))
                .child(div().id("btn-tag-match-mode").h(spx(24.)).px(spx(6.)).rounded(spx(RADIUS_SM))
                    .tooltip(text_tooltip(if tag_match_all { h.tip_tag_match_and } else { h.tip_tag_match_or }))
                    .bg(if tag_match_all { palette.accent_soft_bg } else { palette.chip_bg })
                    .text_size(spx(TEXT_MICRO)).font_medium().text_color(if tag_match_all { palette.accent } else { palette.text_secondary })
                    .flex().items_center().justify_center().cursor_pointer()
                    .on_click(cx.listener(move |v, _, w, cx| on_mode(v, TagFilterEvent::ToggleMatchMode, w, cx)))
                    .child(if tag_match_all { "AND" } else { "OR" }))
                .when(!selected_tags.is_empty(), |r| r.child(
                    div().id("btn-tag-clear-all").w(spx(24.)).h(spx(24.)).rounded(spx(RADIUS_SM)).bg(palette.chip_bg).flex().items_center().justify_center().cursor_pointer()
                        .tooltip(text_tooltip(h.tip_tag_clear))
                        .on_click(cx.listener(move |v, _, w, cx| on_clear(v, TagFilterEvent::ClearTags, w, cx)))
                        .child(lucide_icon("x", 11.0, palette.text_secondary)),
                )),
        )
        .child(
            if visible.is_empty() {
                div().id("hud-tag-filter-empty").w_full().py(spx(6.)).text_size(spx(TEXT_MICRO)).text_color(palette.text_tertiary)
                    .child(h.empty_tag_filter_hint)
                    .into_any_element()
            } else {
                h_flex().id("hud-tag-filter-scroll").w_full().max_h(spx(92.)).overflow_y_scroll().flex_wrap().items_center().gap(spx(4.))
                    .children(visible.into_iter().enumerate().map(|(ix, f)| {
                        let selected = selected_tags.iter().any(|t| t.eq_ignore_ascii_case(&f.tag));
                        let (ts, cb) = (f.tag.clone(), on_event.clone());
                        h_flex().id(("filter-tag", ix)).test_support().px(spx(7.)).py(spx(2.)).gap(spx(3.)).items_center().rounded(spx(RADIUS_PILL))
                            .bg(if selected { palette.accent_soft_bg } else { palette.chip_bg })
                            .border_1().border_color(if selected { palette.accent_focus_border() } else { palette.hairline })
                            .text_size(spx(TEXT_MICRO)).text_color(if selected { palette.accent } else { palette.text_secondary }).cursor_pointer()
                            .on_click(cx.listener(move |v, _, w, cx| cb(v, TagFilterEvent::ToggleTag(ts.clone()), w, cx)))
                            .when(f.is_ai_only, |r| r.child(lucide_icon("sparkles", 9.0, if selected { palette.accent } else { palette.text_tertiary })))
                            .child(f.tag.clone()).child(div().text_size(spx(TEXT_MICRO)).text_color(palette.text_tertiary).child(f.count.to_string()))
                    }))
                    .into_any_element()
            },
        )
        .into_any_element()
}
