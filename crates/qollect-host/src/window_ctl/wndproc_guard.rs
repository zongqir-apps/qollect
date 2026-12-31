#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudWindowCommand {
    TrayToggle = 1,
    Show = 2,
    Hide = 3,
}

#[cfg(not(target_os = "windows"))]
use super::runtime::HUD_HANDLES;

/// Win11 DWM frame margins extended into the client area for frameless rounded windows.
/// Extending exactly 1px on the top eliminates the 1px white non-client strip exposed behind
/// rounded top corners under `WS_CAPTION | WS_THICKFRAME` + `WM_NCCALCSIZE(saved_top)`,
/// without introducing the white corner halo caused by `{-1, -1, -1, -1}`.
#[cfg_attr(all(not(target_os = "windows"), not(test)), allow(dead_code))]
pub(super) const WIN11_TOP_FRAME_MARGINS: (i32, i32, i32, i32) = (0, 0, 1, 0);
#[cfg_attr(all(not(target_os = "windows"), not(test)), allow(dead_code))]
pub(super) const HUD_DISABLE_DWM_TRANSITIONS: i32 = 1;
#[cfg_attr(all(not(target_os = "windows"), not(test)), allow(dead_code))]
const WIN32_SC_MAXIMIZE: usize = 0xF030;
#[cfg_attr(all(not(target_os = "windows"), not(test)), allow(dead_code))]
const WIN32_SC_KEYMENU: usize = 0xF100;

/// Suppress `SC_KEYMENU` (Alt-release invisible menu loop) and `SC_MAXIMIZE` (accidental popup
/// maximization via double-click drag bar or Win+Up when GPUI forces `WS_MAXIMIZEBOX`).
#[cfg_attr(all(not(target_os = "windows"), not(test)), allow(dead_code))]
pub(super) fn should_block_hud_syscommand(wparam: usize) -> bool {
    matches!(wparam & 0xFFF0, WIN32_SC_KEYMENU | WIN32_SC_MAXIMIZE)
}

#[cfg(target_os = "windows")]
mod hud_wndproc_guard {
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Dwm::{
        DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWCP_ROUND, DWMWA_BORDER_COLOR,
        DWMWA_COLOR_NONE, DWMWA_TRANSITIONS_FORCEDISABLED, DWMWA_USE_IMMERSIVE_DARK_MODE,
        DWMWA_WINDOW_CORNER_PREFERENCE,
    };
    use windows::Win32::UI::Controls::MARGINS;
    use windows::Win32::Graphics::Gdi::{
        ClientToScreen, CreateRoundRectRgn, DeleteObject, SetWindowRgn,
    };
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::Input::Ime::{
        ImmGetContext, ImmNotifyIME, ImmReleaseContext, CPS_CANCEL, NI_COMPOSITIONSTR,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, VK_CONTROL, VK_LWIN, VK_MENU,
        VK_PROCESSKEY, VK_RWIN,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CallWindowProcW, DefWindowProcW, GetClientRect, GetWindowRect, IsZoomed, PeekMessageW,
        PostMessageW, SendMessageTimeoutW, SetWindowLongPtrW, GWLP_WNDPROC, HTBOTTOM, HTBOTTOMLEFT,
        HTBOTTOMRIGHT, HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, MSG, PM_REMOVE,
        SC_KEYMENU, SC_MAXIMIZE, SIZE_MAXIMIZED, SMTO_ABORTIFHUNG, SMTO_BLOCK, WM_ACTIVATE, WM_APP,
        WM_CHAR, WM_DEADCHAR,
        WM_DPICHANGED, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE, WM_HOTKEY, WM_IME_CHAR,
        WM_IME_COMPOSITION, WM_IME_STARTCOMPOSITION, WM_KEYDOWN, WM_KEYUP, WM_NCDESTROY,
        WM_NCHITTEST, WM_SIZE, WM_SYSCHAR, WM_SYSCOMMAND, WM_SYSDEADCHAR, WM_SYSKEYDOWN,
        WM_SYSKEYUP,
    };

    use super::super::runtime::{HOTKEY_REBIND, HUD_HANDLES, HUD_RUNTIME};
    use super::super::{
        arm_hotkey_suppression, hide_win32_hwnd, is_win32_hwnd_foreground,
        is_win32_hwnd_occluded_by_foreground, is_win32_hwnd_visible_not_iconic,
        is_win32_vk_pressed, monotonic_now_ms, show_win32_hwnd_centered_with_topmost,
    };
    use super::HudWindowCommand;
    use crate::hotkey::ParsedGlobalHotkey;
    use crate::hud_lifecycle::HudTransition;
    use crate::tray_daemon::TrayDaemonEvent;

