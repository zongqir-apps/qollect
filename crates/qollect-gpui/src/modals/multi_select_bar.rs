//! Minimalist icon-first bottom MultiSelectBar for batch merge-paste, FIFO/LIFO queue, favorite, note, tagging, and delete.

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, MouseButton, Window, div, px};
use qollect_presenter::PasteQueueMode;

use crate::theme::{MacHudPalette, lucide_icon, text_tooltip};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MultiSelectBarEvent {
    MergePaste,
    MergeAsNote,
    CycleQueue,
    BatchFavorite,
    BatchTag,
    BatchDelete,
    ClearSelection,
}

pub fn render_multi_select_bar<V: 'static, F>(
    selected_count: usize,
    queue_mode: PasteQueueMode,
    delete_armed: bool,
    corner_r: f32,
    palette: &MacHudPalette,
    cx: &mut Context<V>,
    on_event: F,
) -> AnyElement
where
    F: Fn(&mut V, MultiSelectBarEvent, &mut Window, &mut Context<V>) + Clone + 'static,
{
    let (q_badge, q_tip) = match queue_mode {
        PasteQueueMode::Off => (None, "开启粘贴队列 (Alt+Q)"),
        PasteQueueMode::Fifo => (Some("F"), "粘贴队列：先进先出 (Alt+Q 切换)"),
        PasteQueueMode::Lifo => (Some("L"), "粘贴队列：后进先出 (Alt+Q 切换)"),
    };
    let btn = |id: &'static str, icon: &'static str, tip: &'static str, badge: Option<&'static str>, primary: bool, danger: bool, ev: MultiSelectBarEvent, cb: F, cx: &mut Context<V>| -> AnyElement {
        let (bg, fg) = if danger { (palette.danger_hover_bg, palette.danger_fg) }
            else if primary { (palette.accent, palette.text_on_accent) }
            else { (palette.chip_bg, palette.text_primary) };
        h_flex().id(id).h(px(24.)).px(px(if badge.is_some() { 7. } else { 6. })).gap(px(3.)).items_center().justify_center()
            .rounded(px(6.)).bg(bg).cursor_pointer().tooltip(text_tooltip(tip))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |v, _, w, cx| { cx.stop_propagation(); cb(v, ev, w, cx); }))
            .child(lucide_icon(icon, 12.5, fg))
            .when_some(badge, |r, b| r.child(div().text_size(px(10.5)).font_semibold().text_color(fg).child(b)))
            .into_any_element()
    };

    h_flex().id("hud-multi-select-bar").occlude().w_full().px(px(10.)).py(px(6.)).gap(px(6.)).items_center().justify_between()
        .rounded_b(px(corner_r))
        .bg(palette.drawer_bg).border_t_1().border_color(palette.input_border)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            h_flex().items_center().gap(px(4.))
                .child(div().min_w(px(22.)).h(px(22.)).px(px(6.)).rounded(px(99.)).bg(palette.accent_soft_bg)
                    .flex().items_center().justify_center().text_size(px(12.)).font_semibold().text_color(palette.accent)
                    .child(selected_count.to_string()))
                .child(btn("btn-ms-merge", "copy", "合并复制所选内容 (Ctrl+C)", None, true, false, MultiSelectBarEvent::MergePaste, on_event.clone(), cx))
                .child(btn("btn-ms-note", "square-pen", "合并存为一条收藏笔记", None, false, false, MultiSelectBarEvent::MergeAsNote, on_event.clone(), cx))
                .child(btn("btn-ms-queue", "list-ordered", q_tip, q_badge, queue_mode != PasteQueueMode::Off, false, MultiSelectBarEvent::CycleQueue, on_event.clone(), cx)),
        )
        .child(
            h_flex().items_center().gap(px(4.))
                .child(btn("btn-ms-fav", "star", "批量收藏", None, false, false, MultiSelectBarEvent::BatchFavorite, on_event.clone(), cx))
                .child(btn("btn-ms-tag", "tag", "批量追加标签 (T)", None, false, false, MultiSelectBarEvent::BatchTag, on_event.clone(), cx))
                .child(btn("btn-ms-delete", if delete_armed { "check" } else { "trash" }, if delete_armed { "再点确认批量删除" } else { "批量删除 (Del)" }, None, false, true, MultiSelectBarEvent::BatchDelete, on_event.clone(), cx))
                .child(btn("btn-ms-clear", "x", "取消多选 (Esc)", None, false, false, MultiSelectBarEvent::ClearSelection, on_event, cx)),
        )
        .into_any_element()
}
