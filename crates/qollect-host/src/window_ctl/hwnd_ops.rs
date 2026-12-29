#[cfg(target_os = "windows")]
use super::geometry::{
    choose_window_position_near_cursor_scaled, compute_clamped_physical_popup_size,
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

/// Convert logical DIP dimensions to physical pixels for the monitor nearest `cursor`,
/// position the HUD near the cursor within that monitor's work area, and bring it to foreground.
#[cfg(target_os = "windows")]
pub fn show_win32_hwnd_near_cursor(raw_hwnd: usize, logical_w: i32, logical_h: i32) {
    use std::mem::size_of;
    use windows::Win32::Foundation::{HWND, POINT};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, HMONITOR, MONITORINFO,
        MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, IsIconic, SetForegroundWindow, SetWindowPos, ShowWindow, HWND_TOPMOST,
        SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_RESTORE, SW_SHOW,
    };

    if raw_hwnd == 0 {
        return;
    }
    let hwnd = HWND(raw_hwnd as *mut _);
    unsafe {
        if IsIconic(hwnd).as_bool() {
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

        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x,
            y,
            phys_w,
            phys_h,
            SWP_SHOWWINDOW,
        );
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
}

#[cfg(not(target_os = "windows"))]
pub fn show_win32_hwnd_near_cursor(_raw_hwnd: usize, _logical_w: i32, _logical_h: i32) {}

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
        GetWindowRect, SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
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
        let phys_w = ((logical_w.max(240) as f32) * scale).round() as i32;
        let phys_h = ((logical_h.max(240) as f32) * scale).round() as i32;
        let max_x = (mi.rcWork.right - phys_w).max(mi.rcWork.left);
        let max_y = (mi.rcWork.bottom - phys_h).max(mi.rcWork.top);
        let clamped_x = wr.left.clamp(mi.rcWork.left, max_x);
        let clamped_y = wr.top.clamp(mi.rcWork.top, max_y);
        if clamped_x != wr.left || clamped_y != wr.top {
            let _ = SetWindowPos(
                hwnd,
                None,
                clamped_x,
                clamped_y,
                0,
                0,
                SWP_NOZORDER | SWP_NOSIZE | SWP_NOACTIVATE,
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
