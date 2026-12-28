use std::path::PathBuf;

fn overlap_area(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> i64 {
    let ax2 = a.0 + a.2;
    let ay2 = a.1 + a.3;
    let bx2 = b.0 + b.2;
    let by2 = b.1 + b.3;

    let x_overlap = (ax2.min(bx2) - a.0.max(b.0)).max(0) as i64;
    let y_overlap = (ay2.min(by2) - a.1.max(b.1)).max(0) as i64;
    x_overlap * y_overlap
}

/// Normalize an instance key (trim whitespace and trailing path separators, ASCII-lowercase)
/// and compute a deterministic 64-bit FNV-1a hash shared by the single-instance mutex and
/// tray daemon wake window title.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn normalized_instance_hash(instance_key: &str) -> u64 {
    let normalized = instance_key
        .trim()
        .trim_end_matches(['/', '\\'])
        .to_ascii_lowercase();
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in normalized.bytes() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn single_instance_mutex_name(instance_key: &str) -> String {
    format!("Local\\QollectGpui_{:016x}", normalized_instance_hash(instance_key))
}

/// Compute DPI-scaled physical popup dimensions clamped within the target monitor's work area.
pub fn compute_clamped_physical_popup_size(
    logical_w: i32,
    logical_h: i32,
    scale: f32,
    work_w: i32,
    work_h: i32,
) -> (i32, i32) {
    let safe_scale = scale.clamp(1.0, 4.0);
    let raw_w = ((logical_w.max(240) as f32) * safe_scale).round() as i32;
    let raw_h = ((logical_h.max(240) as f32) * safe_scale).round() as i32;
    let clamped_w = if work_w > 0 { raw_w.min(work_w) } else { raw_w };
    let clamped_h = if work_h > 0 { raw_h.min(work_h) } else { raw_h };
    (clamped_w.max(1), clamped_h.max(1))
}

/// Choose an on-screen HUD popup coordinate near `(cursor_x, cursor_y)` using DPI-scaled gap
/// and caret avoidance box while minimizing monitor boundary clamping.
#[allow(clippy::too_many_arguments)]
pub fn choose_window_position_near_cursor_scaled(
    cursor_x: i32,
    cursor_y: i32,
    win_w: i32,
    win_h: i32,
    scr_x: i32,
    scr_y: i32,
    scr_w: i32,
    scr_h: i32,
    scale: f32,
) -> (i32, i32) {
    let safe_scale = scale.clamp(1.0, 4.0);
    let gap = (18.0 * safe_scale).round() as i32;
    let avoid_w = (300.0 * safe_scale).round() as i32;
    let avoid_h = (84.0 * safe_scale).round() as i32;
    let avoid_off_x = (150.0 * safe_scale).round() as i32;
    let avoid_off_y = (38.0 * safe_scale).round() as i32;
    let avoid_rect = (
        cursor_x - avoid_off_x,
        cursor_y - avoid_off_y,
        avoid_w,
        avoid_h,
    );

    let max_x = scr_x + (scr_w - win_w).max(0);
    let max_y = scr_y + (scr_h - win_h).max(0);

    let candidates = [
        (cursor_x + gap, cursor_y + gap),
        (cursor_x + gap, cursor_y - win_h - gap),
        (cursor_x - win_w - gap, cursor_y + gap),
        (cursor_x - win_w - gap, cursor_y - win_h - gap),
        (cursor_x + gap, cursor_y - (win_h / 2)),
        (cursor_x - win_w - gap, cursor_y - (win_h / 2)),
    ];

    let mut best = (scr_x, scr_y);
    let mut best_score = (i64::MAX, i64::MAX, i64::MAX);

    for (raw_x, raw_y) in candidates {
        let x = raw_x.clamp(scr_x, max_x);
        let y = raw_y.clamp(scr_y, max_y);

        let win_rect = (x, y, win_w, win_h);
        let overlap = overlap_area(win_rect, avoid_rect);
        let clamp_penalty = (x - raw_x).abs() as i64 + (y - raw_y).abs() as i64;
        let proximity = ((x - cursor_x).abs() + (y - cursor_y).abs()) as i64;

        let score = (overlap, clamp_penalty, proximity);
        if score < best_score {
            best = (x, y);
            best_score = score;
        }
    }

    best
}

/// Choose an on-screen HUD popup coordinate near `(cursor_x, cursor_y)` that avoids
/// occluding the active text caret rect while minimizing monitor boundary clamping.
#[allow(clippy::too_many_arguments)]
pub fn choose_window_position_near_cursor(
    cursor_x: i32,
    cursor_y: i32,
    win_w: i32,
    win_h: i32,
    scr_x: i32,
    scr_y: i32,
    scr_w: i32,
    scr_h: i32,
) -> (i32, i32) {
    choose_window_position_near_cursor_scaled(
        cursor_x, cursor_y, win_w, win_h, scr_x, scr_y, scr_w, scr_h, 1.0,
    )
}

pub fn should_start_minimized_from_args<I, S>(args: I) -> bool
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    args.into_iter().any(|arg| {
        matches!(
            arg.as_ref().trim(),
            "--minimized" | "--silent" | "--background" | "--tray"
        )
    })
}

