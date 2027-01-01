//! Minimalist icon-first bottom MultiSelectBar for batch merge-paste, FIFO/LIFO queue, favorite, note, tagging, and delete.

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, MouseButton, TestSupportExt as _, Window, div, px};
use qollect_presenter::{Locale, PasteQueueMode, hud_text};

use crate::theme::{MacHudPalette, RADIUS_PILL, RADIUS_SM, TEXT_CONTROL, TEXT_MICRO, lucide_icon, spx, text_tooltip};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MultiSelectBarEvent {
    PasteNextInQueue,
    MergePaste,
    MergeAsNote,
    CycleQueue,
    BatchFavorite,
    BatchTag,
    BatchDelete,
    ClearSelection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BtnTone { Neutral, Primary, Active, Danger }

pub fn render_multi_select_bar<V: 'static, F>(
    selected_count: usize,
    queue_mode: PasteQueueMode,
    delete_armed: bool,
    locale: Locale,
    corner_r: f32,
    palette: &MacHudPalette,
    cx: &mut Context<V>,
    on_event: F,
) -> AnyElement
where
    F: Fn(&mut V, MultiSelectBarEvent, &mut Window, &mut Context<V>) + Clone + 'static,
{
    let h = hud_text(locale);
    let q_badge = match queue_mode {
        PasteQueueMode::Off => None,
        PasteQueueMode::Fifo => Some("F"),
        PasteQueueMode::Lifo => Some("L"),
    };
    let q_tip = qollect_presenter::i18n::hud::queue_tooltip(locale, queue_mode);
    let btn = |id: &'static str, icon: &'static str, tip: &'static str, badge: Option<&'static str>, tone: BtnTone, ev: MultiSelectBarEvent, cb: F, cx: &mut Context<V>| -> AnyElement {
        let (bg, fg, hover_bg) = match tone {
            BtnTone::Danger => (palette.danger_hover_bg, palette.danger_fg, None),
            BtnTone::Primary => (palette.accent, palette.text_on_accent, None),
            BtnTone::Active => (palette.accent_soft_bg, palette.accent, Some(palette.accent_soft_hover_bg())),
            BtnTone::Neutral => (palette.chip_bg, palette.text_primary, Some(palette.hover_pill_bg)),
        };
        h_flex().id(id).test_support().h(spx(24.)).px(spx(if badge.is_some() { 7. } else { 6. })).gap(spx(3.)).items_center().justify_center()
            .rounded(spx(RADIUS_SM)).bg(bg).cursor_pointer().tooltip(text_tooltip(tip))
            .hover(move |s| if let Some(hbg) = hover_bg { s.bg(hbg) } else { s.opacity(0.86) })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |v, _, w, cx| { cx.stop_propagation(); cb(v, ev, w, cx); }))
            .child(lucide_icon(icon, 12.5, fg))
            .when_some(badge, |r, b| r.child(div().text_size(spx(TEXT_MICRO)).font_medium().text_color(fg).child(b)))
            .into_any_element()
    };

    let queue_on = queue_mode != PasteQueueMode::Off;
    let q_tone = if queue_on { BtnTone::Active } else { BtnTone::Neutral };
    h_flex().id("hud-multi-select-bar").occlude().w_full().px(spx(10.)).py(spx(6.)).gap(spx(6.)).items_center().justify_between()
        .rounded_b(px(corner_r))
        .bg(palette.drawer_bg).border_t_1().border_color(palette.input_border)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            h_flex().items_center().gap(spx(4.))
                .child(div().min_w(spx(22.)).h(spx(22.)).px(spx(6.)).rounded(spx(RADIUS_PILL)).bg(palette.accent_soft_bg)
                    .flex().items_center().justify_center().text_size(spx(TEXT_CONTROL)).font_medium().text_color(palette.accent)
                    .child(selected_count.to_string()))
                .when(queue_on, |row| {
                    row.child(btn("btn-ms-paste-next", "clipboard-paste", h.ms_paste_next, Some("#1"), BtnTone::Primary, MultiSelectBarEvent::PasteNextInQueue, on_event.clone(), cx))
                })
                .child(btn("btn-ms-merge", "copy", h.ms_merge_paste, None, if queue_on { BtnTone::Neutral } else { BtnTone::Primary }, MultiSelectBarEvent::MergePaste, on_event.clone(), cx))
                .child(btn("btn-ms-note", "square-pen", h.ms_merge_note, None, BtnTone::Neutral, MultiSelectBarEvent::MergeAsNote, on_event.clone(), cx))
                .child(btn("btn-ms-queue", "list-ordered", q_tip, q_badge, q_tone, MultiSelectBarEvent::CycleQueue, on_event.clone(), cx)),
        )
        .child(
            h_flex().items_center().gap(spx(4.))
                .child(btn("btn-ms-fav", "star", h.ms_batch_fav, None, BtnTone::Neutral, MultiSelectBarEvent::BatchFavorite, on_event.clone(), cx))
                .child(btn("btn-ms-tag", "tag", h.ms_batch_tag, None, BtnTone::Neutral, MultiSelectBarEvent::BatchTag, on_event.clone(), cx))
                .child(btn("btn-ms-delete", if delete_armed { "check" } else { "trash" }, if delete_armed { h.ms_batch_del_confirm } else { h.ms_batch_del }, None, BtnTone::Danger, MultiSelectBarEvent::BatchDelete, on_event.clone(), cx))
                .child(btn("btn-ms-clear", "x", h.ms_clear_sel, None, BtnTone::Neutral, MultiSelectBarEvent::ClearSelection, on_event, cx)),
        )
        .into_any_element()
}
