use qollect_core::core::models::{DateRange, SearchFilters, TagFacet};
use serde::{Deserialize, Serialize};

use qollect_core::core::safe_open::{FileEntryPreview, ImageFileMeta};

use crate::format::{
    ColorSwatch, FileSummary, LinkSummary, QuickEntity, TimelineBucket, TimelineTone,
    TimestampPreviewDetail, UrlPreviewDetail,
};
use crate::transforms::{TransformOption, TransformRuleId};

/// Persisted lightweight UI layout preferences stored in SQLite `app_config['ui_prefs']`
/// (single source of truth alongside business/integration/secret settings in `app_config`).
///
/// Plaintext MRU/draft fields (`recent_searches`, `collection_recent_searches`, `quick_note_draft`)
/// are scrubbed together with clipboard history in `SettingsPresenter::clear_all_data_async`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UiLayoutPrefs {
    #[serde(default)]
    pub normal_width: Option<f32>,
    #[serde(default)]
    pub normal_height: Option<f32>,
    #[serde(default)]
    pub recent_searches: Vec<String>,
    #[serde(default)]
    pub collection_recent_searches: Vec<String>,
    #[serde(default)]
    pub quick_note_draft: String,
    #[serde(default)]
    pub quick_note_bg: Option<String>,
    #[serde(default)]
    pub glass_opacity: Option<f32>,
    #[serde(default)]
    pub ui_scale_pct: Option<u8>,
    #[serde(default)]
    pub last_hud_x: Option<i32>,
    #[serde(default)]
    pub last_hud_y: Option<i32>,
    #[serde(default)]
    pub tray_pin_hint_dismissed: bool,
}

impl Default for UiLayoutPrefs {
    fn default() -> Self {
        Self {
            normal_width: None,
            normal_height: None,
            recent_searches: Vec::new(),
            collection_recent_searches: Vec::new(),
            quick_note_draft: String::new(),
            quick_note_bg: None,
            glass_opacity: None,
            ui_scale_pct: None,
            last_hud_x: None,
            last_hud_y: None,
            tray_pin_hint_dismissed: false,
        }
    }
}

pub const UI_PREFS_CONFIG_KEY: &str = "ui_prefs";

pub const DEFAULT_UI_SCALE_PCT: u8 = 100;
pub const UI_SCALE_PRESETS: [u8; 5] = [90, 100, 115, 125, 135];

/// Snap any raw percentage to the nearest supported discrete UI scale preset.
pub const fn normalize_ui_scale_pct(raw: u8) -> u8 {
    let mut best = UI_SCALE_PRESETS[0];
    let mut best_dist = raw.abs_diff(best);
    let mut idx = 1;
    while idx < UI_SCALE_PRESETS.len() {
        let cand = UI_SCALE_PRESETS[idx];
        let dist = raw.abs_diff(cand);
        if dist <= best_dist {
            best = cand;
            best_dist = dist;
        }
        idx += 1;
    }
    best
}

/// Step to the adjacent discrete UI scale preset (`delta > 0` zooms in, `delta < 0` zooms out).
pub const fn step_ui_scale_pct(current: u8, delta: i8) -> u8 {
    let norm = normalize_ui_scale_pct(current);
    let mut pos = 0usize;
    while pos < UI_SCALE_PRESETS.len() && UI_SCALE_PRESETS[pos] != norm {
        pos += 1;
    }
    if delta > 0 {
        if pos + 1 < UI_SCALE_PRESETS.len() { UI_SCALE_PRESETS[pos + 1] } else { norm }
    } else if delta < 0 {
        if pos > 0 { UI_SCALE_PRESETS[pos - 1] } else { norm }
    } else {
        norm
    }
}

const fn default_ui_scale_pct() -> u8 {
    DEFAULT_UI_SCALE_PCT
}

pub const DEFAULT_PAGE_SIZE: usize = 60;
pub const MAX_PAGE_LIMIT: usize = 1_000;
pub const MAX_RECENT_SEARCHES: usize = 12;

