//! Standalone right-click context menu module for History & Collection cards.
//! 3-group context menu (`Copy/Multi/QuickPaste`, `Tag/Note/Edit/QR Share/Reveal`, `Delete`)
//! with `.occlude()` backdrop isolation.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, Context, MouseButton, MouseDownEvent, Pixels, Point,
    TestSupportExt as _, Window, div, ease_out_quint, px,
};
use qollect_presenter::{CardViewModel, Locale, TransformRuleId, email_text, hud_text};

use crate::theme::{MacHudPalette, RADIUS_LG, RADIUS_SM, TEXT_MICRO, lucide_icon};

static CONTEXT_MENU_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone)]
pub struct CardContextMenuState {
    pub seq: u64,
    pub card_index: usize,
    pub item_id: String,
    pub item_type: String,
    pub snippet: String,
    pub is_selected: bool,
    pub transforms: Vec<(TransformRuleId, String)>,
    pub position: Point<Pixels>,
}

impl CardContextMenuState {
    pub fn from_card(
        card_index: usize,
        card: &CardViewModel,
        is_selected: bool,
        transforms: Vec<(TransformRuleId, String)>,
        position: Point<Pixels>,
    ) -> Self {
        Self {
            seq: CONTEXT_MENU_SEQ.fetch_add(1, Ordering::Relaxed),
            card_index,
            item_id: card.id.to_string(),
            item_type: card.item_type.clone(),
            snippet: card.snippet.clone(),
            is_selected,
            transforms,
            position,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextMenuCommand {
    Copy,
    ToggleMultiSelect,
    QuickPaste,
    ApplyTransform(TransformRuleId),
    MergeSelectedPaste,
    CycleQueueMode,
    ClearSelection,
    EditTags,
    EditNote,
    EditContent,
    SendEmail, // [CORE MANDATORY FEATURE — DO NOT REMOVE]
    Share,
    OpenTarget,
    RevealInFolder,
    Delete,
}

/// Render an occluded floating right-click context menu clamped safely inside `window.viewport_size()`.
#[allow(clippy::too_many_arguments)]
pub fn render_card_context_menu<V: 'static, F>(
    menu: &CardContextMenuState,
    selected_count: usize,
    pending_delete_id: Option<&str>,
    locale: Locale,
    palette: &MacHudPalette,
    window: &Window,
    cx: &mut Context<V>,
    on_dismiss: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    on_command: F,
) -> AnyElement
where
    F: Fn(&mut V, ContextMenuCommand, &CardContextMenuState, &mut Window, &mut Context<V>)
        + Clone
        + 'static,
{
    let h = hud_text(locale);
    let em = email_text(locale);
    let is_multi = selected_count >= 2;
    let is_text_like = matches!(menu.item_type.as_str(), "text" | "link" | "code");
    let can_open = matches!(menu.item_type.as_str(), "link" | "file");
    let can_reveal = matches!(menu.item_type.as_str(), "image" | "file");

    let menu_w = 212.0_f32;
    let tf_extra = if !is_multi && !menu.transforms.is_empty() { 10.0 + (menu.transforms.len() as f32) * 30.0 } else { 0.0 };
    let menu_h = (if is_multi { 188.0 } else if is_text_like { 360.0 } else { 326.0 }) + tf_extra;
    let vp = window.viewport_size();
    let max_x = (f32::from(vp.width) - menu_w - 8.0).max(6.0);
    let max_y = (f32::from(vp.height) - menu_h - 8.0).max(6.0);
    let left = f32::from(menu.position.x).clamp(6.0, max_x);
    let top = f32::from(menu.position.y).clamp(6.0, max_y);

    let make_row = |id: gpui_kit::ElementId,
                    icon: &'static str,
                    label: String,
                    shortcut: Option<&'static str>,
                    danger: bool,
                    cmd: ContextMenuCommand,
                    menu_clone: CardContextMenuState,
                    on_cmd: &F,
                    cx: &mut Context<V>|
     -> AnyElement {
        let on_cmd = on_cmd.clone();
        let fg = if danger { palette.danger_fg } else { palette.text_primary };
        let icon_fg = if danger { palette.danger_fg } else { palette.text_secondary };
        let hover_bg = if danger { palette.danger_hover_bg } else { palette.hover_pill_bg };
        h_flex()
            .id(id)
            .test_support()
            .w_full()
            .h(px(30.))
            .px(px(10.))
            .rounded(px(RADIUS_SM))
            .items_center()
            .justify_between()
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                on_cmd(this, cmd, &menu_clone, window, cx);
            }))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(9.))
                    .child(lucide_icon(icon, 13.5, icon_fg))
                    .child(div().text_size(px(12.5)).text_color(fg).truncate().child(label)),
            )
            .when_some(shortcut, |row, sc| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(TEXT_MICRO))
                        .text_color(if danger { palette.danger_fg } else { palette.text_tertiary })
                        .child(sc),
                )
            })
            .into_any_element()
    };

    let divider = || div().w_full().h(px(1.)).my(px(3.)).bg(palette.hairline).into_any_element();

    let mut rows: Vec<AnyElement> = Vec::new();
    if is_multi {
        let batch_key = format!("__batch_{selected_count}");
        let delete_armed = pending_delete_id == Some(batch_key.as_str());
        rows.push(make_row("ctx-ms-merge".into(), "copy", h.ctx_ms_merge.into(), Some("Ctrl+C"), false, ContextMenuCommand::MergeSelectedPaste, menu.clone(), &on_command, cx));
        rows.push(make_row("ctx-ms-queue".into(), "list-ordered", h.ctx_ms_queue.into(), Some("Alt+Q"), false, ContextMenuCommand::CycleQueueMode, menu.clone(), &on_command, cx));
        rows.push(make_row("ctx-ms-tags".into(), "tag", h.ctx_ms_tags.into(), Some("T"), false, ContextMenuCommand::EditTags, menu.clone(), &on_command, cx));
        rows.push(make_row("ctx-ms-clear".into(), "x", h.ctx_ms_clear.into(), Some("Esc"), false, ContextMenuCommand::ClearSelection, menu.clone(), &on_command, cx));
        rows.push(divider());
        rows.push(make_row(
            "ctx-delete".into(),
            "trash",
            if delete_armed { h.ctx_ms_del_confirm } else { h.ctx_ms_del }.into(),
            if delete_armed { Some(h.ctx_confirm_badge) } else { Some("Del") },
            true,
            ContextMenuCommand::Delete,
            menu.clone(),
            &on_command,
            cx,
        ));
    } else {
        rows.push(make_row("ctx-copy".into(), "copy", h.ctx_copy.into(), Some("Ctrl+C"), false, ContextMenuCommand::Copy, menu.clone(), &on_command, cx));
        let multi_label = if menu.is_selected { h.ctx_exit_multi } else { h.ctx_enter_multi };
        rows.push(make_row("ctx-multi".into(), "square-check", multi_label.into(), Some("Ctrl+Click"), false, ContextMenuCommand::ToggleMultiSelect, menu.clone(), &on_command, cx));
        rows.push(make_row("ctx-paste".into(), "clipboard-paste", h.ctx_quick_paste.into(), Some("Enter"), false, ContextMenuCommand::QuickPaste, menu.clone(), &on_command, cx));
        if !menu.transforms.is_empty() {
            rows.push(divider());
            for (ix, (rule_id, label)) in menu.transforms.iter().take(4).enumerate() {
                rows.push(make_row(
                    ("ctx-tf", ix).into(),
                    "wand-sparkles",
                    qollect_presenter::i18n::hud::transform_menu_label(locale, label),
                    None,
                    false,
                    ContextMenuCommand::ApplyTransform(*rule_id),
                    menu.clone(),
                    &on_command,
                    cx,
                ));
            }
        }
        rows.push(divider());
        rows.push(make_row("ctx-tags".into(), "tag", h.ctx_tags.into(), Some("T"), false, ContextMenuCommand::EditTags, menu.clone(), &on_command, cx));
        rows.push(make_row("ctx-note".into(), "sticky-note", h.ctx_edit_note.into(), Some("F2"), false, ContextMenuCommand::EditNote, menu.clone(), &on_command, cx));
        if is_text_like {
            rows.push(make_row("ctx-edit".into(), "pencil", h.ctx_edit_raw.into(), None, false, ContextMenuCommand::EditContent, menu.clone(), &on_command, cx));
        }
        rows.push(make_row("ctx-share".into(), "qr-code", h.ctx_share_qr.into(), None, false, ContextMenuCommand::Share, menu.clone(), &on_command, cx));
        rows.push(make_row("ctx-email".into(), "mail", em.modal_title_send.into(), None, false, ContextMenuCommand::SendEmail, menu.clone(), &on_command, cx));
        if can_open {
            let open_label = if menu.item_type == "link" { h.tip_open_link } else { h.tip_open_file };
            rows.push(make_row("ctx-open".into(), "external-link", open_label.into(), None, false, ContextMenuCommand::OpenTarget, menu.clone(), &on_command, cx));
        }
        if can_reveal {
            rows.push(make_row("ctx-reveal".into(), "folder-open", h.ctx_reveal_folder.into(), None, false, ContextMenuCommand::RevealInFolder, menu.clone(), &on_command, cx));
        }
        rows.push(divider());
        let delete_armed = pending_delete_id == Some(menu.item_id.as_str());
        rows.push(make_row(
            "ctx-delete".into(),
            "trash",
            if delete_armed { h.ctx_del_confirm } else { h.ctx_del }.into(),
            if delete_armed { Some(h.ctx_confirm_badge) } else { Some("Del") },
            true,
            ContextMenuCommand::Delete,
            menu.clone(),
            &on_command,
            cx,
        ));
    }

    let on_dismiss = std::rc::Rc::new(on_dismiss);
    let on_dismiss_r = std::rc::Rc::clone(&on_dismiss);
    div()
        .id("hud-context-menu-backdrop")
        .occlude()
        .absolute()
        .inset_0()
        .size_full()
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, window, cx| {
            cx.stop_propagation();
            on_dismiss(this, window, cx);
        }))
        .on_mouse_down(MouseButton::Right, cx.listener(move |this, _: &MouseDownEvent, window, cx| {
            cx.stop_propagation();
            on_dismiss_r(this, window, cx);
        }))
        .child(
            v_flex()
                .id("hud-context-menu-card")
                .occlude()
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(menu_w))
                .max_h(px((f32::from(vp.height) - 16.0).max(160.0)))
                .overflow_y_scroll()
                .p(px(5.))
                .rounded(px(RADIUS_LG))
                .bg(palette.drawer_bg)
                .border_1()
                .border_color(palette.input_border)
                .shadow(palette.drawer_shadows())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .children(rows)
                .with_animation(
                    ("hud-context-menu-anim", menu.seq),
                    Animation::new(Duration::from_millis(90)).with_easing(ease_out_quint()),
                    |el, d| el.opacity(0.25 + 0.75 * d).mt(px((1.0 - d) * 4.0)),
                ),
        )
        .into_any_element()
}
