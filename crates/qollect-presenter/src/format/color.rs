use serde::{Deserialize, Serialize};

const COLOR_TEXT_MAX_LEN: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColorSwatch {
    pub raw: String,
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
    pub hex: String,
    pub rgb: String,
    pub hsl: String,
    #[serde(default)]
    pub oklch: String,
    #[serde(default)]
    pub contrast_white_x100: u16,
    #[serde(default)]
    pub contrast_black_x100: u16,
    #[serde(default)]
    pub tint_hex: String,
    #[serde(default)]
    pub shade_hex: String,
}

impl ColorSwatch {
    /// True when light/white foreground text yields higher WCAG contrast than dark/black text.
    pub const fn prefers_light_foreground(&self) -> bool {
        self.contrast_white_x100 >= self.contrast_black_x100
    }

    pub const fn wcag_grade(ratio_x100: u16) -> &'static str {
        if ratio_x100 >= 700 {
            "AAA"
        } else if ratio_x100 >= 450 {
            "AA"
        } else if ratio_x100 >= 300 {
            "AA+"
        } else {
            "Fail"
        }
    }

    pub fn format_contrast(ratio_x100: u16) -> String {
        let tenths = (u32::from(ratio_x100) + 5) / 10;
        format!("{}.{}:1", tenths / 10, tenths % 10)
    }

    pub const fn alpha_percent(&self) -> Option<u8> {
        if self.a < 255 {
            Some(((self.a as u16 * 100 + 127) / 255) as u8)
        } else {
            None
        }
    }
}

/// Pure-Rust zero-DOM color parser supporting `#RGB`, `#RGBA`, `#RRGGBB`, `#RRGGBBAA`,
/// `rgb()`, `rgba()`, `hsl()`, `hsla()`, and raw `R, G, B` triplets.
pub fn parse_color_swatch(raw_input: &str) -> Option<ColorSwatch> {
    let trimmed = raw_input.trim();
    let candidate = trimmed
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .or_else(|| trimmed.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
        .unwrap_or(trimmed)
        .trim();

    if candidate.is_empty()
        || candidate.len() > COLOR_TEXT_MAX_LEN
        || candidate.contains(['\r', '\n'])
    {
        return None;
    }

    let (r, g, b, a) = if let Some(hex_body) = candidate.strip_prefix('#') {
        parse_hex_rgba(hex_body)?
    } else if let Some(inner) = strip_func_call(candidate, "rgba")
        .or_else(|| strip_func_call(candidate, "rgb"))
    {
        parse_rgb_func(inner)?
    } else if let Some(inner) = strip_func_call(candidate, "hsla")
        .or_else(|| strip_func_call(candidate, "hsl"))
    {
        parse_hsl_func(inner)?
    } else if candidate.contains(',') {
        parse_raw_rgb_triplet(candidate)?
    } else {
        return None;
    };

    if a == 0 {
        return None;
    }

    Some(build_color_swatch(candidate, r, g, b, a))
}

fn strip_func_call<'a>(input: &'a str, name: &str) -> Option<&'a str> {
    if input.len() < name.len() + 2 {
        return None;
    }
    let prefix = input.get(..name.len())?;
    let rest = input.get(name.len()..)?;
    if !prefix.eq_ignore_ascii_case(name) {
        return None;
    }
    let rest = rest.trim_start();
    rest.strip_prefix('(')?.strip_suffix(')').map(str::trim)
}

fn parse_hex_rgba(hex: &str) -> Option<(u8, u8, u8, u8)> {
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        3 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            Some((r, g, b, 255))
        }
        4 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            let a = u8::from_str_radix(&hex[3..4], 16).ok()? * 17;
            Some((r, g, b, a))
        }
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some((r, g, b, 255))
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            Some((r, g, b, a))
        }
        _ => None,
    }
}

fn parse_raw_rgb_triplet(input: &str) -> Option<(u8, u8, u8, u8)> {
    let parts: Vec<&str> = input.split(',').map(str::trim).collect();
    if parts.len() != 3 || !parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    let r: u8 = parts[0].parse().ok()?;
    let g: u8 = parts[1].parse().ok()?;
    let b: u8 = parts[2].parse().ok()?;
    Some((r, g, b, 255))
}

fn parse_alpha_component(raw: &str) -> Option<u8> {
    let trimmed = raw.trim();
    if let Some(pct) = trimmed.strip_suffix('%') {
        let val: f64 = pct.trim().parse().ok()?;
        if !(0.0..=100.0).contains(&val) {
            return None;
        }
        Some(((val / 100.0) * 255.0).round() as u8)
    } else {
        let val: f64 = trimmed.parse().ok()?;
        if !(0.0..=1.0).contains(&val) {
            return None;
        }
        Some((val * 255.0).round() as u8)
    }
}

