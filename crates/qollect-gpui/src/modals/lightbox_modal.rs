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
use crate::theme::{MacHudPalette, RADIUS_MD, RADIUS_PILL, TEXT_CONTROL, TEXT_META, current_ui_scale, lucide_icon, spx, text_tooltip};

#[derive(Debug, Clone)]
pub struct LightboxState {
    pub item_id: String,
    pub image_path: String,
    pub thumb_path: Option<String>,
    pub image_pos: usize,
    pub image_total: usize,
    pub zoom: f32,
    pub pan_x: f32,
    pub pan_y: f32,
    pub drag_origin: Option<(f32, f32, f32, f32)>,
    pub drag_moved: bool,
    pub suppress_next_backdrop_click: bool,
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

pub fn zoom_delta_from_scroll(delta: ScrollDelta) -> f32 {
    match delta {
        ScrollDelta::Lines(d) => {
            if d.y > 0.0 { 0.25 } else if d.y < 0.0 { -0.25 } else { 0.0 }
        }
        ScrollDelta::Pixels(d) => {
            let py = f32::from(d.y);
            if py.abs() < 0.5 { 0.0 } else { (py / 480.0).clamp(-0.35, 0.35) }
        }
    }
}

impl LightboxState {
    pub fn new(item_id: String, image_path: String) -> Self {
        Self {
            item_id, image_path, thumb_path: None, image_pos: 0, image_total: 1,
            zoom: 1.0, pan_x: 0.0, pan_y: 0.0,
            drag_origin: None, drag_moved: false, suppress_next_backdrop_click: false,
        }
    }

    pub fn with_gallery_pos(mut self, pos: usize, total: usize) -> Self {
        self.image_pos = pos;
        self.image_total = total.max(1);
        self
    }

    pub fn with_thumbnail(mut self, thumb_path: Option<String>) -> Self {
        self.thumb_path = thumb_path.filter(|p| !p.trim().is_empty());
        self
    }

