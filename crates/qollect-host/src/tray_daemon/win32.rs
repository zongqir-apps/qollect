use std::mem::size_of;
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};

use windows::core::{GUID, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_GUID, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu,
    CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW,
    FindWindowW, GetCursorPos, GetMessageW, GetSystemMetrics, GetWindowLongPtrW,
    GetWindowThreadProcessId, KillTimer, LoadIconW, PostMessageW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SetForegroundWindow, SetTimer, SetWindowLongPtrW, TrackPopupMenu,
    TranslateMessage, CREATESTRUCTW, GWLP_USERDATA, HICON, IDI_APPLICATION, LR_DEFAULTCOLOR,
    MF_CHECKED, MF_SEPARATOR, MF_STRING, MSG, SM_CXSMICON, TPM_NONOTIFY, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, WINDOW_STYLE, WM_APP, WM_CONTEXTMENU, WM_DESTROY, WM_HOTKEY, WM_LBUTTONUP,
    WM_MBUTTONUP, WM_NCCREATE, WM_NULL, WM_RBUTTONUP, WM_SETTINGCHANGE, WM_TIMER, WNDCLASSW,
    WS_EX_TOOLWINDOW,
};

use super::icons::{render_tray_icon_dib, TrayIconTheme};
use super::{
    build_tray_menu_labels, build_tray_tooltip, resolve_tray_visual_state, tray_primary_hud_event,
    SharedDaemonState, TrayDaemonEvent, TrayIconVisualState,
};
use crate::win32_paste;

pub const WM_APP_TRAY_CALLBACK: u32 = WM_APP + 1;
pub const WM_APP_REBIND_HOTKEY: u32 = WM_APP + 2;
pub const WM_APP_SYNC_TRAY: u32 = WM_APP + 3;
pub const WM_APP_SHUTDOWN: u32 = WM_APP + 4;
pub const WM_APP_WAKE_HUD: u32 = WM_APP + 5;
pub const WM_APP_COPY_PULSE: u32 = WM_APP + 6;

const DAEMON_WINDOW_CLASS: &str = "QollectGpuiTrayHotkeyDaemon";
const HOTKEY_ID_TOGGLE_HUD: i32 = 0x514C_0001;
const TRAY_ICON_UID: u32 = 1;
const TIMER_ID_COPY_PULSE: usize = 0x514C_0002;
const COPY_PULSE_DURATION_MS: u32 = 500;

const CMD_TOGGLE_HUD: usize = 1001;
const CMD_TOGGLE_PAUSE: usize = 1003;
const CMD_QUIT_APP: usize = 1005;
const CMD_OPEN_SETTINGS: usize = 1006;

pub fn wake_existing_window(window_title: &str) -> bool {
    let class_wide = encode_wide_null(DAEMON_WINDOW_CLASS);
    let title_wide = encode_wide_null(window_title);
    unsafe {
        match FindWindowW(PCWSTR(class_wide.as_ptr()), PCWSTR(title_wide.as_ptr())) {
            Ok(hwnd) if !hwnd.is_invalid() => {
                let mut pid = 0u32;
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                if pid != 0 {
                    let _ = AllowSetForegroundWindow(pid);
                }
                PostMessageW(Some(hwnd), WM_APP_WAKE_HUD, WPARAM(0), LPARAM(0)).is_ok()
            }
            _ => false,
        }
    }
}

struct DaemonThreadContext {
    shared: Arc<SharedDaemonState>,
    icons: [HICON; 4],
    icon_theme: TrayIconTheme,
    icon_guid: GUID,
    use_guid: bool,
    hotkey_active: bool,
    active_hotkey: Option<crate::hotkey::ParsedGlobalHotkey>,
    tray_added: bool,
    wm_taskbar_created: u32,
    last_tray_lbutton_up: Option<std::time::Instant>,
    last_hotkey_ms: u64,
    last_show_ms: u64,
}

fn encode_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn write_utf16_fixed<const N: usize>(dst: &mut [u16; N], text: &str) {
    dst.fill(0);
    for (ix, unit) in text.encode_utf16().take(N.saturating_sub(1)).enumerate() {
        dst[ix] = unit;
    }
}

