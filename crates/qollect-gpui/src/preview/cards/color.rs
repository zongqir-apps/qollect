//! Dedicated Color Specimen Stage:
//! Wide drawer -> Left vertical Pantone specimen card (rounded swatch well + flush 3-step
//! OKLCH perceptual scale bar) paired with a right unified 4-format inspector table and
//! live `Aa` contrast legibility specimens on white and dark surfaces.
//! Compact/narrow drawer -> stacks cleanly into vertical blocks without clipping.

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::TestSupportExt as _;
use gpui_kit::{AnyElement, ClickEvent, Context, Hsla, MouseButton, SharedString, div, rgba};
use qollect_presenter::{ColorSwatch, preview_card_text};

use super::image::render_vector_checkerboard;
use crate::hud_view::QollectHudView;
use crate::theme::{
    MacHudPalette, RADIUS_MD, RADIUS_SM, RADIUS_XS, TEXT_META, TEXT_MICRO, TEXT_TITLE,
    lucide_icon, spx, text_tooltip,
};

const COLOR_SPLIT_MIN_DRAWER_W: f32 = 460.0;

fn swatch_hsla(swatch: &ColorSwatch) -> Hsla {
    let packed = ((swatch.r as u32) << 24)
        | ((swatch.g as u32) << 16)
        | ((swatch.b as u32) << 8)
        | (swatch.a as u32);
    rgba(packed).into()
}

fn hex_prefers_light_fg(hex: &str, fallback: bool) -> bool {
    let Some(s) = hex.trim().strip_prefix('#').filter(|s| s.len() >= 6) else {
        return fallback;
    };
    let (Ok(r), Ok(g), Ok(b)) = (
        u8::from_str_radix(&s[0..2], 16),
        u8::from_str_radix(&s[2..4], 16),
        u8::from_str_radix(&s[4..6], 16),
    ) else {
        return fallback;
    };
    (0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32) < 142.0
}

struct ContrastChipSpec<'a> {
    swatch_fg: Hsla,
    surface_bg: Hsla,
    ratio_fg: Hsla,
    surface_label: &'a str,
    ratio_text: String,
    grade: &'static str,
    is_dark_surface: bool,
    is_compact: bool,
}

fn render_contrast_specimen_chip(
    spec: ContrastChipSpec<'_>,
    palette: &MacHudPalette,
    mono_font: SharedString,
) -> AnyElement {
    let passed = spec.grade != "Fail";
    let (grade_bg, grade_fg): (Hsla, Hsla) = match (spec.is_dark_surface, passed) {
        (false, true) => (rgba(0x16803C1A).into(), rgba(0x15803DFF).into()),
        (false, false) => (rgba(0xDC262616).into(), rgba(0xDC2626FF).into()),
        (true, true) => (rgba(0x4ADE8022).into(), rgba(0x4ADE80FF).into()),
        (true, false) => (rgba(0xFF453A24).into(), rgba(0xFF6961FF).into()),
    };
    let border = if spec.is_dark_surface {
        rgba(0xFFFFFF18).into()
    } else {
        palette.collection_card_border
    };
    h_flex()
        .id(if spec.is_dark_surface { "color-contrast-dark" } else { "color-contrast-light" })
        .flex_1()
        .min_w_0()
        .h(spx(if spec.is_compact { 34. } else { 38. }))
        .px(spx(if spec.is_compact { 8. } else { 10. }))
        .items_center()
        .justify_between()
        .gap(spx(6.))
        .rounded(spx(RADIUS_SM))
        .bg(spec.surface_bg)
        .border_1()
        .border_color(border)
        .tooltip(text_tooltip(format!("{} {} {}", spec.surface_label, spec.ratio_text, spec.grade)))
        .child(
            div()
                .flex_shrink_0()
                .text_size(spx(if spec.is_compact { 13.0 } else { 14.5 }))
                .font_bold()
                .text_color(spec.swatch_fg)
                .child("Aa"),
        )
        .child(
            h_flex()
                .min_w_0()
                .items_center()
                .gap(spx(5.))
                .child(
                    div()
                        .font_family(mono_font.clone())
                        .text_size(spx(10.5))
                        .text_color(spec.ratio_fg)
                        .child(spec.ratio_text),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .px(spx(4.5))
                        .py(spx(1.))
                        .rounded(spx(RADIUS_XS))
                        .bg(grade_bg)
                        .font_family(mono_font)
                        .text_size(spx(9.5))
                        .font_medium()
                        .text_color(grade_fg)
                        .child(spec.grade),
                ),
        )
        .into_any_element()
}

