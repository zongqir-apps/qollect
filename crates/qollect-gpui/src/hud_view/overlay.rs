use crate::context_menu::CardContextMenuState;
use crate::modals::{
    AiModalState, EmailModalState, LightboxState, ShareModalState, TagPickerState,
};

use super::{ItemNoteInlineEditor, QuickNoteModal};

/// Mutually exclusive heavy modal / inline-editor overlays.
/// Encoding these as an enum prevents dual-modal conflicts and forgotten reset branches.
#[derive(Default)]
pub(crate) enum ActiveModal {
    #[default]
    None,
    NoteEditor(ItemNoteInlineEditor),
    TagPicker(TagPickerState),
    QuickNote(QuickNoteModal),
    Share(ShareModalState),
    Email(EmailModalState),
    Ai(AiModalState),
    Lightbox(LightboxState),
    ShortcutHelp,
}

macro_rules! modal_accessors {
    ($(($ref_fn:ident, $mut_fn:ident, $variant:ident, $ty:ty)),+ $(,)?) => {
        $(
            #[inline]
            pub(crate) fn $ref_fn(&self) -> Option<&$ty> {
                match self { Self::$variant(v) => Some(v), _ => None }
            }
            #[inline]
            pub(crate) fn $mut_fn(&mut self) -> Option<&mut $ty> {
                match self { Self::$variant(v) => Some(v), _ => None }
            }
        )+
    };
}

impl ActiveModal {
    #[inline] pub(crate) fn is_open(&self) -> bool { !matches!(self, Self::None) }
    #[inline] pub(crate) fn is_shortcut_help(&self) -> bool { matches!(self, Self::ShortcutHelp) }
    #[inline] pub(crate) fn note_editor(&self) -> Option<&ItemNoteInlineEditor> {
        match self { Self::NoteEditor(e) => Some(e), _ => None }
    }
    modal_accessors!(
        (tag_picker, tag_picker_mut, TagPicker, TagPickerState),
        (quick_note, quick_note_mut, QuickNote, QuickNoteModal),
        (share, share_mut, Share, ShareModalState),
        (email, email_mut, Email, EmailModalState),
        (ai, ai_mut, Ai, AiModalState),
        (lightbox, lightbox_mut, Lightbox, LightboxState),
    );
    pub(crate) fn take_tag_picker(&mut self) -> Option<TagPickerState> {
        matches!(self, Self::TagPicker(_)).then(|| match std::mem::take(self) { Self::TagPicker(p) => p, _ => unreachable!() })
    }
    pub(crate) fn take_lightbox(&mut self) -> Option<LightboxState> {
        matches!(self, Self::Lightbox(_)).then(|| match std::mem::take(self) { Self::Lightbox(lb) => lb, _ => unreachable!() })
    }
}

/// Consolidated overlay / popover state owned by `QollectHudView`.
#[derive(Default)]
pub(crate) struct HudOverlayState {
    pub(crate) modal: ActiveModal,
    pub(crate) context_menu: Option<CardContextMenuState>,
    pub(crate) color_picker_item_id: Option<String>,
    pub(crate) type_filter_open: bool,
    pub(crate) tag_filter_open: bool,
    pub(crate) more_actions_open: bool,
}

impl HudOverlayState {
    #[inline] pub(crate) fn has_blocking_modal(&self) -> bool { self.modal.is_open() }
    #[inline] pub(crate) fn has_active_modal(&self) -> bool { self.context_menu.is_some() || self.has_blocking_modal() }
    #[inline] pub(crate) fn has_transient_popover(&self) -> bool { self.type_filter_open || self.tag_filter_open || self.more_actions_open }
    pub(crate) fn open_modal(&mut self, modal: ActiveModal) { self.context_menu = None; self.color_picker_item_id = None; self.modal = modal; }
    pub(crate) fn dismiss_popovers(&mut self) { self.type_filter_open = false; self.tag_filter_open = false; self.more_actions_open = false; }
    pub(crate) fn dismiss_card_chrome(&mut self) { self.color_picker_item_id = None; self.type_filter_open = false; self.tag_filter_open = false; }
    pub(crate) fn dismiss_for_data_clear(&mut self) { self.modal = ActiveModal::None; self.context_menu = None; self.color_picker_item_id = None; self.dismiss_popovers(); }
    /// Dismiss transient overlays when HUD hides; preserves editing modals (`QuickNote`, `TagPicker`, `NoteEditor`).
    /// Returns `true` if a `Lightbox` was active so the caller purges raw image cache immediately.
    pub(crate) fn dismiss_for_hide(&mut self) -> bool {
        self.dismiss_card_chrome();
        self.context_menu = None;
        match &self.modal {
            ActiveModal::Lightbox(_) => { self.modal = ActiveModal::None; true }
            ActiveModal::ShortcutHelp | ActiveModal::Share(_) | ActiveModal::Email(_) | ActiveModal::Ai(_) => { self.modal = ActiveModal::None; false }
            ActiveModal::None | ActiveModal::QuickNote(_) | ActiveModal::TagPicker(_) | ActiveModal::NoteEditor(_) => false,
        }
    }
    pub(crate) fn clear_active_overlays(&mut self) -> (bool, Option<LightboxState>) {
        let taken_lb = self.modal.take_lightbox();
        let closed_modal = taken_lb.is_some() || !matches!(std::mem::take(&mut self.modal), ActiveModal::None);
        let closed_ctx = self.context_menu.take().is_some();
        let closed_color = self.color_picker_item_id.take().is_some();
        (closed_modal || closed_ctx || closed_color, taken_lb)
    }
}

