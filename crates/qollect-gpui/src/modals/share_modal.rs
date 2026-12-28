//! Standalone offline QR Share Modal (`二维码分享`).
//! Zero HTTP/crypto logic in UI: consumes `PreparedShareModal` (`qr_png_bytes`, `text`)
//! generated offline by `qollect-core::share::prepare_offline_qr`.

use std::sync::Arc;

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, Image, ImageFormat, MouseButton, ObjectFit, SharedString, Window, div,
    img, px,
};

use crate::theme::{MacHudPalette, lucide_icon, rgba_alpha};

#[derive(Clone)]
pub enum ShareModalPhase {
    Loading,
    LocalQr {
        qr_image: Arc<Image>,
        text: String,
    },
    Error {
        message: String,
    },
}

#[derive(Clone)]
pub struct ShareModalState {
    pub seq: u64,
    pub item_id: String,
    pub item_summary: String,
    pub phase: ShareModalPhase,
}

impl ShareModalState {
    pub fn loading(seq: u64, item_id: String, item_summary: String) -> Self {
        Self {
            seq,
            item_id,
            item_summary,
            phase: ShareModalPhase::Loading,
        }
    }

    pub fn make_png_image(png_bytes: Vec<u8>) -> Arc<Image> {
        Arc::new(Image::from_bytes(ImageFormat::Png, png_bytes))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareModalEvent {
    Close,
    CopyPayload,
}

pub fn render_share_modal<V: 'static, F>(
    modal: &ShareModalState,
    corner_r: f32,
    palette: &MacHudPalette,
    cx: &mut Context<V>,
    on_event: F,
) -> AnyElement
where
    F: Fn(&mut V, ShareModalEvent, &mut Window, &mut Context<V>) + Clone + 'static,
{
    let on_bg_close = on_event.clone();
    let on_x_close = on_event.clone();

    let body: AnyElement = match &modal.phase {
        ShareModalPhase::Loading => v_flex()
            .w_full()
            .py(px(28.))
            .items_center()
            .gap(px(10.))
            .child(lucide_icon("loader-circle", 22.0, palette.accent))
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(palette.text_secondary)
                    .child("正在生成离线二维码..."),
            )
            .into_any_element(),

        ShareModalPhase::LocalQr { qr_image, text } => {
            let on_copy = on_event.clone();
            let preview_snippet: String = text.chars().take(72).collect();
            v_flex()
                .w_full()
                .items_center()
                .gap(px(12.))
                .child(
                    div()
                        .w(px(176.))
                        .h(px(176.))
                        .p(px(10.))
                        .rounded(px(12.))
                        .bg(rgba_alpha(0xFFFFFF, 1.0))
                        .border_1()
                        .border_color(palette.hairline)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            img(Arc::clone(qr_image))
                                .w(px(156.))
                                .h(px(156.))
                                .object_fit(ObjectFit::Contain),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .px(px(10.))
                        .py(px(6.))
                        .rounded(px(7.))
                        .bg(palette.input_bg)
                        .text_size(px(11.5))
                        .text_color(palette.text_secondary)
                        .line_height(px(16.))
                        .max_h(px(56.))
                        .overflow_hidden()
                        .child(SharedString::from(preview_snippet)),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(palette.text_tertiary)
                        .child("纯本地离线生成，内容不经过任何服务器"),
                )
                .child(
                    h_flex()
                        .w_full()
                        .justify_end()
                        .gap(px(8.))
                        .child(
                            div()
                                .id("btn-share-copy-text")
                                .h(px(28.))
                                .px(px(14.))
                                .rounded(px(99.))
                                .bg(palette.accent)
                                .text_color(palette.text_on_accent)
                                .text_size(px(12.))
                                .font_semibold()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(move |v, _, w, cx| {
                                    cx.stop_propagation();
                                    on_copy(v, ShareModalEvent::CopyPayload, w, cx);
                                }))
                                .child("复制文本"),
                        ),
                )
                .into_any_element()
        }

        ShareModalPhase::Error { message } => v_flex()
            .w_full()
            .py(px(16.))
            .gap(px(10.))
            .items_center()
            .child(lucide_icon("alert-circle", 22.0, palette.danger_fg))
            .child(
                div()
                    .w_full()
                    .text_size(px(12.))
                    .text_color(palette.danger_fg)
                    .child(SharedString::from(message.clone())),
            )
            .into_any_element(),
    };

    div()
        .id("hud-share-modal-backdrop")
        .occlude()
        .absolute()
        .inset_0()
        .size_full()
        .rounded(px(corner_r))
        .bg(rgba_alpha(0x000000, if palette.is_dark { 0.42 } else { 0.20 }))
        .flex()
        .items_center()
        .justify_center()
        .px(px(14.))
        .on_mouse_down(MouseButton::Left, cx.listener(move |v, _, w, cx| {
            cx.stop_propagation();
            on_bg_close(v, ShareModalEvent::Close, w, cx);
        }))
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .child(
            v_flex()
                .id("hud-share-modal-card")
                .occlude()
                .w_full()
                .max_w(px(300.))
                .max_h(px(410.))
                .overflow_y_scroll()
                .p(px(14.))
                .gap(px(12.))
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
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(7.))
                                .child(lucide_icon("qr-code", 15.0, palette.accent))
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .font_semibold()
                                        .text_color(palette.text_primary)
                                        .child("离线二维码分享"),
                                ),
                        )
                        .child(
                            div()
                                .id("btn-share-modal-close")
                                .w(px(24.))
                                .h(px(24.))
                                .rounded(px(99.))
                                .bg(palette.chip_bg)
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(palette.hover_pill_bg))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(move |v, _, w, cx| {
                                    cx.stop_propagation();
                                    on_x_close(v, ShareModalEvent::Close, w, cx);
                                }))
                                .child(lucide_icon("x", 12.5, palette.text_secondary)),
                        ),
                )
                .child(body),
        )
        .into_any_element()
}