fn deterministic_tray_guid(instance_hash: u64) -> GUID {
    let hi = instance_hash;
    let lo = instance_hash.rotate_left(17) ^ 0xA55A_514C_2026_1229;
    GUID::from_values(
        (hi >> 32) as u32,
        ((hi >> 16) & 0xFFFF) as u16,
        (hi & 0xFFFF) as u16,
        lo.to_be_bytes(),
    )
}

fn detect_taskbar_theme() -> TrayIconTheme {
    let subkey = encode_wide_null(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let value = encode_wide_null("SystemUsesLightTheme");
    let mut data: u32 = 0;
    let mut size: u32 = size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut data).cast()),
            Some(&raw mut size),
        )
    };
    if status.is_ok() && data != 0 {
        TrayIconTheme::LightTaskbar
    } else {
        TrayIconTheme::DarkTaskbar
    }
}

fn preferred_tray_icon_px() -> u32 {
    let sm = unsafe { GetSystemMetrics(SM_CXSMICON) };
    if sm >= 28 {
        32
    } else if sm >= 20 {
        24
    } else {
        16
    }
}

fn build_icon_set(theme: TrayIconTheme) -> [HICON; 4] {
    let px = preferred_tray_icon_px();
    let mut set = [HICON::default(); 4];
    for state in TrayIconVisualState::ALL {
        let dib = render_tray_icon_dib(state, theme, px);
        set[state as usize] = unsafe {
            CreateIconFromResourceEx(
                &dib,
                true,
                0x0003_0000,
                px as i32,
                px as i32,
                LR_DEFAULTCOLOR,
            )
            .or_else(|_| LoadIconW(None, IDI_APPLICATION))
            .unwrap_or_default()
        };
    }
    set
}

fn destroy_icon_set(icons: &mut [HICON; 4]) {
    unsafe {
        for icon in icons.iter_mut() {
            if !icon.is_invalid() {
                let _ = DestroyIcon(*icon);
                *icon = HICON::default();
            }
        }
    }
}

