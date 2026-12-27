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
    let gap = 18;
    let avoid_rect = (cursor_x - 150, cursor_y - 38, 300, 84);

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

#[cfg(target_os = "windows")]
pub fn show_win32_hwnd_near_cursor(raw_hwnd: usize, win_w: i32, win_h: i32) {
    use std::mem::size_of;
    use windows::Win32::Foundation::{HWND, POINT};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, IsIconic, SetForegroundWindow, SetWindowPos, ShowWindow, HWND_TOPMOST,
        SWP_SHOWWINDOW, SW_RESTORE, SW_SHOW,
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

        let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let (scr_x, scr_y, scr_w, scr_h) =
            if !monitor.is_invalid() && GetMonitorInfoW(monitor, &mut mi).as_bool() {
                (
                    mi.rcWork.left,
                    mi.rcWork.top,
                    (mi.rcWork.right - mi.rcWork.left).max(win_w),
                    (mi.rcWork.bottom - mi.rcWork.top).max(win_h),
                )
            } else {
                (0, 0, 1920, 1080)
            };

        let (x, y) = choose_window_position_near_cursor(
            cursor.x, cursor.y, win_w, win_h, scr_x, scr_y, scr_w, scr_h,
        );

        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x,
            y,
            win_w,
            win_h,
            SWP_SHOWWINDOW,
        );
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
}

#[cfg(not(target_os = "windows"))]
pub fn show_win32_hwnd_near_cursor(_raw_hwnd: usize, _win_w: i32, _win_h: i32) {}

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
    use windows::Win32::System::ProcessStatus::K32EmptyWorkingSet;
    use windows::Win32::System::Threading::GetCurrentProcess;

    unsafe {
        let _ = K32EmptyWorkingSet(GetCurrentProcess());
    }
}

#[cfg(not(target_os = "windows"))]
pub fn trim_win32_working_set() {}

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
    use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;

    let sanitized: String = instance_key
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .take(96)
        .collect();
    let mutex_name = format!("Local\\QollectGpui_{sanitized}");
    let wide: Vec<u16> = OsStr::new(&mutex_name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let Ok(handle) = CreateMutexW(None, false, PCWSTR(wide.as_ptr())) else {
            return Some(SingleInstanceGuard { raw_handle: 0 });
        };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(handle);
            return None;
        }
        Some(SingleInstanceGuard {
            raw_handle: handle.0 as usize,
        })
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
