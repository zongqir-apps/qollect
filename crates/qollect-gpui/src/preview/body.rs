//! Preview drawer content body stage (image + OCR drawer, file entries, or text/code textarea).

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, Size, h_flex, input::Editor, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::TestSupportExt as _;
use gpui_kit::{Context, ObjectFit, Role, SharedString, div, img, px};
use qollect_presenter::{PreviewViewModel, hud_text};

use crate::hud_view::{QollectHudView, resolve_preview_display_text};
use crate::modals::{FilePreviewAction, render_file_preview_stage};
use crate::theme::{MacHudPalette, RADIUS_MD, RADIUS_SM, TEXT_BODY, TEXT_MICRO, lucide_icon};

pub(crate) fn preview_body_typography(is_code: bool) -> (f32, f32) {
    if is_code {
        (12.5, 19.0)
    } else {
        (TEXT_BODY, 20.0)
    }
}

impl QollectHudView {
    pub(super) fn render_drawer_body(
        &self,
        preview: &PreviewViewModel,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let loc = self.locale();
        let h = hud_text(loc);
        let preview_img_path = preview.thumbnail_path.as_deref()
            .filter(|p| !p.trim().is_empty())
            .or_else(|| preview.raw_image_path.as_deref().filter(|p| !p.trim().is_empty()));
        if let Some(img_path) = preview_img_path {
            let lightbox_img_path = preview.raw_image_path.as_deref()
                .filter(|p| !p.trim().is_empty())
                .unwrap_or(img_path);
            let (fg_muted, is_visible) = (palette.text_tertiary, self.should_render_thumbnails());
            let ocr_clean = preview.ocr_text.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(ToString::to_string);
            let (lb_id, lb_path, lb_thumb) = (
                preview.id.clone(),
                lightbox_img_path.to_string(),
                img_path.to_string(),
            );
            let (ocr_item_id, ocr_busy) = (preview.id.clone(), self.ephemeral.in_flight_ocr_ids.contains(&preview.id));
            return v_flex()
                .id("hud-preview-image-stage").test_support().flex_1().w_full().px(px(14.)).py(px(4.)).gap_2().overflow_hidden()
                .child(
                    div().id("hud-preview-image-box").test_support().relative().flex_1().w_full().min_h(px(150.))
                        .rounded(px(RADIUS_MD)).bg(palette.input_bg).border_1().border_color(palette.thumb_inner_border()).overflow_hidden().cursor_pointer()
                        .on_click(cx.listener(move |t, _, w, cx| {
                            t.open_lightbox_for_item(lb_id.clone(), lb_path.clone(), Some(lb_thumb.clone()), w, cx);
                        }))
                        .when(is_visible, |box_el| {
                            box_el.child(
                                img(PathBuf::from(img_path)).image_cache(&self.image_cache)
                                    .id("hud-preview-image").size_full().rounded(px(RADIUS_MD)).object_fit(ObjectFit::Contain)
                                    .with_loading(move || {
                                        div().size_full().flex().items_center().justify_center()
                                            .text_size(px(12.)).text_color(fg_muted).child(h.body_loading_image).into_any_element()
                                    })
                                    .with_fallback(move || {
                                        div().id("hud-preview-image-fallback").size_full().flex().items_center().justify_center()
                                            .text_size(px(12.)).text_color(fg_muted).child(h.body_image_missing).into_any_element()
                                    }),
                            )
                        })
                        .child(
                            h_flex().absolute().right(px(6.)).bottom(px(6.)).px(px(3.)).py(px(2.)).gap(px(2.)).items_center()
                                .rounded(px(RADIUS_MD)).bg(palette.drawer_bg).border_1().border_color(palette.input_border).shadow(palette.drawer_shadows())
                                .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .when(ocr_busy, |r| {
                                    r.child(h_flex().px(px(3.)).items_center().gap(px(4.))
                                        .child(Spinner::new().with_size(Size::XSmall).color(palette.accent))
                                        .child(div().text_size(px(TEXT_MICRO)).text_color(palette.accent).child(h.body_ocr_recognizing)))
                                })
                                .child(self.render_icon_btn_sized(
                                    "btn-preview-run-ocr", if ocr_busy { "loader-circle" } else { "scan-text" },
                                    if ocr_busy { h.tip_ocr_busy } else { h.tip_ocr_extract },
                                    ocr_busy || ocr_clean.is_some(),
                                    if ocr_busy || ocr_clean.is_some() { palette.accent } else { palette.icon_muted },
                                    true, palette,
                                    cx.listener(move |t, _, w, cx| { cx.stop_propagation(); t.trigger_ocr_for_item_id(ocr_item_id.clone(), w, cx); }),
                                ))
                                .when_some(ocr_clean.clone(), |row, ocr_copy| {
                                    row.child(self.render_icon_btn_sized(
                                        "btn-preview-copy-ocr", "copy", h.tip_copy_ocr, false, palette.accent, true, palette,
                                        cx.listener(move |t, _, w, cx| {
                                            cx.stop_propagation();
                                            let (presenter, txt) = (Arc::clone(&t.presenter), ocr_copy.clone());
                                            cx.spawn_in(w, async move |this, cx| {
                                                let _ = cx.background_executor().spawn(async move { presenter.copy_plain_text_async(txt).await }).await;
                                                let _ = this.update_in(cx, |v, w, cx| v.show_toast(hud_text(v.locale()).toast_ocr_copied.to_string(), w, cx));
                                            }).detach();
                                        }),
                                    ))
                                }),
                        ),
                )
                .when_some(ocr_clean, |col, ocr| {
                    col.child(
                        v_flex().id("hud-preview-ocr-drawer").role(Role::Region).test_support()
                            .aria_label(SharedString::from(ocr))
                            .w_full().h(px(124.)).p(px(8.)).gap(px(4.)).rounded(px(RADIUS_MD)).bg(palette.surface_inset_bg()).overflow_hidden()
                            .child(div().flex_shrink_0().text_size(px(TEXT_MICRO)).text_color(palette.accent).child("OCR"))
                            .child(
                                div().key_context(crate::keymap::HUD_PREVIEW_CONTEXT).flex_1().w_full().min_h_0().overflow_hidden().child(
                                    Editor::new(&self.preview.textarea)
                                        .readonly(true)
                                        .appearance(false)
                                        .bordered(false)
                                        .h_full()
                                        .font_family(cx.theme().font_family.clone())
                                        .text_size(px(12.))
                                        .line_height(px(18.)),
                                ),
                            ),
                    )
                })
                .into_any_element();
        }
        if preview.item_type == "file" {
            return render_file_preview_stage(&preview.file_entries, loc, palette, cx, |view, act, window, cx| match act {
                FilePreviewAction::Open(p) => {
                    let presenter = Arc::clone(&view.presenter);
                    cx.spawn_in(window, async move |this, cx| {
                        let res = cx.background_executor().spawn(async move { presenter.open_local_file_sync(&p) }).await;
                        if let Err(e) = res { let _ = this.update_in(cx, |v, w, cx| v.show_err(e, w, cx)); }
                    }).detach();
                }
                FilePreviewAction::Reveal(p) => {
                    let presenter = Arc::clone(&view.presenter);
                    cx.spawn_in(window, async move |this, cx| {
                        let res = cx.background_executor().spawn(async move { presenter.reveal_local_path_sync(&p) }).await;
                        if let Err(e) = res { let _ = this.update_in(cx, |v, w, cx| v.show_err(e, w, cx)); }
                    }).detach();
                }
                FilePreviewAction::CopyPath(p) => {
                    let presenter = Arc::clone(&view.presenter);
                    cx.spawn_in(window, async move |this, cx| {
                        let _ = cx
                            .background_executor()
                            .spawn(async move { presenter.copy_plain_text_async(p).await })
                            .await;
                        let _ = this.update_in(cx, |v, w, cx| v.show_toast(hud_text(v.locale()).toast_file_path_copied.to_string(), w, cx));
                    }).detach();
                }
            });
        }
        let display_text = resolve_preview_display_text(preview, loc);
        let is_truncated = preview.is_render_truncated && self.preview.expanded_id.as_deref() != Some(preview.id.as_str());
        let (is_code, expand_id) = (preview.code_language.is_some(), preview.id.clone());
        let (body_font_px, body_line_h) = preview_body_typography(is_code);
        v_flex().id("hud-preview-body").test_support().aria_label(SharedString::from(display_text))
            .flex_1().w_full().px(px(14.)).pt(px(10.)).pb(px(8.)).gap(px(4.)).overflow_hidden()
            .child(
                div().key_context(crate::keymap::HUD_PREVIEW_CONTEXT).flex_1().w_full().overflow_hidden()
                    .child(
                        Editor::new(&self.preview.textarea)
                            .readonly(true)
                            .appearance(false)
                            .bordered(false)
                            .h_full()
                            .when(!is_code, |e| e.font_family(cx.theme().font_family.clone()))
                            .text_size(px(body_font_px))
                            .line_height(px(body_line_h)),
                    ),
            )
            .when(is_truncated, |col| {
                col.child(
                    h_flex().id("btn-preview-expand-full").w_full().py(px(3.)).gap(px(4.)).rounded(px(RADIUS_SM))
                        .bg(palette.accent_soft_bg).items_center().justify_center()
                        .text_size(px(TEXT_MICRO)).text_color(palette.accent).cursor_pointer()
                        .on_click(cx.listener(move |t, _, w, cx| t.expand_truncated_preview(expand_id.clone(), w, cx)))
                        .child(lucide_icon("chevrons-down", 12.0, palette.accent))
                        .child(h.btn_expand),
                )
            })
            .when(preview.char_count > 0, |col| {
                let stats_label = qollect_presenter::i18n::hud::preview_content_stats(
                    loc,
                    preview.char_count,
                    preview.line_count,
                );
                col.child(
                    h_flex()
                        .id("hud-preview-stats")
                        .test_support()
                        .aria_label(SharedString::from(stats_label.clone()))
                        .w_full()
                        .justify_end()
                        .pt(px(2.))
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_size(px(TEXT_MICRO))
                        .text_color(palette.text_tertiary)
                        .child(stats_label),
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::preview_body_typography;
    use crate::theme::TEXT_BODY;

    #[test]
    fn preview_body_typography_aligns_with_body_tokens() {
        let (plain_px, plain_lh) = preview_body_typography(false);
        assert_eq!((plain_px, plain_lh), (TEXT_BODY, 20.0));
        assert!(plain_px < 14.0);

        let (code_px, code_lh) = preview_body_typography(true);
        assert_eq!((code_px, code_lh), (12.5, 19.0));
        assert!(code_px < plain_px && code_px < 14.0);
    }
}
