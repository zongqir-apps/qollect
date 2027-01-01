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
        if matches!(
            &action,
            PresenterAction::RecognizeItemOcr { .. }
                | PresenterAction::ShareItem { .. }
                | PresenterAction::SendItemEmail { .. }
                | PresenterAction::TestEmailRelayConnection { .. }
                | PresenterAction::OpenItemTarget { .. }
                | PresenterAction::RevealItemInFolder { .. }
        ) {
            let presenter = Arc::clone(&self.presenter);
            cx.spawn_in(window, async move |this, cx| {
                let outcome = cx.background_executor().spawn(async move { presenter.dispatch_async(action).await }).await;
                let _ = this.update_in(cx, |v, w, cx| v.apply_dispatch_outcome(outcome, w, cx));
            }).detach();
            return;
        }
        enqueue_coalesced_intent(&mut self.ephemeral.intent_queue, action);
        if self.ephemeral.intent_in_flight { return; }
        self.ephemeral.intent_in_flight = true;
        let presenter = Arc::clone(&self.presenter);
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let next = this.update(cx, |v, _| v.ephemeral.intent_queue.pop_front()).ok().flatten();
                let Some(act) = next else {
                    let _ = this.update(cx, |v, _| v.ephemeral.intent_in_flight = false);
                    break;
                };
                let p = Arc::clone(&presenter);
                let outcome = cx.background_executor().spawn(async move { p.dispatch_async(act).await }).await;
                if this.update_in(cx, |v, w, cx| v.apply_dispatch_outcome(outcome, w, cx)).is_err() {
                    break;
                }
            }
        }).detach();
    }

    fn apply_dispatch_outcome(
        &mut self, outcome: qollect_presenter::PresenterResult<(Arc<ViewSnapshot>, Vec<ShellEffect>)>,
        window: &mut Window, cx: &mut Context<Self>,
    ) {
        match outcome {
            Ok((snap, effects)) => {
                let has_hide = effects.iter().any(|e| matches!(e, ShellEffect::HideWindow));
                let has_auto_paste = effects.iter().any(|e| matches!(e, ShellEffect::TriggerForegroundAutoPaste));
                if has_auto_paste { self.shell_host.on_prepare_foreground_auto_paste(); }
                if has_hide { self.shell_host.on_hide_window(); }
                if has_auto_paste { self.shell_host.on_trigger_foreground_auto_paste(); }
                self.apply_snapshot(snap, window, cx);
                let deferred: Vec<ShellEffect> = effects.into_iter()
                    .filter(|e| !matches!(e, ShellEffect::HideWindow | ShellEffect::TriggerForegroundAutoPaste))
                    .collect();
                self.execute_shell_effects(deferred, window, cx);
            }
            Err(err) => {
                self.stream.auto_load_pending_for_len = None;
                self.show_err(err, window, cx);
            }
        }
    }

    pub(super) fn apply_snapshot(
        &mut self,
        next_snapshot: Arc<ViewSnapshot>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if next_snapshot.revision <= self.snapshot.revision {
            return;
        }
        let was_visible = self.snapshot.is_panel_visible;
        let prev_scale_pct = self.snapshot.ui_scale_pct;
        let language_changed = next_snapshot.language != self.snapshot.language;
        let surface_changed = next_snapshot.surface_mode != self.snapshot.surface_mode;
        let ui_scale_changed = next_snapshot.ui_scale_pct != self.snapshot.ui_scale_pct;
        let expected_input = next_snapshot.active_filter.input_query.clone();
        if Some(next_snapshot.cards.len()) != self.stream.auto_load_pending_for_len {
            self.stream.auto_load_pending_for_len = None;
        }
        if let Some(pct) = next_snapshot.glass_opacity_pct {
            self.glass_opacity = (pct.clamp(40, 100) as f32) / 100.0;
        }
        self.snapshot = next_snapshot;

        if ui_scale_changed {
            crate::theme::apply_ui_scale(self.snapshot.ui_scale_pct, cx);
        }

        if ui_scale_changed {
            let scale = crate::theme::ui_scale_factor(self.snapshot.ui_scale_pct);
            let prefs = self.presenter.load_ui_prefs();
            let (win_w, win_h) = crate::host::resolve_hud_window_size_scaled(
                prefs.normal_width,
                prefs.normal_height,
                scale,
            );
            self.shell_host.update_target_logical_size(win_w, win_h);
            if self.snapshot.is_panel_visible {
                self.shell_host.record_applied_scale_pct(self.snapshot.ui_scale_pct);
                let resize_seq = self.ephemeral.native_resize_seq.bump();
                if self.shell_host.supports_native_resize() {
                    // Defer Win32 SetWindowPos outside GPUI's active App::borrow_mut() scope:
                    // synchronous SetWindowPos dispatches WM_SIZE re-entrantly, which causes GPUI's
                    // on_resize -> handle.update -> app.try_borrow_mut() to fail with BorrowMutError
                    // and leaves Window.viewport_size stuck at the previous size.
                    let host = Arc::clone(&self.shell_host);
                    cx.spawn_in(window, async move |this, cx| {
                        let is_latest = this
                            .update(cx, |v, _| v.ephemeral.native_resize_seq.matches(resize_seq))
                            .unwrap_or(false);
                        if !is_latest {
                            return;
                        }
                        let _ = host.resize_and_clamp_native(win_w, win_h);
                        let _ = this.update_in(cx, |_, window, cx| {
                            window.bounds_changed(cx);
                        });
                    })
                    .detach();
                } else {
                    window.resize(size(px(win_w), px(win_h)));
                    self.shell_host.clamp_to_work_area(win_w, win_h);
                }
            }
        }

        if surface_changed {
            self.overlays.dismiss_popovers();
            self.overlays.color_picker_item_id = None;
            self.stream.reset_on_surface_change();
        }

        if self.snapshot.cards.is_empty() {
            self.stream.scrolled_past_top = false;
        }
        if self.snapshot.scroll_to_top_seq != self.ephemeral.last_scroll_to_top_seq {
            self.ephemeral.last_scroll_to_top_seq = self.snapshot.scroll_to_top_seq;
            self.stream.scroll_to_top();
        }

        if self.snapshot.latest_capture_seq != self.ephemeral.last_capture_seq {
            self.ephemeral.last_capture_seq = self.snapshot.latest_capture_seq;
            if self.snapshot.is_panel_visible && self.ephemeral.last_capture_seq != 0 {
                if let Some(top_id) = self.snapshot.cards.first().map(|c| c.id.to_string()) {
                    let seq = self.ephemeral.new_card_flash_seq.bump();
                    self.ephemeral.new_card_flash = Some((top_id, seq));
                    cx.spawn_in(window, async move |this, cx| {
                        cx.background_executor().timer(Duration::from_millis(ANIM_NEW_CARD_MS + 120)).await;
                        let _ = this.update(cx, |v, cx| {
                            if v.ephemeral.new_card_flash_seq.matches(seq) { v.ephemeral.new_card_flash = None; cx.notify(); }
                        });
                    }).detach();
                }
            }
        }

        let queue_active = self.snapshot.is_panel_visible
            && self.snapshot.queue_mode != PasteQueueMode::Off
            && !self.snapshot.selected_ids.is_empty();
        if queue_active && !self.shell_host.is_always_on_top() {
            self.shell_host.set_always_on_top(true);
            self.queue_auto_pinned = true;
        } else if !queue_active && self.queue_auto_pinned {
            self.shell_host.set_always_on_top(false);
            self.queue_auto_pinned = false;
        }

        if self.snapshot.data_cleared_seq != self.ephemeral.last_data_cleared_seq {
            self.ephemeral.last_data_cleared_seq = self.snapshot.data_cleared_seq;
            self.overlays.dismiss_for_data_clear();
            self.preview.open = false;
            self.image_cache.update(cx, |cache, cx| {
                if !cache.is_empty(cx) {
                    cache.clear(window, cx);
                }
            });
            self.search.tag_filter_input.update(cx, |inp, cx| inp.set_value("", window, cx));
        }

        if was_visible && !self.snapshot.is_panel_visible {
            if let Some(m) = self.overlays.modal.quick_note().filter(|m| m.editing_item_id.is_none()) {
                let draft = m.textarea.read(cx).value().to_string();
                self.presenter.update_ui_prefs_async(move |prefs| {
                    prefs.quick_note_draft = draft;
                });
            }
            if let Some((x, y)) = self.presenter.system_port().last_hud_position() {
                let prefs = self.presenter.load_ui_prefs();
                if prefs.last_hud_x != Some(x) || prefs.last_hud_y != Some(y) {
                    self.presenter.update_ui_prefs_async(move |p| {
                        p.last_hud_x = Some(x);
                        p.last_hud_y = Some(y);
                    });
                }
            }
            self.save_hud_viewport_size(window, prev_scale_pct);
            self.stream.clear_pointer_state();
            let had_lightbox = self.overlays.dismiss_for_hide();
            self.search.reset_on_hide();
            if self.preview.open {
                self.preview.open = false;
                self.preview.find_open = false;
                self.overlays.more_actions_open = false;
                self.dispatch_intent(PresenterAction::SetPreviewOpen(false), window, cx);
            }
            self.focus_root(window, cx);
            let seq = self.ephemeral.image_cache_clear.bump();
            let delay = self.hidden_image_cache_grace;
            if had_lightbox || delay.is_zero() {
                self.image_cache.update(cx, |cache, cx| {
                    if !cache.is_empty(cx) {
                        cache.clear(window, cx);
                    }
                });
            } else {
                cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(delay).await;
                    let _ = this.update_in(cx, |view, window, cx| {
                        if view.ephemeral.image_cache_clear.matches(seq)
                            && !view.snapshot.is_panel_visible
                            && !view.shell_host.is_native_hud_visible()
                        {
                            view.image_cache.update(cx, |cache, cx| {
                                if !cache.is_empty(cx) {
                                    cache.clear(window, cx);
                                }
                            });
                        }
                    });
                })
                .detach();
            }
        } else if self.snapshot.is_panel_visible {
            self.ephemeral.image_cache_clear.bump();
        }

        let loc = self.locale();
        let has_queued_search = self.ephemeral.intent_queue.iter().any(|a| matches!(a, PresenterAction::UpdateSearchInput(_)));
        let current_box_val = self.search.input.read(cx).value().to_string();
        if surface_changed || language_changed || (!has_queued_search && current_box_val != expected_input) {
            let placeholder = search_placeholder(self.snapshot.surface_mode, loc);
            self.search.set_value_silently(expected_input, Some(placeholder), window, cx);
        }
        if language_changed {
            let tag_ph = hud_text(loc).ph_tag_filter_search;
            let find_ph = hud_text(loc).ph_preview_find;
            self.search.tag_filter_input.update(cx, |i, cx| i.set_placeholder(tag_ph, window, cx));
            self.preview.find_input.update(cx, |i, cx| i.set_placeholder(find_ph, window, cx));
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
        let source_text_changed = next_preview_text != self.preview.last_source_text;
        if next_preview_id != self.preview.last_synced_id {
            self.preview.find_idx = 0;
        }
        if self.preview.expanded_id != next_preview_id || source_text_changed {
            self.preview.expanded_id = None;
            self.preview.last_source_text = next_preview_text.clone();
        }
        if !self.snapshot.is_panel_visible {
            self.ephemeral.preview_sync.bump();
            self.preview.clear_for_hidden_panel(window, cx);
        } else if self.preview.open && self.preview.expanded_id.is_none() && next_preview_text != self.preview.synced_text {
            let sync_now = self.preview.synced_text.is_empty() || next_preview_id == self.preview.last_synced_id;
            let seq = self.ephemeral.preview_sync.bump();
            if sync_now {
                let code_lang = self.snapshot.preview.as_ref().and_then(|p| p.code_language.as_deref());
                self.preview.apply_editor_value(next_preview_id, next_preview_text, code_lang, window, cx);
            } else {
                cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(Duration::from_millis(45)).await;
                    let _ = this.update_in(cx, |v, w, cx| {
                        if v.ephemeral.preview_sync.matches(seq) && v.preview.open && v.snapshot.is_panel_visible && v.preview.expanded_id.is_none() {
                            v.sync_preview_textarea_now(w, cx);
                        }
                    });
                }).detach();
            }
        }

        cx.notify();
    }

    fn save_hud_viewport_size(&self, window: &Window, viewport_scale_pct: u8) {
        let (vp, pad2, scale) = (window.viewport_size(), self.shell_host.transparent_shadow_pad_dip() * 2.0, crate::theme::ui_scale_factor(viewport_scale_pct));
        let (base_w, base_h) = ((f32::from(vp.width) - pad2).max(0.0) / scale, (f32::from(vp.height) - pad2).max(0.0) / scale);
        if base_w >= crate::host::MIN_HUD_WIDTH_PX - 2.0 && base_h >= crate::host::MIN_HUD_HEIGHT_PX - 2.0 {
            let cw = base_w.clamp(crate::host::MIN_HUD_WIDTH_PX, crate::host::MAX_HUD_WIDTH_PX);
            let ch = base_h.clamp(crate::host::MIN_HUD_HEIGHT_PX, crate::host::MAX_HUD_HEIGHT_PX);
            let cur_scale = crate::theme::ui_scale_factor(self.snapshot.ui_scale_pct);
            self.shell_host.update_target_logical_size((cw * cur_scale).round(), (ch * cur_scale).round());
            self.presenter.update_ui_prefs_async(move |prefs| {
                prefs.normal_width = Some(cw);
                prefs.normal_height = Some(ch);
            });
        }
    }

    pub(crate) fn sync_preview_textarea_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ephemeral.preview_sync.bump();
        let loc = self.locale();
        let next_id = self.snapshot.preview.as_ref().map(|p| p.id.clone());
        let next_text = self.snapshot.preview.as_ref().map(|p| resolve_preview_display_text(p, loc)).unwrap_or_default();
        if next_text != self.preview.synced_text {
            let code_lang = self.snapshot.preview.as_ref().and_then(|p| p.code_language.as_deref());
            self.preview.apply_editor_value(next_id, next_text, code_lang, window, cx);
        }
    }

    pub(super) fn execute_shell_effects(&mut self, effects: Vec<ShellEffect>, window: &mut Window, cx: &mut Context<Self>) {
        for effect in effects {
            match effect {
                ShellEffect::HideWindow => self.shell_host.on_hide_window(),
                ShellEffect::TriggerForegroundAutoPaste => self.shell_host.on_trigger_foreground_auto_paste(),
                ShellEffect::ScrollToCardIndex(idx) => {
                    self.stream.scroll_handle.scroll_to_item(idx, ScrollStrategy::Top);
                    cx.notify();
                }
                ShellEffect::EnsureCardVisible(idx) => {
                    self.stream.scroll_handle.scroll_to_item(idx, ScrollStrategy::Nearest);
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
                    let loc = self.locale();
                    let picker = TagPickerState::new(item_ids, &existing_tags, loc, window, cx, |view, w, cx| {
                        let added = view.overlays.modal.tag_picker_mut().map(|p| p.add_draft_tokens(w, cx)).unwrap_or(false);
                        if added { cx.notify(); } else { view.handle_tag_picker_event(TagPickerEvent::Save, w, cx); }
                    });
                    self.overlays.open_modal(ActiveModal::TagPicker(picker));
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
        let seq = self.ephemeral.toast_seq.bump();
        self.ephemeral.toast = Some(HudToastState {
            message: SharedString::from(message),
            undo,
        });
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(duration_ms)).await;
            let _ = this.update(cx, |view, cx| {
                if view.ephemeral.toast_seq.matches(seq) { view.ephemeral.toast = None; cx.notify(); }
            });
        }).detach();
    }

    pub(crate) fn close_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ephemeral.pending_delete_id = None;
        if self.overlays.modal.email().is_some_and(|m| m.is_sending) {
            self.show_toast(
                qollect_presenter::email_text(self.locale()).sending_wait.into(),
                window,
                cx,
            );
            return;
        }
        if let Some(m) = self.overlays.modal.quick_note_mut() {
            if m.color_panel_open {
                m.color_panel_open = false;
                cx.notify();
                return;
            }
        }
        if let Some(m) = self.overlays.modal.quick_note().filter(|m| m.editing_item_id.is_none()) {
            let draft = m.textarea.read(cx).value().to_string();
            self.presenter.update_ui_prefs_async(move |prefs| {
                prefs.quick_note_draft = draft;
            });
        }
        if let Some(m) = self.overlays.modal.ai_mut() {
            m.cancel_in_flight();
        }
        let (closed, taken_lb) = self.overlays.clear_active_overlays();
        if let Some(lb) = taken_lb {
            self.evict_lightbox_raw_image(lb, window, cx);
        }
        if closed {
            self.ephemeral.share.bump();
            self.ephemeral.ai.bump();
            self.focus_root(window, cx);
            cx.notify();
        }
    }

    pub(super) fn maybe_trigger_auto_load_more(&mut self, visible_end: usize, window: &mut Window, cx: &mut Context<Self>) {
        let total = self.snapshot.cards.len();
        if self.snapshot.has_more
            && total > 0
            && visible_end.saturating_add(8) >= total
            && self.stream.auto_load_pending_for_len != Some(total)
        {
            self.stream.auto_load_pending_for_len = Some(total);
            self.dispatch_intent(PresenterAction::LoadMore, window, cx);
        }
    }

    #[cfg(test)]
    pub(crate) fn last_shown_at(&self) -> Instant {
        self.last_shown_at
    }

    #[cfg(test)]
    pub(crate) fn apply_snapshot_for_test(
        &mut self,
        next_snapshot: Arc<ViewSnapshot>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_snapshot(next_snapshot, window, cx);
    }

}
