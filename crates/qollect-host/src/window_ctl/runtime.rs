//! Concurrency-domain-separated process state for the Win32 HUD window controller.
//!
//! # Lock & Reentrancy Invariants
//! Win32 APIs (`ShowWindow`, `SetWindowPos`, `SetForegroundWindow`, `SendMessageTimeoutW`)
//! synchronously re-enter `hud_input_guard_wndproc`. To guarantee deadlock freedom:
//! - **Domain 1 (`HudWindowHandles`)**: purely lock-free `Atomic*` handles/flags; safe from any
//!   thread and during re-entrant `WndProc`.
//! - **Domain 2 (`HudWindowRuntime`)**: independent short-lived `Mutex` fields; callers MUST drop
//!   the guard BEFORE invoking any Win32 windowing API.
//! - **Domain 3 (`HotkeyRebindCoordinator`)**: isolated cross-thread `SendMessageTimeoutW`
//!   serialization; must NEVER be acquired while holding any Domain 2 lock.

#[cfg(target_os = "windows")]
use std::collections::HashMap;
#[cfg(target_os = "windows")]
use std::sync::atomic::{AtomicBool, AtomicU32};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{LazyLock, OnceLock};
use std::time::Instant;

use parking_lot::Mutex;

use crate::hotkey::{HotkeySuppressionState, ParsedGlobalHotkey};
use crate::hud_lifecycle::HudLifecycleState;
use crate::tray_daemon::TrayDaemonEvent;

use super::geometry::HudPositionMode;

/// Domain 1: lock-free native handles and Win32 subclass flags.
pub(super) struct HudWindowHandles {
    hud_hwnd: AtomicUsize,
    #[cfg(target_os = "windows")]
    hud_ui_thread_id: AtomicU32,
    #[cfg(target_os = "windows")]
    tray_helper_hwnd: AtomicUsize,
    #[cfg(target_os = "windows")]
    prev_hud_wndproc: AtomicUsize,
    #[cfg(target_os = "windows")]
    uses_win10_rgn_rounding: AtomicBool,
    #[cfg(target_os = "windows")]
    hotkey_registered_on_hud: AtomicBool,
}

impl HudWindowHandles {
    const fn new() -> Self {
        Self {
            hud_hwnd: AtomicUsize::new(0),
            #[cfg(target_os = "windows")]
            hud_ui_thread_id: AtomicU32::new(0),
            #[cfg(target_os = "windows")]
            tray_helper_hwnd: AtomicUsize::new(0),
            #[cfg(target_os = "windows")]
            prev_hud_wndproc: AtomicUsize::new(0),
            #[cfg(target_os = "windows")]
            uses_win10_rgn_rounding: AtomicBool::new(false),
            #[cfg(target_os = "windows")]
            hotkey_registered_on_hud: AtomicBool::new(false),
        }
    }

    pub(super) fn hud_hwnd(&self) -> usize {
        self.hud_hwnd.load(Ordering::SeqCst)
    }

    pub(super) fn store_hud_hwnd(&self, raw: usize) {
        self.hud_hwnd.store(raw, Ordering::SeqCst);
    }

    #[cfg(target_os = "windows")]
    pub(super) fn swap_hud_hwnd(&self, raw: usize) -> usize {
        self.hud_hwnd.swap(raw, Ordering::SeqCst)
    }

    #[cfg(target_os = "windows")]
    pub(super) fn hud_ui_thread_id(&self) -> u32 {
        self.hud_ui_thread_id.load(Ordering::SeqCst)
    }

    #[cfg(target_os = "windows")]
    pub(super) fn store_hud_ui_thread_id(&self, tid: u32) {
        self.hud_ui_thread_id.store(tid, Ordering::SeqCst);
    }

    #[cfg(target_os = "windows")]
    pub(super) fn tray_helper_hwnd(&self) -> usize {
        self.tray_helper_hwnd.load(Ordering::SeqCst)
    }

    #[cfg(target_os = "windows")]
    pub(super) fn store_tray_helper_hwnd(&self, raw: usize) {
        self.tray_helper_hwnd.store(raw, Ordering::SeqCst);
    }

    #[cfg(target_os = "windows")]
    pub(super) fn prev_hud_wndproc(&self) -> usize {
        self.prev_hud_wndproc.load(Ordering::SeqCst)
    }

    #[cfg(target_os = "windows")]
    pub(super) fn store_prev_hud_wndproc(&self, raw: usize) {
        self.prev_hud_wndproc.store(raw, Ordering::SeqCst);
    }

    #[cfg(target_os = "windows")]
    pub(super) fn uses_win10_rgn_rounding(&self) -> bool {
        self.uses_win10_rgn_rounding.load(Ordering::Relaxed)
    }

    #[cfg(target_os = "windows")]
    pub(super) fn set_uses_win10_rgn_rounding(&self, enabled: bool) {
        self.uses_win10_rgn_rounding
            .store(enabled, Ordering::Relaxed);
    }

    #[cfg(target_os = "windows")]
    pub(super) fn is_hotkey_registered(&self) -> bool {
        self.hotkey_registered_on_hud.load(Ordering::SeqCst)
    }

    #[cfg(target_os = "windows")]
    pub(super) fn set_hotkey_registered(&self, registered: bool) {
        self.hotkey_registered_on_hud
            .store(registered, Ordering::SeqCst);
    }

