//! Standalone right-click context menu module for History & Collection cards.
//! 3-group context menu (`Copy/Multi/QuickPaste`, `Tag/Note/Edit/QR Share/Reveal`, `Delete`)
//! with `.occlude()` backdrop isolation.

use std::sync::atomic::{AtomicU64, Ordering};

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, Context, MouseButton, MouseDownEvent, Pixels, Point,
    ScrollHandle, TestSupportExt as _, Window, div, ease_out_quint, px,
};
use qollect_presenter::{CardViewModel, Locale, TransformRuleId, email_text, hud_text};

use crate::theme::{ANIM_FAST_MS, MacHudPalette, RADIUS_LG, RADIUS_SM, TEXT_CONTROL, TEXT_MICRO, anim_duration, current_ui_scale, lucide_icon, scale_px, spx};

static CONTEXT_MENU_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone)]
pub struct CardContextMenuState {
    pub seq: u64,
    pub card_index: usize,
    pub item_id: String,
    pub item_type: String,
    pub snippet: String,
    pub is_selected: bool,
    pub is_collection_card: bool,
    pub has_rich_format: bool,
    pub transforms: Vec<(TransformRuleId, String)>,
    pub position: Point<Pixels>,
    pub selected_row: Option<usize>,
    pub scroll_handle: ScrollHandle,
}

impl CardContextMenuState {
    pub fn from_card(
        card_index: usize, card: &CardViewModel, is_selected: bool, is_collection_card: bool,
        transforms: Vec<(TransformRuleId, String)>, position: Point<Pixels>,
    ) -> Self {
        Self {
            seq: CONTEXT_MENU_SEQ.fetch_add(1, Ordering::Relaxed),
            card_index, item_id: card.id.to_string(), item_type: card.item_type.clone(),
            snippet: card.snippet.clone(), is_selected, is_collection_card,
            has_rich_format: card.has_rich_format, transforms, position,
            selected_row: None, scroll_handle: ScrollHandle::new(),
        }
    }

    pub fn scroll_to_row(&self, row_idx: usize) {
        self.scroll_handle.scroll_to_item(row_idx);
    }

