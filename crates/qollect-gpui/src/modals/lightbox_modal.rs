//! Full-window Image Lightbox: wheel zoom (`0.5×`–`6.0×`), drag-to-pan, double-click `1×↔2×`, Save & Reveal.

use std::path::PathBuf;

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::TestSupportExt as _;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, ClickEvent, Context, Entity, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, ScrollDelta,
    ScrollEvent, Window, div, ease_out_quint, img, px,
};

use crate::hud_view::BoundedImageCache;

use crate::keymap::{HUD_QUICK_NOTE_CONTEXT, HudSmartEscape};
use crate::theme::{MacHudPalette, RADIUS_MD, RADIUS_PILL, lucide_icon};

#[derive(Debug, Clone)]
pub struct LightboxState {
    pub item_id: String,
    pub image_path: String,
    pub zoom: f32,
    pub pan_x: f32,
    pub pan_y: f32,
    pub drag_origin: Option<(f32, f32, f32, f32)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightboxLocalOutcome {
    Ignored,
    Updated,
    Unhandled,
}

fn stage_bounds(vp_w: f32, vp_h: f32, zoom: f32) -> (f32, f32, f32, f32) {
    let base_w = (vp_w - 40.0).max(260.0);
    let base_h = (vp_h - 120.0).max(220.0);
    let stage_w = (base_w * zoom).clamp(180.0, 3200.0);
    let stage_h = (base_h * zoom).clamp(160.0, 2800.0);
    (base_w, base_h, stage_w, stage_h)
}

impl LightboxState {
    pub fn new(item_id: String, image_path: String) -> Self {
        Self { item_id, image_path, zoom: 1.0, pan_x: 0.0, pan_y: 0.0, drag_origin: None }
    }

    pub fn adjust_zoom(&mut self, delta: f32) {
        self.zoom = (self.zoom + delta).clamp(0.5, 6.0);
        if self.zoom <= 1.0 { self.pan_x = 0.0; self.pan_y = 0.0; }
    }

    pub fn toggle_double_zoom(&mut self) {
        if (self.zoom - 1.0).abs() < 0.05 { self.zoom = 2.0; } else { self.zoom = 1.0; self.pan_x = 0.0; self.pan_y = 0.0; }
    }

    pub fn clamp_pan(&mut self, max_x: f32, max_y: f32) {
        let mx = max_x.max(0.0);
        let my = max_y.max(0.0);
        self.pan_x = self.pan_x.clamp(-mx, mx);
        self.pan_y = self.pan_y.clamp(-my, my);
    }

