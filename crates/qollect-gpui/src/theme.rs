//! Clean, bright macOS-style design tokens + embedded Alibaba PuHuiTi 3.0 font registration
//! matching the reference Qollect screenshots 1:1.

use std::borrow::Cow;
use std::path::PathBuf;

use gpui_kit::component::{Icon, Theme, ThemeMode};
use gpui_kit::{App, AppContext as _, BoxShadow, Hsla, SharedString, Styled as _, Window, px, rgba};

pub const MIN_GLASS_OPACITY: f32 = 0.40;
pub const MAX_GLASS_OPACITY: f32 = 1.00;
pub const DEFAULT_GLASS_OPACITY: f32 = 0.98;

const PUHUITI_FONT_SPECS: &[(&str, &str)] = &[
    (
        "AlibabaPuHuiTi-3-Regular.ttf",
        "Alibaba PuHuiTi 3.0 55 Regular (TrueType)",
    ),
    (
        "AlibabaPuHuiTi-3-Medium.ttf",
        "Alibaba PuHuiTi 3.0 65 Medium (TrueType)",
    ),
];

fn font_candidate_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            dirs.push(exe_dir.join("fonts"));
            dirs.push(exe_dir.join("assets").join("fonts"));
        }
    }
    if let Ok(data_dir) = std::env::var("QOLLECT_DATA_DIR") {
        let trimmed = data_dir.trim();
        if !trimmed.is_empty() {
            dirs.push(PathBuf::from(trimmed).join("fonts"));
        }
    }
    dirs.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets").join("fonts"));
    dirs
}

/// Register PuHuiTi 3 TTFs into Windows' per-user OS font collection BEFORE GPUI initializes
/// DirectWrite, enabling zero-heap-copy OS file-backed font mapping (saves ~35 MB Private Memory).
pub fn pre_register_os_fonts() {
    for dir in font_candidate_dirs() {
        let mut installed_any = false;
        for (file_name, reg_display_name) in PUHUITI_FONT_SPECS {
            let path = dir.join(file_name);
            if path.is_file()
                && qollect_host::ensure_win32_user_font_installed(&path, reg_display_name)
            {
                installed_any = true;
            }
        }
        if installed_any {
            break;
        }
    }
}

#[inline]
pub fn rgba_alpha(rgb_hex: u32, alpha: f32) -> Hsla {
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
    rgba((rgb_hex << 8) | (a & 0xFF)).into()
}

