#[cfg(target_os = "windows")]
use super::geometry::{
    choose_window_position_centered_upper, choose_window_position_clamped,
    choose_window_position_near_caret, choose_window_position_near_cursor,
    compute_clamped_physical_popup_size, hud_shadow_pad_phys, outer_to_visual_origin,
    overlap_area, visual_to_outer_frame, HudPositionMode,
};
#[cfg(target_os = "windows")]
use super::wndproc_guard::{cancel_and_detach_win32_ime, drain_pending_char_and_ime_messages};

/// Win32 extended styles controlling Taskbar / Alt+Tab visibility for the transient PopUp HUD.
#[cfg_attr(all(not(target_os = "windows"), not(test)), allow(dead_code))]
pub(super) const WIN32_WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
#[cfg_attr(all(not(target_os = "windows"), not(test)), allow(dead_code))]
pub(super) const WIN32_WS_EX_APPWINDOW: u32 = 0x0004_0000;

/// Compute the HUD extended window style for `WindowKind::PopUp` + `DWMNCRP_DISABLED`:
/// sets `WS_EX_TOOLWINDOW` and clears `WS_EX_APPWINDOW` so the transient HUD stays out of
/// Windows Taskbar and Alt+Tab without needing a hidden Owner window hack (DWM rounding is
/// disabled so `WS_EX_TOOLWINDOW` causes zero 4px corner downgrade or `#C75050` close button).
#[cfg_attr(all(not(target_os = "windows"), not(test)), allow(dead_code))]
pub(super) fn compute_hud_popup_ex_style(current_ex_style: u32) -> u32 {
    (current_ex_style | WIN32_WS_EX_TOOLWINDOW) & !WIN32_WS_EX_APPWINDOW
}

/// Ensure the transient PopUp HUD stays hidden from Taskbar & Alt+Tab (`WS_EX_TOOLWINDOW`,
/// `!WS_EX_APPWINDOW`). Idempotent zero-cost early return once compliant.
#[cfg(target_os = "windows")]
pub(super) unsafe fn ensure_hud_popup_ex_style(hwnd: windows::Win32::Foundation::HWND) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
    };

    debug_assert_eq!(WIN32_WS_EX_TOOLWINDOW, WS_EX_TOOLWINDOW.0);
    debug_assert_eq!(WIN32_WS_EX_APPWINDOW, WS_EX_APPWINDOW.0);

    let current_ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
    let target_ex = compute_hud_popup_ex_style(current_ex);
    if current_ex == target_ex {
        return false;
    }
    let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, target_ex as isize);
    true
}

/// Compute a resize origin that preserves the window's visual center while clamping inside work area.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) fn centered_resize_origin(
    old_left: i32,
    old_top: i32,
    old_w: i32,
    old_h: i32,
    new_w: i32,
    new_h: i32,
    work_left: i32,
    work_top: i32,
    work_right: i32,
    work_bottom: i32,
) -> (i32, i32) {
    let target_left = old_left.saturating_add((old_w.saturating_sub(new_w)) / 2);
    let target_top = old_top.saturating_add((old_h.saturating_sub(new_h)) / 2);
    let max_x = work_right.saturating_sub(new_w).max(work_left);
    let max_y = work_bottom.saturating_sub(new_h).max(work_top);
    (
        target_left.clamp(work_left, max_x),
        target_top.clamp(work_top, max_y),
    )
}

#[cfg(target_os = "windows")]
pub fn is_win32_hwnd_visible_or_unbound(raw_hwnd: usize) -> bool {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindowVisible};

    if raw_hwnd == 0 {
        return true;
    }
    let hwnd = HWND(raw_hwnd as *mut _);
    unsafe { IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() }
}

#[cfg(not(target_os = "windows"))]
pub fn is_win32_hwnd_visible_or_unbound(_raw_hwnd: usize) -> bool {
    true
}

/// True only when the HWND is visible, not minimized, AND currently owns OS foreground focus.
/// Prevents `Alt+X` from hiding an unfocused HUD that was covered by another window (requiring two presses).
#[cfg(target_os = "windows")]
pub fn is_win32_hwnd_foreground(raw_hwnd: usize) -> bool {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsIconic, IsWindowVisible};

    if raw_hwnd == 0 {
        return false;
    }
    let hwnd = HWND(raw_hwnd as *mut _);
    unsafe {
        IsWindowVisible(hwnd).as_bool()
            && !IsIconic(hwnd).as_bool()
            && GetForegroundWindow() == hwnd
    }
}