impl QollectHudView {
    pub(crate) fn render_color_preview_stage(
        &self,
        swatch: &ColorSwatch,
        is_compact: bool,
        drawer_avail_w: f32,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = preview_card_text(self.locale());
        let mono_font = cx.theme().mono_font_family.clone();
        let bg_fill = swatch_hsla(swatch);
        let (hero_fg, hero_sub_fg, hero_pill_bg) =
            MacHudPalette::color_hero_foregrounds(swatch.prefers_light_foreground());
        let is_wide = !is_compact && drawer_avail_w >= COLOR_SPLIT_MIN_DRAWER_W;

        let white_ratio = ColorSwatch::format_contrast(swatch.contrast_white_x100);
        let white_grade = ColorSwatch::wcag_grade(swatch.contrast_white_x100);
        let black_ratio = ColorSwatch::format_contrast(swatch.contrast_black_x100);
        let black_grade = ColorSwatch::wcag_grade(swatch.contrast_black_x100);

        let hero_hex_copied = self.preview.is_inline_copied("color-hero-hex");
        let hero_hex_val = swatch.hex.clone();

        // 1. Pantone Specimen Card: rounded main swatch well + flush 3-step perceptual scale bar
        let swatch_well = div()
            .id("hud-preview-color-hero")
            .test_support()
            .relative()
            .w_full()
            .when(is_wide, |d| d.flex_1().min_h(spx(136.)))
            .when(!is_wide, |d| d.h(spx(if is_compact { 72. } else { 88. })))
            .rounded_t(spx(RADIUS_MD))
            .overflow_hidden()
            .cursor_pointer()
            .tooltip(text_tooltip(p.tip_click_copy_shift_paste))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                cx.stop_propagation();
                this.copy_or_paste_preview_snippet(
                    "color-hero-hex".to_string(),
                    hero_hex_val.clone(),
                    ev.modifiers().shift,
                    window,
                    cx,
                );
            }))
            .when(swatch.a < 255, |el| el.child(render_vector_checkerboard(palette)))
            .child(
                v_flex()
                    .relative()
                    .size_full()
                    .rounded_t(spx(RADIUS_MD))
                    .bg(bg_fill)
                    .p(spx(if is_compact { 9. } else { 12. }))
                    .justify_between()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_end()
                            .gap(spx(4.))
                            .when_some(swatch.alpha_percent(), |row, pct| {
                                row.child(
                                    div()
                                        .px(spx(5.5))
                                        .py(spx(1.))
                                        .rounded(spx(RADIUS_XS))
                                        .bg(hero_pill_bg)
                                        .font_family(mono_font.clone())
                                        .text_size(spx(9.5))
                                        .font_medium()
                                        .text_color(hero_fg)
                                        .child(format!("α {pct}%")),
                                )
                            }),
                    )
                    .child(
                        v_flex()
                            .gap(spx(1.5))
                            .child(
                                div()
                                    .font_family(mono_font.clone())
                                    .text_size(spx(if is_compact { TEXT_META } else { TEXT_TITLE }))
                                    .font_bold()
                                    .text_color(hero_fg)
                                    .child(if hero_hex_copied {
                                        p.copied_inline.to_string()
                                    } else {
                                        swatch.hex.clone()
                                    }),
                            )
                            .child(
                                div()
                                    .font_family(mono_font.clone())
                                    .text_size(spx(10.0))
                                    .text_color(hero_sub_fg)
                                    .child(format!("R {} · G {} · B {}", swatch.r, swatch.g, swatch.b)),
                            ),
                    ),
            );

        let base_hex_short = format!("#{:02X}{:02X}{:02X}", swatch.r, swatch.g, swatch.b);
        let variants = [
            ("color-var-tint", p.color_tint, swatch.tint_hex.clone()),
            ("color-var-base", p.color_base, base_hex_short),
            ("color-var-shade", p.color_shade, swatch.shade_hex.clone()),
        ];
        let scale_bar = h_flex()
            .w_full()
            .h(spx(if is_compact { 24. } else { 28. }))
            .border_t_1()
            .border_color(palette.thumb_inner_border())
            .children(variants.into_iter().enumerate().map(|(v_ix, (key, lbl, hex))| {
                let is_copied = self.preview.is_inline_copied(key);
                let seg_bg = MacHudPalette::hex_rgb_to_hsla(&hex).unwrap_or(bg_fill);
                let seg_fg = MacHudPalette::color_hero_foregrounds(hex_prefers_light_fg(
                    &hex,
                    swatch.prefers_light_foreground(),
                ))
                .0;
                let copy_val = hex.clone();
                let fk = key.to_string();
                h_flex()
                    .id(SharedString::from(key))
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .items_center()
                    .justify_center()
                    .bg(seg_bg)
                    .when(v_ix == 0, |d| d.rounded_bl(spx(RADIUS_MD)))
                    .when(v_ix == 2, |d| d.rounded_br(spx(RADIUS_MD)))
                    .cursor_pointer()
                    .tooltip(text_tooltip(format!("{lbl} · {hex} · {}", p.tip_click_copy_shift_paste)))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        this.copy_or_paste_preview_snippet(
                            fk.clone(),
                            copy_val.clone(),
                            ev.modifiers().shift,
                            window,
                            cx,
                        );
                    }))
                    .child(
                        div()
                            .truncate()
                            .px(spx(3.))
                            .font_family(mono_font.clone())
                            .text_size(spx(9.5))
                            .font_medium()
                            .text_color(seg_fg)
                            .child(if is_copied { p.copied_inline } else { lbl }),
                    )
            }));

        let specimen_w = if drawer_avail_w >= 620.0 { 208.0 } else { 184.0 };
        let specimen_card = v_flex()
            .when(is_wide, |d| d.w(spx(specimen_w)).flex_shrink_0())
            .when(!is_wide, |d| d.w_full())
            .rounded(spx(RADIUS_MD))
            .bg(palette.preview_card_bg())
            .border_1()
            .border_color(palette.collection_card_border)
            .shadow(palette.collection_card_shadows())
            .overflow_hidden()
            .child(swatch_well)
            .child(scale_bar);

        // 2. Unified Grouped Format Table (1 cohesive card with hairline dividers)
        let format_specs = [
            ("btn-swatch-hex", "HEX", swatch.hex.clone()),
            ("btn-swatch-rgb", "RGB", swatch.rgb.clone()),
            ("btn-swatch-hsl", "HSL", swatch.hsl.clone()),
            ("btn-swatch-oklch", "OKLCH", swatch.oklch.clone()),
        ];
        let format_table = v_flex()
            .w_full()
            .rounded(spx(RADIUS_MD))
            .bg(palette.preview_card_bg())
            .border_1()
            .border_color(palette.collection_card_border)
            .shadow(palette.collection_card_shadows())
            .overflow_hidden()
            .children(format_specs.into_iter().enumerate().map(|(r_ix, (id, lbl, val))| {
                let is_copied = self.preview.is_inline_copied(id);
                let fk = id.to_string();
                let copy_val = val.clone();
                h_flex()
                    .id(SharedString::from(id))
                    .test_support()
                    .w_full()
                    .min_w_0()
                    .h(spx(if is_compact { 30. } else { 33. }))
                    .px(spx(if is_compact { 8. } else { 11. }))
                    .gap(spx(8.))
                    .items_center()
                    .when(r_ix > 0, |d| d.border_t_1().border_color(palette.hairline))
                    .when(is_copied, |d| d.bg(palette.success_soft_bg()))
                    .cursor_pointer()
                    .hover(|s| if is_copied { s } else { s.bg(palette.preview_card_hover_bg()) })
                    .tooltip(text_tooltip(p.tip_click_copy_shift_paste))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        this.copy_or_paste_preview_snippet(
                            fk.clone(),
                            copy_val.clone(),
                            ev.modifiers().shift,
                            window,
                            cx,
                        );
                    }))
                    .child(
                        div()
                            .flex_shrink_0()
                            .w(spx(42.))
                            .text_size(spx(10.0))
                            .font_medium()
                            .text_color(if is_copied { palette.success_fg() } else { palette.text_tertiary })
                            .child(lbl),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(mono_font.clone())
                            .text_size(spx(if is_compact { 10.5 } else { TEXT_MICRO }))
                            .text_color(if is_copied { palette.success_fg() } else { palette.text_primary })
                            .child(if is_copied { p.copied_inline.to_string() } else { val }),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .opacity(if is_copied { 1.0 } else { 0.42 })
                            .child(lucide_icon(
                                if is_copied { "check" } else { "copy" },
                                11.0,
                                if is_copied { palette.success_fg() } else { palette.icon_muted },
                            )),
                    )
            }));

        // 3. Live `Aa` Legibility Contrast Specimens (white paper vs dark surface)
        let contrast_strip = h_flex()
            .id("hud-preview-color-contrast")
            .test_support()
            .w_full()
            .gap(spx(6.))
            .child(render_contrast_specimen_chip(
                ContrastChipSpec {
                    swatch_fg: bg_fill,
                    surface_bg: rgba(0xFFFFFFFF).into(),
                    ratio_fg: rgba(0x52525BFF).into(),
                    surface_label: p.color_vs_white,
                    ratio_text: white_ratio,
                    grade: white_grade,
                    is_dark_surface: false,
                    is_compact,
                },
                palette,
                mono_font.clone(),
            ))
            .child(render_contrast_specimen_chip(
                ContrastChipSpec {
                    swatch_fg: bg_fill,
                    surface_bg: rgba(0x141418FF).into(),
                    ratio_fg: rgba(0xA1A1AAFF).into(),
                    surface_label: p.color_vs_black,
                    ratio_text: black_ratio,
                    grade: black_grade,
                    is_dark_surface: true,
                    is_compact,
                },
                palette,
                mono_font,
            ));

        let inspector_col = v_flex()
            .when(is_wide, |d| d.flex_1().min_w_0())
            .when(!is_wide, |d| d.w_full())
            .gap(spx(8.))
            .child(format_table)
            .child(contrast_strip);

        let content: AnyElement = if is_wide {
            h_flex()
                .w_full()
                .items_stretch()
                .gap(spx(10.))
                .child(specimen_card)
                .child(inspector_col)
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .gap(spx(8.))
                .child(specimen_card)
                .child(inspector_col)
                .into_any_element()
        };

        v_flex()
            .id("hud-preview-color-stage")
            .test_support()
            .aria_label(SharedString::from(swatch.hex.clone()))
            .flex_1()
            .w_full()
            .px(spx(if is_compact { 8. } else { 12. }))
            .py(spx(10.))
            .overflow_y_scroll()
            .child(content)
            .into_any_element()
    }
}
