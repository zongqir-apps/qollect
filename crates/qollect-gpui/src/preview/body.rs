//! Preview drawer semantic stage router (Image 2.0, File + Single-Image-File canvas,
//! Color stage, Link site card, Timestamp stage, or syntax-highlighted text/code Editor).

use std::sync::Arc;

use gpui_kit::component::{ActiveTheme as _, h_flex, input::Editor, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::TestSupportExt as _;
use gpui_kit::{Context, SharedString, div};
use qollect_presenter::{PreviewViewModel, hud_text};

use crate::hud_view::{QollectHudView, resolve_preview_display_text};
use crate::modals::{FilePreviewAction, render_file_preview_stage};
use crate::theme::{MacHudPalette, RADIUS_SM, TEXT_BODY, TEXT_MICRO, lucide_icon, spx};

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
        is_compact: bool,
        drawer_avail_w: f32,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let loc = self.locale();
        let h = hud_text(loc);

        // 1. Clipboard image stage (Image Preview 2.0)
        let preview_img_path = preview
            .thumbnail_path
            .as_deref()
            .filter(|p| !p.trim().is_empty())
            .or_else(|| preview.raw_image_path.as_deref().filter(|p| !p.trim().is_empty()));
        if let Some(img_path) = preview_img_path {
            return self.render_image_preview_stage(preview, img_path, is_compact, palette, cx);
        }

        // 2. File stage (single local image file delegates to Image 2.0 stacked canvas)
        if preview.item_type == "file" {
            if let [entry] = preview.file_entries.as_slice()
                && entry.exists
                && entry.image_meta.is_some()
            {
                return self.render_single_image_file_stage(preview, entry, is_compact, palette, cx);
            }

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

        // 3. Dedicated structured stages (when no manual transform override is active)
        if preview.active_transform_id.is_none() {
            if let Some(swatch) = preview.color_swatch.as_ref() {
                return self.render_color_preview_stage(swatch, is_compact, drawer_avail_w, palette, cx);
            }
            if let Some(url_detail) = preview.url_detail.as_ref() {
                return self.render_link_preview_stage(preview, url_detail, is_compact, palette, cx);
            }
            if let Some(ts_detail) = preview.timestamp_detail.as_ref() {
                return self.render_timestamp_preview_stage(ts_detail, is_compact, palette, cx);
            }
        }

        // 4. Full-bleed seamless text / code / transformed preview surface (`preview_body_bg`)
        // Editor itself adds symmetric 12px left/right inset once `.folding(false)` is set.
        let display_text = resolve_preview_display_text(preview, loc);
        let is_truncated = preview.is_render_truncated && self.preview.expanded_id.as_deref() != Some(preview.id.as_str());
        let (is_code, expand_id) = (preview.code_language.is_some(), preview.id.clone());
        let (body_font_px, body_line_h) = preview_body_typography(is_code);
        let outer_px = if is_compact { 2.0 } else { 4.0 };
        v_flex().id("hud-preview-body").test_support().aria_label(SharedString::from(display_text))
            .flex_1().w_full().min_h_0().bg(palette.preview_body_bg())
            .px(spx(outer_px)).pt(spx(4.)).pb(spx(6.)).gap(spx(4.)).overflow_hidden()
            .child(
                div().key_context(crate::keymap::HUD_PREVIEW_CONTEXT).flex_1().w_full().min_h_0().overflow_hidden()
                    .child(
                        Editor::new(&self.preview.textarea).readonly(true).appearance(false).bordered(false).h_full()
                            .when(!is_code, |e| e.font_family(cx.theme().font_family.clone()))
                            .text_size(spx(body_font_px)).line_height(spx(body_line_h)),
                    ),
            )
            .when(is_truncated, |col| {
                col.child(
                    h_flex().id("btn-preview-expand-full").mx(spx(10.)).py(spx(3.)).gap(spx(4.)).rounded(spx(RADIUS_SM))
                        .bg(palette.accent_soft_bg).items_center().justify_center()
                        .text_size(spx(TEXT_MICRO)).text_color(palette.accent).cursor_pointer()
                        .on_click(cx.listener(move |t, _, w, cx| t.expand_truncated_preview(expand_id.clone(), w, cx)))
                        .child(lucide_icon("chevrons-down", 12.0, palette.accent))
                        .child(h.btn_expand),
                )
            })
            .when(preview.char_count > 0, |col| {
                let stats_label = qollect_presenter::i18n::hud::preview_content_stats(loc, preview.char_count, preview.line_count);
                col.child(
                    h_flex().id("hud-preview-stats").test_support().aria_label(SharedString::from(stats_label.clone()))
                        .w_full().justify_end().px(spx(10.)).font_family(cx.theme().mono_font_family.clone())
                        .text_size(spx(TEXT_MICRO)).text_color(palette.text_tertiary).child(stats_label),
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
