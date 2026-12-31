use crate::actions::{PresenterAction, ShellEffect};
use crate::error::{PresenterError, PresenterResult};
use crate::i18n::{self, Locale};
use crate::model::PasteQueueMode;
use crate::transforms::{apply_transform, TransformContext};

use super::projection::{resolve_action_target_id, resolve_action_target_id_with_top_fallback};
use super::{PresenterState, QollectPresenter, extract_mergeable_text, reset_on_panel_hidden};

impl QollectPresenter {
    pub(super) async fn dispatch_paste_action(
        &self,
        state: &mut PresenterState,
        effects: &mut Vec<ShellEffect>,
        action: PresenterAction,
    ) -> PresenterResult<()> {
        match action {
            PresenterAction::ToggleSelectItem(item_id) => {
                if let Some(idx) = state.raw_items.iter().position(|item| item.id == item_id) {
                    state.focused_index = Some(idx);
                    if let Some(pos) = state.selected_ids.iter().position(|id| id == &item_id) {
                        state.selected_ids.remove(pos);
                        if state.selected_ids.is_empty() {
                            state.selection_anchor_id = None;
                            state.queue_mode = PasteQueueMode::Off;
                        }
                    } else {
                        state.selected_ids.push(item_id.clone());
                        state.selection_anchor_id = Some(item_id);
                    }
                    self.publish_snapshot(state).await;
                }
            }

            PresenterAction::SelectAllVisible => {
                if !state.raw_items.is_empty() {
                    state.selected_ids = state
                        .raw_items
                        .iter()
                        .map(|item| item.id.clone())
                        .collect();
                    state.selection_anchor_id = state.raw_items.first().map(|item| item.id.clone());
                    state.focused_index = Some(0);
                    self.publish_snapshot(state).await;
                }
            }

            PresenterAction::SelectRangeTo { item_id } => {
                if let Some(target_idx) = state.raw_items.iter().position(|it| it.id == item_id) {
                    let anchor_idx = state
                        .selection_anchor_id
                        .as_deref()
                        .and_then(|aid| state.raw_items.iter().position(|it| it.id == aid))
                        .or(state.focused_index)
                        .unwrap_or(target_idx);
                    if state.selection_anchor_id.is_none()
                        || state
                            .selection_anchor_id
                            .as_deref()
                            .is_some_and(|aid| !state.raw_items.iter().any(|it| it.id == aid))
                    {
                        state.selection_anchor_id =
                            state.raw_items.get(anchor_idx).map(|it| it.id.clone());
                    }
                    let (start, end) = if anchor_idx <= target_idx {
                        (anchor_idx, target_idx)
                    } else {
                        (target_idx, anchor_idx)
                    };
                    // Keep selections from other search views while recomputing the visible range
                    // cleanly so repeated Shift+Click can both expand and narrow the range.
                    let off_view: Vec<String> = state
                        .selected_ids
                        .iter()
                        .filter(|id| !state.raw_items.iter().any(|it| &it.id == *id))
                        .cloned()
                        .collect();
                    let mut next_selected = off_view;
                    for idx in start..=end {
                        let id = state.raw_items[idx].id.clone();
                        if !next_selected.contains(&id) {
                            next_selected.push(id);
                        }
                    }
                    state.selected_ids = next_selected;
                    state.focused_index = Some(target_idx);
                    self.publish_snapshot(state).await;
                }
            }

            PresenterAction::ExtendSelectionDown | PresenterAction::ExtendSelectionUp => {
                let total = state.raw_items.len();
                if total > 0 {
                    let cur_idx = state.focused_index.unwrap_or(0).min(total - 1);
                    let target_idx = if matches!(action, PresenterAction::ExtendSelectionDown) {
                        (cur_idx + 1).min(total - 1)
                    } else {
                        cur_idx.saturating_sub(1)
                    };
                    let anchor_idx = state
                        .selection_anchor_id
                        .as_deref()
                        .and_then(|aid| state.raw_items.iter().position(|it| it.id == aid))
                        .unwrap_or(cur_idx);
                    if state.selection_anchor_id.is_none()
                        || state
                            .selection_anchor_id
                            .as_deref()
                            .is_some_and(|aid| !state.raw_items.iter().any(|it| it.id == aid))
                    {
                        state.selection_anchor_id =
                            state.raw_items.get(anchor_idx).map(|it| it.id.clone());
                    }
                    let (start, end) = if anchor_idx <= target_idx {
                        (anchor_idx, target_idx)
                    } else {
                        (target_idx, anchor_idx)
                    };
                    let off_view: Vec<String> = state
                        .selected_ids
                        .iter()
                        .filter(|id| !state.raw_items.iter().any(|it| &it.id == *id))
                        .cloned()
                        .collect();
                    let mut next_selected = off_view;
                    for idx in start..=end {
                        let id = state.raw_items[idx].id.clone();
                        if !next_selected.contains(&id) {
                            next_selected.push(id);
                        }
                    }
                    state.selected_ids = next_selected;
                    state.focused_index = Some(target_idx);
                    effects.push(ShellEffect::EnsureCardVisible(target_idx));
                    self.publish_snapshot(state).await;
                }
            }

            PresenterAction::ClearSelection => {
                if !state.selected_ids.is_empty() || state.queue_mode != PasteQueueMode::Off {
                    state.selected_ids.clear();
                    state.selection_anchor_id = None;
                    state.queue_mode = PasteQueueMode::Off;
                    self.publish_snapshot(state).await;
                }
            }

            PresenterAction::HandleEscape => {
                if !state.selected_ids.is_empty() {
                    state.selected_ids.clear();
                    state.selection_anchor_id = None;
                    state.queue_mode = PasteQueueMode::Off;
                    self.publish_snapshot(state).await;
                } else if state.active_filter().has_user_applied_filters() {
                    state.search_seq = state.search_seq.wrapping_add(1);
                    state.session_unfavorited_ids.clear();
                    state.active_filter_mut().clear_active_filters();
                    self.reload_stream_into_state(state, false).await?;
                    self.publish_snapshot(state).await;
                } else {
                    reset_on_panel_hidden(state);
                    effects.push(ShellEffect::HideWindow);
                    self.publish_snapshot(state).await;
                }
            }

            PresenterAction::CyclePasteQueueMode => {
                state.queue_mode = match state.queue_mode {
                    PasteQueueMode::Off => PasteQueueMode::Fifo,
                    PasteQueueMode::Fifo => PasteQueueMode::Lifo,
                    PasteQueueMode::Lifo => PasteQueueMode::Off,
                };
                self.publish_snapshot(state).await;
            }

            PresenterAction::SetPasteQueueMode(mode) => {
                if state.queue_mode != mode {
                    state.queue_mode = mode;
                    self.publish_snapshot(state).await;
                }
            }

            PresenterAction::ConfirmPaste { plain_text_only } => {
                if state.queue_mode != PasteQueueMode::Off && !state.selected_ids.is_empty() {
                    let next_id = match state.queue_mode {
                        PasteQueueMode::Fifo => state.selected_ids[0].clone(),
                        PasteQueueMode::Lifo => state
                            .selected_ids
                            .last()
                            .expect("non-empty selected_ids")
                            .clone(),
                        PasteQueueMode::Off => unreachable!(),
                    };
                    let item = self.resolve_full_item_by_id(&state, &next_id).await?;
                    self.write_item_to_clipboard(&item, plain_text_only, true)
                        .await?;
                    match state.queue_mode {
                        PasteQueueMode::Fifo => {
                            let _ = state.selected_ids.remove(0);
                        }
                        PasteQueueMode::Lifo => {
                            let _ = state.selected_ids.pop();
                        }
                        PasteQueueMode::Off => unreachable!(),
                    }
                    let remaining = state.selected_ids.len();
                    if remaining == 0 {
                        state.selection_anchor_id = None;
                        state.queue_mode = PasteQueueMode::Off;
                        reset_on_panel_hidden(state);
                        effects.push(ShellEffect::HideWindow);
                    } else {
                        effects.push(ShellEffect::ToastFeedback {
                            message: i18n::toasts::queue_item_remaining(
                                Locale::from_tag(&state.language),
                                remaining,
                            ),
                        });
                    }
                    if state.auto_paste_enabled {
                        effects.push(ShellEffect::TriggerForegroundAutoPaste);
                    }
                    self.publish_snapshot(state).await;
                } else if let Some(target_idx) = state
                    .focused_index
                    .filter(|&idx| idx < state.raw_items.len())
                    .or_else(|| (!state.raw_items.is_empty()).then_some(0))
                {
                    let target_id = state.raw_items[target_idx].id.clone();
                    let item = self.resolve_full_item_by_id(&state, &target_id).await?;
                    self.write_item_to_clipboard(&item, plain_text_only, false)
                        .await?;
                    reset_on_panel_hidden(state);
                    effects.push(ShellEffect::HideWindow);
                    if state.auto_paste_enabled {
                        effects.push(ShellEffect::TriggerForegroundAutoPaste);
                    }
                    self.publish_snapshot(state).await;
                }
            }

            PresenterAction::SearchAndConfirmPaste {
                query,
                plain_text_only,
            } => {
                state.search_seq = state.search_seq.wrapping_add(1);
                state.session_unfavorited_ids.clear();
                let trimmed = query.trim().to_string();
                {
                    let filter = state.active_filter_mut();
                    filter.input_query = query;
                    filter.committed_query = trimmed.clone();
                    filter.page_limit = crate::model::DEFAULT_PAGE_SIZE;
                }
                self.reload_stream_into_state(state, false).await?;
                if trimmed.chars().count() >= 2 && !state.raw_items.is_empty() {
                    state.active_filter_mut().record_recent_search(&trimmed);
                    self.persist_recent_searches(
                        state.history_filter.recent_searches.clone(),
                        state.collection_filter.recent_searches.clone(),
                    );
                }
                if let Some(target_id) = state.raw_items.first().map(|it| it.id.clone()) {
                    let item = self.resolve_full_item_by_id(state, &target_id).await?;
                    self.write_item_to_clipboard(&item, plain_text_only, false)
                        .await?;
                    reset_on_panel_hidden(state);
                    effects.push(ShellEffect::HideWindow);
                    if state.auto_paste_enabled {
                        effects.push(ShellEffect::TriggerForegroundAutoPaste);
                    }
                }
                self.publish_snapshot(state).await;
            }

            PresenterAction::QuickPasteById {
                item_id,
                plain_text_only,
            } => {
                if let Some(idx) = state.raw_items.iter().position(|it| it.id == item_id) {
                    state.focused_index = Some(idx);
                }
                let item = self.resolve_full_item_by_id(&state, &item_id).await?;
                self.write_item_to_clipboard(&item, plain_text_only, false)
                    .await?;
                reset_on_panel_hidden(state);
                effects.push(ShellEffect::HideWindow);
                if state.auto_paste_enabled {
                    effects.push(ShellEffect::TriggerForegroundAutoPaste);
                }
                self.publish_snapshot(state).await;
            }

            PresenterAction::QuickPasteVisibleIndex {
                index,
                plain_text_only,
            } => {
                if let Some(target_id) = state.raw_items.get(index).map(|it| it.id.clone()) {
                    state.focused_index = Some(index);
                    let item = self.resolve_full_item_by_id(state, &target_id).await?;
                    self.write_item_to_clipboard(&item, plain_text_only, false)
                        .await?;
                    reset_on_panel_hidden(state);
                    effects.push(ShellEffect::HideWindow);
                    if state.auto_paste_enabled {
                        effects.push(ShellEffect::TriggerForegroundAutoPaste);
                    }
                    self.publish_snapshot(state).await;
                }
            }

            PresenterAction::ConfirmMergeSelectedPaste { separator } => {
                if !state.selected_ids.is_empty() {
                    let sep = separator.unwrap_or_else(|| "\n".to_string());
                    let mut pieces = Vec::with_capacity(state.selected_ids.len());
                    let ids = state.selected_ids.clone();
                    for id in &ids {
                        if let Ok(full) = self.resolve_full_item_by_id(&state, id).await {
                            if let Some(text) = extract_mergeable_text(&full) {
                                pieces.push(text);
                            }
                        }
                    }
                    if !pieces.is_empty() {
                        let merged = pieces.join(&sep);
                        self.manager
                            .copy_plain_text(&merged)
                            .await
                            .map_err(PresenterError::clipboard)?;
                        state.selected_ids.clear();
                        reset_on_panel_hidden(state);
                        effects.push(ShellEffect::HideWindow);
                        if state.auto_paste_enabled {
                            effects.push(ShellEffect::TriggerForegroundAutoPaste);
                        }
                        self.publish_snapshot(state).await;
                    } else {
                        effects.push(ShellEffect::ToastFeedback {
                            message: i18n::toasts::no_mergeable_content(Locale::from_tag(
                                &state.language,
                            )),
                        });
                    }
                }
            }

            PresenterAction::CopyMergedSelected { separator } => {
                if !state.selected_ids.is_empty() {
                    let sep = separator.unwrap_or_else(|| "\n".to_string());
                    let mut pieces = Vec::with_capacity(state.selected_ids.len());
                    let ids = state.selected_ids.clone();
                    for id in &ids {
                        if let Ok(full) = self.resolve_full_item_by_id(&state, id).await {
                            if let Some(text) = extract_mergeable_text(&full) {
                                pieces.push(text);
                            }
                        }
                    }
                    if !pieces.is_empty() {
                        let count = pieces.len();
                        let merged = pieces.join(&sep);
                        self.manager
                            .copy_plain_text(&merged)
                            .await
                            .map_err(PresenterError::clipboard)?;
                        effects.push(ShellEffect::ToastFeedback {
                            message: i18n::toasts::merged_copied(
                                Locale::from_tag(&state.language),
                                count,
                            ),
                        });
                        self.publish_snapshot(state).await;
                    } else {
                        effects.push(ShellEffect::ToastFeedback {
                            message: i18n::toasts::no_mergeable_content(Locale::from_tag(
                                &state.language,
                            )),
                        });
                    }
                }
            }

            PresenterAction::CopyFocusedOrSelected => {
                if state.selected_ids.len() >= 2 {
                    let mut pieces = Vec::with_capacity(state.selected_ids.len());
                    let ids = state.selected_ids.clone();
                    for id in &ids {
                        if let Ok(full) = self.resolve_full_item_by_id(&state, id).await {
                            if let Some(text) = extract_mergeable_text(&full) {
                                pieces.push(text);
                            }
                        }
                    }
                    if !pieces.is_empty() {
                        let count = pieces.len();
                        self.manager
                            .copy_plain_text(&pieces.join("\n"))
                            .await
                            .map_err(PresenterError::clipboard)?;
                        effects.push(ShellEffect::ToastFeedback {
                            message: i18n::toasts::merged_copied(
                                Locale::from_tag(&state.language),
                                count,
                            ),
                        });
                        self.publish_snapshot(state).await;
                    } else {
                        effects.push(ShellEffect::ToastFeedback {
                            message: i18n::toasts::no_mergeable_content(Locale::from_tag(
                                &state.language,
                            )),
                        });
                    }
                } else if let Some(target_id) = resolve_action_target_id_with_top_fallback(&state) {
                    let item = self.resolve_full_item_by_id(&state, &target_id).await?;
                    self.write_item_to_clipboard(&item, false, false).await?;
                    effects.push(ShellEffect::ToastFeedback {
                        message: i18n::toasts::copied_to_clipboard(Locale::from_tag(
                            &state.language,
                        )),
                    });
                    self.publish_snapshot(state).await;
                }
            }

            PresenterAction::PasteQuickEntity { value, auto_paste } => {
                if !value.is_empty() {
                    self.manager
                        .copy_plain_text(&value)
                        .await
                        .map_err(PresenterError::clipboard)?;
                    if auto_paste && state.auto_paste_enabled {
                        reset_on_panel_hidden(state);
                        effects.push(ShellEffect::HideWindow);
                        effects.push(ShellEffect::TriggerForegroundAutoPaste);
                    } else {
                        effects.push(ShellEffect::ToastFeedback {
                            message: i18n::toasts::copied_to_clipboard(Locale::from_tag(
                                &state.language,
                            )),
                        });
                    }
                    self.publish_snapshot(state).await;
                }
            }

            PresenterAction::TogglePreviewTransform { rule_id } => {
                let Some(focused_id) = resolve_action_target_id(&state, None) else {
                    state.active_preview_transform = None;
                    return Ok(());
                };
                state.active_preview_transform = match rule_id {
                    None => None,
                    Some(target_rule) => {
                        let already_active = state
                            .active_preview_transform
                            .as_ref()
                            .is_some_and(|(id, rule)| id == &focused_id && *rule == target_rule);
                        if already_active {
                            None
                        } else {
                            Some((focused_id, target_rule))
                        }
                    }
                };
                self.publish_snapshot(state).await;
            }

            PresenterAction::PreviewAndCopyTransform { rule_id } => {
                let Some(focused_id) = resolve_action_target_id(&state, None) else {
                    return Ok(());
                };
                let already_active = state
                    .active_preview_transform
                    .as_ref()
                    .is_some_and(|(id, rule)| id == &focused_id && *rule == rule_id);
                if already_active {
                    state.active_preview_transform = None;
                    effects.push(ShellEffect::ToastFeedback {
                        message: i18n::toasts::restored_original(Locale::from_tag(&state.language)),
                    });
                    self.publish_snapshot(state).await;
                } else {
                    let full = self.resolve_full_item_by_id(&state, &focused_id).await?;
                    let source_text = if full.type_ == "image" {
                        full.ocr_text.as_deref().unwrap_or_default()
                    } else {
                        full.content.as_deref().unwrap_or_default()
                    };
                    let ctx = TransformContext::new(
                        &state.language,
                        full.code_language.as_deref(),
                        (self.now_fn)(),
                    );
                    if let Some(transformed) = apply_transform(rule_id, source_text, &ctx) {
                        self.manager
                            .copy_plain_text(&transformed)
                            .await
                            .map_err(PresenterError::clipboard)?;
                        state.active_preview_transform = Some((focused_id, rule_id));
                        let label = rule_id.label(&state.language);
                        effects.push(ShellEffect::ToastFeedback {
                            message: i18n::toasts::transformed_and_copied(
                                Locale::from_tag(&state.language),
                                label,
                            ),
                        });
                        self.publish_snapshot(state).await;
                    }
                }
            }

            PresenterAction::ApplyTransformAndPaste {
                item_id,
                rule_id,
                paste_immediately,
            } => {
                let target_id = resolve_action_target_id(&state, item_id)
                    .or_else(|| resolve_action_target_id_with_top_fallback(&state));
                if let Some(id) = target_id {
                    let full = self.resolve_full_item_by_id(&state, &id).await?;
                    let source_text = if full.type_ == "image" {
                        full.ocr_text.as_deref().unwrap_or_default()
                    } else {
                        full.content.as_deref().unwrap_or_default()
                    };
                    let ctx = TransformContext::new(
                        &state.language,
                        full.code_language.as_deref(),
                        (self.now_fn)(),
                    );
                    if let Some(transformed) = apply_transform(rule_id, source_text, &ctx) {
                        self.manager
                            .copy_plain_text(&transformed)
                            .await
                            .map_err(PresenterError::clipboard)?;
                        let label = rule_id.label(&state.language);
                        if paste_immediately {
                            reset_on_panel_hidden(state);
                            effects.push(ShellEffect::HideWindow);
                            if state.auto_paste_enabled {
                                effects.push(ShellEffect::TriggerForegroundAutoPaste);
                            }
                            effects.push(ShellEffect::ToastFeedback {
                                message: i18n::toasts::transformed_and_pasted(
                                    Locale::from_tag(&state.language),
                                    label,
                                ),
                            });
                        } else {
                            effects.push(ShellEffect::ToastFeedback {
                                message: i18n::toasts::copied_transform_result(
                                    Locale::from_tag(&state.language),
                                    label,
                                ),
                            });
                        }
                        self.publish_snapshot(state).await;
                    }
                }
            }

            PresenterAction::CopyItemOnly {
                item_id,
                plain_text_only,
            } => {
                let full = self.resolve_full_item_by_id(&state, &item_id).await?;
                let mut copied_plain = false;
                if plain_text_only {
                    let plain = if full.type_ == "image" {
                        full.ocr_text.clone().unwrap_or_default()
                    } else {
                        full.content.clone().unwrap_or_default()
                    };
                    if full.type_ == "image" && plain.trim().is_empty() {
                        // Never overwrite the clipboard with an empty string for an un-OCR'd image.
                        self.manager
                            .copy_to_clipboard_ext(&full, true)
                            .await
                            .map_err(PresenterError::clipboard)?;
                    } else {
                        self.manager
                            .copy_plain_text(&plain)
                            .await
                            .map_err(PresenterError::clipboard)?;
                        copied_plain = true;
                    }
                } else {
                    self.manager
                        .copy_to_clipboard_ext(&full, true)
                        .await
                        .map_err(PresenterError::clipboard)?;
                }
                effects.push(ShellEffect::ToastFeedback {
                    message: if copied_plain {
                        i18n::toasts::copied_plain_text(Locale::from_tag(&state.language))
                    } else {
                        i18n::toasts::copied_to_clipboard(Locale::from_tag(&state.language))
                    },
                });
            }

            _ => unreachable!("non-paste action routed to dispatch_paste_action"),
        }
        Ok(())
    }
}
