//! Stream query loading, selection reconciliation, clipboard write, and preview hydration.

use std::sync::Arc;

use qollect_core::core::models::ClipboardItem;
use qollect_core::core::safe_open::{inspect_file_entries, probe_image_file_meta};

use crate::error::{PresenterError, PresenterResult};
use crate::model::{PasteQueueMode, PreviewViewModel, SurfaceMode, MAX_PAGE_LIMIT};

use super::projection::{extract_image_paths, project_preview_model};
use super::{PresenterState, QollectPresenter};

impl QollectPresenter {
    pub(super) async fn switch_surface_mode(
        &self,
        state: &mut PresenterState,
        target: SurfaceMode,
    ) -> PresenterResult<()> {
        state.surface_mode = target;
        state.selected_ids.clear();
        state.selection_anchor_id = None;
        state.queue_mode = PasteQueueMode::Off;
        state.session_unfavorited_ids.clear();
        state.focused_index = None;
        state.cached_full_focused = None;
        self.reload_stream_into_state(state, false).await
    }

    pub(super) async fn reload_stream_into_state(
        &self,
        state: &mut PresenterState,
        preserve_focus_id: bool,
    ) -> PresenterResult<()> {
        self.reload_stream_into_state_inner(state, preserve_focus_id, None, false)
            .await
    }

    pub(super) async fn reload_stream_into_state_inner(
        &self,
        state: &mut PresenterState,
        preserve_focus_id: bool,
        limit_override: Option<usize>,
        skip_tag_facets: bool,
    ) -> PresenterResult<()> {
        let prev_focused_id = if preserve_focus_id {
            state
                .focused_index
                .and_then(|idx| state.raw_items.get(idx))
                .map(|item| item.id.clone())
        } else {
            None
        };

        let surface = state.surface_mode;
        let filter = state.active_filter().clone();
        let limit = limit_override
            .unwrap_or(filter.page_limit)
            .clamp(1, MAX_PAGE_LIMIT);

        if !skip_tag_facets && (state.tag_facets_dirty || state.tag_facets_surface != Some(surface)) {
            let tag_facets = self
                .manager
                .get_tag_facets(120, surface == SurfaceMode::Collection)
                .await
                .unwrap_or_default();
            state.available_tags = tag_facets.iter().map(|f| f.tag.clone()).collect();
            state.tag_facets = tag_facets;
            state.tag_facets_dirty = false;
            state.tag_facets_surface = Some(surface);
        }

        let text_query = filter.effective_text_query_with_known_tags(&state.available_tags);
        let mut fetched = match surface {
            SurfaceMode::History => {
                if filter.has_committed_user_filters() {
                    let core_filters = filter.to_core_search_filters_with_known_tags(
                        SurfaceMode::History,
                        &state.available_tags,
                    );
                    self.manager
                        .search_items_with_filters_ui(&text_query, core_filters, limit + 1)
                        .await
                        .map_err(PresenterError::storage)?
                } else {
                    self.manager
                        .get_recent_light((limit + 1) as i32)
                        .await
                        .map_err(PresenterError::storage)?
                }
            }
            SurfaceMode::Collection => {
                if filter.has_committed_user_filters() {
                    let core_filters = filter.to_core_search_filters_with_known_tags(
                        SurfaceMode::Collection,
                        &state.available_tags,
                    );
                    self.manager
                        .search_items_with_filters_ui(&text_query, core_filters, limit + 1)
                        .await
                        .map_err(PresenterError::storage)?
                } else {
                    self.manager
                        .get_collection_favorite_items()
                        .await
                        .map_err(PresenterError::storage)?
                }
            }
        };

        // Keep session-unfavorited cards in place during the current Collection view session
        // so accidental star clicks can be undone with a single click.
        if surface == SurfaceMode::Collection
            && !filter.has_committed_user_filters()
            && !state.session_unfavorited_ids.is_empty()
        {
            let mut ordered = state.session_unfavorited_ids.clone();
            ordered.sort_by_key(|(_, orig_idx)| *orig_idx);
            let mut still_valid = Vec::new();
            for (unfav_id, orig_idx) in ordered {
                if fetched.iter().any(|it| it.id == unfav_id) {
                    continue;
                }
                if let Ok(Some(item)) = self.manager.get_item_by_id(&unfav_id).await {
                    let pos = orig_idx.min(fetched.len());
                    fetched.insert(pos, item);
                    still_valid.push((unfav_id, orig_idx));
                }
            }
            state.session_unfavorited_ids = still_valid;
        }

        let has_more = fetched.len() > limit;
        if fetched.len() > limit {
            fetched.truncate(limit);
        }

        // Preserve cross-search / cross-page selections as long as the item still exists
        // in storage (pruning only deleted items or unfavorited items on Collection surface).
        if !state.selected_ids.is_empty() {
            let mut surviving = Vec::with_capacity(state.selected_ids.len());
            for sel_id in &state.selected_ids {
                if fetched.iter().any(|item| &item.id == sel_id) {
                    surviving.push(sel_id.clone());
                } else if let Ok(Some(item)) = self.manager.get_item_by_id(sel_id).await {
                    if surface != SurfaceMode::Collection || item.is_favorite {
                        surviving.push(sel_id.clone());
                    }
                }
            }
            state.selected_ids = surviving;
            if state.selected_ids.is_empty() {
                state.selection_anchor_id = None;
                state.queue_mode = PasteQueueMode::Off;
            }
        }

        state.focused_index = if fetched.is_empty() {
            None
        } else if let Some(prev_id) = prev_focused_id {
            fetched
                .iter()
                .position(|item| item.id == prev_id)
                .or_else(|| Some(0))
        } else {
            Some(0)
        };

        state.raw_items = fetched;
        state.has_more = has_more;
        state.today_count = self.manager.count_today_items().await;
        Ok(())
    }