    const HOTKEY_ID_TOGGLE_HUD: i32 = 0x514C_0001;
    const WM_APP_HUD_COMMAND: u32 = WM_APP + 41;
    const WM_APP_REBIND_HUD_HOTKEY: u32 = WM_APP + 42;

    pub(super) const WIN10_CORNER_RADIUS_DIP: f32 = 12.0;
    pub(super) const WIN10_MINI_CORNER_RADIUS_DIP: f32 = 10.0;
    pub(super) const WIN11_CORNER_RADIUS_DIP: f32 = 8.0;

    unsafe fn disable_hud_dwm_transitions(hwnd: HWND) {
        let disable: i32 = super::HUD_DISABLE_DWM_TRANSITIONS;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_TRANSITIONS_FORCEDISABLED,
            (&raw const disable).cast(),
            std::mem::size_of_val(&disable) as u32,
        );
    }

    pub(super) fn uses_win10_region_rounding() -> bool {
        HUD_HANDLES.uses_win10_rgn_rounding()
    }

    /// Apply smooth rounded corners on both Windows 11 (native DWM `DWMWCP_ROUND` + `DWMWA_COLOR_NONE`
    /// + synced `DWMWA_USE_IMMERSIVE_DARK_MODE`) and Windows 10 (DPI-scaled `CreateRoundRectRgn`
    /// aligned to exact client bounds).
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
                HUD_HANDLES.set_uses_win10_rgn_rounding(false);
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
            let (cx_left, cx_right, cy_top, cy_bottom) = super::WIN11_TOP_FRAME_MARGINS;
            let margins = MARGINS {
                cxLeftWidth: cx_left,
                cxRightWidth: cx_right,
                cyTopHeight: cy_top,
                cyBottomHeight: cy_bottom,
            };
            let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
            return;
        }

        if track_hud_mode {
            HUD_HANDLES.set_uses_win10_rgn_rounding(true);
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
            HUD_RUNTIME.aux_wndprocs.lock().remove(&key).unwrap_or(0)
        } else {
            HUD_RUNTIME.aux_wndprocs.lock().get(&key).copied().unwrap_or(0)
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
        if HUD_RUNTIME.aux_wndprocs.lock().contains_key(&key) {
            return;
        }
        let guard_addr = aux_win10_round_wndproc as *const () as usize;
        let prev = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, guard_addr as isize) as usize;
        if prev == 0 || prev == guard_addr {
            return;
        }
        let mut map = HUD_RUNTIME.aux_wndprocs.lock();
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
        if !HUD_HANDLES.uses_win10_rgn_rounding() || IsZoomed(hwnd).as_bool() {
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
        let mut state = HUD_RUNTIME.hotkey_suppression.lock();
        if state.deadline_ms == 0 {
            return false;
        }
        let pressed = is_win32_vk_pressed(state.suppressed_vk);
        state.should_suppress(now, pressed)
    }

    fn execute_hud_transition_on_ui_thread(
        raw_hwnd: usize,
        transition: HudTransition,
        target_w: i32,
        target_h: i32,
        always_on_top: bool,
        hotkey_vk: Option<u32>,
        prefer_foreground_monitor: bool,
    ) {
        match transition {
            HudTransition::Noop => {}
            HudTransition::Show { epoch } => {
                if let Some(vk) = hotkey_vk {
                    crate::win32_paste::record_external_active_window();
                    arm_hotkey_suppression(vk);
                }
                show_win32_hwnd_centered_with_topmost(
                    raw_hwnd,
                    target_w,
                    target_h,
                    always_on_top,
                    prefer_foreground_monitor,
                );
                HUD_RUNTIME.emit_hud_event(TrayDaemonEvent::HudShownSync { epoch });
            }
            HudTransition::Hide { epoch } => {
                if let Some(vk) = hotkey_vk {
                    arm_hotkey_suppression(vk);
                }
                hide_win32_hwnd(raw_hwnd, true);
                HUD_RUNTIME.emit_hud_event(TrayDaemonEvent::HudHiddenSync { epoch });
            }
        }
    }

    pub(super) unsafe fn apply_hud_hotkey_on_ui_thread(
        hwnd: HWND,
        next: Option<ParsedGlobalHotkey>,
        is_zh: bool,
    ) -> Result<(), String> {
        let prev = if HUD_HANDLES.is_hotkey_registered() {
            let _ = UnregisterHotKey(Some(hwnd), HOTKEY_ID_TOGGLE_HUD);
            HUD_HANDLES.set_hotkey_registered(false);
            HUD_RUNTIME.active_hotkey.lock().take()
        } else {
            HUD_RUNTIME.active_hotkey.lock().take()
        };
        if let Some(hk) = next {
            match RegisterHotKey(
                Some(hwnd),
                HOTKEY_ID_TOGGLE_HUD,
                HOT_KEY_MODIFIERS(hk.win32_modifiers),
                hk.win32_vk,
            ) {
                Ok(()) => {
                    HUD_HANDLES.set_hotkey_registered(true);
                    *HUD_RUNTIME.active_hotkey.lock() = Some(hk);
                    Ok(())
                }
                Err(err) => {
                    eprintln!(
                        "[qollect-gpui] Failed to register HUD global hotkey '{}': {err}",
                        hk.display_label
                    );
                    if let Some(old) = prev {
                        if RegisterHotKey(
                            Some(hwnd),
                            HOTKEY_ID_TOGGLE_HUD,
                            HOT_KEY_MODIFIERS(old.win32_modifiers),
                            old.win32_vk,
                        )
                        .is_ok()
                        {
                            HUD_HANDLES.set_hotkey_registered(true);
                            *HUD_RUNTIME.active_hotkey.lock() = Some(old);
                        }
                    }
                    Err(if is_zh {
                        format!(
                            "快捷键 {} 已被其他程序占用，已保留原设置",
                            hk.display_label
                        )
                    } else {
                        format!(
                            "Shortcut {} is already in use by another app; kept previous setting",
                            hk.display_label
                        )
                    })
                }
            }
        } else {
            Ok(())
        }
    }

    pub(crate) fn post_hud_command(raw_hwnd: usize, cmd: HudWindowCommand) {
        if raw_hwnd != 0 {
            let hwnd = HWND(raw_hwnd as *mut _);
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_APP_HUD_COMMAND, WPARAM(cmd as usize), LPARAM(0));
            }
        }
    }

    pub(crate) fn rebind_hud_hotkey(
        next: Option<ParsedGlobalHotkey>,
        is_zh: bool,
    ) -> Result<(), String> {
        let raw_hwnd = HUD_HANDLES.hud_hwnd();
        if raw_hwnd == 0 {
            return Ok(());
        }
        let ui_tid = HUD_HANDLES.hud_ui_thread_id();
        let hwnd = HWND(raw_hwnd as *mut _);
        if ui_tid != 0 && unsafe { GetCurrentThreadId() } == ui_tid {
            return unsafe { apply_hud_hotkey_on_ui_thread(hwnd, next, is_zh) };
        }
        let _guard = HOTKEY_REBIND.lock_serialize();
        HOTKEY_REBIND.stage(next, is_zh);
        let sent = unsafe {
            SendMessageTimeoutW(
                hwnd,
                WM_APP_REBIND_HUD_HOTKEY,
                WPARAM(0),
                LPARAM(0),
                SMTO_ABORTIFHUNG | SMTO_BLOCK,
                1500,
                None,
            )
        };
        match HOTKEY_REBIND.take_result() {
            Some(res) => res,
            None if sent.0 == 0 => Err(if is_zh {
                "主窗口无响应或已关闭，快捷键重绑超时".to_string()
            } else {
                "Window unresponsive or closed; hotkey rebind timed out".to_string()
            }),
            None => Err(if is_zh {
                "快捷键重绑未生效，请重试".to_string()
            } else {
                "Hotkey rebind did not complete; please retry".to_string()
            }),
        }
    }

    unsafe extern "system" fn hud_input_guard_wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            // Suppress Alt-released invisible system-menu modal loop and accidental maximization
            // on frameless HUD popups (GPUI adds WS_MAXIMIZEBOX whenever is_resizable = true).
            WM_SYSCOMMAND if super::should_block_hud_syscommand(wparam.0) => {
                debug_assert_eq!(SC_KEYMENU as usize, super::WIN32_SC_KEYMENU);
                debug_assert_eq!(SC_MAXIMIZE as usize, super::WIN32_SC_MAXIMIZE);
                return LRESULT(0);
            }
            // Never allow Alt+<key> system characters or system-menu beeps into the HUD.
            WM_SYSCHAR | WM_SYSDEADCHAR => return LRESULT(0),
            WM_ENTERSIZEMOVE => {
                HUD_RUNTIME.lifecycle.lock().set_in_size_move(true);
            }
            WM_EXITSIZEMOVE => {
                HUD_RUNTIME.lifecycle.lock().set_in_size_move(false);
                let mut wr = windows::Win32::Foundation::RECT::default();
                if windows::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut wr).is_ok() {
                    super::super::record_last_hud_position(wr.left, wr.top);
                }
            }
            WM_ACTIVATE if (wparam.0 & 0xFFFF) == 0 => {
                let target = super::super::classify_win32_hwnd_deactivate_target(lparam.0 as usize);
                HUD_RUNTIME.lifecycle.lock().record_os_inactive_for(target);
            }
            WM_HOTKEY if wparam.0 as i32 == HOTKEY_ID_TOGGLE_HUD => {
                let raw_hwnd = hwnd.0 as usize;
                let vk = HUD_RUNTIME
                    .active_hotkey
                    .lock()
                    .as_ref()
                    .map(|hk| hk.win32_vk)
                    .unwrap_or(0);
                let now_ms = monotonic_now_ms();
                let os_vis = is_win32_hwnd_visible_not_iconic(raw_hwnd);
                let os_fg = is_win32_hwnd_foreground(raw_hwnd);
                let os_occ = os_vis && !os_fg && is_win32_hwnd_occluded_by_foreground(raw_hwnd);
                let (transition, target_w, target_h, always_on_top) = {
                    let mut st = HUD_RUNTIME.lifecycle.lock();
                    let tr = st.on_hotkey_press(now_ms, os_vis, os_fg, os_occ);
                    let (w, h) = st.target_logical_size;
                    (tr, w, h, st.always_on_top)
                };
                execute_hud_transition_on_ui_thread(
                    raw_hwnd,
                    transition,
                    target_w,
                    target_h,
                    always_on_top,
                    Some(vk),
                    true,
                );
                return LRESULT(0);
            }
            WM_APP_HUD_COMMAND => {
                let raw_hwnd = hwnd.0 as usize;
                let now_ms = monotonic_now_ms();
                let os_vis = is_win32_hwnd_visible_not_iconic(raw_hwnd);
                let (transition, target_w, target_h, always_on_top, prefer_fg_mon) = {
                    let mut st = HUD_RUNTIME.lifecycle.lock();
                    let (tr, prefer_fg) = match wparam.0 {
                        x if x == HudWindowCommand::TrayToggle as usize => {
                            (st.on_tray_toggle(now_ms, os_vis), false)
                        }
                        x if x == HudWindowCommand::Show as usize => {
                            (st.on_explicit_show(now_ms), true)
                        }
                        x if x == HudWindowCommand::Hide as usize => {
                            (st.on_explicit_hide(), false)
                        }
                        _ => (HudTransition::Noop, false),
                    };
                    let (w, h) = st.target_logical_size;
                    (tr, w, h, st.always_on_top, prefer_fg)
                };
                execute_hud_transition_on_ui_thread(
                    raw_hwnd,
                    transition,
                    target_w,
                    target_h,
                    always_on_top,
                    None,
                    prefer_fg_mon,
                );
                return LRESULT(0);
            }
            WM_APP_REBIND_HUD_HOTKEY => {
                if let Some((next, is_zh)) = HOTKEY_REBIND.take_request() {
                    let res = apply_hud_hotkey_on_ui_thread(hwnd, next.clone(), is_zh);
                    HOTKEY_REBIND.store_result(next, is_zh, res);
                }
                return LRESULT(0);
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let vk = (wparam.0 & 0xFFFF) as u32;
                let is_ime = vk == VK_PROCESSKEY.0 as u32;
                let is_mod = matches!(vk, 0x10..=0x12 | 0x5B | 0x5C | 0xA0..=0xA5);
                let suppress = {
                    let now = monotonic_now_ms();
                    let mut state = HUD_RUNTIME.hotkey_suppression.lock();
                    if state.deadline_ms == 0 {
                        false
                    } else {
                        let pressed = is_win32_vk_pressed(state.suppressed_vk);
                        state.should_suppress_key_down(vk, is_ime, is_mod, now, pressed)
                    }
                };
                if suppress {
                    if is_ime {
                        cancel_and_detach_win32_ime(hwnd);
                    }
                    return LRESULT(0);
                }
            }
            WM_KEYUP | WM_SYSKEYUP => {
                let vk = (wparam.0 & 0xFFFF) as u32;
                let now = monotonic_now_ms();
                HUD_RUNTIME.hotkey_suppression.lock().on_key_up(vk, now);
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
                if HUD_HANDLES.swap_hotkey_registered(false) {
                    let _ = UnregisterHotKey(Some(hwnd), HOTKEY_ID_TOGGLE_HUD);
                }
                *HUD_RUNTIME.active_hotkey.lock() = None;
                HUD_HANDLES.store_hud_ui_thread_id(0);
                HUD_HANDLES.store_hud_hwnd(0);
            }
            _ => {}
        }

        let prev_raw = HUD_HANDLES.prev_hud_wndproc();
        let result = if prev_raw != 0 {
            let prev_fn: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT =
                std::mem::transmute(prev_raw);
            CallWindowProcW(Some(prev_fn), hwnd, msg, wparam, lparam)
        } else {
            DefWindowProcW(hwnd, msg, wparam, lparam)
        };

        if HUD_HANDLES.uses_win10_rgn_rounding() {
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

    pub fn install_themed(raw_hwnd: usize, is_dark: bool) {
        if raw_hwnd == 0 {
            return;
        }
        let prev_registered = HUD_HANDLES.swap_hud_hwnd(raw_hwnd);
        unsafe { HUD_HANDLES.store_hud_ui_thread_id(GetCurrentThreadId()) };
        let hwnd = HWND(raw_hwnd as *mut _);
        if prev_registered == raw_hwnd && HUD_HANDLES.prev_hud_wndproc() != 0 {
            unsafe {
                disable_hud_dwm_transitions(hwnd);
                apply_rounded_corners(hwnd, is_dark, true);
            }
            return;
        }
        let guard_addr = hud_input_guard_wndproc as *const () as usize;
        unsafe {
            let old = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, guard_addr as isize) as usize;
            if old != 0 && old != guard_addr {
                HUD_HANDLES.store_prev_hud_wndproc(old);
            }
            disable_hud_dwm_transitions(hwnd);
            apply_rounded_corners(hwnd, is_dark, true);
        }
    }
}

