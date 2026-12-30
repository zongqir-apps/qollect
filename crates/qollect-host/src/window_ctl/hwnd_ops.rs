#[cfg(target_os = "windows")]
use super::geometry::{
    choose_window_position_near_cursor_scaled, compute_clamped_physical_popup_size, overlap_area,
};
#[cfg(target_os = "windows")]
use super::wndproc_guard::{cancel_and_detach_win32_ime, drain_pending_char_and_ime_messages};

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

/// Convert logical DIP dimensions to physical pixels for the monitor nearest `cursor`,
/// position the HUD near the cursor within that monitor's work area, and bring it to foreground
/// directly on the UI thread (zero synthetic `SendInput(VK_MENU)`).
#[cfg(target_os = "windows")]
pub fn show_win32_hwnd_near_cursor_with_topmost(
    raw_hwnd: usize,
    logical_w: i32,
    logical_h: i32,
    always_on_top: bool,
) {
    use std::mem::size_of;
    use windows::Win32::Foundation::{HWND, POINT};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, HMONITOR, MONITORINFO,
        MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
    use windows::Win32::UI::Input::KeyboardAndMouse::{SetActiveWindow, SetFocus};
    use windows::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, GetCursorPos, GetForegroundWindow, GetWindowThreadProcessId, IsIconic,
        IsZoomed, SetForegroundWindow, SetWindowPos, ShowWindow, HWND_NOTOPMOST, HWND_TOP,
        HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
        SW_RESTORE, SW_SHOW,
    };

    if raw_hwnd == 0 {
        return;
    }
    let hwnd = HWND(raw_hwnd as *mut _);
    unsafe {
        if IsIconic(hwnd).as_bool() || IsZoomed(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }

        let mut cursor = POINT { x: 400, y: 300 };
        let _ = GetCursorPos(&mut cursor);

        let target_monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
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

        // Stage 1: When crossing monitors or DPI contexts, move onto the target monitor first
        // without resizing/activating so Windows delivers WM_DPICHANGED and settles DPI.
        let needs_dpi_settle = (!target_monitor.is_invalid() && current_monitor != target_monitor)
            || current_dpi != target_dpi_initial;
        if needs_dpi_settle {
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
        // the monitor work area, scale gap/avoid_rect, and perform the final show.
        let final_dpi = resolve_monitor_dpi(target_monitor)
            .unwrap_or_else(|| GetDpiForWindow(hwnd).max(96));
        let scale = (final_dpi as f32 / 96.0).clamp(1.0, 4.0);
        let (phys_w, phys_h) =
            compute_clamped_physical_popup_size(logical_w, logical_h, scale, scr_w, scr_h);

        let (x, y) = choose_window_position_near_cursor_scaled(
            cursor.x, cursor.y, phys_w, phys_h, scr_x, scr_y, scr_w, scr_h, scale,
        );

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
        let _ = ShowWindow(hwnd, SW_SHOW);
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
pub fn show_win32_hwnd_near_cursor_with_topmost(
    _raw_hwnd: usize,
    _logical_w: i32,
    _logical_h: i32,
    _always_on_top: bool,
) {
}

pub fn show_win32_hwnd_near_cursor(raw_hwnd: usize, logical_w: i32, logical_h: i32) {
    show_win32_hwnd_near_cursor_with_topmost(
        raw_hwnd,
        logical_w,
        logical_h,
        super::is_hud_always_on_top(),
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
        let (phys_w, phys_h) =
            compute_clamped_physical_popup_size(logical_w, logical_h, scale, work_w, work_h);
        let max_x = (mi.rcWork.right - phys_w).max(mi.rcWork.left);
        let max_y = (mi.rcWork.bottom - phys_h).max(mi.rcWork.top);
        let clamped_x = wr.left.clamp(mi.rcWork.left, max_x);
        let clamped_y = wr.top.clamp(mi.rcWork.top, max_y);
        let cur_w = wr.right - wr.left;
        let cur_h = wr.bottom - wr.top;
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
        super::HUD_ALWAYS_ON_TOP.store(always_on_top, std::sync::atomic::Ordering::SeqCst);
        super::HUD_LIFECYCLE.lock().set_always_on_top(always_on_top);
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