    pub fn apply_local_event(&mut self, ev: LightboxEvent, vp_w: f32, vp_h: f32) -> LightboxLocalOutcome {
        match ev {
            LightboxEvent::ZoomIn => self.adjust_zoom(0.25),
            LightboxEvent::ZoomOut => self.adjust_zoom(-0.25),
            LightboxEvent::ZoomReset => { self.zoom = 1.0; self.pan_x = 0.0; self.pan_y = 0.0; }
            LightboxEvent::DoubleClickZoom => self.toggle_double_zoom(),
            LightboxEvent::DragStart(x, y) => {
                if self.zoom <= 1.0 { return LightboxLocalOutcome::Ignored; }
                self.drag_origin = Some((x, y, self.pan_x, self.pan_y));
            }
            LightboxEvent::DragMove(x, y) => {
                if self.zoom <= 1.0 {
                    self.drag_origin = None;
                    return LightboxLocalOutcome::Ignored;
                }
                let Some((ox, oy, px0, py0)) = self.drag_origin else {
                    return LightboxLocalOutcome::Ignored;
                };
                let (base_w, base_h, stage_w, stage_h) = stage_bounds(vp_w, vp_h, self.zoom);
                self.pan_x = px0 + (x - ox);
                self.pan_y = py0 + (y - oy);
                self.clamp_pan((stage_w - base_w) * 0.5, (stage_h - base_h) * 0.5);
            }
            LightboxEvent::DragEnd => {
                if self.drag_origin.take().is_none() { return LightboxLocalOutcome::Ignored; }
            }
            LightboxEvent::Close | LightboxEvent::RevealInFolder | LightboxEvent::SaveCopy => {
                return LightboxLocalOutcome::Unhandled;
            }
        }
        LightboxLocalOutcome::Updated
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LightboxEvent {
    Close,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    DoubleClickZoom,
    DragStart(f32, f32),
    DragMove(f32, f32),
    DragEnd,
    SaveCopy,
    RevealInFolder,
}

pub(crate) fn render_lightbox_modal<V: 'static, F>(
    lb: &LightboxState,
    image_cache: &Entity<BoundedImageCache>,
    locale: qollect_presenter::Locale,
    corner_r: f32,
    palette: &MacHudPalette,
    window: &Window,
    cx: &mut Context<V>,
    on_event: F,
) -> AnyElement
where
    F: Fn(&mut V, LightboxEvent, &mut Window, &mut Context<V>) + Clone + 'static,
{
    let h = qollect_presenter::hud_text(locale);
    let vp = window.viewport_size();
    let (_, _, stage_w, stage_h) = stage_bounds(f32::from(vp.width), f32::from(vp.height), lb.zoom);
    let (backdrop_bg, pbg, phov, pborder, fg) = palette.lightbox_palette();

    let bar_btn = |id: &'static str, icon: &'static str, label: Option<&'static str>, ev: LightboxEvent, cb: F, cx: &mut Context<V>| -> AnyElement {
        h_flex().id(id).test_support().h(px(28.)).px(px(if label.is_some() { 10. } else { 8. })).gap(px(5.)).items_center().justify_center()
            .rounded(px(RADIUS_PILL)).bg(pbg).border_1().border_color(pborder).cursor_pointer().hover(move |s| s.bg(phov))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |v, _, w, cx| { cx.stop_propagation(); cb(v, ev, w, cx); }))
            .child(lucide_icon(icon, 13.0, fg))
            .when_some(label, |r, t| r.child(div().text_size(px(11.5)).text_color(fg).child(t)))
            .into_any_element()
    };

    let (on_bg, on_esc, on_wheel, on_down, on_move, on_up, on_up_out, on_dbl, on_reset) = (
        on_event.clone(), on_event.clone(), on_event.clone(), on_event.clone(),
        on_event.clone(), on_event.clone(), on_event.clone(), on_event.clone(), on_event.clone(),
    );

    div()
        .id("hud-lightbox-backdrop").test_support().key_context(HUD_QUICK_NOTE_CONTEXT).occlude().absolute().inset_0().size_full().rounded(px(corner_r)).bg(backdrop_bg).flex().flex_col()
        .on_action(cx.listener(move |v, _: &HudSmartEscape, w, cx| { cx.stop_propagation(); on_esc(v, LightboxEvent::Close, w, cx); }))
        .on_mouse_down(MouseButton::Left, cx.listener(move |v, _, w, cx| { cx.stop_propagation(); on_bg(v, LightboxEvent::Close, w, cx); }))
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_mouse_move(cx.listener(move |v, ev: &MouseMoveEvent, w, cx| {
            if ev.pressed_button != Some(MouseButton::Left) {
                on_move(v, LightboxEvent::DragEnd, w, cx);
                return;
            }
            on_move(v, LightboxEvent::DragMove(f32::from(ev.position.x), f32::from(ev.position.y)), w, cx);
        }))
        .on_mouse_up(MouseButton::Left, cx.listener(move |v, _: &MouseUpEvent, w, cx| {
            on_up(v, LightboxEvent::DragEnd, w, cx);
        }))
        .on_mouse_up_out(MouseButton::Left, cx.listener(move |v, _: &MouseUpEvent, w, cx| {
            on_up_out(v, LightboxEvent::DragEnd, w, cx);
        }))
        .on_scroll(cx.listener(move |v, ev: &ScrollEvent, w, cx| {
            cx.stop_propagation();
            let dy = match ev.delta { ScrollDelta::Lines(d) => d.y, ScrollDelta::Pixels(d) => f32::from(d.y) / 30.0 };
            if dy > 0.0 { on_wheel(v, LightboxEvent::ZoomIn, w, cx); } else if dy < 0.0 { on_wheel(v, LightboxEvent::ZoomOut, w, cx); }
        }))
        .child(
            h_flex().w_full().p(px(12.)).items_center().justify_between()
                .child(
                    h_flex().gap(px(6.))
                        .child(bar_btn("btn-lb-save", "download", Some(h.lb_save_copy), LightboxEvent::SaveCopy, on_event.clone(), cx))
                        .child(bar_btn("btn-lb-reveal", "folder-open", Some(h.lb_reveal), LightboxEvent::RevealInFolder, on_event.clone(), cx)),
                )
                .child(bar_btn("btn-lb-close", "x", None, LightboxEvent::Close, on_event.clone(), cx)),
        )
        .child(
            div().id("hud-lightbox-stage").relative().flex_1().w_full().overflow_hidden().flex().items_center().justify_center()
                .child(
                    div()
                        .id("hud-lightbox-image-frame").relative().left(px(lb.pan_x)).top(px(lb.pan_y))
                        .w(px(stage_w)).h(px(stage_h)).rounded(px(RADIUS_MD)).overflow_hidden().cursor_grab()
                        .on_mouse_down(MouseButton::Left, cx.listener(move |v, ev: &MouseDownEvent, w, cx| {
                            cx.stop_propagation();
                            on_down(v, LightboxEvent::DragStart(f32::from(ev.position.x), f32::from(ev.position.y)), w, cx);
                        }))
                        .on_click(cx.listener(move |v, ev: &ClickEvent, w, cx| {
                            cx.stop_propagation();
                            if ev.click_count() >= 2 { on_dbl(v, LightboxEvent::DoubleClickZoom, w, cx); }
                        }))
                        .child(img(PathBuf::from(&lb.image_path)).image_cache(image_cache).id("hud-lightbox-image").size_full().object_fit(ObjectFit::Contain)),
                ),
        )
        .child(
            h_flex().w_full().pb(px(14.)).justify_center().child(
                h_flex().gap(px(6.)).items_center()
                    .child(bar_btn("btn-lb-zoom-out", "zoom-out", None, LightboxEvent::ZoomOut, on_event.clone(), cx))
                    .child(
                        div().id("btn-lb-zoom-reset").h(px(28.)).px(px(10.)).rounded(px(RADIUS_PILL)).bg(pbg).border_1().border_color(pborder)
                            .flex().items_center().justify_center().cursor_pointer().text_size(px(11.5)).font_medium().text_color(fg).hover(move |s| s.bg(phov))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |v, _, w, cx| { cx.stop_propagation(); on_reset(v, LightboxEvent::ZoomReset, w, cx); }))
                            .child(format!("{}%", (lb.zoom * 100.0).round() as i32)),
                    )
                    .child(bar_btn("btn-lb-zoom-in", "zoom-in", None, LightboxEvent::ZoomIn, on_event, cx)),
            ),
        )
        .with_animation(
            "hud-lightbox-anim",
            Animation::new(std::time::Duration::from_millis(crate::theme::ANIM_FAST_MS)).with_easing(ease_out_quint()),
            |el, d| el.opacity(0.35 + 0.65 * d),
        )
        .into_any_element()
}
