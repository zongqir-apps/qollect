use chrono::{DateTime, Datelike, Local, TimeZone};
use serde::{Deserialize, Serialize};
use url::Url;

mod color;
mod entities;

pub use color::{ColorSwatch, parse_color_swatch};
pub use entities::{QuickEntity, QuickEntityKind, extract_quick_entities, split_search_highlight_spans};

pub const RENDER_TRUNCATE_BYTE_THRESHOLD: usize = 50 * 1024;
pub const RENDER_TRUNCATE_MAX_CHARS: usize = 2_000;
pub const CARD_SNIPPET_MAX_CHARS: usize = 280;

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

const CARD_PEEK_MAX_LINES: usize = 6;
const CARD_PEEK_MAX_CHARS: usize = 260;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardPeekContent {
    pub body: String,
    pub is_mono: bool,
    pub footer: Option<&'static str>,
}

fn visual_width_units(text: &str) -> usize {
    text.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum()
}

fn format_peek_multiline(raw: &str, max_lines: usize, max_chars: usize) -> (String, bool) {
    let (mut lines, mut used, mut cut) = (Vec::new(), 0usize, false);
    for (idx, line) in raw.trim().trim_end_matches('…').lines().enumerate() {
        let rem = max_chars.saturating_sub(used);
        if idx >= max_lines || rem == 0 {
            cut = true;
            break;
        }
        let len = line.chars().count();
        if len > rem {
            lines.push(line.chars().take(rem).collect());
            cut = true;
            break;
        }
        lines.push(line.to_string());
        used += len + 1;
    }
    (lines.join("\n").trim().to_string(), cut)
}

/// Build an in-window hover quick-peek payload only when a card hides extra lines/chars/paths.
pub fn build_card_peek_content(
    card: &crate::model::CardViewModel,
    is_compact: bool,
    locale: crate::i18n::Locale,
) -> Option<CardPeekContent> {
    let hint = crate::i18n::hud::hud_text(locale).tip_open_preview;
    if let Some(ref f) = card.file_summary {
        if f.paths.is_empty() {
            return None;
        }
        let mut lines: Vec<String> = f.paths.iter().take(5).cloned().collect();
        let more = f.total_count > lines.len();
        if more {
            lines.push(format!("+{}", f.total_count - lines.len()));
        }
        return Some(CardPeekContent {
            body: lines.join("\n"),
            is_mono: false,
            footer: more.then_some(hint),
        });
    }
    if card.item_type == "image" {
        let (body, cut) = format_peek_multiline(
            card.image_ocr_preview.as_deref()?,
            CARD_PEEK_MAX_LINES,
            CARD_PEEK_MAX_CHARS,
        );
        return (!body.is_empty()).then_some(CardPeekContent {
            body,
            is_mono: false,
            footer: cut.then_some(hint),
        });
    }
    let threshold = if is_compact { 30 } else { 52 };
    let raw = card.snippet.trim().trim_end_matches('…');
    if raw.is_empty() {
        return None;
    }
    let raw_chars = raw.chars().count();
    if card.link_summary.is_some() {
        if card.ai_title.is_none() && visual_width_units(raw) <= threshold {
            return None;
        }
        let (body, cut) = format_peek_multiline(raw, 4, CARD_PEEK_MAX_CHARS);
        return Some(CardPeekContent {
            body,
            is_mono: false,
            footer: (cut || card.char_count > raw_chars).then_some(hint),
        });
    }
    if card.line_count <= 1 && card.char_count <= raw_chars && visual_width_units(raw) <= threshold {
        return None;
    }
    let (body, cut) = format_peek_multiline(raw, CARD_PEEK_MAX_LINES, CARD_PEEK_MAX_CHARS);
    if body.is_empty() {
        return None;
    }
    let more = cut || card.char_count > raw_chars || card.line_count > CARD_PEEK_MAX_LINES;
    Some(CardPeekContent {
        body,
        is_mono: card.code_language.is_some(),
        footer: more.then_some(hint),
    })
}
