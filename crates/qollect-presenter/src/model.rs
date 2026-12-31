use qollect_core::core::models::{DateRange, SearchFilters, TagFacet};
use serde::{Deserialize, Serialize};

use qollect_core::core::safe_open::FileEntryPreview;

use crate::format::{
    ColorSwatch, FileSummary, LinkSummary, QuickEntity, TimelineBucket, TimelineTone,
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
    pub density: WindowDensity,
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
    pub last_hud_x: Option<i32>,
    #[serde(default)]
    pub last_hud_y: Option<i32>,
    #[serde(default)]
    pub tray_pin_hint_dismissed: bool,
}

impl Default for UiLayoutPrefs {
    fn default() -> Self {
        Self {
            density: WindowDensity::Normal,
            normal_width: None,
            normal_height: None,
            recent_searches: Vec::new(),
            collection_recent_searches: Vec::new(),
            quick_note_draft: String::new(),
            quick_note_bg: None,
            glass_opacity: None,
            last_hud_x: None,
            last_hud_y: None,
            tray_pin_hint_dismissed: false,
        }
    }
}

pub const UI_PREFS_CONFIG_KEY: &str = "ui_prefs";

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

/// Window layout density (`420x540` Normal HUD vs `300x390` Mini compact HUD).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum WindowDensity {
    #[default]
    Normal,
    Mini,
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
        parse_inline_tag_query(self.committed_query.trim()).1
    }

    pub fn effective_text_query_with_known_tags(&self, known_tags: &[String]) -> String {
        parse_inline_tag_query_with_known_tags(self.committed_query.trim(), known_tags).1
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

        let (inline_tags, _) =
            parse_inline_tag_query_with_known_tags(self.committed_query.trim(), known_tags);
        for raw_tag in self.selected_tags.iter().chain(inline_tags.iter()) {
            let trimmed = raw_tag.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some(src) = trimmed
                .strip_prefix("Source:")
                .or_else(|| trimmed.strip_prefix(crate::i18n::patterns::FILTER_PREFIX_SOURCE_CJK))
            {
                let s = src.trim();
                if !s.is_empty() {
                    source_filter.push(s.to_string());
                }
            } else if let Some(tp) = trimmed
                .strip_prefix("Type:")
                .or_else(|| trimmed.strip_prefix(crate::i18n::patterns::FILTER_PREFIX_TYPE_CJK))
            {
                let t = tp.trim().to_lowercase();
                if !t.is_empty() {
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
    pub color_swatch: Option<ColorSwatch>,
    pub quick_entities: Vec<QuickEntity>,
    pub available_transforms: Vec<TransformOption>,
    pub active_transform_id: Option<TransformRuleId>,
    pub transformed_preview_text: Option<String>,
    pub is_collection_favorite: bool,
}

/// Immutable, atomic UI snapshot projected by `QollectPresenter` and consumed via `Arc<ViewSnapshot>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewSnapshot {
    pub revision: u64,
    pub language: String,
    pub surface_mode: SurfaceMode,
    pub density: WindowDensity,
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
    pub last_error: Option<String>,
}

impl Default for ViewSnapshot {
    fn default() -> Self {
        Self {
            revision: 0,
            language: "zh-CN".to_string(),
            surface_mode: SurfaceMode::History,
            density: WindowDensity::Normal,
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
            last_error: None,
        }
    }
}