/// Resolve Qollect's data directory:
/// 1) `QOLLECT_DATA_DIR` environment override (for isolated side-by-side runs);
/// 2) OS-standard application data path matching existing Qollect installations.
pub fn resolve_default_app_data_dir(app_identifier: &str) -> PathBuf {
    if let Ok(custom) = std::env::var("QOLLECT_DATA_DIR") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            if !appdata.trim().is_empty() {
                return PathBuf::from(appdata).join(app_identifier);
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME") {
            if !home.trim().is_empty() {
                return PathBuf::from(home)
                    .join("Library")
                    .join("Application Support")
                    .join(app_identifier);
            }
        }
    }

    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg).join(app_identifier);
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join(app_identifier);
        }
    }

    std::env::temp_dir().join(app_identifier)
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

#[cfg(target_os = "windows")]
pub fn trim_win32_working_set() {
    use windows::Win32::System::Memory::{GetProcessHeap, HeapCompact, HEAP_FLAGS};
    use windows::Win32::System::ProcessStatus::K32EmptyWorkingSet;
    use windows::Win32::System::Threading::GetCurrentProcess;

    unsafe {
        libmimalloc_sys::mi_collect(true);
        if let Ok(heap) = GetProcessHeap() {
            let _ = HeapCompact(heap, HEAP_FLAGS(0));
        }
        let _ = K32EmptyWorkingSet(GetCurrentProcess());
    }
}

#[cfg(not(target_os = "windows"))]
pub fn trim_win32_working_set() {
    unsafe {
        libmimalloc_sys::mi_collect(true);
    }
}

