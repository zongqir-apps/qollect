mod geometry;
mod hwnd_ops;
mod system_integration;
mod wndproc_guard;

#[cfg(test)]
pub(crate) use geometry::single_instance_mutex_name;
pub(crate) use geometry::normalized_instance_hash;
pub use geometry::{
    choose_window_position_near_cursor, choose_window_position_near_cursor_scaled,
    compute_clamped_physical_popup_size, resolve_default_app_data_dir,
    should_start_minimized_from_args,
};
pub use hwnd_ops::{
    clamp_win32_hwnd_to_work_area, hide_win32_hwnd, is_win32_hwnd_foreground,
    is_win32_hwnd_occluded_by_foreground, is_win32_hwnd_visible_not_iconic,
    is_win32_hwnd_visible_or_unbound, set_win32_hwnd_always_on_top, show_win32_hwnd_near_cursor,
    show_win32_hwnd_near_cursor_with_topmost, trim_process_heap, trim_win32_working_set,
};
pub use system_integration::{
    acquire_single_instance, ensure_win32_user_font_installed, is_win32_autostart_enabled,
    launch_silent_windows_installer, set_win32_autostart, SingleInstanceGuard,
};
#[cfg(target_os = "windows")]
pub(crate) use wndproc_guard::post_hud_command;
pub use wndproc_guard::{
    apply_win32_rounded_corners, hud_window_corner_radius_px,
    register_hud_hwnd_and_install_guard, HudWindowCommand,
};

/// Check whether a Win32 virtual key (`VK_*`) is currently physically held down.
#[cfg(target_os = "windows")]
pub fn is_win32_vk_pressed(vk: u32) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    if vk == 0 {
        return false;
    }
    unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 }
}

#[cfg(not(target_os = "windows"))]
pub fn is_win32_vk_pressed(_vk: u32) -> bool {
    false
}

static MONOTONIC_EPOCH: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
pub(super) static HOTKEY_SUPPRESSION: parking_lot::Mutex<crate::hotkey::HotkeySuppressionState> =
    parking_lot::Mutex::new(crate::hotkey::HotkeySuppressionState {
        suppressed_vk: 0,
        deadline_ms: 0,
        key_released: false,
    });
pub(super) static REGISTERED_HUD_HWND: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);
pub(super) static HUD_ALWAYS_ON_TOP: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
#[cfg(target_os = "windows")]
pub(super) static HUD_UI_THREAD_ID: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(0);
pub(super) static HUD_LIFECYCLE: std::sync::LazyLock<
    parking_lot::Mutex<crate::hud_lifecycle::HudLifecycleState>,
> = std::sync::LazyLock::new(|| {
    parking_lot::Mutex::new(crate::hud_lifecycle::HudLifecycleState::default())
});
pub(super) static HUD_EVENT_SINK: std::sync::LazyLock<
    parking_lot::Mutex<Option<tokio::sync::mpsc::UnboundedSender<crate::tray_daemon::TrayDaemonEvent>>>,
> = std::sync::LazyLock::new(|| parking_lot::Mutex::new(None));
pub(super) static HUD_ACTIVE_HOTKEY: std::sync::LazyLock<
    parking_lot::Mutex<Option<crate::hotkey::ParsedGlobalHotkey>>,
> = std::sync::LazyLock::new(|| parking_lot::Mutex::new(None));

#[cfg(target_os = "windows")]
pub(super) fn emit_hud_event(ev: crate::tray_daemon::TrayDaemonEvent) {
    if let Some(tx) = HUD_EVENT_SINK.lock().as_ref() {
        let _ = tx.send(ev);
    }
}

pub fn init_hud_lifecycle(initial_visible: bool, logical_w: i32, logical_h: i32) {
    *HUD_LIFECYCLE.lock() =
        crate::hud_lifecycle::HudLifecycleState::new(initial_visible, logical_w, logical_h);
}

pub fn set_hud_target_logical_size(logical_w: i32, logical_h: i32) {
    HUD_LIFECYCLE
        .lock()
        .set_target_logical_size(logical_w, logical_h);
}

