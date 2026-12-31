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

fn build_color_swatch(raw: &str, r: u8, g: u8, b: u8, a: u8) -> ColorSwatch {
    let (h, s, l) = rgb_to_hsl(r, g, b);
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
    }
}