#[cfg(not(target_os = "windows"))]
pub fn is_win32_hwnd_foreground(_raw_hwnd: usize) -> bool {
    false
}

/// True only when the HWND exists, is visible, and is not minimized (returns `false` for unbound HWND).
#[cfg(target_os = "windows")]
pub fn is_win32_hwnd_visible_not_iconic(raw_hwnd: usize) -> bool {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindowVisible};

    if raw_hwnd == 0 {
        return false;
    }
    let hwnd = HWND(raw_hwnd as *mut _);
    unsafe { IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() }
}

#[cfg(not(target_os = "windows"))]
pub fn is_win32_hwnd_visible_not_iconic(_raw_hwnd: usize) -> bool {
    false
}

/// True when another foreground window sits above `raw_hwnd` in z-order AND visually overlaps its rect.
#[cfg(target_os = "windows")]
pub fn is_win32_hwnd_occluded_by_foreground(raw_hwnd: usize) -> bool {
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindow, GetWindowRect, GW_HWNDPREV,
    };

    if raw_hwnd == 0 {
        return false;
    }
    let hwnd = HWND(raw_hwnd as *mut _);
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_invalid() || fg == hwnd {
            return false;
        }
        let mut fg_above = false;
        let mut cur = hwnd;
        for _ in 0..64 {
            let Ok(prev) = GetWindow(cur, GW_HWNDPREV) else {
                break;
            };
            if prev.is_invalid() || prev == cur {
                break;
            }
            if prev == fg {
                fg_above = true;
                break;
            }
            cur = prev;
        }
        if !fg_above {
            return false;
        }
        let mut wr = RECT::default();
        let mut fg_r = RECT::default();
        if GetWindowRect(hwnd, &mut wr).is_err() || GetWindowRect(fg, &mut fg_r).is_err() {
            return false;
        }
        let a = (wr.left, wr.top, (wr.right - wr.left).max(0), (wr.bottom - wr.top).max(0));
        let b = (
            fg_r.left,
            fg_r.top,
            (fg_r.right - fg_r.left).max(0),
            (fg_r.bottom - fg_r.top).max(0),
        );
        overlap_area(a, b) > 0
    }
}

#[cfg(not(target_os = "windows"))]
pub fn is_win32_hwnd_occluded_by_foreground(_raw_hwnd: usize) -> bool {
    false
}

#[cfg(target_os = "windows")]
unsafe fn resolve_target_monitor(
    hud_hwnd: windows::Win32::Foundation::HWND,
    prefer_foreground_window: bool,
) -> windows::Win32::Graphics::Gdi::HMONITOR {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{
        MonitorFromPoint, MonitorFromWindow, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetCursorPos, GetForegroundWindow, GetWindowThreadProcessId, IsIconic,
        IsWindowVisible,
    };

    if prefer_foreground_window {
        let fg = GetForegroundWindow();
        if !fg.is_invalid()
            && fg != hud_hwnd
            && IsWindowVisible(fg).as_bool()
            && !IsIconic(fg).as_bool()
        {
            let mut pid = 0u32;
            GetWindowThreadProcessId(fg, Some(&mut pid));
            if pid != 0 && pid != GetCurrentProcessId() {
                let mut class_buf = [0u16; 64];
                let len = GetClassNameW(fg, &mut class_buf);
                let is_ignored = if len > 0 {
                    let name = String::from_utf16_lossy(&class_buf[..len as usize]);
                    crate::win32_paste::is_ignored_shell_class(&name)
                } else {
                    false
                };
                if !is_ignored {
                    let mon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
                    if !mon.is_invalid() {
                        return mon;
                    }
                }
            }
        }
    }

    let mut cursor = POINT { x: 0, y: 0 };
    if GetCursorPos(&mut cursor).is_ok() {
        let mon = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
        if !mon.is_invalid() {
            return mon;
        }
    }

    MonitorFromWindow(hud_hwnd, MONITOR_DEFAULTTONEAREST)
}

