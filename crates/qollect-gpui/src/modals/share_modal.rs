//! Share Modal: offline QR (`<=450B`) + opt-in self-hosted E2EE 10-min relay (`>450B`/media).
//! Zero HTTP/crypto logic in UI: consumes `PreparedShareModal` from `qollect-presenter`.

use std::sync::Arc;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Sizable as _, Size, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Animation, AnimationExt as _, AnyElement, Context, Image, ImageFormat, ObjectFit, SharedString, TestSupportExt as _, Window, div, ease_out_quint, img, px};
use qollect_presenter::{Locale, PreparedShareModal, PresenterResult, hud_text};
use crate::modals::{
    modal_backdrop, modal_card, modal_card_max_height, modal_close_btn, modal_header,
};
use crate::theme::{MacHudPalette, RADIUS_MD, RADIUS_XL, TEXT_CONTROL, TEXT_META, TEXT_MICRO, TEXT_SUBTITLE, action_button, lucide_icon, spx};

#[derive(Clone)]
pub enum ShareModalPhase {
    Loading,
    LocalQr { qr_image: Arc<Image>, text: String },
    NeedsCloudConfirm { content_type: String, filename: Option<String>, payload_bytes: usize, relay_endpoint: String },
    Uploading,
    CloudReady { qr_image: Arc<Image>, download_url: String, ttl_seconds: u64, filename: Option<String> },
    Error { message: String, show_settings_cta: bool },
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
        Self { seq, item_id, item_summary, phase: ShareModalPhase::Loading }
    }

    pub fn make_png_image(png_bytes: Vec<u8>) -> Arc<Image> {
        Arc::new(Image::from_bytes(ImageFormat::Png, png_bytes))
    }

    pub fn phase_from_prepared(res: PresenterResult<PreparedShareModal>, loc: Locale) -> ShareModalPhase {
        match res {
            Ok(PreparedShareModal::LocalQr { qr_png_bytes, text }) => ShareModalPhase::LocalQr {
                qr_image: Self::make_png_image(qr_png_bytes), text,
            },
            Ok(PreparedShareModal::NeedsCloudConfirm { content_type, filename, payload_bytes, relay_endpoint }) => {
                ShareModalPhase::NeedsCloudConfirm { content_type, filename, payload_bytes, relay_endpoint }
            }
            Ok(PreparedShareModal::CloudReady { qr_png_bytes, download_url, ttl_seconds, filename }) => {
                ShareModalPhase::CloudReady { qr_image: Self::make_png_image(qr_png_bytes), download_url, ttl_seconds, filename }
            }
            Err(err) => ShareModalPhase::Error {
                show_settings_cta: err.is_share_relay_not_configured(),
                message: err.localized(loc),
            },
        }
    }

    pub fn copy_payload(&self, loc: Locale) -> Option<(String, &'static str)> {
        let h = hud_text(loc);
        match &self.phase {
            ShareModalPhase::LocalQr { text, .. } => Some((text.clone(), h.toast_share_text_copied)),
            ShareModalPhase::CloudReady { download_url, .. } => Some((download_url.clone(), h.toast_share_link_copied)),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareModalEvent { Close, ConfirmCloudUpload, OpenSettings, CopyPayload }

fn qr_preview_box(qr_image: &Arc<Image>, snippet: String, hint: String, palette: &MacHudPalette) -> AnyElement {
    v_flex().w_full().items_center().gap(spx(10.))
        .child(div().w(spx(176.)).h(spx(176.)).p(spx(10.)).rounded(spx(RADIUS_XL)).bg(palette.qr_surface_bg()).border_1().border_color(palette.hairline).flex().items_center().justify_center()
            .child(img(Arc::clone(qr_image)).w(spx(156.)).h(spx(156.)).object_fit(ObjectFit::Contain)))
        .child(div().w_full().px(spx(10.)).py(spx(6.)).rounded(spx(RADIUS_MD)).bg(palette.surface_inset_bg()).text_size(spx(TEXT_META)).text_color(palette.text_secondary).line_height(spx(16.)).max_h(spx(56.)).overflow_hidden().child(SharedString::from(snippet)))
        .child(div().text_size(spx(TEXT_MICRO)).text_color(palette.text_tertiary).child(hint))
        .into_any_element()
}

pub fn render_share_modal<V: 'static, F>(
    modal: &ShareModalState, locale: Locale, corner_r: f32, palette: &MacHudPalette, window: &Window, cx: &mut Context<V>, on_event: F,
) -> AnyElement
where F: Fn(&mut V, ShareModalEvent, &mut Window, &mut Context<V>) + Clone + 'static {
    let h = hud_text(locale);
    let (on_bg, on_x) = (on_event.clone(), on_event.clone());
    let spinner_view = |msg: &'static str| {
        v_flex().w_full().py(spx(26.)).items_center().gap(spx(10.))
            .child(Spinner::new().with_size(Size::Medium).color(palette.accent))
            .child(div().text_size(spx(TEXT_SUBTITLE)).text_color(palette.text_secondary).child(msg))
            .into_any_element()
    };

    let body: AnyElement = match &modal.phase {
        ShareModalPhase::Loading => spinner_view(h.share_generating),
        ShareModalPhase::Uploading => spinner_view(h.share_cloud_uploading),
        ShareModalPhase::LocalQr { qr_image, text } => {
            let on_copy = on_event.clone();
            let snippet: String = text.chars().take(72).collect();
            v_flex().w_full().gap(spx(10.))
                .child(qr_preview_box(qr_image, snippet, h.share_offline_hint.to_string(), palette))
                .child(h_flex().w_full().justify_end().child(
                    action_button("btn-share-copy-text", h.share_copy_text, true).px(spx(14.))
                        .on_click(cx.listener(move |v, _, w, cx| { cx.stop_propagation(); on_copy(v, ShareModalEvent::CopyPayload, w, cx); })),
                )).into_any_element()
        }
        ShareModalPhase::CloudReady { qr_image, download_url, ttl_seconds, filename } => {
            let on_copy = on_event.clone();
            let snippet = filename.clone().unwrap_or_else(|| download_url.chars().take(72).collect());
            let hint = qollect_presenter::i18n::hud::share_cloud_ttl_hint(locale, *ttl_seconds);
            v_flex().w_full().gap(spx(10.))
                .child(qr_preview_box(qr_image, snippet, hint, palette))
                .child(h_flex().w_full().justify_end().child(
                    action_button("btn-share-copy-link", h.share_cloud_copy_link, true).px(spx(14.))
                        .on_click(cx.listener(move |v, _, w, cx| { cx.stop_propagation(); on_copy(v, ShareModalEvent::CopyPayload, w, cx); })),
                )).into_any_element()
        }
        ShareModalPhase::NeedsCloudConfirm { content_type, filename, payload_bytes, relay_endpoint } => {
            let (on_cancel, on_upload) = (on_event.clone(), on_event.clone());
            let host = relay_endpoint.trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/').to_string();
            let size_label = qollect_presenter::i18n::hud::format_share_size(*payload_bytes);
            let meta = filename.clone().unwrap_or_else(|| qollect_presenter::i18n::hud::share_content_type_label(locale, content_type).to_string());
            v_flex().w_full().min_w_0().gap(spx(10.)).pt(spx(4.))
                .child(h_flex().w_full().min_w_0().gap(spx(8.)).items_start()
                    .child(div().flex_shrink_0().pt(spx(2.)).child(lucide_icon("key-round", 16.0, palette.accent)))
                    .child(div().flex_1().min_w_0().text_size(spx(TEXT_CONTROL)).line_height(spx(17.)).text_color(palette.text_secondary).child(h.share_cloud_confirm_desc)))
                .child(v_flex().w_full().min_w_0().overflow_hidden().px(spx(10.)).py(spx(7.)).gap(spx(3.)).rounded(spx(RADIUS_MD)).bg(palette.surface_inset_bg())
                    .child(div().w_full().min_w_0().text_size(spx(TEXT_META)).font_medium().text_color(palette.text_primary).truncate().child(SharedString::from(meta)))
                    .child(h_flex().w_full().min_w_0().justify_between().gap(spx(8.))
                        .child(div().flex_1().min_w_0().text_size(spx(TEXT_MICRO)).text_color(palette.text_tertiary).truncate().child(SharedString::from(host)))
                        .child(div().flex_shrink_0().text_size(spx(TEXT_MICRO)).text_color(palette.text_tertiary).child(SharedString::from(size_label)))))
                .child(h_flex().w_full().justify_end().gap(spx(8.)).pt(spx(2.))
                    .child(action_button("btn-share-cancel-upload", h.share_cloud_btn_cancel, false).px(spx(12.))
                        .on_click(cx.listener(move |v, _, w, cx| { cx.stop_propagation(); on_cancel(v, ShareModalEvent::Close, w, cx); })))
                    .child(div().id("btn-share-confirm-upload-wrap").test_support().child(action_button("btn-share-confirm-upload", h.share_cloud_btn_upload, true).px(spx(14.))
                        .on_click(cx.listener(move |v, _, w, cx| { cx.stop_propagation(); on_upload(v, ShareModalEvent::ConfirmCloudUpload, w, cx); })))))
                .into_any_element()
        }
        ShareModalPhase::Error { message, show_settings_cta } => {
            let on_cfg = on_event.clone();
            v_flex().w_full().py(spx(12.)).gap(spx(12.)).items_center()
                .child(lucide_icon("circle-alert", 22.0, palette.danger_fg))
                .child(div().w_full().text_size(spx(TEXT_CONTROL)).line_height(spx(17.)).text_color(palette.danger_fg).child(SharedString::from(message.clone())))
                .when(*show_settings_cta, |col| col.child(h_flex().w_full().justify_end().child(
                    action_button("btn-share-open-settings", h.share_open_settings, true).px(spx(12.))
                        .on_click(cx.listener(move |v, _, w, cx| { cx.stop_propagation(); on_cfg(v, ShareModalEvent::OpenSettings, w, cx); })),
                ))).into_any_element()
        }
    };

    let close_btn = modal_close_btn("btn-share-modal-close", None, palette)
        .on_click(cx.listener(move |v, _, w, cx| { cx.stop_propagation(); on_x(v, ShareModalEvent::Close, w, cx); }));
    modal_backdrop("hud-share-modal-backdrop", corner_r, palette)
        .on_click(cx.listener(move |v, _, w, cx| { cx.stop_propagation(); on_bg(v, ShareModalEvent::Close, w, cx); }))
        .child(modal_card("hud-share-modal-card", 300.0, palette).test_support().max_h(px(modal_card_max_height(window))).overflow_y_scroll()
            .child(modal_header("qr-code", h.share_title, close_btn, palette)).child(body)
            .with_animation(("hud-share-card-anim", modal.seq), Animation::new(crate::theme::anim_duration(crate::theme::ANIM_FAST_MS)).with_easing(ease_out_quint()), |el, d| el.opacity(0.35 + 0.65 * d).mt(spx((1.0 - d) * 6.0))))
        .into_any_element()
}