fn parse_rgb_func(inner: &str) -> Option<(u8, u8, u8, u8)> {
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    if parts.len() != 3 && parts.len() != 4 {
        return None;
    }
    let r: u8 = parts[0].parse().ok()?;
    let g: u8 = parts[1].parse().ok()?;
    let b: u8 = parts[2].parse().ok()?;
    let a = if parts.len() == 4 {
        parse_alpha_component(parts[3])?
    } else {
        255
    };
    Some((r, g, b, a))
}

fn parse_hsl_func(inner: &str) -> Option<(u8, u8, u8, u8)> {
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    if parts.len() != 3 && parts.len() != 4 {
        return None;
    }
    let h_raw: f64 = parts[0].parse().ok()?;
    let s_raw: f64 = parts[1].strip_suffix('%')?.trim().parse().ok()?;
    let l_raw: f64 = parts[2].strip_suffix('%')?.trim().parse().ok()?;
    if !(0.0..=100.0).contains(&s_raw) || !(0.0..=100.0).contains(&l_raw) {
        return None;
    }
    let a = if parts.len() == 4 {
        parse_alpha_component(parts[3])?
    } else {
        255
    };

    let h = h_raw.rem_euclid(360.0);
    let s = s_raw / 100.0;
    let l = l_raw / 100.0;

    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = l - c / 2.0;
    let (r1, g1, b1) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };

    let r = ((r1 + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    let g = ((g1 + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    let b = ((b1 + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    Some((r, g, b, a))
}

fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (u16, u8, u8) {
    let rn = r as f64 / 255.0;
    let gn = g as f64 / 255.0;
    let bn = b as f64 / 255.0;
    let max = rn.max(gn).max(bn);
    let min = rn.min(gn).min(bn);
    let delta = max - min;

    let mut h = 0.0;
    if delta > f64::EPSILON {
        if (max - rn).abs() < f64::EPSILON {
            h = ((gn - bn) / delta).rem_euclid(6.0);
        } else if (max - gn).abs() < f64::EPSILON {
            h = (bn - rn) / delta + 2.0;
        } else {
            h = (rn - gn) / delta + 4.0;
        }
    }
    let h_deg = ((h * 60.0).round() as i32).rem_euclid(360) as u16;
    let l = (max + min) / 2.0;
    let s = if delta <= f64::EPSILON {
        0.0
    } else {
        delta / (1.0 - (2.0 * l - 1.0).abs())
    };

    (
        h_deg,
        (s * 100.0).round() as u8,
        (l * 100.0).round() as u8,
    )
}

fn format_alpha(a: u8) -> String {
    let val = (a as f64 / 255.0 * 1000.0).round() / 1000.0;
    let s = format!("{val:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn srgb_to_linear(channel: u8) -> f64 {
    let c = f64::from(channel) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb_u8(c: f64) -> u8 {
    let clamped = c.clamp(0.0, 1.0);
    let s = if clamped <= 0.0031308 {
        12.92 * clamped
    } else {
        1.055 * clamped.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Convert sRGB to OKLab `(L, a, b)` using Björn Ottosson's standard matrix.
fn rgb_to_oklab(r: u8, g: u8, b: u8) -> (f64, f64, f64) {
    let lr = srgb_to_linear(r);
    let lg = srgb_to_linear(g);
    let lb = srgb_to_linear(b);
    let l_ = (0.4122214708 * lr + 0.5363325363 * lg + 0.0514459929 * lb).cbrt();
    let m_ = (0.2119034982 * lr + 0.6806995451 * lg + 0.1073969566 * lb).cbrt();
    let s_ = (0.0883024619 * lr + 0.2817188376 * lg + 0.6299787005 * lb).cbrt();
    let ok_l = 0.2104542553 * l_ + 0.7936177850 * m_ - 0.0040720468 * s_;
    let ok_a = 1.9779984951 * l_ - 2.4285922050 * m_ + 0.4505937099 * s_;
    let ok_b = 0.0259040371 * l_ + 0.7827717662 * m_ - 0.8086757660 * s_;
    (ok_l, ok_a, ok_b)
}

/// Convert OKLab `(L, a, b)` back to sRGB `(r, g, b)` for perceptual tint/shade derivation.
fn oklab_to_rgb(ok_l: f64, ok_a: f64, ok_b: f64) -> (u8, u8, u8) {
    let l_ = ok_l + 0.3963377774 * ok_a + 0.2158037573 * ok_b;
    let m_ = ok_l - 0.1055613458 * ok_a - 0.0638541728 * ok_b;
    let s_ = ok_l - 0.0894841775 * ok_a - 1.2914855480 * ok_b;
    let l = l_ * l_ * l_;
    let m = m_ * m_ * m_;
    let s = s_ * s_ * s_;
    let lr = 4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s;
    let lg = -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s;
    let lb = -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s;
    (linear_to_srgb_u8(lr), linear_to_srgb_u8(lg), linear_to_srgb_u8(lb))
}

fn format_oklch(ok_l: f64, ok_a: f64, ok_b: f64, a: u8) -> String {
    let c = ok_a.hypot(ok_b);
    let mut h = if c < 1e-5 { 0.0 } else { ok_b.atan2(ok_a).to_degrees() };
    if h < 0.0 {
        h += 360.0;
    }
    if a < 255 {
        let alpha_str = format_alpha(a);
        format!("oklch({:.3} {:.3} {:.1} / {alpha_str})", ok_l.clamp(0.0, 1.0), c, h)
    } else {
        format!("oklch({:.3} {:.3} {:.1})", ok_l.clamp(0.0, 1.0), c, h)
    }
}

fn wcag_contrast_ratios_x100(r: u8, g: u8, b: u8) -> (u16, u16) {
    let lum = 0.2126 * srgb_to_linear(r) + 0.7152 * srgb_to_linear(g) + 0.0722 * srgb_to_linear(b);
    let vs_white = ((1.05 / (lum + 0.05)) * 100.0).round().clamp(100.0, 2100.0) as u16;
    let vs_black = (((lum + 0.05) / 0.05) * 100.0).round().clamp(100.0, 2100.0) as u16;
    (vs_white, vs_black)
}

fn build_color_swatch(raw: &str, r: u8, g: u8, b: u8, a: u8) -> ColorSwatch {
    let (h, s, l) = rgb_to_hsl(r, g, b);
    let (ok_l, ok_a, ok_b) = rgb_to_oklab(r, g, b);
    let oklch = format_oklch(ok_l, ok_a, ok_b, a);
    let (contrast_white_x100, contrast_black_x100) = wcag_contrast_ratios_x100(r, g, b);
    // Derive perceptually uniform +12% tint and -12% shade in OKLab while keeping hue constant.
    let (tr, tg, tb) = oklab_to_rgb((ok_l + 0.12).clamp(0.0, 0.98), ok_a * 0.85, ok_b * 0.85);
    let (sr, sg, sb) = oklab_to_rgb((ok_l - 0.12).clamp(0.06, 1.0), ok_a * 0.90, ok_b * 0.90);
    let tint_hex = format!("#{tr:02X}{tg:02X}{tb:02X}");
    let shade_hex = format!("#{sr:02X}{sg:02X}{sb:02X}");

    let (hex, rgb, hsl) = if a < 255 {
        let alpha_str = format_alpha(a);
        (
            format!("#{r:02X}{g:02X}{b:02X}{a:02X}"),
            format!("rgba({r}, {g}, {b}, {alpha_str})"),
            format!("hsla({h}, {s}%, {l}%, {alpha_str})"),
        )
    } else {
        (
            format!("#{r:02X}{g:02X}{b:02X}"),
            format!("rgb({r}, {g}, {b})"),
            format!("hsl({h}, {s}%, {l}%)"),
        )
    };

    ColorSwatch {
        raw: raw.to_string(),
        r,
        g,
        b,
        a,
        hex,
        rgb,
        hsl,
        oklch,
        contrast_white_x100,
        contrast_black_x100,
        tint_hex,
        shade_hex,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_swatch_computes_oklch_wcag_and_perceptual_tint_shade() {
        let blue = parse_color_swatch("#007AFF").expect("blue swatch");
        assert!(blue.oklch.starts_with("oklch("));
        assert!(blue.contrast_white_x100 >= 400);
        assert!(blue.contrast_black_x100 >= 500);
        assert_eq!(blue.tint_hex.len(), 7);
        assert_eq!(blue.shade_hex.len(), 7);
        assert_ne!(blue.tint_hex, blue.hex);
        assert_ne!(blue.shade_hex, blue.hex);

        let dark = parse_color_swatch("#111111").expect("dark swatch");
        assert!(dark.prefers_light_foreground());
        assert_eq!(ColorSwatch::wcag_grade(dark.contrast_white_x100), "AAA");

        let light = parse_color_swatch("#F8FAFC").expect("light swatch");
        assert!(!light.prefers_light_foreground());
        assert_eq!(ColorSwatch::wcag_grade(light.contrast_black_x100), "AAA");

        let semi = parse_color_swatch("rgba(0, 122, 255, 0.5)").expect("semi");
        assert_eq!(semi.alpha_percent(), Some(50));
        assert!(semi.oklch.contains("/ 0.5"));
    }
}
