use super::*;

impl QollectHudView {
    #[inline]
    pub(crate) fn locale(&self) -> qollect_presenter::Locale {
        qollect_presenter::Locale::from_tag(&self.snapshot.language)
    }

    #[inline]
    pub(crate) fn show_err(&mut self, err: qollect_presenter::PresenterError, window: &mut Window, cx: &mut Context<Self>) {
        let msg = err.localized(self.locale());
        self.show_toast(msg, window, cx);
    }

    pub fn dispatch_intent(
        &mut self,
        action: PresenterAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(
            &action,
            PresenterAction::CopyItemOnly { .. }
                | PresenterAction::CopyFocusedOrSelected
                | PresenterAction::PasteQuickEntity { .. }
                | PresenterAction::PreviewAndCopyTransform { .. }
        ) {
            let target_id = match &action {
                PresenterAction::CopyItemOnly { item_id, .. } => Some(item_id.clone()),
                _ => self.snapshot.focused_index
                    .and_then(|i| self.snapshot.cards.get(i))
                    .map(|c| c.id.to_string()),
            };
            if let Some(id) = target_id {
                self.flash_copied_item(id, window, cx);
            }
        }
        let presenter = Arc::clone(&self.presenter);
        cx.spawn_in(window, async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move { presenter.dispatch_async(action).await })
                .await;

            let _ = this.update_in(cx, |view, window, cx| match outcome {
                Ok((snap, effects)) => {
                    view.apply_snapshot(snap, window, cx);
                    view.execute_shell_effects(effects, window, cx);
                }
                Err(err) => {
                    view.auto_load_pending_for_len = None;
                    view.show_err(err, window, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn apply_snapshot(
        &mut self,
        next_snapshot: Arc<ViewSnapshot>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if next_snapshot.revision < self.snapshot.revision {
            return;
        }
        let was_visible = self.snapshot.is_panel_visible;
        let language_changed = next_snapshot.language != self.snapshot.language;
        let surface_changed = next_snapshot.surface_mode != self.snapshot.surface_mode;
        let density_changed = next_snapshot.density != self.snapshot.density;
        let expected_input = next_snapshot.active_filter.input_query.clone();
        if Some(next_snapshot.cards.len()) != self.auto_load_pending_for_len {
            self.auto_load_pending_for_len = None;
        }
        self.snapshot = next_snapshot;

        if density_changed {
            if was_visible && self.snapshot.is_panel_visible && self.snapshot.density == WindowDensity::Mini {
                let vp = window.viewport_size();
                let (w, h) = (f32::from(vp.width), f32::from(vp.height));
                if w >= crate::host::MIN_NORMAL_WIDTH_PX && h >= crate::host::MIN_NORMAL_HEIGHT_PX {
                    let cw = w.clamp(crate::host::MIN_NORMAL_WIDTH_PX, crate::host::MAX_NORMAL_WIDTH_PX);
                    let ch = h.clamp(crate::host::MIN_NORMAL_HEIGHT_PX, crate::host::MAX_NORMAL_HEIGHT_PX);
                    self.shell_host.update_target_logical_size(cw, ch);
                    self.presenter.update_ui_prefs_async(move |prefs| {
                        prefs.normal_width = Some(cw);
                        prefs.normal_height = Some(ch);
                    });
                }
            }
            let (win_w, win_h) = match self.snapshot.density {
                WindowDensity::Normal => {
                    let prefs = self.presenter.load_ui_prefs();
                    (
                        prefs.normal_width.unwrap_or(480.0).clamp(crate::host::MIN_NORMAL_WIDTH_PX, crate::host::MAX_NORMAL_WIDTH_PX),
                        prefs.normal_height.unwrap_or(560.0).clamp(crate::host::MIN_NORMAL_HEIGHT_PX, crate::host::MAX_NORMAL_HEIGHT_PX),
                    )
                }
                WindowDensity::Mini => crate::host::window_size_for_density(WindowDensity::Mini),
            };
            self.shell_host.update_target_logical_size(win_w, win_h);
            window.resize(size(px(win_w), px(win_h)));
            self.shell_host.clamp_to_work_area(win_w, win_h);
            self.last_shown_at = Instant::now();
            self.preview_drawer_open = self.snapshot.density == WindowDensity::Normal;
            if self.preview_drawer_open {
                self.preview_open_seq = self.preview_open_seq.wrapping_add(1);
            }
            self.more_actions_open = false;
            self.type_filter_open = false;
            self.tag_filter_open = false;
            self.auto_load_pending_for_len = None;
            if self.snapshot.density == WindowDensity::Mini {
                self.focus_root(window, cx);
            }
        }

        if surface_changed {
            self.type_filter_open = false;
            self.tag_filter_open = false;
            self.more_actions_open = false;
            self.auto_load_pending_for_len = None;
            self.scrolled_past_top = false;
            self.scroll_handle.scroll_to_item(0, ScrollStrategy::Top);
        }

        if self.snapshot.cards.is_empty() {
            self.scrolled_past_top = false;
        }
        if self.snapshot.scroll_to_top_seq != self.last_scroll_to_top_seq {
            self.last_scroll_to_top_seq = self.snapshot.scroll_to_top_seq;
            self.scroll_handle.scroll_to_item(0, ScrollStrategy::Top);
            self.scrolled_past_top = false;
        }

        if !was_visible && self.snapshot.is_panel_visible {
            self.last_shown_at = Instant::now();
        }
        if self.snapshot.latest_capture_seq != self.last_capture_seq {
            self.last_capture_seq = self.snapshot.latest_capture_seq;
            if self.snapshot.is_panel_visible && self.last_capture_seq != 0 {
                if let Some(top_id) = self.snapshot.cards.first().map(|c| c.id.to_string()) {
                    self.new_card_flash_seq = self.new_card_flash_seq.wrapping_add(1);
                    let seq = self.new_card_flash_seq;
                    self.new_card_flash = Some((top_id, seq));
                    cx.spawn_in(window, async move |this, cx| {
                        cx.background_executor().timer(Duration::from_millis(ANIM_NEW_CARD_MS + 120)).await;
                        let _ = this.update(cx, |v, cx| {
                            if v.new_card_flash_seq == seq { v.new_card_flash = None; cx.notify(); }
                        });
                    }).detach();
                }
            }
        }

        if was_visible && !self.snapshot.is_panel_visible {
            if self.snapshot.density == WindowDensity::Normal {
                let vp = window.viewport_size();
                let (w, h) = (f32::from(vp.width), f32::from(vp.height));
                if w >= crate::host::MIN_NORMAL_WIDTH_PX && h >= crate::host::MIN_NORMAL_HEIGHT_PX {
                    let cw = w.clamp(crate::host::MIN_NORMAL_WIDTH_PX, crate::host::MAX_NORMAL_WIDTH_PX);
                    let ch = h.clamp(crate::host::MIN_NORMAL_HEIGHT_PX, crate::host::MAX_NORMAL_HEIGHT_PX);
                    self.shell_host.update_target_logical_size(cw, ch);
                    self.presenter.update_ui_prefs_async(move |prefs| {
                        prefs.normal_width = Some(cw);
                        prefs.normal_height = Some(ch);
                    });
                }
            }
            self.type_filter_open = false;
            self.tag_filter_open = false;
            self.context_menu = None;
            self.color_picker_item_id = None;
            self.shortcut_help_open = false;
            self.lightbox = None;
            self.share_modal = None;
            self.email_modal = None;
            self.ai_modal = None;
            self.focus_root(window, cx);
        }

        if !self.snapshot.is_panel_visible {
            self.image_cache.update(cx, |cache, cx| {
                if !cache.is_empty(cx) {
                    cache.clear(window, cx);
                }
            });
        }

        let loc = self.locale();
        let current_box_val = self.search_input.read(cx).value().to_string();
        if surface_changed || language_changed || current_box_val != expected_input {
            let placeholder = search_placeholder(self.snapshot.surface_mode, loc);
            self.suppress_search_change = true;
            self.search_input.update(cx, |input, cx| {
                input.set_placeholder(placeholder, window, cx);
                if input.value().as_ref() != expected_input {
                    input.set_value(expected_input, window, cx);
                }
            });
            self.suppress_search_change = false;
        }
        if language_changed {
            let tag_ph = hud_text(loc).ph_tag_filter_search;
            self.tag_filter_search.update(cx, |i, cx| i.set_placeholder(tag_ph, window, cx));
        }

        let next_preview_id = self.snapshot.preview.as_ref().map(|p| p.id.clone());
        let next_preview_text = self
            .snapshot
            .preview
            .as_ref()
            .map(|p| resolve_preview_display_text(p, loc))
            .unwrap_or_default();
        // Reset expanded state when switching item OR when underlying content / active transform changed
        // (fixes stuck preview text after smart transform, Edit Raw, or AI Replace Original).
        let source_text_changed = next_preview_text != self.last_preview_source_text;
        if self.expanded_preview_id != next_preview_id || source_text_changed {
            self.expanded_preview_id = None;
            self.last_preview_source_text = next_preview_text.clone();
        }
        if !self.snapshot.is_panel_visible {
            self.preview_sync_seq = self.preview_sync_seq.wrapping_add(1);
            self.last_synced_preview_id = None; crate::preview::highlighter::sync_preview_editor_language(&self.preview_textarea, &mut self.last_synced_preview_lang, None, cx);
            if !self.synced_preview_text.is_empty()
                || !self.last_preview_source_text.is_empty()
                || !self.preview_textarea.read(cx).value().is_empty()
            {
                self.synced_preview_text.clear();
                self.synced_preview_text.shrink_to_fit();
                self.last_preview_source_text.clear();
                self.last_preview_source_text.shrink_to_fit();
                self.preview_textarea.update(cx, |ta, cx| ta.set_value("", window, cx));
            }
        } else if self.preview_drawer_open && self.expanded_preview_id.is_none() && next_preview_text != self.synced_preview_text {
            let sync_now = self.synced_preview_text.is_empty() || next_preview_id == self.last_synced_preview_id;
            self.preview_sync_seq = self.preview_sync_seq.wrapping_add(1);
            let seq = self.preview_sync_seq;
            if sync_now {
                self.synced_preview_text = next_preview_text.clone();
                self.last_synced_preview_id = next_preview_id; crate::preview::highlighter::sync_preview_editor_language(&self.preview_textarea, &mut self.last_synced_preview_lang, self.snapshot.preview.as_ref().and_then(|p| p.code_language.as_deref()), cx);
                self.preview_textarea.update(cx, |ta, cx| ta.set_value(next_preview_text, window, cx));
            } else {
                cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(Duration::from_millis(45)).await;
                    let _ = this.update_in(cx, |v, w, cx| {
                        if v.preview_sync_seq == seq && v.preview_drawer_open && v.snapshot.is_panel_visible && v.expanded_preview_id.is_none() {
                            v.sync_preview_textarea_now(w, cx);
                        }
                    });
                }).detach();
            }
        }

        cx.notify();
    }

    pub(super) fn sync_preview_textarea_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.preview_sync_seq = self.preview_sync_seq.wrapping_add(1);
        let loc = self.locale();
        let next_id = self.snapshot.preview.as_ref().map(|p| p.id.clone());
        let next_text = self.snapshot.preview.as_ref().map(|p| resolve_preview_display_text(p, loc)).unwrap_or_default();
        if next_text != self.synced_preview_text {
            self.synced_preview_text = next_text.clone();
            self.last_synced_preview_id = next_id; crate::preview::highlighter::sync_preview_editor_language(&self.preview_textarea, &mut self.last_synced_preview_lang, self.snapshot.preview.as_ref().and_then(|p| p.code_language.as_deref()), cx);
            self.preview_textarea.update(cx, |ta, cx| ta.set_value(next_text, window, cx));
        }
    }

    pub(super) fn execute_shell_effects(&mut self, effects: Vec<ShellEffect>, window: &mut Window, cx: &mut Context<Self>) {
        for effect in effects {
            match effect {
                ShellEffect::HideWindow => self.shell_host.on_hide_window(),
                ShellEffect::TriggerForegroundAutoPaste => self.shell_host.on_trigger_foreground_auto_paste(),
                ShellEffect::ScrollToCardIndex(idx) => {
                    self.scroll_handle.scroll_to_item(idx, ScrollStrategy::Top);
                    cx.notify();
                }
                ShellEffect::FocusSearchInput => self.focus_search_box(window, cx),
                ShellEffect::ScheduleSearchCommit { seq, delay_ms } => {
                    cx.spawn_in(window, async move |this, cx| {
                        cx.background_executor().timer(Duration::from_millis(delay_ms)).await;
                        let _ = this.update_in(cx, |view, window, cx| {
                            view.dispatch_intent(PresenterAction::CommitDebouncedSearch { seq }, window, cx);
                        });
                    }).detach();
                }
                ShellEffect::OpenQuickNoteOverlay { item_id } => {
                    let existing = self.snapshot.cards.iter().find(|c| c.id.as_ref() == item_id.as_str())
                        .and_then(|c| c.user_note.clone()).unwrap_or_default();
                    self.open_note_overlay(item_id, existing, window, cx);
                }
                ShellEffect::OpenQuickTagOverlay { item_ids } => {
                    let existing_tags = item_ids.first()
                        .and_then(|id| self.snapshot.cards.iter().find(|c| c.id.as_ref() == id.as_str()))
                        .map(|c| c.tags.clone()).unwrap_or_default();
                    self.overlay_editor = None;
                    let loc = self.locale();
                    self.tag_picker = Some(TagPickerState::new(item_ids, &existing_tags, loc, window, cx, |view, w, cx| {
                        let added = view.tag_picker.as_mut().map(|p| p.add_draft_tokens(w, cx)).unwrap_or(false);
                        if added { cx.notify(); } else { view.handle_tag_picker_event(TagPickerEvent::Save, w, cx); }
                    }));
                    cx.notify();
                }
                ShellEffect::ToastFeedback { message } => self.show_toast(message, window, cx),
                ShellEffect::UndoToast { message, undo } => self.show_undo_toast(message, undo, window, cx),
            }
        }
    }

    pub(crate) fn show_toast(&mut self, message: String, window: &mut Window, cx: &mut Context<Self>) {
        self.set_toast_inner(message, None, 2600, window, cx);
    }

    pub(crate) fn show_undo_toast(&mut self, message: String, undo: UndoAction, window: &mut Window, cx: &mut Context<Self>) {
        self.set_toast_inner(message, Some(undo), 4000, window, cx);
    }

    fn set_toast_inner(&mut self, message: String, undo: Option<UndoAction>, duration_ms: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.toast_seq = self.toast_seq.wrapping_add(1);
        let seq = self.toast_seq;
        self.toast = Some(HudToastState {
            message: SharedString::from(message),
            undo,
        });
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(duration_ms)).await;
            let _ = this.update(cx, |view, cx| {
                if view.toast_seq == seq { view.toast = None; cx.notify(); }
            });
        }).detach();
    }

    pub(crate) fn close_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pending_delete_id = None;
        if let Some(m) = self.quick_note_modal.as_mut() {
            if m.color_panel_open {
                m.color_panel_open = false;
                cx.notify();
                return;
            }
        }
        if let Some(m) = self.quick_note_modal.as_ref().filter(|m| m.editing_item_id.is_none()) {
            let draft = m.textarea.read(cx).value().to_string();
            self.presenter.update_ui_prefs_async(move |prefs| {
                prefs.quick_note_draft = draft;
            });
        }
        let closed_lightbox = self.lightbox.take().is_some();
        if closed_lightbox {
            self.image_cache.update(cx, |cache, cx| {
                if !cache.is_empty(cx) {
                    cache.clear(window, cx);
                }
            });
        }
        let closed = closed_lightbox
            || self.shortcut_help_open
            || self.context_menu.take().is_some()
            || self.ai_modal.take().is_some()
            || self.share_modal.take().is_some()
            || self.email_modal.take().is_some()
            || self.quick_note_modal.take().is_some()
            || self.tag_picker.take().is_some()
            || self.overlay_editor.take().is_some()
            || self.color_picker_item_id.take().is_some();
        self.shortcut_help_open = false;
        if closed {
            self.share_seq = self.share_seq.wrapping_add(1);
            self.ai_seq = self.ai_seq.wrapping_add(1);
            self.focus_root(window, cx);
            cx.notify();
        }
    }

    pub(super) fn maybe_trigger_auto_load_more(&mut self, visible_end: usize, window: &mut Window, cx: &mut Context<Self>) {
        let total = self.snapshot.cards.len();
        if self.snapshot.has_more
            && total > 0
            && visible_end.saturating_add(8) >= total
            && self.auto_load_pending_for_len != Some(total)
        {
            self.auto_load_pending_for_len = Some(total);
            self.dispatch_intent(PresenterAction::LoadMore, window, cx);
        }
    }

}