/// Active stream surface.
/// Filter state scoped independently to `History` or `Collection`.
/// - `History`: full timeline stream
/// - `Collection`: strictly bound to `is_favorite` (decoupled filter state from `History`)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SurfaceMode {
    #[default]
    History,
    Collection,
}

/// Sequential multi-paste queue mode (inspired by native HUD workflows).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PasteQueueMode {
    #[default]
    Off,
    Fifo,
    Lifo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ContentTypeFilter {
    #[default]
    All,
    Text,
    Image,
    File,
    Link,
    Code,
}

impl ContentTypeFilter {
    pub fn as_db_type(self) -> Option<&'static str> {
        match self {
            Self::All | Self::Code => None,
            Self::Text => Some("text"),
            Self::Image => Some("image"),
            Self::File => Some("file"),
            Self::Link => Some("link"),
        }
    }
}

fn default_tag_match_all() -> bool {
    true
}

fn is_hex_color_literal(s: &str) -> bool {
    matches!(s.len(), 3 | 6 | 8) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Parsed structured predicates extracted from the inline search input
/// (`#tag`, `app:<name>`, `type:<kind>`, `/regex/` or `/regex/i`, plus remaining free text).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedInlineQuery {
    pub tags: Vec<String>,
    pub source_apps: Vec<String>,
    pub type_tags: Vec<String>,
    pub regex_query: Option<String>,
    pub text_query: String,
}

fn normalize_inline_type_alias(raw: &str) -> Option<&'static str> {
    let trimmed = raw.trim();
    if trimmed == crate::i18n::patterns::FILTER_TYPE_IMAGE_CJK {
        return Some("image");
    }
    if trimmed == crate::i18n::patterns::FILTER_TYPE_TEXT_CJK {
        return Some("text");
    }
    if trimmed == crate::i18n::patterns::FILTER_TYPE_LINK_CJK {
        return Some("link");
    }
    if trimmed == crate::i18n::patterns::FILTER_TYPE_FILE_CJK {
        return Some("file");
    }
    if trimmed == crate::i18n::patterns::FILTER_TYPE_CODE_CJK {
        return Some("code");
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "image" | "img" | "pic" | "photo" => Some("image"),
        "text" | "txt" => Some("text"),
        "link" | "url" => Some("link"),
        "file" | "files" => Some("file"),
        "code" => Some("code"),
        _ => None,
    }
}

fn strip_ascii_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix) {
        Some(&s[prefix.len()..])
    } else {
        None
    }
}

