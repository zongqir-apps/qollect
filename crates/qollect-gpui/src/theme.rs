//! Clean, bright macOS-style design tokens + embedded Alibaba PuHuiTi 3.0 font registration
//! matching the reference Qollect screenshots 1:1.

use std::borrow::Cow;

use gpui_kit::component::{Icon, Theme};
use gpui_kit::{App, BoxShadow, Hsla, SharedString, Styled as _, px, rgba};

pub const MIN_GLASS_OPACITY: f32 = 0.72;
pub const MAX_GLASS_OPACITY: f32 = 1.00;
pub const DEFAULT_GLASS_OPACITY: f32 = 0.98;

const PUHUITI_REGULAR_TTF: &[u8] = include_bytes!("../assets/fonts/AlibabaPuHuiTi-3-Regular.ttf");
const PUHUITI_MEDIUM_TTF: &[u8] = include_bytes!("../assets/fonts/AlibabaPuHuiTi-3-Medium.ttf");

#[inline]
pub fn rgba_alpha(rgb_hex: u32, alpha: f32) -> Hsla {
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
    rgba((rgb_hex << 8) | (a & 0xFF)).into()
}

/// Register bundled Alibaba PuHuiTi 3.0 fonts (Regular + Medium) into GPUI's native text system.
pub fn register_bundled_fonts(cx: &mut App) {
    let _ = cx.text_system().add_fonts(vec![
        Cow::Borrowed(PUHUITI_REGULAR_TTF),
        Cow::Borrowed(PUHUITI_MEDIUM_TTF),
    ]);
}

/// Resolve the active Alibaba PuHuiTi 3.0 family name if registered on this platform.
fn resolve_puhuiti_family(cx: &App) -> Option<SharedString> {
    let names = cx.text_system().all_font_names();
    for preferred in ["Alibaba PuHuiTi 3.0", "阿里巴巴普惠体 3.0"] {
        if names.iter().any(|n| n == preferred) {
            return Some(SharedString::from(preferred));
        }
    }
    names
        .into_iter()
        .find(|n| n.contains("PuHuiTi") || n.contains("普惠体"))
        .map(SharedString::from)
}

/// Calibrate `gpui-component` global Theme tokens to match Qollect's bright minimalist aesthetic.
pub fn apply_macos_theme_overrides(cx: &mut App) {
    let puhuiti = resolve_puhuiti_family(cx);
    let theme = Theme::global_mut(cx);
    if let Some(family) = puhuiti {
        theme.font_family = family;
    }
    if theme.is_dark() {
        theme.colors.primary = rgba_alpha(0x0A84FF, 1.0);
        theme.colors.primary_hover = rgba_alpha(0x409CFF, 1.0);
        theme.colors.primary_active = rgba_alpha(0x0071E3, 1.0);
        theme.colors.primary_foreground = rgba_alpha(0xFFFFFF, 1.0);
        theme.colors.ring = rgba_alpha(0x0A84FF, 0.38);
        theme.colors.border = rgba_alpha(0xFFFFFF, 0.08);
        theme.colors.input = rgba_alpha(0xFFFFFF, 0.10);
        theme.colors.selection = rgba_alpha(0x0A84FF, 0.28);
    } else {
        theme.colors.primary = rgba_alpha(0x007AFF, 1.0);
        theme.colors.primary_hover = rgba_alpha(0x0066D6, 1.0);
        theme.colors.primary_active = rgba_alpha(0x0055B3, 1.0);
        theme.colors.primary_foreground = rgba_alpha(0xFFFFFF, 1.0);
        theme.colors.ring = rgba_alpha(0x007AFF, 0.25);
        theme.colors.border = rgba_alpha(0x000000, 0.07);
        theme.colors.input = rgba_alpha(0x000000, 0.09);
        theme.colors.selection = rgba_alpha(0x007AFF, 0.16);
    }
    theme.radius = px(8.);
}

/// Render a crisp Lucide SVG icon bundled inside `gpui_kit::assets::AllAssets`.
pub fn lucide_icon(name: &'static str, size_px: f32, color: Hsla) -> Icon {
    Icon::empty()
        .path(format!("icons/{name}.svg"))
        .size(px(size_px))
        .text_color(color)
}

/// Bright, ultra-clean palette matching the reference screenshots 1:1.
#[derive(Debug, Clone, Copy)]
pub struct MacHudPalette {
    pub is_dark: bool,
    pub window_bg: Hsla,
    pub drawer_bg: Hsla,
    pub input_bg: Hsla,
    pub input_border: Hsla,
    pub hairline: Hsla,
    pub icon_circle_bg: Hsla,
    pub row_hover_bg: Hsla,
    pub row_focused_bg: Hsla,
    pub row_selected_bg: Hsla,
    pub collection_card_bg: Hsla,
    pub collection_card_border: Hsla,
    pub hover_pill_bg: Hsla,
    pub chip_bg: Hsla,
    pub accent: Hsla,
    pub accent_soft_bg: Hsla,
    pub favorite_gold: Hsla,
    pub favorite_soft_bg: Hsla,
    pub danger_hover_bg: Hsla,
    pub text_primary: Hsla,
    pub text_secondary: Hsla,
    pub text_tertiary: Hsla,
    pub text_on_accent: Hsla,
    pub drawer_shadow_main: Hsla,
    pub drawer_shadow_edge: Hsla,
    pub card_shadow: Hsla,
}