    #[cfg(target_os = "windows")]
    pub(super) fn swap_hotkey_registered(&self, registered: bool) -> bool {
        self.hotkey_registered_on_hud
            .swap(registered, Ordering::SeqCst)
    }
}

/// Persisted/user-dragged HUD placement preferences (survives `init_hud_lifecycle` resets).
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct HudPlacementState {
    pub(super) mode: HudPositionMode,
    pub(super) last_position: Option<(i32, i32)>,
}

/// Domain 2: short-lived, non-reentrant HUD runtime state.
pub(super) struct HudWindowRuntime {
    monotonic_epoch: OnceLock<Instant>,
    pub(super) lifecycle: Mutex<HudLifecycleState>,
    pub(super) placement: Mutex<HudPlacementState>,
    pub(super) hotkey_suppression: Mutex<HotkeySuppressionState>,
    pub(super) active_hotkey: Mutex<Option<ParsedGlobalHotkey>>,
    pub(super) event_sink: Mutex<Option<tokio::sync::mpsc::UnboundedSender<TrayDaemonEvent>>>,
    #[cfg(target_os = "windows")]
    pub(super) aux_wndprocs: Mutex<HashMap<usize, usize>>,
}

impl HudWindowRuntime {
    fn new() -> Self {
        Self {
            monotonic_epoch: OnceLock::new(),
            lifecycle: Mutex::new(HudLifecycleState::default()),
            placement: Mutex::new(HudPlacementState::default()),
            hotkey_suppression: Mutex::new(HotkeySuppressionState {
                suppressed_vk: 0,
                deadline_ms: 0,
                key_released: false,
            }),
            active_hotkey: Mutex::new(None),
            event_sink: Mutex::new(None),
            #[cfg(target_os = "windows")]
            aux_wndprocs: Mutex::new(HashMap::new()),
        }
    }

    pub(super) fn monotonic_now_ms(&self) -> u64 {
        let start = self.monotonic_epoch.get_or_init(Instant::now);
        (start.elapsed().as_millis() as u64).saturating_add(1)
    }

    #[cfg(target_os = "windows")]
    pub(super) fn emit_hud_event(&self, ev: TrayDaemonEvent) {
        if let Some(tx) = self.event_sink.lock().as_ref() {
            let _ = tx.send(ev);
        }
    }
}

/// Domain 3: isolated coordinator for synchronous cross-thread `WM_APP_REBIND_HUD_HOTKEY`.
#[cfg(target_os = "windows")]
pub(super) struct HotkeyRebindCoordinator {
    serialize: Mutex<()>,
    pending: Mutex<Option<(Option<ParsedGlobalHotkey>, bool, Option<Result<(), String>>)>>,
}

#[cfg(target_os = "windows")]
impl HotkeyRebindCoordinator {
    fn new() -> Self {
        Self {
            serialize: Mutex::new(()),
            pending: Mutex::new(None),
        }
    }

    pub(super) fn lock_serialize(&self) -> parking_lot::MutexGuard<'_, ()> {
        self.serialize.lock()
    }

    pub(super) fn stage(&self, next: Option<ParsedGlobalHotkey>, is_zh: bool) {
        *self.pending.lock() = Some((next, is_zh, None));
    }

    pub(super) fn take_request(&self) -> Option<(Option<ParsedGlobalHotkey>, bool)> {
        self.pending
            .lock()
            .take()
            .map(|(next, is_zh, _)| (next, is_zh))
    }

    pub(super) fn store_result(
        &self,
        next: Option<ParsedGlobalHotkey>,
        is_zh: bool,
        res: Result<(), String>,
    ) {
        *self.pending.lock() = Some((next, is_zh, Some(res)));
    }

    pub(super) fn take_result(&self) -> Option<Result<(), String>> {
        self.pending.lock().take().and_then(|(_, _, res)| res)
    }
}

pub(super) static HUD_HANDLES: HudWindowHandles = HudWindowHandles::new();
pub(super) static HUD_RUNTIME: LazyLock<HudWindowRuntime> = LazyLock::new(HudWindowRuntime::new);
#[cfg(target_os = "windows")]
pub(super) static HOTKEY_REBIND: LazyLock<HotkeyRebindCoordinator> =
    LazyLock::new(HotkeyRebindCoordinator::new);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_hud_lifecycle_resets_always_on_top_and_preserves_placement() {
        let prev_mode = super::super::hud_position_mode();
        let prev_pos = super::super::last_hud_position();

        super::super::set_hud_position_mode(HudPositionMode::Last);
        super::super::record_last_hud_position(321, 654);
        super::super::set_hud_always_on_top_state(true);
        assert!(super::super::is_hud_always_on_top());

        // Single source of truth: re-initializing lifecycle must reset always_on_top
        // while keeping persisted placement intact for cold-start positioning.
        super::super::init_hud_lifecycle(false, 420, 540);
        assert!(!super::super::is_hud_always_on_top());
        assert_eq!(super::super::hud_position_mode(), HudPositionMode::Last);
        assert_eq!(super::super::last_hud_position(), Some((321, 654)));

        // Restore prior shared state for sibling tests.
        super::super::set_hud_position_mode(prev_mode);
        HUD_RUNTIME.placement.lock().last_position = prev_pos;
    }
}
