use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use parking_lot::Mutex;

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
    menu_snapshot: Mutex<TrayMenuSnapshot>,
    desired_hotkey: Mutex<Option<ParsedGlobalHotkey>>,
    hotkey_registered: AtomicBool,
    stopped: AtomicBool,
    #[cfg(target_os = "windows")]
    instance_window_title: Option<String>,
    #[cfg(target_os = "windows")]
    helper_hwnd: std::sync::atomic::AtomicUsize,
}

#[cfg(target_os = "windows")]
fn instance_window_title_for_key(instance_key: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in instance_key.to_ascii_lowercase().bytes() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("QollectTrayDaemon_{hash:016x}")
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
            menu_snapshot: Mutex::new(initial_snapshot),
            desired_hotkey: Mutex::new(initial_hotkey),
            hotkey_registered: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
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
                menu_snapshot: Mutex::new(initial_snapshot),
                desired_hotkey: Mutex::new(initial_hotkey),
                hotkey_registered: AtomicBool::new(has_hk),
                stopped: AtomicBool::new(false),
                #[cfg(target_os = "windows")]
                instance_window_title: None,
                #[cfg(target_os = "windows")]
                helper_hwnd: std::sync::atomic::AtomicUsize::new(0),
            }),
        }
    }

    pub fn push_event(&self, event: TrayDaemonEvent) {
        if !self.inner.stopped.load(Ordering::SeqCst) {
            self.inner.events.lock().push_back(event);
        }
    }

    pub fn drain_events(&self) -> Vec<TrayDaemonEvent> {
        let mut q = self.inner.events.lock();
        q.drain(..).collect()
    }

    pub fn current_menu_snapshot(&self) -> TrayMenuSnapshot {
        self.inner.menu_snapshot.lock().clone()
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
        let has_hk = next_hotkey.is_some();
        *self.inner.desired_hotkey.lock() = next_hotkey;
        #[cfg(target_os = "windows")]
        {
            if self.inner.helper_hwnd.load(Ordering::SeqCst) != 0 {
                imp_win32::post_helper_command(&self.inner, imp_win32::WM_APP_REBIND_HOTKEY);
            } else {
                self.inner.hotkey_registered.store(has_hk, Ordering::SeqCst);
            }
        }
        #[cfg(not(target_os = "windows"))]
        self.inner.hotkey_registered.store(has_hk, Ordering::SeqCst);
    }

    pub fn shutdown(&self) {
        if self.inner.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        self.inner.hotkey_registered.store(false, Ordering::SeqCst);
        #[cfg(target_os = "windows")]
        imp_win32::post_helper_command(&self.inner, imp_win32::WM_APP_SHUTDOWN);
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
        AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
        DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, FindWindowW, GetCursorPos,
        GetMessageW, GetWindowLongPtrW, LoadIconW, PostMessageW, PostQuitMessage, RegisterClassW,
        RegisterWindowMessageW, SetForegroundWindow, SetWindowLongPtrW, TrackPopupMenu,
        TranslateMessage, CREATESTRUCTW, GWLP_USERDATA, HICON, IDI_APPLICATION, LR_DEFAULTCOLOR,
        MF_CHECKED, MF_SEPARATOR, MF_STRING, MSG, TPM_NONOTIFY, TPM_RETURNCMD,
        TPM_RIGHTBUTTON, WINDOW_STYLE, WM_APP, WM_CONTEXTMENU, WM_DESTROY, WM_HOTKEY, WM_LBUTTONUP,
        WM_NCCREATE, WM_NULL, WM_RBUTTONUP, WNDCLASSW, WS_EX_TOOLWINDOW,
    };

    use super::{
        build_tray_menu_labels, build_tray_tooltip, SharedDaemonState, TrayDaemonEvent,
    };
    use crate::win32_paste;

    pub const WM_APP_TRAY_CALLBACK: u32 = WM_APP + 1;
    pub const WM_APP_REBIND_HOTKEY: u32 = WM_APP + 2;
    pub const WM_APP_SYNC_TRAY: u32 = WM_APP + 3;
    pub const WM_APP_SHUTDOWN: u32 = WM_APP + 4;
    pub const WM_APP_WAKE_HUD: u32 = WM_APP + 5;

    pub fn wake_existing_window(window_title: &str) -> bool {
        let class_wide = encode_wide_null("QollectGpuiTrayDaemonClass");
        let title_wide = encode_wide_null(window_title);
        unsafe {
            match FindWindowW(PCWSTR(class_wide.as_ptr()), PCWSTR(title_wide.as_ptr())) {
                Ok(hwnd) if !hwnd.is_invalid() => {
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
            let name = encode_wide_null("QollectGpuiTrayHotkeyDaemon");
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

    fn apply_hotkey_binding(hwnd: HWND, ctx: &mut DaemonThreadContext) {
        unsafe {
            if ctx.hotkey_active {
                let _ = UnregisterHotKey(Some(hwnd), HOTKEY_ID_TOGGLE_HUD);
                ctx.hotkey_active = false;
            }
            let desired = ctx.shared.desired_hotkey.lock().clone();
            if let Some(hk) = desired {
                match RegisterHotKey(
                    Some(hwnd),
                    HOTKEY_ID_TOGGLE_HUD,
                    HOT_KEY_MODIFIERS(hk.win32_modifiers),
                    hk.win32_vk,
                ) {
                    Ok(()) => {
                        ctx.hotkey_active = true;
                    }
                    Err(err) => {
                        eprintln!(
                            "[qollect-gpui] Failed to register global hotkey '{}': {err}",
                            hk.display_label
                        );
                    }
                }
            }
            ctx.shared
                .hotkey_registered
                .store(ctx.hotkey_active, Ordering::SeqCst);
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
                CMD_TOGGLE_HUD => Some(TrayDaemonEvent::ToggleHud),
                CMD_TOGGLE_DENSITY => Some(TrayDaemonEvent::ToggleDensity),
                CMD_TOGGLE_PAUSE => Some(TrayDaemonEvent::TogglePauseRecording),
                CMD_OPEN_SETTINGS => Some(TrayDaemonEvent::OpenSettings),
                CMD_LOCK_APP if snap.can_lock => Some(TrayDaemonEvent::LockApp),
                CMD_QUIT_APP => Some(TrayDaemonEvent::QuitApp),
                _ => None,
            };
            if let Some(ev) = event {
                ctx.shared.events.lock().push_back(ev);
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
                    // Capture external foreground window synchronously before HUD takes focus!
                    win32_paste::record_external_active_window();
                    ctx.shared.events.lock().push_back(TrayDaemonEvent::ToggleHud);
                    LRESULT(0)
                }
                WM_APP_TRAY_CALLBACK => {
                    let mouse_msg = (lparam.0 as u32) & 0xFFFF;
                    match mouse_msg {
                        WM_LBUTTONUP => {
                            win32_paste::record_external_active_window();
                            ctx.shared.events.lock().push_back(TrayDaemonEvent::ToggleHud);
                        }
                        WM_RBUTTONUP | WM_CONTEXTMENU => {
                            show_native_context_menu(hwnd, ctx);
                        }
                        _ => {}
                    }
                    LRESULT(0)
                }
                WM_APP_REBIND_HOTKEY => {
                    apply_hotkey_binding(hwnd, ctx);
                    LRESULT(0)
                }
                WM_APP_SYNC_TRAY => {
                    upsert_tray_icon(hwnd, ctx, false);
                    LRESULT(0)
                }
                WM_APP_WAKE_HUD => {
                    win32_paste::record_external_active_window();
                    ctx.shared.events.lock().push_back(TrayDaemonEvent::ShowHud);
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
            tray_added: false,
            wm_taskbar_created,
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
        apply_hotkey_binding(hwnd, &mut boxed_ctx);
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
        }
    }
}