/// Extract a single balanced `/pattern/` or `/pattern/i` literal from `raw` at whitespace boundaries,
/// respecting escaped `\/` and ignoring `//...`, URLs (`https://...`), and unclosed `/foo`.
fn extract_inline_regex_literal(raw: &str) -> (Option<String>, String) {
    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    while i < len {
        let at_boundary = i == 0 || raw[..i].chars().next_back().is_some_and(char::is_whitespace);
        if at_boundary && bytes[i] == b'/' && bytes.get(i + 1) != Some(&b'/') {
            let mut j = i + 1;
            let mut escaped = false;
            while j < len {
                let b = bytes[j];
                if escaped {
                    escaped = false;
                    j += 1;
                    continue;
                }
                if b == b'\\' {
                    escaped = true;
                    j += 1;
                    continue;
                }
                if b == b'/' {
                    // Check optional trailing `i` flag followed by end-of-string or whitespace.
                    let (end_idx, valid_close) = if bytes.get(j + 1) == Some(&b'i')
                        && raw[j + 2..].chars().next().is_none_or(char::is_whitespace)
                    {
                        (j + 2, true)
                    } else if raw[j + 1..].chars().next().is_none_or(char::is_whitespace) {
                        (j + 1, true)
                    } else {
                        (j + 1, false)
                    };
                    if valid_close && j > i + 1 {
                        let literal = raw[i..end_idx].to_string();
                        let mut rest = String::with_capacity(len.saturating_sub(end_idx - i));
                        rest.push_str(raw[..i].trim_end());
                        let tail = raw[end_idx..].trim_start();
                        if !rest.is_empty() && !tail.is_empty() {
                            rest.push(' ');
                        }
                        rest.push_str(tail);
                        return (Some(literal), rest);
                    }
                    break;
                }
                j += 1;
            }
        }
        if let Some(ch) = raw[i..].chars().next() {
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    (None, raw.to_string())
}

/// Split inline query operators (`#tag`, `app:<name>`, `type:<kind>`, `/regex/` or `/regex/i`)
/// from free-text keywords without misclassifying CSS `#hex` colors, URLs, or file paths.
pub fn parse_inline_search_query_with_known_tags(
    raw: &str,
    known_tags: &[String],
) -> ParsedInlineQuery {
    let (regex_query, remainder) = extract_inline_regex_literal(raw.trim());
    let mut parsed = ParsedInlineQuery {
        regex_query,
        ..Default::default()
    };
    let mut text_parts = Vec::new();
    for tok in remainder.split_whitespace() {
        if let Some(rest) = tok.strip_prefix('#') {
            let clean = rest.trim_matches(|c: char| matches!(c, ',' | '，' | ';' | '；'));
            let is_known_tag = known_tags.iter().any(|t| t.eq_ignore_ascii_case(clean));
            if !clean.is_empty() && (is_known_tag || !is_hex_color_literal(clean)) {
                if !parsed.tags.iter().any(|t| t.eq_ignore_ascii_case(clean)) {
                    parsed.tags.push(clean.to_string());
                }
                continue;
            }
        }
        if let Some(rest) = strip_ascii_prefix_ci(tok, "app:")
            .or_else(|| strip_ascii_prefix_ci(tok, "source:"))
            .or_else(|| tok.strip_prefix(crate::i18n::patterns::FILTER_PREFIX_APP_CJK))
            .or_else(|| tok.strip_prefix(crate::i18n::patterns::FILTER_PREFIX_APP_CJK_FULL))
            .or_else(|| tok.strip_prefix(crate::i18n::patterns::FILTER_PREFIX_SOURCE_CJK))
            .or_else(|| tok.strip_prefix(crate::i18n::patterns::FILTER_PREFIX_SOURCE_CJK_FULL))
        {
            let clean = rest.trim_matches(|c: char| matches!(c, ',' | '，' | ';' | '；'));
            if !clean.is_empty() {
                if !parsed
                    .source_apps
                    .iter()
                    .any(|s| s.eq_ignore_ascii_case(clean))
                {
                    parsed.source_apps.push(clean.to_string());
                }
                continue;
            }
        }
        if let Some(rest) = strip_ascii_prefix_ci(tok, "type:")
            .or_else(|| tok.strip_prefix(crate::i18n::patterns::FILTER_PREFIX_TYPE_CJK))
            .or_else(|| tok.strip_prefix(crate::i18n::patterns::FILTER_PREFIX_TYPE_CJK_FULL))
        {
            let clean = rest.trim_matches(|c: char| matches!(c, ',' | '，' | ';' | '；'));
            if let Some(norm) = normalize_inline_type_alias(clean) {
                if !parsed.type_tags.iter().any(|t| t == norm) {
                    parsed.type_tags.push(norm.to_string());
                }
                continue;
            }
        }
        text_parts.push(tok);
    }
    parsed.text_query = text_parts.join(" ");
    parsed
}

/// Split `#tag` tokens (excluding CSS hex colors like `#34C759` unless matching a known tag) from free-text keywords.
pub fn parse_inline_tag_query(raw: &str) -> (Vec<String>, String) {
    parse_inline_tag_query_with_known_tags(raw, &[])
}

pub fn parse_inline_tag_query_with_known_tags(
    raw: &str,
    known_tags: &[String],
) -> (Vec<String>, String) {
    let mut tags = Vec::new();
    let mut text_parts = Vec::new();
    for tok in raw.split_whitespace() {
        if let Some(rest) = tok.strip_prefix('#') {
            let clean = rest.trim_matches(|c: char| matches!(c, ',' | '，' | ';' | '；'));
            let is_known_tag = known_tags.iter().any(|t| t.eq_ignore_ascii_case(clean));
            if !clean.is_empty() && (is_known_tag || !is_hex_color_literal(clean)) {
                if !tags.iter().any(|t: &String| t.eq_ignore_ascii_case(clean)) {
                    tags.push(clean.to_string());
                }
                continue;
            }
        }
        text_parts.push(tok);
    }
    (tags, text_parts.join(" "))
}

/// If the search input ends with an active `#prefix` token, return `Some(prefix)` for live autocomplete.
pub fn extract_trailing_tag_prefix(raw: &str) -> Option<&str> {
    extract_trailing_tag_prefix_with_known_tags(raw, &[])
}

pub fn extract_trailing_tag_prefix_with_known_tags<'a>(
    raw: &'a str,
    known_tags: &[String],
) -> Option<&'a str> {
    if raw.ends_with(char::is_whitespace) {
        return None;
    }
    let last_tok = raw.split_whitespace().last()?;
    let rest = last_tok.strip_prefix('#')?;
    if !rest.is_empty() && is_hex_color_literal(rest) {
        let rest_lower = rest.to_lowercase();
        let matches_known = known_tags.iter().any(|t| {
            let clean = t
                .strip_prefix("AI:")
                .or_else(|| t.strip_prefix("ai:"))
                .unwrap_or(t);
            clean.to_lowercase().starts_with(&rest_lower)
        });
        if !matches_known {
            return None;
        }
    }
    Some(rest)
}