/// Best-effort Win32 screen-space text caret probe (`GetGUIThreadInfo` + `ClientToScreen`).
/// Returns `Some((left, top, bottom))` when the foreground window reports a valid native caret.
#[cfg(target_os = "windows")]
unsafe fn resolve_foreground_caret_screen_rect(
    self_hwnd: windows::Win32::Foundation::HWND,
) -> Option<(i32, i32, i32)> {
    use std::mem::size_of;
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId, GUITHREADINFO,
    };

    let fg = GetForegroundWindow();
    if fg.0.is_null() || fg == self_hwnd {
        return None;
    }
    let tid = GetWindowThreadProcessId(fg, None);
    if tid == 0 {
        return None;
    }
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    if GetGUIThreadInfo(tid, &mut info).is_err() || info.hwndCaret.0.is_null() {
        return None;
    }
    let rc = info.rcCaret;
    if rc.left == 0 && rc.top == 0 && rc.right == 0 && rc.bottom == 0 {
        return None;
    }
    let mut top_left = POINT {
        x: rc.left,
        y: rc.top,
    };
    let mut bottom_left = POINT {
        x: rc.left,
        y: rc.bottom.max(rc.top.saturating_add(16)),
    };
    if !ClientToScreen(info.hwndCaret, &mut top_left).as_bool()
        || !ClientToScreen(info.hwndCaret, &mut bottom_left).as_bool()
    {
        return None;
    }
    if top_left.x <= -20_000 || top_left.y <= -20_000 {
        return None;
    }
    Some((top_left.x, top_left.y, bottom_left.y))
}

