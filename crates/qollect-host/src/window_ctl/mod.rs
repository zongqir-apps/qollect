mod geometry;
mod hwnd_ops;
#[cfg(target_os = "windows")]
mod resize_drag;
mod runtime;
mod system_integration;
mod wndproc_guard;

use runtime::{HUD_HANDLES, HUD_RUNTIME};

pub(crate) use geometry::normalized_instance_hash;
pub use geometry::{
    choose_window_position_centered_upper, choose_window_position_clamped,
    choose_window_position_near_caret, choose_window_position_near_cursor,
    compute_clamped_physical_popup_size, compute_resized_outer_rect, hit_test_rounded_hud_frame,
    hud_shadow_pad_phys, is_point_inside_rounded_card, outer_to_visual_origin,
    resolve_default_app_data_dir, should_start_minimized_from_args, visual_to_outer_frame,
    HudHitFrame, HudHitZone, HudPositionMode, HudResizeConstraints, HudResizeEdge, PhysRect,
    HUD_CORNER_RADIUS_DIP, HUD_MINI_CORNER_RADIUS_DIP, HUD_RESIZE_CORNER_SPAN_DIP,
    HUD_RESIZE_INNER_GRIP_DIP, HUD_RESIZE_OUTER_GRIP_DIP, HUD_SHADOW_PAD_DIP,
};
pub use hwnd_ops::{
    clamp_win32_hwnd_to_work_area, hide_win32_hwnd, is_win32_hwnd_foreground,
    is_win32_hwnd_occluded_by_foreground, is_win32_hwnd_visible_not_iconic,
    is_win32_hwnd_visible_or_unbound, set_win32_hwnd_always_on_top, show_win32_hwnd_centered,
    show_win32_hwnd_centered_with_topmost, trim_process_heap, trim_win32_working_set,
};
pub use system_integration::{
    acquire_single_instance, ensure_win32_user_font_installed, ensure_win32_user_fonts_installed,
    is_win32_autostart_enabled, launch_silent_windows_installer, set_win32_autostart,
    SingleInstanceGuard,
};
#[cfg(target_os = "windows")]
pub(crate) use wndproc_guard::{post_hud_command, post_native_drag_start};
pub use wndproc_guard::{
    apply_win32_rounded_corners, hud_window_corner_radius_px,
    register_hud_hwnd_and_install_guard, register_hud_hwnd_and_install_guard_themed,
    HudWindowCommand,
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

#[cfg(target_os = "windows")]
pub(crate) fn set_tray_helper_hwnd(raw: usize) {
    HUD_HANDLES.store_tray_helper_hwnd(raw);
}
#[cfg(target_os = "windows")]
pub(crate) fn tray_helper_hwnd() -> usize {
    HUD_HANDLES.tray_helper_hwnd()
}

#[cfg(target_os = "windows")]
pub(crate) fn classify_win32_hwnd_deactivate_target(
    raw_hwnd: usize,
) -> crate::hud_lifecycle::DeactivateTarget {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetForegroundWindow};

    let hwnd = if raw_hwnd != 0 {
        HWND(raw_hwnd as *mut _)
    } else {
        unsafe { GetForegroundWindow() }
    };
    if hwnd.is_invalid() {
        return crate::hud_lifecycle::DeactivateTarget::ExternalApp;
    }
    let resolved = hwnd.0 as usize;
    if resolved != 0 && resolved == tray_helper_hwnd() {
        return crate::hud_lifecycle::DeactivateTarget::OwnTrayHelper;
    }
    let mut class_buf = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd, &mut class_buf) };
    if len <= 0 {
        return crate::hud_lifecycle::DeactivateTarget::ExternalApp;
    }
    let name = String::from_utf16_lossy(&class_buf[..len as usize]);
    crate::hud_lifecycle::classify_deactivate_window_class(&name)
}

pub fn set_hud_position_mode(mode: HudPositionMode) {
    HUD_RUNTIME.placement.lock().mode = mode;
}

pub fn hud_position_mode() -> HudPositionMode {
    HUD_RUNTIME.placement.lock().mode
}

#[cfg(target_os = "windows")]
pub(crate) fn set_hud_in_native_drag(active: bool) {
    HUD_RUNTIME.lifecycle.lock().set_in_native_drag(active);
}

pub fn record_last_hud_position(x: i32, y: i32) {
    HUD_RUNTIME.placement.lock().last_position = Some((x, y));
}

pub fn last_hud_position() -> Option<(i32, i32)> {
    HUD_RUNTIME.placement.lock().last_position
}

