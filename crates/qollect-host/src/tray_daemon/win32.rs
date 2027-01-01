use std::mem::size_of;
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};

use windows::core::{GUID, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_GUID, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO,
    NIIF_NOSOUND, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu,
    CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW,
    FindWindowW, GetCursorPos, GetMessageW, GetSystemMetrics, GetWindowLongPtrW,
    GetWindowThreadProcessId, KillTimer, LoadIconW, PostMessageW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SetForegroundWindow, SetTimer, SetWindowLongPtrW, TrackPopupMenu,
    TranslateMessage, CREATESTRUCTW, GWLP_USERDATA, HICON, IDI_APPLICATION, LR_DEFAULTCOLOR,
    MF_CHECKED, MF_SEPARATOR, MF_STRING, MSG, SM_CXSMICON, TPM_NONOTIFY, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, WINDOW_STYLE, WM_APP, WM_CONTEXTMENU, WM_DESTROY, WM_LBUTTONUP,
    WM_MBUTTONUP, WM_NCCREATE, WM_NCDESTROY, WM_NULL, WM_RBUTTONUP, WM_SETTINGCHANGE, WM_TIMER,
    WNDCLASSW, WS_EX_TOOLWINDOW,
};

use super::icons::{render_tray_icon_dib, TrayIconTheme};
use super::{
    build_tray_menu_labels, build_tray_tooltip, resolve_tray_visual_state, tray_primary_hud_event,
    SharedDaemonState, TrayDaemonEvent, TrayIconVisualState,
};
use crate::win32_paste;

pub const WM_APP_TRAY_CALLBACK: u32 = WM_APP + 1;
pub const WM_APP_SYNC_TRAY: u32 = WM_APP + 3;
pub const WM_APP_SHUTDOWN: u32 = WM_APP + 4;
pub const WM_APP_WAKE_HUD: u32 = WM_APP + 5;
pub const WM_APP_COPY_PULSE: u32 = WM_APP + 6;
pub const WM_APP_TRAY_BALLOON: u32 = WM_APP + 7;

const MAX_PENDING_BALLOONS: usize = 4;
static PENDING_BALLOONS: parking_lot::Mutex<std::collections::VecDeque<(String, String)>> =
    parking_lot::Mutex::new(std::collections::VecDeque::new());
static LAST_TRAY_IS_ZH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub(crate) fn is_current_tray_zh() -> bool {
    LAST_TRAY_IS_ZH.load(Ordering::Relaxed)
}

pub(crate) fn post_tray_balloon(title: &str, message: &str) {
    let raw = crate::window_ctl::tray_helper_hwnd();
    if raw == 0 {
        return;
    }
    {
        let mut q = PENDING_BALLOONS.lock();
        if q.len() >= MAX_PENDING_BALLOONS {
            q.pop_front();
        }
        q.push_back((title.to_string(), message.to_string()));
    }
    unsafe {
        let _ = PostMessageW(
            Some(HWND(raw as *mut _)),
            WM_APP_TRAY_BALLOON,
            WPARAM(0),
            LPARAM(0),
        );
    }
}

const DAEMON_WINDOW_CLASS: &str = "QollectGpuiTrayHotkeyDaemon";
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
    tray_added: bool,
    wm_taskbar_created: u32,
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
    if let Err(err) = std::thread::Builder::new()
        .name("qollect-win32-tray-hotkey".to_string())
        .spawn(move || run_daemon_loop(shared))
    {
        eprintln!("[qollect-host] failed to spawn win32 tray-hotkey thread: {err}");
    }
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

