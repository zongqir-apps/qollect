#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudWindowCommand {
    TrayToggle = 1,
    Show = 2,
    Hide = 3,
}

#[cfg(not(target_os = "windows"))]
use super::runtime::HUD_HANDLES;

/// DWM non-client suppression constants for the transparent GPU-rounded `WindowKind::PopUp` HUD.
/// Disabling DWM non-client rendering (`DWMNCRP_DISABLED`) + system corner rounding
/// (`DWMWCP_DONOTROUND`) + system border (`DWMWA_COLOR_NONE`) eliminates all Win10/Win11 DWM
/// artifacts (top white ear, bottom nub, 4px toolwindow corner downgrade, `#C75050` close button).
#[cfg_attr(all(not(target_os = "windows"), not(test)), allow(dead_code))]
pub(super) const HUD_DISABLE_DWM_TRANSITIONS: i32 = 1;
#[cfg_attr(not(test), allow(dead_code))]
pub(super) const WIN32_DWMNCRP_DISABLED: i32 = 1;
#[cfg_attr(not(test), allow(dead_code))]
pub(super) const WIN11_DWM_CORNER_DONOTROUND: i32 = 1;

/// Declarative snapshot of the mandatory Win32/DWM chrome invariants for the transparent PopUp HUD.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct HudChromeContract {
    pub ex_style: u32,
    pub dwm_nc_policy: i32,
    pub dwm_corner_pref: i32,
    pub transitions_disabled: i32,
}