/// Independent filter state per stream (`history_filter` vs `collection_filter`)
/// so switching tabs never leaks queries or tag selections across surfaces.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamFilterState {
    /// Raw live input in the search box (updated synchronously on every keystroke).
    pub input_query: String,
    /// Committed query actively applied against `qollect-core` SQLite search.
    pub committed_query: String,
    pub type_filter: ContentTypeFilter,
    #[serde(default)]
    pub source_app: Option<String>,
    pub selected_tags: Vec<String>,
    #[serde(default = "default_tag_match_all")]
    pub tag_match_all: bool,
    pub date_range: Option<(i64, i64)>,
    pub page_limit: usize,
    pub recent_searches: Vec<String>,
}

impl Default for StreamFilterState {
    fn default() -> Self {
        Self {
            input_query: String::new(),
            committed_query: String::new(),
            type_filter: ContentTypeFilter::All,
            source_app: None,
            selected_tags: Vec::new(),
            tag_match_all: true,
            date_range: None,
            page_limit: DEFAULT_PAGE_SIZE,
            recent_searches: Vec::new(),
        }
    }
}

impl StreamFilterState {
    pub fn has_committed_user_filters(&self) -> bool {
        !self.committed_query.trim().is_empty()
            || self.type_filter != ContentTypeFilter::All
            || self.source_app.as_deref().is_some_and(|s| !s.trim().is_empty())
            || !self.selected_tags.is_empty()
            || self.date_range.is_some()
    }

    pub fn has_user_applied_filters(&self) -> bool {
        !self.input_query.trim().is_empty() || self.has_committed_user_filters()
    }

    pub fn has_structured_filters(&self, surface: SurfaceMode) -> bool {
        surface == SurfaceMode::Collection
            || self.type_filter != ContentTypeFilter::All
            || self.source_app.as_deref().is_some_and(|s| !s.trim().is_empty())
            || !self.selected_tags.is_empty()
            || self.date_range.is_some()
    }

    pub fn should_use_search_query(&self, surface: SurfaceMode) -> bool {
        !self.committed_query.trim().is_empty() || self.has_structured_filters(surface)
    }

    pub fn effective_text_query(&self) -> String {
        parse_inline_search_query_with_known_tags(self.committed_query.trim(), &[]).text_query
    }