fn build_nid(hwnd: HWND, ctx: &DaemonThreadContext, use_guid: bool) -> NOTIFYICONDATAW {
    let snap = ctx.shared.menu_snapshot.lock().clone();
    LAST_TRAY_IS_ZH.store(
        snap.language.to_ascii_lowercase().starts_with("zh"),
        Ordering::Relaxed,
    );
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

        match selected.0 as usize {
            CMD_TOGGLE_HUD => {
                let hud_hwnd = crate::window_ctl::registered_hud_hwnd();
                if hud_hwnd != 0 {
                    let _ = AllowSetForegroundWindow(GetCurrentProcessId());
                    let cmd = if snap.is_hud_visible {
                        crate::window_ctl::HudWindowCommand::Hide
                    } else {
                        crate::window_ctl::HudWindowCommand::Show
                    };
                    crate::window_ctl::post_hud_command(hud_hwnd, cmd);
                } else {
                    ctx.shared
                        .enqueue_event(tray_primary_hud_event(snap.is_hud_visible));
                }
            }
            CMD_TOGGLE_PAUSE => ctx.shared.enqueue_event(TrayDaemonEvent::TogglePauseRecording),
            CMD_OPEN_SETTINGS => ctx.shared.enqueue_event(TrayDaemonEvent::OpenSettings),
            CMD_QUIT_APP => ctx.shared.enqueue_event(TrayDaemonEvent::QuitApp),
            _ => {}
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
            WM_APP_TRAY_CALLBACK => {
                let mouse_msg = (lparam.0 as u32) & 0xFFFF;
                match mouse_msg {
                    WM_LBUTTONUP => {
                        win32_paste::record_external_active_window();
                        let hud_hwnd = crate::window_ctl::registered_hud_hwnd();
                        if hud_hwnd != 0 {
                            let _ = AllowSetForegroundWindow(GetCurrentProcessId());
                            crate::window_ctl::post_hud_command(
                                hud_hwnd,
                                crate::window_ctl::HudWindowCommand::TrayToggle,
                            );
                        } else {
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
            WM_APP_SYNC_TRAY => {
                upsert_tray_icon(hwnd, ctx, false);
                LRESULT(0)
            }
            WM_APP_TRAY_BALLOON => {
                if let Some((title, body)) = PENDING_BALLOONS.lock().pop_front() {
                    let mut nid = build_nid(hwnd, ctx, ctx.use_guid);
                    nid.uFlags |= NIF_INFO;
                    nid.dwInfoFlags = NIIF_INFO | NIIF_NOSOUND;
                    write_utf16_fixed(&mut nid.szInfoTitle, &title);
                    write_utf16_fixed(&mut nid.szInfo, &body);
                    let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
                }
                LRESULT(0)
            }
            WM_APP_WAKE_HUD => {
                win32_paste::record_external_active_window();
                let hud_hwnd = crate::window_ctl::registered_hud_hwnd();
                if hud_hwnd != 0 {
                    let _ = AllowSetForegroundWindow(GetCurrentProcessId());
                    crate::window_ctl::post_hud_command(
                        hud_hwnd,
                        crate::window_ctl::HudWindowCommand::Show,
                    );
                } else {
                    ctx.shared.enqueue_event(TrayDaemonEvent::ShowHud);
                }
                LRESULT(0)
            }
            WM_APP_SHUTDOWN => {
                let _ = KillTimer(Some(hwnd), TIMER_ID_COPY_PULSE);
                remove_tray_icon(hwnd, ctx);
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            WM_NCDESTROY => {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                DefWindowProcW(hwnd, msg, wparam, lparam)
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
        tray_added: false,
        wm_taskbar_created,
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
        let mut done = shared.shutdown_done.0.lock();
        *done = true;
        shared.shutdown_done.1.notify_all();
        return;
    };

    shared.helper_hwnd.store(hwnd.0 as usize, Ordering::SeqCst);
    crate::window_ctl::set_tray_helper_hwnd(hwnd.0 as usize);
    upsert_tray_icon(hwnd, &mut boxed_ctx, true);

    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        crate::window_ctl::set_tray_helper_hwnd(0);
        shared.helper_hwnd.store(0, Ordering::SeqCst);
        destroy_icon_set(&mut boxed_ctx.icons);
        let mut done = shared.shutdown_done.0.lock();
        *done = true;
        shared.shutdown_done.1.notify_all();
    }
}