/// Validate all non-negotiable HUD Win32/DWM chrome invariants in a single place so future
/// taskbar/theme/corner changes cannot silently re-introduce OS non-client frame artifacts.
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn validate_hud_chrome_invariants(c: HudChromeContract) -> Result<(), &'static str> {
    if (c.ex_style & super::hwnd_ops::WIN32_WS_EX_TOOLWINDOW) == 0 {
        return Err("PopUp HUD must set WS_EX_TOOLWINDOW to stay out of Taskbar & Alt+Tab");
    }
    if (c.ex_style & super::hwnd_ops::WIN32_WS_EX_APPWINDOW) != 0 {
        return Err("PopUp HUD must clear WS_EX_APPWINDOW so Taskbar never bounces");
    }
    if c.dwm_nc_policy != WIN32_DWMNCRP_DISABLED {
        return Err("Transparent PopUp HUD must disable DWM non-client rendering (DWMNCRP_DISABLED)");
    }
    if c.dwm_corner_pref != WIN11_DWM_CORNER_DONOTROUND {
        return Err("Transparent PopUp HUD must disable DWM corner clipping (DWMWCP_DONOTROUND)");
    }
    if c.transitions_disabled != HUD_DISABLE_DWM_TRANSITIONS {
        return Err("HUD must disable DWM open/close transitions");
    }
    Ok(())
}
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
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMNCRP_DISABLED, DWMWCP_DONOTROUND, DWMWA_BORDER_COLOR,
        DWMWA_COLOR_NONE, DWMWA_NCRENDERING_POLICY, DWMWA_TRANSITIONS_FORCEDISABLED,
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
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
        CallWindowProcW, DefWindowProcW, GetWindowRect, PeekMessageW, PostMessageW,
        SendMessageTimeoutW, SetWindowLongPtrW, GWLP_WNDPROC, MSG, PM_REMOVE, SC_KEYMENU,
        SC_MAXIMIZE, SMTO_ABORTIFHUNG, SMTO_BLOCK, WM_ACTIVATE, WM_APP, WM_CANCELMODE,
        WM_CAPTURECHANGED, WM_CHAR, WM_DEADCHAR, WM_ENTERSIZEMOVE, WM_ERASEBKGND,
        WM_EXITSIZEMOVE, WM_HOTKEY, WM_IME_CHAR, WM_IME_COMPOSITION, WM_IME_STARTCOMPOSITION,
        WM_KEYDOWN, WM_KEYUP, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCDESTROY, WM_NCHITTEST,
        WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN, WM_SETCURSOR, WM_SYSCHAR, WM_SYSCOMMAND,
        WM_SYSDEADCHAR, WM_SYSKEYDOWN, WM_SYSKEYUP,
    };

    use super::super::geometry::{hud_shadow_pad_phys, outer_to_visual_origin};
    use super::super::resize_drag;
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
    const WM_APP_START_NATIVE_DRAG: u32 = WM_APP + 43;

    /// Disable OS DWM non-client frame, shadow, system rounding, 1px border, and open/close
    /// transitions on the transparent `WindowKind::PopUp` HUD so GPUI renders smooth GPU-antialiased
    /// rounded corners and soft shadows cleanly on both Windows 10 and Windows 11.
    pub(crate) unsafe fn enforce_hud_window_chrome(hwnd: HWND, _is_dark_override: Option<bool>) {
        let _ = super::super::hwnd_ops::ensure_hud_popup_ex_style(hwnd);
        let nc_policy = DWMNCRP_DISABLED;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_NCRENDERING_POLICY,
            (&raw const nc_policy).cast(),
            std::mem::size_of_val(&nc_policy) as u32,
        );
        let corner_pref = DWMWCP_DONOTROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const corner_pref).cast(),
            std::mem::size_of_val(&corner_pref) as u32,
        );
        let color_none: u32 = DWMWA_COLOR_NONE;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            (&raw const color_none).cast(),
            std::mem::size_of_val(&color_none) as u32,
        );
        let disable: i32 = super::HUD_DISABLE_DWM_TRANSITIONS;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_TRANSITIONS_FORCEDISABLED,
            (&raw const disable).cast(),
            std::mem::size_of_val(&disable) as u32,
        );
    }

    /// Sync only the official Windows dark/light native titlebar attribute on standard secondary
    /// windows (e.g., Settings), leaving OS borders, corners, and shadows 100% untouched.
    pub(super) unsafe fn apply_secondary_window_rounding(hwnd: HWND, is_dark: bool) {
        let dark_flag: i32 = if is_dark { 1 } else { 0 };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const dark_flag).cast(),
            std::mem::size_of_val(&dark_flag) as u32,
        );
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

    pub(crate) fn post_native_drag_start(raw_hwnd: usize) {
        if raw_hwnd != 0 {
            let hwnd = HWND(raw_hwnd as *mut _);
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_APP_START_NATIVE_DRAG, WPARAM(0), LPARAM(0));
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
            WM_ERASEBKGND => return LRESULT(1),
            // Outer shadow margin -> HTTRANSPARENT pass-through; 8-direction rounded border ring
            // -> HTLEFT..HTBOTTOMRIGHT interactive drag-resize; interior -> GPUI normal handling.
            WM_NCHITTEST => {
                if let Some(hit) = resize_drag::handle_nchittest(hwnd, lparam) {
                    return hit;
                }
            }
            WM_SETCURSOR => {
                if let Some(res) = resize_drag::handle_setcursor(lparam) {
                    return res;
                }
            }
            WM_NCLBUTTONDOWN => {
                if let Some(res) = resize_drag::handle_nclbuttondown(hwnd, wparam) {
                    return res;
                }
            }
            WM_NCLBUTTONDBLCLK => {
                if let Some(res) = resize_drag::handle_nclbuttondblclk(wparam) {
                    return res;
                }
            }
            WM_MOUSEMOVE => {
                if let Some(res) = resize_drag::handle_mousemove(hwnd) {
                    return res;
                }
            }
            WM_LBUTTONUP => {
                if let Some(res) = resize_drag::handle_lbuttonup(hwnd) {
                    return res;
                }
            }
            WM_CAPTURECHANGED | WM_CANCELMODE => {
                resize_drag::finish_drag(hwnd, false);
            }
            // Suppress Alt-released invisible system-menu modal loop and accidental maximization.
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
                let mut wr = RECT::default();
                if GetWindowRect(hwnd, &mut wr).is_ok() {
                    let scale = (GetDpiForWindow(hwnd).max(96) as f32 / 96.0).clamp(1.0, 4.0);
                    let (vis_x, vis_y) =
                        outer_to_visual_origin(wr.left, wr.top, hud_shadow_pad_phys(scale));
                    super::super::record_last_hud_position(vis_x, vis_y);
                }
            }
            WM_ACTIVATE if (wparam.0 & 0xFFFF) == 0 => {
                resize_drag::finish_drag(hwnd, true);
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
            WM_APP_START_NATIVE_DRAG => {
                crate::win32_drag::execute_staged_ole_drag_on_ui_thread(hwnd.0 as usize);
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
                resize_drag::finish_drag(hwnd, false);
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
        if prev_raw != 0 {
            let prev_fn: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT =
                std::mem::transmute(prev_raw);
            CallWindowProcW(Some(prev_fn), hwnd, msg, wparam, lparam)
        } else {
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }

    pub fn install_themed(raw_hwnd: usize, is_dark: bool) {
        if raw_hwnd == 0 {
            return;
        }
        let prev_registered = HUD_HANDLES.swap_hud_hwnd(raw_hwnd);
        unsafe { HUD_HANDLES.store_hud_ui_thread_id(GetCurrentThreadId()) };
        let hwnd = HWND(raw_hwnd as *mut _);
        if prev_registered == raw_hwnd && HUD_HANDLES.prev_hud_wndproc() != 0 {
            unsafe { enforce_hud_window_chrome(hwnd, Some(is_dark)) };
            return;
        }
        let guard_addr = hud_input_guard_wndproc as *const () as usize;
        unsafe {
            let old = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, guard_addr as isize) as usize;
            if old != 0 && old != guard_addr {
                HUD_HANDLES.store_prev_hud_wndproc(old);
            }
            enforce_hud_window_chrome(hwnd, Some(is_dark));
        }
    }
}

