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
    trim_process_heap, trim_win32_working_set,
};
pub use system_integration::{
    acquire_single_instance, ensure_win32_user_font_installed, is_win32_autostart_enabled,
    launch_silent_windows_installer, set_win32_autostart, SingleInstanceGuard,
};
pub use wndproc_guard::{
    apply_win32_rounded_corners, hud_window_corner_radius_px,
    register_hud_hwnd_and_install_guard,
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
