use gpui_kit::base::input::EditorState;
use gpui_kit::component::input::InputState;
use gpui_kit::{Context, Entity, Subscription, Window};
use qollect_presenter::PresenterAction;

use super::cards::ImageBackdropMode;
use crate::hud_view::QollectHudView;

/// Cohesive preview drawer & in-body find state owned by `QollectHudView`.
pub(crate) struct PreviewDrawerState {
    pub(crate) open: bool,
    pub(crate) textarea: Entity<EditorState>,
    pub(crate) synced_text: String,
    pub(crate) last_synced_id: Option<String>,
    pub(crate) last_synced_lang: Option<String>,
    pub(crate) last_source_text: String,
    pub(crate) expanded_id: Option<String>,
    pub(crate) find_open: bool,
    pub(crate) find_input: Entity<InputState>,
    pub(crate) _find_sub: Subscription,
    pub(crate) find_idx: usize,
    pub(crate) image_backdrop: ImageBackdropMode,
    pub(crate) inline_copied_key: Option<String>,
    pub(crate) inline_copied_seq: u64,
    pub(crate) url_params_expanded_id: Option<String>,
}

impl PreviewDrawerState {
    pub(crate) fn apply_editor_value(
        &mut self,
        next_id: Option<String>,
        next_text: String,
        code_language: Option<&str>,
        window: &mut Window,
        cx: &mut Context<QollectHudView>,
    ) {
        self.synced_text = next_text.clone();
        self.last_synced_id = next_id;
        super::highlighter::sync_preview_editor_language(
            &self.textarea,
            &mut self.last_synced_lang,
            code_language,
            cx,
        );
        self.textarea.update(cx, |ta, cx| ta.set_value(next_text, window, cx));
    }

    pub(crate) fn clear_for_hidden_panel(&mut self, window: &mut Window, cx: &mut Context<QollectHudView>) {
        self.last_synced_id = None;
        self.inline_copied_key = None;
        self.url_params_expanded_id = None;
        super::highlighter::sync_preview_editor_language(&self.textarea, &mut self.last_synced_lang, None, cx);
        if !self.synced_text.is_empty()
            || !self.last_source_text.is_empty()
            || !self.textarea.read(cx).value().is_empty()
        {
            self.synced_text.clear();
            self.synced_text.shrink_to_fit();
            self.last_source_text.clear();
            self.last_source_text.shrink_to_fit();
            self.textarea.update(cx, |ta, cx| ta.set_value("", window, cx));
        }
    }

    pub(crate) fn is_inline_copied(&self, key: &str) -> bool {
        self.inline_copied_key.as_deref() == Some(key)
    }
}

impl QollectHudView {
    pub(crate) fn open_preview_drawer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.preview.open {
            self.preview.open = true;
            self.ephemeral.preview_open.bump();
            self.sync_preview_textarea_now(window, cx);
            self.dispatch_intent(PresenterAction::SetPreviewOpen(true), window, cx);
        }
    }

    pub(crate) fn close_preview_drawer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.preview.open {
            self.preview.open = false;
            self.preview.find_open = false;
            self.preview.inline_copied_key = None;
            self.overlays.more_actions_open = false;
            self.focus_root(window, cx);
            self.dispatch_intent(PresenterAction::SetPreviewOpen(false), window, cx);
            cx.notify();
        }
    }

    pub(crate) fn open_preview_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.preview.find_open = true;
        self.preview.find_idx = 0;
        self.preview.find_input.update(cx, |inp, cx| inp.focus(window, cx));
        cx.notify();
    }

    pub(crate) fn step_preview_find_match(&mut self, forward: bool, cx: &mut Context<Self>) {
        let needle = self.preview.find_input.read(cx).value().trim().to_lowercase();
        let total = if needle.is_empty() {
            0
        } else {
            self.preview.synced_text.to_lowercase().matches(&needle).count()
        };
        if total == 0 {
            self.preview.find_idx = 0;
        } else if forward {
            self.preview.find_idx = (self.preview.find_idx + 1) % total;
        } else if self.preview.find_idx == 0 {
            self.preview.find_idx = total - 1;
        } else {
            self.preview.find_idx -= 1;
        }
        cx.notify();
    }

    pub(crate) fn toggle_preview_drawer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_active_modal() {
            return;
        }
        if self.preview.open {
            self.close_preview_drawer(window, cx);
        } else if self.snapshot.preview.is_some() || !self.snapshot.cards.is_empty() {
            self.open_preview_drawer(window, cx);
            self.focus_root(window, cx);
            cx.notify();
        }
    }
}