    pub fn effective_text_query_with_known_tags(&self, known_tags: &[String]) -> String {
        parse_inline_search_query_with_known_tags(self.committed_query.trim(), known_tags).text_query
    }

    pub fn to_core_search_filters(&self, surface: SurfaceMode) -> SearchFilters {
        self.to_core_search_filters_with_known_tags(surface, &[])
    }

    pub fn to_core_search_filters_with_known_tags(
        &self,
        surface: SurfaceMode,
        known_tags: &[String],
    ) -> SearchFilters {
        let mut tag_filter = Vec::new();
        let mut source_filter = Vec::new();
        let mut type_tag_filter = Vec::new();
        if let Some(src) = self.source_app.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            source_filter.push(src.to_string());
        }

        let parsed =
            parse_inline_search_query_with_known_tags(self.committed_query.trim(), known_tags);
        for src in parsed.source_apps {
            if !source_filter.iter().any(|s| s.eq_ignore_ascii_case(&src)) {
                source_filter.push(src);
            }
        }
        for tp in parsed.type_tags {
            if !type_tag_filter.iter().any(|t| t == &tp) {
                type_tag_filter.push(tp);
            }
        }
        for raw_tag in self.selected_tags.iter().chain(parsed.tags.iter()) {
            let trimmed = raw_tag.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some(src) = trimmed
                .strip_prefix("Source:")
                .or_else(|| trimmed.strip_prefix(crate::i18n::patterns::FILTER_PREFIX_SOURCE_CJK))
            {
                let s = src.trim();
                if !s.is_empty() && !source_filter.iter().any(|existing| existing.eq_ignore_ascii_case(s)) {
                    source_filter.push(s.to_string());
                }
            } else if let Some(tp) = trimmed
                .strip_prefix("Type:")
                .or_else(|| trimmed.strip_prefix(crate::i18n::patterns::FILTER_PREFIX_TYPE_CJK))
            {
                let t = tp.trim().to_lowercase();
                if !t.is_empty() && !type_tag_filter.iter().any(|existing| existing == &t) {
                    type_tag_filter.push(t);
                }
            } else if !tag_filter.iter().any(|t: &String| t.eq_ignore_ascii_case(trimmed)) {
                tag_filter.push(trimmed.to_string());
            }
        }

        SearchFilters {
            type_filter: self.type_filter.as_db_type().map(ToString::to_string),
            tag_filter: (!tag_filter.is_empty()).then_some(tag_filter),
            tag_match_all: Some(self.tag_match_all),
            source_filter: (!source_filter.is_empty()).then_some(source_filter),
            type_tag_filter: (!type_tag_filter.is_empty()).then_some(type_tag_filter),
            date_range: self.date_range.map(|(start, end)| DateRange { start, end }),
            is_favorite: (surface == SurfaceMode::Collection).then_some(true),
            require_code_language: (self.type_filter == ContentTypeFilter::Code).then_some(true),
            regex_query: parsed.regex_query,
        }
    }

    pub fn record_recent_search(&mut self, query: &str) {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return;
        }
        let lower = trimmed.to_lowercase();
        if let Some(first) = self.recent_searches.first() {
            let first_lower = first.to_lowercase();
            // Backspace shrinking of the most recent query (e.g. "kubernetes" -> "kuber")
            // should not pollute recent search history.
            if first_lower.starts_with(&lower) && lower.len() < first_lower.len() {
                return;
            }
            if lower.starts_with(&first_lower) && lower.len() > first_lower.len() {
                self.recent_searches.remove(0);
            }
        }
        self.recent_searches
            .retain(|existing| !existing.eq_ignore_ascii_case(trimmed));
        self.recent_searches.insert(0, trimmed.to_string());
        if self.recent_searches.len() > MAX_RECENT_SEARCHES {
            self.recent_searches.truncate(MAX_RECENT_SEARCHES);
        }
    }

    pub fn clear_active_filters(&mut self) {
        self.input_query.clear();
        self.committed_query.clear();
        self.type_filter = ContentTypeFilter::All;
        self.source_app = None;
        self.selected_tags.clear();
        self.date_range = None;
        self.page_limit = DEFAULT_PAGE_SIZE;
    }
}

