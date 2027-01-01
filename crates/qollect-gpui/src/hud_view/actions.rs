use super::*;

impl QollectHudView {
    pub(crate) fn run_tokio_bg<T: Send + 'static>(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        fut: impl std::future::Future<Output = T> + Send + 'static,
        on_done: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let out = cx.background_executor().spawn(fut).await;
            let _ = this.update_in(cx, |v, w, cx| on_done(v, out, w, cx));
        })
        .detach();
    }

    pub(super) fn copy_text_with_toast(&self, text: String, msg: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let presenter = Arc::clone(&self.presenter);
        self.run_tokio_bg(window, cx, async move { presenter.copy_plain_text_async(text).await }, move |v, _, w, cx| {
            v.show_toast(msg.to_string(), w, cx);
        });
    }

    pub(super) fn open_note_overlay(&mut self, item_id: String, initial_text: String, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(hud_text(self.locale()).ph_inline_note).default_value(initial_text));
        let id_for_sub = item_id.clone();
        let sub = cx.subscribe_in(&input, window, move |this, state, event: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = event {
                let raw = state.read(cx).value().to_string();
                this.commit_note_overlay(id_for_sub.clone(), raw, window, cx);
            }
        });
        input.update(cx, |inp, cx| inp.focus(window, cx));
        self.overlays.open_modal(ActiveModal::NoteEditor(ItemNoteInlineEditor { item_id, input, _subscription: sub }));
        cx.notify();
    }

    pub(crate) fn commit_note_overlay(&mut self, item_id: String, raw: String, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.overlays.modal, ActiveModal::NoteEditor(_)) {
            self.overlays.modal = ActiveModal::None;
        }
        let note = (!raw.trim().is_empty()).then_some(raw);
        self.dispatch_intent(PresenterAction::UpdateItemNote { item_id, note }, window, cx);
        self.focus_root(window, cx);
        cx.notify();
    }

    pub(super) fn handle_tag_picker_event(&mut self, ev: TagPickerEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            TagPickerEvent::Close => { self.overlays.modal.take_tag_picker(); self.focus_root(window, cx); cx.notify(); }
            TagPickerEvent::ToggleTag(tag) | TagPickerEvent::PromoteAiTag(tag) => {
                if let Some(p) = self.overlays.modal.tag_picker_mut() { p.toggle_tag(&tag); cx.notify(); }
            }
            TagPickerEvent::TriggerAiAutoTag => {
                if let Some(id) = self.overlays.modal.tag_picker().and_then(|p| p.item_ids.first().cloned()) {
                    self.overlays.modal.take_tag_picker();
                    self.focus_root(window, cx);
                    self.trigger_ai_tags_for_item_id(id, window, cx);
                }
            }
            TagPickerEvent::Save => {
                if let Some(picker) = self.overlays.modal.take_tag_picker() {
                    let tags = picker.build_final_tags(cx);
                    if picker.is_batch_mode {
                        self.dispatch_intent(PresenterAction::BatchAddItemTags { item_ids: picker.item_ids, tags }, window, cx);
                    } else if let Some(item_id) = picker.item_ids.into_iter().next() {
                        self.dispatch_intent(PresenterAction::SetItemTags { item_id, tags }, window, cx);
                    }
                    self.focus_root(window, cx);
                    cx.notify();
                }
            }
        }
    }

    pub(super) fn handle_tag_filter_event(&mut self, ev: TagFilterEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            TagFilterEvent::ToggleTag(tag) => self.dispatch_intent(PresenterAction::ToggleTagFilter(tag), window, cx),
            TagFilterEvent::ToggleMatchMode => self.dispatch_intent(PresenterAction::ToggleTagMatchMode, window, cx),
            TagFilterEvent::ClearTags => self.dispatch_intent(PresenterAction::ClearTagFilters, window, cx),
        }
    }

    pub(super) fn open_quick_note_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let draft = self.presenter.load_ui_prefs().quick_note_draft;
        self.open_text_editor_modal(None, draft, window, cx);
    }

    pub(crate) fn open_text_editor_modal(&mut self, editing_item_id: Option<String>, initial_text: String, window: &mut Window, cx: &mut Context<Self>) {
        let textarea = cx.new(|cx| TextareaState::new(window, cx).soft_wrap(true).placeholder(hud_text(self.locale()).ph_quick_note_text).default_value(initial_text));
        textarea.update(cx, |ta, cx| ta.focus(window, cx));
        self.overlays.open_modal(ActiveModal::QuickNote(QuickNoteModal { editing_item_id, textarea, theme: self.last_quick_note_theme, color_panel_open: false }));
        cx.notify();
    }

    pub(crate) fn submit_quick_note_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(modal) = self.overlays.modal.quick_note() else { return; };
        let content = modal.textarea.read(cx).value().to_string();
        if content.trim().is_empty() { return; }
        let editing_id = modal.editing_item_id.clone();
        let is_new = editing_id.is_none();
        let card_bg = modal.theme.card_bg_id().map(ToString::to_string);
        let action = if let Some(item_id) = editing_id {
            PresenterAction::UpdateItemContent { item_id, content }
        } else {
            PresenterAction::CreateQuickNote { content, card_bg, auto_favorite: true }
        };
        let presenter = Arc::clone(&self.presenter);
        self.run_tokio_bg(window, cx, async move { presenter.dispatch_async(action).await }, move |view, outcome, window, cx| match outcome {
            Ok((snap, effects)) => {
                if matches!(view.overlays.modal, ActiveModal::QuickNote(_)) {
                    view.overlays.modal = ActiveModal::None;
                }
                if is_new {
                    view.presenter.update_ui_prefs_async(|prefs| prefs.quick_note_draft.clear());
                }
                view.apply_snapshot(snap, window, cx);
                view.execute_shell_effects(effects, window, cx);
                view.focus_root(window, cx);
                cx.notify();
            }
            Err(err) => {
                let loc = view.locale();
                view.show_toast(qollect_presenter::i18n::hud::save_failed(loc, &err.localized(loc)), window, cx);
            }
        });
    }

    pub(crate) fn open_share_modal_for_item(
        &mut self, item_id: String, summary: String, window: &mut Window, cx: &mut Context<Self>,
    ) {
        let seq = self.ephemeral.share.bump();
        self.overlays.open_modal(ActiveModal::Share(ShareModalState::loading(seq, item_id.clone(), summary)));
        self.focus_root(window, cx);
        cx.notify();
        let presenter = Arc::clone(&self.presenter);
        self.run_tokio_bg(window, cx, async move { presenter.prepare_share_modal_async(item_id).await }, move |view, res, _, cx| {
            let loc = view.locale();
            if let Some(modal) = view.overlays.modal.share_mut().filter(|m| m.seq == seq) {
                modal.phase = ShareModalState::phase_from_prepared(res, loc); cx.notify();
            }
        });
    }

    pub(super) fn handle_share_modal_event(&mut self, ev: ShareModalEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            ShareModalEvent::Close => { self.ephemeral.share.bump(); self.overlays.modal = ActiveModal::None; self.focus_root(window, cx); cx.notify(); }
            ShareModalEvent::OpenSettings => { self.ephemeral.share.bump(); self.overlays.modal = ActiveModal::None; if let Some(ref h) = self.settings_handles { h.open_or_focus(cx); } cx.notify(); }
            ShareModalEvent::CopyPayload => { if let Some((val, msg)) = self.overlays.modal.share().and_then(|m| m.copy_payload(self.locale())) { self.copy_text_with_toast(val, msg, window, cx); } }
            ShareModalEvent::ConfirmCloudUpload => {
                let seq = self.ephemeral.share.bump();
                let Some(modal) = self.overlays.modal.share_mut() else { return };
                let (item_id, presenter) = (modal.item_id.clone(), Arc::clone(&self.presenter));
                modal.seq = seq; modal.phase = ShareModalPhase::Uploading; cx.notify();
                self.run_tokio_bg(window, cx, async move { presenter.upload_share_item_async(item_id).await }, move |view, res, _, cx| {
                    let loc = view.locale();
                    if let Some(m) = view.overlays.modal.share_mut().filter(|m| m.seq == seq) { m.phase = ShareModalState::phase_from_prepared(res, loc); cx.notify(); }
                });
            }
        }
    }

    pub(crate) fn arm_or_confirm_delete(
        &mut self,
        specific_id: Option<String>,
        from_context_menu: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = specific_id.clone().unwrap_or_else(|| {
            if !self.snapshot.selected_ids.is_empty() {
                format!("__batch_{}", self.snapshot.selected_ids.len())
            } else {
                self.snapshot
                    .focused_index
                    .and_then(|idx| self.snapshot.cards.get(idx))
                    .map(|c| c.id.to_string())
                    .or_else(|| self.snapshot.preview.as_ref().map(|p| p.id.clone()))
                    .unwrap_or_else(|| "__focused".into())
            }
        });
        if self.ephemeral.pending_delete_id.as_deref() == Some(key.as_str()) {
            self.ephemeral.pending_delete_id = None;
            self.overlays.context_menu = None;
            match specific_id {
                Some(item_id) => self.dispatch_intent(PresenterAction::DeleteItem { item_id }, window, cx),
                None => self.dispatch_intent(PresenterAction::DeleteFocusedOrSelected, window, cx),
            }
            return;
        }
        let seq = self.ephemeral.pending_delete.bump();
        self.ephemeral.pending_delete_id = Some(key);
        if !from_context_menu {
            self.show_toast(hud_text(self.locale()).toast_delete_confirm.to_string(), window, cx);
        }
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(2600)).await;
            let _ = this.update(cx, |v, cx| {
                if v.ephemeral.pending_delete.matches(seq) {
                    v.ephemeral.pending_delete_id = None;
                    cx.notify();
                }
            });
        }).detach();
    }

    pub(crate) fn open_ai_assistant_for_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.snapshot.preview.as_ref() else { return };
        if p.item_type == "file" {
            self.show_toast(hud_text(self.locale()).toast_ai_file_unsupported.to_string(), window, cx);
            return;
        }
        let source = if p.item_type == "image" {
            p.ocr_text.clone().unwrap_or_default()
        } else {
            p.body_text.clone()
        };
        if source.trim().is_empty() {
            self.show_toast(hud_text(self.locale()).toast_ai_no_text.to_string(), window, cx);
            return;
        }
        let seq = self.ephemeral.ai.bump();
        let item_id = p.id.clone();
        let loc = self.locale();
        let modal = AiModalState::new(seq, item_id, source, loc, window, cx, |view, w, cx| {
            view.handle_ai_modal_event(AiModalEvent::RunCustom, w, cx);
        });
        self.overlays.open_modal(ActiveModal::Ai(modal));
        cx.notify();
    }

    fn run_ai_modal_task(&mut self, preset: &'static str, custom: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let seq = self.ephemeral.ai.bump();
        let Some(m) = self.overlays.modal.ai_mut() else { return };
        m.cancel_in_flight();
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        m.seq = seq;
        m.active_preset = preset;
        m.last_custom_prompt = custom.clone();
        m.is_loading = true;
        m.cancel_flag = Some(Arc::clone(&cancel));
        m.error = None;
        m.set_output(Some(String::new()), window, cx);
        let source = m.source_text.clone();
        let presenter = Arc::clone(&self.presenter);
        let buf = Arc::new(parking_lot::Mutex::new(String::new()));
        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (buf_poll, done_poll) = (Arc::clone(&buf), Arc::clone(&done));
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let mut last_len = 0usize;
            while !done_poll.load(std::sync::atomic::Ordering::Relaxed) {
                cx.background_executor().timer(Duration::from_millis(55)).await;
                let cur = buf_poll.lock().clone();
                if cur.len() != last_len {
                    last_len = cur.len();
                    let keep = this.update_in(cx, |v, w, cx| {
                        let Some(modal) = v.overlays.modal.ai_mut().filter(|m| m.seq == seq && m.is_loading) else { return false };
                        modal.set_output(Some(cur), w, cx);
                        cx.notify();
                        true
                    }).unwrap_or(false);
                    if !keep { break; }
                }
            }
        }).detach();
        self.run_tokio_bg(window, cx, async move {
            let res = presenter.run_ai_assistant_stream_async(source, preset, custom, cancel, move |delta| {
                buf.lock().push_str(delta);
            }).await;
            done.store(true, std::sync::atomic::Ordering::Relaxed);
            res
        }, move |v, res, w, cx| {
            let Some(modal) = v.overlays.modal.ai_mut().filter(|m| m.seq == seq) else { return };
            modal.is_loading = false;
            modal.cancel_flag = None;
            match res {
                Ok(out) => modal.set_output(Some(out), w, cx),
                Err(e) => {
                    let msg = e.localized(qollect_presenter::Locale::from_tag(&v.snapshot.language));
                    if !msg.contains("Cancelled") { modal.error = Some(msg); }
                    if modal.output.as_deref().is_some_and(|s| s.trim().is_empty()) { modal.output = None; }
                }
            }
            cx.notify();
        });
    }

    pub(super) fn handle_ai_modal_event(&mut self, ev: AiModalEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            AiModalEvent::Close => {
                if let Some(m) = self.overlays.modal.ai_mut() { m.cancel_in_flight(); }
                self.ephemeral.ai.bump();
                self.overlays.modal = ActiveModal::None;
                self.focus_root(window, cx);
                cx.notify();
            }
            AiModalEvent::Cancel => {
                if let Some(m) = self.overlays.modal.ai_mut() {
                    m.cancel_in_flight();
                    if m.output.as_deref().is_some_and(|s| s.trim().is_empty()) { m.output = None; }
                }
                self.ephemeral.ai.bump();
                cx.notify();
            }
            AiModalEvent::RunPreset(key) => self.run_ai_modal_task(key, None, window, cx),
            AiModalEvent::RunCustom => {
                let custom = self.overlays.modal.ai().map(|m| m.prompt_input.read(cx).value().trim().to_string()).filter(|s| !s.is_empty());
                if let Some(instr) = custom {
                    self.run_ai_modal_task("custom", Some(instr), window, cx);
                } else {
                    let active = self.overlays.modal.ai().map(|m| m.active_preset).unwrap_or("extract");
                    self.run_ai_modal_task(active, None, window, cx);
                }
            }
            AiModalEvent::Retry => {
                if let Some((preset, custom)) = self.overlays.modal.ai().map(|m| (m.active_preset, m.last_custom_prompt.clone())) {
                    self.run_ai_modal_task(preset, custom, window, cx);
                }
            }
            AiModalEvent::CopyOutput => {
                if let Some((_, out)) = self.live_ai_output(cx) {
                    self.copy_text_with_toast(out, hud_text(self.locale()).toast_ai_copied, window, cx);
                }
            }
            AiModalEvent::ReplaceOriginal => {
                if let Some((item_id, out)) = self.live_ai_output(cx) {
                    self.overlays.modal = ActiveModal::None;
                    self.dispatch_intent(PresenterAction::UpdateItemContent { item_id, content: out }, window, cx);
                    self.show_toast(hud_text(self.locale()).toast_ai_replaced.to_string(), window, cx);
                    self.focus_root(window, cx);
                }
            }
            AiModalEvent::SaveAsFavorite => {
                if let Some((_, out)) = self.live_ai_output(cx) {
                    self.overlays.modal = ActiveModal::None;
                    self.dispatch_intent(PresenterAction::CreateQuickNote { content: out, card_bg: Some("sky".into()), auto_favorite: true }, window, cx);
                    self.show_toast(hud_text(self.locale()).toast_ai_saved_fav.to_string(), window, cx);
                    self.focus_root(window, cx);
                }
            }
        }
    }

    fn live_ai_output(&self, cx: &App) -> Option<(String, String)> {
        self.overlays.modal.ai().filter(|m| m.output.is_some()).and_then(|m| {
            let text = m.output_textarea.read(cx).value().to_string();
            (!text.trim().is_empty()).then(|| (m.item_id.clone(), text))
        })
    }

    pub(crate) fn trigger_ai_tags_for_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.snapshot.preview.as_ref().map(|p| p.id.clone()) {
            self.trigger_ai_tags_for_item_id(id, window, cx);
        }
    }

    fn trigger_ai_tags_for_item_id(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ephemeral.in_flight_ai_tag_ids.insert(id.clone()) {
            self.show_toast(hud_text(self.locale()).toast_ai_tags_busy.to_string(), window, cx);
            return;
        }
        self.show_toast(hud_text(self.locale()).toast_ai_tags_running.to_string(), window, cx);
        let presenter = Arc::clone(&self.presenter);
        let id_done = id.clone();
        self.run_tokio_bg(window, cx, async move { presenter.generate_ai_tags_async(id).await }, move |v, res, w, cx| {
            v.ephemeral.in_flight_ai_tag_ids.remove(&id_done);
            match res {
                Ok(tags) => {
                    v.show_toast(qollect_presenter::i18n::hud::ai_tags_generated(v.locale(), tags.len()), w, cx);
                    v.dispatch_intent(PresenterAction::RefreshFromCore, w, cx);
                }
                Err(e) => v.show_err(e, w, cx),
            }
        });
    }

    pub(crate) fn trigger_ocr_for_item_id(&mut self, item_id: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ephemeral.in_flight_ocr_ids.insert(item_id.clone()) {
            self.show_toast(hud_text(self.locale()).toast_ocr_busy.to_string(), window, cx);
            return;
        }
        self.show_toast(hud_text(self.locale()).toast_ocr_running.to_string(), window, cx);
        let presenter = Arc::clone(&self.presenter);
        let id_done = item_id.clone();
        self.run_tokio_bg(window, cx, async move { presenter.dispatch_async(PresenterAction::RecognizeItemOcr { item_id }).await }, move |v, outcome, w, cx| {
            v.ephemeral.in_flight_ocr_ids.remove(&id_done);
            match outcome {
                Ok((snap, effects)) => { v.apply_snapshot(snap, w, cx); v.execute_shell_effects(effects, w, cx); }
                Err(err) => v.show_err(err, w, cx),
            }
            cx.notify();
        });
    }

    pub(super) fn evict_lightbox_raw_image(&mut self, lb: LightboxState, window: &mut Window, cx: &mut Context<Self>) {
        if !lb.should_evict_raw_on_close() {
            return;
        }
        let res = gpui_kit::Resource::from(PathBuf::from(&lb.image_path));
        self.image_cache.update(cx, |cache, cx| cache.remove(&res, window, cx));
    }

    pub(crate) fn open_lightbox_for_item(
        &mut self, item_id: String, image_path: String, thumb_path: Option<String>,
        window: &mut Window, cx: &mut Context<Self>,
    ) {
        let gallery = self.visible_image_gallery();
        let pos = gallery.iter().position(|(id, _, _)| id == &item_id).unwrap_or(0);
        let total = gallery.len().max(1);
        self.overlays.open_modal(ActiveModal::Lightbox(
            LightboxState::new(item_id, image_path)
                .with_thumbnail(thumb_path)
                .with_gallery_pos(pos, total),
        ));
        self.focus_root(window, cx);
        cx.notify();
    }

    fn visible_image_gallery(&self) -> Vec<(String, String, Option<String>)> {
        self.snapshot.cards.iter().filter(|c| c.item_type == "image").filter_map(|c| {
            let raw = c.raw_image_path.clone().or_else(|| c.thumbnail_path.clone()).filter(|p| !p.trim().is_empty())?;
            let thumb = c.thumbnail_path.clone().filter(|p| !p.trim().is_empty());
            Some((c.id.to_string(), raw, thumb))
        }).collect()
    }

    fn step_lightbox_image(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let gallery = self.visible_image_gallery();
        if gallery.len() <= 1 { return; }
        let Some(prev) = self.overlays.modal.take_lightbox() else { return };
        let cur = gallery.iter().position(|(id, _, _)| id == &prev.item_id).unwrap_or(prev.image_pos.min(gallery.len() - 1));
        let next_pos = (cur as isize + delta).rem_euclid(gallery.len() as isize) as usize;
        let (id, raw, thumb) = gallery[next_pos].clone();
        self.evict_lightbox_raw_image(prev, window, cx);
        self.overlays.open_modal(ActiveModal::Lightbox(
            LightboxState::new(id, raw).with_thumbnail(thumb).with_gallery_pos(next_pos, gallery.len()),
        ));
    }

    pub(super) fn handle_lightbox_event(&mut self, ev: LightboxEvent, window: &mut Window, cx: &mut Context<Self>) {
        let vp = window.viewport_size();
        if let Some(lb) = self.overlays.modal.lightbox_mut() {
            match lb.apply_local_event(ev, f32::from(vp.width), f32::from(vp.height)) {
                LightboxLocalOutcome::Updated => { cx.notify(); return; }
                LightboxLocalOutcome::Ignored => return,
                LightboxLocalOutcome::Unhandled => {}
            }
        }
        match ev {
            LightboxEvent::Close | LightboxEvent::BackdropClick => {
                if let Some(lb) = self.overlays.modal.take_lightbox() {
                    self.evict_lightbox_raw_image(lb, window, cx);
                }
                self.focus_root(window, cx);
            }
            LightboxEvent::PrevImage => self.step_lightbox_image(-1, window, cx),
            LightboxEvent::NextImage => self.step_lightbox_image(1, window, cx),
            LightboxEvent::RevealInFolder => {
                if let Some(id) = self.overlays.modal.lightbox().map(|l| l.item_id.clone()) {
                    self.dispatch_intent(PresenterAction::RevealItemInFolder { item_id: id }, window, cx);
                }
            }
            LightboxEvent::SaveCopy => {
                if let Some(path) = self.overlays.modal.lightbox().map(|l| l.image_path.clone()) {
                    self.save_image_to_downloads(path, window, cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    pub(crate) fn save_image_to_downloads(&self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let presenter = Arc::clone(&self.presenter);
        self.run_tokio_bg(window, cx, async move { presenter.save_image_copy_and_reveal_sync(&path) }, |v, res, w, cx| match res {
            Ok(name) => v.show_toast(qollect_presenter::i18n::hud::saved_image_to_downloads(v.locale(), &name), w, cx),
            Err(e) => v.show_err(e, w, cx),
        });
    }

    pub(super) fn handle_multi_select_event(&mut self, ev: MultiSelectBarEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            MultiSelectBarEvent::PasteNextInQueue => self.dispatch_intent(PresenterAction::ConfirmPaste { plain_text_only: false }, window, cx),
            MultiSelectBarEvent::MergePaste => self.dispatch_intent(PresenterAction::CopyMergedSelected { separator: None }, window, cx),
            MultiSelectBarEvent::MergeAsNote => self.dispatch_intent(PresenterAction::MergeSelectedAsQuickNote { separator: None }, window, cx),
            MultiSelectBarEvent::CycleQueue => self.dispatch_intent(PresenterAction::CyclePasteQueueMode, window, cx),
            MultiSelectBarEvent::BatchFavorite => {
                let ids = self.snapshot.selected_ids.clone();
                if !ids.is_empty() {
                    let all_fav = ids.iter().all(|id| {
                        self.snapshot
                            .cards
                            .iter()
                            .find(|c| c.id.as_ref() == id.as_str())
                            .is_some_and(|c| c.is_collection_favorite)
                    });
                    self.dispatch_intent(
                        PresenterAction::BatchSetFavorite {
                            item_ids: ids,
                            favorite: !all_fav,
                        },
                        window,
                        cx,
                    );
                }
            }
            MultiSelectBarEvent::BatchTag => self.dispatch_intent(PresenterAction::RequestQuickTag, window, cx),
            MultiSelectBarEvent::BatchDelete => self.arm_or_confirm_delete(None, false, window, cx),
            MultiSelectBarEvent::ClearSelection => { self.ephemeral.pending_delete_id = None; self.dispatch_intent(PresenterAction::ClearSelection, window, cx); }
        }
    }

    pub(crate) fn expand_truncated_preview(&mut self, item_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let presenter = Arc::clone(&self.presenter);
        let id_load = item_id.clone();
        self.run_tokio_bg(window, cx, async move { presenter.load_full_item_content_async(id_load).await }, move |v, res, w, cx| match res {
            Ok(full) => {
                v.preview.expanded_id = Some(item_id);
                v.preview.synced_text = full.clone();
                v.preview.textarea.update(cx, |ta, cx| ta.set_value(full, w, cx));
                cx.notify();
            }
            Err(e) => v.show_err(e, w, cx),
        });
    }

    pub(super) fn handle_context_menu_command(
        &mut self,
        cmd: ContextMenuCommand,
        menu: &CardContextMenuState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let item_id = menu.item_id.clone();
        let is_multi = self.snapshot.selected_ids.len() >= 2 && self.snapshot.selected_ids.contains(&item_id);
        if cmd == ContextMenuCommand::Delete {
            self.arm_or_confirm_delete(if is_multi { None } else { Some(item_id) }, true, window, cx);
            return;
        }
        self.ephemeral.pending_delete_id = None;
        self.overlays.context_menu = None;
        match cmd {
            ContextMenuCommand::Copy => self.dispatch_intent(PresenterAction::CopyItemOnly { item_id, plain_text_only: false }, window, cx),
            ContextMenuCommand::ToggleMultiSelect => self.dispatch_intent(PresenterAction::ToggleSelectItem(item_id), window, cx),
            ContextMenuCommand::QuickPaste => self.dispatch_intent(PresenterAction::QuickPasteById { item_id, plain_text_only: false }, window, cx),
            ContextMenuCommand::QuickPastePlain => self.dispatch_intent(PresenterAction::QuickPasteById { item_id, plain_text_only: true }, window, cx),
            ContextMenuCommand::PinFavoriteToTop => self.dispatch_intent(PresenterAction::PinFavoriteToTop { item_id }, window, cx),
            ContextMenuCommand::ApplyTransform(rule_id) => self.dispatch_intent(PresenterAction::ApplyTransformAndPaste { item_id: Some(item_id), rule_id, paste_immediately: false }, window, cx),
            ContextMenuCommand::MergeSelectedPaste => self.dispatch_intent(PresenterAction::CopyMergedSelected { separator: None }, window, cx),
            ContextMenuCommand::CycleQueueMode => self.dispatch_intent(PresenterAction::CyclePasteQueueMode, window, cx),
            ContextMenuCommand::BatchFavorite => self.handle_multi_select_event(MultiSelectBarEvent::BatchFavorite, window, cx),
            ContextMenuCommand::MergeAsNote => self.dispatch_intent(PresenterAction::MergeSelectedAsQuickNote { separator: None }, window, cx),
            ContextMenuCommand::ClearSelection => self.dispatch_intent(PresenterAction::ClearSelection, window, cx),
            ContextMenuCommand::EditTags => {
                let act = if is_multi { PresenterAction::RequestQuickTag } else { PresenterAction::OpenQuickTagById { item_id } };
                self.dispatch_intent(act, window, cx);
            }
            ContextMenuCommand::EditNote => self.dispatch_intent(PresenterAction::OpenQuickNoteById { item_id }, window, cx),
            ContextMenuCommand::EditContent => {
                let presenter = Arc::clone(&self.presenter);
                let id_for_load = item_id.clone();
                self.run_tokio_bg(window, cx, async move { presenter.load_full_item_content_async(id_for_load).await }, move |view, res, window, cx| match res {
                    Ok(full_text) => view.open_text_editor_modal(Some(item_id), full_text, window, cx),
                    Err(err) => view.show_err(err, window, cx),
                });
            }
            ContextMenuCommand::SendEmail => {
                self.open_email_modal_for_item(item_id, menu_item_summary(menu), window, cx);
            }
            ContextMenuCommand::Share => {
                self.open_share_modal_for_item(item_id, menu_item_summary(menu), window, cx);
            }
            ContextMenuCommand::OpenTarget => self.dispatch_intent(PresenterAction::OpenItemTarget { item_id }, window, cx),
            ContextMenuCommand::RevealInFolder => self.dispatch_intent(PresenterAction::RevealItemInFolder { item_id }, window, cx),
            ContextMenuCommand::Delete => unreachable!(),
        }
        cx.notify();
    }

    pub(crate) fn open_email_modal_for_item(&mut self, item_id: String, item_summary: String, window: &mut Window, cx: &mut Context<Self>) {
        self.overlays.context_menu = None;
        if matches!(self.overlays.modal, ActiveModal::NoteEditor(_) | ActiveModal::QuickNote(_)) {
            self.overlays.modal = ActiveModal::None;
        }
        let p = Arc::clone(&self.presenter);
        self.run_tokio_bg(window, cx, async move { p.load_email_relay_config_masked_async().await }, move |v, cfg, w, cx| {
            let loc = qollect_presenter::Locale::from_tag(&v.snapshot.language);
            v.overlays.open_modal(ActiveModal::Email(EmailModalState::new(item_id, item_summary, &cfg, loc, w, cx)));
            cx.notify();
        });
    }
    pub(super) fn handle_email_modal_event(&mut self, ev: EmailModalEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(m) = self.overlays.modal.email_mut() { if m.apply_local_event(ev, window, cx) { cx.notify(); return; } }
        let p = Arc::clone(&self.presenter);
        match ev {
            EmailModalEvent::Close if self.overlays.modal.email().is_some_and(|m| m.is_sending) => self.show_toast(qollect_presenter::email_text(qollect_presenter::Locale::from_tag(&self.snapshot.language)).sending_wait.into(), window, cx),
            EmailModalEvent::Close => { self.overlays.modal = ActiveModal::None; self.focus_root(window, cx); cx.notify(); }
            EmailModalEvent::SaveConfig => if let Some(cfg) = self.overlays.modal.email().map(|m| m.build_config(cx)) { self.run_tokio_bg(window, cx, async move { let out = p.dispatch_async(PresenterAction::SaveEmailRelayConfig { config: cfg }).await?; Ok::<_, qollect_presenter::PresenterError>((out, p.load_email_relay_config_masked_async().await)) }, |v, r, w, cx| match r { Ok(((snap, fx), cfg)) => { if let Some(m) = v.overlays.modal.email_mut() { m.apply_saved_config(cfg, w, cx); } v.apply_snapshot(snap, w, cx); v.execute_shell_effects(fx, w, cx); } Err(e) => v.show_err(e, w, cx) }); },
            EmailModalEvent::TestConnection => if let Some(cfg) = self.overlays.modal.email().map(|m| m.build_config(cx)) { let to = (!cfg.from_address.is_empty()).then(|| cfg.from_address.clone()); self.dispatch_intent(PresenterAction::TestEmailRelayConnection { config: cfg, test_recipient: to }, window, cx); },
            EmailModalEvent::SendNow => if let Some(m) = self.overlays.modal.email_mut().filter(|m| !m.is_sending) { let action = m.build_send_action(cx); m.is_sending = true; m.send_error = None; cx.notify(); self.run_tokio_bg(window, cx, async move { p.dispatch_async(action).await }, |v, r, w, cx| match r { Ok((snap, fx)) => { v.overlays.modal = ActiveModal::None; v.focus_root(w, cx); v.apply_snapshot(snap, w, cx); v.execute_shell_effects(fx, w, cx); } Err(e) => { let msg = e.localized(v.locale()); if let Some(m) = v.overlays.modal.email_mut() { m.is_sending = false; m.send_error = Some(msg); } else { v.show_toast(msg, w, cx); } cx.notify(); } }); },
            _ => {}
        }
    }
}

fn menu_item_summary(menu: &CardContextMenuState) -> String {
    if menu.snippet.trim().is_empty() {
        format!("[{}]", menu.item_type)
    } else {
        collapse_whitespace_snippet(&menu.snippet, 48)
    }
}
