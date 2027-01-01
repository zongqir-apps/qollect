//! Image Preview 2.0 stage: native 1:1 logical pixel cap (prevents small-icon upscaling blur),
//! zero-DOM vector checkerboard / dark backdrop toggle, floating metadata pill, single-image file
//! canvas reuse, and dynamic-height OCR drawer.

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, Size, h_flex, input::Editor, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::TestSupportExt as _;
use gpui_kit::{
    AnyElement, Bounds, Context, MouseButton, ObjectFit, Role, SharedString, canvas, div, fill,
    img, point, px, size,
};
use qollect_presenter::{
    FileEntryPreview, ImageFileMeta, PreviewViewModel, file_icon_for_ext, hud_text,
    preview_card_text,
};

use super::format_byte_size;
use crate::hud_view::QollectHudView;
use crate::preview::ImageBackdropMode;
use crate::theme::{
    MacHudPalette, RADIUS_MD, RADIUS_SM, TEXT_CONTROL, TEXT_MICRO, lucide_icon, preview_card_col,
    spx, text_tooltip,
};

/// Compute dynamic OCR drawer height bounded so 1-line OCR doesn't steal half the image stage.
pub(crate) fn compute_ocr_drawer_height(ocr_text: &str, is_compact: bool) -> f32 {
    let lines = ocr_text.lines().count().max(1);
    let max_h = if is_compact { 96.0 } else { 136.0 };
    (38.0 + lines as f32 * 18.0).clamp(64.0, max_h)
}

/// Format concise bottom-left image metadata capsule (`1920 × 1080 · PNG · 428 KB`).
pub(crate) fn format_image_meta_pill(meta: &ImageFileMeta, is_compact: bool) -> String {
    let size_str = format_byte_size(meta.file_size_bytes);
    if is_compact {
        format!("{}×{} · {size_str}", meta.width, meta.height)
    } else {
        format!("{} × {} · {} · {size_str}", meta.width, meta.height, meta.format_label)
    }
}