/// Prefer OS-mapped Alibaba PuHuiTi 3.0 (0 bytes private heap copy). Only if the OS font
/// collection does not expose it, fall back to loading Regular TTF from disk (single weight).
pub fn register_bundled_fonts(cx: &mut App) {
    if resolve_puhuiti_family(cx).is_some() {
        return;
    }
    for dir in font_candidate_dirs() {
        let regular = dir.join(PUHUITI_FONT_SPECS[0].0);
        if let Ok(bytes) = std::fs::read(&regular) {
            if !bytes.is_empty() {
                let _ = cx.text_system().add_fonts(vec![Cow::Owned(bytes)]);
                return;
            }
        }
    }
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

/// Apply user-selected `theme_mode` (`"light"` | `"dark"` | `"system"`) live across all GPUI windows.
pub fn apply_theme_mode(mode: &str, window: Option<&mut Window>, cx: &mut App) {
    match mode.trim().to_ascii_lowercase().as_str() {
        "light" => Theme::change(ThemeMode::Light, window, cx),
        "dark" => Theme::change(ThemeMode::Dark, window, cx),
        _ => Theme::sync_system_appearance(window, cx),
    }
    apply_macos_theme_overrides(cx);
    cx.refresh_windows();
}

/// Calibrate `gpui-component` global Theme tokens to match Qollect's bright minimalist aesthetic.
pub fn apply_macos_theme_overrides(cx: &mut App) {
    let puhuiti = resolve_puhuiti_family(cx);
    let theme = Theme::global_mut(cx);
    if let Some(family) = puhuiti {
        theme.font_family = family;
    }
    if theme.is_dark() {
        theme.colors.foreground = rgba_alpha(0xECECF0, 1.0);
        theme.colors.muted_foreground = rgba_alpha(0x8A8A92, 1.0);
        theme.colors.primary = rgba_alpha(0x0A84FF, 1.0);
        theme.colors.primary_hover = rgba_alpha(0x409CFF, 1.0);
        theme.colors.primary_active = rgba_alpha(0x0071E3, 1.0);
        theme.colors.primary_foreground = rgba_alpha(0xFFFFFF, 1.0);
        theme.colors.ring = rgba_alpha(0x0A84FF, 0.38);
        theme.colors.border = rgba_alpha(0xFFFFFF, 0.08);
        theme.colors.input = rgba_alpha(0xFFFFFF, 0.10);
        theme.colors.selection = rgba_alpha(0x0A84FF, 0.28);
    } else {
        theme.colors.foreground = rgba_alpha(0x36363C, 1.0);
        theme.colors.muted_foreground = rgba_alpha(0x888890, 1.0);
        theme.colors.primary = rgba_alpha(0x007AFF, 1.0);
        theme.colors.primary_hover = rgba_alpha(0x0066D6, 1.0);
        theme.colors.primary_active = rgba_alpha(0x0055B3, 1.0);
        theme.colors.primary_foreground = rgba_alpha(0xFFFFFF, 1.0);
        theme.colors.ring = rgba_alpha(0x007AFF, 0.25);
        theme.colors.border = rgba_alpha(0x000000, 0.065);
        theme.colors.input = rgba_alpha(0x000000, 0.075);
        theme.colors.selection = rgba_alpha(0x007AFF, 0.16);
    }
    // Keep gpui-component `Root`'s full-window square backdrop fully transparent so our
    // GPU-antialiased rounded HUD/Settings container never exposes opaque corner triangles.
    theme.tokens.background = rgba_alpha(0x000000, 0.0).into();
    theme.radius = px(10.);
    let is_dark = theme.is_dark();
    qollect_host::apply_win32_rounded_corners(qollect_host::registered_hud_hwnd(), is_dark);
}

/// Render a crisp Lucide SVG icon bundled inside `gpui_kit::assets::AllAssets`.
pub fn lucide_icon(name: &'static str, size_px: f32, color: Hsla) -> Icon {
    Icon::empty()
        .path(format!("icons/{name}.svg"))
        .size(px(size_px))
        .text_color(color)
}

/// Lightweight text tooltip closure compatible with GPUI's `.tooltip(...)`.
pub fn text_tooltip(
    label: impl Into<String>,
) -> impl Fn(&mut gpui_kit::Window, &mut App) -> gpui_kit::AnyView + 'static {
    let text = label.into();
    move |_window, cx| {
        let t = text.clone();
        cx.new(|_| gpui_kit::component::tooltip::Tooltip::new(t)).into()
    }
}

/// High-contrast checkmark color for card background swatch circles in both light & dark modes.
pub fn card_bg_swatch_check_color(bg_id: &str, is_dark: bool) -> Hsla {
    if bg_id == "default" {
        if is_dark { rgba_alpha(0xECECF0, 1.0) } else { rgba_alpha(0x1D1D1F, 1.0) }
    } else {
        rgba_alpha(0x1D1D1F, 0.92)
    }
}

