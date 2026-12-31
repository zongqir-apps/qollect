use crate::actions::{PresenterAction, ShellEffect};
use crate::model::{SurfaceMode, DEFAULT_PAGE_SIZE, MAX_PAGE_LIMIT};

use super::projection::compute_timeline_offsets;
use super::{
    PresenterState, QollectPresenter, SEARCH_DEBOUNCE_DELAY_MS, reset_on_panel_hidden,
};

impl QollectPresenter {
    /// Visibility-aware startup initialization: loads 16 items and skips `get_tag_facets`
    /// when starting `--minimized`, and emits exactly one snapshot in both modes.
    pub(crate) async fn initialize_for_startup(
        &self,
        initial_visible: bool,
        cfg: &qollect_core::config::GeneralConfig,
    ) -> crate::error::PresenterResult<()> {
        let mut state = self.state.lock().await;
        let ui_prefs = self.load_ui_prefs_from_db().await;
        state.density = ui_prefs.density;
        state.glass_opacity_pct = ui_prefs
            .glass_opacity
            .map(|v| (v.clamp(0.40, 1.00) * 100.0).round() as u8);
        state.history_filter.recent_searches = ui_prefs.recent_searches;
        state.collection_filter.recent_searches = ui_prefs.collection_recent_searches;
        if !cfg.language.trim().is_empty() {
            state.language = cfg.language.clone();
        }
        state.auto_paste_enabled = cfg.auto_paste_on_double_click;
        state.single_click_paste = cfg.single_click_action == "paste";
        self.apply_hud_position_mode(&cfg.hud_position_mode);
        if let (Some(x), Some(y)) = (ui_prefs.last_hud_x, ui_prefs.last_hud_y) {
            self.system_port().record_last_hud_position(x, y);
        }
        if cfg.startup_favorites_view_enabled {
            state.surface_mode = SurfaceMode::Collection;
        }
        state.is_panel_visible = initial_visible;
        state.mark_tag_facets_dirty();
        if initial_visible {
            self.reload_stream_into_state(&mut state, true).await?;
            self.cancel_idle_memory_trim();
        } else {
            self.reload_stream_into_state_inner(
                &mut state,
                true,
                Some(super::HIDDEN_RETAINED_ITEMS),
                true,
            )
            .await?;
            state.truncated_on_hide = state.has_more;
            state.dirty_while_hidden = state.has_more;
        }
        self.publish_snapshot(&mut state).await;
        Ok(())
    }

    /// Lightweight sync after saving `GeneralConfig`: avoids full SQLite stream reload
    /// when only non-display toggles (e.g. noise filter, autostart, auto-paste) changed.
    pub(crate) async fn apply_general_config_update(
        &self,
        cfg: &qollect_core::config::GeneralConfig,
    ) {
        self.apply_hud_position_mode(&cfg.hud_position_mode);
        let mut state = self.state.lock().await;
        state.auto_paste_enabled = cfg.auto_paste_on_double_click;
        let next_single_paste = cfg.single_click_action == "paste";
        let mut should_publish = false;
        if state.single_click_paste != next_single_paste {
            state.single_click_paste = next_single_paste;
            should_publish = true;
        }
        let next_lang = cfg.language.trim();
        if !next_lang.is_empty() && next_lang != state.language {
            state.language = next_lang.to_string();
            should_publish = true;
        }
        if should_publish {
            self.publish_snapshot(&mut state).await;
        }
    }

