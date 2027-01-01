//! Clean, bright macOS-style design tokens + embedded Alibaba PuHuiTi 3.0 font registration
//! matching the reference Qollect screenshots 1:1.

use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use gpui_kit::base::ObservedElement;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::button::{Button, ButtonRounded, ButtonVariants as _};
use gpui_kit::component::{Icon, Sizable as _, Theme, ThemeMode};
use gpui_kit::prelude::*;
use gpui_kit::{App, BoxShadow, Div, ElementId, FontStyle, HighlightStyle, Hsla, Rems, SharedString, Stateful, TestSupportExt as _, Window, div, px, rems, rgba};

pub const MIN_GLASS_OPACITY: f32 = 0.40;
pub const MAX_GLASS_OPACITY: f32 = 1.00;
pub const DEFAULT_GLASS_OPACITY: f32 = 0.98;

pub const RADIUS_XS: f32 = 4.0;
pub const RADIUS_SM: f32 = 6.0;
pub const RADIUS_MD: f32 = 8.0;
pub const RADIUS_LG: f32 = 10.0;
pub const RADIUS_XL: f32 = 12.0;
pub const RADIUS_PILL: f32 = 99.0;

pub const BASE_REM_PX: f32 = 16.0;
pub const BASE_MONO_FONT_PX: f32 = 13.0;

pub const TEXT_MICRO: f32 = 11.0;
pub const TEXT_META: f32 = 11.5;
pub const TEXT_CONTROL: f32 = 12.0;
pub const TEXT_SUBTITLE: f32 = 12.5;
pub const TEXT_BODY: f32 = 13.0;
pub const TEXT_TITLE: f32 = 15.0;

pub const ANIM_FAST_MS: u64 = 120;
pub const ANIM_DRAWER_MS: u64 = 140;
pub const ANIM_FLASH_MS: u64 = 150;
pub const ANIM_NEW_CARD_MS: u64 = 180;

static REDUCED_MOTION: AtomicBool = AtomicBool::new(false);
static CURRENT_UI_SCALE_PCT: AtomicU8 = AtomicU8::new(qollect_presenter::DEFAULT_UI_SCALE_PCT);

#[inline] pub fn ui_scale_factor(pct: u8) -> f32 { f32::from(qollect_presenter::normalize_ui_scale_pct(pct)) / 100.0 }
#[inline] pub fn current_ui_scale_pct() -> u8 { CURRENT_UI_SCALE_PCT.load(Ordering::Relaxed) }
#[inline] pub fn current_ui_scale() -> f32 { ui_scale_factor(current_ui_scale_pct()) }
/// Scalable UI length unit backed by GPUI's window `rem_size` (`100%` == exact `px(v)`).
#[inline] pub fn spx(px_at_100: f32) -> Rems { rems(px_at_100 / BASE_REM_PX) }
/// Explicit pixel scaling for APIs that strictly require `Pixels` (virtual list, window bounds).
#[inline] pub fn scale_px(px_at_100: f32, scale: f32) -> f32 { (px_at_100 * scale).round() }
pub fn set_reduced_motion(enabled: bool) { REDUCED_MOTION.store(enabled, Ordering::Relaxed); }
#[inline] pub fn is_reduced_motion() -> bool { REDUCED_MOTION.load(Ordering::Relaxed) }

#[inline]
pub fn anim_duration(base_ms: u64) -> std::time::Duration {
    if REDUCED_MOTION.load(Ordering::Relaxed) {
        std::time::Duration::from_millis(1)
    } else {
        std::time::Duration::from_millis(base_ms)
    }
}

const BUNDLED_FONT_SPECS: &[(&str, &str)] = &[
    ("AlibabaPuHuiTi-3-Regular.ttf", "Alibaba PuHuiTi 3.0 55 Regular (TrueType)"),
    ("AlibabaPuHuiTi-3-Medium.ttf", "Alibaba PuHuiTi 3.0 65 Medium (TrueType)"),
    ("JetBrainsMono-Regular.ttf", "JetBrains Mono Regular (TrueType)"),
    ("JetBrainsMono-Medium.ttf", "JetBrains Mono Medium (TrueType)"),
];

fn font_candidate_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(exe_path) = std::env::current_exe() && let Some(exe_dir) = exe_path.parent() {
        dirs.push(exe_dir.join("fonts"));
        dirs.push(exe_dir.join("assets").join("fonts"));
    }
    if let Ok(data_dir) = std::env::var("QOLLECT_DATA_DIR") && !data_dir.trim().is_empty() {
        dirs.push(PathBuf::from(data_dir.trim()).join("fonts"));
    }
    dirs.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets").join("fonts"));
    dirs
}

