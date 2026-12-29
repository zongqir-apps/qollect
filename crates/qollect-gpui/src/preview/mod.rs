//! Indented white/dark overlay Preview Drawer for `QollectHudView`.
//! Split into cohesive submodules (`body`, `toolbar`, `overlays`) to keep each file focused.

mod body;
pub(crate) mod highlighter;
pub(crate) mod overlays;
mod toolbar;

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::TestSupportExt as _;
use gpui_kit::{Animation, AnimationExt as _, Context, MouseButton, div, ease_out_quint, px};
use qollect_presenter::{PresenterAction, PreviewViewModel, TransformRuleId, hud_text};

use self::overlays::render_swatch_chip;
use self::toolbar::DrawerToolbarParams;
use crate::hud_view::QollectHudView;
use crate::modals::{LightboxState, parse_display_tag};
use crate::theme::{MacHudPalette, RADIUS_MD, RADIUS_PILL, RADIUS_SM, RADIUS_XL, TEXT_META, TEXT_MICRO, lucide_icon, text_tooltip};

pub fn transform_rule_icon(rule: TransformRuleId) -> &'static str {
    match rule {
        TransformRuleId::TimestampConvert => "clock",
        TransformRuleId::JsonPretty | TransformRuleId::JsonCompact => "braces",
        TransformRuleId::Base64Decode => "binary",
        TransformRuleId::UrlDecode => "link",
    }
}

