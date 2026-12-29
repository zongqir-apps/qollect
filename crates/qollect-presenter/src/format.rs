use chrono::{DateTime, Datelike, Local, TimeZone};
use serde::{Deserialize, Serialize};
use url::Url;

pub const RENDER_TRUNCATE_BYTE_THRESHOLD: usize = 50 * 1024;
pub const RENDER_TRUNCATE_MAX_CHARS: usize = 2_000;
pub const CARD_SNIPPET_MAX_CHARS: usize = 280;
const COLOR_TEXT_MAX_LEN: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimelineBucket {
    Today,
    Yesterday,
    Last7Days,
    Older,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimelineTone {
    JustNow,
    Minutes,
    WithinHour,
    WithinSixHours,
    WithinDay,
    WithinThreeDays,
    Older,
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum QuickEntityKind {
    VerificationCode,
    MeetingId,
    Url,
    Email,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickEntity {
    pub kind: QuickEntityKind,
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkSummary {
    pub domain: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSummary {
    pub primary_name: String,
    pub primary_ext: Option<String>,
    pub primary_is_dir: bool,
    pub total_count: usize,
    pub paths: Vec<String>,
}

/// Map a file extension / folder flag to a crisp Lucide icon name.
pub fn file_icon_for_ext(ext: Option<&str>, is_dir: bool) -> &'static str {
    if is_dir {
        return "folder";
    }
    match ext.unwrap_or_default().to_ascii_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "ico" => "image",
        "mp3" | "wav" | "flac" | "aac" | "m4a" | "ogg" => "music",
        "mp4" | "mov" | "mkv" | "avi" | "webm" => "video",
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" => "file-archive",
        "xls" | "xlsx" | "csv" | "tsv" | "ods" => "file-spreadsheet",
        "json" | "yaml" | "yml" | "toml" | "xml" => "braces",
        "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "go" | "java" | "c" | "cpp" | "h" | "cs"
        | "sh" | "ps1" | "sql" | "html" | "css" | "scss" => "file-code",
        _ => "file-text",
    }
}

/// Truncate UTF-8 text safely at character boundaries without panicking on CJK or Emoji.
pub fn truncate_chars_safe(text: &str, max_chars: usize) -> (String, bool) {
    let mut iter = text.char_indices();
    if let Some((byte_idx, _)) = iter.nth(max_chars) {
        (text[..byte_idx].to_string(), true)
    } else {
        (text.to_string(), false)
    }
}

/// Apply the 50KB render guard threshold for detail previews.
pub fn truncate_for_preview_render(text: &str) -> (String, bool) {
    if text.len() <= RENDER_TRUNCATE_BYTE_THRESHOLD {
        return (text.to_string(), false);
    }
    truncate_chars_safe(text, RENDER_TRUNCATE_MAX_CHARS)
}

/// Collapse excessive blank lines and trim card list snippets to bounded character length.
pub fn build_card_snippet(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let (sliced, is_cut) = truncate_chars_safe(trimmed, max_chars);
    if is_cut {
        format!("{sliced}…")
    } else {
        sliced
    }
}

/// Format relative & absolute timestamps using locale-aware concise style.
pub fn format_card_time(timestamp_secs: i64, now_secs: i64, language: &str) -> String {
    format_card_time_for_locale(
        timestamp_secs,
        now_secs,
        crate::i18n::Locale::from_tag(language),
    )
}

pub fn format_card_time_for_locale(
    timestamp_secs: i64,
    now_secs: i64,
    locale: crate::i18n::Locale,
) -> String {
    let diff = now_secs - timestamp_secs;

    if (0..3_600).contains(&diff) {
        if diff < 60 {
            return crate::i18n::time::just_now(locale).to_string();
        }
        return crate::i18n::time::minutes_ago(locale, diff / 60);
    }

    let Some(dt) = Local.timestamp_opt(timestamp_secs, 0).single() else {
        return String::new();
    };
    let now_year = Local
        .timestamp_opt(now_secs, 0)
        .single()
        .map(|d: DateTime<Local>| d.year())
        .unwrap_or(1970);

    if dt.year() == now_year {
        dt.format("%m/%d %H:%M").to_string()
    } else {
        dt.format("%Y/%m/%d %H:%M").to_string()
    }
}

/// Format exact local timestamp for preview drawer footer (`12/27 20:45`).
pub fn format_exact_local_time(timestamp_secs: i64) -> String {
    Local
        .timestamp_opt(timestamp_secs, 0)
        .single()
        .map(|dt| dt.format("%m/%d %H:%M").to_string())
        .unwrap_or_default()
}

pub fn classify_timeline_bucket(timestamp_secs: i64, now_secs: i64) -> TimelineBucket {
    let day_diff = match (
        Local.timestamp_opt(now_secs, 0).single(),
        Local.timestamp_opt(timestamp_secs, 0).single(),
    ) {
        (Some(now_dt), Some(item_dt)) => (now_dt.date_naive() - item_dt.date_naive()).num_days(),
        _ => {
            const DAY_SECS: i64 = 86_400;
            now_secs.div_euclid(DAY_SECS) - timestamp_secs.div_euclid(DAY_SECS)
        }
    };

    if day_diff <= 0 {
        TimelineBucket::Today
    } else if day_diff == 1 {
        TimelineBucket::Yesterday
    } else if day_diff < 7 {
        TimelineBucket::Last7Days
    } else {
        TimelineBucket::Older
    }
}

pub fn classify_timeline_tone(timestamp_secs: i64, now_secs: i64) -> TimelineTone {
    let diff_mins = (now_secs - timestamp_secs) / 60;
    if diff_mins < 2 {
        TimelineTone::JustNow
    } else if diff_mins < 15 {
        TimelineTone::Minutes
    } else if diff_mins < 60 {
        TimelineTone::WithinHour
    } else if diff_mins < 360 {
        TimelineTone::WithinSixHours
    } else if diff_mins < 1_440 {
        TimelineTone::WithinDay
    } else if diff_mins < 4_320 {
        TimelineTone::WithinThreeDays
    } else {
        TimelineTone::Older
    }
}

fn percent_decode_utf8(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| input.to_string())
}

pub(crate) fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub fn parse_link_summary(raw: &str) -> Option<LinkSummary> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let normalized = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };
    let parsed = Url::parse(&normalized).ok()?;
    let host = parsed.host_str()?;
    let domain = host.strip_prefix("www.").unwrap_or(host).to_string();
    let path = if parsed.path() == "/" {
        String::new()
    } else {
        percent_decode_utf8(parsed.path())
    };
    Some(LinkSummary { domain, path })
}

