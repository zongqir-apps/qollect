use std::path::Path;
use std::sync::Arc;

use qollect_core::core::models::ClipboardItem;
use qollect_core::core::safe_open::{FileEntryPreview, ImageFileMeta};

use crate::format::{
    build_card_snippet, classify_timeline_bucket, classify_timeline_tone, extract_quick_entities,
    format_card_time, format_exact_local_time, parse_color_swatch, parse_file_summary,
    parse_link_summary, parse_timestamp_preview_detail, parse_url_preview_detail,
    truncate_for_preview_render, TimelineBucket, CARD_SNIPPET_MAX_CHARS,
};
use crate::i18n::Locale;
use crate::model::{
    CardViewModel, PasteQueueMode, PreviewViewModel, SurfaceMode, TimelineGroupOffsets,
    ViewSnapshot,
};
use crate::transforms::{
    apply_transform, resolve_matching_transforms, TransformContext, TransformRuleId,
};

use super::{PresenterState, QollectPresenter};

impl QollectPresenter {
    pub(super) async fn publish_snapshot(&self, state: &mut PresenterState) {
        let now_secs = (self.now_fn)();
        let preview = self.hydrate_preview(state).await;
        let image_dir = self.manager.image_dir();

        let timeline_offsets = if state.surface_mode == SurfaceMode::History {
            compute_timeline_offsets(&state.raw_items, now_secs)
        } else {
            TimelineGroupOffsets::default()
        };

        let total_selected = state.selected_ids.len();
        let cards: Vec<CardViewModel> = state
            .raw_items
            .iter()
            .enumerate()
            .map(|(idx, item)| {
                let selection_pos = state.selected_ids.iter().position(|id| id == &item.id);
                let queue_badge = match (state.queue_mode, selection_pos) {
                    (PasteQueueMode::Fifo, Some(pos)) => Some(pos + 1),
                    (PasteQueueMode::Lifo, Some(pos)) => Some(total_selected - pos),
                    _ => None,
                };

                project_card_model(
                    item,
                    idx,
                    state.focused_index == Some(idx),
                    selection_pos.is_some(),
                    queue_badge,
                    now_secs,
                    &state.language,
                    image_dir,
                )
            })
            .collect();

        state.revision = state.revision.wrapping_add(1);
        let snapshot = Arc::new(ViewSnapshot {
            revision: state.revision,
            language: state.language.clone(),
            surface_mode: state.surface_mode,
            is_panel_visible: state.is_panel_visible,
            active_filter: state.active_filter().clone(),
            available_tags: state.available_tags.clone(),
            tag_facets: state.tag_facets.clone(),
            cards,
            focused_index: state.focused_index,
            selected_ids: state.selected_ids.clone(),
            queue_mode: state.queue_mode,
            preview,
            timeline_offsets,
            has_more: state.has_more,
            scroll_to_top_seq: state.scroll_to_top_seq,
            today_count: state.today_count,
            latest_capture_seq: state.latest_capture_seq,
            data_cleared_seq: state.data_cleared_seq,
            single_click_paste: state.single_click_paste,
            glass_opacity_pct: state.glass_opacity_pct,
            ui_scale_pct: state.ui_scale_pct,
            last_error: state.last_error.clone(),
        });

        let _ = self.snapshot_tx.send_replace(snapshot);
    }

    /// Lightweight focus-change publish: flips `is_focused` across existing cards without
    /// rebuilding strings, timeline offsets, or running heavy preview I/O when drawer is closed.
    pub(super) async fn publish_focus_only_snapshot(&self, state: &mut PresenterState) {
        let prev = self.snapshot_tx.borrow().clone();
        if prev.revision != state.revision
            || prev.cards.len() != state.raw_items.len()
            || prev.is_panel_visible != state.is_panel_visible
            || prev.surface_mode != state.surface_mode
        {
            self.publish_snapshot(state).await;
            return;
        }
        let preview = self.hydrate_preview(state).await;
        let mut cards = prev.cards.clone();
        for (idx, card) in cards.iter_mut().enumerate() {
            card.is_focused = state.focused_index == Some(idx);
        }
        state.revision = state.revision.wrapping_add(1);
        let snapshot = Arc::new(ViewSnapshot {
            revision: state.revision,
            language: prev.language.clone(),
            surface_mode: prev.surface_mode,
            is_panel_visible: prev.is_panel_visible,
            active_filter: prev.active_filter.clone(),
            available_tags: prev.available_tags.clone(),
            tag_facets: prev.tag_facets.clone(),
            cards,
            focused_index: state.focused_index,
            selected_ids: prev.selected_ids.clone(),
            queue_mode: prev.queue_mode,
            preview,
            timeline_offsets: prev.timeline_offsets.clone(),
            has_more: prev.has_more,
            scroll_to_top_seq: prev.scroll_to_top_seq,
            today_count: prev.today_count,
            latest_capture_seq: prev.latest_capture_seq,
            data_cleared_seq: state.data_cleared_seq,
            single_click_paste: state.single_click_paste,
            glass_opacity_pct: state.glass_opacity_pct,
            ui_scale_pct: state.ui_scale_pct,
            last_error: state.last_error.clone(),
        });
        let _ = self.snapshot_tx.send_replace(snapshot);
    }
}