/// First card index of each timeline bucket in `History` mode (supports `Alt+1..4` instant jumps).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimelineGroupOffsets {
    pub today: Option<usize>,
    pub yesterday: Option<usize>,
    pub last_7_days: Option<usize>,
    pub older: Option<usize>,
}

impl TimelineGroupOffsets {
    pub fn index_for(&self, bucket: TimelineBucket) -> Option<usize> {
        match bucket {
            TimelineBucket::Today => self.today,
            TimelineBucket::Yesterday => self.yesterday,
            TimelineBucket::Last7Days => self.last_7_days,
            TimelineBucket::Older => self.older,
        }
    }
}

/// Pre-projected card view model ready for zero-logic rendering in GPUI / TUI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardViewModel {
    pub id: std::sync::Arc<str>,
    pub item_type: String,
    pub snippet: String,
    pub ai_title: Option<String>,
    pub char_count: usize,
    pub line_count: usize,
    pub time_label: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub timeline_bucket: TimelineBucket,
    pub timeline_tone: TimelineTone,
    pub source_app: String,
    pub window_title: String,
    pub tags: Vec<String>,
    pub user_note: Option<String>,
    pub code_language: Option<String>,
    /// Strictly maps to `Collection` (`is_favorite`).
    pub is_collection_favorite: bool,
    pub is_focused: bool,
    pub is_selected: bool,
    /// 1-based paste order badge when `PasteQueueMode` is `Fifo` or `Lifo`.
    pub queue_badge: Option<usize>,
    pub raw_image_path: Option<String>,
    pub thumbnail_path: Option<String>,
    pub image_ocr_preview: Option<String>,
    pub card_background: Option<String>,
    pub color_swatch: Option<ColorSwatch>,
    pub quick_entities: Vec<QuickEntity>,
    pub link_summary: Option<LinkSummary>,
    pub file_summary: Option<FileSummary>,
    #[serde(default)]
    pub has_rich_format: bool,
}

/// Hydrated detail preview for the focused card (used in `Normal` split-pane mode or hover preview).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewViewModel {
    pub id: String,
    pub item_type: String,
    pub body_text: String,
    pub char_count: usize,
    pub line_count: usize,
    pub is_render_truncated: bool,
    #[serde(skip)]
    pub file_entries: Vec<FileEntryPreview>,
    pub ocr_text: Option<String>,
    pub code_language: Option<String>,
    pub user_note: Option<String>,
    pub tags: Vec<String>,
    pub time_label: String,
    pub source_app: String,
    pub window_title: String,
    pub source_url: Option<String>,
    pub raw_image_path: Option<String>,
    pub thumbnail_path: Option<String>,
    #[serde(default)]
    pub image_meta: Option<ImageFileMeta>,
    pub color_swatch: Option<ColorSwatch>,
    #[serde(default)]
    pub url_detail: Option<UrlPreviewDetail>,
    #[serde(default)]
    pub timestamp_detail: Option<TimestampPreviewDetail>,
    pub quick_entities: Vec<QuickEntity>,
    pub available_transforms: Vec<TransformOption>,
    pub active_transform_id: Option<TransformRuleId>,
    pub transformed_preview_text: Option<String>,
    pub is_collection_favorite: bool,
    #[serde(default)]
    pub has_rich_format: bool,
}

