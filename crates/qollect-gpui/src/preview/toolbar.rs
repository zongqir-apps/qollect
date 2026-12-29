//! Preview drawer bottom transform/action toolbar and compact overflow menu.

use std::sync::Arc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::TestSupportExt as _;
use gpui_kit::{AnyElement, Context, MouseButton, Window, div, px};
use qollect_presenter::{PresenterAction, PreviewViewModel, TransformOption, email_text, hud_text};

use super::transform_rule_icon;
use crate::hud_view::{QollectHudView, collapse_whitespace_snippet};
use crate::theme::{MacHudPalette, RADIUS_LG, RADIUS_SM, lucide_icon};

pub(super) struct DrawerToolbarParams {
    pub is_compact: bool,
    pub is_text: bool,
    pub can_ai_text: bool,
    pub can_open: bool,
    pub can_reveal: bool,
    pub ai_tags_busy: bool,
    pub inline_tf_cap: usize,
    pub has_overflow_menu: bool,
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
        let (id_edit, id_open, id_reveal) = (preview.id.clone(), preview.id.clone(), preview.id.clone());
        let share_id = preview.id.clone();
        let email_id = preview.id.clone();
        let sum_str = collapse_whitespace_snippet(&preview.body_text, 48);
        let email_sum = sum_str.clone();
        let gap_px = if is_compact { 2.0 } else { 3.0 };
        let has_ai_or_tf = !preview.available_transforms.is_empty() || params.can_ai_text;
        let keep_bright = self.more_actions_open || self.ai_modal.is_some() || self.share_modal.is_some()
            || self.email_modal.is_some() || preview.active_transform_id.is_some() || params.ai_tags_busy;
        let toolbar_opacity = if keep_bright { 1.0 } else { 0.78 };
        let sep_color = palette.hairline;
        let mk_sep = move || div().flex_shrink_0().w(px(1.)).h(px(12.)).mx(px(2.)).bg(sep_color);