#[cfg(target_os = "windows")]
pub(crate) use hud_wndproc_guard::post_hud_command;
#[cfg(not(target_os = "windows"))]
#[allow(dead_code)]
pub(crate) fn post_hud_command(_raw_hwnd: usize, _cmd: HudWindowCommand) {}

#[cfg(target_os = "windows")]
pub(super) use hud_wndproc_guard::{
    cancel_and_detach_win32_ime, drain_pending_char_and_ime_messages,
};
#[cfg(target_os = "windows")]
pub(super) use hud_wndproc_guard::rebind_hud_hotkey;
#[cfg(not(target_os = "windows"))]
pub(super) fn rebind_hud_hotkey(
    _next: Option<crate::hotkey::ParsedGlobalHotkey>,
    _is_zh: bool,
) -> Result<(), String> {
    Ok(())
}

/// Register the HUD's native `HWND` and install the Win32 `WndProc` input-guard subclass once,
/// also applying native Win11 DWM rounded corners (or Win10 DPI-scaled client round region).
pub fn register_hud_hwnd_and_install_guard(raw_hwnd: usize) {
    register_hud_hwnd_and_install_guard_themed(raw_hwnd, false);
}

/// Register the HUD's native `HWND` with an initial dark/light frame flag to avoid a startup flash.
pub fn register_hud_hwnd_and_install_guard_themed(raw_hwnd: usize, is_dark: bool) {
    #[cfg(target_os = "windows")]
    hud_wndproc_guard::install_themed(raw_hwnd, is_dark);
    #[cfg(not(target_os = "windows"))]
    {
        let _ = is_dark;
        HUD_HANDLES.store_hud_hwnd(raw_hwnd);
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn win11_top_frame_margins_only_extend_single_top_pixel() {
        assert_eq!(WIN11_TOP_FRAME_MARGINS, (0, 0, 1, 0));
    }

    #[test]
    fn hud_dwm_transitions_are_force_disabled() {
        assert_eq!(HUD_DISABLE_DWM_TRANSITIONS, 1);
    }

    #[test]
    fn hud_syscommand_guard_blocks_keymenu_and_maximize_only() {
        assert!(should_block_hud_syscommand(WIN32_SC_KEYMENU));
        assert!(should_block_hud_syscommand(WIN32_SC_KEYMENU | 0x0002));
        assert!(should_block_hud_syscommand(WIN32_SC_MAXIMIZE));
        assert!(should_block_hud_syscommand(WIN32_SC_MAXIMIZE | 0x0002));
        assert!(!should_block_hud_syscommand(0xF010)); // SC_MOVE
        assert!(!should_block_hud_syscommand(0xF000)); // SC_SIZE
        assert!(!should_block_hud_syscommand(0xF060)); // SC_CLOSE
        assert!(!should_block_hud_syscommand(0xF120)); // SC_RESTORE
    }
}