impl QollectHudView {
    pub(crate) fn render_indented_preview_drawer(
        &self,
        preview: &PreviewViewModel,
        is_compact: bool,
        corner_r: f32,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let loc = self.locale();
        let h = hud_text(loc);
        let (item_id, copy_id, del_id) = (preview.id.clone(), preview.id.clone(), preview.id.clone());
        let type_label = MacHudPalette::type_display_label(&preview.item_type, preview.code_language.as_deref(), loc);
        let img_path_opt = preview.raw_image_path.clone().or_else(|| preview.thumbnail_path.clone()).filter(|p| !p.trim().is_empty());
        let is_text = matches!(preview.item_type.as_str(), "text" | "link" | "code");
        let can_ai_text = preview.item_type != "file";
        let can_open = matches!(preview.item_type.as_str(), "link" | "file");
        let can_reveal = matches!(preview.item_type.as_str(), "image" | "file");
        let delete_armed = self.pending_delete_id.as_deref() == Some(preview.id.as_str());
        let ai_tags_busy = self.in_flight_ai_tag_ids.contains(&preview.id);
        let (top_px, indent_px) = if is_compact { (0.0, 0.0) } else { (34.0, 58.0) };
        let inline_tf_cap = if is_compact { 2usize } else { 4usize };
        let overflow_tfs: Vec<_> = preview.available_transforms.iter().skip(inline_tf_cap).cloned().collect();
        let has_overflow_menu = !overflow_tfs.is_empty() || is_compact;
        let img_menu = img_path_opt.clone();

        v_flex().id("hud-preview-pane").test_support().occlude().absolute()
            .top(px(top_px)).bottom_0().left(px(indent_px)).right_0()
            .when(is_compact, |el| el.rounded(px(corner_r)))
            .when(!is_compact, |el| el.rounded_tl(px(RADIUS_XL)).rounded_br(px(corner_r)).border_l_1().border_t_1().border_color(palette.window_border).shadow(palette.drawer_shadows()))
            .bg(palette.drawer_bg).overflow_hidden()
            .child(
                h_flex().w_full().h(px(40.)).px(px(12.)).items_center().justify_between()
                    .border_b_1().border_color(palette.hairline)
                    .child(
                        h_flex().min_w_0().flex_1().items_center().gap(px(8.)).overflow_hidden()
                            .child(self.render_icon_btn_tip(
                                "btn-preview-back", "arrow-left", h.tip_preview_back, false, palette.icon_muted, palette,
                                cx.listener(|this, _, window, cx| {
                                    this.preview_drawer_open = false;
                                    this.more_actions_open = false;
                                    this.focus_root(window, cx);
                                    cx.notify();
                                }),
                            ))
                            .child(
                                h_flex().min_w_0().items_center().gap(px(6.)).overflow_hidden()
                                    .child(
                                        div().flex_shrink_0().px(px(6.5)).py(px(1.5)).rounded(px(RADIUS_SM))
                                            .bg(palette.chip_bg).text_size(px(TEXT_META)).font_medium().text_color(palette.text_secondary)
                                            .child(type_label),
                                    )
                                    .child(
                                        div().min_w_0().truncate().text_size(px(11.)).text_color(palette.text_tertiary).child(
                                            if preview.source_app.is_empty() {
                                                preview.time_label.clone()
                                            } else {
                                                format!("{} · {}", preview.source_app, preview.time_label)
                                            },
                                        ),
                                    ),
                            ),
                    )
                    .child(
                        h_flex().flex_shrink_0().items_center().gap(px(3.))
                            .when_some(img_path_opt.clone(), |row, p| {
                                let lb_id = preview.id.clone();
                                row.child(self.render_icon_btn_tip(
                                    "btn-preview-lightbox", "maximize-2", h.tip_preview_lightbox, false, palette.icon_muted, palette,
                                    cx.listener(move |t, _, w, cx| {
                                        t.lightbox = Some(LightboxState::new(lb_id.clone(), p.clone()));
                                        t.focus_root(w, cx);
                                        cx.notify();
                                    }),
                                ))
                            })
                            .child(self.render_icon_btn_tip(
                                "btn-preview-paste", "copy", h.tip_preview_copy, false, palette.icon_muted, palette,
                                cx.listener(move |this, _, window, cx| {
                                    this.dispatch_intent(PresenterAction::CopyItemOnly { item_id: copy_id.clone(), plain_text_only: false }, window, cx);
                                }),
                            ))
                            .child(self.render_icon_btn_sized_bg(
                                "btn-preview-fav", "star",
                                if preview.is_collection_favorite { h.tip_preview_unfav } else { h.tip_preview_fav },
                                preview.is_collection_favorite,
                                palette.favorite_soft_bg,
                                if preview.is_collection_favorite { palette.favorite_gold } else { palette.icon_muted },
                                false,
                                palette,
                                cx.listener(move |this, _, window, cx| {
                                    this.dispatch_intent(PresenterAction::ToggleCollectionFavorite { item_id: Some(item_id.clone()) }, window, cx);
                                }),
                            ))
                            .child(
                                div().id("btn-preview-delete").test_support().w(px(26.)).h(px(26.)).rounded(px(RADIUS_MD))
                                    .flex().items_center().justify_center().cursor_pointer()
                                    .tooltip(text_tooltip(if delete_armed { h.tip_preview_del_confirm } else { h.tip_preview_del }))
                                    .when(delete_armed, |d| d.bg(palette.danger_hover_bg))
                                    .hover(|s| s.bg(palette.danger_hover_bg))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.arm_or_confirm_delete(Some(del_id.clone()), false, window, cx)
                                    }))
                                    .child(lucide_icon("trash", 13.0, if delete_armed { palette.danger_fg } else { palette.icon_muted })),
                            ),
                    ),
            )
            .when(!preview.tags.is_empty() || preview.code_language.is_some(), |drawer| {
                drawer.child(
                    h_flex().w_full().px(px(14.)).pt(px(8.)).pb(px(2.)).items_center().justify_between()
                        .child(
                            h_flex().flex_wrap().items_center().gap(px(4.))
                                .when_some(preview.code_language.clone(), |r, lang| {
                                    r.child(
                                        div().px(px(6.)).py(px(1.)).rounded(px(RADIUS_SM)).bg(palette.chip_bg)
                                            .text_size(px(TEXT_MICRO)).font_medium().text_color(palette.text_secondary).child(lang.to_uppercase()),
                                    )
                                })
                                .children(preview.tags.iter().enumerate().map(|(t_ix, raw_t)| {
                                    let (lbl, is_ai) = parse_display_tag(raw_t);
                                    let (filter_tag, item_id_rem) = (lbl.to_string(), preview.id.clone());
                                    let remaining_tags: Vec<String> = preview.tags.iter().enumerate()
                                        .filter(|(i, _)| *i != t_ix).map(|(_, s)| s.clone()).collect();
                                    h_flex().id(("preview-tag-chip", t_ix)).px(px(6.)).py(px(1.5)).gap(px(3.)).items_center()
                                        .rounded(px(RADIUS_PILL)).bg(if is_ai { palette.input_bg } else { palette.chip_bg })
                                        .border_1().border_color(palette.hairline).text_size(px(TEXT_MICRO))
                                        .text_color(palette.text_secondary).cursor_pointer()
                                        .on_click(cx.listener(move |t, _, w, cx| {
                                            t.preview_drawer_open = false;
                                            t.focus_root(w, cx);
                                            t.dispatch_intent(PresenterAction::ToggleTagFilter(filter_tag.clone()), w, cx);
                                        }))
                                        .when(is_ai, |r| r.child(lucide_icon("sparkles", 9.0, palette.text_tertiary)))
                                        .child(lbl.to_string())
                                        .child(
                                            div().id(("preview-tag-del", t_ix)).cursor_pointer()
                                                .hover(|s| s.text_color(palette.danger_fg))
                                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                                .on_click(cx.listener(move |t, _, w, cx| {
                                                    cx.stop_propagation();
                                                    t.dispatch_intent(PresenterAction::SetItemTags { item_id: item_id_rem.clone(), tags: remaining_tags.clone() }, w, cx);
                                                }))
                                                .child(lucide_icon("x", 9.0, palette.text_tertiary)),
                                        )
                                })),
                        )
                        .child(self.render_icon_btn_tip(
                            "btn-preview-tag", "plus", h.tip_preview_tag, false, palette.icon_muted, palette,
                            cx.listener(|this, _, window, cx| this.dispatch_intent(PresenterAction::RequestQuickTag, window, cx)),
                        )),
                )
            })
            .when_some(
                self.overlay_editor
                    .as_ref()
                    .filter(|o| o.item_id == preview.id),
                |col, overlay| col.child(self.render_inline_note_editor(overlay, palette, cx)),
            )
            .when_some(
                if self
                    .overlay_editor
                    .as_ref()
                    .is_some_and(|o| o.item_id == preview.id)
                {
                    None
                } else {
                    preview
                        .user_note
                        .as_ref()
                        .filter(|n| !n.trim().is_empty())
                        .cloned()
                },
                |col, note| {
                    col.child(
                        h_flex().id("hud-preview-note-banner").mx(px(14.)).mt(px(4.)).mb(px(4.)).px(px(9.)).py(px(5.)).gap(px(6.))
                            .items_center().rounded_r(px(RADIUS_SM)).bg(palette.chip_bg)
                            .border_l_2().border_color(palette.accent_focus_border()).cursor_pointer()
                            .tooltip(text_tooltip(h.tip_preview_edit_note))
                            .on_click(cx.listener(|t, _, w, cx| t.dispatch_intent(PresenterAction::RequestQuickNote, w, cx)))
                            .child(lucide_icon("sticky-note", 11.5, palette.text_tertiary))
                            .child(div().flex_1().min_w_0().text_size(px(12.)).text_color(palette.text_primary).child(note)),
                    )
                },
            )
            .when_some(preview.source_url.clone().filter(|u| !u.trim().is_empty()), |col, url| {
                let host_label = url
                    .strip_prefix("https://")
                    .or_else(|| url.strip_prefix("http://"))
                    .and_then(|s| s.split('/').next())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(h.label_source_webpage)
                    .to_string();
                let click_url = url.clone();
                col.child(
                    h_flex()
                        .id("btn-preview-source-url")
                        .test_support()
                        .mx(px(14.))
                        .mt(px(8.))
                        .mb(px(4.))
                        .px(px(8.))
                        .py(px(3.))
                        .gap(px(5.))
                        .items_center()
                        .rounded(px(RADIUS_MD))
                        .bg(palette.chip_bg)
                        .cursor_pointer()
                        .tooltip(text_tooltip(qollect_presenter::i18n::hud::open_source_tooltip(loc, &url)))
                        .hover(|s| s.bg(palette.accent_soft_bg))
                        .on_click(cx.listener(move |t, _, w, cx| {
                            let presenter = std::sync::Arc::clone(&t.presenter);
                            let target = click_url.clone();
                            t.run_tokio_bg(
                                w,
                                cx,
                                async move { presenter.open_external_url_sync(&target) },
                                |v, res, w, cx| {
                                    if let Err(err) = res {
                                        v.show_err(err, w, cx);
                                    }
                                },
                            );
                        }))
                        .child(lucide_icon("globe", 11.0, palette.accent))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(11.))
                                .text_color(palette.text_secondary)
                                .child(qollect_presenter::i18n::hud::source_preview_label(loc, &host_label)),
                        ),
                )
            })
            .when_some(preview.active_transform_id, |col, active_id| {
                let lbl = active_id.label(&self.snapshot.language);
                col.child(
                    h_flex().id("btn-preview-reset-transform").test_support().mx(px(14.)).mt(px(8.)).mb(px(4.)).px(px(9.)).py(px(3.))
                        .items_center().justify_between().rounded(px(RADIUS_MD)).bg(palette.accent_soft_bg).cursor_pointer()
                        .on_click(cx.listener(|t, _, w, cx| t.dispatch_intent(PresenterAction::TogglePreviewTransform { rule_id: None }, w, cx)))
                        .child(div().text_size(px(TEXT_MICRO)).text_color(palette.accent).child(qollect_presenter::i18n::hud::transform_preview_label(loc, lbl)))
                        .child(div().text_size(px(TEXT_MICRO)).text_color(palette.accent).child(h.btn_back_original)),
                )
            })
            .when_some(preview.color_swatch.as_ref(), |col, swatch| {
                let specs = [("btn-swatch-hex", swatch.hex.clone()), ("btn-swatch-rgb", swatch.rgb.clone()), ("btn-swatch-hsl", swatch.hsl.clone())];
                col.child(
                    h_flex().px(px(14.)).pt(px(8.)).pb(px(4.)).items_center().gap(px(6.))
                        .child(render_swatch_chip(swatch, cx))
                        .children(specs.into_iter().map(|(id, val)| {
                            let click_val = val.clone();
                            div().id(id).test_support().px(px(6.5)).py(px(1.5)).rounded(px(RADIUS_SM))
                                .bg(palette.chip_bg).font_family(cx.theme().mono_font_family.clone())
                                .text_size(px(TEXT_META)).text_color(palette.text_secondary)
                                .cursor_pointer().tooltip(text_tooltip(h.tip_copy_swatch))
                                .hover(|s| s.bg(palette.hover_pill_bg))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.dispatch_intent(PresenterAction::PasteQuickEntity { value: click_val.clone() }, window, cx);
                                }))
                                .child(val)
                        })),
                )
            })
            .when(!preview.quick_entities.is_empty(), |col| {
                let btns: Vec<_> = preview.quick_entities.iter().enumerate()
                    .map(|(ix, e)| self.render_quick_entity_button(("preview-entity", ix), e, false, palette, cx))
                    .collect();
                col.child(h_flex().px(px(14.)).pt(px(8.)).pb(px(4.)).flex_wrap().items_center().gap(px(5.)).children(btns))
            })
            .child(self.render_drawer_body(preview, palette, cx))
            .child(self.render_drawer_toolbar(
                preview,
                DrawerToolbarParams { is_compact, is_text, can_ai_text, can_open, can_reveal, ai_tags_busy, inline_tf_cap, has_overflow_menu, img_path_opt },
                palette,
                cx,
            ))
            .when(self.more_actions_open && has_overflow_menu, |drawer| {
                drawer.child(self.render_drawer_overflow_menu(
                    preview, overflow_tfs, is_compact, can_ai_text, can_open, can_reveal, img_menu, palette, cx,
                ))
            })
            .with_animation(
                ("hud-preview-drawer-anim", self.preview_open_seq),
                Animation::new(std::time::Duration::from_millis(crate::theme::ANIM_DRAWER_MS)).with_easing(ease_out_quint()),
                move |el, d| {
                    if is_compact {
                        el.opacity(0.35 + 0.65 * d)
                    } else {
                        el.left(px(indent_px + (1.0 - d) * 8.0)).opacity(0.25 + 0.75 * d)
                    }
                },
            )
    }
}