/// Update the logical visual-card min/max resize bounds enforced during interactive border drag
/// (called by the desktop shell whenever `ui_scale` initializes or changes).
pub fn set_hud_resize_bounds_logical(min_w: i32, min_h: i32, max_w: i32, max_h: i32) {
    let min_w = min_w.max(200);
    let min_h = min_h.max(200);
    HUD_RUNTIME.placement.lock().resize_bounds = runtime::HudResizeBoundsLogical {
        min_w,
        min_h,
        max_w: max_w.max(min_w),
        max_h: max_h.max(min_h),
    };
}

/// Detect whether the OS prefers reduced UI motion (`SPI_GETCLIENTAREAANIMATION` on Windows;
/// `QOLLECT_REDUCE_MOTION=1` override on all platforms).
pub fn prefers_reduced_motion() -> bool {
    if let Ok(raw) = std::env::var("QOLLECT_REDUCE_MOTION") {
        let v = raw.trim().to_ascii_lowercase();
        if matches!(v.as_str(), "1" | "true" | "yes" | "on") {
            return true;
        }
        if matches!(v.as_str(), "0" | "false" | "no" | "off") {
            return false;
        }
    }
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::UI::WindowsAndMessaging::{
            SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
        };
        let mut enabled: i32 = 1;
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&mut enabled as *mut i32).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
            .is_ok()
        };
        if ok {
            return enabled == 0;
        }
    }
    false
}

pub fn init_hud_lifecycle(initial_visible: bool, logical_w: i32, logical_h: i32) {
    *HUD_RUNTIME.lifecycle.lock() =
        crate::hud_lifecycle::HudLifecycleState::new(initial_visible, logical_w, logical_h);
}

pub fn set_hud_target_logical_size(logical_w: i32, logical_h: i32) {
    HUD_RUNTIME
        .lifecycle
        .lock()
        .set_target_logical_size(logical_w, logical_h);
}

#[cfg_attr(all(not(target_os = "windows"), not(test)), allow(dead_code))]
pub(super) fn set_hud_always_on_top_state(always_on_top: bool) {
    HUD_RUNTIME.lifecycle.lock().set_always_on_top(always_on_top);
}

pub fn hud_lifecycle_is_visible() -> bool {
    HUD_RUNTIME.lifecycle.lock().visible
}

pub fn hud_lifecycle_epoch() -> u64 {
    HUD_RUNTIME.lifecycle.lock().epoch
}

pub fn active_hud_hotkey() -> Option<crate::hotkey::ParsedGlobalHotkey> {
    HUD_RUNTIME.active_hotkey.lock().clone()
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
    *HUD_RUNTIME.event_sink.lock() = Some(daemon.event_sender());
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
    #[cfg(target_os = "windows")]
    let live_target = Some(classify_win32_hwnd_deactivate_target(0));
    #[cfg(not(target_os = "windows"))]
    let live_target = None;
    let tr = HUD_RUNTIME
        .lifecycle
        .lock()
        .on_blur_with_target(now_ms, blocked_by_ui, live_target);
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
        let mut st = HUD_RUNTIME.lifecycle.lock();
        let crate::hud_lifecycle::HudTransition::Show { epoch } = st.on_explicit_show(now_ms)
        else {
            unreachable!("on_explicit_show always returns Show");
        };
        let (w, h) = st.target_logical_size;
        (epoch, w, h, st.always_on_top)
    };
    show_win32_hwnd_centered_with_topmost(
        registered_hud_hwnd(),
        target_w,
        target_h,
        always_on_top,
        true,
    );
    epoch
}

pub fn hud_lifecycle_explicit_hide() -> Option<u64> {
    let tr = HUD_RUNTIME.lifecycle.lock().on_explicit_hide();
    if let crate::hud_lifecycle::HudTransition::Hide { epoch } = tr {
        hide_win32_hwnd(registered_hud_hwnd(), true);
        Some(epoch)
    } else {
        None
    }
}

pub(crate) fn monotonic_now_ms() -> u64 {
    HUD_RUNTIME.monotonic_now_ms()
}

pub fn registered_hud_hwnd() -> usize {
    HUD_HANDLES.hud_hwnd()
}

pub fn is_hud_always_on_top() -> bool {
    HUD_RUNTIME.lifecycle.lock().always_on_top
}

/// Arm OS-level WndProc suppression synchronously on `WM_HOTKEY` (both wake and hide) so residual
/// `WM_CHAR` / `WM_SYSCHAR` / `WM_IME_COMPOSITION` messages are dropped before GPUI or IME sees them.
pub fn arm_hotkey_suppression(vk: u32) {
    let now = monotonic_now_ms();
    HUD_RUNTIME.hotkey_suppression.lock().arm(vk, now);
}

#[cfg(test)]
pub(crate) use geometry::single_instance_mutex_name;
