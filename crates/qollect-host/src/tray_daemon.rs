use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
#[cfg(target_os = "windows")]
use std::time::{Duration, Instant};

#[cfg(target_os = "windows")]
use parking_lot::Condvar;
use parking_lot::Mutex;
use tokio::sync::Notify;

use crate::hotkey::ParsedGlobalHotkey;

/// System-level events emitted by the global hotkey listener & system tray daemon,
/// consumed on GPUI's foreground UI thread so Win32 window mutations never cross thread boundaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayDaemonEvent {
    ToggleHud,
    ShowHud,
    HideHud,
    ToggleDensity,
    TogglePauseRecording,
    OpenSettings,
    LockApp,
    QuitApp,
}

/// Current application state projected into the system tray tooltip, icon, and context menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayMenuSnapshot {
    pub language: String,
    pub hotkey_label: Option<String>,
    pub is_hud_visible: bool,
    pub is_paused: bool,
    pub is_mini_density: bool,
    pub can_lock: bool,
}

impl Default for TrayMenuSnapshot {
    fn default() -> Self {
        Self {
            language: "zh-CN".to_string(),
            hotkey_label: Some("Alt+X".to_string()),
            is_hud_visible: false,
            is_paused: false,
            is_mini_density: false,
            can_lock: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayMenuLabels {
    pub toggle_hud: String,
    pub toggle_density: String,
    pub toggle_pause: String,
    pub open_settings: String,
    pub lock_app: String,
    pub quit_app: String,
}

pub fn build_tray_tooltip(state: &TrayMenuSnapshot) -> String {
    let is_zh = state.language.to_ascii_lowercase().starts_with("zh");
    let mut tip = if state.is_paused {
        if is_zh {
            "Qollect (记录已暂停)".to_string()
        } else {
            "Qollect (Recording Paused)".to_string()
        }
    } else {
        "Qollect".to_string()
    };

    if let Some(ref hk) = state.hotkey_label {
        if !hk.is_empty() {
            tip.push_str(&format!(" · {hk}"));
        }
    }
    tip
}

pub fn build_tray_menu_labels(state: &TrayMenuSnapshot) -> TrayMenuLabels {
    let is_zh = state.language.to_ascii_lowercase().starts_with("zh");

    let base_toggle = match (is_zh, state.is_hud_visible) {
        (true, true) => "隐藏主面板",
        (true, false) => "显示主面板",
        (false, true) => "Hide Panel",
        (false, false) => "Show Panel",
    };
    let toggle_hud = match &state.hotkey_label {
        Some(hk) if !hk.is_empty() => format!("{base_toggle}\t{hk}"),
        _ => base_toggle.to_string(),
    };

    let toggle_density = match (is_zh, state.is_mini_density) {
        (true, true) => "切换双栏预览视图".to_string(),
        (true, false) => "切换极简悬浮视图".to_string(),
        (false, true) => "Switch to Split Preview".to_string(),
        (false, false) => "Switch to Mini HUD".to_string(),
    };

    let toggle_pause = match (is_zh, state.is_paused) {
        (true, true) => "继续剪贴板记录".to_string(),
        (true, false) => "暂停剪贴板记录".to_string(),
        (false, true) => "Resume Recording".to_string(),
        (false, false) => "Pause Recording".to_string(),
    };

    let open_settings = if is_zh {
        "设置...".to_string()
    } else {
        "Settings...".to_string()
    };

    let lock_app = if is_zh {
        "立即锁定".to_string()
    } else {
        "Lock App".to_string()
    };

    let quit_app = if is_zh {
        "退出 Qollect".to_string()
    } else {
        "Quit Qollect".to_string()
    };

    TrayMenuLabels {
        toggle_hud,
        toggle_density,
        toggle_pause,
        open_settings,
        lock_app,
        quit_app,
    }
}

struct SharedDaemonState {
    events: Mutex<VecDeque<TrayDaemonEvent>>,
    event_notify: Arc<Notify>,
    menu_snapshot: Mutex<TrayMenuSnapshot>,
    desired_hotkey: Mutex<Option<ParsedGlobalHotkey>>,
    hotkey_registered: AtomicBool,
    stopped: AtomicBool,
    #[cfg(target_os = "windows")]
    rebind_reply: (Mutex<Option<Result<(), String>>>, Condvar),
    #[cfg(target_os = "windows")]
    shutdown_done: (Mutex<bool>, Condvar),
    #[cfg(target_os = "windows")]
    instance_window_title: Option<String>,
    #[cfg(target_os = "windows")]
    helper_hwnd: std::sync::atomic::AtomicUsize,
}

impl SharedDaemonState {
    fn enqueue_event(&self, event: TrayDaemonEvent) {
        if !self.stopped.load(Ordering::SeqCst) {
            self.events.lock().push_back(event);
            self.event_notify.notify_one();
        }
    }
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn instance_window_title_for_key(instance_key: &str) -> String {
    let hash = crate::window_ctl::normalized_instance_hash(instance_key);
    format!("QollectTrayDaemon_{hash:016x}")
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn tray_primary_hud_event(is_hud_visible: bool) -> TrayDaemonEvent {
    if is_hud_visible {
        TrayDaemonEvent::HideHud
    } else {
        TrayDaemonEvent::ShowHud
    }
}

/// Wake an already-running Qollect instance scoped by `instance_key` so a second launch
/// pops up the existing HUD instead of silently exiting.
#[cfg(target_os = "windows")]
pub fn wake_existing_instance(instance_key: &str) -> bool {
    imp_win32::wake_existing_window(&instance_window_title_for_key(instance_key))
}

#[cfg(not(target_os = "windows"))]
pub fn wake_existing_instance(_instance_key: &str) -> bool {
    false
}

/// Thread-safe handle to the background Win32 `RegisterHotKey` + `Shell_NotifyIconW` daemon
/// (and deterministic in-memory harness on non-Windows / headless GPUI tests).
#[derive(Clone)]
pub struct TrayDaemonHandle {
    inner: Arc<SharedDaemonState>,
}

impl TrayDaemonHandle {
    /// Spawn the OS global hotkey + system tray resident daemon thread.
    pub fn spawn(
        initial_hotkey: Option<ParsedGlobalHotkey>,
        initial_snapshot: TrayMenuSnapshot,
    ) -> Self {
        Self::spawn_with_instance_key(initial_hotkey, initial_snapshot, None)
    }

    pub fn spawn_with_instance_key(
        initial_hotkey: Option<ParsedGlobalHotkey>,
        initial_snapshot: TrayMenuSnapshot,
        instance_key: Option<&str>,
    ) -> Self {
        let _ = instance_key;
        let inner = Arc::new(SharedDaemonState {
            events: Mutex::new(VecDeque::with_capacity(16)),
            event_notify: Arc::new(Notify::new()),
            menu_snapshot: Mutex::new(initial_snapshot),
            desired_hotkey: Mutex::new(initial_hotkey),
            hotkey_registered: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            #[cfg(target_os = "windows")]
            rebind_reply: (Mutex::new(None), Condvar::new()),
            #[cfg(target_os = "windows")]
            shutdown_done: (Mutex::new(false), Condvar::new()),
            #[cfg(target_os = "windows")]
            instance_window_title: instance_key.map(instance_window_title_for_key),
            #[cfg(target_os = "windows")]
            helper_hwnd: std::sync::atomic::AtomicUsize::new(0),
        });

        #[cfg(target_os = "windows")]
        imp_win32::spawn_win32_daemon_thread(Arc::clone(&inner));

        #[cfg(not(target_os = "windows"))]
        if inner.desired_hotkey.lock().is_some() {
            inner.hotkey_registered.store(true, Ordering::SeqCst);
        }

        Self { inner }
    }

    /// Create an isolated in-memory daemon handle for deterministic `#[gpui_kit::test]` tests.
    pub fn headless_for_test(
        initial_hotkey: Option<ParsedGlobalHotkey>,
        initial_snapshot: TrayMenuSnapshot,
    ) -> Self {
        let has_hk = initial_hotkey.is_some();
        Self {
            inner: Arc::new(SharedDaemonState {
                events: Mutex::new(VecDeque::with_capacity(16)),
                event_notify: Arc::new(Notify::new()),
                menu_snapshot: Mutex::new(initial_snapshot),
                desired_hotkey: Mutex::new(initial_hotkey),
                hotkey_registered: AtomicBool::new(has_hk),
                stopped: AtomicBool::new(false),
                #[cfg(target_os = "windows")]
                rebind_reply: (Mutex::new(None), Condvar::new()),
                #[cfg(target_os = "windows")]
                shutdown_done: (Mutex::new(true), Condvar::new()),
                #[cfg(target_os = "windows")]
                instance_window_title: None,
                #[cfg(target_os = "windows")]
                helper_hwnd: std::sync::atomic::AtomicUsize::new(0),
            }),
        }
    }

    pub fn push_event(&self, event: TrayDaemonEvent) {
        self.inner.enqueue_event(event);
    }

    pub fn event_notifier(&self) -> Arc<Notify> {
        Arc::clone(&self.inner.event_notify)
    }

    pub fn wake_coordinator(&self) {
        self.inner.event_notify.notify_one();
    }

    pub fn drain_events(&self) -> Vec<TrayDaemonEvent> {
        let mut q = self.inner.events.lock();
        q.drain(..).collect()
    }

    pub fn current_menu_snapshot(&self) -> TrayMenuSnapshot {
        self.inner.menu_snapshot.lock().clone()
    }

    pub fn current_hotkey(&self) -> Option<ParsedGlobalHotkey> {
        self.inner.desired_hotkey.lock().clone()
    }

    pub fn current_hotkey_label(&self) -> Option<String> {
        self.inner
            .desired_hotkey
            .lock()
            .as_ref()
            .map(|hk| hk.display_label.clone())
    }

    pub fn is_hotkey_registered(&self) -> bool {
        self.inner.hotkey_registered.load(Ordering::SeqCst)
    }

    pub fn is_stopped(&self) -> bool {
        self.inner.stopped.load(Ordering::SeqCst)
    }

    pub fn sync_tray_state(&self, snapshot: TrayMenuSnapshot) {
        *self.inner.menu_snapshot.lock() = snapshot;
        #[cfg(target_os = "windows")]
        imp_win32::post_helper_command(&self.inner, imp_win32::WM_APP_SYNC_TRAY);
    }

    pub fn rebind_hotkey(&self, next_hotkey: Option<ParsedGlobalHotkey>) {
        let _ = self.rebind_hotkey_sync(next_hotkey);
    }

    /// Synchronously apply a new global hotkey on the Win32 daemon thread, rolling back to the
    /// previous registered hotkey and returning `Err` if `RegisterHotKey` fails due to OS conflict.
    pub fn rebind_hotkey_sync(
        &self,
        next_hotkey: Option<ParsedGlobalHotkey>,
    ) -> Result<(), String> {
        let has_hk = next_hotkey.is_some();
        #[cfg(target_os = "windows")]
        {
            if self.inner.helper_hwnd.load(Ordering::SeqCst) != 0 {
                let mut reply = self.inner.rebind_reply.0.lock();
                *reply = None;
                *self.inner.desired_hotkey.lock() = next_hotkey;
                imp_win32::post_helper_command(&self.inner, imp_win32::WM_APP_REBIND_HOTKEY);
                let deadline = Instant::now() + Duration::from_millis(600);
                while reply.is_none() {
                    if self
                        .inner
                        .rebind_reply
                        .1
                        .wait_until(&mut reply, deadline)
                        .timed_out()
                    {
                        break;
                    }
                }
                let result = reply.take().unwrap_or_else(|| {
                    Err("快捷键应用超时，请关闭托盘菜单后重试".to_string())
                });
                self.inner.event_notify.notify_one();
                return result;
            }
        }
        *self.inner.desired_hotkey.lock() = next_hotkey;
        self.inner.hotkey_registered.store(has_hk, Ordering::SeqCst);
        self.inner.event_notify.notify_one();
        Ok(())
    }

    pub fn shutdown(&self) {
        if self.inner.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        self.inner.hotkey_registered.store(false, Ordering::SeqCst);
        self.inner.event_notify.notify_waiters();
        #[cfg(target_os = "windows")]
        {
            if self.inner.helper_hwnd.load(Ordering::SeqCst) != 0 {
                imp_win32::post_helper_command(&self.inner, imp_win32::WM_APP_SHUTDOWN);
                let mut done = self.inner.shutdown_done.0.lock();
                if !*done {
                    let _ = self
                        .inner
                        .shutdown_done
                        .1
                        .wait_for(&mut done, Duration::from_millis(500));
                }
            }
        }
    }
}

#[cfg(target_os = "windows")]
mod imp_win32 {
    use std::mem::size_of;
    use std::sync::atomic::Ordering;
    use std::sync::{Arc, OnceLock};

    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS,
    };
    use windows::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
        NOTIFYICONDATAW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu,
        CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW,
        FindWindowW, GetCursorPos, GetMessageW, GetWindowLongPtrW, GetWindowThreadProcessId,
        LoadIconW, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW,
        SetForegroundWindow, SetWindowLongPtrW, TrackPopupMenu, TranslateMessage, CREATESTRUCTW,
        GWLP_USERDATA, HICON, IDI_APPLICATION, LR_DEFAULTCOLOR, MF_CHECKED, MF_SEPARATOR,
        MF_STRING, MSG, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WINDOW_STYLE, WM_APP,
        WM_CONTEXTMENU, WM_DESTROY, WM_HOTKEY, WM_LBUTTONUP, WM_NCCREATE, WM_NULL, WM_RBUTTONUP,
        WNDCLASSW, WS_EX_TOOLWINDOW,
    };

    use super::{
        build_tray_menu_labels, build_tray_tooltip, tray_primary_hud_event, SharedDaemonState,
        TrayDaemonEvent,
    };
    use crate::win32_paste;

    pub const WM_APP_TRAY_CALLBACK: u32 = WM_APP + 1;
    pub const WM_APP_REBIND_HOTKEY: u32 = WM_APP + 2;
    pub const WM_APP_SYNC_TRAY: u32 = WM_APP + 3;
    pub const WM_APP_SHUTDOWN: u32 = WM_APP + 4;
    pub const WM_APP_WAKE_HUD: u32 = WM_APP + 5;

    const DAEMON_WINDOW_CLASS: &str = "QollectGpuiTrayHotkeyDaemon";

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

    const HOTKEY_ID_TOGGLE_HUD: i32 = 0x514C_0001;
    const TRAY_ICON_UID: u32 = 1;

    const CMD_TOGGLE_HUD: usize = 1001;
    const CMD_TOGGLE_DENSITY: usize = 1002;
    const CMD_TOGGLE_PAUSE: usize = 1003;
    const CMD_LOCK_APP: usize = 1004;
    const CMD_QUIT_APP: usize = 1005;
    const CMD_OPEN_SETTINGS: usize = 1006;

    const ACTIVE_PNG_BYTES: &[u8] = include_bytes!("../../../src-tauri/icons/32x32.png");
    const PAUSED_PNG_BYTES: &[u8] =
        include_bytes!("../../../src-tauri/icons/icon-disconnected-32.png");

    struct DaemonThreadContext {
        shared: Arc<SharedDaemonState>,
        icon_active: HICON,
        icon_paused: HICON,
        hotkey_active: bool,
        active_hotkey: Option<crate::hotkey::ParsedGlobalHotkey>,
        tray_added: bool,
        wm_taskbar_created: u32,
        last_tray_lbutton_up: Option<std::time::Instant>,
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

    fn decode_png_hicon(png_bytes: &[u8]) -> HICON {
        unsafe {
            CreateIconFromResourceEx(png_bytes, true, 0x0003_0000, 32, 32, LR_DEFAULTCOLOR)
                .or_else(|_| LoadIconW(None, IDI_APPLICATION))
                .unwrap_or_default()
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
                        // Roll back to previous active hotkey so the user is never left without one.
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
                        Err(format!(
                            "快捷键 {} 已被其他程序占用，已保留原设置",
                            hk.display_label
                        ))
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

    fn build_nid(hwnd: HWND, ctx: &DaemonThreadContext) -> NOTIFYICONDATAW {
        let snap = ctx.shared.menu_snapshot.lock().clone();
        let tooltip = build_tray_tooltip(&snap);
        let mut nid = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_ICON_UID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_APP_TRAY_CALLBACK,
            hIcon: if snap.is_paused {
                ctx.icon_paused
            } else {
                ctx.icon_active
            },
            ..Default::default()
        };
        write_utf16_fixed(&mut nid.szTip, &tooltip);
        nid
    }

    fn upsert_tray_icon(hwnd: HWND, ctx: &mut DaemonThreadContext, force_add: bool) {
        let nid = build_nid(hwnd, ctx);
        unsafe {
            if force_add || !ctx.tray_added {
                ctx.tray_added = Shell_NotifyIconW(NIM_ADD, &nid).as_bool();
            } else if !Shell_NotifyIconW(NIM_MODIFY, &nid).as_bool() {
                ctx.tray_added = Shell_NotifyIconW(NIM_ADD, &nid).as_bool();
            }
        }
    }

    fn remove_tray_icon(hwnd: HWND, ctx: &mut DaemonThreadContext) {
        if ctx.tray_added {
            let nid = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: TRAY_ICON_UID,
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
            let w_density = encode_wide_null(&labels.toggle_density);
            let w_pause = encode_wide_null(&labels.toggle_pause);
            let w_settings = encode_wide_null(&labels.open_settings);
            let w_quit = encode_wide_null(&labels.quit_app);

            let _ = AppendMenuW(menu, MF_STRING, CMD_TOGGLE_HUD, PCWSTR(w_toggle.as_ptr()));
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                CMD_TOGGLE_DENSITY,
                PCWSTR(w_density.as_ptr()),
            );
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

            // Required by Win32 notification icon contract (KB135788) so clicking outside dismisses the popup.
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

            let cmd = selected.0 as usize;
            let event = match cmd {
                CMD_TOGGLE_HUD => Some(tray_primary_hud_event(snap.is_hud_visible)),
                CMD_TOGGLE_DENSITY => Some(TrayDaemonEvent::ToggleDensity),
                CMD_TOGGLE_PAUSE => Some(TrayDaemonEvent::TogglePauseRecording),
                CMD_OPEN_SETTINGS => Some(TrayDaemonEvent::OpenSettings),
                CMD_LOCK_APP if snap.can_lock => Some(TrayDaemonEvent::LockApp),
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
                // Explorer restarted: re-register tray icon automatically.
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
                    crate::window_ctl::arm_hotkey_suppression(vk);
                    let hud_hwnd = crate::window_ctl::registered_hud_hwnd();
                    if hud_hwnd != 0 && crate::window_ctl::is_win32_hwnd_foreground(hud_hwnd) {
                        // 0ms immediate hide only when HUD actually owns foreground focus;
                        // if covered by another window, bring it to foreground instead of hiding.
                        crate::window_ctl::hide_win32_hwnd(hud_hwnd, false);
                        ctx.shared.enqueue_event(TrayDaemonEvent::HideHud);
                    } else {
                        // Capture external foreground window synchronously before HUD takes focus!
                        win32_paste::record_external_active_window();
                        ctx.shared.enqueue_event(TrayDaemonEvent::ShowHud);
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
                                .map(|prev| now.duration_since(prev) < std::time::Duration::from_millis(350))
                                .unwrap_or(false);
                            ctx.last_tray_lbutton_up = Some(now);
                            if !is_rapid_double {
                                win32_paste::record_external_active_window();
                                ctx.shared.enqueue_event(TrayDaemonEvent::ToggleHud);
                            }
                        }
                        WM_RBUTTONUP | WM_CONTEXTMENU => {
                            show_native_context_menu(hwnd, ctx);
                        }
                        _ => {}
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
        let wm_taskbar_created =
            unsafe { RegisterWindowMessageW(PCWSTR(taskbar_msg_name.as_ptr())) };

        let mut boxed_ctx = Box::new(DaemonThreadContext {
            shared: Arc::clone(&shared),
            icon_active: decode_png_hicon(ACTIVE_PNG_BYTES),
            icon_paused: decode_png_hicon(PAUSED_PNG_BYTES),
            hotkey_active: false,
            active_hotkey: None,
            tray_added: false,
            wm_taskbar_created,
            last_tray_lbutton_up: None,
        });

        let title_wide = shared
            .instance_window_title
            .as_deref()
            .map(encode_wide_null);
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
            if !boxed_ctx.icon_active.is_invalid() {
                let _ = DestroyIcon(boxed_ctx.icon_active);
            }
            if !boxed_ctx.icon_paused.is_invalid() {
                let _ = DestroyIcon(boxed_ctx.icon_paused);
            }
            let mut done = shared.shutdown_done.0.lock();
            *done = true;
            shared.shutdown_done.1.notify_all();
        }
    }
}