pub(super) fn resolve_action_target_id(state: &PresenterState, explicit_id: Option<String>) -> Option<String> {
    if let Some(id) = explicit_id {
        if !id.trim().is_empty() {
            return Some(id);
        }
    }
    state
        .focused_index
        .and_then(|idx| state.raw_items.get(idx))
        .map(|item| item.id.clone())
}

pub(super) fn resolve_action_target_id_with_top_fallback(state: &PresenterState) -> Option<String> {
    resolve_action_target_id(state, None)
        .or_else(|| state.raw_items.first().map(|item| item.id.clone()))
}

pub(super) fn effective_item_timestamp(item: &ClipboardItem) -> i64 {
    if item.updated_at > 0 {
        item.updated_at
    } else {
        item.created_at
    }
}

pub(super) fn compute_timeline_offsets(items: &[ClipboardItem], now_secs: i64) -> TimelineGroupOffsets {
    let mut offsets = TimelineGroupOffsets::default();
    for (idx, item) in items.iter().enumerate() {
        match classify_timeline_bucket(effective_item_timestamp(item), now_secs) {
            TimelineBucket::Today => {
                if offsets.today.is_none() {
                    offsets.today = Some(idx);
                }
            }
            TimelineBucket::Yesterday => {
                if offsets.yesterday.is_none() {
                    offsets.yesterday = Some(idx);
                }
            }
            TimelineBucket::Last7Days => {
                if offsets.last_7_days.is_none() {
                    offsets.last_7_days = Some(idx);
                }
            }
            TimelineBucket::Older => {
                if offsets.older.is_none() {
                    offsets.older = Some(idx);
                }
            }
        }
    }
    offsets
}

pub(super) fn normalize_card_bg_id(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "sand" | "amber" => Some("sand"),
        "mint" => Some("mint"),
        "sky" => Some("sky"),
        "rose" => Some("rose"),
        "violet" => Some("violet"),
        _ => None,
    }
}

pub(super) fn with_card_background_in_metadata(metadata_json: Option<&str>, bg_id: &str) -> String {
    let mut map = metadata_json
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();

    if let Some(normalized) = normalize_card_bg_id(bg_id) {
        map.insert(
            "card_bg".to_string(),
            serde_json::Value::String(normalized.to_string()),
        );
    } else {
        map.remove("card_bg");
    }

    serde_json::Value::Object(map).to_string()
}

#[derive(Default)]
struct ExtractedMetadata {
    source_app: String,
    window_title: String,
    source_url: Option<String>,
    ai_title: Option<String>,
    card_background: Option<String>,
    has_rich_format: bool,
}

