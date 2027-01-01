//! Preview drawer bottom transform/action toolbar and compact overflow menu.

use std::sync::Arc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::TestSupportExt as _;
use gpui_kit::{AnyElement, Context, MouseButton, Window, div, px};
use qollect_presenter::{
    PresenterAction, PreviewViewModel, TransformOption, email_text, hud_text, preview_card_text,
};

use super::transform_rule_icon;
use crate::hud_view::{QollectHudView, collapse_whitespace_snippet};
use crate::theme::{MacHudPalette, RADIUS_LG, RADIUS_SM, TEXT_META, lucide_icon, spx};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ToolbarLayoutPlan {
    pub inline_tf_cap: usize,
    pub show_ai_tags: bool, pub show_share: bool, pub show_email: bool, pub show_add_tag: bool,
    pub show_save_img: bool, pub show_open: bool, pub show_reveal: bool,
    pub overflow_ai_tags: bool, pub overflow_share: bool, pub overflow_email: bool, pub overflow_add_tag: bool,
    pub overflow_save_img: bool, pub overflow_open: bool, pub overflow_reveal: bool,
}

impl ToolbarLayoutPlan {
    pub(super) fn has_overflow_actions(self) -> bool {
        self.overflow_ai_tags || self.overflow_share || self.overflow_email || self.overflow_add_tag
            || self.overflow_save_img || self.overflow_open || self.overflow_reveal
    }
}

/// Width-adaptive bottom toolbar plan: in Normal mode show every applicable action inline when
/// `avail_w` has room (so wide windows never show a redundant `...` menu), and only spill
/// lower-priority actions into the overflow menu when horizontal space actually runs out.
/// Compact/Mini mode (`< 380px`) keeps secondary actions folded to avoid tiny-window crowding.
#[allow(clippy::too_many_arguments)]
pub(super) fn compute_toolbar_layout(
    avail_w: f32, is_compact: bool, tf_count: usize, is_text: bool, can_ai_text: bool,
    tags_empty: bool, has_img: bool, can_open: bool, can_reveal: bool,
) -> ToolbarLayoutPlan {
    let (btn_w, gap_px) = if is_compact { (22.0, 2.0) } else { (26.0, 3.0) };
    let btn_step = btn_w + gap_px;
    let sep_extra_w = 5.0 + gap_px;
    let mut plan = ToolbarLayoutPlan {
        inline_tf_cap: if is_compact { tf_count.min(1) } else { tf_count },
        show_ai_tags: !is_compact && can_ai_text,
        show_share: !is_compact,
        show_email: !is_compact,
        show_add_tag: !is_compact && tags_empty,
        show_save_img: !is_compact && has_img,
        show_open: !is_compact && can_open,
        show_reveal: !is_compact && can_reveal,
        overflow_ai_tags: is_compact && can_ai_text,
        overflow_share: is_compact,
        overflow_email: is_compact,
        overflow_add_tag: is_compact && tags_empty,
        overflow_save_img: is_compact && has_img,
        overflow_open: is_compact && can_open,
        overflow_reveal: is_compact && can_reveal,
    };
    let width_of = |p: ToolbarLayoutPlan| -> f32 {
        let left_ai_tf = p.inline_tf_cap + usize::from(can_ai_text) + usize::from(p.show_ai_tags);
        let left_edit = usize::from(is_text) + 1 + usize::from(p.show_add_tag);
        let left_comm = usize::from(p.show_share) + usize::from(p.show_email);
        let left_total = left_ai_tf + left_edit + left_comm;
        let right = usize::from(p.show_save_img) + usize::from(p.show_open) + usize::from(p.show_reveal)
            + usize::from(p.inline_tf_cap < tf_count || p.has_overflow_actions());
        let seps = usize::from(left_ai_tf > 0) + usize::from(left_comm > 0);
        let inter_group = if left_total > 0 && right > 0 { gap_px } else { 0.0 };
        ((left_total + right) as f32) * btn_step + (seps as f32) * sep_extra_w + inter_group
    };
    while width_of(plan) > avail_w {
        if plan.show_reveal && (plan.show_open || plan.show_save_img) { plan.show_reveal = false; plan.overflow_reveal = true; }
        else if plan.show_ai_tags { plan.show_ai_tags = false; plan.overflow_ai_tags = true; }
        else if plan.show_share { plan.show_share = false; plan.overflow_share = true; }
        else if plan.show_add_tag { plan.show_add_tag = false; plan.overflow_add_tag = true; }
        else if plan.show_reveal { plan.show_reveal = false; plan.overflow_reveal = true; }
        else if plan.show_save_img { plan.show_save_img = false; plan.overflow_save_img = true; }
        else if plan.show_open { plan.show_open = false; plan.overflow_open = true; }
        else if plan.inline_tf_cap > 1 { plan.inline_tf_cap -= 1; }
        else if plan.show_email { plan.show_email = false; plan.overflow_email = true; }
        else if plan.inline_tf_cap > 0 { plan.inline_tf_cap -= 1; }
        else { break; }
    }
    plan
}