/// Install a bundled TTF into the Windows per-user Font Collection (`%LOCALAPPDATA%\Microsoft\Windows\Fonts`
/// + `HKCU\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts` + `AddFontResourceW`) without requiring UAC.
/// DirectWrite `GetSystemFontCollection` then maps the font via OS shared file-backed pages
/// (0 bytes Rust heap, 0 bytes `IDWriteInMemoryFontFileLoader` private copy).
#[cfg(target_os = "windows")]
pub fn ensure_win32_user_font_installed(ttf_path: &std::path::Path, display_name: &str) -> bool {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Graphics::Gdi::{AddFontResourceExW, AddFontResourceW, FR_PRIVATE};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE,
        REG_OPTION_NON_VOLATILE, REG_SZ,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_FONTCHANGE,
    };

    if !ttf_path.is_file() {
        return false;
    }
    let Some(file_name) = ttf_path.file_name() else {
        return false;
    };
    let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") else {
        return false;
    };

    let fonts_dir = std::path::PathBuf::from(local_app_data)
        .join("Microsoft")
        .join("Windows")
        .join("Fonts");
    if std::fs::create_dir_all(&fonts_dir).is_err() {
        return false;
    }

    let dest_path = fonts_dir.join(file_name);
    let src_len = std::fs::metadata(ttf_path).map(|m| m.len()).unwrap_or(0);
    let dst_len = std::fs::metadata(&dest_path).map(|m| m.len()).unwrap_or(0);
    let mut newly_installed = false;
    if src_len == 0 {
        return false;
    }
    if dst_len != src_len {
        if std::fs::copy(ttf_path, &dest_path).is_err() {
            return false;
        }
        newly_installed = true;
    }

    let to_wide = |s: &OsStr| -> Vec<u16> { s.encode_wide().chain(std::iter::once(0)).collect() };
    let dest_wide = to_wide(dest_path.as_os_str());
    let key_wide = to_wide(OsStr::new(
        "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Fonts",
    ));
    let val_name_wide = to_wide(OsStr::new(display_name));

    unsafe {
        let mut hkey = HKEY::default();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(key_wide.as_ptr()),
            Some(0),
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
        .is_ok()
        {
            let byte_slice = std::slice::from_raw_parts(
                dest_wide.as_ptr().cast::<u8>(),
                dest_wide.len() * std::mem::size_of::<u16>(),
            );
            let _ = RegSetValueExW(
                hkey,
                PCWSTR(val_name_wide.as_ptr()),
                Some(0),
                REG_SZ,
                Some(byte_slice),
            );
            let _ = RegCloseKey(hkey);
        }

        let _ = AddFontResourceW(PCWSTR(dest_wide.as_ptr()));
        let _ = AddFontResourceExW(PCWSTR(dest_wide.as_ptr()), FR_PRIVATE, None);
        if newly_installed {
            let _ = SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_FONTCHANGE,
                windows::Win32::Foundation::WPARAM(0),
                windows::Win32::Foundation::LPARAM(0),
                SMTO_ABORTIFHUNG,
                1000,
                None,
            );
        }
    }

    true
}

#[cfg(not(target_os = "windows"))]
pub fn ensure_win32_user_font_installed(_ttf_path: &std::path::Path, _display_name: &str) -> bool {
    false
}

/// Process-lifetime single-instance guard backed by Win32 `CreateMutexW`.
/// Dropped automatically on process exit to release the named mutex.
pub struct SingleInstanceGuard {
    #[cfg(target_os = "windows")]
    raw_handle: usize,
}

#[cfg(target_os = "windows")]
impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if self.raw_handle != 0 {
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(
                    windows::Win32::Foundation::HANDLE(self.raw_handle as *mut _),
                );
            }
        }
    }
}

/// Acquire a process-unique OS mutex for `instance_key`.
/// Returns `Some(guard)` if this process is the sole owner, or `None` if another instance already holds it.
#[cfg(target_os = "windows")]
pub fn acquire_single_instance(instance_key: &str) -> Option<SingleInstanceGuard> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS,
    };
    use windows::Win32::System::Threading::CreateMutexW;

    let mutex_name = single_instance_mutex_name(instance_key);
    let wide: Vec<u16> = OsStr::new(&mutex_name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        match CreateMutexW(None, false, PCWSTR(wide.as_ptr())) {
            Ok(handle) => {
                if GetLastError() == ERROR_ALREADY_EXISTS {
                    let _ = CloseHandle(handle);
                    return None;
                }
                Some(SingleInstanceGuard {
                    raw_handle: handle.0 as usize,
                })
            }
            Err(err) => {
                // An elevated instance owning the named mutex causes ERROR_ACCESS_DENIED
                // for a standard-privilege launch; treat as already running (never allow dual launch).
                if err.code() == ERROR_ACCESS_DENIED.to_hresult()
                    || GetLastError() == ERROR_ACCESS_DENIED
                {
                    return None;
                }
                Some(SingleInstanceGuard { raw_handle: 0 })
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn acquire_single_instance(_instance_key: &str) -> Option<SingleInstanceGuard> {
    Some(SingleInstanceGuard {})
}

/// Check whether `app_name` is registered in `HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\Run`.
#[cfg(target_os = "windows")]
pub fn is_win32_autostart_enabled(app_name: &str) -> bool {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE,
    };

    let to_wide = |s: &str| -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    };
    let key_wide = to_wide("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run");
    let val_wide = to_wide(app_name);

    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(key_wide.as_ptr()),
            Some(0),
            KEY_QUERY_VALUE,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let exists = RegQueryValueExW(hkey, PCWSTR(val_wide.as_ptr()), None, None, None, None).is_ok();
        let _ = RegCloseKey(hkey);
        exists
    }
}

