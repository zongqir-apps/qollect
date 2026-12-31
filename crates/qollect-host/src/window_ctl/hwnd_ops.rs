#[cfg(target_os = "windows")]
use super::geometry::{
    choose_window_position_centered_upper, choose_window_position_clamped,
    choose_window_position_near_cursor, compute_clamped_physical_popup_size, overlap_area,
    HudPositionMode,
};
#[cfg(target_os = "windows")]
use super::wndproc_guard::{cancel_and_detach_win32_ime, drain_pending_char_and_ime_messages};

/// Convert desired physical client/viewport size to outer Win32 `WindowRect` size by adding
/// the invisible `WS_THICKFRAME` border offset (`GetWindowRect - GetClientRect`, e.g. `16x8` at 96 DPI).
/// Without this compensation, passing logical client sizes directly to `SetWindowPos` shrinks
/// the viewport on every wake and ratchets persisted `normal_width`/`normal_height` down to minimum.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) fn client_to_outer_size(
    client_w: i32,
    client_h: i32,
    border_w: i32,
    border_h: i32,
    work_w: i32,
    work_h: i32,
) -> (i32, i32) {
    let bw = border_w.clamp(0, 64);
    let bh = border_h.clamp(0, 64);
    let outer_w = client_w.saturating_add(bw);
    let outer_h = client_h.saturating_add(bh);
    let max_w = if work_w > 0 { work_w.saturating_add(bw) } else { outer_w };
    let max_h = if work_h > 0 { work_h.saturating_add(bh) } else { outer_h };
    (outer_w.min(max_w).max(1), outer_h.min(max_h).max(1))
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
unsafe fn measure_window_border_offset(hwnd: windows::Win32::Foundation::HWND) -> (i32, i32) {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, GetWindowRect};

    let (mut wr, mut cr) = (RECT::default(), RECT::default());
    if GetWindowRect(hwnd, &mut wr).is_err() || GetClientRect(hwnd, &mut cr).is_err() {
        return (0, 0);
    }
    if cr.right <= cr.left || cr.bottom <= cr.top {
        return (0, 0);
    }
    (
        ((wr.right - wr.left) - (cr.right - cr.left)).clamp(0, 64),
        ((wr.bottom - wr.top) - (cr.bottom - cr.top)).clamp(0, 64),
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
        HWND_TOP, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
        SWP_SHOWWINDOW, SW_RESTORE,
    };

    if raw_hwnd == 0 {
        return;
    }
    let hwnd = HWND(raw_hwnd as *mut _);
    unsafe {
        let was_visible = IsWindowVisible(hwnd).as_bool();
        if IsIconic(hwnd).as_bool() || IsZoomed(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }

        let pos_mode = super::hud_position_mode();
        let target_monitor = match pos_mode {
            HudPositionMode::Cursor => resolve_target_monitor(hwnd, false),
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

        // Stage 2: Re-read settled target DPI, compute clamped physical popup size within
        // the monitor work area, center horizontally and slightly above center vertically,
        // and perform the single final show.
        let final_dpi = resolve_monitor_dpi(target_monitor)
            .unwrap_or_else(|| GetDpiForWindow(hwnd).max(96));
        let scale = (final_dpi as f32 / 96.0).clamp(1.0, 4.0);
        let (client_w, client_h) =
            compute_clamped_physical_popup_size(logical_w, logical_h, scale, scr_w, scr_h);
        let (border_w, border_h) = measure_window_border_offset(hwnd);
        let (phys_w, phys_h) =
            client_to_outer_size(client_w, client_h, border_w, border_h, scr_w, scr_h);

        let (x, y) = match pos_mode {
            HudPositionMode::Cursor => {
                let mut cursor = windows::Win32::Foundation::POINT { x: 0, y: 0 };
                if windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut cursor).is_ok() {
                    choose_window_position_near_cursor(
                        cursor.x, cursor.y, phys_w, phys_h, scr_x, scr_y, scr_w, scr_h,
                    )
                } else {
                    choose_window_position_centered_upper(phys_w, phys_h, scr_x, scr_y, scr_w, scr_h)
                }
            }
            HudPositionMode::Last => {
                if let Some((lx, ly)) = super::last_hud_position() {
                    choose_window_position_clamped(lx, ly, phys_w, phys_h, scr_x, scr_y, scr_w, scr_h)
                } else {
                    choose_window_position_centered_upper(phys_w, phys_h, scr_x, scr_y, scr_w, scr_h)
                }
            }
            HudPositionMode::Center => {
                choose_window_position_centered_upper(phys_w, phys_h, scr_x, scr_y, scr_w, scr_h)
            }
        };

        let z_order = if always_on_top {
            HWND_TOPMOST
        } else {
            HWND_TOP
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
        let (client_w, client_h) =
            compute_clamped_physical_popup_size(logical_w, logical_h, scale, work_w, work_h);
        let (border_w, border_h) = measure_window_border_offset(hwnd);
        let (phys_w, phys_h) =
            client_to_outer_size(client_w, client_h, border_w, border_h, work_w, work_h);
        let cur_w = wr.right - wr.left;
        let cur_h = wr.bottom - wr.top;
        let (clamped_x, clamped_y) = centered_resize_origin(
            wr.left,
            wr.top,
            cur_w,
            cur_h,
            phys_w,
            phys_h,
            mi.rcWork.left,
            mi.rcWork.top,
            mi.rcWork.right,
            mi.rcWork.bottom,
        );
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

/// Reclaim unused allocator & process heap memory without evicting hot working-set pages.
#[cfg(target_os = "windows")]
pub fn trim_process_heap() {
    use windows::Win32::System::Memory::{GetProcessHeap, HeapCompact, HEAP_FLAGS};

    unsafe {
        libmimalloc_sys::mi_collect(true);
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
    use super::{centered_resize_origin, client_to_outer_size};

    #[test]
    fn client_to_outer_size_compensates_thickframe_borders_and_clamps_bounds() {
        assert_eq!(client_to_outer_size(420, 540, 16, 8, 1920, 1080), (436, 548));
        assert_eq!(client_to_outer_size(300, 390, 16, 8, 1920, 1080), (316, 398));
        assert_eq!(client_to_outer_size(420, 540, -10, 999, 1920, 1080), (420, 604));
        assert_eq!(client_to_outer_size(420, 540, 16, 8, 400, 500), (416, 508));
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