pub fn hud_lifecycle_is_visible() -> bool {
    HUD_LIFECYCLE.lock().visible
}

pub fn hud_lifecycle_epoch() -> u64 {
    HUD_LIFECYCLE.lock().epoch
}

pub fn active_hud_hotkey() -> Option<crate::hotkey::ParsedGlobalHotkey> {
    HUD_ACTIVE_HOTKEY.lock().clone()
}

pub fn rebind_hud_hotkey(
    next: Option<crate::hotkey::ParsedGlobalHotkey>,
    is_zh: bool,
) -> Result<(), String> {
    wndproc_guard::rebind_hud_hotkey(next, is_zh)
}

pub fn unregister_hud_hotkey() {
    let _ = wndproc_guard::rebind_hud_hotkey(None, false);
}

/// Bind the tray coordinator event sender to the UI-thread HUD WndProc and register
/// the configured global hotkey directly onto `hud_hwnd`.
pub fn bind_hud_event_sink(daemon: &crate::tray_daemon::TrayDaemonHandle) {
    *HUD_EVENT_SINK.lock() = Some(daemon.event_sender());
    if registered_hud_hwnd() != 0 {
        let desired = daemon.current_hotkey();
        let is_zh = daemon
            .current_menu_snapshot()
            .language
            .to_ascii_lowercase()
            .starts_with("zh");
        let res = rebind_hud_hotkey(desired, is_zh);
        let active = active_hud_hotkey();
        daemon.sync_registered_hotkey_state(active, res.is_err());
    }
}

pub fn hud_lifecycle_try_blur_hide(blocked_by_ui: bool) -> Option<u64> {
    let now_ms = monotonic_now_ms();
    let tr = HUD_LIFECYCLE.lock().on_blur(now_ms, blocked_by_ui);
    if let crate::hud_lifecycle::HudTransition::Hide { epoch } = tr {
        hide_win32_hwnd(registered_hud_hwnd(), true);
        Some(epoch)
    } else {
        None
    }
}

pub fn hud_lifecycle_explicit_show() -> u64 {
    let now_ms = monotonic_now_ms();
    let (epoch, target_w, target_h, always_on_top) = {
        let mut st = HUD_LIFECYCLE.lock();
        let crate::hud_lifecycle::HudTransition::Show { epoch } = st.on_explicit_show(now_ms)
        else {
            unreachable!("on_explicit_show always returns Show");
        };
        let (w, h) = st.target_logical_size;
        (epoch, w, h, st.always_on_top)
    };
    show_win32_hwnd_near_cursor_with_topmost(registered_hud_hwnd(), target_w, target_h, always_on_top);
    epoch
}

pub fn hud_lifecycle_explicit_hide() -> Option<u64> {
    let tr = HUD_LIFECYCLE.lock().on_explicit_hide();
    if let crate::hud_lifecycle::HudTransition::Hide { epoch } = tr {
        hide_win32_hwnd(registered_hud_hwnd(), true);
        Some(epoch)
    } else {
        None
    }
}

pub(crate) fn monotonic_now_ms() -> u64 {
    let start = MONOTONIC_EPOCH.get_or_init(std::time::Instant::now);
    (start.elapsed().as_millis() as u64).saturating_add(1)
}

pub fn registered_hud_hwnd() -> usize {
    REGISTERED_HUD_HWND.load(std::sync::atomic::Ordering::SeqCst)
}

pub fn is_hud_always_on_top() -> bool {
    HUD_ALWAYS_ON_TOP.load(std::sync::atomic::Ordering::SeqCst)
}

/// Arm OS-level WndProc suppression synchronously on `WM_HOTKEY` (both wake and hide) so residual
/// `WM_CHAR` / `WM_SYSCHAR` / `WM_IME_COMPOSITION` messages are dropped before GPUI or IME sees them.
pub fn arm_hotkey_suppression(vk: u32) {
    let now = monotonic_now_ms();
    HOTKEY_SUPPRESSION.lock().arm(vk, now);
}
