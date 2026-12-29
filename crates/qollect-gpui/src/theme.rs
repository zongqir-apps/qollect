//! Clean, bright macOS-style design tokens + embedded Alibaba PuHuiTi 3.0 font registration
//! matching the reference Qollect screenshots 1:1.

use std::borrow::Cow;
use std::path::PathBuf;

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::button::{Button, ButtonRounded, ButtonVariants as _};
use gpui_kit::component::{Icon, Sizable as _, Theme, ThemeMode};
use gpui_kit::{App, AppContext as _, BoxShadow, Hsla, SharedString, Styled as _, Window, px, rgba};

pub const MIN_GLASS_OPACITY: f32 = 0.40;
pub const MAX_GLASS_OPACITY: f32 = 1.00;
pub const DEFAULT_GLASS_OPACITY: f32 = 0.98;

pub const ANIM_FAST_MS: u64 = 120;
pub const ANIM_DRAWER_MS: u64 = 140;
pub const ANIM_FLASH_MS: u64 = 160;
pub const ANIM_NEW_CARD_MS: u64 = 250;

const BUNDLED_FONT_SPECS: &[(&str, &str)] = &[
    ("AlibabaPuHuiTi-3-Regular.ttf", "Alibaba PuHuiTi 3.0 55 Regular (TrueType)"),
    ("AlibabaPuHuiTi-3-Medium.ttf", "Alibaba PuHuiTi 3.0 65 Medium (TrueType)"),
    ("JetBrainsMono-Regular.ttf", "JetBrains Mono Regular (TrueType)"),
    ("JetBrainsMono-Medium.ttf", "JetBrains Mono Medium (TrueType)"),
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
        for (file_name, reg_display_name) in BUNDLED_FONT_SPECS {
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

/// Prefer OS-mapped fonts (0 bytes private heap copy). On platforms without OS mapping,
/// register all bundled weights (PuHuiTi Regular/Medium + JetBrains Mono Regular/Medium).
pub fn register_bundled_fonts(cx: &mut App) {
    let has_puhuiti = resolve_puhuiti_family(cx).is_some();
    let has_jbmono = cx.text_system().all_font_names().iter().any(|n| n == "JetBrains Mono");
    if has_puhuiti && has_jbmono {
        return;
    }
    for dir in font_candidate_dirs() {
        let mut fonts = Vec::new();
        for (idx, (file_name, _)) in BUNDLED_FONT_SPECS.iter().enumerate() {
            if (idx < 2 && has_puhuiti) || (idx >= 2 && has_jbmono) {
                continue;
            }
            if let Ok(bytes) = std::fs::read(dir.join(file_name)) {
                if !bytes.is_empty() {
                    fonts.push(Cow::Owned(bytes));
                }
            }
        }
        if !fonts.is_empty() {
            let _ = cx.text_system().add_fonts(fonts);
            return;
        }
    }
}

fn resolve_code_font_family(cx: &App) -> Option<SharedString> {
    let names = cx.text_system().all_font_names();
    for preferred in [
        "JetBrains Mono",
        "Cascadia Mono",
        "Cascadia Code",
        "Noto Sans Mono",
        "Liberation Mono",
    ] {
        if names.iter().any(|n| n == preferred) {
            return Some(SharedString::from(preferred));
        }
    }
    None
}

/// Resolve the active Alibaba PuHuiTi 3.0 family name if registered on this platform.
fn resolve_puhuiti_family(cx: &App) -> Option<SharedString> {
    let names = cx.text_system().all_font_names();
    for preferred in ["Alibaba PuHuiTi 3.0", qollect_presenter::i18n_patterns::FONT_PUHUITI_CN_ALIAS] {
        if names.iter().any(|n| n == preferred) {
            return Some(SharedString::from(preferred));
        }
    }
    names
        .into_iter()
        .find(|n| n.contains("PuHuiTi") || n.contains(qollect_presenter::i18n_patterns::FONT_PUHUITI_CN_SUBSTR))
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
    let code_font = resolve_code_font_family(cx);
    Theme::update(cx, |theme| {
        if let Some(family) = puhuiti {
            theme.font_family = family;
        }
        if let Some(mono) = code_font {
            theme.mono_font_family = mono;
        }
        if theme.is_dark() {
            theme.colors.foreground = rgba_alpha(0xECECF0, 1.0);
            theme.colors.muted_foreground = rgba_alpha(0x8A8A92, 1.0);
            theme.colors.primary = rgba_alpha(0x0A84FF, 1.0);
            theme.colors.primary_hover = rgba_alpha(0x409CFF, 1.0);
            theme.colors.primary_active = rgba_alpha(0x0071E3, 1.0);
            theme.colors.primary_foreground = rgba_alpha(0xFFFFFF, 1.0);
            theme.colors.button_primary = rgba_alpha(0x0A84FF, 1.0);
            theme.colors.button_primary_hover = rgba_alpha(0x409CFF, 1.0);
            theme.colors.button_primary_active = rgba_alpha(0x0071E3, 1.0);
            theme.colors.button_primary_foreground = rgba_alpha(0xFFFFFF, 1.0);
            theme.colors.progress_bar = rgba_alpha(0x0A84FF, 1.0);
            theme.colors.secondary = rgba_alpha(0xFFFFFF, 0.07);
            theme.colors.secondary_hover = rgba_alpha(0xFFFFFF, 0.11);
            theme.colors.secondary_active = rgba_alpha(0xFFFFFF, 0.15);
            theme.colors.secondary_foreground = rgba_alpha(0xECECF0, 1.0);
            theme.colors.button = rgba_alpha(0xFFFFFF, 0.07);
            theme.colors.button_hover = rgba_alpha(0xFFFFFF, 0.11);
            theme.colors.button_active = rgba_alpha(0xFFFFFF, 0.15);
            theme.colors.button_foreground = rgba_alpha(0xECECF0, 1.0);
            theme.colors.button_secondary = rgba_alpha(0xFFFFFF, 0.07);
            theme.colors.button_secondary_hover = rgba_alpha(0xFFFFFF, 0.11);
            theme.colors.button_secondary_active = rgba_alpha(0xFFFFFF, 0.15);
            theme.colors.button_secondary_foreground = rgba_alpha(0xECECF0, 1.0);
            theme.colors.muted = rgba_alpha(0xFFFFFF, 0.07);
            theme.colors.danger = rgba_alpha(0xFF453A, 1.0);
            theme.colors.danger_hover = rgba_alpha(0xFF6961, 1.0);
            theme.colors.danger_active = rgba_alpha(0xD70015, 1.0);
            theme.colors.danger_foreground = rgba_alpha(0xFFFFFF, 1.0);
            theme.colors.button_danger = rgba_alpha(0xFF453A, 1.0);
            theme.colors.button_danger_hover = rgba_alpha(0xFF6961, 1.0);
            theme.colors.button_danger_active = rgba_alpha(0xD70015, 1.0);
            theme.colors.button_danger_foreground = rgba_alpha(0xFFFFFF, 1.0);
            theme.colors.switch = rgba_alpha(0x8E8E93, 0.35);
            theme.colors.switch_thumb = rgba_alpha(0xFFFFFF, 1.0);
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
            theme.colors.button_primary = rgba_alpha(0x007AFF, 1.0);
            theme.colors.button_primary_hover = rgba_alpha(0x0066D6, 1.0);
            theme.colors.button_primary_active = rgba_alpha(0x0055B3, 1.0);
            theme.colors.button_primary_foreground = rgba_alpha(0xFFFFFF, 1.0);
            theme.colors.progress_bar = rgba_alpha(0x007AFF, 1.0);
            theme.colors.secondary = rgba_alpha(0x000000, 0.042);
            theme.colors.secondary_hover = rgba_alpha(0x000000, 0.075);
            theme.colors.secondary_active = rgba_alpha(0x000000, 0.11);
            theme.colors.secondary_foreground = rgba_alpha(0x36363C, 1.0);
            theme.colors.button = rgba_alpha(0x000000, 0.042);
            theme.colors.button_hover = rgba_alpha(0x000000, 0.075);
            theme.colors.button_active = rgba_alpha(0x000000, 0.11);
            theme.colors.button_foreground = rgba_alpha(0x36363C, 1.0);
            theme.colors.button_secondary = rgba_alpha(0x000000, 0.042);
            theme.colors.button_secondary_hover = rgba_alpha(0x000000, 0.075);
            theme.colors.button_secondary_active = rgba_alpha(0x000000, 0.11);
            theme.colors.button_secondary_foreground = rgba_alpha(0x36363C, 1.0);
            theme.colors.muted = rgba_alpha(0x000000, 0.042);
            theme.colors.danger = rgba_alpha(0xDC2626, 1.0);
            theme.colors.danger_hover = rgba_alpha(0xB91C1C, 1.0);
            theme.colors.danger_active = rgba_alpha(0x991B1B, 1.0);
            theme.colors.danger_foreground = rgba_alpha(0xFFFFFF, 1.0);
            theme.colors.button_danger = rgba_alpha(0xDC2626, 1.0);
            theme.colors.button_danger_hover = rgba_alpha(0xB91C1C, 1.0);
            theme.colors.button_danger_active = rgba_alpha(0x991B1B, 1.0);
            theme.colors.button_danger_foreground = rgba_alpha(0xFFFFFF, 1.0);
            theme.colors.switch = rgba_alpha(0x8E8E93, 0.35);
            theme.colors.switch_thumb = rgba_alpha(0xFFFFFF, 1.0);
            theme.colors.ring = rgba_alpha(0x007AFF, 0.25);
            theme.colors.border = rgba_alpha(0x000000, 0.065);
            theme.colors.input = rgba_alpha(0x000000, 0.075);
            theme.colors.selection = rgba_alpha(0x007AFF, 0.16);
        }
        // Keep gpui-component `Root`'s full-window square backdrop fully transparent so our
        // GPU-antialiased rounded HUD/Settings container never exposes opaque corner triangles.
        theme.colors.background = rgba_alpha(0x000000, 0.0);
        theme.tokens.background = rgba_alpha(0x000000, 0.0).into();
        theme.radius = px(10.);
        theme.shadow = false;
    });
    let is_dark = Theme::global(cx).is_dark();
    qollect_host::apply_win32_rounded_corners(qollect_host::registered_hud_hwnd(), is_dark);
}

/// Compact calibrated macOS pill button backed by `gpui-component`'s `Button`
/// (hover/pressed darkening, focus ring, loading spinner, and keyboard activation).
pub fn pill_button(id: impl Into<gpui_kit::ElementId>, label: impl Into<SharedString>, primary: bool) -> Button {
    let btn = Button::new(id).label(label).xsmall().rounded(ButtonRounded::Size(px(99.))).h(px(28.)).px(px(12.)).font_medium().cursor_pointer();
    if primary { btn.primary() } else { btn.secondary() }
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
                row_selected_bg: rgba_alpha(0x0A84FF, 0.22),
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
                window_bg: rgba_alpha(0xF6F6F8, g * 0.98),
                window_border: rgba_alpha(0x000000, 0.11),
                drawer_bg: rgba_alpha(0xFFFFFF, drawer_a),
                input_bg: rgba_alpha(0xFFFFFF, (0.72 + g * 0.26).clamp(0.82, 0.98)),
                input_border: rgba_alpha(0x000000, 0.075),
                hairline: rgba_alpha(0x000000, 0.065),
                icon_circle_bg: rgba_alpha(0x000000, 0.04),
                icon_muted: rgba_alpha(0x86868F, 1.0),
                row_hover_bg: rgba_alpha(0x000000, 0.032),
                row_focused_bg: rgba_alpha(0x007AFF, 0.075),
                row_selected_bg: rgba_alpha(0x007AFF, 0.13),
                collection_card_bg: rgba_alpha(0xFFFFFF, card_a),
                collection_card_border: rgba_alpha(0x000000, 0.085),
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
        if code_language.is_some() { return "braces"; }
        match item_type { "image" => "image", "link" => "link", "file" => "file", _ => "type" }
    }

    pub fn type_display_label(item_type: &str, code_language: Option<&str>, locale: qollect_presenter::Locale) -> &'static str {
        qollect_presenter::i18n::hud::type_display_label(locale, item_type, code_language)
    }

    pub fn transparent_bg(&self) -> Hsla { rgba_alpha(0x000000, 0.0) }
    pub fn search_highlight_bg(&self) -> Hsla { if self.is_dark { rgba_alpha(0x0A84FF, 0.28) } else { rgba_alpha(0x007AFF, 0.16) } }
    pub fn date_divider_fg(&self) -> Hsla { if self.is_dark { rgba_alpha(0x8E8E96, 0.85) } else { rgba_alpha(0x6E6E77, 0.82) } }
    pub fn modal_scrim(&self) -> Hsla { rgba_alpha(0x000000, if self.is_dark { 0.42 } else { 0.20 }) }
    pub fn toast_bg(&self, is_error: bool) -> Hsla {
        if is_error { rgba_alpha(0xD92D20, 0.94) } else if self.is_dark { rgba_alpha(0x2C2C32, 0.96) } else { rgba_alpha(0x1D1D1F, 0.92) }
    }
    pub fn toast_border(&self) -> Hsla { rgba_alpha(0xFFFFFF, 0.12) }
    pub fn toast_action_bg(&self, hovered: bool) -> Hsla { rgba_alpha(0xFFFFFF, if hovered { 0.28 } else { 0.16 }) }
    pub fn qr_surface_bg(&self) -> Hsla { rgba_alpha(0xFFFFFF, 1.0) }
    pub fn quick_note_circle_bg(&self) -> Hsla { rgba_alpha(0xFFFFFF, if self.is_dark { 0.08 } else { 0.56 }) }
    /// `(backdrop, pill_bg, pill_hover_bg, pill_border, pill_fg)` for the dark fullscreen lightbox.
    pub fn lightbox_palette(&self) -> (Hsla, Hsla, Hsla, Hsla, Hsla) {
        (rgba_alpha(0x000000, 0.84), rgba_alpha(0x1C1C1E, 0.86), rgba_alpha(0x3A3A3C, 0.92), rgba_alpha(0xFFFFFF, 0.16), rgba_alpha(0xFFFFFF, 0.94))
    }
    pub fn card_bg_preset_swatch(&self, bg_id: &str, hex: u32) -> Hsla {
        rgba_alpha(if bg_id == "default" && self.is_dark { 0x3A3A40 } else { hex }, 1.0)
    }
    pub fn quick_note_check_fg(&self, theme_id: QuickNoteThemeId) -> Hsla {
        if matches!(theme_id, QuickNoteThemeId::Default | QuickNoteThemeId::Amber) && !self.is_dark {
            rgba_alpha(0x1D1D1F, 0.92)
        } else {
            self.text_on_accent
        }
    }

    pub fn drawer_shadows(&self) -> Vec<BoxShadow> {
        let rim = if self.is_dark { rgba_alpha(0xFFFFFF, 0.12) } else { rgba_alpha(0xFFFFFF, 0.65) };
        vec![
            BoxShadow::new(px(-8.), px(0.), self.drawer_shadow_main).blur_radius(px(22.)),
            BoxShadow::new(px(-1.), px(0.), self.drawer_shadow_edge).blur_radius(px(2.)),
            BoxShadow::new(px(0.), px(1.), rim).inset(),
        ]
    }

    pub fn window_rim_shadows(&self) -> Vec<BoxShadow> {
        if self.is_dark {
            vec![
                BoxShadow::new(px(0.), px(1.), rgba_alpha(0xFFFFFF, 0.14)).inset(),
                BoxShadow::new(px(0.), px(0.), rgba_alpha(0xFFFFFF, 0.05)).spread_radius(px(1.)).inset(),
            ]
        } else {
            vec![
                BoxShadow::new(px(0.), px(1.), rgba_alpha(0xFFFFFF, 0.72)).inset(),
                BoxShadow::new(px(0.), px(0.), rgba_alpha(0xFFFFFF, 0.30)).spread_radius(px(1.)).inset(),
            ]
        }
    }

    pub fn type_badge_colors(&self, item_type: &str, code_language: Option<&str>) -> (Hsla, Hsla) {
        let (hex, bg_a) = if code_language.is_some() {
            (if self.is_dark { 0xA78BFA } else { 0x6D5BD0 }, if self.is_dark { 0.14 } else { 0.09 })
        } else {
            match item_type {
                "link" => (if self.is_dark { 0x389BFF } else { 0x0B6BCB }, if self.is_dark { 0.14 } else { 0.09 }),
                "image" => (if self.is_dark { 0x4ADE80 } else { 0x2E8B57 }, if self.is_dark { 0.13 } else { 0.09 }),
                "file" => (if self.is_dark { 0xFBBF24 } else { 0xB4690E }, if self.is_dark { 0.13 } else { 0.09 }),
                _ => return (self.icon_circle_bg, self.text_tertiary),
            }
        };
        (rgba_alpha(hex, bg_a), rgba_alpha(hex, 1.0))
    }

    pub fn collection_card_shadows(&self) -> Vec<BoxShadow> {
        vec![BoxShadow::new(px(0.), px(1.), self.card_shadow).blur_radius(px(3.))]
    }

    pub fn card_bg_tint(&self, bg_id: Option<&str>) -> Option<Hsla> {
        let key = match bg_id? { "amber" => "sand", other => other };
        let (_, hex) = CARD_BG_PRESETS.iter().find(|(id, _)| *id == key && *id != "default")?;
        Some(rgba_alpha(*hex, if self.is_dark { 0.16 } else { 0.22 }))
    }
}

