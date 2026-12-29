#[cfg(not(target_os = "windows"))]
use super::REGISTERED_HUD_HWND;

#[cfg(target_os = "windows")]
mod hud_wndproc_guard {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{LazyLock, OnceLock};

    use parking_lot::Mutex;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Dwm::{
        DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMSBT_TRANSIENTWINDOW, DWMWCP_ROUND,
        DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_SYSTEMBACKDROP_TYPE,
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    };
    use windows::Win32::UI::Controls::MARGINS;
    use windows::Win32::Graphics::Gdi::{
        ClientToScreen, CreateRoundRectRgn, DeleteObject, SetWindowRgn,
    };
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::Input::Ime::{
        ImmGetContext, ImmNotifyIME, ImmReleaseContext, CPS_CANCEL, NI_COMPOSITIONSTR,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN};
    use windows::Win32::UI::WindowsAndMessaging::{
        CallWindowProcW, DefWindowProcW, GetClientRect, GetWindowRect, IsZoomed, PeekMessageW,
        SetWindowLongPtrW, GWLP_WNDPROC, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCLIENT, HTLEFT,
        HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, MSG, PM_REMOVE, SIZE_MAXIMIZED, WM_CHAR,
        WM_DEADCHAR, WM_DPICHANGED, WM_IME_CHAR, WM_IME_COMPOSITION, WM_IME_STARTCOMPOSITION,
        WM_KEYUP, WM_NCDESTROY, WM_NCHITTEST, WM_SIZE, WM_SYSCHAR, WM_SYSDEADCHAR, WM_SYSKEYUP,
    };

    use super::super::{
        is_win32_vk_pressed, monotonic_now_ms, HOTKEY_SUPPRESSION, REGISTERED_HUD_HWND,
    };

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

    fn windows_build_number() -> u32 {
        static BUILD: OnceLock<u32> = OnceLock::new();
        *BUILD.get_or_init(|| {
            #[repr(C)]
            struct OsVersionInfoExW {
                dw_os_version_info_size: u32,
                dw_major_version: u32,
                dw_minor_version: u32,
                dw_build_number: u32,
                dw_platform_id: u32,
                sz_csd_version: [u16; 128],
                w_service_pack_major: u16,
                w_service_pack_minor: u16,
                w_suite_mask: u16,
                w_product_type: u8,
                w_reserved: u8,
            }
            let mut info = OsVersionInfoExW {
                dw_os_version_info_size: std::mem::size_of::<OsVersionInfoExW>() as u32,
                dw_major_version: 0,
                dw_minor_version: 0,
                dw_build_number: 0,
                dw_platform_id: 0,
                sz_csd_version: [0; 128],
                w_service_pack_major: 0,
                w_service_pack_minor: 0,
                w_suite_mask: 0,
                w_product_type: 0,
                w_reserved: 0,
            };
            let status = unsafe {
                use windows::core::{s, w};
                use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
                let Ok(ntdll) = GetModuleHandleW(w!("ntdll.dll")) else {
                    return 0;
                };
                let Some(proc_addr) = GetProcAddress(ntdll, s!("RtlGetVersion")) else {
                    return 0;
                };
                let rtl_get_version: unsafe extern "system" fn(*mut OsVersionInfoExW) -> i32 =
                    std::mem::transmute(proc_addr);
                rtl_get_version(&raw mut info)
            };
            if status == 0 {
                info.dw_build_number
            } else {
                0
            }
        })
    }

    fn experimental_acrylic_env_enabled() -> bool {
        std::env::var("QOLLECT_EXPERIMENTAL_ACRYLIC")
            .ok()
            .is_some_and(|v| {
                let t = v.trim();
                t == "1" || t.eq_ignore_ascii_case("true")
            })
    }

    /// Apply smooth rounded corners on both Windows 11 (native DWM `DWMWCP_ROUND` + `DWMWA_COLOR_NONE`
    /// + synced `DWMWA_USE_IMMERSIVE_DARK_MODE`, plus opt-in Build >= 22621 experimental Acrylic)
    /// and Windows 10 (DPI-scaled `CreateRoundRectRgn` aligned to exact client bounds).
    pub(super) unsafe fn apply_rounded_corners(hwnd: HWND, is_dark: bool, track_hud_mode: bool) {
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
            let dark_flag: i32 = if is_dark { 1 } else { 0 };
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&raw const dark_flag).cast(),
                std::mem::size_of_val(&dark_flag) as u32,
            );
            let color_none: u32 = DWMWA_COLOR_NONE;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                (&raw const color_none).cast(),
                std::mem::size_of_val(&color_none) as u32,
            );
            if super::should_enable_win11_acrylic(
                windows_build_number(),
                experimental_acrylic_env_enabled(),
            ) {
                let margins = MARGINS {
                    cxLeftWidth: -1,
                    cxRightWidth: -1,
                    cyTopHeight: -1,
                    cyBottomHeight: -1,
                };
                let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
                let backdrop = DWMSBT_TRANSIENTWINDOW;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_SYSTEMBACKDROP_TYPE,
                    (&raw const backdrop).cast(),
                    std::mem::size_of_val(&backdrop) as u32,
                );
            }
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

    pub(in crate::window_ctl) unsafe fn cancel_and_detach_win32_ime(hwnd: HWND) {
        // Cancel any active IME composition string without detaching the window's default HIMC
        // (detaching via ImmAssociateContextEx(..., 0) permanently disables CJK IME on next show).
        let himc = ImmGetContext(hwnd);
        if !himc.0.is_null() {
            let _ = ImmNotifyIME(himc, NI_COMPOSITIONSTR, CPS_CANCEL, 0);
            let _ = ImmReleaseContext(hwnd, himc);
        }
    }

    pub(in crate::window_ctl) unsafe fn drain_pending_char_and_ime_messages(hwnd: HWND) {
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
pub(super) use hud_wndproc_guard::{
    cancel_and_detach_win32_ime, drain_pending_char_and_ime_messages,
};

/// Register the HUD's native `HWND` and install the Win32 `WndProc` input-guard subclass once,
/// also applying native Win11 DWM rounded corners (or Win10 DPI-scaled client round region).
pub fn register_hud_hwnd_and_install_guard(raw_hwnd: usize) {
    #[cfg(target_os = "windows")]
    hud_wndproc_guard::install(raw_hwnd);
    #[cfg(not(target_os = "windows"))]
    REGISTERED_HUD_HWND.store(raw_hwnd, std::sync::atomic::Ordering::SeqCst);
}

/// Minimum Windows 11 build (22H2) required for `DWMWA_SYSTEMBACKDROP_TYPE` (`DWMSBT_TRANSIENTWINDOW`).
pub const WIN11_22H2_MIN_BUILD: u32 = 22621;

/// Pure gate controlling the opt-in Win11 22H2+ System Acrylic prototype.
/// Strictly disabled on Win10, Win11 21H2, and whenever `QOLLECT_EXPERIMENTAL_ACRYLIC` is unset.
pub fn should_enable_win11_acrylic(build_number: u32, env_enabled: bool) -> bool {
    env_enabled && build_number >= WIN11_22H2_MIN_BUILD
}

/// Apply Win32 rounded corners + soft border tint to any GPUI window HWND (HUD or Settings).
pub fn apply_win32_rounded_corners(raw_hwnd: usize, is_dark: bool) {
    #[cfg(target_os = "windows")]
    {
        if raw_hwnd == 0 {
            return;
        }
        let track_hud = raw_hwnd == super::registered_hud_hwnd();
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