/// Convert logical DIP dimensions to physical pixels for the resolved target monitor,
/// position the HUD horizontally centered and slightly above center (32% of free height)
/// within that monitor's work area, and bring it to foreground directly on the UI thread
/// (zero synthetic `SendInput(VK_MENU)`).
#[cfg(target_os = "windows")]
pub fn show_win32_hwnd_centered_with_topmost(
    raw_hwnd: usize,
    logical_w: i32,
    logical_h: i32,
    always_on_top: bool,
    prefer_foreground_monitor: bool,
) {
    use std::mem::size_of;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
    use windows::Win32::UI::Input::KeyboardAndMouse::{SetActiveWindow, SetFocus};
    use windows::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, IsIconic,
        IsWindowVisible, IsZoomed, SetForegroundWindow, SetWindowPos, ShowWindow, HWND_NOTOPMOST,
        HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
        SW_RESTORE,
    };

    if raw_hwnd == 0 {
        return;
    }
    let hwnd = HWND(raw_hwnd as *mut _);
    unsafe {
        super::wndproc_guard::enforce_hud_window_chrome(hwnd, None);
        let was_visible = IsWindowVisible(hwnd).as_bool();
        if IsIconic(hwnd).as_bool() || IsZoomed(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }

        let pos_mode = super::hud_position_mode();
        let caret_rect = if pos_mode == HudPositionMode::Caret {
            resolve_foreground_caret_screen_rect(hwnd)
        } else {
            None
        };
        let target_monitor = match pos_mode {
            HudPositionMode::Cursor => resolve_target_monitor(hwnd, false),
            HudPositionMode::Caret => {
                if let Some((cx, cy, _)) = caret_rect {
                    let pt = windows::Win32::Foundation::POINT { x: cx, y: cy };
                    let mon = windows::Win32::Graphics::Gdi::MonitorFromPoint(
                        pt,
                        MONITOR_DEFAULTTONEAREST,
                    );
                    if !mon.is_invalid() {
                        mon
                    } else {
                        resolve_target_monitor(hwnd, false)
                    }
                } else {
                    resolve_target_monitor(hwnd, false)
                }
            }
            HudPositionMode::Last => {
                if let Some((lx, ly)) = super::last_hud_position() {
                    let pt = windows::Win32::Foundation::POINT { x: lx + 16, y: ly + 16 };
                    let mon = windows::Win32::Graphics::Gdi::MonitorFromPoint(
                        pt,
                        MONITOR_DEFAULTTONEAREST,
                    );
                    if !mon.is_invalid() {
                        mon
                    } else {
                        resolve_target_monitor(hwnd, prefer_foreground_monitor)
                    }
                } else {
                    resolve_target_monitor(hwnd, prefer_foreground_monitor)
                }
            }
            HudPositionMode::Center => resolve_target_monitor(hwnd, prefer_foreground_monitor),
        };
        let current_monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);

        let resolve_monitor_dpi = |mon: HMONITOR| -> Option<u32> {
            if mon.is_invalid() {
                return None;
            }
            let mut dpi_x: u32 = 96;
            let mut dpi_y: u32 = 96;
            if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_ok()
                && dpi_x >= 96
            {
                Some(dpi_x)
            } else {
                None
            }
        };

        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let (scr_x, scr_y, scr_w, scr_h) =
            if !target_monitor.is_invalid() && GetMonitorInfoW(target_monitor, &mut mi).as_bool() {
                (
                    mi.rcWork.left,
                    mi.rcWork.top,
                    (mi.rcWork.right - mi.rcWork.left).max(1),
                    (mi.rcWork.bottom - mi.rcWork.top).max(1),
                )
            } else {
                (0, 0, 1920, 1080)
            };

        let current_dpi = GetDpiForWindow(hwnd).max(96);
        let target_dpi_initial = resolve_monitor_dpi(target_monitor).unwrap_or(current_dpi);

        // Stage 1: When crossing monitors or DPI contexts while hidden, move onto the target
        // monitor first without resizing/activating so Windows delivers WM_DPICHANGED and settles
        // DPI without flashing an already-visible window to the top-left corner.
        let needs_dpi_settle = (!target_monitor.is_invalid() && current_monitor != target_monitor)
            || current_dpi != target_dpi_initial;
        if needs_dpi_settle && !was_visible {
            let _ = SetWindowPos(
                hwnd,
                None,
                scr_x,
                scr_y,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
            );
        }

        // Stage 2: Re-read settled target DPI, compute clamped physical visual card size within
        // the monitor work area, place visual card according to `hud_position_mode`, then expand
        // by `shadow_pad` on all 4 sides for the outer transparent PopUp HWND.
        let final_dpi = resolve_monitor_dpi(target_monitor)
            .unwrap_or_else(|| GetDpiForWindow(hwnd).max(96));
        let scale = (final_dpi as f32 / 96.0).clamp(1.0, 4.0);
        let (vis_w, vis_h) =
            compute_clamped_physical_popup_size(logical_w, logical_h, scale, scr_w, scr_h);
        let shadow_pad = hud_shadow_pad_phys(scale);

        let (vis_x, vis_y) = match pos_mode {
            HudPositionMode::Cursor => {
                let mut cursor = windows::Win32::Foundation::POINT { x: 0, y: 0 };
                if windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut cursor).is_ok() {
                    choose_window_position_near_cursor(
                        cursor.x, cursor.y, vis_w, vis_h, scr_x, scr_y, scr_w, scr_h,
                    )
                } else {
                    choose_window_position_centered_upper(vis_w, vis_h, scr_x, scr_y, scr_w, scr_h)
                }
            }
            HudPositionMode::Caret => {
                if let Some((cx, ctop, cbottom)) = caret_rect {
                    choose_window_position_near_caret(
                        cx, ctop, cbottom, vis_w, vis_h, scr_x, scr_y, scr_w, scr_h,
                    )
                } else {
                    let mut cursor = windows::Win32::Foundation::POINT { x: 0, y: 0 };
                    if windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut cursor).is_ok() {
                        choose_window_position_near_cursor(
                            cursor.x, cursor.y, vis_w, vis_h, scr_x, scr_y, scr_w, scr_h,
                        )
                    } else {
                        choose_window_position_centered_upper(
                            vis_w, vis_h, scr_x, scr_y, scr_w, scr_h,
                        )
                    }
                }
            }
            HudPositionMode::Last => {
                if let Some((lx, ly)) = super::last_hud_position() {
                    choose_window_position_clamped(lx, ly, vis_w, vis_h, scr_x, scr_y, scr_w, scr_h)
                } else {
                    choose_window_position_centered_upper(vis_w, vis_h, scr_x, scr_y, scr_w, scr_h)
                }
            }
            HudPositionMode::Center => {
                choose_window_position_centered_upper(vis_w, vis_h, scr_x, scr_y, scr_w, scr_h)
            }
        };

        let (x, y, phys_w, phys_h) = visual_to_outer_frame(vis_x, vis_y, vis_w, vis_h, shadow_pad);

        // `WindowKind::PopUp` starts with `WS_EX_TOPMOST`; pass `HWND_NOTOPMOST` when unpinned so
        // the HUD cleanly drops topmost z-order instead of remaining stuck above normal apps.
        let z_order = if always_on_top {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        let _ = SetWindowPos(
            hwnd,
            Some(z_order),
            x,
            y,
            phys_w,
            phys_h,
            SWP_SHOWWINDOW,
        );
        let _ = SetForegroundWindow(hwnd);
        let _ = SetActiveWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
        if GetForegroundWindow() != hwnd {
            let fg = GetForegroundWindow();
            let fg_tid = if fg.is_invalid() {
                0
            } else {
                GetWindowThreadProcessId(fg, None)
            };
            let cur_tid = GetCurrentThreadId();
            let attached =
                fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(cur_tid, fg_tid, true).as_bool();
            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetActiveWindow(hwnd);
            let _ = SetFocus(Some(hwnd));
            if attached {
                let _ = AttachThreadInput(cur_tid, fg_tid, false);
            }
        }
        if GetForegroundWindow() != hwnd && !always_on_top {
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
            let _ = SetWindowPos(hwnd, Some(HWND_NOTOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn show_win32_hwnd_centered_with_topmost(
    _raw_hwnd: usize,
    _logical_w: i32,
    _logical_h: i32,
    _always_on_top: bool,
    _prefer_foreground_monitor: bool,
) {
}

pub fn show_win32_hwnd_centered(raw_hwnd: usize, logical_w: i32, logical_h: i32) {
    show_win32_hwnd_centered_with_topmost(
        raw_hwnd,
        logical_w,
        logical_h,
        super::is_hud_always_on_top(),
        true,
    );
}

/// Clamp a visible Win32 window's position inside its current monitor's work area after a density
/// resize (e.g. Mini -> Normal near screen right/bottom edge) so it never overflows off-screen.
#[cfg(target_os = "windows")]
pub fn clamp_win32_hwnd_to_work_area(raw_hwnd: usize, logical_w: i32, logical_h: i32) {
    use std::mem::size_of;
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowRect, SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER,
    };

    if raw_hwnd == 0 {
        return;
    }
    let hwnd = HWND(raw_hwnd as *mut _);
    unsafe {
        let mut wr = RECT::default();
        if GetWindowRect(hwnd, &mut wr).is_err() {
            return;
        }
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if monitor.is_invalid() || !GetMonitorInfoW(monitor, &mut mi).as_bool() {
            return;
        }
        let scale = (GetDpiForWindow(hwnd).max(96) as f32 / 96.0).clamp(1.0, 4.0);
        let work_w = (mi.rcWork.right - mi.rcWork.left).max(1);
        let work_h = (mi.rcWork.bottom - mi.rcWork.top).max(1);
        let (vis_w, vis_h) =
            compute_clamped_physical_popup_size(logical_w, logical_h, scale, work_w, work_h);
        let shadow_pad = hud_shadow_pad_phys(scale);
        let cur_w = wr.right - wr.left;
        let cur_h = wr.bottom - wr.top;
        let (cur_vis_x, cur_vis_y) = outer_to_visual_origin(wr.left, wr.top, shadow_pad);
        let cur_vis_w = cur_w.saturating_sub(shadow_pad.saturating_mul(2)).max(1);
        let cur_vis_h = cur_h.saturating_sub(shadow_pad.saturating_mul(2)).max(1);
        let (clamped_vis_x, clamped_vis_y) = centered_resize_origin(
            cur_vis_x,
            cur_vis_y,
            cur_vis_w,
            cur_vis_h,
            vis_w,
            vis_h,
            mi.rcWork.left,
            mi.rcWork.top,
            mi.rcWork.right,
            mi.rcWork.bottom,
        );
        let (clamped_x, clamped_y, phys_w, phys_h) =
            visual_to_outer_frame(clamped_vis_x, clamped_vis_y, vis_w, vis_h, shadow_pad);
        if clamped_x != wr.left || clamped_y != wr.top || cur_w != phys_w || cur_h != phys_h {
            let _ = SetWindowPos(
                hwnd,
                None,
                clamped_x,
                clamped_y,
                phys_w,
                phys_h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn clamp_win32_hwnd_to_work_area(_raw_hwnd: usize, _logical_w: i32, _logical_h: i32) {}

#[cfg(target_os = "windows")]
pub fn hide_win32_hwnd(raw_hwnd: usize, synchronous_on_ui_thread: bool) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, ShowWindowAsync, SW_HIDE};

    if raw_hwnd == 0 {
        return;
    }
    let hwnd = HWND(raw_hwnd as *mut _);
    unsafe {
        if synchronous_on_ui_thread {
            super::resize_drag::finish_drag(hwnd, true);
            cancel_and_detach_win32_ime(hwnd);
            drain_pending_char_and_ime_messages(hwnd);
            let _ = ShowWindow(hwnd, SW_HIDE);
        } else {
            let _ = ShowWindowAsync(hwnd, SW_HIDE);
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn hide_win32_hwnd(_raw_hwnd: usize, _synchronous_on_ui_thread: bool) {}

#[cfg(target_os = "windows")]
pub fn set_win32_hwnd_always_on_top(raw_hwnd: usize, always_on_top: bool) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    };

    if raw_hwnd != 0 && raw_hwnd == super::registered_hud_hwnd() {
        super::set_hud_always_on_top_state(always_on_top);
    }
    if raw_hwnd == 0 {
        return;
    }
    let hwnd = HWND(raw_hwnd as *mut _);
    let insert_after = if always_on_top {
        HWND_TOPMOST
    } else {
        HWND_NOTOPMOST
    };
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(insert_after),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

#[cfg(not(target_os = "windows"))]
pub fn set_win32_hwnd_always_on_top(_raw_hwnd: usize, _always_on_top: bool) {}

/// Reclaim unused process heap memory without evicting hot working-set pages.
#[cfg(target_os = "windows")]
pub fn trim_process_heap() {
    use windows::Win32::System::Memory::{GetProcessHeap, HeapCompact, HEAP_FLAGS};

    unsafe {
        if let Ok(heap) = GetProcessHeap() {
            let _ = HeapCompact(heap, HEAP_FLAGS(0));
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn trim_process_heap() {
    unsafe {
        libmimalloc_sys::mi_collect(true);
    }
}

/// Deep idle trim: compact heaps and empty Windows physical working set (intended for >= 1h idle).
#[cfg(target_os = "windows")]
pub fn trim_win32_working_set() {
    use windows::Win32::System::ProcessStatus::K32EmptyWorkingSet;
    use windows::Win32::System::Threading::GetCurrentProcess;

    trim_process_heap();
    unsafe {
        let _ = K32EmptyWorkingSet(GetCurrentProcess());
    }
}

#[cfg(not(target_os = "windows"))]
pub fn trim_win32_working_set() {
    trim_process_heap();
}

#[cfg(test)]
mod tests {
    use super::{
        centered_resize_origin, compute_hud_popup_ex_style, WIN32_WS_EX_APPWINDOW,
        WIN32_WS_EX_TOOLWINDOW,
    };

    #[test]
    fn hud_popup_ex_style_sets_toolwindow_and_clears_appwindow_idempotently() {
        let top_noredir = 0x0020_0008_u32; // WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST
        let dirty = top_noredir | WIN32_WS_EX_APPWINDOW;
        let next = compute_hud_popup_ex_style(dirty);
        assert_eq!(next & WIN32_WS_EX_TOOLWINDOW, WIN32_WS_EX_TOOLWINDOW);
        assert_eq!(next & WIN32_WS_EX_APPWINDOW, 0);
        assert_eq!(next & top_noredir, top_noredir);
        assert_eq!(compute_hud_popup_ex_style(next), next);
    }

    #[test]
    fn centered_resize_origin_keeps_visual_center_and_clamps_to_work_area() {
        // Normal (420x540) -> Mini (300x390) shrinks symmetrically around center.
        assert_eq!(
            centered_resize_origin(750, 200, 420, 540, 300, 390, 0, 0, 1920, 1040),
            (810, 275)
        );
        // Expanding near right/bottom edge clamps cleanly inside work area.
        assert_eq!(
            centered_resize_origin(1600, 640, 300, 390, 420, 540, 0, 0, 1920, 1040),
            (1500, 500)
        );
    }
}