    pub fn selectable_commands(&self, selected_count: usize) -> Vec<ContextMenuCommand> {
        use ContextMenuCommand as C;
        if selected_count >= 2 {
            return vec![C::MergeSelectedPaste, C::CycleQueueMode, C::BatchFavorite, C::EditTags, C::MergeAsNote, C::ClearSelection, C::Delete];
        }
        let mut cmds = vec![C::Copy, C::ToggleMultiSelect, C::QuickPaste];
        if self.has_rich_format { cmds.push(C::QuickPastePlain); }
        if self.is_collection_card && self.card_index > 0 { cmds.push(C::PinFavoriteToTop); }
        cmds.extend(self.transforms.iter().take(4).map(|(id, _)| C::ApplyTransform(*id)));
        cmds.extend([C::EditTags, C::EditNote]);
        if matches!(self.item_type.as_str(), "text" | "link" | "code") { cmds.push(C::EditContent); }
        cmds.extend([C::Share, C::SendEmail]);
        if matches!(self.item_type.as_str(), "link" | "file") { cmds.push(C::OpenTarget); }
        if matches!(self.item_type.as_str(), "image" | "file") { cmds.push(C::RevealInFolder); }
        cmds.push(C::Delete);
        cmds
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextMenuCommand {
    Copy, ToggleMultiSelect, QuickPaste, QuickPastePlain, PinFavoriteToTop, ApplyTransform(TransformRuleId),
    MergeSelectedPaste, CycleQueueMode, BatchFavorite, MergeAsNote, ClearSelection,
    EditTags, EditNote, EditContent,
    SendEmail, // [CORE MANDATORY FEATURE — DO NOT REMOVE]
    Share, OpenTarget, RevealInFolder, Delete,
}

/// Render an occluded floating right-click context menu clamped safely inside `window.viewport_size()`.
#[allow(clippy::too_many_arguments)]
pub fn render_card_context_menu<V: 'static, F, H>(
    menu: &CardContextMenuState, selected_count: usize, pending_delete_id: Option<&str>,
    locale: Locale, palette: &MacHudPalette, window: &Window, cx: &mut Context<V>,
    on_dismiss: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    on_hover_row: H,
    on_command: F,
) -> AnyElement
where
    F: Fn(&mut V, ContextMenuCommand, &CardContextMenuState, &mut Window, &mut Context<V>) + Clone + 'static,
    H: Fn(&mut V, Option<usize>, &mut Context<V>) + Clone + 'static,
{
    let (h, em) = (hud_text(locale), email_text(locale));
    let is_multi = selected_count >= 2;
    let is_text_like = matches!(menu.item_type.as_str(), "text" | "link" | "code");
    let can_open = matches!(menu.item_type.as_str(), "link" | "file");
    let can_reveal = matches!(menu.item_type.as_str(), "image" | "file");
    let vp = window.viewport_size();
    let scale = current_ui_scale();
    let compact_menu = (f32::from(vp.height) / scale) < 430.0;
    let base_row_h = if compact_menu { 25.0 } else { 29.0 };
    let base_menu_w = if compact_menu { 196.0 } else { 212.0 };
    let row_h_px = scale_px(base_row_h, scale);
    let menu_w_px = scale_px(base_menu_w, scale);
    let row_count = menu.selectable_commands(selected_count).len() as f32;
    let menu_h = (row_count * row_h_px + scale_px(26.0, scale)).min((f32::from(vp.height) - 16.0).max(150.0));
    let left = f32::from(menu.position.x).clamp(6.0, (f32::from(vp.width) - menu_w_px - 8.0).max(6.0));
    let top = f32::from(menu.position.y).clamp(6.0, (f32::from(vp.height) - menu_h - 8.0).max(6.0));
    let (sc_copy, sc_tag, sc_multi, sc_queue, sc_del) = if cfg!(target_os = "macos") {
        ("Cmd+C", "Cmd+T", "Cmd+Click", "Opt+Q", "⌫")
    } else {
        ("Ctrl+C", "Ctrl+T", "Ctrl+Click", "Alt+Q", "Del")
    };
    let (mut row_cursor, active_row) = (0usize, menu.selected_row);
    let mut make_row = |id: gpui_kit::ElementId, icon: &'static str, label: String, shortcut: Option<&'static str>, danger: bool, cmd: ContextMenuCommand, cx: &mut Context<V>| -> AnyElement {
        let (on_cmd, on_hov, menu_clone) = (on_command.clone(), on_hover_row.clone(), menu.clone());
        let this_idx = row_cursor;
        let is_kb_active = active_row == Some(this_idx);
        row_cursor += 1;
        let (fg, icon_fg, hover_bg) = if danger { (palette.danger_fg, palette.danger_fg, palette.danger_hover_bg) } else { (palette.text_primary, palette.text_secondary, palette.hover_pill_bg) };
        h_flex().id(id).test_support().w_full().h(spx(base_row_h)).px(spx(9.)).rounded(spx(RADIUS_SM))
            .items_center().justify_between().cursor_pointer()
            .when(is_kb_active, |row| row.bg(hover_bg)).hover(move |s| s.bg(hover_bg))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered { on_hov(this, Some(this_idx), cx); }
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| { cx.stop_propagation(); on_cmd(this, cmd, &menu_clone, window, cx); }))
            .child(h_flex().flex_1().min_w_0().items_center().gap(spx(8.)).child(lucide_icon(icon, 13.0, icon_fg)).child(div().text_size(spx(TEXT_CONTROL)).text_color(fg).truncate().child(label)))
            .when_some(shortcut, |row, sc| row.child(div().flex_shrink_0().text_size(spx(TEXT_MICRO)).text_color(if danger { palette.danger_fg } else { palette.text_tertiary }).child(sc)))
            .into_any_element()
    };
    let divider = || div().w_full().h(px(1.)).my(spx(2.5)).bg(palette.hairline).into_any_element();
    let mut rows: Vec<AnyElement> = Vec::new();
    if is_multi {
        let batch_key = format!("__batch_{selected_count}");
        let delete_armed = pending_delete_id == Some(batch_key.as_str());
        rows.push(make_row("ctx-ms-merge".into(), "copy", h.ctx_ms_merge.into(), Some(sc_copy), false, ContextMenuCommand::MergeSelectedPaste, cx));
        rows.push(make_row("ctx-ms-queue".into(), "list-ordered", h.ctx_ms_queue.into(), Some(sc_queue), false, ContextMenuCommand::CycleQueueMode, cx));
        rows.push(make_row("ctx-ms-fav".into(), "star", h.ctx_ms_fav.into(), None, false, ContextMenuCommand::BatchFavorite, cx));
        rows.push(make_row("ctx-ms-tags".into(), "tag", h.ctx_ms_tags.into(), Some(sc_tag), false, ContextMenuCommand::EditTags, cx));
        rows.push(make_row("ctx-ms-note".into(), "sticky-note", h.ctx_ms_note.into(), None, false, ContextMenuCommand::MergeAsNote, cx));
        rows.push(make_row("ctx-ms-clear".into(), "x", h.ctx_ms_clear.into(), Some("Esc"), false, ContextMenuCommand::ClearSelection, cx));
        rows.push(divider());
        rows.push(make_row("ctx-delete".into(), "trash", if delete_armed { h.ctx_ms_del_confirm } else { h.ctx_ms_del }.into(), Some(if delete_armed { h.ctx_confirm_badge } else { sc_del }), true, ContextMenuCommand::Delete, cx));
    } else {
        rows.push(make_row("ctx-copy".into(), "copy", h.ctx_copy.into(), Some(sc_copy), false, ContextMenuCommand::Copy, cx));
        rows.push(make_row("ctx-multi".into(), "square-check", if menu.is_selected { h.ctx_exit_multi } else { h.ctx_enter_multi }.into(), Some(sc_multi), false, ContextMenuCommand::ToggleMultiSelect, cx));
        rows.push(make_row("ctx-paste".into(), "clipboard-paste", h.ctx_quick_paste.into(), Some("Enter"), false, ContextMenuCommand::QuickPaste, cx));
        if menu.has_rich_format {
            rows.push(make_row("ctx-paste-plain".into(), "file-text", h.ctx_quick_paste_plain.into(), Some("Shift+Enter"), false, ContextMenuCommand::QuickPastePlain, cx));
        }
        if menu.is_collection_card && menu.card_index > 0 {
            rows.push(make_row("ctx-pin-fav".into(), "arrow-up-to-line", h.ctx_pin_fav_top.into(), None, false, ContextMenuCommand::PinFavoriteToTop, cx));
        }
        if !menu.transforms.is_empty() {
            rows.push(divider());
            for (ix, (rule_id, label)) in menu.transforms.iter().take(4).enumerate() {
                rows.push(make_row(("ctx-tf", ix).into(), "wand-sparkles", qollect_presenter::i18n::hud::transform_menu_label(locale, label), None, false, ContextMenuCommand::ApplyTransform(*rule_id), cx));
            }
        }
        rows.push(divider());
        rows.push(make_row("ctx-tags".into(), "tag", h.ctx_tags.into(), Some(sc_tag), false, ContextMenuCommand::EditTags, cx));
        rows.push(make_row("ctx-note".into(), "sticky-note", h.ctx_edit_note.into(), Some("F2"), false, ContextMenuCommand::EditNote, cx));
        if is_text_like { rows.push(make_row("ctx-edit".into(), "pencil", h.ctx_edit_raw.into(), None, false, ContextMenuCommand::EditContent, cx)); }
        rows.push(make_row("ctx-share".into(), "qr-code", h.ctx_share_qr.into(), None, false, ContextMenuCommand::Share, cx));
        rows.push(make_row("ctx-email".into(), "mail", em.modal_title_send.into(), None, false, ContextMenuCommand::SendEmail, cx));
        if can_open { rows.push(make_row("ctx-open".into(), "external-link", if menu.item_type == "link" { h.tip_open_link } else { h.tip_open_file }.into(), None, false, ContextMenuCommand::OpenTarget, cx)); }
        if can_reveal { rows.push(make_row("ctx-reveal".into(), "folder-open", h.ctx_reveal_folder.into(), None, false, ContextMenuCommand::RevealInFolder, cx)); }
        rows.push(divider());
        let delete_armed = pending_delete_id == Some(menu.item_id.as_str());
        rows.push(make_row("ctx-delete".into(), "trash", if delete_armed { h.ctx_del_confirm } else { h.ctx_del }.into(), Some(if delete_armed { h.ctx_confirm_badge } else { sc_del }), true, ContextMenuCommand::Delete, cx));
    }

    let on_dismiss = std::rc::Rc::new(on_dismiss);
    let on_dismiss_r = std::rc::Rc::clone(&on_dismiss);
    div()
        .id("hud-context-menu-backdrop").occlude().absolute().inset_0().size_full()
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, window, cx| { cx.stop_propagation(); on_dismiss(this, window, cx); }))
        .on_mouse_down(MouseButton::Right, cx.listener(move |this, _: &MouseDownEvent, window, cx| { cx.stop_propagation(); on_dismiss_r(this, window, cx); }))
        .child(
            v_flex()
                .id("hud-context-menu-card").occlude().absolute().left(px(left)).top(px(top))
                .w(px(menu_w_px)).max_h(px((f32::from(vp.height) - 16.0).max(150.0)))
                .overflow_y_scroll().track_scroll(&menu.scroll_handle)
                .p(spx(4.)).rounded(spx(RADIUS_LG)).bg(palette.drawer_bg).border_1().border_color(palette.input_border).shadow(palette.drawer_shadows())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .children(rows)
                .with_animation(
                    ("hud-context-menu-anim", menu.seq),
                    Animation::new(anim_duration(ANIM_FAST_MS)).with_easing(ease_out_quint()),
                    |el, d| el.opacity(0.25 + 0.75 * d).mt(spx((1.0 - d) * 4.0)),
                ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::point;

    #[test]
    fn selectable_commands_match_multi_and_single_menu_rows() {
        let m = CardContextMenuState {
            seq: 1, card_index: 1, item_id: "id-1".into(), item_type: "link".into(),
            snippet: "https://example.com".into(), is_selected: false, is_collection_card: true,
            has_rich_format: true,
            transforms: vec![(TransformRuleId::UrlDecode, "URL".into())],
            position: point(px(10.), px(10.)), selected_row: None, scroll_handle: ScrollHandle::new(),
        };
        let multi = m.selectable_commands(2);
        assert_eq!(multi.len(), 7);
        let single = m.selectable_commands(0);
        assert!(single.contains(&ContextMenuCommand::QuickPastePlain));
        assert!(single.contains(&ContextMenuCommand::PinFavoriteToTop));
        assert!(single.contains(&ContextMenuCommand::ApplyTransform(TransformRuleId::UrlDecode)));
    }
}