#[cfg(target_os = "windows")]
pub(super) use hud_wndproc_guard::enforce_hud_window_chrome;

#[cfg(target_os = "windows")]
pub(crate) use hud_wndproc_guard::{post_hud_command, post_native_drag_start};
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

/// Apply Win32 window chrome to any GPUI window HWND:
/// - HUD (`WindowKind::PopUp`): suppresses DWM frame/rounding so GPUI self-draws smooth 12px corners.
/// - Secondary windows (Settings, `WindowKind::Normal`): applies native Win11 `DWMWCP_ROUND`.
pub fn apply_win32_rounded_corners(raw_hwnd: usize, is_dark: bool) {
    #[cfg(target_os = "windows")]
    {
        if raw_hwnd == 0 {
            return;
        }
        let track_hud = raw_hwnd == super::registered_hud_hwnd();
        let hwnd = windows::Win32::Foundation::HWND(raw_hwnd as *mut _);
        unsafe {
            if track_hud {
                hud_wndproc_guard::enforce_hud_window_chrome(hwnd, Some(is_dark));
            } else {
                hud_wndproc_guard::apply_secondary_window_rounding(hwnd, is_dark);
            }
        };
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (raw_hwnd, is_dark);
    }
}

/// Logical corner radius (in DIP/px) for the GPU-rounded floating HUD card (`12.0` on Windows, `10.0` elsewhere).
pub fn hud_window_corner_radius_px() -> f32 {
    #[cfg(target_os = "windows")]
    {
        super::geometry::HUD_CORNER_RADIUS_DIP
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
    fn hud_dwm_transitions_are_force_disabled() {
        assert_eq!(HUD_DISABLE_DWM_TRANSITIONS, 1);
    }

    #[test]
    fn enforces_single_hud_chrome_contract_invariants() {
        let valid = HudChromeContract {
            ex_style: 0x0020_0088, // WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST
            dwm_nc_policy: WIN32_DWMNCRP_DISABLED,
            dwm_corner_pref: WIN11_DWM_CORNER_DONOTROUND,
            transitions_disabled: HUD_DISABLE_DWM_TRANSITIONS,
        };
        assert!(validate_hud_chrome_invariants(valid).is_ok());

        let missing_toolwin = HudChromeContract {
            ex_style: valid.ex_style & !super::super::hwnd_ops::WIN32_WS_EX_TOOLWINDOW,
            ..valid
        };
        assert!(validate_hud_chrome_invariants(missing_toolwin).is_err());

        let with_appwin = HudChromeContract {
            ex_style: valid.ex_style | super::super::hwnd_ops::WIN32_WS_EX_APPWINDOW,
            ..valid
        };
        assert!(validate_hud_chrome_invariants(with_appwin).is_err());

        let nc_enabled = HudChromeContract { dwm_nc_policy: 2, ..valid };
        assert!(validate_hud_chrome_invariants(nc_enabled).is_err());

        let dwm_rounded = HudChromeContract { dwm_corner_pref: 2, ..valid }; // DWMWCP_ROUND
        assert!(validate_hud_chrome_invariants(dwm_rounded).is_err());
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