pub fn parse_file_summary(raw: &str) -> Option<FileSummary> {
    let paths: Vec<String> = raw
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(ToString::to_string)
        .collect();
    let first = paths.first()?;
    let trailing_sep = first.ends_with('/') || first.ends_with('\\');
    let trimmed_first = first.trim_end_matches(['/', '\\']);
    let primary_name = trimmed_first
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(trimmed_first)
        .to_string();
    let primary_ext = if trailing_sep {
        None
    } else {
        primary_name
            .rsplit_once('.')
            .filter(|(stem, ext)| !stem.is_empty() && !ext.is_empty() && ext.len() <= 8)
            .map(|(_, ext)| ext.to_ascii_uppercase())
    };
    let primary_is_dir = trailing_sep || primary_ext.is_none();

    Some(FileSummary {
        primary_name,
        primary_ext,
        primary_is_dir,
        total_count: paths.len(),
        paths,
    })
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

/// Extract 1-click actionable sub-entities (OTP verification codes, meeting IDs, URLs, emails)
/// from multi-line chat/notification text, bounded to the first 4 KB for O(1) UI responsiveness.
pub fn extract_quick_entities(text: &str) -> Vec<QuickEntity> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let (bounded, _) = truncate_chars_safe(trimmed, 2_000);
    let mut entities: Vec<QuickEntity> = Vec::new();

    let mut push_unique = |kind: QuickEntityKind, label: String, value: String| {
        if entities.len() >= 6 {
            return;
        }
        if !entities.iter().any(|e| e.value == value) {
            entities.push(QuickEntity { kind, label, value });
        }
    };

    let lower = bounded.to_lowercase();
    let has_otp_word = |needle: &str| {
        lower.match_indices(needle).any(|(idx, _)| {
            let before_ok = lower[..idx]
                .chars()
                .next_back()
                .is_none_or(|c| !c.is_ascii_alphanumeric());
            let after_ok = lower[idx + needle.len()..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_ascii_alphanumeric());
            before_ok && after_ok
        })
    };
    let has_otp_context = crate::i18n::patterns::OTP_CONTEXT_KEYWORDS_CJK
        .iter()
        .any(|kw| lower.contains(kw))
        || [
            "verification code",
            "verify code",
            "auth code",
            "login code",
            "security code",
            "passcode",
            "one-time",
        ]
        .iter()
        .any(|kw| lower.contains(kw))
        || has_otp_word("otp");
    let has_meeting_context = crate::i18n::patterns::MEETING_CONTEXT_KEYWORDS_CJK
        .iter()
        .any(|kw| lower.contains(kw))
        || ["meeting id", "meeting:", "zoom"]
            .iter()
            .any(|kw| lower.contains(kw));

    // 1. Scan tokens for URLs and Emails
    for raw_token in bounded.split_whitespace() {
        let token = raw_token.trim_matches(|c: char| {
            matches!(
                c,
                '"' | '\'' | '(' | ')' | '[' | ']' | '<' | '>' | '，' | '。' | '；' | '！' | ',' | '.' | ';'
            )
        });
        if token.starts_with("http://") || token.starts_with("https://") {
            if let Ok(parsed) = Url::parse(token) {
                let host = parsed.host_str().unwrap_or("URL");
                push_unique(
                    QuickEntityKind::Url,
                    host.strip_prefix("www.").unwrap_or(host).to_string(),
                    token.to_string(),
                );
            }
        } else if token.contains('@') && !token.starts_with('@') && !token.ends_with('@') {
            let parts: Vec<&str> = token.split('@').collect();
            if parts.len() == 2
                && !parts[0].is_empty()
                && parts[1].contains('.')
                && parts[0]
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._%+-".contains(&b))
                && parts[1]
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
            {
                push_unique(QuickEntityKind::Email, token.to_string(), token.to_string());
            }
        }
    }

    // 2. Scan lines for formatted 9-11 digit Meeting IDs (e.g. `881 234 5678` or `881-234-567`)
    if has_meeting_context {
        for line in bounded.lines() {
            if let Some((display, digits)) = find_grouped_meeting_id(line) {
                push_unique(QuickEntityKind::MeetingId, display, digits);
            }
        }
    }

    // 3. Scan for 4-8 digit OTP codes when verification context is present
    if has_otp_context {
        for code in find_digit_runs(&bounded, 4, 8) {
            // Skip year-like 4-digit numbers (2020..2035) when longer codes or dates appear
            if code.len() == 4 {
                if let Ok(num) = code.parse::<u16>() {
                    if (2020..=2035).contains(&num) {
                        continue;
                    }
                }
            }
            push_unique(
                QuickEntityKind::VerificationCode,
                code.clone(),
                code,
            );
            break;
        }
    }

    entities
}

