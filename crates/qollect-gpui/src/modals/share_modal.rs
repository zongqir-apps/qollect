//! Standalone E2EE QR & Relay Share Modal (`分享`).
//! Strictly decoupled from `hud_view.rs`: zero HTTP/crypto logic in UI — consumes
//! `PreparedShareModal` / `UploadedShareResult` from `qollect-presenter` & `qollect-core::share`.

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
    NeedsPrivacyConfirm {
        content_type: String,
        filename: Option<String>,
        payload_bytes: usize,
        relay_base_url: String,
        can_fallback_local_qr: bool,
    },
    Uploading {
        filename: Option<String>,
        payload_bytes: usize,
    },
    CloudReady {
        qr_image: Arc<Image>,
        download_url: String,
        ttl_seconds: u64,
        filename: Option<String>,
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
    ConfirmUpload,
    UseLocalQr,
    RetryPrepare,
    CopyPayload,
    SwitchToEmail,
}

fn format_bytes_human(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    }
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
                    .child("正在准备分享数据与二维码..."),
            )
            .into_any_element(),

        ShareModalPhase::LocalQr { qr_image, text } => {
            let on_copy = on_event.clone();
            let on_email = on_event.clone();
            let preview_snippet: String = text.chars().take(72).collect();
            v_flex()
                .w_full()
                .items_center()
                .gap(px(10.))
                .child(
                    div()
                        .id("share-qr-box")
                        .p(px(10.))
                        .rounded(px(12.))
                        .bg(rgba_alpha(0xFFFFFF, 1.0))
                        .border_1()
                        .border_color(palette.hairline)
                        .child(
                            img(Arc::clone(qr_image))
                                .w(px(184.))
                                .h(px(184.))
                                .object_fit(ObjectFit::Contain),
                        ),
                )
                .child(
                    h_flex()
                        .px(px(10.))
                        .py(px(4.))
                        .gap(px(5.))
                        .items_center()
                        .rounded(px(99.))
                        .bg(palette.accent_soft_bg)
                        .child(lucide_icon("shield-check", 12.5, palette.accent))
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(palette.accent)
                                .child("纯离线本地二维码 · 未上传任何服务器"),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .px(px(10.))
                        .py(px(6.))
                        .rounded(px(7.))
                        .bg(palette.input_bg)
                        .text_size(px(11.))
                        .text_color(palette.text_secondary)
                        .truncate()
                        .child(preview_snippet),
                )
                .child(
                    h_flex()
                        .w_full()
                        .pt(px(2.))
                        .justify_end()
                        .gap(px(8.))
                        .child(modal_btn(
                            "btn-share-to-email",
                            "发到邮箱",
                            false,
                            palette,
                            cx,
                            move |v, w, cx| on_email(v, ShareModalEvent::SwitchToEmail, w, cx),
                        ))
                        .child(modal_btn(
                            "btn-share-copy",
                            "复制文本",
                            true,
                            palette,
                            cx,
                            move |v, w, cx| on_copy(v, ShareModalEvent::CopyPayload, w, cx),
                        )),
                )
                .into_any_element()
        }

        ShareModalPhase::NeedsPrivacyConfirm {
            content_type,
            filename,
            payload_bytes,
            relay_base_url,
            can_fallback_local_qr,
        } => {
            let on_confirm = on_event.clone();
            let on_local_qr = on_event.clone();
            let on_email = on_event.clone();
            let on_cancel = on_event.clone();
            let type_label = match content_type.as_str() {
                "image" => "图片",
                "file" => "文件",
                _ => "长文本",
            };
            let target_desc = match filename {
                Some(name) => format!("{type_label} · {name} ({})", format_bytes_human(*payload_bytes)),
                None => format!("{type_label} ({})", format_bytes_human(*payload_bytes)),
            };
            v_flex()
                .w_full()
                .gap(px(10.))
                .child(
                    v_flex()
                        .w_full()
                        .p(px(11.))
                        .gap(px(6.))
                        .rounded(px(9.))
                        .bg(palette.accent_soft_bg)
                        .border_1()
                        .border_color(palette.hairline)
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(6.))
                                .child(lucide_icon("lock", 13.5, palette.accent))
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .font_semibold()
                                        .text_color(palette.accent)
                                        .child("AES-256-GCM 本地端到端加密 · 10 分钟阅后即焚"),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(palette.text_secondary)
                                .child(if *can_fallback_local_qr {
                                    "非 ASCII 长文本默认先在本地用随机 256 位密钥加密，再上传密文至中继生成精简短链二维码（避免中文二维码过密难扫）。服务器无法解密，如希望纯离线也可改用离线二维码。"
                                } else {
                                    "内容超过本地二维码容量（450B）或属于图片/文件。点击确认后，先在本地用随机 256 位密钥加密，再上传密文至中继，解密密钥仅保存在链接 # 后，服务器无法解密。"
                                }),
                        ),
                )
                .child(
                    v_flex()
                        .w_full()
                        .p(px(9.))
                        .gap(px(4.))
                        .rounded(px(8.))
                        .bg(palette.input_bg)
                        .child(
                            h_flex()
                                .justify_between()
                                .text_size(px(11.))
                                .child(div().text_color(palette.text_tertiary).child("待分享内容"))
                                .child(div().text_color(palette.text_primary).child(target_desc)),
                        )
                        .child(
                            h_flex()
                                .justify_between()
                                .text_size(px(11.))
                                .child(div().text_color(palette.text_tertiary).child("加密中继"))
                                .child(
                                    div()
                                        .text_color(palette.text_secondary)
                                        .truncate()
                                        .child(relay_base_url.clone()),
                                ),
                        ),
                )
                .child(
                    h_flex()
                        .w_full()
                        .pt(px(2.))
                        .flex_wrap()
                        .gap(px(6.))
                        .justify_between()
                        .items_center()
                        .child(
                            h_flex()
                                .gap(px(6.))
                                .when(*can_fallback_local_qr, |row| {
                                    row.child(modal_btn(
                                        "btn-share-local-qr",
                                        "改用离线二维码",
                                        false,
                                        palette,
                                        cx,
                                        move |v, w, cx| on_local_qr(v, ShareModalEvent::UseLocalQr, w, cx),
                                    ))
                                })
                                .child(modal_btn(
                                    "btn-share-fallback-email",
                                    "改用发到邮箱",
                                    false,
                                    palette,
                                    cx,
                                    move |v, w, cx| on_email(v, ShareModalEvent::SwitchToEmail, w, cx),
                                )),
                        )
                        .child(
                            h_flex()
                                .gap(px(6.))
                                .child(modal_btn(
                                    "btn-share-cancel",
                                    "取消",
                                    false,
                                    palette,
                                    cx,
                                    move |v, w, cx| on_cancel(v, ShareModalEvent::Close, w, cx),
                                ))
                                .child(modal_btn(
                                    "btn-share-confirm-upload",
                                    "加密上传并生成二维码",
                                    true,
                                    palette,
                                    cx,
                                    move |v, w, cx| {
                                        on_confirm(v, ShareModalEvent::ConfirmUpload, w, cx)
                                    },
                                )),
                        ),
                )
                .into_any_element()
        }

        ShareModalPhase::Uploading {
            filename,
            payload_bytes,
        } => {
            let on_cancel = on_event.clone();
            let detail = match filename {
                Some(name) => format!("正在加密并上传 {name} ({})...", format_bytes_human(*payload_bytes)),
                None => format!("正在本地加密并上传 ({})...", format_bytes_human(*payload_bytes)),
            };
            v_flex()
                .w_full()
                .py(px(22.))
                .items_center()
                .gap(px(10.))
                .child(lucide_icon("cloud-upload", 24.0, palette.accent))
                .child(div().text_size(px(12.)).text_color(palette.text_secondary).child(detail))
                .child(modal_btn(
                    "btn-share-abort",
                    "取消",
                    false,
                    palette,
                    cx,
                    move |v, w, cx| on_cancel(v, ShareModalEvent::Close, w, cx),
                ))
                .into_any_element()
        }

        ShareModalPhase::CloudReady {
            qr_image,
            download_url,
            ttl_seconds,
            filename,
        } => {
            let on_copy = on_event.clone();
            let on_email = on_event.clone();
            let mins = ((*ttl_seconds).max(60) + 59) / 60;
            let ttl_note = match filename {
                Some(name) => format!("{name} · 约 {mins} 分钟后自动销毁"),
                None => format!("端到端加密链接 · 约 {mins} 分钟后自动销毁"),
            };
            v_flex()
                .w_full()
                .items_center()
                .gap(px(10.))
                .child(
                    div()
                        .id("share-cloud-qr-box")
                        .p(px(10.))
                        .rounded(px(12.))
                        .bg(rgba_alpha(0xFFFFFF, 1.0))
                        .border_1()
                        .border_color(palette.hairline)
                        .child(
                            img(Arc::clone(qr_image))
                                .w(px(184.))
                                .h(px(184.))
                                .object_fit(ObjectFit::Contain),
                        ),
                )
                .child(
                    h_flex()
                        .px(px(10.))
                        .py(px(4.))
                        .gap(px(5.))
                        .items_center()
                        .rounded(px(99.))
                        .bg(palette.accent_soft_bg)
                        .child(lucide_icon("lock", 12.0, palette.accent))
                        .child(div().text_size(px(11.)).text_color(palette.accent).child(ttl_note)),
                )
                .child(
                    div()
                        .w_full()
                        .px(px(10.))
                        .py(px(6.))
                        .rounded(px(7.))
                        .bg(palette.input_bg)
                        .text_size(px(10.5))
                        .text_color(palette.text_secondary)
                        .truncate()
                        .child(SharedString::from(download_url.clone())),
                )
                .child(
                    h_flex()
                        .w_full()
                        .pt(px(2.))
                        .justify_end()
                        .gap(px(8.))
                        .child(modal_btn(
                            "btn-share-cloud-email",
                            "发到邮箱",
                            false,
                            palette,
                            cx,
                            move |v, w, cx| on_email(v, ShareModalEvent::SwitchToEmail, w, cx),
                        ))
                        .child(modal_btn(
                            "btn-share-copy-url",
                            "复制加密链接",
                            true,
                            palette,
                            cx,
                            move |v, w, cx| on_copy(v, ShareModalEvent::CopyPayload, w, cx),
                        )),
                )
                .into_any_element()
        }

        ShareModalPhase::Error { message } => {
            let on_retry = on_event.clone();
            let on_email = on_event.clone();
            v_flex()
                .w_full()
                .gap(px(10.))
                .child(
                    div()
                        .w_full()
                        .p(px(10.))
                        .rounded(px(8.))
                        .bg(palette.danger_hover_bg)
                        .text_size(px(11.5))
                        .text_color(palette.danger_fg)
                        .child(message.clone()),
                )
                .child(
                    h_flex()
                        .w_full()
                        .justify_end()
                        .gap(px(8.))
                        .child(modal_btn(
                            "btn-share-err-email",
                            "改用发到邮箱",
                            false,
                            palette,
                            cx,
                            move |v, w, cx| on_email(v, ShareModalEvent::SwitchToEmail, w, cx),
                        ))
                        .child(modal_btn(
                            "btn-share-retry",
                            "重试",
                            true,
                            palette,
                            cx,
                            move |v, w, cx| on_retry(v, ShareModalEvent::RetryPrepare, w, cx),
                        )),
                )
                .into_any_element()
        }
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
        .px(px(16.))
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
                .max_w(px(360.))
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
                                .min_w_0()
                                .child(lucide_icon("qr-code", 14.5, palette.accent))
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .font_semibold()
                                        .text_color(palette.text_primary)
                                        .child("二维码分享"),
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

fn modal_btn<V: 'static, F>(
    id: &'static str,
    label: &'static str,
    primary: bool,
    palette: &MacHudPalette,
    cx: &mut Context<V>,
    on_click: F,
) -> impl IntoElement
where
    F: Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
{
    let bg = if primary { palette.accent } else { palette.chip_bg };
    let fg = if primary {
        palette.text_on_accent
    } else {
        palette.text_primary
    };
    let hover_bg = if primary {
        palette.accent
    } else {
        palette.hover_pill_bg
    };
    div()
        .id(id)
        .h(px(28.))
        .px(px(12.))
        .rounded(px(99.))
        .bg(bg)
        .text_color(fg)
        .text_size(px(11.5))
        .font_semibold()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            on_click(this, window, cx);
        }))
        .child(label)
}
