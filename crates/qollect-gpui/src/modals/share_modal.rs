//! Standalone offline QR Share Modal (`二维码分享`).
//! Zero HTTP/crypto logic in UI: consumes `PreparedShareModal` (`qr_png_bytes`, `text`)
//! generated offline by `qollect-core::share::prepare_offline_qr`.

use std::sync::Arc;

use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Sizable as _, Size, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, Context, Image, ImageFormat, MouseButton, ObjectFit,
    SharedString, Window, div, ease_out_quint, img, px,
};

use crate::modals::{modal_backdrop, modal_card, modal_close_btn, modal_header};
use crate::theme::{MacHudPalette, RADIUS_MD, RADIUS_XL, action_button, lucide_icon};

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
    locale: qollect_presenter::Locale,
    corner_r: f32,
    palette: &MacHudPalette,
    cx: &mut Context<V>,
    on_event: F,
) -> AnyElement
where
    F: Fn(&mut V, ShareModalEvent, &mut Window, &mut Context<V>) + Clone + 'static,
{
    let h = qollect_presenter::hud_text(locale);
    let on_bg_close = on_event.clone();
    let on_x_close = on_event.clone();

    let body: AnyElement = match &modal.phase {
        ShareModalPhase::Loading => v_flex()
            .w_full()
            .py(px(28.))
            .items_center()
            .gap(px(10.))
            .child(Spinner::new().with_size(Size::Medium).color(palette.accent))
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(palette.text_secondary)
                    .child(h.share_generating),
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
                        .rounded(px(RADIUS_XL))
                        .bg(palette.qr_surface_bg())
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
                        .rounded(px(RADIUS_MD))
                        .bg(palette.surface_inset_bg())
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
                        .child(h.share_offline_hint),
                )
                .child(
                    h_flex()
                        .w_full()
                        .justify_end()
                        .gap(px(8.))
                        .child(
                            action_button("btn-share-copy-text", h.share_copy_text, true)
                                .px(px(14.))
                                .on_click(cx.listener(move |v, _, w, cx| {
                                    cx.stop_propagation();
                                    on_copy(v, ShareModalEvent::CopyPayload, w, cx);
                                })),
                        ),
                )
                .into_any_element()
        }

        ShareModalPhase::Error { message } => v_flex()
            .w_full()
            .py(px(16.))
            .gap(px(10.))
            .items_center()
            .child(lucide_icon("circle-alert", 22.0, palette.danger_fg))
            .child(
                div()
                    .w_full()
                    .text_size(px(12.))
                    .text_color(palette.danger_fg)
                    .child(SharedString::from(message.clone())),
            )
            .into_any_element(),
    };

    let close_btn = modal_close_btn("btn-share-modal-close", None, palette)
        .on_click(cx.listener(move |v, _, w, cx| { cx.stop_propagation(); on_x_close(v, ShareModalEvent::Close, w, cx); }));

    modal_backdrop("hud-share-modal-backdrop", corner_r, palette)
        .on_mouse_down(MouseButton::Left, cx.listener(move |v, _, w, cx| {
            cx.stop_propagation();
            on_bg_close(v, ShareModalEvent::Close, w, cx);
        }))
        .child(
            modal_card("hud-share-modal-card", 300.0, palette)
                .max_h(px(410.))
                .overflow_y_scroll()
                .child(modal_header("qr-code", h.share_title, close_btn, palette))
                .child(body)
                .with_animation(
                    ("hud-share-card-anim", modal.seq),
                    Animation::new(std::time::Duration::from_millis(crate::theme::ANIM_FAST_MS)).with_easing(ease_out_quint()),
                    |el, d| el.opacity(0.35 + 0.65 * d).mt(px((1.0 - d) * 6.0)),
                ),
        )
        .into_any_element()
}