#[cfg(not(target_os = "windows"))]
pub fn is_win32_autostart_enabled(_app_name: &str) -> bool {
    false
}

/// Enable or disable per-user Windows login autostart (`HKCU\...\Run`, zero UAC required).
#[cfg(target_os = "windows")]
pub fn set_win32_autostart(app_name: &str, enabled: bool, extra_args: &str) -> Result<(), String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
        KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
    };

    let to_wide = |s: &str| -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    };
    let key_wide = to_wide("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run");
    let val_wide = to_wide(app_name);

    unsafe {
        let mut hkey = HKEY::default();
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(key_wide.as_ptr()),
            Some(0),
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
        .ok()
        .map_err(|e| format!("无法打开自启注册表项: {e}"))?;

        let result = if enabled {
            let exe = std::env::current_exe()
                .map_err(|e| format!("无法获取程序路径: {e}"))?
                .to_string_lossy()
                .to_string();
            let cmd = if extra_args.trim().is_empty() {
                format!("\"{exe}\"")
            } else {
                format!("\"{exe}\" {}", extra_args.trim())
            };
            let cmd_wide = to_wide(&cmd);
            let bytes = std::slice::from_raw_parts(
                cmd_wide.as_ptr().cast::<u8>(),
                cmd_wide.len() * std::mem::size_of::<u16>(),
            );
            RegSetValueExW(hkey, PCWSTR(val_wide.as_ptr()), Some(0), REG_SZ, Some(bytes))
                .ok()
                .map_err(|e| format!("写入开机自启失败: {e}"))
        } else {
            let _ = RegDeleteValueW(hkey, PCWSTR(val_wide.as_ptr()));
            Ok(())
        };

        let _ = RegCloseKey(hkey);
        result
    }
}

#[cfg(not(target_os = "windows"))]
pub fn set_win32_autostart(_app_name: &str, _enabled: bool, _extra_args: &str) -> Result<(), String> {
    Ok(())
}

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
static HOTKEY_SUPPRESSION: parking_lot::Mutex<crate::hotkey::HotkeySuppressionState> =
    parking_lot::Mutex::new(crate::hotkey::HotkeySuppressionState {
        suppressed_vk: 0,
        deadline_ms: 0,
        key_released: false,
    });
static REGISTERED_HUD_HWND: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

fn monotonic_now_ms() -> u64 {
    let start = MONOTONIC_EPOCH.get_or_init(std::time::Instant::now);
    (start.elapsed().as_millis() as u64).saturating_add(1)
}

pub fn registered_hud_hwnd() -> usize {
    REGISTERED_HUD_HWND.load(std::sync::atomic::Ordering::SeqCst)
}

/// Arm OS-level WndProc suppression synchronously on `WM_HOTKEY` (both wake and hide) so residual
/// `WM_CHAR` / `WM_SYSCHAR` / `WM_IME_COMPOSITION` messages are dropped before GPUI or IME sees them.
pub fn arm_hotkey_suppression(vk: u32) {
    let now = monotonic_now_ms();
    HOTKEY_SUPPRESSION.lock().arm(vk, now);
}

#[cfg(target_os = "windows")]
mod hud_wndproc_guard {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::LazyLock;