/// Immutable, atomic UI snapshot projected by `QollectPresenter` and consumed via `Arc<ViewSnapshot>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewSnapshot {
    pub revision: u64,
    pub language: String,
    pub surface_mode: SurfaceMode,
    pub is_panel_visible: bool,
    pub active_filter: StreamFilterState,
    pub available_tags: Vec<String>,
    pub tag_facets: Vec<TagFacet>,
    pub cards: Vec<CardViewModel>,
    pub focused_index: Option<usize>,
    pub selected_ids: Vec<String>,
    pub queue_mode: PasteQueueMode,
    pub preview: Option<PreviewViewModel>,
    pub timeline_offsets: TimelineGroupOffsets,
    pub has_more: bool,
    pub scroll_to_top_seq: u64,
    pub today_count: usize,
    pub latest_capture_seq: u64,
    #[serde(default)]
    pub data_cleared_seq: u64,
    #[serde(default)]
    pub single_click_paste: bool,
    #[serde(default)]
    pub glass_opacity_pct: Option<u8>,
    #[serde(default = "default_ui_scale_pct")]
    pub ui_scale_pct: u8,
    pub last_error: Option<String>,
}

impl Default for ViewSnapshot {
    fn default() -> Self {
        Self {
            revision: 0,
            language: "zh-CN".to_string(),
            surface_mode: SurfaceMode::History,
            is_panel_visible: false,
            active_filter: StreamFilterState::default(),
            available_tags: Vec::new(),
            tag_facets: Vec::new(),
            cards: Vec::new(),
            focused_index: None,
            selected_ids: Vec::new(),
            queue_mode: PasteQueueMode::Off,
            preview: None,
            timeline_offsets: TimelineGroupOffsets::default(),
            has_more: false,
            scroll_to_top_seq: 0,
            today_count: 0,
            latest_capture_seq: 0,
            data_cleared_seq: 0,
            single_click_paste: false,
            glass_opacity_pct: None,
            ui_scale_pct: DEFAULT_UI_SCALE_PCT,
            last_error: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_inline_app_type_tag_and_regex_operators_safely() {
        let parsed = parse_inline_search_query_with_known_tags(
            "app:chrome type:img #work /v\\d+\\.\\d+/i release",
            &[],
        );
        assert_eq!(parsed.source_apps, vec!["chrome"]);
        assert_eq!(parsed.type_tags, vec!["image"]);
        assert_eq!(parsed.tags, vec!["work"]);
        assert_eq!(parsed.regex_query.as_deref(), Some(r"/v\d+\.\d+/i"));
        assert_eq!(parsed.text_query, "release");

        // Multi-word regex with spaces works; URLs, file paths, hex colors, and unclosed `/` stay literal text.
        let spaced = parse_inline_search_query_with_known_tags("/error code \\d+/ app:Code", &[]);
        assert_eq!(spaced.regex_query.as_deref(), Some(r"/error code \d+/"));
        assert_eq!(spaced.source_apps, vec!["Code"]);
        assert_eq!(spaced.text_query, "");

        let literal_url = parse_inline_search_query_with_known_tags(
            "https://example.com/a/b/ /usr/local/bin #34C759 /unclosed",
            &[],
        );
        assert_eq!(literal_url.regex_query, None);
        assert!(literal_url.tags.is_empty());
        assert_eq!(
            literal_url.text_query,
            "https://example.com/a/b/ /usr/local/bin #34C759 /unclosed"
        );
    }

    #[test]
    fn stream_filter_maps_inline_operators_to_core_search_filters() {
        let mut filter = StreamFilterState::default();
        filter.committed_query = format!(
            "{}WeChat {}{} /1[3-9]\\d{{9}}/ invoice",
            crate::i18n::patterns::FILTER_PREFIX_APP_CJK,
            crate::i18n::patterns::FILTER_PREFIX_TYPE_CJK,
            crate::i18n::patterns::FILTER_TYPE_LINK_CJK
        );
        let core = filter.to_core_search_filters(SurfaceMode::History);
        assert_eq!(core.source_filter, Some(vec!["WeChat".to_string()]));
        assert_eq!(core.type_tag_filter, Some(vec!["link".to_string()]));
        assert_eq!(core.regex_query.as_deref(), Some(r"/1[3-9]\d{9}/"));
        assert_eq!(filter.effective_text_query(), "invoice");
    }
}