pub(super) struct DrawerToolbarParams {
    pub is_compact: bool,
    pub is_text: bool,
    pub can_ai_text: bool,
    pub can_open: bool,
    pub can_reveal: bool,
    pub ai_tags_busy: bool,
    pub plan: ToolbarLayoutPlan,
    pub has_overflow_menu: bool,
    pub inline_tfs: Vec<TransformOption>,
    pub img_path_opt: Option<String>,
}

impl QollectHudView {
    pub(super) fn render_drawer_toolbar(
        &self,
        preview: &PreviewViewModel,
        params: DrawerToolbarParams,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let loc = self.locale();
        let h = hud_text(loc);
        let is_compact = params.is_compact;
        let plan = params.plan;
        let (id_edit, id_open, id_reveal) = (preview.id.clone(), preview.id.clone(), preview.id.clone());
        let share_id = preview.id.clone();
        let email_id = preview.id.clone();
        let sum_str = collapse_whitespace_snippet(&preview.body_text, 48);
        let email_sum = sum_str.clone();
        let gap_px = if is_compact { 2.0 } else { 3.0 };
        let has_ai_or_tf = plan.inline_tf_cap > 0 || params.can_ai_text;
        let keep_bright = self.overlays.more_actions_open || self.overlays.modal.ai().is_some() || self.overlays.modal.share().is_some()
            || self.overlays.modal.email().is_some() || preview.active_transform_id.is_some() || params.ai_tags_busy;
        let toolbar_opacity = if keep_bright { 1.0 } else { 0.86 };
        let sep_color = palette.hairline;
        let mk_sep = move || div().flex_shrink_0().w(px(1.)).h(spx(12.)).mx(spx(2.)).bg(sep_color);

        h_flex().id("hud-preview-transforms").group("hud-preview-toolbar-group").test_support().w_full()
            .h(spx(if is_compact { 34.0 } else { 36.0 }))
            .px(spx(if is_compact { 6.0 } else { 10.0 }))
            .items_center().justify_between().gap(spx(gap_px)).overflow_hidden()
            .border_t_1().border_color(palette.hairline)
            .child(
                h_flex().min_w_0().flex_1().items_center().gap(spx(gap_px)).overflow_hidden()
                    .opacity(toolbar_opacity).group_hover("hud-preview-toolbar-group", |s| s.opacity(1.0))
                    .children(params.inline_tfs.into_iter().enumerate().map(|(ix, opt)| {
                        let (rule_id, is_prev) = (opt.id, preview.active_transform_id == Some(opt.id));
                        let tip = if is_prev { qollect_presenter::i18n::hud::transform_revert_tooltip(loc, &opt.label) } else { qollect_presenter::i18n::hud::transform_copy_tooltip(loc, &opt.label) };
                        self.render_icon_btn_sized(
                            ("preview-transform-toggle", ix), transform_rule_icon(rule_id), tip, is_prev,
                            if is_prev { palette.accent } else { palette.icon_muted }, is_compact, palette,
                            cx.listener(move |this, _, window, cx| {
                                this.dispatch_intent(PresenterAction::PreviewAndCopyTransform { rule_id }, window, cx);
                            }),
                        )
                    }))
                    .when(params.can_ai_text, |row| {
                        let ai_open = self.overlays.modal.ai().is_some();
                        row.child(self.render_icon_btn_sized(
                            "btn-preview-ai-assistant", "bot", h.tip_ai_assistant, ai_open,
                            if ai_open { palette.accent } else { palette.icon_muted }, is_compact, palette,
                            cx.listener(|this, _, window, cx| this.open_ai_assistant_for_preview(window, cx)),
                        ))
                        .when(plan.show_ai_tags, |r| {
                            r.child(self.render_icon_btn_sized(
                                "btn-preview-ai-tags",
                                if params.ai_tags_busy { "loader-circle" } else { "sparkles" },
                                if params.ai_tags_busy { h.tip_ai_tags_busy } else { h.tip_ai_tags_gen },
                                params.ai_tags_busy,
                                if params.ai_tags_busy { palette.accent } else { palette.icon_muted },
                                is_compact,
                                palette,
                                cx.listener(|this, _, window, cx| this.trigger_ai_tags_for_preview(window, cx)),
                            ))
                        })
                    })
                    .when(has_ai_or_tf, |row| row.child(mk_sep()))
                    .when(params.is_text, |row| {
                        row.child(self.render_icon_btn_sized(
                            "btn-preview-edit-raw", "pencil", h.tip_edit_raw, false, palette.icon_muted, is_compact, palette,
                            cx.listener(move |this, _, window, cx| {
                                let (p, id, id2) = (Arc::clone(&this.presenter), id_edit.clone(), id_edit.clone());
                                cx.spawn_in(window, async move |t, cx| {
                                    let r = cx
                                        .background_executor()
                                        .spawn(async move { p.load_full_item_content_async(id).await })
                                        .await;
                                    let _ = t.update_in(cx, |v, w, cx| match r {
                                        Ok(full) => v.open_text_editor_modal(Some(id2), full, w, cx),
                                        Err(e) => v.show_err(e, w, cx),
                                    });
                                }).detach();
                            }),
                        ))
                    })
                    .child(self.render_icon_btn_sized(
                        "btn-preview-note", "sticky-note", h.tip_preview_edit_note, preview.user_note.is_some(),
                        if preview.user_note.is_some() { palette.accent } else { palette.icon_muted }, is_compact, palette,
                        cx.listener(|this, _, window, cx| this.dispatch_intent(PresenterAction::RequestQuickNote, window, cx)),
                    ))
                    .when(plan.show_add_tag, |row| {
                        row.child(self.render_icon_btn_sized(
                            "btn-preview-tag", "tag", h.tip_preview_tag, false, palette.icon_muted, is_compact, palette,
                            cx.listener(|this, _, window, cx| this.dispatch_intent(PresenterAction::RequestQuickTag, window, cx)),
                        ))
                    })
                    .when(plan.show_share || plan.show_email, |row| row.child(mk_sep()))
                    .when(plan.show_share, |row| {
                        row.child(self.render_icon_btn_sized(
                            "btn-preview-share", "qr-code", h.tip_share_qr, self.overlays.modal.share().is_some(),
                            if self.overlays.modal.share().is_some() { palette.accent } else { palette.icon_muted }, is_compact, palette,
                            cx.listener(move |this, _, window, cx| {
                                this.open_share_modal_for_item(share_id.clone(), sum_str.clone(), window, cx);
                            }),
                        ))
                    })
                    .when(plan.show_email, |row| {
                        row.child(self.render_icon_btn_sized(
                            "btn-preview-email", "mail", h.tip_send_email, self.overlays.modal.email().is_some(),
                            if self.overlays.modal.email().is_some() { palette.accent } else { palette.icon_muted }, is_compact, palette,
                            cx.listener(move |this, _, window, cx| {
                                this.open_email_modal_for_item(email_id.clone(), email_sum.clone(), window, cx);
                            }),
                        ))
                    }),
            )
            .child(
                h_flex().flex_shrink_0().items_center().gap(spx(gap_px))
                    .opacity(toolbar_opacity).group_hover("hud-preview-toolbar-group", |s| s.opacity(1.0))
                    .when_some(params.img_path_opt.filter(|_| plan.show_save_img), |r, path| {
                        r.child(self.render_icon_btn_sized(
                            "btn-preview-save-img", "download", h.tip_save_img_downloads, false, palette.icon_muted, is_compact, palette,
                            cx.listener(move |t, _, w, cx| t.save_image_to_downloads(path.clone(), w, cx)),
                        ))
                    })
                    .when(plan.show_open && params.can_open, |r| {
                        let tip = if preview.item_type == "link" { h.tip_open_link_browser } else { h.tip_open_file };
                        r.child(self.render_icon_btn_sized(
                            "btn-preview-open-target", "external-link", tip, false, palette.icon_muted, is_compact, palette,
                            cx.listener(move |this, _, window, cx| {
                                this.dispatch_intent(PresenterAction::OpenItemTarget { item_id: id_open.clone() }, window, cx);
                            }),
                        ))
                    })
                    .when(plan.show_reveal && params.can_reveal, |r| {
                        r.child(self.render_icon_btn_sized(
                            "btn-preview-reveal", "folder-open", h.tip_reveal_folder, false, palette.icon_muted, is_compact, palette,
                            cx.listener(move |this, _, window, cx| {
                                this.dispatch_intent(PresenterAction::RevealItemInFolder { item_id: id_reveal.clone() }, window, cx);
                            }),
                        ))
                    })
                    .when(params.has_overflow_menu, |row| {
                        row.child(self.render_icon_btn_sized(
                            "btn-preview-more", "ellipsis", h.tip_more_actions, self.overlays.more_actions_open,
                            if self.overlays.more_actions_open { palette.accent } else { palette.icon_muted }, is_compact, palette,
                            cx.listener(|this, _, _, cx| { this.overlays.more_actions_open = !this.overlays.more_actions_open; cx.notify(); }),
                        ))
                    }),
            )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_drawer_overflow_menu(
        &self,
        preview: &PreviewViewModel,
        overflow_tfs: Vec<TransformOption>,
        is_compact: bool,
        plan: ToolbarLayoutPlan,
        img_menu: Option<String>,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let menu_btn = |id: (&'static str, usize), icon: &'static str, lbl: String, on_click: Box<dyn Fn(&mut Self, &mut Window, &mut Context<Self>)>, cx: &mut Context<Self>| {
            h_flex().id(id).w_full().h(spx(26.)).px(spx(8.)).gap(spx(6.)).items_center().rounded(spx(RADIUS_SM))
                .cursor_pointer().text_size(spx(TEXT_META)).text_color(palette.text_primary)
                .hover(|s| s.bg(palette.hover_pill_bg))
                .on_click(cx.listener(move |t, _, w, cx| { t.overlays.more_actions_open = false; on_click(t, w, cx); cx.notify(); }))
                .child(lucide_icon(icon, 12.0, palette.icon_muted))
                .child(div().truncate().child(lbl))
        };

        let loc = self.locale();
        let h = hud_text(loc);
        let mut rows: Vec<AnyElement> = Vec::new();
        let has_tf_rows = !overflow_tfs.is_empty();
        for (ix, opt) in overflow_tfs.into_iter().enumerate() {
            let rule_id = opt.id;
            rows.push(menu_btn(
                ("preview-more-tf", ix), transform_rule_icon(rule_id), qollect_presenter::i18n::hud::transform_menu_label(loc, &opt.label),
                Box::new(move |t, w, cx| t.dispatch_intent(PresenterAction::PreviewAndCopyTransform { rule_id }, w, cx)), cx,
            ).into_any_element());
        }
        if has_tf_rows && plan.has_overflow_actions() {
            rows.push(div().w_full().h(px(1.)).my(spx(2.)).bg(palette.hairline).into_any_element());
        }
        if plan.overflow_add_tag {
            rows.push(menu_btn(
                ("preview-more-act", 0), "tag", preview_card_text(loc).menu_add_tag.into(),
                Box::new(|t, w, cx| t.dispatch_intent(PresenterAction::RequestQuickTag, w, cx)), cx,
            ).into_any_element());
        }
        if plan.overflow_ai_tags {
            rows.push(menu_btn(
                ("preview-more-act", 2), "sparkles", h.menu_ai_tags.into(),
                Box::new(|t, w, cx| t.trigger_ai_tags_for_preview(w, cx)), cx,
            ).into_any_element());
        }
        if plan.overflow_share {
            let sh_id = preview.id.clone();
            let sh_sum = collapse_whitespace_snippet(&preview.body_text, 48);
            rows.push(menu_btn(
                ("preview-more-act", 1), "qr-code", h.tip_share_qr.into(),
                Box::new(move |t, w, cx| t.open_share_modal_for_item(sh_id.clone(), sh_sum.clone(), w, cx)), cx,
            ).into_any_element());
        }
        if plan.overflow_email {
            let em_id = preview.id.clone();
            let em_sum = collapse_whitespace_snippet(&preview.body_text, 48);
            rows.push(menu_btn(
                ("preview-more-act", 3), "mail", email_text(loc).modal_title_send.into(),
                Box::new(move |t, w, cx| t.open_email_modal_for_item(em_id.clone(), em_sum.clone(), w, cx)), cx,
            ).into_any_element());
        }
        if plan.overflow_save_img && let Some(p) = img_menu {
            rows.push(menu_btn(
                ("preview-more-act", 4), "download", h.menu_save_img.into(),
                Box::new(move |t, w, cx| t.save_image_to_downloads(p.clone(), w, cx)), cx,
            ).into_any_element());
        }
        if plan.overflow_open {
            let oid = preview.id.clone();
            let lbl = if preview.item_type == "link" { h.tip_open_link } else { h.tip_open_file };
            rows.push(menu_btn(
                ("preview-more-act", 5), "external-link", lbl.into(),
                Box::new(move |t, w, cx| t.dispatch_intent(PresenterAction::OpenItemTarget { item_id: oid.clone() }, w, cx)), cx,
            ).into_any_element());
        }
        if plan.overflow_reveal {
            let rid = preview.id.clone();
            rows.push(menu_btn(
                ("preview-more-act", 6), "folder-open", h.menu_reveal_short.into(),
                Box::new(move |t, w, cx| t.dispatch_intent(PresenterAction::RevealItemInFolder { item_id: rid.clone() }, w, cx)), cx,
            ).into_any_element());
        }

        div().id("hud-preview-more-backdrop").test_support().occlude().absolute().inset_0().size_full()
            .on_mouse_down(MouseButton::Left, cx.listener(|t, _, _, cx| {
                cx.stop_propagation();
                t.overlays.more_actions_open = false;
                cx.notify();
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(|t, _, _, cx| {
                cx.stop_propagation();
                t.overlays.more_actions_open = false;
                cx.notify();
            }))
            .child(
                v_flex().id("hud-preview-more-menu").occlude().absolute()
                    .bottom(spx(if is_compact { 38.0 } else { 42.0 })).right(spx(8.))
                    .w(spx(164.)).p(spx(4.)).gap(spx(1.)).rounded(spx(RADIUS_LG))
                    .bg(palette.drawer_bg).border_1().border_color(palette.input_border).shadow(palette.drawer_shadows())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .children(rows),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::compute_toolbar_layout;

    #[test]
    fn normal_toolbar_shows_all_actions_inline_without_overflow_when_room_exists() {
        // 420px Normal HUD -> 362px drawer -> 342px inner width; plain text has 7 buttons (~219px).
        let text_plan = compute_toolbar_layout(342.0, false, 0, true, true, true, false, false, false);
        assert!(!text_plan.has_overflow_actions(), "wide enough toolbar must not show redundant ellipsis");
        assert!(text_plan.show_ai_tags && text_plan.show_share && text_plan.show_add_tag && text_plan.show_email);

        // 540px+ Wide HUD (462px inner width) fits even saturated 4-transform + image/file actions inline.
        let wide_plan = compute_toolbar_layout(462.0, false, 4, true, true, true, true, true, true);
        assert!(!wide_plan.has_overflow_actions() && wide_plan.inline_tf_cap == 4);
    }

    #[test]
    fn normal_toolbar_spills_secondary_actions_only_when_saturated() {
        // 420px Normal HUD -> 342px inner width with 4 transforms + open + text overflows secondary controls.
        let plan = compute_toolbar_layout(342.0, false, 4, true, true, true, false, true, false);
        assert!(plan.has_overflow_actions(), "saturated toolbar at 342px must overflow lowest-priority actions");
        assert!(plan.overflow_ai_tags);
        assert!(plan.show_email, "mandatory email entry must remain inline in Normal mode");
    }

    #[test]
    fn mini_toolbar_layout_keeps_ai_tags_and_email_in_overflow() {
        let plan = compute_toolbar_layout(288.0, true, 3, true, true, true, false, false, false);
        assert!(plan.overflow_ai_tags);
        assert!(plan.overflow_email);
        assert!(plan.overflow_share);
        assert!(plan.inline_tf_cap <= 1);
    }

    #[test]
    fn normal_toolbar_accounts_for_separator_gaps_at_tight_boundary() {
        let plan = compute_toolbar_layout(342.0, false, 4, true, true, true, true, true, true);
        let left_ai_tf = plan.inline_tf_cap + 1 + usize::from(plan.show_ai_tags);
        let left_edit = 2 + usize::from(plan.show_add_tag);
        let left_total = left_ai_tf + left_edit + usize::from(plan.show_share) + usize::from(plan.show_email);
        let right = usize::from(plan.show_save_img) + usize::from(plan.show_open) + usize::from(plan.show_reveal)
            + usize::from(plan.inline_tf_cap < 4 || plan.has_overflow_actions());
        let seps = usize::from(left_ai_tf > 0) + usize::from(plan.show_share || plan.show_email);
        let est = ((left_total + right) as f32) * 29.0 + (seps as f32) * 8.0 + 3.0;
        assert!(est <= 342.0, "estimated width {est} exceeded available 342.0");
    }
}