    use parking_lot::Mutex;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWCP_ROUND, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE,
        DWMWA_WINDOW_CORNER_PREFERENCE,
    };
    use windows::Win32::Graphics::Gdi::{
        ClientToScreen, CreateRoundRectRgn, DeleteObject, SetWindowRgn,
    };
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::Input::Ime::{
        ImmGetContext, ImmNotifyIME, ImmReleaseContext, CPS_CANCEL, NI_COMPOSITIONSTR,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CallWindowProcW, DefWindowProcW, GetClientRect, GetWindowRect, IsZoomed, PeekMessageW,
        SetWindowLongPtrW, GWLP_WNDPROC, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCLIENT, HTLEFT,
        HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, MSG, PM_REMOVE, SIZE_MAXIMIZED, WM_CHAR,
        WM_DEADCHAR, WM_DPICHANGED, WM_IME_CHAR, WM_IME_COMPOSITION, WM_IME_STARTCOMPOSITION,
        WM_KEYUP, WM_NCDESTROY, WM_NCHITTEST, WM_SIZE, WM_SYSCHAR, WM_SYSDEADCHAR, WM_SYSKEYUP,
    };

    use super::{is_win32_vk_pressed, monotonic_now_ms, HOTKEY_SUPPRESSION, REGISTERED_HUD_HWND};

    static PREV_HUD_WNDPROC: AtomicUsize = AtomicUsize::new(0);
    static PREV_AUX_WNDPROCS: LazyLock<Mutex<HashMap<usize, usize>>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));
    static USES_WIN10_RGN_ROUNDING: AtomicBool = AtomicBool::new(false);

    pub(super) const WIN10_CORNER_RADIUS_DIP: f32 = 12.0;
    pub(super) const WIN10_MINI_CORNER_RADIUS_DIP: f32 = 10.0;
    pub(super) const WIN11_CORNER_RADIUS_DIP: f32 = 8.0;

    pub(super) fn uses_win10_region_rounding() -> bool {
        USES_WIN10_RGN_ROUNDING.load(Ordering::Relaxed)
    }

    /// Apply smooth rounded corners on both Windows 11 (native DWM `DWMWCP_ROUND` + `DWMWA_COLOR_NONE`
    /// so our GPU-antialiased rounded shell border never fights a rectangular system border)
    /// and Windows 10 (DPI-scaled `CreateRoundRectRgn` aligned to exact client bounds).
    pub(super) unsafe fn apply_rounded_corners(hwnd: HWND, _is_dark: bool, track_hud_mode: bool) {
        let pref = DWMWCP_ROUND;
        let dwm_ok = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const pref).cast(),
            std::mem::size_of_val(&pref) as u32,
        )
        .is_ok();

        if dwm_ok {
            if track_hud_mode {
                USES_WIN10_RGN_ROUNDING.store(false, Ordering::Relaxed);
            }
            let color_none: u32 = DWMWA_COLOR_NONE;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                (&raw const color_none).cast(),
                std::mem::size_of_val(&color_none) as u32,
            );
            return;
        }

        if track_hud_mode {
            USES_WIN10_RGN_ROUNDING.store(true, Ordering::Relaxed);
        } else {
            install_aux_win10_round_guard(hwnd);
        }
        apply_win10_client_round_region(hwnd);
    }

    unsafe extern "system" fn aux_win10_round_wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let key = hwnd.0 as usize;
        let prev_raw = if msg == WM_NCDESTROY {
            PREV_AUX_WNDPROCS.lock().remove(&key).unwrap_or(0)
        } else {
            PREV_AUX_WNDPROCS.lock().get(&key).copied().unwrap_or(0)
        };
        let result = if prev_raw != 0 {
            let prev_fn: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT =
                std::mem::transmute(prev_raw);
            CallWindowProcW(Some(prev_fn), hwnd, msg, wparam, lparam)
        } else {
            DefWindowProcW(hwnd, msg, wparam, lparam)
        };
        match msg {
            WM_SIZE => {
                if wparam.0 as u32 == SIZE_MAXIMIZED {
                    let _ = SetWindowRgn(hwnd, None, true);
                } else {
                    apply_win10_client_round_region(hwnd);
                }
            }
            WM_DPICHANGED => {
                apply_win10_client_round_region(hwnd);
            }
            WM_NCHITTEST if result.0 == HTCLIENT as isize => {
                if let Some(edge) = win10_edge_resize_hittest(hwnd, lparam) {
                    return edge;
                }
            }
            _ => {}
        }
        result
    }

    unsafe fn install_aux_win10_round_guard(hwnd: HWND) {
        let key = hwnd.0 as usize;
        if key == 0 {
            return;
        }
        if PREV_AUX_WNDPROCS.lock().contains_key(&key) {
            return;
        }
        let guard_addr = aux_win10_round_wndproc as *const () as usize;
        let prev = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, guard_addr as isize) as usize;
        if prev == 0 || prev == guard_addr {
            return;
        }
        let mut map = PREV_AUX_WNDPROCS.lock();
        if map.contains_key(&key) {
            drop(map);
            let _ = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, prev as isize);
            return;
        }
        map.insert(key, prev);
    }

    pub(super) unsafe fn apply_win10_client_round_region(hwnd: HWND) {
        if IsZoomed(hwnd).as_bool() {
            let _ = SetWindowRgn(hwnd, None, true);
            return;
        }
        let mut wr = RECT::default();
        let mut cr = RECT::default();
        if GetWindowRect(hwnd, &mut wr).is_err() || GetClientRect(hwnd, &mut cr).is_err() {
            return;
        }
        let cw = cr.right - cr.left;
        let ch = cr.bottom - cr.top;
        if cw <= 0 || ch <= 0 {
            return;
        }
        let mut tl = POINT { x: 0, y: 0 };
        if !ClientToScreen(hwnd, &mut tl).as_bool() {
            return;
        }
        let dpi = GetDpiForWindow(hwnd).max(96) as f32;
        let logical_w = (cw as f32) * 96.0 / dpi;
        let radius_dip = if logical_w < 380.0 {
            WIN10_MINI_CORNER_RADIUS_DIP
        } else {
            WIN10_CORNER_RADIUS_DIP
        };
        let diam = ((radius_dip * 2.0) * dpi / 96.0).round() as i32;
        let x1 = tl.x - wr.left;
        let y1 = tl.y - wr.top;
        let x2 = x1 + cw;
        let y2 = y1 + ch;
        let hrgn = CreateRoundRectRgn(x1, y1, x2, y2, diam, diam);
        if !hrgn.is_invalid() && SetWindowRgn(hwnd, Some(hrgn), true) == 0 {
            let _ = DeleteObject(hrgn.into());
        }
    }

    unsafe fn win10_edge_resize_hittest(hwnd: HWND, lparam: LPARAM) -> Option<LRESULT> {
        if !USES_WIN10_RGN_ROUNDING.load(Ordering::Relaxed) || IsZoomed(hwnd).as_bool() {
            return None;
        }
        let mut cr = RECT::default();
        if GetClientRect(hwnd, &mut cr).is_err() {
            return None;
        }
        let mut tl = POINT { x: 0, y: 0 };
        if !ClientToScreen(hwnd, &mut tl).as_bool() {
            return None;
        }
        let sx = (lparam.0 & 0xFFFF) as i16 as i32;
        let sy = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
        let cx = sx - tl.x;
        let cy = sy - tl.y;
        let w = cr.right - cr.left;
        let h = cr.bottom - cr.top;
        let dpi = GetDpiForWindow(hwnd).max(96) as f32;
        let grip = ((6.0 * dpi) / 96.0).round().max(5.0) as i32;
        let top_grip = ((4.0 * dpi) / 96.0).round().max(3.0) as i32;

        let on_left = cx >= 0 && cx < grip;
        let on_right = cx <= w && cx >= w - grip;
        let on_top = cy >= 0 && cy < top_grip;
        let on_bottom = cy <= h && cy >= h - grip;

        let hit = match (on_left, on_right, on_top, on_bottom) {
            (true, _, true, _) => HTTOPLEFT,
            (_, true, true, _) => HTTOPRIGHT,
            (true, _, _, true) => HTBOTTOMLEFT,
            (_, true, _, true) => HTBOTTOMRIGHT,
            (true, _, _, _) => HTLEFT,
            (_, true, _, _) => HTRIGHT,
            (_, _, true, _) => HTTOP,
            (_, _, _, true) => HTBOTTOM,
            _ => return None,
        };
        Some(LRESULT(hit as isize))
    }

    pub(super) unsafe fn cancel_and_detach_win32_ime(hwnd: HWND) {
        // Cancel any active IME composition string without detaching the window's default HIMC
        // (detaching via ImmAssociateContextEx(..., 0) permanently disables CJK IME on next show).
        let himc = ImmGetContext(hwnd);
        if !himc.0.is_null() {
            let _ = ImmNotifyIME(himc, NI_COMPOSITIONSTR, CPS_CANCEL, 0);
            let _ = ImmReleaseContext(hwnd, himc);
        }
    }

    pub(super) unsafe fn drain_pending_char_and_ime_messages(hwnd: HWND) {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, Some(hwnd), WM_CHAR, WM_SYSDEADCHAR, PM_REMOVE).as_bool() {}
        while PeekMessageW(
            &mut msg,
            Some(hwnd),
            WM_IME_STARTCOMPOSITION,
            WM_IME_COMPOSITION,
            PM_REMOVE,
        )
        .as_bool()
        {}
        while PeekMessageW(&mut msg, Some(hwnd), WM_IME_CHAR, WM_IME_CHAR, PM_REMOVE).as_bool() {}
    }

    fn is_alt_or_win_shortcut_modifier_held() -> bool {
        let alt = is_win32_vk_pressed(VK_MENU.0 as u32);
        let ctrl = is_win32_vk_pressed(VK_CONTROL.0 as u32);
        let win = is_win32_vk_pressed(VK_LWIN.0 as u32) || is_win32_vk_pressed(VK_RWIN.0 as u32);
        // Alt alone (never AltGr = Ctrl+Alt) or Win key should never generate search box text.
        (alt && !ctrl) || win
    }

    fn should_suppress_char_or_ime() -> bool {
        if is_alt_or_win_shortcut_modifier_held() {
            return true;
        }
        let now = monotonic_now_ms();
        let mut state = HOTKEY_SUPPRESSION.lock();
        if state.deadline_ms == 0 {
            return false;
        }
        let pressed = is_win32_vk_pressed(state.suppressed_vk);
        state.should_suppress(now, pressed)
    }

    unsafe extern "system" fn hud_input_guard_wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            // Never allow Alt+<key> system characters or system-menu beeps into the HUD.
            WM_SYSCHAR | WM_SYSDEADCHAR => return LRESULT(0),
            WM_KEYUP | WM_SYSKEYUP => {
                let vk = (wparam.0 & 0xFFFF) as u32;
                let now = monotonic_now_ms();
                HOTKEY_SUPPRESSION.lock().on_key_up(vk, now);
            }
            WM_CHAR | WM_DEADCHAR => {
                if should_suppress_char_or_ime() {
                    return LRESULT(0);
                }
            }
            WM_IME_STARTCOMPOSITION | WM_IME_COMPOSITION | WM_IME_CHAR => {
                if should_suppress_char_or_ime() {
                    let himc = ImmGetContext(hwnd);
                    if !himc.0.is_null() {
                        let _ = ImmNotifyIME(himc, NI_COMPOSITIONSTR, CPS_CANCEL, 0);
                        let _ = ImmReleaseContext(hwnd, himc);
                    }
                    return LRESULT(0);
                }
            }
            WM_NCDESTROY => {
                REGISTERED_HUD_HWND.store(0, Ordering::SeqCst);
            }
            _ => {}
        }

        let prev_raw = PREV_HUD_WNDPROC.load(Ordering::SeqCst);
        let result = if prev_raw != 0 {
            let prev_fn: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT =
                std::mem::transmute(prev_raw);
            CallWindowProcW(Some(prev_fn), hwnd, msg, wparam, lparam)
        } else {
            DefWindowProcW(hwnd, msg, wparam, lparam)
        };

        if USES_WIN10_RGN_ROUNDING.load(Ordering::Relaxed) {
            match msg {
                WM_SIZE => {
                    if wparam.0 as u32 == SIZE_MAXIMIZED {
                        let _ = SetWindowRgn(hwnd, None, true);
                    } else {
                        apply_win10_client_round_region(hwnd);
                    }
                }
                WM_DPICHANGED => {
                    apply_win10_client_round_region(hwnd);
                }
                WM_NCHITTEST if result.0 == HTCLIENT as isize => {
                    if let Some(edge) = win10_edge_resize_hittest(hwnd, lparam) {
                        return edge;
                    }
                }
                _ => {}
            }
        }

        result
    }

    pub fn install(raw_hwnd: usize) {
        if raw_hwnd == 0 {
            return;
        }
        let prev_registered = REGISTERED_HUD_HWND.swap(raw_hwnd, Ordering::SeqCst);
        let hwnd = HWND(raw_hwnd as *mut _);
        if prev_registered == raw_hwnd && PREV_HUD_WNDPROC.load(Ordering::SeqCst) != 0 {
            unsafe { apply_rounded_corners(hwnd, false, true) };
            return;
        }
        let guard_addr = hud_input_guard_wndproc as *const () as usize;
        unsafe {
            let old = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, guard_addr as isize) as usize;
            if old != 0 && old != guard_addr {
                PREV_HUD_WNDPROC.store(old, Ordering::SeqCst);
            }
            apply_rounded_corners(hwnd, false, true);
        }
    }
}