impl super::QollectHudView {
    pub(super) fn render_active_modal(&self, corner_r: f32, palette: &crate::theme::MacHudPalette, window: &mut gpui_kit::Window, cx: &mut gpui_kit::Context<Self>) -> Option<gpui_kit::AnyElement> {
        use gpui_kit::IntoElement as _;
        let loc = self.locale();
        match &self.overlays.modal {
            ActiveModal::None | ActiveModal::NoteEditor(_) => None,
            ActiveModal::TagPicker(p) => Some(crate::modals::render_tag_picker_modal(p, &self.snapshot.tag_facets, loc, corner_r, palette, window, cx, |v, ev, w, cx| v.handle_tag_picker_event(ev, w, cx)).into_any_element()),
            ActiveModal::QuickNote(m) => Some(self.render_quick_note_overlay(m, corner_r, palette, cx).into_any_element()),
            ActiveModal::Share(m) => Some(crate::modals::render_share_modal(m, loc, corner_r, palette, window, cx, |v, ev, w, cx| v.handle_share_modal_event(ev, w, cx)).into_any_element()),
            ActiveModal::Email(m) => Some(crate::modals::render_email_modal(m, loc, corner_r, palette, window, cx, |v, ev, w, cx| v.handle_email_modal_event(ev, w, cx)).into_any_element()),
            ActiveModal::Ai(m) => Some(crate::modals::render_ai_modal(m, loc, corner_r, palette, window, cx, |v, ev, w, cx| v.handle_ai_modal_event(ev, w, cx)).into_any_element()),
            ActiveModal::Lightbox(lb) => Some(crate::modals::render_lightbox_modal(lb, &self.image_cache, loc, corner_r, palette, window, cx, |v, ev, w, cx| v.handle_lightbox_event(ev, w, cx)).into_any_element()),
            ActiveModal::ShortcutHelp => Some(crate::preview::overlays::render_shortcut_help_overlay(loc, corner_r, palette, window, cx).into_any_element()),
        }
    }

    /// Handle keyboard events targeted at active Lightbox or Card Context Menu overlays.
    /// Returns `true` when an overlay owned the event (caller should stop further key routing).
    pub(super) fn handle_overlay_key_down(&mut self, ev: &gpui_kit::KeyDownEvent, w: &mut gpui_kit::Window, cx: &mut gpui_kit::Context<Self>) -> bool {
        if self.overlays.modal.lightbox().is_some() {
            if !ev.keystroke.modifiers.alt {
                let lb_ev = match ev.keystroke.key.as_str() {
                    "+" | "=" => Some(crate::modals::LightboxEvent::ZoomIn),
                    "-" => Some(crate::modals::LightboxEvent::ZoomOut),
                    "0" => Some(crate::modals::LightboxEvent::ZoomReset),
                    "1" => Some(crate::modals::LightboxEvent::ActualSize),
                    "left" => Some(crate::modals::LightboxEvent::PrevImage),
                    "right" => Some(crate::modals::LightboxEvent::NextImage),
                    _ => None,
                };
                if let Some(z) = lb_ev {
                    cx.stop_propagation();
                    self.handle_lightbox_event(z, w, cx);
                }
            }
            return true;
        }
        if let Some(menu_ref) = self.overlays.context_menu.as_ref() {
            let key = ev.keystroke.key.as_str();
            if matches!(key, "down" | "up" | "enter") && !ev.keystroke.modifiers.control && !ev.keystroke.modifiers.alt && !ev.keystroke.modifiers.platform {
                let eff_sel = if self.snapshot.selected_ids.contains(&menu_ref.item_id) { self.snapshot.selected_ids.len() } else { 0 };
                let cmds = menu_ref.selectable_commands(eff_sel);
                if !cmds.is_empty() {
                    cx.stop_propagation();
                    match key {
                        "down" => if let Some(m) = self.overlays.context_menu.as_mut() {
                            let next = m.selected_row.map_or(0, |ix| (ix + 1) % cmds.len());
                            m.selected_row = Some(next);
                            m.scroll_to_row(next);
                            cx.notify();
                        },
                        "up" => if let Some(m) = self.overlays.context_menu.as_mut() {
                            let next = match m.selected_row { Some(0) | None => cmds.len() - 1, Some(ix) => ix - 1 };
                            m.selected_row = Some(next);
                            m.scroll_to_row(next);
                            cx.notify();
                        },
                        "enter" => if let Some(menu) = self.overlays.context_menu.clone() { let ix = menu.selected_row.unwrap_or(0).min(cmds.len() - 1); self.handle_context_menu_command(cmds[ix], &menu, w, cx); },
                        _ => {}
                    }
                }
            }
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_state_enforces_single_modal_and_hide_vs_clear_semantics() {
        let mut st = HudOverlayState::default();
        assert!(!st.has_blocking_modal());
        assert!(!st.has_active_modal());

        st.color_picker_item_id = Some("c1".into());
        st.open_modal(ActiveModal::ShortcutHelp);
        assert!(st.has_blocking_modal());
        assert!(st.modal.is_shortcut_help());
        assert!(st.color_picker_item_id.is_none());

        st.open_modal(ActiveModal::Lightbox(LightboxState::new("img-1".into(), "/tmp/a.png".into())));
        assert!(!st.modal.is_shortcut_help());
        assert!(st.modal.lightbox().is_some());

        st.type_filter_open = true;
        st.tag_filter_open = true;
        assert!(st.dismiss_for_hide());
        assert!(!st.has_blocking_modal());
        assert!(!st.type_filter_open && !st.tag_filter_open);

        st.more_actions_open = true;
        st.open_modal(ActiveModal::ShortcutHelp);
        st.dismiss_for_data_clear();
        assert!(!st.has_active_modal());
        assert!(!st.has_transient_popover());
    }
}