    pub fn should_evict_raw_on_close(&self) -> bool {
        let raw = self.image_path.trim();
        !raw.is_empty() && self.thumb_path.as_deref().map(str::trim) != Some(raw)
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

    fn reclamp_pan_for_viewport(&mut self, vp_w: f32, vp_h: f32) {
        if self.zoom > 1.0 {
            let (base_w, base_h, stage_w, stage_h) = stage_bounds(vp_w, vp_h, self.zoom);
            self.clamp_pan((stage_w - base_w) * 0.5, (stage_h - base_h) * 0.5);
        }
    }

    pub fn apply_local_event(&mut self, ev: LightboxEvent, vp_w: f32, vp_h: f32) -> LightboxLocalOutcome {
        match ev {
            LightboxEvent::ZoomIn => { self.adjust_zoom(0.25); self.reclamp_pan_for_viewport(vp_w, vp_h); }
            LightboxEvent::ZoomOut => { self.adjust_zoom(-0.25); self.reclamp_pan_for_viewport(vp_w, vp_h); }
            LightboxEvent::ZoomBy(delta) => {
                if delta.abs() < 1e-4 { return LightboxLocalOutcome::Ignored; }
                self.adjust_zoom(delta);
                self.reclamp_pan_for_viewport(vp_w, vp_h);
            }
            LightboxEvent::ZoomReset => { self.zoom = 1.0; self.pan_x = 0.0; self.pan_y = 0.0; }
            LightboxEvent::ActualSize => {
                if (self.zoom - 2.0).abs() < 0.05 { self.zoom = 1.0; self.pan_x = 0.0; self.pan_y = 0.0; }
                else { self.zoom = 2.0; self.reclamp_pan_for_viewport(vp_w, vp_h); }
            }
            LightboxEvent::DoubleClickZoom => { self.toggle_double_zoom(); self.reclamp_pan_for_viewport(vp_w, vp_h); }
            LightboxEvent::DoubleClickZoomAt(cx_pos, cy_pos) => {
                if (self.zoom - 1.0).abs() < 0.05 {
                    self.zoom = 2.0;
                    self.pan_x = (vp_w * 0.5 - cx_pos) * 0.9;
                    self.pan_y = (vp_h * 0.5 - cy_pos) * 0.9;
                    self.reclamp_pan_for_viewport(vp_w, vp_h);
                } else {
                    self.zoom = 1.0; self.pan_x = 0.0; self.pan_y = 0.0;
                }
            }
            LightboxEvent::DragStart(x, y) => {
                self.drag_moved = false;
                self.suppress_next_backdrop_click = false;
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
                if (x - ox).hypot(y - oy) > 3.0 {
                    self.drag_moved = true;
                }
                self.pan_x = px0 + (x - ox);
                self.pan_y = py0 + (y - oy);
                self.reclamp_pan_for_viewport(vp_w, vp_h);
            }
            LightboxEvent::DragEnd => {
                if self.drag_origin.take().is_none() { return LightboxLocalOutcome::Ignored; }
                if self.drag_moved {
                    self.suppress_next_backdrop_click = true;
                }
                self.drag_moved = false;
            }
            LightboxEvent::BackdropClick => {
                if self.suppress_next_backdrop_click {
                    self.suppress_next_backdrop_click = false;
                    return LightboxLocalOutcome::Ignored;
                }
                return LightboxLocalOutcome::Unhandled;
            }
            LightboxEvent::Close | LightboxEvent::RevealInFolder | LightboxEvent::SaveCopy | LightboxEvent::PrevImage | LightboxEvent::NextImage => {
                return LightboxLocalOutcome::Unhandled;
            }
        }
        LightboxLocalOutcome::Updated
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LightboxEvent {
    Close,
    BackdropClick,
    ZoomIn,
    ZoomOut,
    ZoomBy(f32),
    ZoomReset,
    ActualSize,
    DoubleClickZoom,
    DoubleClickZoomAt(f32, f32),
    DragStart(f32, f32),
    DragMove(f32, f32),
    DragEnd,
    PrevImage,
    NextImage,
    SaveCopy,
    RevealInFolder,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_lightbox_modal<V: 'static, F>(
    lb: &LightboxState,
    image_cache: &Entity<BoundedImageCache>,
    locale: qollect_presenter::Locale,
    corner_r: f32,
    palette: &MacHudPalette,
    window: &mut Window,
    cx: &mut Context<V>,
    on_event: F,
) -> AnyElement
where
    F: Fn(&mut V, LightboxEvent, &mut Window, &mut Context<V>) + Clone + 'static,
{
    let h = qollect_presenter::hud_text(locale);
    let vp = window.viewport_size();
    let vp_w = f32::from(vp.width);
    let compact = crate::hud_view::is_compact_hud_width(vp_w, current_ui_scale());
    let (_, _, stage_w, stage_h) = stage_bounds(vp_w, f32::from(vp.height), lb.zoom);
    let (backdrop_bg, pbg, phov, pborder, fg) = palette.lightbox_palette();
    let raw_res = gpui_kit::Resource::from(PathBuf::from(&lb.image_path));
    let raw_ready = image_cache.read(cx).has_cached(&raw_res);
    let thumb_underlay = (!raw_ready)
        .then(|| lb.thumb_path.as_deref())
        .flatten()
        .map(str::trim)
        .filter(|tp| !tp.is_empty() && *tp != lb.image_path.trim())
        .map(ToString::to_string);
    let has_thumb_underlay = thumb_underlay.is_some();

    let bar_btn = |id: &'static str, icon: &'static str, label: Option<&'static str>, tip: Option<&'static str>, ev: LightboxEvent, cb: F, cx: &mut Context<V>| -> AnyElement {
        h_flex().id(id).test_support().h(spx(28.)).px(spx(if label.is_some() { 10. } else { 8. })).gap(spx(5.)).items_center().justify_center()
            .rounded(spx(RADIUS_PILL)).bg(pbg).border_1().border_color(pborder).cursor_pointer().hover(move |s| s.bg(phov))
            .when_some(tip, |el, t| el.tooltip(text_tooltip(t)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |v, _, w, cx| { cx.stop_propagation(); cb(v, ev, w, cx); }))
            .child(lucide_icon(icon, 13.0, fg))
            .when_some(label, |r, t| r.child(div().text_size(spx(TEXT_META)).text_color(fg).child(t)))
            .into_any_element()
    };

    let (on_bg, on_esc, on_wheel, on_down, on_move, on_up, on_up_out, on_dbl, on_reset) = (
        on_event.clone(), on_event.clone(), on_event.clone(), on_event.clone(),
        on_event.clone(), on_event.clone(), on_event.clone(), on_event.clone(), on_event.clone(),
    );

    let mut raw_img = img(PathBuf::from(&lb.image_path))
        .image_cache(image_cache)
        .id("hud-lightbox-image")
        .size_full()
        .object_fit(ObjectFit::Contain)
        .with_fallback(move || {
            div().size_full().flex().items_center().justify_center()
                .text_size(spx(TEXT_CONTROL)).text_color(fg).child(h.body_image_missing).into_any_element()
        });
    if !has_thumb_underlay {
        raw_img = raw_img.with_loading(move || {
            div().size_full().flex().items_center().justify_center()
                .text_size(spx(TEXT_CONTROL)).text_color(fg).child(h.body_loading_image).into_any_element()
        });
    }

    div()
        .id("hud-lightbox-backdrop").test_support().key_context(HUD_QUICK_NOTE_CONTEXT).occlude().absolute().inset_0().size_full().rounded(px(corner_r)).bg(backdrop_bg).flex().flex_col()
        .on_action(cx.listener(move |v, _: &HudSmartEscape, w, cx| { cx.stop_propagation(); on_esc(v, LightboxEvent::Close, w, cx); }))
        .on_click(cx.listener(move |v, _, w, cx| { cx.stop_propagation(); on_bg(v, LightboxEvent::BackdropClick, w, cx); }))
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
            let delta = zoom_delta_from_scroll(ev.delta);
            if delta.abs() >= 1e-4 {
                on_wheel(v, LightboxEvent::ZoomBy(delta), w, cx);
            }
        }))
        .child(
            h_flex().w_full().p(spx(12.)).items_center().justify_between()
                .child(
                    h_flex().gap(spx(6.))
                        .child(bar_btn("btn-lb-save", "download", (!compact).then_some(h.lb_save_copy), compact.then_some(h.lb_save_copy), LightboxEvent::SaveCopy, on_event.clone(), cx))
                        .child(bar_btn("btn-lb-reveal", "folder-open", (!compact).then_some(h.lb_reveal), compact.then_some(h.lb_reveal), LightboxEvent::RevealInFolder, on_event.clone(), cx)),
                )
                .child(bar_btn("btn-lb-close", "x", None, Some(h.tip_close_esc), LightboxEvent::Close, on_event.clone(), cx)),
        )
        .child(
            div().id("hud-lightbox-stage").relative().flex_1().w_full().overflow_hidden().flex().items_center().justify_center()
                .child(
                    div()
                        .id("hud-lightbox-image-frame").relative().left(px(lb.pan_x)).top(px(lb.pan_y))
                        .w(px(stage_w)).h(px(stage_h)).rounded(px(RADIUS_MD)).overflow_hidden()
                        .when(lb.zoom > 1.0, |d| d.cursor_grab())
                        .when(lb.zoom <= 1.0, |d| d.cursor_default())
                        .on_mouse_down(MouseButton::Left, cx.listener(move |v, ev: &MouseDownEvent, w, cx| {
                            cx.stop_propagation();
                            on_down(v, LightboxEvent::DragStart(f32::from(ev.position.x), f32::from(ev.position.y)), w, cx);
                        }))
                        .on_click(cx.listener(move |v, ev: &ClickEvent, w, cx| {
                            cx.stop_propagation();
                            if ev.click_count() >= 2 {
                                let p = ev.position();
                                on_dbl(v, LightboxEvent::DoubleClickZoomAt(f32::from(p.x), f32::from(p.y)), w, cx);
                            }
                        }))
                        .when_some(thumb_underlay, |frame, tp| {
                            frame.child(
                                img(PathBuf::from(tp)).image_cache(image_cache).id("hud-lightbox-thumb-underlay")
                                    .absolute().inset_0().size_full().object_fit(ObjectFit::Contain),
                            )
                        })
                        .child(raw_img),
                ),
        )
        .child(
            h_flex().w_full().pb(spx(14.)).justify_center().child(
                h_flex().gap(spx(5.)).items_center()
                    .when(lb.image_total > 1, |row| {
                        row.child(bar_btn("btn-lb-prev", "chevron-left", None, Some(h.lb_prev_img), LightboxEvent::PrevImage, on_event.clone(), cx))
                            .child(div().px(spx(6.)).text_size(spx(TEXT_META)).text_color(fg).child(format!("{}/{}", lb.image_pos + 1, lb.image_total)))
                            .child(bar_btn("btn-lb-next", "chevron-right", None, Some(h.lb_next_img), LightboxEvent::NextImage, on_event.clone(), cx))
                    })
                    .child(bar_btn("btn-lb-zoom-out", "zoom-out", None, None, LightboxEvent::ZoomOut, on_event.clone(), cx))
                    .child(
                        div().id("btn-lb-zoom-reset").h(spx(28.)).px(spx(9.)).rounded(spx(RADIUS_PILL)).bg(pbg).border_1().border_color(pborder)
                            .flex().items_center().justify_center().cursor_pointer().text_size(spx(TEXT_META)).font_medium().text_color(fg).hover(move |s| s.bg(phov))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |v, _, w, cx| { cx.stop_propagation(); on_reset(v, LightboxEvent::ZoomReset, w, cx); }))
                            .child(format!("{}%", (lb.zoom * 100.0).round() as i32)),
                    )
                    .child(bar_btn("btn-lb-zoom-in", "zoom-in", None, None, LightboxEvent::ZoomIn, on_event.clone(), cx))
                    .child(bar_btn("btn-lb-actual", "maximize", None, Some(h.lb_actual_size), LightboxEvent::ActualSize, on_event, cx)),
            ),
        )
        .with_animation(
            "hud-lightbox-anim",
            Animation::new(crate::theme::anim_duration(crate::theme::ANIM_FAST_MS)).with_easing(ease_out_quint()),
            |el, d| el.opacity(0.35 + 0.65 * d),
        )
        .into_any_element()
}
