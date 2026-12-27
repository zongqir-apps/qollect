//! Standalone full-window Image Lightbox with mouse-wheel zoom (`0.5×`–`4.0×`),
//! quick Save-to-Downloads, and Reveal-in-Folder actions.

use std::path::PathBuf;

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, Entity, MouseButton, ObjectFit, RetainAllImageCache, ScrollDelta,
    ScrollEvent, Window, div, img, px,
};

use crate::theme::{MacHudPalette, lucide_icon, rgba_alpha};

#[derive(Debug, Clone)]
pub struct LightboxState {
    pub item_id: String,
    pub image_path: String,
    pub zoom: f32,
}

impl LightboxState {
    pub fn new(item_id: String, image_path: String) -> Self {
        Self {
            item_id,
            image_path,
            zoom: 1.0,
        }
    }

    pub fn adjust_zoom(&mut self, delta: f32) {
        self.zoom = (self.zoom + delta).clamp(0.5, 4.0);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightboxEvent {
    Close,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    SaveCopy,
    RevealInFolder,
}

pub fn render_lightbox_modal<V: 'static, F>(
    lb: &LightboxState,
    image_cache: &Entity<RetainAllImageCache>,
    palette: &MacHudPalette,
    cx: &mut Context<V>,
    on_event: F,
) -> AnyElement
where
    F: Fn(&mut V, LightboxEvent, &mut Window, &mut Context<V>) + Clone + 'static,
{
    let on_bg = on_event.clone();
    let on_wheel = on_event.clone();
    let on_out = on_event.clone();
    let on_reset = on_event.clone();
    let on_in = on_event.clone();
    let on_save = on_event.clone();
    let on_reveal = on_event.clone();
    let on_close = on_event.clone();

    let zoom_pct = format!("{}%", (lb.zoom * 100.0).round() as i32);
    let stage_w = (380.0 * lb.zoom).clamp(200.0, 1800.0);
    let stage_h = (360.0 * lb.zoom).clamp(180.0, 1600.0);
    let fg_white = rgba_alpha(0xFFFFFF, 0.94);
    let pill_bg = rgba_alpha(0x1C1C1E, 0.86);
    let pill_hover = rgba_alpha(0x3A3A3C, 0.92);

    let bar_btn = |id: &'static str,
                   icon: &'static str,
                   label: Option<&'static str>,
                   cb: Box<dyn Fn(&mut V, &mut Window, &mut Context<V>)>,
                   cx: &mut Context<V>|
     -> AnyElement {
        h_flex()
            .id(id)
            .h(px(28.))
            .px(px(if label.is_some() { 10. } else { 8. }))
            .gap(px(5.))
            .items_center()
            .justify_center()
            .rounded(px(99.))
            .bg(pill_bg)
            .border_1()
            .border_color(rgba_alpha(0xFFFFFF, 0.16))
            .cursor_pointer()
            .hover(move |s| s.bg(pill_hover))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |v, _, w, cx| {
                cx.stop_propagation();
                cb(v, w, cx);
            }))
            .child(lucide_icon(icon, 13.0, fg_white))
            .when_some(label, |row, txt| {
                row.child(div().text_size(px(11.5)).text_color(fg_white).child(txt))
            })
            .into_any_element()
    };

    div()
        .id("hud-lightbox-backdrop")
        .occlude()
        .absolute()
        .inset_0()
        .size_full()
        .bg(rgba_alpha(0x000000, 0.84))
        .flex()
        .flex_col()
        .on_mouse_down(MouseButton::Left, cx.listener(move |v, _, w, cx| {
            cx.stop_propagation();
            on_bg(v, LightboxEvent::Close, w, cx);
        }))
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_scroll(cx.listener(move |v, ev: &ScrollEvent, w, cx| {
            cx.stop_propagation();
            let dy = match ev.delta {
                ScrollDelta::Lines(d) => d.y,
                ScrollDelta::Pixels(d) => f32::from(d.y) / 30.0,
            };
            if dy > 0.0 {
                on_wheel(v, LightboxEvent::ZoomIn, w, cx);
            } else if dy < 0.0 {
                on_wheel(v, LightboxEvent::ZoomOut, w, cx);
            }
        }))
        .child(
            h_flex()
                .w_full()
                .p(px(12.))
                .items_center()
                .justify_between()
                .child(
                    h_flex()
                        .gap(px(6.))
                        .child(bar_btn(
                            "btn-lb-save",
                            "download",
                            Some("另存到下载"),
                            Box::new(move |v, w, cx| on_save(v, LightboxEvent::SaveCopy, w, cx)),
                            cx,
                        ))
                        .child(bar_btn(
                            "btn-lb-reveal",
                            "folder-open",
                            Some("所在文件夹"),
                            Box::new(move |v, w, cx| {
                                on_reveal(v, LightboxEvent::RevealInFolder, w, cx)
                            }),
                            cx,
                        )),
                )
                .child(bar_btn(
                    "btn-lb-close",
                    "x",
                    None,
                    Box::new(move |v, w, cx| on_close(v, LightboxEvent::Close, w, cx)),
                    cx,
                )),
        )
        .child(
            div()
                .id("hud-lightbox-stage")
                .flex_1()
                .w_full()
                .overflow_scroll()
                .flex()
                .items_center()
                .justify_center()
                .p(px(12.))
                .child(
                    div()
                        .w(px(stage_w))
                        .h(px(stage_h))
                        .rounded(px(8.))
                        .overflow_hidden()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            img(PathBuf::from(&lb.image_path))
                                .image_cache(image_cache)
                                .id("hud-lightbox-image")
                                .size_full()
                                .object_fit(ObjectFit::Contain),
                        ),
                ),
        )
        .child(
            h_flex()
                .w_full()
                .pb(px(14.))
                .justify_center()
                .child(
                    h_flex()
                        .gap(px(6.))
                        .items_center()
                        .child(bar_btn(
                            "btn-lb-zoom-out",
                            "zoom-out",
                            None,
                            Box::new(move |v, w, cx| on_out(v, LightboxEvent::ZoomOut, w, cx)),
                            cx,
                        ))
                        .child(
                            div()
                                .id("btn-lb-zoom-reset")
                                .h(px(28.))
                                .px(px(10.))
                                .rounded(px(99.))
                                .bg(pill_bg)
                                .border_1()
                                .border_color(rgba_alpha(0xFFFFFF, 0.16))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .font_semibold()
                                .text_color(fg_white)
                                .hover(move |s| s.bg(pill_hover))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(move |v, _, w, cx| {
                                    cx.stop_propagation();
                                    on_reset(v, LightboxEvent::ZoomReset, w, cx);
                                }))
                                .child(zoom_pct),
                        )
                        .child(bar_btn(
                            "btn-lb-zoom-in",
                            "zoom-in",
                            None,
                            Box::new(move |v, w, cx| on_in(v, LightboxEvent::ZoomIn, w, cx)),
                            cx,
                        )),
                ),
        )
        .when(palette.is_dark, |el| el)
        .into_any_element()
}
