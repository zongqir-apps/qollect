//! In-place Note/QuickNote overlays, card color strip, thumbnails, and rich card body helpers.

use std::path::PathBuf;

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{
    ActiveTheme as _, h_flex,
    input::{Input, Textarea},
    v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::TestSupportExt as _;
use gpui_kit::{App, Context, Hsla, MouseButton, ObjectFit, WindowControlArea, div, img, px, rgba};
use qollect_presenter::{
    CardViewModel, ColorSwatch, PresenterAction, TransformContext, TransformRuleId,
    resolve_matching_transforms, update_ui_layout_prefs,
};

use crate::hud_view::{QollectHudView, QuickNoteModal, QuickNoteOverlayEditor};
use crate::keymap::{HUD_QUICK_NOTE_CONTEXT, HudSaveQuickNote, HudSmartEscape};
use crate::theme::{
    CARD_BG_PRESETS, MacHudPalette, QuickNoteThemeId, card_bg_swatch_check_color, lucide_icon,
    rgba_alpha, text_tooltip,
};

impl QollectHudView {
    /// Unified soft centered floating modal for Note (`F2`) editing.
    pub(crate) fn render_overlay_bar(
        &self,
        overlay: &QuickNoteOverlayEditor,
        corner_r: f32,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let item_id_for_save = overlay.item_id.clone();
        let input_for_save = overlay.input.clone();
        let item_id_for_key = overlay.item_id.clone();
        let input_for_key = overlay.input.clone();
        div()
            .id("hud-quick-overlay")
            .key_context(HUD_QUICK_NOTE_CONTEXT)
            .occlude()
            .absolute()
            .inset_0()
            .size_full()
            .rounded(px(corner_r))
            .bg(rgba_alpha(0x000000, if palette.is_dark { 0.36 } else { 0.16 }))
            .flex()
            .items_center()
            .justify_center()
            .px(px(16.))
            .on_action(cx.listener(|t, _: &HudSmartEscape, w, cx| {
                cx.stop_propagation();
                t.close_overlay(w, cx);
            }))
            .on_action(cx.listener(move |t, _: &HudSaveQuickNote, w, cx| {
                cx.stop_propagation();
                let val = input_for_key.read(cx).value().to_string();
                t.commit_note_overlay(item_id_for_key.clone(), val, w, cx);
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(|t, _, w, cx| {
                cx.stop_propagation();
                t.close_overlay(w, cx);
            }))
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(320.))
                    .p(px(14.))
                    .gap(px(10.))
                    .rounded(px(12.))
                    .bg(palette.drawer_bg)
                    .border_1()
                    .border_color(palette.input_border)
                    .shadow(palette.drawer_shadows())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(div().text_size(px(13.)).font_semibold().text_color(palette.text_primary).child("备注"))
                            .child(
                                div()
                                    .id("btn-overlay-cancel")
                                    .test_support()
                                    .w(px(24.))
                                    .h(px(24.))
                                    .rounded(px(99.))
                                    .bg(palette.chip_bg)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .tooltip(text_tooltip("关闭 (Esc)"))
                                    .hover(|s| s.bg(palette.hover_pill_bg))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                    .on_click(cx.listener(|t, _, w, cx| {
                                        cx.stop_propagation();
                                        t.close_overlay(w, cx);
                                    }))
                                    .child(lucide_icon("x", 12.0, palette.text_secondary)),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(32.))
                            .px(px(9.))
                            .rounded(px(8.))
                            .bg(palette.input_bg)
                            .border_1()
                            .border_color(palette.input_border)
                            .flex()
                            .items_center()
                            .child(Input::new(&overlay.input).id("hud-overlay-input").aria_label("备注").appearance(false).bordered(false).w_full()),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_end()
                            .pt(px(2.))
                            .child(
                                div()
                                    .id("btn-overlay-save")
                                    .test_support()
                                    .h(px(26.))
                                    .px(px(14.))
                                    .rounded(px(99.))
                                    .bg(palette.accent)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .tooltip(text_tooltip("保存备注 (Enter / Ctrl+Enter)"))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                    .on_click(cx.listener(move |t, _, w, cx| {
                                        cx.stop_propagation();
                                        let val = input_for_save.read(cx).value().to_string();
                                        t.commit_note_overlay(item_id_for_save.clone(), val, w, cx);
                                    }))
                                    .child(lucide_icon("check", 13.0, palette.text_on_accent)),
                            ),
                    ),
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
                let swatch_bg = if *bg_id == "default" && palette.is_dark {
                    rgba_alpha(0x3A3A40, 1.0)
                } else {
                    rgba_alpha(*hex, 1.0)
                };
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
                                .child("加载图片...")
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
                                .child("[图片]")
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
        let (card_bg, card_fg, card_muted) = modal.theme.resolve(palette.is_dark, self.glass_opacity);
        let has_content = !modal.textarea.read(cx).value().trim().is_empty();
        let circle_bg = if palette.is_dark { rgba_alpha(0xFFFFFF, 0.08) } else { rgba_alpha(0xFFFFFF, 0.56) };
        let header_title = if modal.editing_item_id.is_some() {
            "编辑原文"
        } else {
            "快捷记录 · 自动保存到收藏夹"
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
                    .child(div().text_size(px(12.)).font_semibold().text_color(card_muted).child(header_title))
                    .child(div().flex_1().h_full().window_control_area(WindowControlArea::Drag))
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(6.))
                            .when(modal.editing_item_id.is_none(), |row| {
                                row.child(
                                    circle_btn("btn-quick-note-palette", "palette")
                                        .tooltip(text_tooltip("切换笔记颜色"))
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
                                    .tooltip(text_tooltip("关闭返回 (Esc)"))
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
                    .child(div().text_size(px(10.5)).text_color(card_muted).child("Ctrl+Enter 保存 · Enter 换行 · Esc 返回"))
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
                            .font_semibold()
                            .text_color(palette.text_on_accent)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.submit_quick_note_modal(window, cx);
                            }))
                            .child("保存"),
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
                            let check_fg = if matches!(theme_id, QuickNoteThemeId::Default | QuickNoteThemeId::Amber) && !palette.is_dark {
                                rgba_alpha(0x1D1D1F, 0.92)
                            } else {
                                palette.text_on_accent
                            };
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
                                    let dir = this.presenter.manager().data_dir().to_path_buf();
                                    let bg_str = theme_id.id().to_string();
                                    qollect_core::async_rt::spawn(async move {
                                        let _ = tokio::task::spawn_blocking(move || {
                                            update_ui_layout_prefs(&dir, |prefs| {
                                                prefs.quick_note_bg = Some(bg_str);
                                            });
                                        }).await;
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

pub(crate) fn render_rich_card_body(
    card: &CardViewModel,
    fallback: &str,
    body_px: f32,
    palette: &MacHudPalette,
    cx: &App,
) -> gpui_kit::AnyElement {
    if let Some(ref link) = card.link_summary {
        let primary = card.ai_title.as_deref().unwrap_or(&link.domain).to_string();
        let sub = if card.ai_title.is_some() {
            format!("{}{}", link.domain, link.path)
        } else {
            link.path.clone()
        };
        return h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap(px(5.))
            .overflow_hidden()
            .child(div().flex_shrink_0().max_w(px(160.)).truncate().text_size(px(body_px)).font_semibold().text_color(palette.text_primary).child(primary))
            .when(!sub.is_empty(), |r| r.child(div().flex_1().min_w_0().truncate().text_size(px((body_px - 1.0).max(10.5))).text_color(palette.text_tertiary).child(sub)))
            .into_any_element();
    }
    if let Some(ref f) = card.file_summary {
        let icon = qollect_presenter::file_icon_for_ext(f.primary_ext.as_deref(), f.primary_is_dir);
        return h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap(px(6.))
            .overflow_hidden()
            .child(lucide_icon(icon, 13.0, palette.accent))
            .child(div().flex_1().min_w_0().truncate().text_size(px(body_px)).text_color(palette.text_primary).child(f.primary_name.clone()))
            .when_some(f.primary_ext.clone(), |r, ext| {
                r.child(div().flex_shrink_0().px(px(4.5)).py(px(0.5)).rounded(px(99.)).bg(palette.chip_bg).text_size(px(10.5)).text_color(palette.text_tertiary).child(ext))
            })
            .when(f.total_count > 1, |r| {
                r.child(div().flex_shrink_0().px(px(5.)).py(px(0.5)).rounded(px(99.)).bg(palette.accent_soft_bg).text_size(px(10.5)).text_color(palette.accent).child(format!("+{}", f.total_count - 1)))
            })
            .into_any_element();
    }
    let is_code = card.code_language.is_some();
    h_flex()
        .w_full()
        .min_w_0()
        .items_center()
        .gap(px(6.))
        .overflow_hidden()
        .when_some(card.color_swatch.as_ref(), |row, swatch| row.child(render_swatch_chip(swatch, cx)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(body_px))
                .when(is_code, |d| d.font_family("Consolas"))
                .text_color(if fallback.is_empty() { palette.text_tertiary } else { palette.text_primary })
                .child(if fallback.is_empty() { "（空白记录）".to_string() } else { fallback.to_string() }),
        )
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
        .w(px(15.))
        .h(px(15.))
        .rounded(px(4.))
        .border_1()
        .border_color(cx.theme().border)
        .bg(swatch_to_hsla(swatch))
}

/// Lightweight `?` / `F1` shortcut cheatsheet overlay (~45 LOC).
pub(crate) fn render_shortcut_help_overlay(
    corner_r: f32,
    palette: &MacHudPalette,
    cx: &mut Context<QollectHudView>,
) -> impl IntoElement {
    let rows = [
        ("↑ / ↓ · Ctrl+J/K", "上下移动焦点"),
        ("Enter / 双击", "自动粘贴到上一窗口"),
        ("Shift+Enter", "纯文本粘贴（去格式）"),
        ("Ctrl+C", "仅复制（不隐藏窗口）"),
        ("单击卡片", "打开 / 切换预览抽屉"),
        ("Tab", "切换「历史 / 收藏」"),
        ("/ · Ctrl+F", "聚焦搜索框（支持 #标签）"),
        ("F2 / T", "快速备注 / 管理标签"),
        ("Alt+F / Del×2", "收藏 / 二次确认删除"),
        ("Ctrl+M / Alt+D", "切换 320×450 ↔ 480×560"),
        ("Ctrl+, / ? / F1", "打开设置 / 快捷键速查"),
        ("Esc", "逐层关闭 → 清搜索 → 隐藏"),
    ];
    div()
        .id("hud-shortcut-help-backdrop")
        .key_context(HUD_QUICK_NOTE_CONTEXT)
        .occlude()
        .absolute()
        .inset_0()
        .size_full()
        .rounded(px(corner_r))
        .bg(rgba_alpha(0x000000, if palette.is_dark { 0.44 } else { 0.20 }))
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
                                .child(div().text_size(px(12.5)).font_semibold().text_color(palette.text_primary).child("快捷键速查")),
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
                        .child(div().flex_shrink_0().px(px(6.)).py(px(1.)).rounded(px(5.)).bg(palette.chip_bg).text_size(px(10.5)).text_color(palette.text_primary).child(k))
                })),
        )
}
