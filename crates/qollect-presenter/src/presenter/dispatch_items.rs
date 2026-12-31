use qollect_core::core::models::{ClipboardItem, WindowMetadata};

use crate::actions::{PresenterAction, ShellEffect, UndoAction};
use crate::error::{PresenterError, PresenterResult};
use crate::i18n::{self, Locale, errors::ErrorMessageKey};
use crate::model::SurfaceMode;

use super::projection::{
    normalize_card_bg_id, resolve_action_target_id,
    resolve_action_target_id_with_top_fallback, with_card_background_in_metadata,
};
use super::{PresenterState, QollectPresenter, extract_mergeable_text};

impl QollectPresenter {
    pub(super) async fn dispatch_item_action(
        &self,
        state: &mut PresenterState,
        effects: &mut Vec<ShellEffect>,
        action: PresenterAction,
    ) -> PresenterResult<()> {
        match action {
            PresenterAction::OpenQuickNoteById { item_id } => {
                if let Some(idx) = state.raw_items.iter().position(|it| it.id == item_id) {
                    state.focused_index = Some(idx);
                }
                effects.push(ShellEffect::OpenQuickNoteOverlay { item_id });
                self.publish_snapshot(state).await;
            }

            PresenterAction::OpenQuickTagById { item_id } => {
                if let Some(idx) = state.raw_items.iter().position(|it| it.id == item_id) {
                    state.focused_index = Some(idx);
                }
                effects.push(ShellEffect::OpenQuickTagOverlay {
                    item_ids: vec![item_id],
                });
                self.publish_snapshot(state).await;
            }

            PresenterAction::ToggleCollectionFavorite { item_id } => {
                if let Some(target_id) = resolve_action_target_id(&state, item_id) {
                    let prev_item = state
                        .raw_items
                        .iter()
                        .enumerate()
                        .find(|(_, it)| it.id == target_id)
                        .map(|(idx, it)| (idx, it.is_favorite));
                    let was_fav = prev_item.map(|(_, fav)| fav).unwrap_or(false);
                    let was_fav_in_collection = if state.surface_mode == SurfaceMode::Collection {
                        prev_item
                    } else {
                        None
                    };
                    self.manager
                        .toggle_favorite(&target_id)
                        .await
                        .map_err(PresenterError::storage)?;
                    if let Some((idx, true)) = was_fav_in_collection {
                        if !state.active_filter().has_committed_user_filters()
                            && !state
                                .session_unfavorited_ids
                                .iter()
                                .any(|(id, _)| id == &target_id)
                        {
                            state.session_unfavorited_ids.push((target_id.clone(), idx));
                        }
                    } else if was_fav_in_collection.is_some() {
                        state
                            .session_unfavorited_ids
                            .retain(|(id, _)| id != &target_id);
                    }
                    if was_fav {
                        effects.push(ShellEffect::UndoToast {
                            message: i18n::toasts::unfavorited(Locale::from_tag(&state.language)),
                            undo: UndoAction::RestoreFavorite(vec![target_id]),
                        });
                    }
                    state.cached_full_focused = None;
                    state.mark_tag_facets_dirty();
                    self.reload_stream_into_state(state, true).await?;
                    self.publish_snapshot(state).await;
                }
            }

            PresenterAction::PinFavoriteToTop { item_id } => {
                self.manager
                    .set_favorite(&item_id, true)
                    .await
                    .map_err(PresenterError::storage)?;
                state.session_unfavorited_ids.retain(|(id, _)| id != &item_id);
                state.cached_full_focused = None;
                state.mark_tag_facets_dirty();
                self.reload_stream_into_state(state, true).await?;
                if state.surface_mode == SurfaceMode::Collection {
                    state.focused_index = (!state.raw_items.is_empty()).then_some(0);
                    state.scroll_to_top_seq = state.scroll_to_top_seq.wrapping_add(1);
                    effects.push(ShellEffect::ScrollToCardIndex(0));
                }
                effects.push(ShellEffect::ToastFeedback {
                    message: i18n::toasts::pinned_favorite_top(Locale::from_tag(&state.language)),
                });
                self.publish_snapshot(state).await;
            }

            PresenterAction::DeleteItem { item_id } => {
                let deleting_focused_idx = state
                    .focused_index
                    .filter(|&idx| state.raw_items.get(idx).is_some_and(|it| it.id == item_id));
                let deleted = self
                    .manager
                    .soft_delete_item(&item_id)
                    .await
                    .map_err(PresenterError::storage)?;
                state.selected_ids.retain(|id| id != &item_id);
                state.session_unfavorited_ids.retain(|(id, _)| id != &item_id);
                state.cached_full_focused = None;
                state.mark_tag_facets_dirty();
                self.reload_stream_into_state(state, deleting_focused_idx.is_none())
                    .await?;
                if let Some(prev_idx) = deleting_focused_idx {
                    state.focused_index = if state.raw_items.is_empty() {
                        None
                    } else {
                        Some(prev_idx.min(state.raw_items.len() - 1))
                    };
                }
                if deleted {
                    effects.push(ShellEffect::UndoToast {
                        message: i18n::toasts::deleted(Locale::from_tag(&state.language)),
                        undo: UndoAction::RestoreDeleted(vec![item_id]),
                    });
                }
                self.publish_snapshot(state).await;
            }

            PresenterAction::RestoreDeletedItems { item_ids } => {
                let mut restored_ids = Vec::new();
                for id in item_ids {
                    if self
                        .manager
                        .restore_deleted_item(&id)
                        .await
                        .unwrap_or(false)
                    {
                        restored_ids.push(id);
                    }
                }
                if !restored_ids.is_empty() {
                    state.cached_full_focused = None;
                    state.mark_tag_facets_dirty();
                    self.reload_stream_into_state(state, false).await?;
                    if let Some(first_id) = restored_ids.first() {
                        if let Some(pos) = state.raw_items.iter().position(|it| &it.id == first_id)
                        {
                            state.focused_index = Some(pos);
                        }
                    }
                    effects.push(ShellEffect::ToastFeedback {
                        message: i18n::toasts::restored_many(
                            Locale::from_tag(&state.language),
                            restored_ids.len(),
                        ),
                    });
                    self.publish_snapshot(state).await;
                }
            }

            PresenterAction::UpdateItemContent { item_id, content } => {
                let trimmed = content.trim();
                if !trimmed.is_empty() {
                    let mut full = self.resolve_full_item_by_id(&state, &item_id).await?;
                    full.content = Some(content);
                    full.content_updated = true;
                    self.manager
                        .update_item(&full)
                        .await
                        .map_err(PresenterError::storage)?;
                    state.cached_full_focused = None;
                    self.reload_stream_into_state(state, true).await?;
                    effects.push(ShellEffect::ToastFeedback {
                        message: i18n::toasts::saved_edit(Locale::from_tag(&state.language)),
                    });
                    self.publish_snapshot(state).await;
                }
            }

            PresenterAction::DeleteFocusedOrSelected => {
                if !state.selected_ids.is_empty() {
                    let ids = std::mem::take(&mut state.selected_ids);
                    state.selection_anchor_id = None;
                    state.queue_mode = crate::model::PasteQueueMode::Off;
                    let mut deleted_ids = Vec::new();
                    for id in ids {
                        if self
                            .manager
                            .soft_delete_item(&id)
                            .await
                            .map_err(PresenterError::storage)?
                        {
                            deleted_ids.push(id.clone());
                        }
                        state.session_unfavorited_ids.retain(|(uid, _)| uid != &id);
                    }
                    state.cached_full_focused = None;
                    state.mark_tag_facets_dirty();
                    self.reload_stream_into_state(state, true).await?;
                    if !deleted_ids.is_empty() {
                        effects.push(ShellEffect::UndoToast {
                            message: i18n::toasts::deleted_many(
                                Locale::from_tag(&state.language),
                                deleted_ids.len(),
                            ),
                            undo: UndoAction::RestoreDeleted(deleted_ids),
                        });
                    }
                    self.publish_snapshot(state).await;
                } else if let Some(target_id) = resolve_action_target_id(&state, None) {
                    let prev_idx = state.focused_index.unwrap_or(0);
                    let deleted = self
                        .manager
                        .soft_delete_item(&target_id)
                        .await
                        .map_err(PresenterError::storage)?;
                    state
                        .session_unfavorited_ids
                        .retain(|(uid, _)| uid != &target_id);
                    state.cached_full_focused = None;
                    state.mark_tag_facets_dirty();
                    self.reload_stream_into_state(state, false).await?;
                    if state.raw_items.is_empty() {
                        state.focused_index = None;
                    } else {
                        state.focused_index = Some(prev_idx.min(state.raw_items.len() - 1));
                    }
                    if deleted {
                        effects.push(ShellEffect::UndoToast {
                            message: i18n::toasts::deleted(Locale::from_tag(&state.language)),
                            undo: UndoAction::RestoreDeleted(vec![target_id]),
                        });
                    }
                    self.publish_snapshot(state).await;
                }
            }

            PresenterAction::CreateQuickNote {
                content,
                card_bg,
                auto_favorite,
            } => {
                let trimmed = content.trim();
                if !trimmed.is_empty() {
                    let now = (self.now_fn)();
                    let meta = WindowMetadata {
                        source_app: "Quick Input".to_string(),
                        window_title: String::new(),
                        source_url: None,
                        is_self: false,
                    };
                    let mut item = ClipboardItem::new_text(trimmed.to_string(), meta);
                    item.created_at = now;
                    item.updated_at = now;
                    item.is_favorite = auto_favorite;
                    if let Some(bg_id) = card_bg.as_deref().and_then(normalize_card_bg_id) {
                        item.metadata = Some(with_card_background_in_metadata(
                            item.metadata.as_deref(),
                            bg_id,
                        ));
                    }
                    self.manager
                        .insert_item(&item)
                        .await
                        .map_err(PresenterError::storage)?;
                    if auto_favorite {
                        let _ = self.manager.set_favorite(&item.id, true).await;
                    }
                    state.cached_full_focused = None;
                    state.mark_tag_facets_dirty();
                    self.reload_stream_into_state(state, false).await?;
                    state.focused_index = (!state.raw_items.is_empty()).then_some(0);
                    state.scroll_to_top_seq = state.scroll_to_top_seq.wrapping_add(1);
                    effects.push(ShellEffect::ToastFeedback {
                        message: if auto_favorite {
                            i18n::toasts::saved_quick_note_favorite(Locale::from_tag(&state.language))
                        } else {
                            i18n::toasts::saved_quick_note(Locale::from_tag(&state.language))
                        },
                    });
                    self.publish_snapshot(state).await;
                }
            }

            PresenterAction::SetItemCardBackground {
                item_id,
                background_id,
            } => {
                let full = self.resolve_full_item_by_id(&state, &item_id).await?;
                let next_metadata =
                    with_card_background_in_metadata(full.metadata.as_deref(), &background_id);
                self.manager
                    .update_item_metadata_only(&item_id, &next_metadata)
                    .await
                    .map_err(PresenterError::storage)?;
                state.cached_full_focused = None;
                self.reload_stream_into_state(state, true).await?;
                self.publish_snapshot(state).await;
            }

            PresenterAction::UpdateItemNote { item_id, note } => {
                let mut full = self.resolve_full_item_by_id(&state, &item_id).await?;
                let normalized_note = note
                    .map(|n| n.trim().to_string())
                    .filter(|n| !n.is_empty());
                full.user_note = normalized_note;
                full.content_updated = false;
                self.manager
                    .update_item(&full)
                    .await
                    .map_err(PresenterError::storage)?;
                state.cached_full_focused = None;
                self.reload_stream_into_state(state, true).await?;
                self.publish_snapshot(state).await;
            }

            PresenterAction::SetItemTags { item_id, tags } => {
                let mut full = self.resolve_full_item_by_id(&state, &item_id).await?;
                let mut normalized_tags: Vec<String> = Vec::new();
                for raw_tag in tags {
                    let clean = raw_tag.trim();
                    if !clean.is_empty() && !normalized_tags.iter().any(|t| t == clean) {
                        normalized_tags.push(clean.to_string());
                    }
                }
                full.tags = if normalized_tags.is_empty() {
                    None
                } else {
                    Some(
                        serde_json::to_string(&normalized_tags)
                            .map_err(|e| {
                                PresenterError::validation_detail(
                                    ErrorMessageKey::SerializationFailed,
                                    e,
                                )
                            })?,
                    )
                };
                full.content_updated = false;
                self.manager
                    .update_item(&full)
                    .await
                    .map_err(PresenterError::storage)?;
                state.cached_full_focused = None;
                state.mark_tag_facets_dirty();
                self.reload_stream_into_state(state, true).await?;
                self.publish_snapshot(state).await;
            }

            PresenterAction::BatchAddItemTags { item_ids, tags } => {
                let mut to_add: Vec<String> = Vec::new();
                for raw_tag in tags {
                    let clean = raw_tag.trim();
                    let stripped = clean
                        .strip_prefix("AI:")
                        .or_else(|| clean.strip_prefix("ai:"))
                        .unwrap_or(clean)
                        .trim();
                    if !stripped.is_empty()
                        && !to_add.iter().any(|t| t.eq_ignore_ascii_case(stripped))
                    {
                        to_add.push(stripped.to_string());
                    }
                }
                if !item_ids.is_empty() && !to_add.is_empty() {
                    let mut updated = 0usize;
                    let mut failed = 0usize;
                    for item_id in &item_ids {
                        if let Ok(mut full) = self.resolve_full_item_by_id(&state, item_id).await {
                            let mut existing: Vec<String> = full
                                .tags
                                .as_deref()
                                .and_then(|raw| serde_json::from_str::<Vec<String>>(raw).ok())
                                .unwrap_or_default();
                            let mut changed = false;
                            for tag in &to_add {
                                // Promote any matching AI:<tag> to manual <tag> so duplicates never appear.
                                let prev_len = existing.len();
                                existing.retain(|t| {
                                    let bare = t
                                        .strip_prefix("AI:")
                                        .or_else(|| t.strip_prefix("ai:"))
                                        .unwrap_or(t);
                                    !(t.len() != bare.len() && bare.eq_ignore_ascii_case(tag))
                                });
                                if existing.len() != prev_len {
                                    changed = true;
                                }
                                if !existing.iter().any(|t| t.eq_ignore_ascii_case(tag)) {
                                    existing.push(tag.clone());
                                    changed = true;
                                }
                            }
                            if changed {
                                full.tags = serde_json::to_string(&existing).ok();
                                full.content_updated = false;
                                if self.manager.update_item(&full).await.is_ok() {
                                    updated += 1;
                                } else {
                                    failed += 1;
                                }
                            }
                        } else {
                            failed += 1;
                        }
                    }
                    state.cached_full_focused = None;
                    state.mark_tag_facets_dirty();
                    self.reload_stream_into_state(state, true).await?;
                    effects.push(ShellEffect::ToastFeedback {
                        message: i18n::toasts::tags_appended(
                            Locale::from_tag(&state.language),
                            updated,
                            to_add.len(),
                            failed,
                        ),
                    });
                    self.publish_snapshot(state).await;
                }
            }

            PresenterAction::BatchSetFavorite { item_ids, favorite } => {
                if !item_ids.is_empty() {
                    let mut changed_ids = Vec::new();
                    for id in &item_ids {
                        let needs_change = state
                            .raw_items
                            .iter()
                            .find(|it| &it.id == id)
                            .map(|it| it.is_favorite != favorite)
                            .unwrap_or(true);
                        if !needs_change {
                            continue;
                        }
                        if self.manager.set_favorite(id, favorite).await.is_ok() {
                            changed_ids.push(id.clone());
                            state.session_unfavorited_ids.retain(|(uid, _)| uid != id);
                        }
                    }
                    let count = changed_ids.len();
                    state.cached_full_focused = None;
                    state.mark_tag_facets_dirty();
                    self.reload_stream_into_state(state, true).await?;
                    let locale = Locale::from_tag(&state.language);
                    if !favorite && count > 0 {
                        effects.push(ShellEffect::UndoToast {
                            message: i18n::toasts::batch_unfavorited(locale, count),
                            undo: UndoAction::RestoreFavorite(changed_ids),
                        });
                    } else {
                        effects.push(ShellEffect::ToastFeedback {
                            message: if count == 0 {
                                if favorite {
                                    i18n::toasts::already_all_favorited(locale)
                                } else {
                                    i18n::toasts::none_favorited(locale)
                                }
                            } else {
                                i18n::toasts::batch_favorited(locale, count)
                            },
                        });
                    }
                    self.publish_snapshot(state).await;
                }
            }

            PresenterAction::MergeSelectedAsQuickNote { separator } => {
                if !state.selected_ids.is_empty() {
                    let sep = separator.unwrap_or_else(|| "\n\n".to_string());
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
                        let now = (self.now_fn)();
                        let meta = WindowMetadata {
                            source_app: "Quick Input".to_string(),
                            window_title: String::new(),
                            source_url: None,
                            is_self: false,
                        };
                        let mut item = ClipboardItem::new_text(pieces.join(&sep), meta);
                        item.created_at = now;
                        item.updated_at = now;
                        item.is_favorite = true;
                        self.manager
                            .insert_item(&item)
                            .await
                            .map_err(PresenterError::storage)?;
                        let _ = self.manager.set_favorite(&item.id, true).await;
                        state.selected_ids.clear();
                        state.cached_full_focused = None;
                        state.mark_tag_facets_dirty();
                        self.reload_stream_into_state(state, false).await?;
                        state.focused_index = (!state.raw_items.is_empty()).then_some(0);
                        state.scroll_to_top_seq = state.scroll_to_top_seq.wrapping_add(1);
                        effects.push(ShellEffect::ToastFeedback {
                            message: i18n::toasts::merged_saved_favorite(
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

            PresenterAction::SaveEmailRelayConfig { config } => {
                let locale = Locale::from_tag(&state.language);
                let mut resolved = config;
                let stored = self
                    .manager
                    .load_email_relay_config()
                    .await
                    .unwrap_or_default();
                resolved.resolve_password_with_stored(&stored.password);
                resolved
                    .validate()
                    .map_err(|e| PresenterError::validation_detail(ErrorMessageKey::InvalidInput, e))?;
                self.manager
                    .save_email_relay_config(&resolved)
                    .await
                    .map_err(|e| {
                        PresenterError::validation_detail(ErrorMessageKey::EmailConfigSaveFailed, e)
                    })?;
                effects.push(ShellEffect::ToastFeedback {
                    message: i18n::email::email_text(locale).saved_config.to_string(),
                });
                self.publish_snapshot(state).await;
            }

            PresenterAction::TestEmailRelayConnection {
                config,
                test_recipient,
            } => {
                let mut resolved = config;
                let stored = self
                    .manager
                    .load_email_relay_config()
                    .await
                    .unwrap_or_default();
                resolved.resolve_password_with_stored(&stored.password);
                resolved
                    .validate_connection_fields()
                    .map_err(|e| PresenterError::validation_detail(ErrorMessageKey::InvalidInput, e))?;
                let msg = qollect_core::email::EmailService::test_connection(
                    &resolved,
                    test_recipient,
                )
                .await
                .map_err(|e| {
                    PresenterError::validation_detail(ErrorMessageKey::EmailTestFailed, e)
                })?;
                effects.push(ShellEffect::ToastFeedback { message: msg });
            }

            PresenterAction::SendItemEmail {
                item_id,
                recipients,
                custom_subject,
                body_note,
            } => {
                let locale = Locale::from_tag(&state.language);
                let cfg = self
                    .manager
                    .load_email_relay_config()
                    .await
                    .map_err(|e| {
                        PresenterError::validation_detail(ErrorMessageKey::EmailConfigLoadFailed, e)
                    })?;
                if !cfg.enabled {
                    return Err(PresenterError::validation(
                        ErrorMessageKey::EmailRelayDisabled,
                        None,
                    ));
                }
                let full = self.resolve_full_item_by_id(&state, &item_id).await?;
                let sent_to = qollect_core::email::EmailService::send_item(
                    &cfg,
                    &full,
                    self.manager.image_dir(),
                    recipients,
                    custom_subject,
                    body_note,
                )
                .await
                .map_err(PresenterError::network)?;
                effects.push(ShellEffect::ToastFeedback {
                    message: i18n::email::sent_to(locale, &sent_to),
                });
            }

            PresenterAction::RequestQuickNote => {
                if let Some(target_id) = resolve_action_target_id_with_top_fallback(&state) {
                    effects.push(ShellEffect::OpenQuickNoteOverlay { item_id: target_id });
                }
            }

            PresenterAction::RequestQuickTag => {
                if !state.selected_ids.is_empty() {
                    effects.push(ShellEffect::OpenQuickTagOverlay {
                        item_ids: state.selected_ids.clone(),
                    });
                } else if let Some(target_id) = resolve_action_target_id_with_top_fallback(&state)
                {
                    effects.push(ShellEffect::OpenQuickTagOverlay {
                        item_ids: vec![target_id],
                    });
                }
            }
            _ => unreachable!("non-item action routed to dispatch_item_action"),
        }
        Ok(())
    }
}