/// Zero-allocation vector 8×8 checkerboard painted directly onto GPUI's scene canvas.
pub(super) fn render_vector_checkerboard(palette: &MacHudPalette) -> AnyElement {
    let (light_c, dark_c) = palette.checkerboard_colors();
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            window.paint_quad(fill(bounds, light_c));
            let cell = px(8.0);
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            let cols = (w / 8.0).ceil() as usize;
            let rows = (h / 8.0).ceil() as usize;
            for r in 0..rows {
                let y = bounds.origin.y + px((r as f32) * 8.0);
                let cell_h = (bounds.origin.y + bounds.size.height - y).min(cell);
                let start_c = r & 1;
                let mut c = start_c;
                while c < cols {
                    let x = bounds.origin.x + px((c as f32) * 8.0);
                    let cell_w = (bounds.origin.x + bounds.size.width - x).min(cell);
                    window.paint_quad(fill(
                        Bounds { origin: point(x, y), size: size(cell_w, cell_h) },
                        dark_c,
                    ));
                    c += 2;
                }
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full()
    .into_any_element()
}

impl QollectHudView {
    /// Reusable interactive image canvas (1:1 native cap + 3-state backdrop + metadata capsule
    /// + click-to-lightbox), shared between clipboard images and single local image files.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_image_canvas_box(
        &self,
        box_id: &'static str,
        img_el_id: &'static str,
        item_id: String,
        display_img_path: &str,
        lightbox_img_path: &str,
        meta: Option<&ImageFileMeta>,
        ocr_controls: Option<(bool, Option<String>)>,
        is_compact: bool,
        min_height_px: f32,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let loc = self.locale();
        let h = hud_text(loc);
        let p = preview_card_text(loc);
        let fg_muted = palette.text_tertiary;
        let is_visible = self.should_render_thumbnails();
        let backdrop = self.preview.image_backdrop;
        let (bd_icon, bd_tip) = match backdrop {
            ImageBackdropMode::Auto => ("layout-grid", p.tip_backdrop_auto),
            ImageBackdropMode::Checkerboard => ("palette", p.tip_backdrop_checker),
            ImageBackdropMode::Dark => ("eye", p.tip_backdrop_dark),
        };
        let (lb_id, lb_path, lb_thumb) = (
            item_id.clone(),
            lightbox_img_path.to_string(),
            display_img_path.to_string(),
        );
        let meta_label = meta.map(|m| format_image_meta_pill(m, is_compact));
        let native_cap = meta.map(|m| (m.width as f32, m.height as f32));
        let ocr_copy_key = "preview-ocr-copy".to_string();
        let ocr_copied = self.preview.is_inline_copied(&ocr_copy_key);

        div()
            .id(box_id)
            .test_support()
            .relative()
            .flex_1()
            .w_full()
            .min_h(spx(min_height_px))
            .rounded(spx(RADIUS_MD))
            .bg(match backdrop {
                ImageBackdropMode::Dark => palette.image_dark_stage_bg(),
                _ => palette.preview_card_bg(),
            })
            .border_1()
            .border_color(palette.collection_card_border)
            .shadow(palette.collection_card_shadows())
            .overflow_hidden()
            .cursor_pointer()
            .on_click(cx.listener(move |t, _, w, cx| {
                t.open_lightbox_for_item(lb_id.clone(), lb_path.clone(), Some(lb_thumb.clone()), w, cx);
            }))
            .when(backdrop == ImageBackdropMode::Checkerboard, |el| {
                el.child(render_vector_checkerboard(palette))
            })
            .when(is_visible, |box_el| {
                let mut img_wrap = div()
                    .relative()
                    .size_full()
                    .p(spx(6.))
                    .flex()
                    .items_center()
                    .justify_center();
                let mut inner = div().w_full().h_full().flex().items_center().justify_center();
                if let Some((nw, nh)) = native_cap {
                    inner = inner.max_w(px(nw)).max_h(px(nh));
                }
                inner = inner.child(
                    img(PathBuf::from(display_img_path))
                        .image_cache(&self.image_cache)
                        .id(img_el_id)
                        .size_full()
                        .rounded(spx(RADIUS_MD - 2.0))
                        .object_fit(ObjectFit::Contain)
                        .with_loading(move || {
                            div()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(spx(TEXT_CONTROL))
                                .text_color(fg_muted)
                                .child(h.body_loading_image)
                                .into_any_element()
                        })
                        .with_fallback(move || {
                            div()
                                .id("hud-preview-image-fallback")
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(spx(TEXT_CONTROL))
                                .text_color(fg_muted)
                                .child(h.body_image_missing)
                                .into_any_element()
                        }),
                );
                img_wrap = img_wrap.child(inner);
                box_el.child(img_wrap)
            })
            .when_some(meta_label, |box_el, lbl| {
                box_el.child(
                    div()
                        .id("hud-preview-image-meta")
                        .test_support()
                        .absolute()
                        .left(spx(6.))
                        .bottom(spx(6.))
                        .px(spx(7.))
                        .py(spx(2.5))
                        .rounded(spx(RADIUS_MD))
                        .bg(palette.drawer_bg)
                        .border_1()
                        .border_color(palette.input_border)
                        .shadow(palette.drawer_shadows())
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_size(spx(10.5))
                        .text_color(palette.text_secondary)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(lbl),
                )
            })
            .child(
                h_flex()
                    .absolute()
                    .right(spx(6.))
                    .bottom(spx(6.))
                    .px(spx(3.))
                    .py(spx(2.))
                    .gap(spx(2.))
                    .items_center()
                    .rounded(spx(RADIUS_MD))
                    .bg(palette.drawer_bg)
                    .border_1()
                    .border_color(palette.input_border)
                    .shadow(palette.drawer_shadows())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(self.render_icon_btn_sized(
                        "btn-preview-img-backdrop",
                        bd_icon,
                        bd_tip,
                        backdrop != ImageBackdropMode::Auto,
                        if backdrop != ImageBackdropMode::Auto { palette.accent } else { palette.icon_muted },
                        true,
                        palette,
                        cx.listener(|t, _, _, cx| {
                            cx.stop_propagation();
                            t.cycle_preview_image_backdrop(cx);
                        }),
                    ))
                    .when_some(ocr_controls, |bar, (ocr_busy, ocr_clean)| {
                        let ocr_item_id = item_id.clone();
                        bar.when(ocr_busy, |r| {
                            r.child(
                                h_flex()
                                    .px(spx(3.))
                                    .items_center()
                                    .gap(spx(4.))
                                    .child(Spinner::new().with_size(Size::XSmall).color(palette.accent))
                                    .child(
                                        div()
                                            .text_size(spx(TEXT_MICRO))
                                            .text_color(palette.accent)
                                            .child(h.body_ocr_recognizing),
                                    ),
                            )
                        })
                        .child(self.render_icon_btn_sized(
                            "btn-preview-run-ocr",
                            if ocr_busy { "loader-circle" } else { "scan-text" },
                            if ocr_busy { h.tip_ocr_busy } else { h.tip_ocr_extract },
                            ocr_busy || ocr_clean.is_some(),
                            if ocr_busy || ocr_clean.is_some() { palette.accent } else { palette.icon_muted },
                            true,
                            palette,
                            cx.listener(move |t, _, w, cx| {
                                cx.stop_propagation();
                                t.trigger_ocr_for_item_id(ocr_item_id.clone(), w, cx);
                            }),
                        ))
                        .when_some(ocr_clean, |row, ocr_copy| {
                            let fk = ocr_copy_key.clone();
                            row.child(self.render_icon_btn_sized(
                                "btn-preview-copy-ocr",
                                if ocr_copied { "check" } else { "copy" },
                                h.tip_copy_ocr,
                                ocr_copied,
                                if ocr_copied { palette.success_fg() } else { palette.accent },
                                true,
                                palette,
                                cx.listener(move |t, ev: &gpui_kit::ClickEvent, w, cx| {
                                    cx.stop_propagation();
                                    t.copy_or_paste_preview_snippet(
                                        fk.clone(),
                                        ocr_copy.clone(),
                                        ev.modifiers().shift,
                                        w,
                                        cx,
                                    );
                                }),
                            ))
                        })
                    }),
            )
            .into_any_element()
    }

    pub(crate) fn render_image_preview_stage(
        &self,
        preview: &PreviewViewModel,
        display_img_path: &str,
        is_compact: bool,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let lightbox_img_path = preview
            .raw_image_path
            .as_deref()
            .filter(|p| !p.trim().is_empty())
            .unwrap_or(display_img_path);
        let ocr_clean = preview
            .ocr_text
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let ocr_busy = self.ephemeral.in_flight_ocr_ids.contains(&preview.id);

        v_flex()
            .id("hud-preview-image-stage")
            .test_support()
            .flex_1()
            .w_full()
            .px(spx(if is_compact { 8. } else { 12. }))
            .py(spx(6.))
            .gap(spx(8.))
            .overflow_hidden()
            .child(self.render_image_canvas_box(
                "hud-preview-image-box",
                "hud-preview-image",
                preview.id.clone(),
                display_img_path,
                lightbox_img_path,
                preview.image_meta.as_ref(),
                Some((ocr_busy, ocr_clean.clone())),
                is_compact,
                150.0,
                palette,
                cx,
            ))
            .when_some(ocr_clean, |col, ocr| {
                let drawer_h = compute_ocr_drawer_height(&ocr, is_compact);
                col.child(
                    preview_card_col(RADIUS_MD, palette)
                        .id("hud-preview-ocr-drawer")
                        .role(Role::Region)
                        .test_support()
                        .aria_label(SharedString::from(ocr))
                        .w_full()
                        .h(spx(drawer_h))
                        .p(spx(8.))
                        .gap(spx(4.))
                        .overflow_hidden()
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(spx(TEXT_MICRO))
                                .font_medium()
                                .text_color(palette.accent)
                                .child("OCR"),
                        )
                        .child(
                            div()
                                .key_context(crate::keymap::HUD_PREVIEW_CONTEXT)
                                .flex_1()
                                .w_full()
                                .min_h_0()
                                .overflow_hidden()
                                .child(
                                    Editor::new(&self.preview.textarea)
                                        .readonly(true)
                                        .appearance(false)
                                        .bordered(false)
                                        .h_full()
                                        .font_family(cx.theme().font_family.clone())
                                        .text_size(spx(TEXT_CONTROL))
                                        .line_height(spx(18.)),
                                ),
                        ),
                )
            })
            .into_any_element()
    }

    /// Single local image file preview: compact file action row stacked above the interactive image canvas.
    pub(crate) fn render_single_image_file_stage(
        &self,
        preview: &PreviewViewModel,
        entry: &FileEntryPreview,
        is_compact: bool,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let h = hud_text(self.locale());
        let ext = entry.name.rsplit_once('.').map(|(_, e)| e);
        let icon = file_icon_for_ext(ext, entry.is_dir);
        let meta_line = format!("{} · {}", format_byte_size(entry.size_bytes), entry.parent_dir);
        let (p_open, p_rev, p_copy) = (entry.path.clone(), entry.path.clone(), entry.path.clone());
        let file_bar = h_flex()
            .id(("file-preview-row", 0usize))
            .flex_shrink_0()
            .w_full()
            .p(spx(8.))
            .gap(spx(8.))
            .items_center()
            .justify_between()
            .rounded(spx(RADIUS_MD))
            .bg(palette.preview_card_bg())
            .border_1()
            .border_color(palette.collection_card_border)
            .shadow(palette.collection_card_shadows())
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(spx(8.))
                    .child(lucide_icon(icon, 14.0, palette.accent))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(spx(1.))
                            .child(
                                div()
                                    .text_size(spx(TEXT_CONTROL))
                                    .font_medium()
                                    .text_color(palette.text_primary)
                                    .truncate()
                                    .child(entry.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(spx(TEXT_MICRO))
                                    .text_color(palette.text_tertiary)
                                    .truncate()
                                    .child(meta_line),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap(spx(3.))
                    .child(self.render_file_row_btn("fp-open-0", "external-link", h.tip_open_file, palette, cx, move |v, w, cx| {
                        let presenter = Arc::clone(&v.presenter);
                        let path = p_open.clone();
                        cx.spawn_in(w, async move |this, cx| {
                            let res = cx.background_executor().spawn(async move { presenter.open_local_file_sync(&path) }).await;
                            if let Err(e) = res { let _ = this.update_in(cx, |v, w, cx| v.show_err(e, w, cx)); }
                        }).detach();
                    }))
                    .child(self.render_file_row_btn("fp-rev-0", "folder-open", h.tip_reveal_folder, palette, cx, move |v, w, cx| {
                        let presenter = Arc::clone(&v.presenter);
                        let path = p_rev.clone();
                        cx.spawn_in(w, async move |this, cx| {
                            let res = cx.background_executor().spawn(async move { presenter.reveal_local_path_sync(&path) }).await;
                            if let Err(e) = res { let _ = this.update_in(cx, |v, w, cx| v.show_err(e, w, cx)); }
                        }).detach();
                    }))
                    .child(self.render_file_row_btn("fp-cp-0", "copy", h.fp_copy_path, palette, cx, move |v, w, cx| {
                        v.copy_or_paste_preview_snippet("fp-path-0".to_string(), p_copy.clone(), false, w, cx);
                    })),
            );

        v_flex()
            .id("hud-preview-file-stage")
            .test_support()
            .flex_1()
            .w_full()
            .px(spx(if is_compact { 8. } else { 12. }))
            .py(spx(6.))
            .gap(spx(8.))
            .overflow_hidden()
            .child(file_bar)
            .child(self.render_image_canvas_box(
                "hud-preview-file-image-box",
                "hud-preview-file-image",
                preview.id.clone(),
                &entry.path,
                &entry.path,
                entry.image_meta.as_ref(),
                None,
                is_compact,
                140.0,
                palette,
                cx,
            ))
            .into_any_element()
    }

    fn render_file_row_btn<F>(
        &self,
        id: &'static str,
        icon: &'static str,
        tip: &'static str,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
        on_click: F,
    ) -> impl IntoElement
    where
        F: Fn(&mut Self, &mut gpui_kit::Window, &mut Context<Self>) + 'static,
    {
        div()
            .id(id)
            .w(spx(24.))
            .h(spx(24.))
            .rounded(spx(RADIUS_SM))
            .bg(palette.chip_bg)
            .border_1()
            .border_color(palette.hairline)
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .tooltip(text_tooltip(tip))
            .hover(|s| s.bg(palette.hover_pill_bg))
            .on_click(cx.listener(move |v, _, w, cx| {
                cx.stop_propagation();
                on_click(v, w, cx);
            }))
            .child(lucide_icon(icon, 11.5, palette.text_secondary))
    }
}
