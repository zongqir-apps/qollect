#[cfg(target_os = "windows")]
use super::geometry::single_instance_mutex_name;

#[cfg(any(target_os = "windows", test))]
pub(crate) fn font_registry_value_matches_path(
    reg_val: &str,
    expected_path: &std::path::Path,
) -> bool {
    let lhs = reg_val.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    let rhs = expected_path.to_string_lossy();
    !lhs.is_empty() && lhs.eq_ignore_ascii_case(rhs.trim())
}

#[cfg(target_os = "windows")]
fn win32_font_registry_matches(
    key_wide: &[u16],
    val_name_wide: &[u16],
    expected_path: &std::path::Path,
) -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE,
        REG_SZ, REG_VALUE_TYPE,
    };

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
        let mut val_type = REG_VALUE_TYPE::default();
        let mut byte_len: u32 = 0;
        let query_len_ok = RegQueryValueExW(
            hkey,
            PCWSTR(val_name_wide.as_ptr()),
            None,
            Some(&mut val_type),
            None,
            Some(&mut byte_len),
        )
        .is_ok();
        if !query_len_ok || val_type != REG_SZ || byte_len < 2 || byte_len > 4096 {
            let _ = RegCloseKey(hkey);
            return false;
        }
        let mut buf = vec![0u8; byte_len as usize];
        let query_ok = RegQueryValueExW(
            hkey,
            PCWSTR(val_name_wide.as_ptr()),
            None,
            Some(&mut val_type),
            Some(buf.as_mut_ptr()),
            Some(&mut byte_len),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        if !query_ok || val_type != REG_SZ {
            return false;
        }
        let unit_count = (byte_len as usize) / 2;
        let wide: Vec<u16> = buf[..unit_count * 2]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&u| u != 0)
            .collect();
        let reg_val = String::from_utf16_lossy(&wide);
        font_registry_value_matches_path(&reg_val, expected_path)
    }
}

/// Install multiple bundled TTFs into the Windows per-user Font Collection
/// (`%LOCALAPPDATA%\Microsoft\Windows\Fonts` + `HKCU\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts`
/// + `AddFontResourceW`) without requiring UAC, skipping already-installed entries and coalescing
/// `WM_FONTCHANGE` into a single broadcast.
#[cfg(target_os = "windows")]
pub fn ensure_win32_user_fonts_installed(specs: &[(&std::path::Path, &str)]) -> bool {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Graphics::Gdi::AddFontResourceW;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE,
        REG_OPTION_NON_VOLATILE, REG_SZ,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_FONTCHANGE,
    };

    if specs.is_empty() {
        return false;
    }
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

    let to_wide = |s: &OsStr| -> Vec<u16> { s.encode_wide().chain(std::iter::once(0)).collect() };
    let key_wide = to_wide(OsStr::new(
        "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Fonts",
    ));

    let mut any_ready = false;
    let mut any_newly_registered = false;

    for &(ttf_path, display_name) in specs {
        if !ttf_path.is_file() {
            continue;
        }
        let Some(file_name) = ttf_path.file_name() else {
            continue;
        };
        let src_len = std::fs::metadata(ttf_path).map(|m| m.len()).unwrap_or(0);
        if src_len == 0 {
            continue;
        }
        let dest_path = fonts_dir.join(file_name);
        let dst_len = std::fs::metadata(&dest_path).map(|m| m.len()).unwrap_or(0);
        let val_name_wide = to_wide(OsStr::new(display_name));

        if dst_len == src_len && win32_font_registry_matches(&key_wide, &val_name_wide, &dest_path) {
            any_ready = true;
            continue;
        }

        if dst_len != src_len && std::fs::copy(ttf_path, &dest_path).is_err() {
            continue;
        }

        let dest_wide = to_wide(dest_path.as_os_str());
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
        }
        any_ready = true;
        any_newly_registered = true;
    }

    if any_newly_registered {
        unsafe {
            let _ = SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_FONTCHANGE,
                windows::Win32::Foundation::WPARAM(0),
                windows::Win32::Foundation::LPARAM(0),
                SMTO_ABORTIFHUNG,
                500,
                None,
            );
        }
    }

    any_ready
}

#[cfg(not(target_os = "windows"))]
pub fn ensure_win32_user_fonts_installed(_specs: &[(&std::path::Path, &str)]) -> bool {
    false
}

/// Install a bundled TTF into the Windows per-user Font Collection (`%LOCALAPPDATA%\Microsoft\Windows\Fonts`
/// + `HKCU\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts` + `AddFontResourceW`) without requiring UAC.
/// DirectWrite `GetSystemFontCollection` then maps the font via OS shared file-backed pages
/// (0 bytes Rust heap, 0 bytes `IDWriteInMemoryFontFileLoader` private copy).
pub fn ensure_win32_user_font_installed(ttf_path: &std::path::Path, display_name: &str) -> bool {
    ensure_win32_user_fonts_installed(&[(ttf_path, display_name)])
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
        let exists =
            RegQueryValueExW(hkey, PCWSTR(val_wide.as_ptr()), None, None, None, None).is_ok();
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
        .map_err(|e| format!("Failed to open autostart registry key: {e}"))?;

        let result = if enabled {
            let exe = std::env::current_exe()
                .map_err(|e| format!("Failed to resolve executable path: {e}"))?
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
                .map_err(|e| format!("Failed to write autostart entry: {e}"))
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

/// Launch a verified Windows Inno Setup installer detached from the current process tree
/// (`/SILENT /NORESTART /CLOSEAPPLICATIONS`) so Qollect can exit cleanly right after.
pub fn launch_silent_windows_installer(installer_path: &std::path::Path) -> Result<(), String> {
    if !installer_path.is_file() {
        return Err(format!("Installer not found: {}", installer_path.display()));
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
            .map_err(|e| format!("Failed to launch silent installer: {e}"))?;
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = installer_path;
        Err("Silent Windows installer launch is unsupported on this platform".to_string())
    }
}

#[cfg(test)]
mod tests {
    #[cfg(not(target_os = "windows"))]
    use super::ensure_win32_user_fonts_installed;
    use super::font_registry_value_matches_path;
    use std::path::Path;

    #[test]
    fn font_registry_value_matches_path_trims_and_ignores_case() {
        let expected = Path::new(r"C:\Users\Alice\AppData\Local\Microsoft\Windows\Fonts\AlibabaPuHuiTi-3-Regular.ttf");
        assert!(font_registry_value_matches_path(
            "c:\\users\\alice\\appdata\\local\\microsoft\\windows\\fonts\\alibabapuhuiti-3-regular.ttf\0\0 ",
            expected
        ));
        assert!(!font_registry_value_matches_path("", expected));
        assert!(!font_registry_value_matches_path("  \0 ", expected));
        assert!(!font_registry_value_matches_path(
            r"C:\Windows\Fonts\Other.ttf",
            expected
        ));
        #[cfg(not(target_os = "windows"))]
        assert!(!ensure_win32_user_fonts_installed(&[]));
    }
}