fn find_grouped_meeting_id(line: &str) -> Option<(String, String)> {
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let start = i;
            let mut digits = String::new();
            let mut raw_span = String::new();
            let mut sep_count = 0usize;
            while i < chars.len() {
                let c = chars[i];
                if c.is_ascii_digit() {
                    digits.push(c);
                    raw_span.push(c);
                    i += 1;
                } else if (c == ' ' || c == '-')
                    && i + 1 < chars.len()
                    && chars[i + 1].is_ascii_digit()
                {
                    sep_count += 1;
                    raw_span.push(c);
                    i += 1;
                } else {
                    break;
                }
            }
            if (9..=11).contains(&digits.len()) && sep_count <= 3 {
                // Ensure not part of a longer number
                let prev_digit = start > 0 && chars[start - 1].is_ascii_digit();
                if !prev_digit {
                    return Some((raw_span.trim().to_string(), digits));
                }
            }
        } else {
            i += 1;
        }
    }
    None
}

/// Split `text` into `(slice, is_hit)` spans highlighting non-overlapping case-insensitive
/// matches of search terms in `raw_query` while skipping `#tag` / `source:` / `type:` filter tokens.
/// Safe across UTF-8 multi-byte boundaries (CJK, Emoji, non-ASCII case folding).
pub fn split_search_highlight_spans<'a>(text: &'a str, raw_query: &str) -> Vec<(&'a str, bool)> {
    if text.is_empty() || raw_query.trim().is_empty() {
        return vec![(text, false)];
    }
    let src_prefix_cjk = crate::i18n::patterns::FILTER_PREFIX_SOURCE_CJK;
    let type_prefix_cjk = crate::i18n::patterns::FILTER_PREFIX_TYPE_CJK;
    let terms: Vec<Vec<char>> = raw_query
        .split_whitespace()
        .filter(|tok| {
            !tok.is_empty()
                && !tok.starts_with('#')
                && !tok.to_ascii_lowercase().starts_with("source:")
                && !tok.to_ascii_lowercase().starts_with("type:")
                && !tok.starts_with(src_prefix_cjk)
                && !tok.starts_with(type_prefix_cjk)
        })
        .map(|tok| tok.chars().flat_map(char::to_lowercase).collect::<Vec<_>>())
        .filter(|chars| !chars.is_empty())
        .collect();
    if terms.is_empty() {
        return vec![(text, false)];
    }

    // Map each folded char back to its originating byte range in `text`.
    let mut folded: Vec<char> = Vec::with_capacity(text.len());
    let mut char_ranges: Vec<(usize, usize)> = Vec::with_capacity(text.len());
    for (byte_start, ch) in text.char_indices() {
        let byte_end = byte_start + ch.len_utf8();
        for fc in ch.to_lowercase() {
            folded.push(fc);
            char_ranges.push((byte_start, byte_end));
        }
    }

    let mut raw_hits: Vec<(usize, usize)> = Vec::new();
    let n = folded.len();
    for term in &terms {
        let m = term.len();
        if m == 0 || m > n {
            continue;
        }
        let mut i = 0;
        while i + m <= n {
            if folded[i..i + m] == term[..] {
                let start_byte = char_ranges[i].0;
                let end_byte = char_ranges[i + m - 1].1;
                raw_hits.push((start_byte, end_byte));
                i += m;
            } else {
                i += 1;
            }
        }
    }
    if raw_hits.is_empty() {
        return vec![(text, false)];
    }
    raw_hits.sort_by_key(|&(s, e)| (s, std::cmp::Reverse(e)));
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(raw_hits.len());
    for (s, e) in raw_hits {
        if let Some(last) = merged.last_mut() {
            if s <= last.1 {
                last.1 = last.1.max(e);
                continue;
            }
        }
        merged.push((s, e));
    }

    let mut spans = Vec::with_capacity(merged.len() * 2 + 1);
    let mut cursor = 0usize;
    for (s, e) in merged {
        if s > cursor {
            spans.push((&text[cursor..s], false));
        }
        spans.push((&text[s..e], true));
        cursor = e;
    }
    if cursor < text.len() {
        spans.push((&text[cursor..], false));
    }
    spans
}

fn find_digit_runs(text: &str, min_len: usize, max_len: usize) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            let len = i - start;
            if (min_len..=max_len).contains(&len) {
                // Exclude runs attached to ASCII letters/dots/colons (like ports `:8080`, versions `v1.2345`)
                let prev = if start > 0 { Some(bytes[start - 1]) } else { None };
                let next = if i < bytes.len() { Some(bytes[i]) } else { None };
                let attached = matches!(prev, Some(b':' | b'.' | b'/' | b'-' | b'a'..=b'z' | b'A'..=b'Z'))
                    || matches!(next, Some(b':' | b'.' | b'/' | b'-' | b'a'..=b'z' | b'A'..=b'Z'));
                if !attached {
                    out.push(String::from_utf8_lossy(&bytes[start..i]).to_string());
                }
            }
        } else {
            i += 1;
        }
    }
    out
}