        h_flex().id("hud-preview-transforms").group("hud-preview-toolbar-group").test_support().w_full()
            .h(px(if is_compact { 34.0 } else { 38.0 }))
            .px(px(if is_compact { 6.0 } else { 10.0 }))
            .items_center().justify_between().gap(px(gap_px)).overflow_hidden()
            .border_t_1().border_color(palette.hairline)
            .child(
                h_flex().min_w_0().flex_1().items_center().gap(px(gap_px)).overflow_hidden()
                    .opacity(toolbar_opacity).group_hover("hud-preview-toolbar-group", |s| s.opacity(1.0))
                    .children(preview.available_transforms.iter().take(params.inline_tf_cap).enumerate().map(|(ix, opt)| {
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
                        let ai_open = self.ai_modal.is_some();
                        row.child(self.render_icon_btn_sized(
                            "btn-preview-ai-assistant", "bot", h.tip_ai_assistant, ai_open,
                            if ai_open { palette.accent } else { palette.icon_muted }, is_compact, palette,
                            cx.listener(|this, _, window, cx| this.open_ai_assistant_for_preview(window, cx)),
                        ))
                        .when(!is_compact, |r| {
                            r.child(self.render_icon_btn_tip(
                                "btn-preview-ai-tags",
                                if params.ai_tags_busy { "loader-circle" } else { "sparkles" },
                                if params.ai_tags_busy { h.tip_ai_tags_busy } else { h.tip_ai_tags_gen },
                                params.ai_tags_busy,
                                if params.ai_tags_busy { palette.accent } else { palette.icon_muted },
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
                    .when(preview.tags.is_empty(), |row| {
                        row.child(self.render_icon_btn_sized(
                            "btn-preview-tag", "tag", h.tip_preview_tag, false, palette.icon_muted, is_compact, palette,
                            cx.listener(|this, _, window, cx| this.dispatch_intent(PresenterAction::RequestQuickTag, window, cx)),
                        ))
                    })
                    .child(mk_sep())
                    .child(self.render_icon_btn_sized(
                        "btn-preview-share", "qr-code", h.tip_share_qr, self.share_modal.is_some(),
                        if self.share_modal.is_some() { palette.accent } else { palette.icon_muted }, is_compact, palette,
                        cx.listener(move |this, _, window, cx| {
                            this.open_share_modal_for_item(share_id.clone(), sum_str.clone(), window, cx);
                        }),
                    ))
                    .when(!is_compact, |row| {
                        row.child(self.render_icon_btn_tip(
                            "btn-preview-email", "mail", h.tip_send_email, self.email_modal.is_some(),
                            if self.email_modal.is_some() { palette.accent } else { palette.icon_muted }, palette,
                            cx.listener(move |this, _, window, cx| {
                                this.open_email_modal_for_item(email_id.clone(), email_sum.clone(), window, cx);
                            }),
                        ))
                    }),
            )
            .child(
                h_flex().flex_shrink_0().items_center().gap(px(gap_px))
                    .opacity(toolbar_opacity).group_hover("hud-preview-toolbar-group", |s| s.opacity(1.0))
                    .when(!is_compact, |row| {
                        row.when_some(params.img_path_opt, |r, path| {
                            r.child(self.render_icon_btn_tip(
                                "btn-preview-save-img", "download", h.tip_save_img_downloads, false, palette.icon_muted, palette,
                                cx.listener(move |t, _, w, cx| t.save_image_to_downloads(path.clone(), w, cx)),
                            ))
                        })
                        .when(params.can_open, |r| {
                            let tip = if preview.item_type == "link" { h.tip_open_link_browser } else { h.tip_open_file };
                            r.child(self.render_icon_btn_tip(
                                "btn-preview-open-target", "external-link", tip, false, palette.icon_muted, palette,
                                cx.listener(move |this, _, window, cx| {
                                    this.dispatch_intent(PresenterAction::OpenItemTarget { item_id: id_open.clone() }, window, cx);
                                }),
                            ))
                        })
                        .when(params.can_reveal, |r| {
                            r.child(self.render_icon_btn_tip(
                                "btn-preview-reveal", "folder-open", h.tip_reveal_folder, false, palette.icon_muted, palette,
                                cx.listener(move |this, _, window, cx| {
                                    this.dispatch_intent(PresenterAction::RevealItemInFolder { item_id: id_reveal.clone() }, window, cx);
                                }),
                            ))
                        })
                    })
                    .when(params.has_overflow_menu, |row| {
                        row.child(self.render_icon_btn_sized(
                            "btn-preview-more", "ellipsis", h.tip_more_actions, self.more_actions_open,
                            if self.more_actions_open { palette.accent } else { palette.icon_muted }, is_compact, palette,
                            cx.listener(|this, _, _, cx| { this.more_actions_open = !this.more_actions_open; cx.notify(); }),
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
        can_ai_text: bool,
        can_open: bool,
        can_reveal: bool,
        img_menu: Option<String>,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let menu_btn = |id: (&'static str, usize), icon: &'static str, lbl: String, on_click: Box<dyn Fn(&mut Self, &mut Window, &mut Context<Self>)>, cx: &mut Context<Self>| {
            h_flex().id(id).w_full().h(px(26.)).px(px(8.)).gap(px(6.)).items_center().rounded(px(RADIUS_SM))
                .cursor_pointer().text_size(px(11.5)).text_color(palette.text_primary)
                .hover(|s| s.bg(palette.hover_pill_bg))
                .on_click(cx.listener(move |t, _, w, cx| { t.more_actions_open = false; on_click(t, w, cx); cx.notify(); }))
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
        if has_tf_rows && is_compact {
            rows.push(div().w_full().h(px(1.)).my(px(2.)).bg(palette.hairline).into_any_element());
        }
        if is_compact && can_ai_text {
            rows.push(menu_btn(
                ("preview-more-act", 2), "sparkles", h.menu_ai_tags.into(),
                Box::new(|t, w, cx| t.trigger_ai_tags_for_preview(w, cx)), cx,
            ).into_any_element());
        }
        if is_compact {
            let em_id = preview.id.clone();
            let em_sum = collapse_whitespace_snippet(&preview.body_text, 48);
            rows.push(menu_btn(
                ("preview-more-act", 3), "mail", email_text(loc).modal_title_send.into(),
                Box::new(move |t, w, cx| t.open_email_modal_for_item(em_id.clone(), em_sum.clone(), w, cx)), cx,
            ).into_any_element());
            if let Some(p) = img_menu {
                rows.push(menu_btn(
                    ("preview-more-act", 4), "download", h.menu_save_img.into(),
                    Box::new(move |t, w, cx| t.save_image_to_downloads(p.clone(), w, cx)), cx,
                ).into_any_element());
            }
            if can_open {
                let oid = preview.id.clone();
                let lbl = if preview.item_type == "link" { h.tip_open_link } else { h.tip_open_file };
                rows.push(menu_btn(
                    ("preview-more-act", 5), "external-link", lbl.into(),
                    Box::new(move |t, w, cx| t.dispatch_intent(PresenterAction::OpenItemTarget { item_id: oid.clone() }, w, cx)), cx,
                ).into_any_element());
            }
            if can_reveal {
                let rid = preview.id.clone();
                rows.push(menu_btn(
                    ("preview-more-act", 6), "folder-open", h.menu_reveal_short.into(),
                    Box::new(move |t, w, cx| t.dispatch_intent(PresenterAction::RevealItemInFolder { item_id: rid.clone() }, w, cx)), cx,
                ).into_any_element());
            }
        }

        v_flex().id("hud-preview-more-menu").occlude().absolute()
            .bottom(px(if is_compact { 38.0 } else { 42.0 })).right(px(8.))
            .w(px(164.)).p(px(4.)).gap(px(1.)).rounded(px(RADIUS_LG))
            .bg(palette.drawer_bg).border_1().border_color(palette.input_border).shadow(palette.drawer_shadows())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(rows)
    }
}