#[cfg(target_os = "windows")]
use hud_wndproc_guard::{cancel_and_detach_win32_ime, drain_pending_char_and_ime_messages};

/// Register the HUD's native `HWND` and install the Win32 `WndProc` input-guard subclass once,
/// also applying native Win11 DWM rounded corners (or Win10 DPI-scaled client round region).
pub fn register_hud_hwnd_and_install_guard(raw_hwnd: usize) {
    #[cfg(target_os = "windows")]
    hud_wndproc_guard::install(raw_hwnd);
    #[cfg(not(target_os = "windows"))]
    REGISTERED_HUD_HWND.store(raw_hwnd, std::sync::atomic::Ordering::SeqCst);
}

/// Apply Win32 rounded corners + soft border tint to any GPUI window HWND (HUD or Settings).
pub fn apply_win32_rounded_corners(raw_hwnd: usize, is_dark: bool) {
    #[cfg(target_os = "windows")]
    {
        if raw_hwnd == 0 {
            return;
        }
        let track_hud = raw_hwnd == registered_hud_hwnd();
        let hwnd = windows::Win32::Foundation::HWND(raw_hwnd as *mut _);
        unsafe { hud_wndproc_guard::apply_rounded_corners(hwnd, is_dark, track_hud) };
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (raw_hwnd, is_dark);
    }
}