    pub(super) async fn dispatch_filter_action(
        &self,
        state: &mut PresenterState,
        effects: &mut Vec<ShellEffect>,
        action: PresenterAction,
    ) -> crate::error::PresenterResult<()> {
        match action {
            PresenterAction::Initialize => {
                let ui_prefs = self.load_ui_prefs_from_db().await;
                state.density = ui_prefs.density;
                state.glass_opacity_pct = ui_prefs
                    .glass_opacity
                    .map(|v| (v.clamp(0.40, 1.00) * 100.0).round() as u8);
                state.history_filter.recent_searches = ui_prefs.recent_searches;
                state.collection_filter.recent_searches = ui_prefs.collection_recent_searches;
                if let Ok(Some(cfg)) = self.manager.config_repo().load_general_config().await {
                    if !cfg.language.trim().is_empty() {
                        state.language = cfg.language;
                    }
                    state.auto_paste_enabled = cfg.auto_paste_on_double_click;
                    state.single_click_paste = cfg.single_click_action == "paste";
                    self.apply_hud_position_mode(&cfg.hud_position_mode);
                    if let (Some(x), Some(y)) = (ui_prefs.last_hud_x, ui_prefs.last_hud_y) {
                        self.system_port().record_last_hud_position(x, y);
                    }
                    if cfg.startup_favorites_view_enabled {
                        state.surface_mode = SurfaceMode::Collection;
                    }
                }
                state.mark_tag_facets_dirty();
                self.reload_stream_into_state(state, true).await?;
                self.publish_snapshot(state).await;
            }

            PresenterAction::RefreshFromCore => {
                let prev_top_id = state.raw_items.first().map(|i| i.id.clone());
                let prev_today_count = state.today_count;
                let prev_focused_index = state.focused_index;
                if let Ok(Some(cfg)) = self.manager.config_repo().load_general_config().await {
                    if !cfg.language.trim().is_empty() {
                        state.language = cfg.language;
                    }
                    state.auto_paste_enabled = cfg.auto_paste_on_double_click;
                    state.single_click_paste = cfg.single_click_action == "paste";
                }
                state.mark_tag_facets_dirty();
                if !state.is_panel_visible {
                    self.reload_stream_into_state_inner(
                        state,
                        true,
                        Some(super::HIDDEN_RETAINED_ITEMS),
                        true,
                    )
                    .await?;
                    state.dirty_while_hidden = true;
                    state.truncated_on_hide = state.has_more;
                } else {
                    self.reload_stream_into_state(state, true).await?;
                }
                let next_top_id = state.raw_items.first().map(|i| i.id.clone());
                let user_reading_older =
                    state.is_panel_visible && (state.preview_open || prev_focused_index.is_some_and(|idx| idx > 0));
                if state.surface_mode == SurfaceMode::History
                    && !state.active_filter().has_committed_user_filters()
                    && next_top_id.is_some()
                    && next_top_id != prev_top_id
                    && state.today_count >= prev_today_count
                {
                    state.latest_capture_seq = state.latest_capture_seq.wrapping_add(1);
                    if user_reading_older && state.preview_open {
                        let locale = crate::i18n::Locale::from_tag(&state.language);
                        effects.push(ShellEffect::ToastFeedback {
                            message: crate::i18n::toasts::new_item_captured_while_previewing(locale),
                        });
                    }
                }
                if state.surface_mode == SurfaceMode::History
                    && !state.active_filter().has_committed_user_filters()
                    && state.selected_ids.is_empty()
                    && next_top_id.is_some()
                    && next_top_id != prev_top_id
                    && !user_reading_older
                {
                    state.focused_index = Some(0);
                    state.scroll_to_top_seq = state.scroll_to_top_seq.wrapping_add(1);
                    effects.push(ShellEffect::ScrollToCardIndex(0));
                }
                self.publish_snapshot(state).await;
            }

            PresenterAction::SetPanelVisible(visible) => {
                if visible {
                    state.is_panel_visible = true;
                    if state.dirty_while_hidden
                        || state.truncated_on_hide
                        || state.raw_items.is_empty()
                        || state.tag_facets_dirty
                    {
                        self.reload_stream_into_state(state, true).await?;
                        state.dirty_while_hidden = false;
                        state.truncated_on_hide = false;
                    }
                } else {
                    reset_on_panel_hidden(state);
                }
                self.publish_snapshot(state).await;
            }

            PresenterAction::SetPreviewOpen(open) => {
                if state.preview_open != open {
                    state.preview_open = open;
                    if open && state.is_panel_visible {
                        self.publish_focus_only_snapshot(state).await;
                    }
                }
            }

            PresenterAction::SetWindowDensity(density) => {
                if state.density != density {
                    state.density = density;
                    let (prefs_snap, seq) = self.mutate_ui_prefs(|prefs| {
                        prefs.density = density;
                    });
                    self.save_ui_prefs_now(&prefs_snap, seq).await;
                    self.publish_snapshot(state).await;
                }
            }

            PresenterAction::ToggleSurfaceMode => {
                let target = match state.surface_mode {
                    SurfaceMode::History => SurfaceMode::Collection,
                    SurfaceMode::Collection => SurfaceMode::History,
                };
                self.switch_surface_mode(state, target).await?;
                self.publish_snapshot(state).await;
            }

            PresenterAction::SetSurfaceMode(target) => {
                if state.surface_mode != target {
                    self.switch_surface_mode(state, target).await?;
                    self.publish_snapshot(state).await;
                }
            }

            PresenterAction::MoveFocusDown => {
                let total = state.raw_items.len();
                if total > 0 {
                    let next = match state.focused_index {
                        None => 0,
                        Some(curr) => (curr + 1).min(total - 1),
                    };
                    if state.focused_index != Some(next) {
                        state.focused_index = Some(next);
                        effects.push(ShellEffect::EnsureCardVisible(next));
                        self.publish_focus_only_snapshot(state).await;
                    }
                }
            }

            PresenterAction::MoveFocusUp => {
                let total = state.raw_items.len();
                if total > 0 {
                    let next = match state.focused_index {
                        None => total - 1,
                        Some(curr) => curr.saturating_sub(1),
                    };
                    if state.focused_index != Some(next) {
                        state.focused_index = Some(next);
                        effects.push(ShellEffect::EnsureCardVisible(next));
                        self.publish_focus_only_snapshot(state).await;
                    }
                }
            }

            PresenterAction::MoveFocusPageDown => {
                let total = state.raw_items.len();
                if total > 0 {
                    let next = match state.focused_index {
                        None => 0,
                        Some(curr) => curr.saturating_add(8).min(total - 1),
                    };
                    if state.focused_index != Some(next) {
                        state.focused_index = Some(next);
                        effects.push(ShellEffect::EnsureCardVisible(next));
                        self.publish_focus_only_snapshot(state).await;
                    }
                }
            }

            PresenterAction::MoveFocusPageUp => {
                let total = state.raw_items.len();
                if total > 0 {
                    let next = match state.focused_index {
                        None => 0,
                        Some(curr) => curr.saturating_sub(8),
                    };
                    if state.focused_index != Some(next) {
                        state.focused_index = Some(next);
                        effects.push(ShellEffect::EnsureCardVisible(next));
                        self.publish_focus_only_snapshot(state).await;
                    }
                }
            }

            PresenterAction::MoveFocusFirst => {
                if !state.raw_items.is_empty() && state.focused_index != Some(0) {
                    state.focused_index = Some(0);
                    effects.push(ShellEffect::ScrollToCardIndex(0));
                    self.publish_focus_only_snapshot(state).await;
                }
            }

            PresenterAction::MoveFocusLast => {
                let total = state.raw_items.len();
                if total > 0 {
                    let last = total - 1;
                    if state.focused_index != Some(last) {
                        state.focused_index = Some(last);
                        effects.push(ShellEffect::EnsureCardVisible(last));
                        self.publish_focus_only_snapshot(state).await;
                    }
                }
            }

            PresenterAction::FocusIndex(idx) => {
                if idx < state.raw_items.len() && state.focused_index != Some(idx) {
                    state.focused_index = Some(idx);
                    self.publish_focus_only_snapshot(state).await;
                }
            }

            PresenterAction::JumpToTimelineBucket(bucket) => {
                if state.surface_mode == SurfaceMode::History {
                    let now_secs = (self.now_fn)();
                    let mut offsets = compute_timeline_offsets(&state.raw_items, now_secs);
                    let mut expanded = false;
                    // Expand at most once (single bounded SQL read) so Alt+2..4 never loops under lock.
                    if offsets.index_for(bucket).is_none()
                        && state.has_more
                        && state.active_filter().page_limit < MAX_PAGE_LIMIT
                    {
                        let next_limit =
                            (state.active_filter().page_limit + DEFAULT_PAGE_SIZE * 4).min(MAX_PAGE_LIMIT);
                        state.active_filter_mut().page_limit = next_limit;
                        self.reload_stream_into_state(state, true).await?;
                        expanded = true;
                        offsets = compute_timeline_offsets(&state.raw_items, now_secs);
                    }
                    if let Some(target_idx) = offsets.index_for(bucket) {
                        state.focused_index = Some(target_idx);
                        effects.push(ShellEffect::ScrollToCardIndex(target_idx));
                        if expanded {
                            self.publish_snapshot(state).await;
                        } else {
                            self.publish_focus_only_snapshot(state).await;
                        }
                    } else {
                        let locale = crate::i18n::Locale::from_tag(&state.language);
                        let bucket_lbl = crate::i18n::time::timeline_bucket_label(locale, bucket);
                        effects.push(ShellEffect::ToastFeedback {
                            message: crate::i18n::toasts::timeline_bucket_empty(locale, bucket_lbl),
                        });
                        if expanded {
                            self.publish_snapshot(state).await;
                        }
                    }
                }
            }

            PresenterAction::FocusSearchInput => {
                effects.push(ShellEffect::FocusSearchInput);
            }

            PresenterAction::UpdateSearchInput(raw_input) => {
                state.search_seq = state.search_seq.wrapping_add(1);
                let seq = state.search_seq;
                state.active_filter_mut().input_query = raw_input;
                effects.push(ShellEffect::ScheduleSearchCommit {
                    seq,
                    delay_ms: SEARCH_DEBOUNCE_DELAY_MS,
                });
                self.publish_snapshot(state).await;
            }

            PresenterAction::CommitDebouncedSearch { seq } => {
                if seq == state.search_seq {
                    state.session_unfavorited_ids.clear();
                    let trimmed = state.active_filter().input_query.trim().to_string();
                    {
                        let filter = state.active_filter_mut();
                        filter.committed_query = trimmed.clone();
                        filter.page_limit = DEFAULT_PAGE_SIZE;
                    }
                    self.reload_stream_into_state(state, false).await?;
                    if trimmed.chars().count() >= 2 && !state.raw_items.is_empty() {
                        state.active_filter_mut().record_recent_search(&trimmed);
                        self.persist_recent_searches(
                            state.history_filter.recent_searches.clone(),
                            state.collection_filter.recent_searches.clone(),
                        );
                    }
                    self.publish_snapshot(state).await;
                }
            }

            PresenterAction::SearchImmediate(raw_query) => {
                state.search_seq = state.search_seq.wrapping_add(1);
                state.session_unfavorited_ids.clear();
                let trimmed = raw_query.trim().to_string();
                {
                    let filter = state.active_filter_mut();
                    filter.input_query = raw_query;
                    filter.committed_query = trimmed.clone();
                    filter.page_limit = DEFAULT_PAGE_SIZE;
                }
                self.reload_stream_into_state(state, false).await?;
                if trimmed.chars().count() >= 2 && !state.raw_items.is_empty() {
                    state.active_filter_mut().record_recent_search(&trimmed);
                    self.persist_recent_searches(
                        state.history_filter.recent_searches.clone(),
                        state.collection_filter.recent_searches.clone(),
                    );
                }
                self.publish_snapshot(state).await;
            }

            PresenterAction::RemoveRecentSearch(query) => {
                state
                    .active_filter_mut()
                    .recent_searches
                    .retain(|q| !q.eq_ignore_ascii_case(&query));
                self.persist_recent_searches(
                    state.history_filter.recent_searches.clone(),
                    state.collection_filter.recent_searches.clone(),
                );
                self.publish_snapshot(state).await;
            }

            PresenterAction::ClearRecentSearches => {
                state.active_filter_mut().recent_searches.clear();
                self.persist_recent_searches(
                    state.history_filter.recent_searches.clone(),
                    state.collection_filter.recent_searches.clone(),
                );
                self.publish_snapshot(state).await;
            }

            PresenterAction::SetTypeFilter(type_filter) => {
                {
                    let filter = state.active_filter_mut();
                    if filter.type_filter == type_filter {
                        return Ok(());
                    }
                    filter.type_filter = type_filter;
                    filter.page_limit = DEFAULT_PAGE_SIZE;
                }
                state.session_unfavorited_ids.clear();
                self.reload_stream_into_state(state, false).await?;
                self.publish_snapshot(state).await;
            }

            PresenterAction::SetSourceFilter(source_opt) => {
                let next_src = source_opt
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("unknown"));
                {
                    let filter = state.active_filter_mut();
                    let same = match (&filter.source_app, &next_src) {
                        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
                        (None, None) => true,
                        _ => false,
                    };
                    if same {
                        if next_src.is_some() {
                            filter.source_app = None;
                        } else {
                            return Ok(());
                        }
                    } else {
                        filter.source_app = next_src;
                    }
                    filter.page_limit = DEFAULT_PAGE_SIZE;
                }
                state.session_unfavorited_ids.clear();
                self.reload_stream_into_state(state, false).await?;
                self.publish_snapshot(state).await;
            }

            PresenterAction::ToggleTagFilter(tag) => {
                let raw = tag.trim();
                let stripped = raw
                    .strip_prefix("AI:")
                    .or_else(|| raw.strip_prefix("ai:"))
                    .unwrap_or(raw)
                    .trim();
                if stripped.is_empty() {
                    return Ok(());
                }
                let normalized = stripped.to_string();
                {
                    let filter = state.active_filter_mut();
                    if let Some(pos) = filter
                        .selected_tags
                        .iter()
                        .position(|t| t.eq_ignore_ascii_case(&normalized))
                    {
                        filter.selected_tags.remove(pos);
                    } else {
                        filter.selected_tags.push(normalized);
                    }
                    filter.page_limit = DEFAULT_PAGE_SIZE;
                }
                state.session_unfavorited_ids.clear();
                self.reload_stream_into_state(state, false).await?;
                self.publish_snapshot(state).await;
            }

            PresenterAction::ToggleTagMatchMode => {
                {
                    let filter = state.active_filter_mut();
                    filter.tag_match_all = !filter.tag_match_all;
                    filter.page_limit = DEFAULT_PAGE_SIZE;
                }
                state.session_unfavorited_ids.clear();
                self.reload_stream_into_state(state, false).await?;
                self.publish_snapshot(state).await;
            }

            PresenterAction::ClearTagFilters => {
                {
                    let filter = state.active_filter_mut();
                    if filter.selected_tags.is_empty() {
                        return Ok(());
                    }
                    filter.selected_tags.clear();
                    filter.page_limit = DEFAULT_PAGE_SIZE;
                }
                state.session_unfavorited_ids.clear();
                self.reload_stream_into_state(state, false).await?;
                self.publish_snapshot(state).await;
            }

            PresenterAction::ApplyInlineTagSuggestion { tag } => {
                let clean = tag.trim().to_string();
                if clean.is_empty() {
                    return Ok(());
                }
                state.search_seq = state.search_seq.wrapping_add(1);
                state.session_unfavorited_ids.clear();
                {
                    let filter = state.active_filter_mut();
                    let parts: Vec<&str> = filter.input_query.split_whitespace().collect();
                    let next_query = if parts.last().is_some_and(|p| p.starts_with('#')) {
                        parts[..parts.len() - 1].join(" ")
                    } else {
                        filter.input_query.trim().to_string()
                    };
                    filter.input_query = next_query.clone();
                    filter.committed_query = next_query;
                    if !filter
                        .selected_tags
                        .iter()
                        .any(|t| t.eq_ignore_ascii_case(&clean))
                    {
                        filter.selected_tags.push(clean);
                    }
                    filter.page_limit = DEFAULT_PAGE_SIZE;
                }
                self.reload_stream_into_state(state, false).await?;
                self.publish_snapshot(state).await;
            }

            PresenterAction::ClearActiveFilters => {
                state.search_seq = state.search_seq.wrapping_add(1);
                state.session_unfavorited_ids.clear();
                state.active_filter_mut().clear_active_filters();
                self.reload_stream_into_state(state, false).await?;
                self.publish_snapshot(state).await;
            }

            PresenterAction::LoadMore => {
                let current_limit = state.active_filter().page_limit;
                if state.has_more && current_limit < MAX_PAGE_LIMIT {
                    state.active_filter_mut().page_limit =
                        (current_limit + DEFAULT_PAGE_SIZE).min(MAX_PAGE_LIMIT);
                    self.reload_stream_into_state(state, true).await?;
                    self.publish_snapshot(state).await;
                }
            }

            _ => unreachable!("non-filter action routed to dispatch_filter_action"),
        }
        Ok(())
    }
}