impl MacHudPalette {
    pub fn resolve(is_dark: bool, raw_glass_opacity: f32) -> Self {
        let g = raw_glass_opacity.clamp(MIN_GLASS_OPACITY, MAX_GLASS_OPACITY);
        if is_dark {
            Self {
                is_dark: true,
                window_bg: rgba_alpha(0x1E1E22, g * 0.96),
                drawer_bg: rgba_alpha(0x232327, 0.99),
                input_bg: rgba_alpha(0x2A2A2F, 0.92),
                input_border: rgba_alpha(0xFFFFFF, 0.11),
                hairline: rgba_alpha(0xFFFFFF, 0.06),
                icon_circle_bg: rgba_alpha(0xFFFFFF, 0.08),
                row_hover_bg: rgba_alpha(0xFFFFFF, 0.045),
                row_focused_bg: rgba_alpha(0x0A84FF, 0.12),
                row_selected_bg: rgba_alpha(0x83D84A, 0.16),
                collection_card_bg: rgba_alpha(0x2A2A30, 0.94),
                collection_card_border: rgba_alpha(0xFFFFFF, 0.08),
                hover_pill_bg: rgba_alpha(0xFFFFFF, 0.08),
                chip_bg: rgba_alpha(0xFFFFFF, 0.07),
                accent: rgba_alpha(0x0A84FF, 1.0),
                accent_soft_bg: rgba_alpha(0x0A84FF, 0.16),
                favorite_gold: rgba_alpha(0xFF9F0A, 1.0),
                favorite_soft_bg: rgba_alpha(0xFF9F0A, 0.16),
                danger_hover_bg: rgba_alpha(0xFF453A, 0.18),
                text_primary: rgba_alpha(0xF5F5F7, 1.0),
                text_secondary: rgba_alpha(0xA1A1A6, 1.0),
                text_tertiary: rgba_alpha(0x8E8E93, 1.0),
                text_on_accent: rgba_alpha(0xFFFFFF, 1.0),
                drawer_shadow_main: rgba_alpha(0x000000, 0.42),
                drawer_shadow_edge: rgba_alpha(0x000000, 0.25),
                card_shadow: rgba_alpha(0x000000, 0.20),
            }
        } else {
            Self {
                is_dark: false,
                window_bg: rgba_alpha(0xFFFFFF, g * 0.98),
                drawer_bg: rgba_alpha(0xFFFFFF, 1.0),
                input_bg: rgba_alpha(0xFAFAFC, 0.96),
                input_border: rgba_alpha(0x000000, 0.10),
                hairline: rgba_alpha(0x000000, 0.048),
                icon_circle_bg: rgba_alpha(0x000000, 0.045),
                row_hover_bg: rgba_alpha(0x000000, 0.025),
                row_focused_bg: rgba_alpha(0x007AFF, 0.045),
                row_selected_bg: rgba_alpha(0x83D84A, 0.12),
                collection_card_bg: rgba_alpha(0xFFFDF8, 0.98),
                collection_card_border: rgba_alpha(0x000000, 0.075),
                hover_pill_bg: rgba_alpha(0x000000, 0.05),
                chip_bg: rgba_alpha(0x000000, 0.045),
                accent: rgba_alpha(0x007AFF, 1.0),
                accent_soft_bg: rgba_alpha(0x007AFF, 0.09),
                favorite_gold: rgba_alpha(0xFF9500, 1.0),
                favorite_soft_bg: rgba_alpha(0xFF9500, 0.12),
                danger_hover_bg: rgba_alpha(0xFF3B30, 0.10),
                text_primary: rgba_alpha(0x222226, 1.0),
                text_secondary: rgba_alpha(0x636369, 1.0),
                text_tertiary: rgba_alpha(0x8E8E93, 1.0),
                text_on_accent: rgba_alpha(0xFFFFFF, 1.0),
                drawer_shadow_main: rgba_alpha(0x000000, 0.10),
                drawer_shadow_edge: rgba_alpha(0x000000, 0.05),
                card_shadow: rgba_alpha(0x000000, 0.04),
            }
        }
    }

    pub fn type_icon_name(item_type: &str, code_language: Option<&str>) -> &'static str {
        if code_language.is_some() {
            return "braces";
        }
        match item_type {
            "image" => "image",
            "link" => "link",
            "file" => "file",
            _ => "type",
        }
    }

    pub fn type_display_label(item_type: &str, code_language: Option<&str>) -> &'static str {
        if code_language.is_some() {
            return "代码";
        }
        match item_type {
            "image" => "图片",
            "link" => "链接",
            "file" => "文件",
            _ => "文本",
        }
    }

    pub fn drawer_shadows(&self) -> Vec<BoxShadow> {
        vec![
            BoxShadow::new(px(-8.), px(0.), self.drawer_shadow_main).blur_radius(px(22.)),
            BoxShadow::new(px(-1.), px(0.), self.drawer_shadow_edge).blur_radius(px(2.)),
        ]
    }

    pub fn collection_card_shadows(&self) -> Vec<BoxShadow> {
        vec![BoxShadow::new(px(0.), px(1.), self.card_shadow).blur_radius(px(3.))]
    }
}
