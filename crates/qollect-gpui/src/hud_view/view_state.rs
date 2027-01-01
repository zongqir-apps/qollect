use std::{rc::Rc, sync::Arc};

use gpui_kit::base::VirtualListScrollHandle;
use gpui_kit::component::input::InputState;
use gpui_kit::{Context, Entity, Pixels, Point, ScrollStrategy, SharedString, Size, Subscription, Window};

/// Cohesive HUD search bar & tag-filter input state; encapsulates `suppress_*` guard invariants.
pub(crate) struct SearchBarState {
    pub(crate) input: Entity<InputState>,
    pub(super) _input_sub: Subscription,
    pub(super) focused: bool,
    pub(super) recent_revealed: bool,
    suppress_recent_on_focus: bool,
    suppress_change: bool,
    pub(super) tag_filter_input: Entity<InputState>,
    pub(super) _tag_filter_sub: Subscription,
    pub(super) tag_filter_focused: bool,
}

impl SearchBarState {
    pub(crate) fn new(
        input: Entity<InputState>,
        _input_sub: Subscription,
        tag_filter_input: Entity<InputState>,
        _tag_filter_sub: Subscription,
        focused: bool,
    ) -> Self {
        Self {
            input,
            _input_sub,
            focused,
            recent_revealed: false,
            suppress_recent_on_focus: focused,
            suppress_change: false,
            tag_filter_input,
            _tag_filter_sub,
            tag_filter_focused: false,
        }
    }

    #[inline]
    pub(super) fn is_change_suppressed(&self) -> bool {
        self.suppress_change
    }

    pub(super) fn on_focus(&mut self) {
        self.focused = true;
        if !self.suppress_recent_on_focus {
            self.recent_revealed = true;
        }
        self.suppress_recent_on_focus = false;
    }

    pub(super) fn on_blur(&mut self) {
        self.focused = false;
        self.recent_revealed = false;
    }

    pub(super) fn focus_box<V: 'static>(&mut self, reveal_recent: bool, window: &mut Window, cx: &mut Context<V>) {
        self.recent_revealed = reveal_recent;
        self.suppress_recent_on_focus = !reveal_recent;
        self.input.update(cx, |inp, cx| inp.focus(window, cx));
    }

    pub(super) fn set_value_silently<V: 'static>(
        &mut self,
        value: String,
        placeholder: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<V>,
    ) {
        self.suppress_change = true;
        self.input.update(cx, |inp, cx| {
            if let Some(ph) = placeholder {
                inp.set_placeholder(ph, window, cx);
            }
            if inp.value().as_ref() != value {
                inp.set_value(value, window, cx);
            }
        });
        self.suppress_change = false;
    }

    pub(super) fn reset_on_hide(&mut self) {
        self.recent_revealed = false;
        self.suppress_recent_on_focus = false;
    }
}

/// Cohesive virtualized stream viewport, hover, and pagination state.
pub(crate) struct StreamViewportState {
    pub(super) scroll_handle: VirtualListScrollHandle,
    pub(super) cached_item_sizes: Rc<Vec<Size<Pixels>>>,
    pub(super) cached_sizes_key: (u64, Option<String>, bool, bool, u8),
    pub(crate) hovered_card_id: Option<Arc<str>>,
    pub(super) middle_down: Option<(String, Point<Pixels>)>,
    pub(super) left_drag_origin: Option<(String, Point<Pixels>, crate::host::NativeDragBadgeTone)>,
    pub(super) suppress_next_card_click: bool,
    pub(super) scrolled_past_top: bool,
    pub(super) auto_load_pending_for_len: Option<usize>,
}

impl StreamViewportState {
    pub(super) fn new() -> Self {
        Self {
            scroll_handle: VirtualListScrollHandle::new(),
            cached_item_sizes: Rc::new(Vec::new()),
            cached_sizes_key: (u64::MAX, None, false, false, 0),
            hovered_card_id: None,
            middle_down: None,
            left_drag_origin: None,
            suppress_next_card_click: false,
            scrolled_past_top: false,
            auto_load_pending_for_len: None,
        }
    }

    pub(super) fn scroll_to_top(&mut self) {
        self.scroll_handle.scroll_to_item(0, ScrollStrategy::Top);
        self.scrolled_past_top = false;
    }

    pub(super) fn reset_on_surface_change(&mut self) {
        self.hovered_card_id = None;
        self.auto_load_pending_for_len = None;
        self.scroll_to_top();
    }

    pub(super) fn clear_pointer_state(&mut self) {
        self.hovered_card_id = None;
        self.middle_down = None;
        self.left_drag_origin = None;
        self.suppress_next_card_click = false;
    }
}