    pub(super) async fn resolve_full_item_by_id(
        &self,
        state: &PresenterState,
        item_id: &str,
    ) -> PresenterResult<ClipboardItem> {
        if let Some(ref cached) = state.cached_full_focused {
            if cached.id == item_id && !cached.content_truncated && !cached.ocr_truncated {
                return Ok(cached.clone());
            }
        }
        if let Some(existing) = state.raw_items.iter().find(|i| i.id == item_id) {
            if !existing.content_truncated && !existing.ocr_truncated {
                return Ok(existing.clone());
            }
        }
        self.manager
            .get_item_by_id(item_id)
            .await
            .map_err(PresenterError::storage)?
            .ok_or_else(|| PresenterError::NotFound {
                item_id: item_id.to_string(),
            })
    }

    pub(super) async fn write_item_to_clipboard(
        &self,
        item: &ClipboardItem,
        plain_text_only: bool,
        skip_touch: bool,
    ) -> PresenterResult<()> {
        if plain_text_only && item.type_ != "image" && item.type_ != "file" {
            let text = item
                .content
                .as_deref()
                .or(item.ocr_text.as_deref())
                .unwrap_or_default();
            self.manager
                .copy_plain_text(text)
                .await
                .map_err(PresenterError::clipboard)?;
            if !skip_touch {
                let manager = Arc::clone(&self.manager);
                let item_id = item.id.clone();
                tokio::spawn(async move {
                    let _ = manager.touch(&item_id).await;
                });
            }
            Ok(())
        } else {
            self.manager
                .copy_to_clipboard_ext(item, skip_touch)
                .await
                .map_err(PresenterError::clipboard)
        }
    }

    pub(super) async fn hydrate_preview(
        &self,
        state: &mut PresenterState,
    ) -> Option<PreviewViewModel> {
        if !state.is_panel_visible {
            return None;
        }
        let idx = state.focused_index?;
        let light_item = state.raw_items.get(idx)?.clone();

        let full_item = if light_item.content_truncated || light_item.ocr_truncated {
            let reuse_cache = state
                .cached_full_focused
                .as_ref()
                .map(|c| c.id == light_item.id && c.updated_at == light_item.updated_at)
                .unwrap_or(false);
            if reuse_cache {
                state
                    .cached_full_focused
                    .clone()
                    .unwrap_or_else(|| light_item.clone())
            } else if !state.preview_open {
                light_item
            } else if let Ok(Some(loaded)) = self.manager.get_item_by_id(&light_item.id).await {
                state.cached_full_focused = Some(loaded.clone());
                loaded
            } else {
                light_item
            }
        } else {
            light_item
        };

        let file_entries = if full_item.type_ == "file" {
            let cache_hit = state
                .cached_file_entries
                .as_ref()
                .is_some_and(|(id, _)| id == &full_item.id);
            if cache_hit {
                state
                    .cached_file_entries
                    .as_ref()
                    .map(|(_, entries)| entries.clone())
                    .unwrap_or_default()
            } else if !state.preview_open {
                Vec::new()
            } else {
                let raw_paths = full_item.content.clone().unwrap_or_default();
                let entries = tokio::task::spawn_blocking(move || inspect_file_entries(&raw_paths))
                    .await
                    .unwrap_or_default();
                state.cached_file_entries = Some((full_item.id.clone(), entries.clone()));
                entries
            }
        } else {
            Vec::new()
        };

        let image_meta = if full_item.type_ == "image" {
            let cache_hit = state
                .cached_image_meta
                .as_ref()
                .is_some_and(|(id, _)| id == &full_item.id);
            if cache_hit {
                state
                    .cached_image_meta
                    .as_ref()
                    .and_then(|(_, meta)| meta.clone())
            } else if !state.preview_open {
                None
            } else {
                let (raw_img, thumb_img) =
                    extract_image_paths(full_item.image_paths.as_deref(), self.manager.image_dir());
                let target = raw_img.or(thumb_img);
                let probed = match target {
                    Some(path) => tokio::task::spawn_blocking(move || probe_image_file_meta(&path))
                        .await
                        .ok()
                        .flatten(),
                    None => None,
                };
                state.cached_image_meta = Some((full_item.id.clone(), probed.clone()));
                probed
            }
        } else {
            None
        };

        let active_transform_for_item = state
            .active_preview_transform
            .as_ref()
            .and_then(|(id, rule)| (id == &full_item.id).then_some(*rule));
        let now_secs = (self.now_fn)();

        Some(project_preview_model(
            &full_item,
            self.manager.image_dir(),
            &state.language,
            now_secs,
            active_transform_for_item,
            file_entries,
            image_meta,
        ))
    }
}