/// Bright, ultra-clean palette matching the reference screenshots 1:1.
#[derive(Debug, Clone, Copy)]
pub struct MacHudPalette {
    pub is_dark: bool,
    pub window_bg: Hsla,
    pub window_border: Hsla,
    pub drawer_bg: Hsla,
    pub input_bg: Hsla,
    pub input_border: Hsla,
    pub hairline: Hsla,
    pub icon_circle_bg: Hsla,
    pub icon_muted: Hsla,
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
    pub favorite_row_bg: Hsla,
    pub favorite_row_border: Hsla,
    pub danger_hover_bg: Hsla,
    pub danger_fg: Hsla,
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
        let drawer_a = (0.55 + g * 0.45).clamp(0.73, 1.0);
        if is_dark {
            let card_a = (0.30 + g * 0.64).clamp(0.55, 0.94);
            Self {
                is_dark: true,
                window_bg: rgba_alpha(0x1E1E22, g * 0.96),
                window_border: rgba_alpha(0xFFFFFF, 0.10),
                drawer_bg: rgba_alpha(0x28282E, drawer_a),
                input_bg: rgba_alpha(0x2A2A2F, (0.45 + g * 0.47).clamp(0.64, 0.92)),
                input_border: rgba_alpha(0xFFFFFF, 0.11),
                hairline: rgba_alpha(0xFFFFFF, 0.06),
                icon_circle_bg: rgba_alpha(0xFFFFFF, 0.08),
                icon_muted: rgba_alpha(0x94949C, 1.0),
                row_hover_bg: rgba_alpha(0xFFFFFF, 0.045),
                row_focused_bg: rgba_alpha(0x0A84FF, 0.12),
                row_selected_bg: rgba_alpha(0x83D84A, 0.16),
                collection_card_bg: rgba_alpha(0x2A2A30, card_a),
                collection_card_border: rgba_alpha(0xFFFFFF, 0.08),
                hover_pill_bg: rgba_alpha(0xFFFFFF, 0.08),
                chip_bg: rgba_alpha(0xFFFFFF, 0.07),
                accent: rgba_alpha(0x0A84FF, 1.0),
                accent_soft_bg: rgba_alpha(0x0A84FF, 0.16),
                favorite_gold: rgba_alpha(0xFF9F0A, 1.0),
                favorite_soft_bg: rgba_alpha(0xFF9F0A, 0.16),
                favorite_row_bg: rgba_alpha(0xFF9F0A, 0.10),
                favorite_row_border: rgba_alpha(0xFF9F0A, 0.16),
                danger_hover_bg: rgba_alpha(0xFF453A, 0.18),
                danger_fg: rgba_alpha(0xFF453A, 1.0),
                text_primary: rgba_alpha(0xECECF0, 1.0),
                text_secondary: rgba_alpha(0xA6A6AE, 1.0),
                text_tertiary: rgba_alpha(0x8A8A92, 1.0),
                text_on_accent: rgba_alpha(0xFFFFFF, 1.0),
                drawer_shadow_main: rgba_alpha(0x000000, 0.42),
                drawer_shadow_edge: rgba_alpha(0x000000, 0.25),
                card_shadow: rgba_alpha(0x000000, 0.20),
            }
        } else {
            let card_a = (0.35 + g * 0.63).clamp(0.60, 0.98);
            Self {
                is_dark: false,
                window_bg: rgba_alpha(0xFFFFFF, g * 0.98),
                window_border: rgba_alpha(0x000000, 0.085),
                drawer_bg: rgba_alpha(0xFFFFFF, drawer_a),
                input_bg: rgba_alpha(0x000000, 0.028),
                input_border: rgba_alpha(0x000000, 0.075),
                hairline: rgba_alpha(0x000000, 0.045),
                icon_circle_bg: rgba_alpha(0x000000, 0.04),
                icon_muted: rgba_alpha(0x86868F, 1.0),
                row_hover_bg: rgba_alpha(0x000000, 0.022),
                row_focused_bg: rgba_alpha(0x007AFF, 0.042),
                row_selected_bg: rgba_alpha(0x83D84A, 0.12),
                collection_card_bg: rgba_alpha(0xFFFDF8, card_a),
                collection_card_border: rgba_alpha(0x000000, 0.07),
                hover_pill_bg: rgba_alpha(0x000000, 0.048),
                chip_bg: rgba_alpha(0x000000, 0.042),
                accent: rgba_alpha(0x007AFF, 1.0),
                accent_soft_bg: rgba_alpha(0x007AFF, 0.085),
                favorite_gold: rgba_alpha(0xD97706, 1.0),
                favorite_soft_bg: rgba_alpha(0xFF9500, 0.11),
                favorite_row_bg: rgba_alpha(0xFF9500, 0.06),
                favorite_row_border: rgba_alpha(0xF59E0B, 0.13),
                danger_hover_bg: rgba_alpha(0xFF3B30, 0.10),
                danger_fg: rgba_alpha(0xDC2626, 1.0),
                text_primary: rgba_alpha(0x36363C, 1.0),
                text_secondary: rgba_alpha(0x6E6E77, 1.0),
                text_tertiary: rgba_alpha(0x787882, 1.0),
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

    pub fn card_bg_tint(&self, bg_id: Option<&str>) -> Option<Hsla> {
        let hex = match bg_id? {
            "sand" | "amber" => 0xF1CD72,
            "mint" => 0x76D6A7,
            "sky" => 0x7EB5FF,
            "rose" => 0xF4A2CA,
            "violet" => 0xB79FFF,
            _ => return None,
        };
        let alpha = if self.is_dark { 0.16 } else { 0.22 };
        Some(rgba_alpha(hex, alpha))
    }
}

/// 6 card background presets matching `src/utils/cardBackgrounds.js` 1:1.
pub const CARD_BG_PRESETS: &[(&str, u32)] = &[
    ("default", 0xFFFFFF),
    ("sand", 0xF1CD72),
    ("mint", 0x76D6A7),
    ("sky", 0x7EB5FF),
    ("rose", 0xF4A2CA),
    ("violet", 0xB79FFF),
];

/// 5 QuickNoteOverlay themes matching `src/styles/quick-note-overlay.css` 1:1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QuickNoteThemeId {
    Default,
    Amber,
    Mint,
    #[default]
    Sky,
    Rose,
}

impl QuickNoteThemeId {
    pub const ALL: [Self; 5] = [Self::Default, Self::Amber, Self::Mint, Self::Sky, Self::Rose];