pub fn post_helper_command(shared: &SharedDaemonState, msg: u32) {
    let raw = shared.helper_hwnd.load(Ordering::SeqCst);
    if raw != 0 {
        let hwnd = HWND(raw as *mut _);
        unsafe {
            let _ = PostMessageW(Some(hwnd), msg, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn spawn_win32_daemon_thread(shared: Arc<SharedDaemonState>) {
    std::thread::Builder::new()
        .name("qollect-win32-tray-hotkey".to_string())
        .spawn(move || run_daemon_loop(shared))
        .expect("spawn qollect-win32-tray-hotkey thread");
}

fn register_daemon_class() -> PCWSTR {
    static CLASS_NAME: OnceLock<Vec<u16>> = OnceLock::new();
    let wide = CLASS_NAME.get_or_init(|| {
        let name = encode_wide_null(DAEMON_WINDOW_CLASS);
        unsafe {
            let hinstance = GetModuleHandleW(None).unwrap_or_default();
            let wc = WNDCLASSW {
                lpfnWndProc: Some(daemon_wnd_proc),
                hInstance: hinstance.into(),
                lpszClassName: PCWSTR(name.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
        }
        name
    });
    PCWSTR(wide.as_ptr())
}

fn apply_hotkey_binding(hwnd: HWND, ctx: &mut DaemonThreadContext) -> Result<(), String> {
    unsafe {
        let previous_hotkey = if ctx.hotkey_active {
            let _ = UnregisterHotKey(Some(hwnd), HOTKEY_ID_TOGGLE_HUD);
            ctx.hotkey_active = false;
            ctx.active_hotkey.take()
        } else {
            None
        };
        let desired = ctx.shared.desired_hotkey.lock().clone();
        let outcome = if let Some(hk) = desired {
            match RegisterHotKey(
                Some(hwnd),
                HOTKEY_ID_TOGGLE_HUD,
                HOT_KEY_MODIFIERS(hk.win32_modifiers),
                hk.win32_vk,
            ) {
                Ok(()) => {
                    ctx.hotkey_active = true;
                    ctx.active_hotkey = Some(hk);
                    Ok(())
                }
                Err(err) => {
                    eprintln!(
                        "[qollect-gpui] Failed to register global hotkey '{}': {err}",
                        hk.display_label
                    );
                    if let Some(prev) = previous_hotkey {
                        if RegisterHotKey(
                            Some(hwnd),
                            HOTKEY_ID_TOGGLE_HUD,
                            HOT_KEY_MODIFIERS(prev.win32_modifiers),
                            prev.win32_vk,
                        )
                        .is_ok()
                        {
                            ctx.hotkey_active = true;
                            ctx.active_hotkey = Some(prev.clone());
                            *ctx.shared.desired_hotkey.lock() = Some(prev);
                        } else {
                            *ctx.shared.desired_hotkey.lock() = None;
                        }
                    } else {
                        *ctx.shared.desired_hotkey.lock() = None;
                    }
                    let is_zh = ctx
                        .shared
                        .menu_snapshot
                        .lock()
                        .language
                        .to_ascii_lowercase()
                        .starts_with("zh");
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
            ctx.active_hotkey = None;
            Ok(())
        };
        ctx.shared
            .hotkey_registered
            .store(ctx.hotkey_active, Ordering::SeqCst);
        outcome
    }
}

fn build_nid(hwnd: HWND, ctx: &DaemonThreadContext, use_guid: bool) -> NOTIFYICONDATAW {
    let snap = ctx.shared.menu_snapshot.lock().clone();
    let tooltip = build_tray_tooltip(&snap);
    let visual = resolve_tray_visual_state(&snap);
    let mut flags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    if use_guid {
        flags |= NIF_GUID;
    }
    let mut nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ICON_UID,
        uFlags: flags,
        uCallbackMessage: WM_APP_TRAY_CALLBACK,
        hIcon: ctx.icons[visual as usize],
        guidItem: if use_guid { ctx.icon_guid } else { GUID::zeroed() },
        ..Default::default()
    };
    write_utf16_fixed(&mut nid.szTip, &tooltip);
    nid
}

fn upsert_tray_icon(hwnd: HWND, ctx: &mut DaemonThreadContext, force_add: bool) {
    let nid = build_nid(hwnd, ctx, ctx.use_guid);
    unsafe {
        if force_add || !ctx.tray_added {
            let ok = Shell_NotifyIconW(NIM_ADD, &nid).as_bool();
            if !ok && ctx.use_guid {
                // Fallback without NIF_GUID if a moved portable exe collides with an old shell entry.
                ctx.use_guid = false;
                let fallback = build_nid(hwnd, ctx, false);
                ctx.tray_added = Shell_NotifyIconW(NIM_ADD, &fallback).as_bool();
            } else {
                ctx.tray_added = ok;
            }
        } else if !Shell_NotifyIconW(NIM_MODIFY, &nid).as_bool() {
            let ok = Shell_NotifyIconW(NIM_ADD, &nid).as_bool();
            if !ok && ctx.use_guid {
                ctx.use_guid = false;
                let fallback = build_nid(hwnd, ctx, false);
                ctx.tray_added = Shell_NotifyIconW(NIM_ADD, &fallback).as_bool();
            } else {
                ctx.tray_added = ok;
            }
        }
    }
}

fn remove_tray_icon(hwnd: HWND, ctx: &mut DaemonThreadContext) {
    if ctx.tray_added {
        let nid = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_ICON_UID,
            uFlags: if ctx.use_guid { NIF_GUID } else { Default::default() },
            guidItem: if ctx.use_guid { ctx.icon_guid } else { GUID::zeroed() },
            ..Default::default()
        };
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        }
        ctx.tray_added = false;
    }
}

fn show_native_context_menu(hwnd: HWND, ctx: &DaemonThreadContext) {
    let snap = ctx.shared.menu_snapshot.lock().clone();
    let labels = build_tray_menu_labels(&snap);

    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };

        let w_toggle = encode_wide_null(&labels.toggle_hud);
        let w_pause = encode_wide_null(&labels.toggle_pause);
        let w_settings = encode_wide_null(&labels.open_settings);
        let w_quit = encode_wide_null(&labels.quit_app);

        let _ = AppendMenuW(menu, MF_STRING, CMD_TOGGLE_HUD, PCWSTR(w_toggle.as_ptr()));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

        let pause_flags = if snap.is_paused {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING
        };
        let _ = AppendMenuW(menu, pause_flags, CMD_TOGGLE_PAUSE, PCWSTR(w_pause.as_ptr()));
        let _ = AppendMenuW(menu, MF_STRING, CMD_OPEN_SETTINGS, PCWSTR(w_settings.as_ptr()));

        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, CMD_QUIT_APP, PCWSTR(w_quit.as_ptr()));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);

        let _ = SetForegroundWindow(hwnd);
        let selected = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            None,
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);

        let event = match selected.0 as usize {
            CMD_TOGGLE_HUD => Some(tray_primary_hud_event(snap.is_hud_visible)),
            CMD_TOGGLE_PAUSE => Some(TrayDaemonEvent::TogglePauseRecording),
            CMD_OPEN_SETTINGS => Some(TrayDaemonEvent::OpenSettings),
            CMD_QUIT_APP => Some(TrayDaemonEvent::QuitApp),
            _ => None,
        };
        if let Some(ev) = event {
            ctx.shared.enqueue_event(ev);
        }
    }
}

