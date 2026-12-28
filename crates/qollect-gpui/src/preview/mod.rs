//! Indented white/dark overlay Preview Drawer for `QollectHudView`.
//! Split into an on-demand submodule to keep `hud_view.rs` lean and auditable.

pub(crate) mod overlays;

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{h_flex, input::Textarea, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Context, MouseButton, ObjectFit, Role, SharedString, div, img, px};
use gpui_kit::TestSupportExt as _;
use qollect_presenter::{PresenterAction, PreviewViewModel, TransformRuleId};

use crate::hud_view::{
    QollectHudView, collapse_whitespace_snippet, resolve_preview_display_text,
};
use self::overlays::render_swatch_chip;
use crate::modals::{
    FilePreviewAction, LightboxState, parse_display_tag, render_file_preview_stage,
};
use crate::theme::{MacHudPalette, lucide_icon, text_tooltip};

pub fn transform_rule_icon(rule: TransformRuleId) -> &'static str {
    match rule {
        TransformRuleId::TimestampConvert => "clock",
        TransformRuleId::JsonPretty
        | TransformRuleId::JsonCompact
        | TransformRuleId::JsObjectToJson
        | TransformRuleId::UrlQueryToJson => "braces",
        TransformRuleId::Base64Decode | TransformRuleId::UnicodeDecode => "binary",
        TransformRuleId::JwtDecode | TransformRuleId::TokenSanitize => "key-round",
        TransformRuleId::UrlDecode => "link",
        TransformRuleId::TerminalClean
        | TransformRuleId::EnvStripExport
        | TransformRuleId::WindowsPathPosix => "terminal",
        TransformRuleId::LineNumbersStrip | TransformRuleId::GitShortHash => "file-code",
        _ => "wand-sparkles",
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
        let item_id = preview.id.clone();
        let copy_id = preview.id.clone();
        let plain_id = preview.id.clone();
        let del_id = preview.id.clone();
        let id_edit = preview.id.clone();
        let id_email = preview.id.clone();
        let id_open = preview.id.clone();
        let id_reveal = preview.id.clone();
        let share_id = preview.id.clone();
        let sum_str = collapse_whitespace_snippet(&preview.body_text, 48);
        let type_label =
            MacHudPalette::type_display_label(&preview.item_type, preview.code_language.as_deref());
        let img_path_opt = preview
            .raw_image_path
            .clone()
            .or_else(|| preview.thumbnail_path.clone())
            .filter(|p| !p.trim().is_empty());
        let is_text = matches!(preview.item_type.as_str(), "text" | "link" | "code");
        let is_file = preview.item_type == "file";
        let can_ai_text = !is_file;
        let can_open = matches!(preview.item_type.as_str(), "link" | "file");
        let can_reveal = matches!(preview.item_type.as_str(), "image" | "file");
        let delete_armed = self.pending_delete_id.as_deref() == Some(preview.id.as_str());
        let ai_tags_busy = self.in_flight_ai_tag_ids.contains(&preview.id);
        let top_px = if is_compact { 28.0 } else { 34.0 };
        let indent_px = if is_compact { 28.0 } else { 58.0 };
        let inline_tf_cap = if is_compact { 2usize } else { 4usize };
        let overflow_tfs: Vec<_> = preview.available_transforms.iter().skip(inline_tf_cap).cloned().collect();
        let has_overflow_menu = !overflow_tfs.is_empty()
            || (is_compact && (preview.has_raw_formats || can_ai_text || can_open || can_reveal || img_path_opt.is_some()));

        let id_plain_menu = plain_id.clone();
        let id_open_menu = id_open.clone();
        let id_reveal_menu = id_reveal.clone();
        let img_menu = img_path_opt.clone();
        let sum_menu = sum_str.clone();
        let id_email_menu = id_email.clone();

        v_flex()
            .id("hud-preview-pane")
            .test_support()
            .occlude()
            .absolute()
            .top(px(top_px))
            .bottom_0()
            .left(px(indent_px))
            .right_0()
            .rounded_tl(px(12.))
            .rounded_br(px(corner_r))
            .bg(palette.drawer_bg)
            .border_l_1()
            .border_t_1()
            .border_color(palette.hairline)
            .shadow(palette.drawer_shadows())
            .overflow_hidden()
            .child(
                h_flex()
                    .w_full()
                    .h(px(40.))
                    .px(px(12.))
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(palette.hairline)
                    .child(
                        h_flex()
                            .min_w_0()
                            .flex_1()
                            .items_center()
                            .gap(px(8.))
                            .overflow_hidden()
                            .child(self.render_icon_btn_tip(
                                "btn-preview-back",
                                "arrow-left",
                                "收起预览 (Esc)",
                                false,
                                palette.icon_muted,
                                palette,
                                cx.listener(|this, _, window, cx| {
                                    this.preview_drawer_open = false;
                                    this.more_actions_open = false;
                                    this.focus_root(window, cx);
                                    cx.notify();
                                }),
                            ))
                            .child(
                                h_flex()
                                    .min_w_0()
                                    .items_center()
                                    .gap(px(6.))
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .px(px(8.))
                                            .py(px(2.))
                                            .rounded(px(99.))
                                            .bg(palette.accent_soft_bg)
                                            .text_size(px(12.))
                                            .text_color(palette.accent)
                                            .child(type_label),
                                    )
                                    .when(!preview.source_app.is_empty(), |row| {
                                        row.child(div().w(px(1.)).h(px(11.)).bg(palette.input_border))
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_size(px(12.))
                                                    .text_color(palette.text_secondary)
                                                    .child(preview.source_app.clone()),
                                            )
                                    }),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(px(3.))
                            .when_some(img_path_opt.clone(), |row, p| {
                                let lb_id = preview.id.clone();
                                row.child(self.render_icon_btn_tip(
                                    "btn-preview-lightbox",
                                    "maximize-2",
                                    "全屏查看大图",
                                    false,
                                    palette.icon_muted,
                                    palette,
                                    cx.listener(move |t, _, w, cx| {
                                        t.lightbox = Some(LightboxState::new(lb_id.clone(), p.clone()));
                                        t.focus_root(w, cx);
                                        cx.notify();
                                    }),
                                ))
                            })
                            .child(self.render_icon_btn_tip(
                                "btn-preview-paste",
                                "copy",
                                "复制（不关窗）",
                                false,
                                palette.icon_muted,
                                palette,
                                cx.listener(move |this, _, window, cx| {
                                    this.dispatch_intent(
                                        PresenterAction::CopyItemOnly {
                                            item_id: copy_id.clone(),
                                            plain_text_only: false,
                                        },
                                        window,
                                        cx,
                                    );
                                }),
                            ))
                            .child(self.render_icon_btn_tip(
                                "btn-preview-fav",
                                "star",
                                if preview.is_collection_favorite { "取消收藏 (Alt+F)" } else { "加入收藏 (Alt+F)" },
                                preview.is_collection_favorite,
                                if preview.is_collection_favorite {
                                    palette.favorite_gold
                                } else {
                                    palette.icon_muted
                                },
                                palette,
                                cx.listener(move |this, _, window, cx| {
                                    this.dispatch_intent(
                                        PresenterAction::ToggleCollectionFavorite {
                                            item_id: Some(item_id.clone()),
                                        },
                                        window,
                                        cx,
                                    );
                                }),
                            ))
                            .child(
                                div()
                                    .id("btn-preview-delete")
                                    .test_support()
                                    .w(px(26.))
                                    .h(px(26.))
                                    .rounded(px(8.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .tooltip(text_tooltip(if delete_armed {
                                        "再点一次确认删除"
                                    } else {
                                        "删除此条记录"
                                    }))
                                    .when(delete_armed, |d| d.bg(palette.danger_hover_bg))
                                    .hover(|s| s.bg(palette.danger_hover_bg))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.arm_or_confirm_delete(
                                            Some(del_id.clone()),
                                            false,
                                            window,
                                            cx,
                                        )
                                    }))
                                    .child(lucide_icon(
                                        "trash",
                                        13.0,
                                        if delete_armed {
                                            palette.danger_fg
                                        } else {
                                            palette.icon_muted
                                        },
                                    )),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .px(px(14.))
                    .pt(px(6.))
                    .pb(px(3.))
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(4.))
                            .when_some(preview.code_language.clone(), |r, lang| {
                                r.child(
                                    div()
                                        .px(px(6.))
                                        .py(px(1.))
                                        .rounded(px(99.))
                                        .bg(palette.accent_soft_bg)
                                        .text_size(px(10.5))
                                        .font_semibold()
                                        .text_color(palette.accent)
                                        .child(lang.to_uppercase()),
                                )
                            })
                            .children(preview.tags.iter().enumerate().map(|(t_ix, raw_t)| {
                                let (lbl, is_ai) = parse_display_tag(raw_t);
                                let filter_tag = lbl.to_string();
                                let item_id_rem = preview.id.clone();
                                let remaining_tags: Vec<String> = preview
                                    .tags
                                    .iter()
                                    .enumerate()
                                    .filter(|(i, _)| *i != t_ix)
                                    .map(|(_, s)| s.clone())
                                    .collect();
                                h_flex()
                                    .id(("preview-tag-chip", t_ix))
                                    .px(px(6.))
                                    .py(px(1.5))
                                    .gap(px(3.))
                                    .items_center()
                                    .rounded(px(99.))
                                    .bg(if is_ai { palette.input_bg } else { palette.chip_bg })
                                    .border_1()
                                    .border_color(palette.hairline)
                                    .text_size(px(10.5))
                                    .text_color(palette.text_secondary)
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |t, _, w, cx| {
                                        t.preview_drawer_open = false;
                                        t.focus_root(w, cx);
                                        t.dispatch_intent(
                                            PresenterAction::ToggleTagFilter(filter_tag.clone()),
                                            w,
                                            cx,
                                        );
                                    }))
                                    .when(is_ai, |r| {
                                        r.child(lucide_icon("sparkles", 9.0, palette.text_tertiary))
                                    })
                                    .child(lbl.to_string())
                                    .child(
                                        div()
                                            .id(("preview-tag-del", t_ix))
                                            .cursor_pointer()
                                            .hover(|s| s.text_color(palette.danger_fg))
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation()
                                            })
                                            .on_click(cx.listener(move |t, _, w, cx| {
                                                cx.stop_propagation();
                                                t.dispatch_intent(
                                                    PresenterAction::SetItemTags {
                                                        item_id: item_id_rem.clone(),
                                                        tags: remaining_tags.clone(),
                                                    },
                                                    w,
                                                    cx,
                                                );
                                            }))
                                            .child(lucide_icon("x", 9.0, palette.text_tertiary)),
                                    )
                            })),
                    )
                    .child(self.render_icon_btn_tip(
                        "btn-preview-tag",
                        "plus",
                        "管理标签 (T)",
                        false,
                        palette.icon_muted,
                        palette,
                        cx.listener(|this, _, window, cx| {
                            this.dispatch_intent(PresenterAction::RequestQuickTag, window, cx);
                        }),
                    )),
            )
            .when_some(
                preview
                    .user_note
                    .as_ref()
                    .filter(|n| !n.trim().is_empty())
                    .cloned(),
                |col, note| {
                    col.child(
                        h_flex()
                            .id("hud-preview-note-banner")
                            .mx(px(14.))
                            .mb(px(4.))
                            .px(px(9.))
                            .py(px(5.))
                            .gap(px(6.))
                            .items_center()
                            .rounded(px(8.))
                            .bg(palette.accent_soft_bg)
                            .cursor_pointer()
                            .tooltip(text_tooltip("点击编辑备注 (F2)"))
                            .on_click(cx.listener(|t, _, w, cx| {
                                t.dispatch_intent(PresenterAction::RequestQuickNote, w, cx)
                            }))
                            .child(lucide_icon("sticky-note", 11.5, palette.accent))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(12.))
                                    .text_color(palette.text_primary)
                                    .child(note),
                            ),
                    )
                },
            )
            .when_some(preview.active_transform_id, |col, active_id| {
                let lbl = active_id.label(&self.snapshot.language);
                col.child(
                    h_flex()
                        .id("btn-preview-reset-transform")
                        .test_support()
                        .mx(px(14.))
                        .mb(px(4.))
                        .px(px(9.))
                        .py(px(3.))
                        .items_center()
                        .justify_between()
                        .rounded(px(7.))
                        .bg(palette.accent_soft_bg)
                        .cursor_pointer()
                        .on_click(cx.listener(|t, _, w, cx| {
                            t.dispatch_intent(
                                PresenterAction::TogglePreviewTransform { rule_id: None },
                                w,
                                cx,
                            )
                        }))
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(palette.accent)
                                .child(format!("已转换预览：{lbl}")),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(palette.accent)
                                .child("切回原文"),
                        ),
                )
            })
            .when_some(preview.color_swatch.as_ref(), |col, swatch| {
                let specs = [
                    ("btn-swatch-hex", swatch.hex.clone()),
                    ("btn-swatch-rgb", swatch.rgb.clone()),
                    ("btn-swatch-hsl", swatch.hsl.clone()),
                ];
                col.child(
                    h_flex()
                        .px(px(14.))
                        .pb(px(4.))
                        .items_center()
                        .gap(px(6.))
                        .child(render_swatch_chip(swatch, cx))
                        .children(specs.into_iter().map(|(id, val)| {
                            let click_val = val.clone();
                            div()
                                .id(id)
                                .test_support()
                                .px(px(7.))
                                .py(px(2.))
                                .rounded(px(99.))
                                .bg(palette.chip_bg)
                                .text_size(px(11.5))
                                .text_color(palette.text_secondary)
                                .cursor_pointer()
                                .tooltip(text_tooltip("点击复制色值"))
                                .hover(|s| s.bg(palette.accent_soft_bg))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.dispatch_intent(
                                        PresenterAction::PasteQuickEntity {
                                            value: click_val.clone(),
                                        },
                                        window,
                                        cx,
                                    );
                                }))
                                .child(val)
                        })),
                )
            })
            .when(!preview.quick_entities.is_empty(), |col| {
                let btns: Vec<_> = preview
                    .quick_entities
                    .iter()
                    .enumerate()
                    .map(|(ix, e)| {
                        self.render_quick_entity_button(("preview-entity", ix), e, false, palette, cx)
                    })
                    .collect();
                col.child(
                    h_flex()
                        .px(px(14.))
                        .pb(px(4.))
                        .flex_wrap()
                        .items_center()
                        .gap(px(5.))
                        .children(btns),
                )
            })
            .child(self.render_drawer_body(preview, palette, cx))
            .child(
                h_flex()
                    .w_full()
                    .px(px(14.))
                    .pb(px(5.))
                    .justify_end()
                    .text_size(px(10.5))
                    .text_color(palette.text_tertiary)
                    .child(preview.time_label.clone()),
            )
            .child(
                h_flex()
                    .id("hud-preview-transforms")
                    .test_support()
                    .w_full()
                    .h(px(if is_compact { 34.0 } else { 38.0 }))
                    .px(px(if is_compact { 6.0 } else { 10.0 }))
                    .items_center()
                    .justify_between()
                    .gap(px(if is_compact { 2.0 } else { 3.0 }))
                    .overflow_hidden()
                    .border_t_1()
                    .border_color(palette.hairline)
                    .child(
                        h_flex()
                            .min_w_0()
                            .flex_1()
                            .items_center()
                            .gap(px(if is_compact { 2.0 } else { 3.0 }))
                            .overflow_hidden()
                            .children(preview.available_transforms.iter().take(inline_tf_cap).enumerate().map(
                                |(ix, opt)| {
                                    let rule_id = opt.id;
                                    let is_prev = preview.active_transform_id == Some(rule_id);
                                    let tip = if is_prev {
                                        format!("切回原文（当前：{}）", opt.label)
                                    } else {
                                        format!("转换并复制：{}", opt.label)
                                    };
                                    self.render_icon_btn_sized(
                                        ("preview-transform-toggle", ix),
                                        transform_rule_icon(rule_id),
                                        tip,
                                        is_prev,
                                        if is_prev { palette.accent } else { palette.icon_muted },
                                        is_compact,
                                        palette,
                                        cx.listener(move |this, _, window, cx| {
                                            this.dispatch_intent(
                                                PresenterAction::PreviewAndCopyTransform { rule_id },
                                                window,
                                                cx,
                                            );
                                        }),
                                    )
                                },
                            ))
                            .when(!is_compact && preview.has_raw_formats, |row| {
                                row.child(self.render_icon_btn_tip(
                                    "btn-preview-plain",
                                    "clipboard-type",
                                    "复制纯文本（去除格式）",
                                    false,
                                    palette.icon_muted,
                                    palette,
                                    cx.listener(move |this, _, window, cx| {
                                        this.dispatch_intent(
                                            PresenterAction::CopyItemOnly {
                                                item_id: plain_id.clone(),
                                                plain_text_only: true,
                                            },
                                            window,
                                            cx,
                                        );
                                    }),
                                ))
                            })
                            .when(can_ai_text, |row| {
                                row.child(self.render_icon_btn_sized(
                                    "btn-preview-ai-assistant",
                                    "bot",
                                    "AI 随手助手（总结/润色/翻译）",
                                    self.ai_modal.is_some(),
                                    if self.ai_modal.is_some() { palette.accent } else { palette.icon_muted },
                                    is_compact,
                                    palette,
                                    cx.listener(|this, _, window, cx| {
                                        this.open_ai_assistant_for_preview(window, cx)
                                    }),
                                ))
                                .when(!is_compact, |r| {
                                    r.child(self.render_icon_btn_tip(
                                        "btn-preview-ai-tags",
                                        if ai_tags_busy { "loader-circle" } else { "sparkles" },
                                        if ai_tags_busy { "AI 标签生成中..." } else { "AI 自动生成标签与标题" },
                                        ai_tags_busy,
                                        if ai_tags_busy { palette.accent } else { palette.icon_muted },
                                        palette,
                                        cx.listener(|this, _, window, cx| {
                                            this.trigger_ai_tags_for_preview(window, cx)
                                        }),
                                    ))
                                })
                            })
                            .when(is_text, |row| {
                                row.child(self.render_icon_btn_sized(
                                    "btn-preview-edit-raw",
                                    "pencil",
                                    "编辑原文",
                                    false,
                                    palette.icon_muted,
                                    is_compact,
                                    palette,
                                    cx.listener(move |this, _, window, cx| {
                                        let p = Arc::clone(&this.presenter);
                                        let (id, id2) = (id_edit.clone(), id_edit.clone());
                                        cx.spawn_in(window, async move |t, cx| {
                                            let r = cx
                                                .background_executor()
                                                .spawn(async move {
                                                    qollect_core::async_rt::block_on(async move {
                                                        p.load_full_item_content(&id).await
                                                    })
                                                })
                                                .await;
                                            let _ = t.update_in(cx, |v, w, cx| match r {
                                                Ok(full) => {
                                                    v.open_text_editor_modal(Some(id2), full, w, cx)
                                                }
                                                Err(e) => v.show_toast(e, w, cx),
                                            });
                                        })
                                        .detach();
                                    }),
                                ))
                            })
                            .child(self.render_icon_btn_sized(
                                "btn-preview-note",
                                "sticky-note",
                                "编辑备注 (F2)",
                                preview.user_note.is_some(),
                                if preview.user_note.is_some() { palette.accent } else { palette.icon_muted },
                                is_compact,
                                palette,
                                cx.listener(|this, _, window, cx| {
                                    this.dispatch_intent(PresenterAction::RequestQuickNote, window, cx)
                                }),
                            ))
                            .when(!is_compact, |row| {
                                row.child(self.render_icon_btn_tip(
                                    "btn-preview-email",
                                    "mail",
                                    "发到邮箱",
                                    false,
                                    palette.icon_muted,
                                    palette,
                                    cx.listener({
                                        let sum = sum_str.clone();
                                        move |this, _, window, cx| {
                                            this.open_email_modal_for_item(
                                                id_email.clone(),
                                                sum.clone(),
                                                window,
                                                cx,
                                            )
                                        }
                                    }),
                                ))
                            })
                            .child(self.render_icon_btn_sized(
                                "btn-preview-share",
                                "share-2",
                                "生成二维码 / 加密分享",
                                self.share_modal.is_some(),
                                if self.share_modal.is_some() { palette.accent } else { palette.icon_muted },
                                is_compact,
                                palette,
                                cx.listener(move |this, _, window, cx| {
                                    this.open_share_modal_for_item(
                                        share_id.clone(),
                                        sum_str.clone(),
                                        window,
                                        cx,
                                    );
                                }),
                            )),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(px(if is_compact { 2.0 } else { 3.0 }))
                            .when(!is_compact, |row| {
                                row.when_some(img_path_opt, |r, path| {
                                    r.child(self.render_icon_btn_tip(
                                        "btn-preview-save-img",
                                        "download",
                                        "另存原图到下载目录",
                                        false,
                                        palette.icon_muted,
                                        palette,
                                        cx.listener(move |t, _, w, cx| {
                                            t.save_image_to_downloads(path.clone(), w, cx);
                                        }),
                                    ))
                                })
                                .when(can_open, |r| {
                                    r.child(self.render_icon_btn_tip(
                                        "btn-preview-open-target",
                                        "external-link",
                                        if preview.item_type == "link" { "在浏览器打开链接" } else { "打开文件" },
                                        false,
                                        palette.icon_muted,
                                        palette,
                                        cx.listener(move |this, _, window, cx| {
                                            this.dispatch_intent(
                                                PresenterAction::OpenItemTarget { item_id: id_open.clone() },
                                                window,
                                                cx,
                                            );
                                        }),
                                    ))
                                })
                                .when(can_reveal, |r| {
                                    r.child(self.render_icon_btn_tip(
                                        "btn-preview-reveal",
                                        "folder-open",
                                        "在文件夹中显示",
                                        false,
                                        palette.icon_muted,
                                        palette,
                                        cx.listener(move |this, _, window, cx| {
                                            this.dispatch_intent(
                                                PresenterAction::RevealItemInFolder { item_id: id_reveal.clone() },
                                                window,
                                                cx,
                                            );
                                        }),
                                    ))
                                })
                            })
                            .when(has_overflow_menu, |row| {
                                row.child(self.render_icon_btn_sized(
                                    "btn-preview-more",
                                    "ellipsis",
                                    "更多操作",
                                    self.more_actions_open,
                                    if self.more_actions_open { palette.accent } else { palette.icon_muted },
                                    is_compact,
                                    palette,
                                    cx.listener(|this, _, _, cx| {
                                        this.more_actions_open = !this.more_actions_open;
                                        cx.notify();
                                    }),
                                ))
                            }),
                    ),
            )
            .when(self.more_actions_open && has_overflow_menu, |drawer| {
                let menu_btn = |id: (&'static str, usize), icon: &'static str, lbl: String, on_click: Box<dyn Fn(&mut Self, &mut gpui_kit::Window, &mut Context<Self>)>, cx: &mut Context<Self>| {
                    h_flex()
                        .id(id)
                        .w_full()
                        .h(px(26.))
                        .px(px(8.))
                        .gap(px(6.))
                        .items_center()
                        .rounded(px(6.))
                        .cursor_pointer()
                        .text_size(px(11.5))
                        .text_color(palette.text_primary)
                        .hover(|s| s.bg(palette.hover_pill_bg))
                        .on_click(cx.listener(move |t, _, w, cx| {
                            t.more_actions_open = false;
                            on_click(t, w, cx);
                            cx.notify();
                        }))
                        .child(lucide_icon(icon, 12.0, palette.icon_muted))
                        .child(div().truncate().child(lbl))
                };
                let mut rows: Vec<gpui_kit::AnyElement> = Vec::new();
                for (ix, opt) in overflow_tfs.into_iter().enumerate() {
                    let rule_id = opt.id;
                    rows.push(
                        menu_btn(
                            ("preview-more-tf", ix),
                            transform_rule_icon(rule_id),
                            format!("转换：{}", opt.label),
                            Box::new(move |t, w, cx| {
                                t.dispatch_intent(PresenterAction::PreviewAndCopyTransform { rule_id }, w, cx);
                            }),
                            cx,
                        )
                        .into_any_element(),
                    );
                }
                if is_compact && preview.has_raw_formats {
                    let pid = id_plain_menu.clone();
                    rows.push(menu_btn(("preview-more-act", 1), "clipboard-type", "复制纯文本".into(), Box::new(move |t, w, cx| {
                        t.dispatch_intent(PresenterAction::CopyItemOnly { item_id: pid.clone(), plain_text_only: true }, w, cx);
                    }), cx).into_any_element());
                }
                if is_compact && can_ai_text {
                    rows.push(menu_btn(("preview-more-act", 2), "sparkles", "AI 生成标签".into(), Box::new(|t, w, cx| {
                        t.trigger_ai_tags_for_preview(w, cx);
                    }), cx).into_any_element());
                    let eid = id_email_menu.clone();
                    let esum = sum_menu.clone();
                    rows.push(menu_btn(("preview-more-act", 3), "mail", "发到邮箱".into(), Box::new(move |t, w, cx| {
                        t.open_email_modal_for_item(eid.clone(), esum.clone(), w, cx);
                    }), cx).into_any_element());
                }
                if is_compact {
                    if let Some(p) = img_menu.clone() {
                        rows.push(menu_btn(("preview-more-act", 4), "download", "另存原图".into(), Box::new(move |t, w, cx| {
                            t.save_image_to_downloads(p.clone(), w, cx);
                        }), cx).into_any_element());
                    }
                    if can_open {
                        let oid = id_open_menu.clone();
                        let lbl = if preview.item_type == "link" { "打开链接" } else { "打开文件" };
                        rows.push(menu_btn(("preview-more-act", 5), "external-link", lbl.into(), Box::new(move |t, w, cx| {
                            t.dispatch_intent(PresenterAction::OpenItemTarget { item_id: oid.clone() }, w, cx);
                        }), cx).into_any_element());
                    }
                    if can_reveal {
                        let rid = id_reveal_menu.clone();
                        rows.push(menu_btn(("preview-more-act", 6), "folder-open", "所在文件夹".into(), Box::new(move |t, w, cx| {
                            t.dispatch_intent(PresenterAction::RevealItemInFolder { item_id: rid.clone() }, w, cx);
                        }), cx).into_any_element());
                    }
                }
                drawer.child(
                    v_flex()
                        .id("hud-preview-more-menu")
                        .occlude()
                        .absolute()
                        .bottom(px(if is_compact { 38.0 } else { 42.0 }))
                        .right(px(8.))
                        .w(px(164.))
                        .p(px(4.))
                        .gap(px(1.))
                        .rounded(px(9.))
                        .bg(palette.drawer_bg)
                        .border_1()
                        .border_color(palette.input_border)
                        .shadow(palette.drawer_shadows())
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .children(rows),
                )
            })
    }

    fn render_drawer_body(
        &self,
        preview: &PreviewViewModel,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let preview_img_path = preview
            .raw_image_path
            .as_deref()
            .or(preview.thumbnail_path.as_deref())
            .filter(|p| !p.trim().is_empty());
        if let Some(img_path) = preview_img_path {
            let fg_muted = palette.text_tertiary;
            let is_visible = self.snapshot.is_panel_visible;
            let ocr_clean = preview
                .ocr_text
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
            let lb_id = preview.id.clone();
            let lb_path = img_path.to_string();
            let ocr_item_id = preview.id.clone();
            let ocr_busy = self.in_flight_ocr_ids.contains(&preview.id);
            return v_flex()
                .id("hud-preview-image-stage")
                .test_support()
                .flex_1()
                .w_full()
                .px(px(14.))
                .py(px(4.))
                .gap_2()
                .overflow_hidden()
                .child(
                    div()
                        .id("hud-preview-image-box")
                        .test_support()
                        .flex_1()
                        .w_full()
                        .min_h(px(150.))
                        .rounded(px(8.))
                        .bg(palette.input_bg)
                        .overflow_hidden()
                        .cursor_pointer()
                        .on_click(cx.listener(move |t, _, _, cx| {
                            t.lightbox = Some(LightboxState::new(lb_id.clone(), lb_path.clone()));
                            cx.notify();
                        }))
                        .when(is_visible, |box_el| {
                            box_el.child(
                                img(PathBuf::from(img_path))
                                    .image_cache(&self.image_cache)
                                    .id("hud-preview-image")
                                    .size_full()
                                    .rounded(px(8.))
                                    .object_fit(ObjectFit::Contain)
                                    .with_loading(move || {
                                        div()
                                            .size_full()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_size(px(12.))
                                            .text_color(fg_muted)
                                            .child("正在解码原图...")
                                            .into_any_element()
                                    })
                                    .with_fallback(move || {
                                        div()
                                            .id("hud-preview-image-fallback")
                                            .size_full()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_size(px(12.))
                                            .text_color(fg_muted)
                                            .child("原图文件不存在或已被清理")
                                            .into_any_element()
                                    }),
                            )
                        }),
                )
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_end()
                        .gap(px(5.))
                        .when(ocr_busy, |r| {
                            r.child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(palette.accent)
                                    .child("正在识别文字..."),
                            )
                        })
                        .child(self.render_icon_btn_tip(
                            "btn-preview-run-ocr",
                            if ocr_busy { "loader-circle" } else { "scan-text" },
                            if ocr_busy { "正在 OCR 识别..." } else { "OCR 提取图片文字" },
                            ocr_busy || ocr_clean.is_some(),
                            if ocr_busy || ocr_clean.is_some() {
                                palette.accent
                            } else {
                                palette.icon_muted
                            },
                            palette,
                            cx.listener(move |t, _, w, cx| {
                                t.trigger_ocr_for_item_id(ocr_item_id.clone(), w, cx);
                            }),
                        ))
                        .when_some(ocr_clean.clone(), |row, ocr_copy| {
                            row.child(self.render_icon_btn_tip(
                                "btn-preview-copy-ocr",
                                "copy",
                                "复制 OCR 文字",
                                false,
                                palette.accent,
                                palette,
                                cx.listener(move |t, _, w, cx| {
                                    let mgr = Arc::clone(t.presenter.manager());
                                    let txt = ocr_copy.clone();
                                    cx.spawn_in(w, async move |this, cx| {
                                        let _ = cx
                                            .background_executor()
                                            .spawn(async move {
                                                qollect_core::async_rt::block_on(async move {
                                                    mgr.copy_plain_text(&txt).await
                                                })
                                            })
                                            .await;
                                        let _ = this.update_in(cx, |v, w, cx| {
                                            v.show_toast("已复制 OCR 文本".to_string(), w, cx)
                                        });
                                    })
                                    .detach();
                                }),
                            ))
                        }),
                )
                .when_some(ocr_clean, |col, ocr| {
                    col.child(
                        v_flex()
                            .id("hud-preview-ocr-drawer")
                            .role(Role::Region)
                            .test_support()
                            .aria_label(SharedString::from(ocr.clone()))
                            .w_full()
                            .max_h(px(140.))
                            .p(px(8.))
                            .gap(px(4.))
                            .rounded(px(8.))
                            .bg(palette.input_bg)
                            .overflow_y_scroll()
                            .child(div().text_size(px(10.5)).text_color(palette.accent).child("OCR"))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(palette.text_primary)
                                    .child(ocr),
                            ),
                    )
                })
                .into_any_element();
        }
        if preview.item_type == "file" {
            return render_file_preview_stage(
                &preview.file_entries,
                palette,
                cx,
                |view, act, window, cx| match act {
                    FilePreviewAction::Open(p) => {
                        cx.spawn_in(window, async move |this, cx| {
                            let res = cx
                                .background_executor()
                                .spawn(async move {
                                    qollect_core::core::safe_open::open_local_file_safely(&p)
                                })
                                .await;
                            if let Err(e) = res {
                                let _ = this.update_in(cx, |v, w, cx| v.show_toast(e, w, cx));
                            }
                        })
                        .detach();
                    }
                    FilePreviewAction::Reveal(p) => {
                        cx.spawn_in(window, async move |this, cx| {
                            let res = cx
                                .background_executor()
                                .spawn(async move {
                                    qollect_core::core::safe_open::reveal_path_in_explorer(
                                        std::path::Path::new(&p),
                                    )
                                })
                                .await;
                            if let Err(e) = res {
                                let _ = this.update_in(cx, |v, w, cx| v.show_toast(e, w, cx));
                            }
                        })
                        .detach();
                    }
                    FilePreviewAction::CopyPath(p) => {
                        let mgr = Arc::clone(view.presenter.manager());
                        cx.spawn_in(window, async move |this, cx| {
                            let _ = cx
                                .background_executor()
                                .spawn(async move {
                                    qollect_core::async_rt::block_on(async move {
                                        mgr.copy_plain_text(&p).await
                                    })
                                })
                                .await;
                            let _ = this.update_in(cx, |v, w, cx| {
                                v.show_toast("已复制文件路径".to_string(), w, cx)
                            });
                        })
                        .detach();
                    }
                },
            );
        }
        let display_text = resolve_preview_display_text(preview);
        let is_truncated = preview.is_render_truncated
            && self.expanded_preview_id.as_deref() != Some(preview.id.as_str());
        let is_code = preview.code_language.is_some();
        let expand_id = preview.id.clone();
        v_flex()
            .id("hud-preview-body")
            .test_support()
            .aria_label(SharedString::from(display_text))
            .flex_1()
            .w_full()
            .px(px(12.))
            .py(px(4.))
            .gap(px(4.))
            .overflow_hidden()
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .overflow_hidden()
                    .when(is_code, |d| d.font_family("Consolas"))
                    .child(
                        Textarea::new(&self.preview_textarea)
                            .readonly(true)
                            .appearance(false)
                            .bordered(false)
                            .h_full(),
                    ),
            )
            .when(is_truncated, |col| {
                col.child(
                    h_flex()
                        .id("btn-preview-expand-full")
                        .w_full()
                        .py(px(3.))
                        .gap(px(4.))
                        .rounded(px(6.))
                        .bg(palette.accent_soft_bg)
                        .items_center()
                        .justify_center()
                        .text_size(px(10.5))
                        .text_color(palette.accent)
                        .cursor_pointer()
                        .on_click(cx.listener(move |t, _, w, cx| {
                            t.expand_truncated_preview(expand_id.clone(), w, cx)
                        }))
                        .child(lucide_icon("chevrons-down", 12.0, palette.accent))
                        .child("展开"),
                )
            })
            .into_any_element()
    }
}
