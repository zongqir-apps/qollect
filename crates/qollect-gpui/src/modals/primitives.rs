//! Shared L2 modal primitives (`modal_backdrop`, `modal_card`, `modal_header`, `modal_close_btn`, `field_input_box`)
//! so every overlay/dialog speaks the exact same spacing, radius, and border grammar.

use gpui_kit::base::ObservedElement;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{
    Sizable as _, h_flex,
    input::{Input, InputState},
    v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{Div, ElementId, Entity, MouseButton, SharedString, Stateful, TestSupportExt as _, Window, div, px};

use crate::keymap::HUD_QUICK_NOTE_CONTEXT;
use crate::theme::{MacHudPalette, RADIUS_MD, RADIUS_SM, RADIUS_XL, TEXT_CONTROL, current_ui_scale, lucide_icon, spx, text_tooltip};

pub fn modal_backdrop(id: impl Into<ElementId>, corner_r: f32, palette: &MacHudPalette) -> ObservedElement<Stateful<Div>> {
    div()
        .id(id)
        .test_support()
        .key_context(HUD_QUICK_NOTE_CONTEXT)
        .occlude()
        .absolute()
        .inset_0()
        .size_full()
        .rounded(px(corner_r))
        .bg(palette.modal_scrim())
        .flex()
        .items_center()
        .justify_center()
        .px(spx(14.))
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
}

/// Clamp modal card max height to the live viewport so Mini (`300x390`) windows never clip overlays.
pub fn modal_card_max_height(window: &Window) -> f32 {
    let s = current_ui_scale();
    let vp_h = f32::from(window.viewport_size().height);
    if vp_h <= 0.0 {
        (366.0 * s).round()
    } else {
        (vp_h - 24.0 * s).clamp(180.0 * s, 440.0 * s)
    }
}

pub fn modal_card(id: impl Into<ElementId>, max_w: f32, palette: &MacHudPalette) -> Stateful<Div> {
    v_flex()
        .id(id)
        .occlude()
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .max_w(spx(max_w))
        .p(spx(14.))
        .gap(spx(10.))
        .rounded(spx(RADIUS_XL))
        .bg(palette.drawer_bg)
        .border_1()
        .border_color(palette.input_border)
        .shadow(palette.drawer_shadows())
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
}

pub fn modal_close_btn(id: impl Into<ElementId>, tip: Option<&'static str>, palette: &MacHudPalette) -> ObservedElement<Stateful<Div>> {
    div()
        .id(id)
        .test_support()
        .w(spx(24.))
        .h(spx(24.))
        .rounded(spx(RADIUS_SM))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|s| s.bg(palette.hover_pill_bg))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .when_some(tip, |el, t| el.tooltip(text_tooltip(t)))
        .child(lucide_icon("x", 12.5, palette.icon_muted))
}

pub fn modal_header(
    icon: &'static str,
    title: impl Into<SharedString>,
    close_btn: impl IntoElement,
    palette: &MacHudPalette,
) -> Div {
    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .child(
            h_flex()
                .items_center()
                .gap(spx(6.))
                .child(lucide_icon(icon, 14.0, palette.accent))
                .child(div().text_size(spx(TEXT_CONTROL)).font_medium().text_color(palette.text_primary).child(title.into())),
        )
        .child(close_btn)
}

pub fn field_input_box(
    state: &Entity<InputState>,
    id: &'static str,
    aria_label: Option<&'static str>,
    palette: &MacHudPalette,
) -> Div {
    let input = Input::new(state).id(id).appearance(false).bordered(false).small().w_full();
    let input = if let Some(lbl) = aria_label { input.aria_label(lbl) } else { input };
    div()
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .h(spx(30.))
        .px(spx(8.))
        .rounded(spx(RADIUS_MD))
        .bg(palette.field_surface_bg())
        .border_1()
        .border_color(palette.input_border)
        .flex()
        .items_center()
        .child(input)
}
