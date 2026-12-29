//! Single-source-of-truth HUD visibility, epoch, and blur-suppression state machine.
//!
//! Always drop the surrounding mutex BEFORE invoking any Win32 windowing API (`ShowWindow`,
//! `SetWindowPos`, `SetForegroundWindow`), because Win32 synchronously re-enters the HUD's
//! `WndProc` with `WM_ACTIVATE`, `WM_SIZE`, and `WM_SHOWWINDOW`.

pub const BLUR_SETTLE_GRACE_MS: u64 = 300;
pub const TRAY_CLICK_AFTER_BLUR_SUPPRESS_MS: u64 = 380;

/// Deterministic transition emitted by `HudLifecycleState`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudTransition {
    Noop,
    Show { epoch: u64 },
    Hide { epoch: u64 },
}

/// Authoritative HUD visibility and Z-order state shared across UI-thread `WM_HOTKEY`,
/// tray click commands, explicit show/hide calls, and blur-auto-hide observers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HudLifecycleState {
    pub visible: bool,
    pub epoch: u64,
    pub last_hotkey_ms: u64,
    pub last_show_ms: u64,
    pub last_blur_hide_ms: u64,
    pub last_inactive_epoch: u64,
    pub always_on_top: bool,
    pub target_logical_size: (i32, i32),
}

impl Default for HudLifecycleState {
    fn default() -> Self {
        Self::new(false, 480, 560)
    }
}

impl HudLifecycleState {
    pub fn new(initial_visible: bool, logical_w: i32, logical_h: i32) -> Self {
        Self {
            visible: initial_visible,
            epoch: 1,
            last_hotkey_ms: 0,
            last_show_ms: 0,
            last_blur_hide_ms: 0,
            last_inactive_epoch: 0,
            always_on_top: false,
            target_logical_size: (logical_w.max(200), logical_h.max(200)),
        }
    }

    pub fn set_target_logical_size(&mut self, logical_w: i32, logical_h: i32) {
        self.target_logical_size = (logical_w.max(200), logical_h.max(200));
    }

    pub fn set_always_on_top(&mut self, always_on_top: bool) {
        self.always_on_top = always_on_top;
    }

    /// Record a synchronous `WM_ACTIVATE(WA_INACTIVE)` stamped with the active epoch so any
    /// later async blur callback from a superseded show/hide cycle is deterministically ignored.
    pub fn record_os_inactive(&mut self) {
        self.last_inactive_epoch = self.epoch;
    }

    fn next_epoch(&mut self) -> u64 {
        self.epoch = self.epoch.wrapping_add(1).max(1);
        self.epoch
    }

    pub fn on_hotkey_press(
        &mut self,
        now_ms: u64,
        os_visible_not_iconic: bool,
        os_foreground: bool,
        os_occluded: bool,
    ) -> HudTransition {
        let decision = crate::hotkey::decide_hotkey_toggle(
            now_ms,
            self.last_hotkey_ms,
            self.last_show_ms,
            self.visible && os_visible_not_iconic,
            os_foreground,
            self.always_on_top,
            os_occluded,
        );
        match decision {
            crate::hotkey::HotkeyToggleDecision::IgnoreDebounce => HudTransition::Noop,
            crate::hotkey::HotkeyToggleDecision::HideHud => {
                self.last_hotkey_ms = now_ms;
                self.last_show_ms = 0;
                self.visible = false;
                let epoch = self.next_epoch();
                HudTransition::Hide { epoch }
            }
            crate::hotkey::HotkeyToggleDecision::ShowHud => {
                self.last_hotkey_ms = now_ms;
                self.last_show_ms = now_ms;
                self.visible = true;
                let epoch = self.next_epoch();
                HudTransition::Show { epoch }
            }
        }
    }

    pub fn on_tray_toggle(&mut self, now_ms: u64, os_visible_not_iconic: bool) -> HudTransition {
        if self.visible && os_visible_not_iconic {
            self.visible = false;
            self.last_show_ms = 0;
            let epoch = self.next_epoch();
            HudTransition::Hide { epoch }
        } else if self.last_blur_hide_ms != 0
            && now_ms.saturating_sub(self.last_blur_hide_ms) <= TRAY_CLICK_AFTER_BLUR_SUPPRESS_MS
        {
            HudTransition::Noop
        } else {
            self.visible = true;
            self.last_show_ms = now_ms;
            let epoch = self.next_epoch();
            HudTransition::Show { epoch }
        }
    }

    pub fn on_explicit_show(&mut self, now_ms: u64) -> HudTransition {
        self.visible = true;
        self.last_show_ms = now_ms;
        let epoch = self.next_epoch();
        HudTransition::Show { epoch }
    }

    pub fn on_explicit_hide(&mut self) -> HudTransition {
        if !self.visible {
            return HudTransition::Noop;
        }
        self.visible = false;
        self.last_show_ms = 0;
        let epoch = self.next_epoch();
        HudTransition::Hide { epoch }
    }

    pub fn on_blur(&mut self, now_ms: u64, blocked_by_ui: bool) -> HudTransition {
        if !self.visible || self.always_on_top || blocked_by_ui {
            return HudTransition::Noop;
        }
        if self.last_inactive_epoch != 0 && self.last_inactive_epoch != self.epoch {
            return HudTransition::Noop;
        }
        if self.last_show_ms != 0 && now_ms.saturating_sub(self.last_show_ms) < BLUR_SETTLE_GRACE_MS
        {
            return HudTransition::Noop;
        }
        self.visible = false;
        self.last_show_ms = 0;
        self.last_blur_hide_ms = now_ms;
        let epoch = self.next_epoch();
        HudTransition::Hide { epoch }
    }
}