static RESOLVED_APP_FONTS: parking_lot::RwLock<Option<(Option<SharedString>, Option<SharedString>)>> =
    parking_lot::RwLock::new(None);

/// Register PuHuiTi 3 TTFs into Windows' per-user OS font collection BEFORE GPUI initializes
/// DirectWrite, enabling zero-heap-copy OS file-backed font mapping (saves ~35 MB Private Memory).
pub fn pre_register_os_fonts() {
    for dir in font_candidate_dirs() {
        let specs: Vec<(PathBuf, &str)> = BUNDLED_FONT_SPECS
            .iter()
            .filter_map(|&(file_name, reg_display_name)| {
                let path = dir.join(file_name);
                path.is_file().then_some((path, reg_display_name))
            })
            .collect();
        if specs.is_empty() {
            continue;
        }
        let refs: Vec<(&std::path::Path, &str)> =
            specs.iter().map(|(p, name)| (p.as_path(), *name)).collect();
        if qollect_host::ensure_win32_user_fonts_installed(&refs) {
            break;
        }
    }
}

#[inline]
fn blend_rgb(base: u32, tint: u32, t: f32) -> u32 {
    let f = t.clamp(0.0, 1.0);
    let ch = |s: u32| (((base >> s) & 0xFF) as f32 + (((tint >> s) & 0xFF) as f32 - ((base >> s) & 0xFF) as f32) * f).round().clamp(0.0, 255.0) as u32;
    (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

#[inline]
pub fn rgba_alpha(rgb_hex: u32, alpha: f32) -> Hsla {
    rgba((rgb_hex << 8) | ((alpha.clamp(0.0, 1.0) * 255.0).round() as u32 & 0xFF)).into()
}

pub(crate) fn find_puhuiti_in(names: &[String]) -> Option<SharedString> {
    for preferred in [
        "Alibaba PuHuiTi 3.0",
        qollect_presenter::i18n_patterns::FONT_PUHUITI_CN_ALIAS,
    ] {
        if names.iter().any(|n| n == preferred) {
            return Some(SharedString::from(preferred));
        }
    }
    names
        .iter()
        .find(|n| {
            n.contains("PuHuiTi")
                || n.contains(qollect_presenter::i18n_patterns::FONT_PUHUITI_CN_SUBSTR)
        })
        .cloned()
        .map(SharedString::from)
}

pub(crate) fn find_code_font_in(names: &[String]) -> Option<SharedString> {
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

fn resolved_app_fonts(cx: &App) -> (Option<SharedString>, Option<SharedString>) {
    if let Some(cached) = RESOLVED_APP_FONTS.read().clone() {
        return cached;
    }
    let names = cx.text_system().all_font_names();
    let pair = (find_puhuiti_in(&names), find_code_font_in(&names));
    *RESOLVED_APP_FONTS.write() = Some(pair.clone());
    pair
}

/// Prefer OS-mapped fonts (0 bytes private heap copy); fall back to loading bundled weights.
pub fn register_bundled_fonts(cx: &mut App) {
    let names = cx.text_system().all_font_names();
    let has_puhuiti = find_puhuiti_in(&names).is_some();
    let has_jbmono = names.iter().any(|n| n == "JetBrains Mono");
    let mut loaded_any = false;
    if !(has_puhuiti && has_jbmono) {
        for dir in font_candidate_dirs() {
            let mut fonts = Vec::new();
            for (idx, (file_name, _)) in BUNDLED_FONT_SPECS.iter().enumerate() {
                if (idx < 2 && has_puhuiti) || (idx >= 2 && has_jbmono) {
                    continue;
                }
                if let Ok(bytes) = std::fs::read(dir.join(file_name))
                    && !bytes.is_empty()
                {
                    fonts.push(Cow::Owned(bytes));
                }
            }
            if !fonts.is_empty() {
                let _ = cx.text_system().add_fonts(fonts);
                loaded_any = true;
                break;
            }
        }
    }
    let final_names = if loaded_any {
        cx.text_system().all_font_names()
    } else {
        names
    };
    *RESOLVED_APP_FONTS.write() = Some((
        find_puhuiti_in(&final_names),
        find_code_font_in(&final_names),
    ));
}

/// Apply user-selected `theme_mode` (`"light"` | `"dark"` | `"system"`) live across all GPUI windows.
pub fn apply_theme_mode(mode: &str, mut window: Option<&mut Window>, cx: &mut App) {
    match mode.trim().to_ascii_lowercase().as_str() {
        "light" => Theme::change(ThemeMode::Light, window.as_deref_mut(), cx),
        "dark" => Theme::change(ThemeMode::Dark, window.as_deref_mut(), cx),
        _ => Theme::sync_system_appearance(window.as_deref_mut(), cx),
    }
    apply_macos_theme_overrides(cx);
    if let Some(w) = window {
        crate::host::apply_window_rounding_for_secondary_window(w, Theme::global(cx).is_dark());
    }
    cx.refresh_windows();
}

/// Apply discrete global UI scale (`90`..=`135`) live across all GPUI windows via `Theme::font_size`.
pub fn apply_ui_scale(raw_pct: u8, cx: &mut App) -> u8 {
    let pct = qollect_presenter::normalize_ui_scale_pct(raw_pct);
    let prev = CURRENT_UI_SCALE_PCT.swap(pct, Ordering::Relaxed);
    let s = ui_scale_factor(pct);
    let target_font = px(BASE_REM_PX * s);
    let target_mono = px(BASE_MONO_FONT_PX * s);
    let needs_update = prev != pct
        || Theme::global(cx).font_size != target_font
        || Theme::global(cx).mono_font_size != target_mono;
    if needs_update {
        Theme::update(cx, |theme| {
            theme.font_size = target_font;
            theme.mono_font_size = target_mono;
        });
        cx.refresh_windows();
    }
    pct
}

/// Calibrate `gpui-component` global Theme tokens to match Qollect's bright minimalist aesthetic.
pub fn apply_macos_theme_overrides(cx: &mut App) {
    let (puhuiti, code_font) = resolved_app_fonts(cx);
    let scale = current_ui_scale();
    Theme::update(cx, |theme| {
        if let Some(family) = puhuiti {
            theme.font_family = family;
        }
        if let Some(mono) = code_font {
            theme.mono_font_family = mono;
        }
        theme.font_size = px(BASE_REM_PX * scale);
        theme.mono_font_size = px(BASE_MONO_FONT_PX * scale);
        let (fg_rgb, muted_rgb, pri, sec, dan, ring_a, border_a, input_a, sel_a) = if theme.is_dark() {
            (0xECECF0, 0x92929D, (0x0A84FF, 0x409CFF, 0x0071E3), (0xFFFFFF, 0.07, 0.11, 0.15), (0xFF453A, 0xFF6961, 0xD70015), 0.38, 0.08, 0.10, 0.28)
        } else {
            (0x36363C, 0x6E6E78, (0x007AFF, 0x0066D6, 0x0055B3), (0x000000, 0.04, 0.07, 0.10), (0xDC2626, 0xB91C1C, 0x991B1B), 0.25, 0.055, 0.065, 0.15)
        };
        let (fg, white) = (rgba_alpha(fg_rgb, 1.0), rgba_alpha(0xFFFFFF, 1.0));
        let (p, ph, pa) = (rgba_alpha(pri.0, 1.0), rgba_alpha(pri.1, 1.0), rgba_alpha(pri.2, 1.0));
        let (s, sh, sa) = (rgba_alpha(sec.0, sec.1), rgba_alpha(sec.0, sec.2), rgba_alpha(sec.0, sec.3));
        let (d, dh, da) = (rgba_alpha(dan.0, 1.0), rgba_alpha(dan.1, 1.0), rgba_alpha(dan.2, 1.0));
        let c = &mut theme.colors;
        (c.foreground, c.secondary_foreground, c.button_foreground, c.button_secondary_foreground) = (fg, fg, fg, fg);
        c.muted_foreground = rgba_alpha(muted_rgb, 1.0);
        (c.primary, c.button_primary, c.progress_bar) = (p, p, p);
        (c.primary_hover, c.button_primary_hover) = (ph, ph);
        (c.primary_active, c.button_primary_active) = (pa, pa);
        (c.primary_foreground, c.button_primary_foreground, c.danger_foreground, c.button_danger_foreground, c.switch_thumb) = (white, white, white, white, white);
        (c.secondary, c.button, c.button_secondary, c.muted) = (s, s, s, s);
        (c.secondary_hover, c.button_hover, c.button_secondary_hover) = (sh, sh, sh);
        (c.secondary_active, c.button_active, c.button_secondary_active) = (sa, sa, sa);
        (c.danger, c.button_danger) = (d, d);
        (c.danger_hover, c.button_danger_hover) = (dh, dh);
        (c.danger_active, c.button_danger_active) = (da, da);
        c.switch = rgba_alpha(0x8E8E93, 0.35);
        (c.ring, c.border, c.input, c.selection) = (rgba_alpha(pri.0, ring_a), rgba_alpha(sec.0, border_a), rgba_alpha(sec.0, input_a), rgba_alpha(pri.0, sel_a));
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

/// Calibrated rectangular action button (`RADIUS_MD`) backed by `gpui-component`'s `Button`.
pub fn action_button(id: impl Into<ElementId>, label: impl Into<SharedString>, primary: bool) -> Button {
    let r = scale_px(RADIUS_MD, current_ui_scale());
    let btn = Button::new(id).label(label).xsmall().rounded(ButtonRounded::Size(px(r))).h(spx(28.)).px(spx(12.)).font_medium().cursor_pointer();
    if primary { btn.primary() } else { btn.secondary() }
}

/// Lightweight rectangular primary/disabled button (`RADIUS_MD`) with solid neutral disabled state.
pub fn rect_action_btn(id: impl Into<ElementId>, label: impl Into<SharedString>, enabled: bool, palette: &MacHudPalette) -> ObservedElement<Stateful<Div>> {
    div().id(id).test_support().h(spx(28.)).px(spx(14.)).rounded(spx(RADIUS_MD))
        .bg(if enabled { palette.accent } else { palette.chip_bg })
        .flex().items_center().justify_center().text_size(spx(TEXT_CONTROL)).font_medium()
        .text_color(if enabled { palette.text_on_accent } else { palette.text_tertiary })
        .when(enabled, |el| el.hover(|s| s.opacity(0.88)))
        .cursor_pointer().child(label.into())
}

/// Rounded L1 preview content card column (`preview_card_bg` + subtle border & elevation shadow).
pub fn preview_card_col(radius_px: f32, palette: &MacHudPalette) -> Div {
    div().flex().flex_col().rounded(spx(radius_px))
        .bg(palette.preview_card_bg()).border_1()
        .border_color(palette.collection_card_border).shadow(palette.collection_card_shadows())
}

/// Render a crisp Lucide SVG icon bundled inside `gpui_kit::assets::AllAssets`.
pub fn lucide_icon(name: &'static str, size_px: f32, color: Hsla) -> Icon {
    Icon::empty().path(format!("icons/{name}.svg")).size(spx(size_px)).text_color(color)
}

/// Lightweight text tooltip closure compatible with GPUI's `.tooltip(...)`.
pub fn text_tooltip(label: impl Into<String>) -> impl Fn(&mut gpui_kit::Window, &mut App) -> gpui_kit::AnyView + 'static {
    let text = label.into();
    move |_window, cx| { let t = text.clone(); cx.new(|_| gpui_kit::component::tooltip::Tooltip::new(t)).into() }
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
        if is_dark {
            // Strict dark luminance progression: L0 (#17171A) < L1 (#202024) < L2 (#26262B)
            let win_a = (0.90 + g * 0.10).clamp(0.94, 1.0);
            let card_a = (0.86 + g * 0.14).clamp(0.91, 1.0);
            let drawer_a = (0.92 + g * 0.08).clamp(0.95, 1.0);
            Self {
                is_dark: true,
                window_bg: rgba_alpha(0x17171A, win_a),
                window_border: rgba_alpha(0xFFFFFF, 0.085),
                drawer_bg: rgba_alpha(0x26262B, drawer_a),
                input_bg: rgba_alpha(0x202024, (0.62 + g * 0.34).clamp(0.75, 0.96)),
                input_border: rgba_alpha(0xFFFFFF, 0.09),
                hairline: rgba_alpha(0xFFFFFF, 0.06),
                icon_circle_bg: rgba_alpha(0xFFFFFF, 0.07),
                icon_muted: rgba_alpha(0x8E8E98, 1.0),
                row_hover_bg: rgba_alpha(0xFFFFFF, 0.04),
                row_focused_bg: rgba_alpha(0xFFFFFF, 0.06),
                row_selected_bg: rgba_alpha(0x0A84FF, 0.18),
                collection_card_bg: rgba_alpha(0x202024, card_a),
                collection_card_border: rgba_alpha(0xFFFFFF, 0.07),
                hover_pill_bg: rgba_alpha(0xFFFFFF, 0.08),
                chip_bg: rgba_alpha(0xFFFFFF, 0.065),
                accent: rgba_alpha(0x0A84FF, 1.0),
                accent_soft_bg: rgba_alpha(0x0A84FF, 0.16),
                favorite_gold: rgba_alpha(0xF5A623, 1.0),
                favorite_soft_bg: rgba_alpha(0xF5A623, 0.14),
                favorite_row_bg: rgba_alpha(0xF5A623, 0.07),
                favorite_row_border: rgba_alpha(0xF5A623, 0.13),
                danger_hover_bg: rgba_alpha(0xFF453A, 0.16),
                danger_fg: rgba_alpha(0xFF453A, 1.0),
                text_primary: rgba_alpha(0xECECF0, 1.0),
                text_secondary: rgba_alpha(0xAEAEB7, 1.0),
                text_tertiary: rgba_alpha(0x92929D, 1.0),
                text_on_accent: rgba_alpha(0xFFFFFF, 1.0),
                drawer_shadow_main: rgba_alpha(0x000000, 0.52),
                drawer_shadow_edge: rgba_alpha(0x000000, 0.30),
                card_shadow: rgba_alpha(0x000000, 0.22),
            }
        } else {
            // Keep light surfaces crisp and opaque without OS blur to prevent background text ghosting.
            let win_a = (0.95 + g * 0.05).clamp(0.97, 1.0);
            let drawer_a = (0.96 + g * 0.04).clamp(0.98, 1.0);
            let card_a = (0.94 + g * 0.06).clamp(0.96, 1.0);
            Self {
                is_dark: false,
                window_bg: rgba_alpha(0xF2F2F5, win_a),
                window_border: rgba_alpha(0x000000, 0.11),
                drawer_bg: rgba_alpha(0xFFFFFF, drawer_a),
                input_bg: rgba_alpha(0xFFFFFF, (0.94 + g * 0.06).clamp(0.96, 1.0)),
                input_border: rgba_alpha(0x000000, 0.065),
                hairline: rgba_alpha(0x000000, 0.065),
                icon_circle_bg: rgba_alpha(0x000000, 0.072),
                icon_muted: rgba_alpha(0x74747E, 1.0),
                row_hover_bg: rgba_alpha(0x000000, 0.028),
                row_focused_bg: rgba_alpha(0x007AFF, 0.06),
                row_selected_bg: rgba_alpha(0x007AFF, 0.12),
                collection_card_bg: rgba_alpha(0xFFFFFF, card_a),
                collection_card_border: rgba_alpha(0x000000, 0.075),
                hover_pill_bg: rgba_alpha(0x000000, 0.045),
                chip_bg: rgba_alpha(0x000000, 0.042),
                accent: rgba_alpha(0x007AFF, 1.0),
                accent_soft_bg: rgba_alpha(0x007AFF, 0.085),
                favorite_gold: rgba_alpha(0xD97706, 1.0),
                favorite_soft_bg: rgba_alpha(0xF59E0B, 0.11),
                favorite_row_bg: rgba_alpha(0xF59E0B, 0.05),
                favorite_row_border: rgba_alpha(0xF59E0B, 0.11),
                danger_hover_bg: rgba_alpha(0xFF3B30, 0.10),
                danger_fg: rgba_alpha(0xDC2626, 1.0),
                text_primary: rgba_alpha(0x36363C, 1.0),
                text_secondary: rgba_alpha(0x5C5C66, 1.0),
                text_tertiary: rgba_alpha(0x6E6E78, 1.0),
                text_on_accent: rgba_alpha(0xFFFFFF, 1.0),
                drawer_shadow_main: rgba_alpha(0x000000, 0.09),
                drawer_shadow_edge: rgba_alpha(0x000000, 0.04),
                card_shadow: rgba_alpha(0x000000, 0.035),
            }
        }
    }

    pub fn type_icon_name(item_type: &str, code_language: Option<&str>) -> &'static str {
        if code_language.is_some() { return "braces"; }
        match item_type { "image" => "image", "link" => "link", "file" => "file", _ => "type" }
    }

    pub fn card_type_icon_name(card: &qollect_presenter::CardViewModel) -> &'static str {
        if card.item_type == "file"
            && let Some(ref f) = card.file_summary
        {
            return qollect_presenter::file_icon_for_ext(f.primary_ext.as_deref(), f.primary_is_dir);
        }
        Self::type_icon_name(&card.item_type, card.code_language.as_deref())
    }

    pub fn type_display_label(item_type: &str, code_language: Option<&str>, locale: qollect_presenter::Locale) -> &'static str {
        qollect_presenter::i18n::hud::type_display_label(locale, item_type, code_language)
    }

    pub fn transparent_bg(&self) -> Hsla { rgba_alpha(0x000000, 0.0) }
    pub fn accent_soft_hover_bg(&self) -> Hsla { if self.is_dark { rgba_alpha(0x0A84FF, 0.25) } else { rgba_alpha(0x007AFF, 0.15) } }
    pub fn search_well_bg(&self, active: bool) -> Hsla { if self.is_dark || active { self.input_bg } else { self.chip_bg } }
    pub fn search_well_border(&self, active: bool) -> Hsla { if active { self.accent_focus_border() } else if self.is_dark { self.input_border } else { self.transparent_bg() } }
    pub fn field_surface_bg(&self) -> Hsla { if self.is_dark { self.input_bg } else { rgba_alpha(0x000000, 0.024) } }
    pub fn surface_inset_bg(&self) -> Hsla { if self.is_dark { self.input_bg } else { rgba_alpha(0x000000, 0.032) } }
    pub fn search_highlight_bg(&self) -> Hsla { if self.is_dark { rgba_alpha(0x0A84FF, 0.28) } else { rgba_alpha(0x007AFF, 0.16) } }
    pub fn date_divider_fg(&self) -> Hsla { if self.is_dark { rgba_alpha(0x8E8E96, 0.85) } else { rgba_alpha(0x6E6E78, 0.92) } }
    pub fn modal_scrim(&self) -> Hsla { rgba_alpha(0x000000, if self.is_dark { 0.46 } else { 0.20 }) }
    pub fn drawer_strip_scrim(&self) -> Hsla { rgba_alpha(0x000000, if self.is_dark { 0.36 } else { 0.11 }) }
    pub fn segmented_active_bg(&self) -> Hsla { rgba_alpha(if self.is_dark { 0x32323A } else { 0xFFFFFF }, 1.0) }
    pub fn segmented_active_shadows(&self) -> Vec<BoxShadow> { if self.is_dark { vec![BoxShadow::new(px(0.), px(1.), rgba_alpha(0x000000, 0.28)).blur_radius(px(2.)), BoxShadow::new(px(0.), px(1.), rgba_alpha(0xFFFFFF, 0.10)).inset()] } else { vec![BoxShadow::new(px(0.), px(1.), rgba_alpha(0x000000, 0.08)).blur_radius(px(2.))] } }
    pub fn accent_focus_border(&self) -> Hsla { if self.is_dark { rgba_alpha(0x0A84FF, 0.42) } else { rgba_alpha(0x007AFF, 0.36) } }
    pub fn success_fg(&self) -> Hsla { if self.is_dark { rgba_alpha(0x4ADE80, 1.0) } else { rgba_alpha(0x16803C, 1.0) } }
    pub fn success_soft_bg(&self) -> Hsla { if self.is_dark { rgba_alpha(0x22C55E, 0.16) } else { rgba_alpha(0x16A34A, 0.11) } }
    pub fn warning_fg(&self) -> Hsla { if self.is_dark { rgba_alpha(0xFBBF24, 1.0) } else { rgba_alpha(0xB45309, 1.0) } }
    pub fn warning_soft_bg(&self) -> Hsla { if self.is_dark { rgba_alpha(0xF59E0B, 0.16) } else { rgba_alpha(0xD97706, 0.11) } }
    pub fn checkerboard_colors(&self) -> (Hsla, Hsla) { if self.is_dark { (rgba_alpha(0x28282E, 1.0), rgba_alpha(0x1E1E23, 1.0)) } else { (rgba_alpha(0xF4F4F7, 1.0), rgba_alpha(0xE3E3E9, 1.0)) } }
    pub fn image_dark_stage_bg(&self) -> Hsla { rgba_alpha(0x141418, 1.0) }
    pub fn color_hero_foregrounds(light_fg: bool) -> (Hsla, Hsla, Hsla) { if light_fg { (rgba_alpha(0xFFFFFF, 0.96), rgba_alpha(0xFFFFFF, 0.78), rgba_alpha(0x000000, 0.24)) } else { (rgba_alpha(0x18181B, 0.92), rgba_alpha(0x18181B, 0.68), rgba_alpha(0xFFFFFF, 0.45)) } }
    pub fn hex_rgb_to_hsla(hex: &str) -> Option<Hsla> { let b = hex.trim().strip_prefix('#')?; (b.len() >= 6).then(|| u32::from_str_radix(&b[..6], 16).ok()).flatten().map(|rgb| rgba_alpha(rgb, 1.0)) }
    pub fn favorite_active_border(&self) -> Hsla { if self.is_dark { rgba_alpha(0xF5A623, 0.36) } else { rgba_alpha(0xD97706, 0.34) } }
    pub fn thumb_inner_border(&self) -> Hsla { if self.is_dark { rgba_alpha(0xFFFFFF, 0.11) } else { rgba_alpha(0x000000, 0.075) } }
    pub fn toast_bg(&self, is_error: bool) -> Hsla {
        if is_error { rgba_alpha(0xD92D20, 0.94) } else if self.is_dark { rgba_alpha(0x2C2C32, 0.96) } else { rgba_alpha(0x1D1D1F, 0.92) }
    }
    pub fn toast_border(&self) -> Hsla { rgba_alpha(0xFFFFFF, 0.12) }
    pub fn toast_action_bg(&self, hovered: bool) -> Hsla { rgba_alpha(0xFFFFFF, if hovered { 0.28 } else { 0.16 }) }
    pub fn qr_surface_bg(&self) -> Hsla { rgba_alpha(0xFFFFFF, 1.0) }
    /// Opaque L0 neutral shell for the QuickNote overlay (no bleed-through ghosting).
    pub fn quick_note_shell_bg(&self) -> Hsla { rgba_alpha(if self.is_dark { 0x17171A } else { 0xF2F2F5 }, 1.0) }
    /// Preview drawer L0 shell (header/toolbar chrome & structured-stage canvas).
    /// Light uses serene cool gray `#EFEFF3`; dark steps gently above `#17171A` (`#1A1A1E`).
    pub fn preview_shell_bg(&self) -> Hsla {
        rgba_alpha(if self.is_dark { 0x1A1A1E } else { 0xEFEFF3 }, self.drawer_bg.a.max(if self.is_dark { 0.96 } else { 0.98 }))
    }
    /// Preview drawer L1 seamless text/code reading surface (misty gray-white `#F7F7FA` in light,
    /// `#212126` in dark — visibly lighter than header/footer chrome without stark `#FFFFFF` glare).
    pub fn preview_body_bg(&self) -> Hsla {
        rgba_alpha(if self.is_dark { 0x212126 } else { 0xF7F7FA }, self.drawer_bg.a.max(if self.is_dark { 0.96 } else { 0.98 }))
    }
    /// Preview drawer L1+ modular card surface for structured stages (Link/Timestamp/Color/File/Image)
    /// — restrained misty paper `#FAFAFC` in light, `#242429` in dark.
    pub fn preview_card_bg(&self) -> Hsla {
        rgba_alpha(if self.is_dark { 0x242429 } else { 0xFAFAFC }, self.collection_card_bg.a.max(if self.is_dark { 0.96 } else { 0.98 }))
    }
    /// Restrained opaque hover surface for interactive preview cards (no alpha bleed-through flash).
    pub fn preview_card_hover_bg(&self) -> Hsla {
        rgba_alpha(if self.is_dark { 0x2B2B31 } else { 0xF2F2F6 }, 1.0)
    }
    /// Opaque L1 editor card surface with subtle mineral paper tint; text stays 100% neutral.
    pub fn quick_note_editor_bg(&self, bg_id: Option<&str>) -> Hsla {
        let base = if self.is_dark { 0x202024 } else { 0xFFFFFF };
        let rgb = mineral_tint_rgb(bg_id).map_or(base, |t| blend_rgb(base, t, if self.is_dark { 0.11 } else { 0.10 }));
        rgba_alpha(rgb, 1.0)
    }
    /// `(backdrop, pill_bg, pill_hover_bg, pill_border, pill_fg)` for the dark fullscreen lightbox.
    pub fn lightbox_palette(&self) -> (Hsla, Hsla, Hsla, Hsla, Hsla) {
        (rgba_alpha(0x000000, 0.84), rgba_alpha(0x1C1C1E, 0.86), rgba_alpha(0x3A3A3C, 0.92), rgba_alpha(0xFFFFFF, 0.16), rgba_alpha(0xFFFFFF, 0.94))
    }
    pub fn card_bg_preset_swatch(&self, bg_id: &str, hex: u32) -> Hsla {
        rgba_alpha(if bg_id == "default" && self.is_dark { 0x34343B } else { hex }, 1.0)
    }
    pub fn quick_note_check_fg(&self, theme_id: QuickNoteThemeId) -> Hsla {
        if theme_id == QuickNoteThemeId::Default && self.is_dark { self.text_primary } else { rgba_alpha(0x1D1D1F, 0.88) }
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

    /// Soft outer drop shadows rendered into the transparent `HUD_SHADOW_PAD_DIP` margin.
    pub fn window_drop_shadows(&self) -> Vec<BoxShadow> {
        let (main, edge) = if self.is_dark { (rgba_alpha(0x000000, 0.44), rgba_alpha(0x000000, 0.26)) } else { (rgba_alpha(0x000000, 0.14), rgba_alpha(0x000000, 0.08)) };
        vec![BoxShadow::new(px(0.), px(4.), main).blur_radius(px(12.)), BoxShadow::new(px(0.), px(1.), edge).blur_radius(px(3.))]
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

    /// Restrained mineral slate-teal pair for rich-text (`CF_HTML` / `RTF`) `T` badges:
    /// distinct from plain neutral gray and link blue without triggering "unread dot" clutter.
    pub fn rich_text_badge_colors(&self) -> (Hsla, Hsla) {
        if self.is_dark {
            (rgba_alpha(0x2DD4BF, 0.13), rgba_alpha(0x2DD4BF, 0.92))
        } else {
            (rgba_alpha(0x0F766E, 0.085), rgba_alpha(0x0F766E, 0.92))
        }
    }

    pub fn collection_card_shadows(&self) -> Vec<BoxShadow> {
        vec![BoxShadow::new(px(0.), px(1.), self.card_shadow).blur_radius(px(3.))]
    }

    pub fn card_bg_tint(&self, bg_id: Option<&str>) -> Option<Hsla> {
        let tint_rgb = mineral_tint_rgb(bg_id)?;
        Some(rgba_alpha(tint_rgb, if self.is_dark { 0.13 } else { 0.12 }))
    }
}

fn mineral_tint_rgb(bg_id: Option<&str>) -> Option<u32> {
    match bg_id? { "amber" | "sand" => Some(0xC4A97D), "mint" => Some(0x6F9B82), "sky" => Some(0x6B8EB5), "rose" => Some(0xB87D7B), "violet" => Some(0x8A7FA8), _ => None }
}

/// Calm light-mode syntax palette aligned with Qollect's neutral paper UI (no screaming red/blue).
pub fn light_syntax_highlight_style(name: &str) -> Option<HighlightStyle> {
    let (color, font_style) = match name {
        "property" => (0x36363C, None), "string" => (0x2E7D5B, None), "number" => (0x2B6CB0, None),
        "boolean" | "constant" => (0x9A5B25, None), "keyword" | "tag" => (0x6D5BD0, None),
        "attribute" | "variable" => (0x526074, None), "comment" => (0x6E6E78, Some(FontStyle::Italic)),
        _ => return None,
    };
    Some(HighlightStyle { color: Some(rgba_alpha(color, 1.0)), font_style, ..Default::default() })
}

/// Unified 6-color low-saturation mineral paper palette shared by card tints and QuickNote.
pub const CARD_BG_PRESETS: &[(&str, u32)] = &[
    ("default", 0xFFFFFF), ("sand", 0xD6C3A1), ("mint", 0x9DBBA8),
    ("sky", 0x9BB0C7), ("rose", 0xCFA9A6), ("violet", 0xB0A8C4),
];

/// 6 mineral tint markers mirroring `CARD_BG_PRESETS` (single source of truth).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QuickNoteThemeId { #[default] Default, Amber, Mint, Sky, Rose, Violet }

impl QuickNoteThemeId {
    pub const ALL: [Self; 6] = [Self::Default, Self::Amber, Self::Mint, Self::Sky, Self::Rose, Self::Violet];
    pub fn from_saved(raw: Option<&str>) -> Self {
        match raw {
            Some("amber") | Some("sand") => Self::Amber,
            Some("mint") => Self::Mint,
            Some("sky") => Self::Sky,
            Some("rose") => Self::Rose,
            Some("violet") => Self::Violet,
            _ => Self::Default,
        }
    }
    pub fn id(self) -> &'static str {
        match self { Self::Default => "default", Self::Amber => "sand", Self::Mint => "mint", Self::Sky => "sky", Self::Rose => "rose", Self::Violet => "violet" }
    }
    pub fn card_bg_id(self) -> Option<&'static str> {
        match self { Self::Default => None, other => Some(other.id()) }
    }
    pub fn swatch(self, is_dark: bool) -> Hsla {
        let hex = match self.card_bg_id() {
            None => if is_dark { 0x34343B } else { 0xFFFFFF },
            Some(bg) => CARD_BG_PRESETS.iter().find(|(id, _)| *id == bg).map(|(_, h)| *h).unwrap_or(0x9BB0C7),
        };
        rgba_alpha(hex, 1.0)
    }
}