/// Unified 6-color swatch palette shared by card backgrounds and QuickNote overlays.
pub const CARD_BG_PRESETS: &[(&str, u32)] = &[
    ("default", 0xFFFFFF),
    ("sand", 0xF1CD72),
    ("mint", 0x76D6A7),
    ("sky", 0x7EB5FF),
    ("rose", 0xF4A2CA),
    ("violet", 0xB79FFF),
];

/// 5 QuickNoteOverlay themes backed by `CARD_BG_PRESETS`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QuickNoteThemeId { Default, Amber, Mint, #[default] Sky, Rose }

impl QuickNoteThemeId {
    pub const ALL: [Self; 5] = [Self::Default, Self::Amber, Self::Mint, Self::Sky, Self::Rose];

    pub fn id(self) -> &'static str {
        match self { Self::Default => "default", Self::Amber => "amber", Self::Mint => "mint", Self::Sky => "sky", Self::Rose => "rose" }
    }

    pub fn card_bg_id(self) -> Option<&'static str> {
        match self { Self::Default => None, Self::Amber => Some("sand"), Self::Mint => Some("mint"), Self::Sky => Some("sky"), Self::Rose => Some("rose") }
    }

    pub fn swatch(self, is_dark: bool) -> Hsla {
        let hex = match self.card_bg_id() {
            None => if is_dark { 0x4B5563 } else { 0xD7DBE3 },
            Some(bg) => CARD_BG_PRESETS.iter().find(|(id, _)| *id == bg).map(|(_, h)| *h).unwrap_or(0x7EB5FF),
        };
        rgba_alpha(hex, 1.0)
    }

    pub fn resolve(self, is_dark: bool, glass_opacity: f32) -> (Hsla, Hsla, Hsla) {
        let a = (0.50 + glass_opacity.clamp(MIN_GLASS_OPACITY, MAX_GLASS_OPACITY) * 0.50).clamp(0.70, 0.98);
        let (bg, fg, muted) = if is_dark {
            match self {
                Self::Default => (0x1E1E22, 0xF5F5F7, 0xA1A1A6),
                Self::Amber => (0x423414, 0xFEF3C7, 0xFCD34D),
                Self::Mint => (0x143826, 0xD1FAE5, 0x6EE7B7),
                Self::Sky => (0x162E4A, 0xDBEAFE, 0x93C5FD),
                Self::Rose => (0x461A2C, 0xFCE7F3, 0xF9A8D4),
            }
        } else {
            match self {
                Self::Default => (0xFFFFFF, 0x222226, 0x636369),
                Self::Amber => (0xFFF4D6, 0x5F4300, 0x866319),
                Self::Mint => (0xE4F8EC, 0x1E5031, 0x427155),
                Self::Sky => (0xE8F2FF, 0x21456F, 0x486A94),
                Self::Rose => (0xFCECF1, 0x6A3145, 0x91586C),
            }
        };
        (rgba_alpha(bg, a), rgba_alpha(fg, 1.0), rgba_alpha(muted, 1.0))
    }
}