    pub fn id(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Amber => "amber",
            Self::Mint => "mint",
            Self::Sky => "sky",
            Self::Rose => "rose",
        }
    }

    pub fn card_bg_id(self) -> Option<&'static str> {
        match self {
            Self::Default => None,
            Self::Amber => Some("sand"),
            Self::Mint => Some("mint"),
            Self::Sky => Some("sky"),
            Self::Rose => Some("rose"),
        }
    }

    pub fn swatch(self, is_dark: bool) -> Hsla {
        let hex = match self {
            Self::Default => {
                if is_dark {
                    0x4B5563
                } else {
                    0xD7DBE3
                }
            }
            Self::Amber => 0xF2BF4B,
            Self::Mint => 0x59B87D,
            Self::Sky => 0x67A5FF,
            Self::Rose => 0xE786A5,
        };
        rgba_alpha(hex, 1.0)
    }

    pub fn resolve(self, is_dark: bool, glass_opacity: f32) -> (Hsla, Hsla, Hsla) {
        let g = glass_opacity.clamp(MIN_GLASS_OPACITY, MAX_GLASS_OPACITY);
        let a = (0.50 + g * 0.50).clamp(0.70, 0.98);
        if is_dark {
            match self {
                Self::Default => (rgba_alpha(0x1E1E22, a), rgba_alpha(0xF5F5F7, 1.0), rgba_alpha(0xA1A1A6, 1.0)),
                Self::Amber => (rgba_alpha(0x423414, a), rgba_alpha(0xFEF3C7, 1.0), rgba_alpha(0xFCD34D, 1.0)),
                Self::Mint => (rgba_alpha(0x143826, a), rgba_alpha(0xD1FAE5, 1.0), rgba_alpha(0x6EE7B7, 1.0)),
                Self::Sky => (rgba_alpha(0x162E4A, a), rgba_alpha(0xDBEAFE, 1.0), rgba_alpha(0x93C5FD, 1.0)),
                Self::Rose => (rgba_alpha(0x461A2C, a), rgba_alpha(0xFCE7F3, 1.0), rgba_alpha(0xF9A8D4, 1.0)),
            }
        } else {
            match self {
                Self::Default => (rgba_alpha(0xFFFFFF, a), rgba_alpha(0x222226, 1.0), rgba_alpha(0x636369, 1.0)),
                Self::Amber => (rgba_alpha(0xFFF4D6, a), rgba_alpha(0x5F4300, 1.0), rgba_alpha(0x866319, 1.0)),
                Self::Mint => (rgba_alpha(0xE4F8EC, a), rgba_alpha(0x1E5031, 1.0), rgba_alpha(0x427155, 1.0)),
                Self::Sky => (rgba_alpha(0xE8F2FF, a), rgba_alpha(0x21456F, 1.0), rgba_alpha(0x486A94, 1.0)),
                Self::Rose => (rgba_alpha(0xFCECF1, a), rgba_alpha(0x6A3145, 1.0), rgba_alpha(0x91586C, 1.0)),
            }
        }
    }
}