unsafe extern "system" fn daemon_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        if msg == WM_NCCREATE {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }

        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DaemonThreadContext;
        if ptr.is_null() {
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        let ctx = &mut *ptr;

        if ctx.wm_taskbar_created != 0 && msg == ctx.wm_taskbar_created {
            upsert_tray_icon(hwnd, ctx, true);
            return LRESULT(0);
        }

        match msg {
            WM_HOTKEY if wparam.0 as i32 == HOTKEY_ID_TOGGLE_HUD => {
                let vk = ctx
                    .shared
                    .desired_hotkey
                    .lock()
                    .as_ref()
                    .map(|hk| hk.win32_vk)
                    .unwrap_or(0);
                let hud_hwnd = crate::window_ctl::registered_hud_hwnd();
                let now_ms = crate::window_ctl::monotonic_now_ms();
                let is_visible = crate::window_ctl::is_win32_hwnd_visible_not_iconic(hud_hwnd);
                let is_fg = hud_hwnd != 0 && crate::window_ctl::is_win32_hwnd_foreground(hud_hwnd);
                let is_topmost = crate::window_ctl::is_hud_always_on_top();
                let is_occluded =
                    is_visible && !is_fg && crate::window_ctl::is_win32_hwnd_occluded_by_foreground(hud_hwnd);
                match crate::hotkey::decide_hotkey_toggle(
                    now_ms,
                    ctx.last_hotkey_ms,
                    ctx.last_show_ms,
                    is_visible,
                    is_fg,
                    is_topmost,
                    is_occluded,
                ) {
                    crate::hotkey::HotkeyToggleDecision::IgnoreDebounce => {}
                    crate::hotkey::HotkeyToggleDecision::HideHud => {
                        crate::window_ctl::arm_hotkey_suppression(vk);
                        ctx.last_hotkey_ms = now_ms;
                        ctx.last_show_ms = 0;
                        crate::window_ctl::hide_win32_hwnd(hud_hwnd, false);
                        ctx.shared.enqueue_event(TrayDaemonEvent::HideHud);
                    }
                    crate::hotkey::HotkeyToggleDecision::ShowHud => {
                        crate::window_ctl::arm_hotkey_suppression(vk);
                        ctx.last_hotkey_ms = now_ms;
                        ctx.last_show_ms = now_ms;
                        win32_paste::record_external_active_window();
                        let _ = AllowSetForegroundWindow(GetCurrentProcessId());
                        ctx.shared.enqueue_event(TrayDaemonEvent::ShowHud);
                    }
                }
                LRESULT(0)
            }
            WM_APP_TRAY_CALLBACK => {
                let mouse_msg = (lparam.0 as u32) & 0xFFFF;
                match mouse_msg {
                    WM_LBUTTONUP => {
                        let now = std::time::Instant::now();
                        let is_rapid_double = ctx
                            .last_tray_lbutton_up
                            .map(|prev| {
                                now.duration_since(prev) < std::time::Duration::from_millis(350)
                            })
                            .unwrap_or(false);
                        ctx.last_tray_lbutton_up = Some(now);
                        if !is_rapid_double {
                            win32_paste::record_external_active_window();
                            ctx.shared.enqueue_event(TrayDaemonEvent::ToggleHud);
                        }
                    }
                    WM_MBUTTONUP => {
                        ctx.shared
                            .enqueue_event(TrayDaemonEvent::TogglePauseRecording);
                    }
                    WM_RBUTTONUP | WM_CONTEXTMENU => {
                        show_native_context_menu(hwnd, ctx);
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_APP_COPY_PULSE => {
                ctx.shared.menu_snapshot.lock().just_copied = true;
                SetTimer(Some(hwnd), TIMER_ID_COPY_PULSE, COPY_PULSE_DURATION_MS, None);
                upsert_tray_icon(hwnd, ctx, false);
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == TIMER_ID_COPY_PULSE => {
                let _ = KillTimer(Some(hwnd), TIMER_ID_COPY_PULSE);
                ctx.shared.menu_snapshot.lock().just_copied = false;
                upsert_tray_icon(hwnd, ctx, false);
                LRESULT(0)
            }
            WM_SETTINGCHANGE => {
                let next_theme = detect_taskbar_theme();
                if next_theme != ctx.icon_theme {
                    destroy_icon_set(&mut ctx.icons);
                    ctx.icon_theme = next_theme;
                    ctx.icons = build_icon_set(next_theme);
                    upsert_tray_icon(hwnd, ctx, false);
                }
                LRESULT(0)
            }
            WM_APP_REBIND_HOTKEY => {
                let res = apply_hotkey_binding(hwnd, ctx);
                let mut reply = ctx.shared.rebind_reply.0.lock();
                *reply = Some(res);
                ctx.shared.rebind_reply.1.notify_all();
                LRESULT(0)
            }
            WM_APP_SYNC_TRAY => {
                upsert_tray_icon(hwnd, ctx, false);
                LRESULT(0)
            }
            WM_APP_WAKE_HUD => {
                win32_paste::record_external_active_window();
                ctx.shared.enqueue_event(TrayDaemonEvent::ShowHud);
                LRESULT(0)
            }
            WM_APP_SHUTDOWN => {
                let _ = KillTimer(Some(hwnd), TIMER_ID_COPY_PULSE);
                if ctx.hotkey_active {
                    let _ = UnregisterHotKey(Some(hwnd), HOTKEY_ID_TOGGLE_HUD);
                    ctx.hotkey_active = false;
                }
                remove_tray_icon(hwnd, ctx);
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

fn run_daemon_loop(shared: Arc<SharedDaemonState>) {
    let class_name = register_daemon_class();
    let taskbar_msg_name = encode_wide_null("TaskbarCreated");
    let wm_taskbar_created = unsafe { RegisterWindowMessageW(PCWSTR(taskbar_msg_name.as_ptr())) };
    let icon_theme = detect_taskbar_theme();

    let mut boxed_ctx = Box::new(DaemonThreadContext {
        shared: Arc::clone(&shared),
        icons: build_icon_set(icon_theme),
        icon_theme,
        icon_guid: deterministic_tray_guid(shared.instance_hash),
        use_guid: true,
        hotkey_active: false,
        active_hotkey: None,
        tray_added: false,
        wm_taskbar_created,
        last_tray_lbutton_up: None,
        last_hotkey_ms: 0,
        last_show_ms: 0,
    });

    let title_wide = shared.instance_window_title.as_deref().map(encode_wide_null);
    let hwnd_res = unsafe {
        let hinstance = GetModuleHandleW(None).unwrap_or_default();
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class_name,
            title_wide
                .as_ref()
                .map(|w| PCWSTR(w.as_ptr()))
                .unwrap_or(PCWSTR::null()),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinstance.into()),
            Some((&raw mut *boxed_ctx).cast()),
        )
    };

    let Ok(hwnd) = hwnd_res else {
        destroy_icon_set(&mut boxed_ctx.icons);
        eprintln!("[qollect-gpui] Failed to create Win32 hotkey/tray daemon window");
        return;
    };

    shared.helper_hwnd.store(hwnd.0 as usize, Ordering::SeqCst);
    let _ = apply_hotkey_binding(hwnd, &mut boxed_ctx);
    upsert_tray_icon(hwnd, &mut boxed_ctx, true);

    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        shared.helper_hwnd.store(0, Ordering::SeqCst);
        destroy_icon_set(&mut boxed_ctx.icons);
        let mut done = shared.shutdown_done.0.lock();
        *done = true;
        shared.shutdown_done.1.notify_all();
    }
}