/// Logical corner radius (in DIP/px) matching the active OS outer window clip curve:
/// `12.0` on Win10 `CreateRoundRectRgn` fallback, `8.0` on Win11 `DWMWCP_ROUND`, `10.0` elsewhere.
pub fn hud_window_corner_radius_px() -> f32 {
    #[cfg(target_os = "windows")]
    {
        if hud_wndproc_guard::uses_win10_region_rounding() {
            hud_wndproc_guard::WIN10_CORNER_RADIUS_DIP
        } else {
            hud_wndproc_guard::WIN11_CORNER_RADIUS_DIP
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        10.0
    }
}

/// Launch a verified Windows Inno Setup installer detached from the current process tree
/// (`/SILENT /NORESTART /CLOSEAPPLICATIONS`) so Qollect can exit cleanly right after.
pub fn launch_silent_windows_installer(installer_path: &std::path::Path) -> Result<(), String> {
    if !installer_path.is_file() {
        return Err(format!("安装文件不存在: {}", installer_path.display()));
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt as _;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        std::process::Command::new(installer_path)
            .args(["/SILENT", "/NORESTART", "/CLOSEAPPLICATIONS"])
            .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
            .spawn()
            .map_err(|e| format!("启动静默安装器失败: {e}"))?;
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = installer_path;
        Err("当前平台不支持自动运行 Windows 安装包".to_string())
    }
}