fn extract_metadata_fields(metadata_json: Option<&str>) -> ExtractedMetadata {
    let Some(raw) = metadata_json else {
        return ExtractedMetadata::default();
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) else {
        return ExtractedMetadata::default();
    };
    let source_app = val
        .get("source_app")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let window_title = val
        .get("window_title")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let source_url = val
        .get("source_url")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(ToString::to_string);
    let ai_title = val
        .pointer("/naming/title")
        .or_else(|| val.get("ai_title"))
        .or_else(|| val.pointer("/link_preview/title"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let card_background = val
        .get("card_bg")
        .and_then(|v| v.as_str())
        .and_then(normalize_card_bg_id)
        .map(ToString::to_string);
    let has_rich_format = val
        .get("has_rich_format")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    ExtractedMetadata {
        source_app,
        window_title,
        source_url,
        ai_title,
        card_background,
        has_rich_format,
    }
}

fn resolve_managed_image_path(raw_path: &str, image_dir: &Path) -> Option<String> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let candidate = Path::new(trimmed);
    if candidate.is_absolute() {
        Some(trimmed.to_string())
    } else {
        Some(image_dir.join(candidate).to_string_lossy().to_string())
    }
}

pub(super) fn extract_image_paths(
    image_paths_raw: Option<&str>,
    image_dir: &Path,
) -> (Option<String>, Option<String>) {
    let Some(raw_str) = image_paths_raw else {
        return (None, None);
    };
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(raw_str) {
        let original = val
            .get("original")
            .or_else(|| val.get("raw"))
            .and_then(|v| v.as_str())
            .and_then(|p| resolve_managed_image_path(p, image_dir));
        let thumbnail = val
            .get("thumbnail")
            .or_else(|| val.get("thumb"))
            .and_then(|v| v.as_str())
            .and_then(|p| resolve_managed_image_path(p, image_dir))
            .or_else(|| original.clone());
        (original, thumbnail)
    } else {
        let resolved = resolve_managed_image_path(raw_str, image_dir);
        (resolved.clone(), resolved)
    }
}

#[allow(clippy::too_many_arguments)]
fn project_card_model(
    item: &ClipboardItem,
    _idx: usize,
    is_focused: bool,
    is_selected: bool,
    queue_badge: Option<usize>,
    now_secs: i64,
    language: &str,
    image_dir: &Path,
) -> CardViewModel {
    let raw_text = item.content.as_deref().unwrap_or_default();
    let is_image = item.type_ == "image";

    let char_count = raw_text.chars().count();
    let line_count = if raw_text.is_empty() {
        0
    } else {
        raw_text.lines().count().max(1)
    };

    let ts = effective_item_timestamp(item);
    let ExtractedMetadata {
        source_app,
        window_title,
        source_url: _source_url,
        ai_title,
        card_background,
        has_rich_format,
    } = extract_metadata_fields(item.metadata.as_deref());
    let has_rich_format = has_rich_format && item.type_ != "image" && item.type_ != "file";
    let (raw_image_path, thumbnail_path) =
        extract_image_paths(item.image_paths.as_deref(), image_dir);

    let color_swatch = if item.type_ == "text" {
        parse_color_swatch(raw_text)
    } else {
        None
    };

    // Match legacy `CompactCard.jsx` (`fallbackToOcrText: false`):
    // History image rows render a clean full-width image banner without OCR text clutter.
    let snippet = if is_image {
        String::new()
    } else {
        build_card_snippet(raw_text, CARD_SNIPPET_MAX_CHARS)
    };
    let image_ocr_preview = if is_image {
        item.ocr_text
            .as_deref()
            .map(|s| build_card_snippet(s, 140))
            .filter(|s| !s.is_empty())
    } else {
        None
    };

    let quick_entities = if item.type_ == "text" {
        extract_quick_entities(raw_text)
    } else {
        Vec::new()
    };

    let link_summary = if item.type_ == "link" {
        parse_link_summary(raw_text)
    } else {
        None
    };

    let file_summary = if item.type_ == "file" {
        parse_file_summary(raw_text)
    } else {
        None
    };

    CardViewModel {
        id: Arc::<str>::from(item.id.as_str()),
        item_type: item.type_.clone(),
        snippet,
        ai_title,
        char_count,
        line_count,
        time_label: format_card_time(ts, now_secs, language),
        created_at: item.created_at,
        updated_at: item.updated_at,
        timeline_bucket: classify_timeline_bucket(ts, now_secs),
        timeline_tone: classify_timeline_tone(ts, now_secs),
        source_app,
        window_title,
        tags: item.get_tags(),
        user_note: item.user_note.clone(),
        code_language: normalize_display_code_language(item.code_language.as_deref()),
        is_collection_favorite: item.is_favorite,
        is_focused,
        is_selected,
        queue_badge,
        raw_image_path,
        thumbnail_path,
        image_ocr_preview,
        card_background,
        color_swatch,
        quick_entities,
        link_summary,
        file_summary,
        has_rich_format,
    }
}

pub(super) fn project_preview_model(
    item: &ClipboardItem,
    image_dir: &Path,
    language: &str,
    now_secs: i64,
    requested_transform: Option<TransformRuleId>,
    file_entries: Vec<FileEntryPreview>,
    probed_image_meta: Option<ImageFileMeta>,
) -> PreviewViewModel {
    let raw_body = item.content.as_deref().unwrap_or_default();
    let (body_text, is_render_truncated) = truncate_for_preview_render(raw_body);
    let (char_count, line_count) = if item.type_ == "image" || raw_body.is_empty() {
        (0, 0)
    } else {
        (raw_body.chars().count(), raw_body.lines().count().max(1))
    };
    let ExtractedMetadata {
        source_app,
        window_title,
        source_url,
        ai_title: _ai_title,
        card_background: _card_bg,
        has_rich_format,
    } = extract_metadata_fields(item.metadata.as_deref());
    let has_rich_format = has_rich_format && item.type_ != "image" && item.type_ != "file";
    let (raw_image_path, thumbnail_path) =
        extract_image_paths(item.image_paths.as_deref(), image_dir);

    let image_meta = probed_image_meta.or_else(|| {
        (item.type_ == "file" && file_entries.len() == 1)
            .then(|| file_entries[0].image_meta.clone())
            .flatten()
    });
    let color_swatch = if item.type_ == "text" {
        parse_color_swatch(raw_body)
    } else {
        None
    };
    let url_detail = if item.type_ == "link" {
        parse_url_preview_detail(raw_body, &window_title)
    } else {
        None
    };
    let timestamp_detail = if item.type_ == "text" && color_swatch.is_none() {
        parse_timestamp_preview_detail(raw_body, now_secs, Locale::from_tag(language))
    } else {
        None
    };
    let entity_source = if item.type_ == "image" {
        item.ocr_text.as_deref().unwrap_or_default()
    } else {
        raw_body
    };
    let quick_entities = match item.type_.as_str() {
        "image" => extract_quick_entities(entity_source),
        "text" => {
            let trimmed = entity_source.trim();
            extract_quick_entities(entity_source)
                .into_iter()
                .filter(|e| e.value != trimmed)
                .collect()
        }
        _ => Vec::new(),
    };

    let display_code_language = normalize_display_code_language(item.code_language.as_deref());
    let transform_ctx = TransformContext::new(language, display_code_language.as_deref(), now_secs);
    let available_transforms = if item.type_ == "file" {
        Vec::new()
    } else {
        resolve_matching_transforms(entity_source, &transform_ctx)
    };
    let active_transform_id = requested_transform
        .filter(|req| available_transforms.iter().any(|opt| opt.id == *req));
    let transformed_preview_text = active_transform_id.and_then(|rule_id| {
        let full_out = apply_transform(rule_id, entity_source, &transform_ctx)?;
        let (preview_out, _) = truncate_for_preview_render(&full_out);
        Some(preview_out)
    });

    PreviewViewModel {
        id: item.id.clone(),
        item_type: item.type_.clone(),
        body_text,
        char_count,
        line_count,
        is_render_truncated,
        file_entries,
        ocr_text: item.ocr_text.clone(),
        code_language: display_code_language,
        user_note: item.user_note.clone(),
        tags: item.get_tags(),
        time_label: format_exact_local_time(effective_item_timestamp(item)),
        source_app,
        window_title,
        source_url,
        raw_image_path,
        thumbnail_path,
        image_meta,
        color_swatch,
        url_detail,
        timestamp_detail,
        quick_entities,
        available_transforms,
        active_transform_id,
        transformed_preview_text,
        is_collection_favorite: item.is_favorite,
        has_rich_format,
    }
}

/// Strip non-code placeholder language labels (`plaintext`/`plain`/`text`/`txt`) so ordinary
/// prose never renders with a `{}` code badge or noisy `PLAINTEXT` pill.
pub(super) fn normalize_display_code_language(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if matches!(lower.as_str(), "plaintext" | "plain" | "text" | "txt" | "none" | "null") {
        None
    } else {
        Some(trimmed.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::normalize_display_code_language;

    #[test]
    fn strips_plaintext_placeholders_while_preserving_real_code_languages() {
        for noise in ["", "  ", "plaintext", "PLAINTEXT", "plain", "text", "TXT", "none"] {
            assert_eq!(normalize_display_code_language(Some(noise)), None);
        }
        assert_eq!(normalize_display_code_language(None), None);
        assert_eq!(normalize_display_code_language(Some("rust")), Some("rust".to_string()));
        assert_eq!(normalize_display_code_language(Some(" json ")), Some("json".to_string()));
    }

    #[test]
    fn projects_has_rich_format_flag_for_text_only() {
        use super::{project_card_model, project_preview_model};
        use qollect_core::core::models::{ClipboardItem, WindowMetadata};
        use std::path::Path;

        let mut text_item = ClipboardItem::new_text(
            "Formatted table".to_string(),
            WindowMetadata {
                source_app: "EXCEL.EXE".to_string(),
                window_title: "Sheet1".to_string(),
                source_url: None,
                is_self: false,
            },
        );
        text_item.metadata = Some(r#"{"source_app":"EXCEL.EXE","has_rich_format":true}"#.to_string());

        let card = project_card_model(&text_item, 0, true, false, None, 1_700_000_000, "zh-CN", Path::new("."));
        assert!(card.has_rich_format);
        let preview = project_preview_model(&text_item, Path::new("."), "zh-CN", 1_700_000_000, None, vec![], None);
        assert!(preview.has_rich_format);

        let mut image_item = text_item.clone();
        image_item.type_ = "image".to_string();
        let img_card = project_card_model(&image_item, 0, false, false, None, 1_700_000_000, "zh-CN", Path::new("."));
        assert!(!img_card.has_rich_format);
    }
}
