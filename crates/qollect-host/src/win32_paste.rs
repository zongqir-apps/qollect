use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::LazyLock;

use parking_lot::Mutex;

pub const MAX_EXTERNAL_WINDOW_MRU: usize = 8;
pub const MAX_FG_WAIT_MS: u64 = 180;
pub const MAX_MODIFIER_WAIT_MS: u64 = 450;
pub const PASTE_CHORD_HOLD_MS: u64 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackedExternalWindow {
    pub hwnd: usize,
    pub focus_hwnd: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteShortcut {
    CtrlV,
    CtrlShiftV,
    ShiftInsert,
}

impl PasteShortcut {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::CtrlV => "ctrl+v",
            Self::CtrlShiftV => "ctrl+shift+v",
            Self::ShiftInsert => "shift+insert",
        }
    }
}

struct AutoPasteState {
    last_external_hwnd: AtomicUsize,
    prepared_target: AtomicUsize,
    generation: AtomicU64,
    mru: Mutex<Vec<TrackedExternalWindow>>,
}

impl AutoPasteState {
    fn new() -> Self {
        Self {
            last_external_hwnd: AtomicUsize::new(0),
            prepared_target: AtomicUsize::new(0),
            generation: AtomicU64::new(0),
            mru: Mutex::new(Vec::with_capacity(MAX_EXTERNAL_WINDOW_MRU)),
        }
    }

    fn next_generation(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::SeqCst).wrapping_add(1)
    }

    fn is_generation_current(&self, generation: u64) -> bool {
        self.generation.load(Ordering::SeqCst) == generation
    }

    fn last_external_hwnd(&self) -> usize {
        self.last_external_hwnd.load(Ordering::SeqCst)
    }

    #[cfg(target_os = "windows")]
    fn record_target(&self, hwnd: usize, focus_hwnd: usize) {
        self.last_external_hwnd.store(hwnd, Ordering::SeqCst);
        let mut mru = self.mru.lock();
        push_mru_entry(&mut mru, TrackedExternalWindow { hwnd, focus_hwnd });
    }

    #[cfg(target_os = "windows")]
    fn mru_snapshot(&self) -> Vec<TrackedExternalWindow> {
        self.mru.lock().clone()
    }

    #[cfg(target_os = "windows")]
    fn set_prepared_target(&self, hwnd: usize) {
        self.prepared_target.store(hwnd, Ordering::SeqCst);
    }

    #[cfg(target_os = "windows")]
    fn take_prepared_target(&self) -> usize {
        self.prepared_target.swap(0, Ordering::SeqCst)
    }
}

/// Lock-free lifecycle coordinator for the background Win32 foreground `SetWinEventHook` thread.
#[cfg_attr(all(not(target_os = "windows"), not(test)), allow(dead_code))]
pub(crate) struct ForegroundHookControl {
    tid: AtomicU32,
    active: AtomicBool,
    stop_requested: AtomicBool,
}

#[cfg_attr(all(not(target_os = "windows"), not(test)), allow(dead_code))]
impl ForegroundHookControl {
    pub(crate) const fn new() -> Self {
        Self {
            tid: AtomicU32::new(0),
            active: AtomicBool::new(false),
            stop_requested: AtomicBool::new(false),
        }
    }

    pub(crate) fn try_claim_start(&self) -> bool {
        if self
            .active
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return false;
        }
        self.stop_requested.store(false, Ordering::SeqCst);
        true
    }

    /// Publish worker thread ID; returns `false` and resets flags if stop was already requested.
    pub(crate) fn publish_tid_or_abort(&self, tid: u32) -> bool {
        self.tid.store(tid, Ordering::SeqCst);
        if self.stop_requested.load(Ordering::SeqCst) {
            self.mark_exited();
            return false;
        }
        true
    }

    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub(crate) fn is_stop_requested(&self) -> bool {
        self.stop_requested.load(Ordering::SeqCst)
    }

    pub(crate) fn request_stop(&self) -> u32 {
        self.stop_requested.store(true, Ordering::SeqCst);
        self.tid.swap(0, Ordering::SeqCst)
    }

    pub(crate) fn mark_exited(&self) {
        self.tid.store(0, Ordering::SeqCst);
        self.active.store(false, Ordering::SeqCst);
    }
}

static AUTO_PASTE_STATE: LazyLock<AutoPasteState> = LazyLock::new(AutoPasteState::new);
#[cfg(target_os = "windows")]
static FOREGROUND_HOOK: ForegroundHookControl = ForegroundHookControl::new();

/// Advance the global auto-paste generation counter so superseded worker threads abort cleanly.
pub(crate) fn next_auto_paste_generation() -> u64 {
    AUTO_PASTE_STATE.next_generation()
}

pub(crate) fn is_auto_paste_generation_current(generation: u64) -> bool {
    AUTO_PASTE_STATE.is_generation_current(generation)
}

/// Keep waiting until the post-foreground settle margin elapses, or until all physical
/// modifier keys are released (capped at `max_modifier_wait_ms`).
pub fn should_continue_paste_wait(
    elapsed_ms: u64,
    post_fg_settle_ms: u64,
    any_modifier_held: bool,
    max_modifier_wait_ms: u64,
) -> bool {
    if elapsed_ms < post_fg_settle_ms {
        return true;
    }
    any_modifier_held && elapsed_ms < max_modifier_wait_ms
}

pub fn push_mru_entry(mru: &mut Vec<TrackedExternalWindow>, mut entry: TrackedExternalWindow) {
    if let Some(pos) = mru.iter().position(|existing| existing.hwnd == entry.hwnd) {
        let prev = mru.remove(pos);
        if entry.focus_hwnd == 0 && prev.focus_hwnd != 0 {
            entry.focus_hwnd = prev.focus_hwnd;
        }
    }
    mru.insert(0, entry);
    if mru.len() > MAX_EXTERNAL_WINDOW_MRU {
        mru.truncate(MAX_EXTERNAL_WINDOW_MRU);
    }
}

pub fn is_ignored_shell_class(class_name: &str) -> bool {
    matches!(
        class_name,
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "NotifyIconOverflowWindow"
            | "TopLevelWindowForOverflowXamlIsland"
            | "Windows.UI.Core.CoreWindow"
            | "XamlExplorerHostIslandWindow"
            | "Xaml_WindowedPopupClass"
            | "MultitaskingViewFrame"
            | "TaskSwitcherWnd"
            | "TaskSwitcherOverlayWnd"
            | "ForegroundStaging"
            | "#32768"
            | "MSCTFIME UI"
            | "IME"
    )
}

/// Select settle delay (ms) and paste keystroke chord tailored to the target executable
/// (terminals, RDP/VDI bastion clients, Chromium/Electron apps, or native Win32 controls).
pub fn compute_paste_strategy(exe_name: Option<&str>) -> (u64, PasteShortcut) {
    let lower = exe_name
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();

    const RDP_VDI_EXES: &[&str] = &[
        "mstsc.exe", "vmware-view.exe", "omnissa-view.exe", "vmware.exe",
        "vmware-vmx.exe", "virtualboxvm.exe", "vmconnect.exe", "wfica32.exe",
        "cdviewer.exe", "hdpclient.exe", "cloudclient.exe", "workspaceclient.exe",
        "adesk.exe", "sangforclient.exe", "sangforvdi.exe", "wuying.exe",
        "aliyun_wuying.exe", "teamviewer.exe", "anydesk.exe", "vncviewer.exe",
        "rustdesk.exe", "todesk.exe", "sunloginclient.exe", "parsec.exe",
        "moonlight.exe",
    ];
    if RDP_VDI_EXES.contains(&lower.as_str()) {
        return (120, PasteShortcut::CtrlV);
    }

    const SHIFT_INSERT_TERMINALS: &[&str] = &[
        "putty.exe", "superputty.exe", "mintty.exe",
        "xshell.exe", "mobaxterm.exe", "securecrt.exe",
    ];
    if SHIFT_INSERT_TERMINALS.contains(&lower.as_str()) {
        return (35, PasteShortcut::ShiftInsert);
    }

    const CTRL_SHIFT_V_TERMINALS: &[&str] = &[
        "windowsterminal.exe", "alacritty.exe", "wezterm-gui.exe", "kitty.exe",
        "tabby.exe", "hyper.exe", "warp.exe", "rio.exe",
        "ghostty.exe", "electerm.exe", "windterm.exe", "finalshell.exe",
    ];
    if CTRL_SHIFT_V_TERMINALS.contains(&lower.as_str()) {
        return (35, PasteShortcut::CtrlShiftV);
    }

    const HEAVY_RENDERER_EXES: &[&str] = &[
        "chrome.exe", "msedge.exe", "brave.exe", "firefox.exe",
        "code.exe", "cursor.exe", "windsurf.exe", "feishu.exe",
        "lark.exe", "dingtalk.exe", "wxwork.exe", "wechat.exe",
        "weixin.exe", "slack.exe", "discord.exe", "notion.exe",
        "obsidian.exe", "teams.exe", "ms-teams.exe", "winword.exe",
        "excel.exe", "powerpnt.exe", "idea64.exe", "clion64.exe",
        "rustrover64.exe", "pycharm64.exe", "webstorm64.exe", "goland64.exe",
        "datagrip64.exe", "rider64.exe", "phpstorm64.exe", "qq.exe",
        "wps.exe", "et.exe", "wpp.exe", "zed.exe",
        "trae.exe", "typora.exe",
    ];
    if HEAVY_RENDERER_EXES.contains(&lower.as_str()) {
        return (45, PasteShortcut::CtrlV);
    }

    (25, PasteShortcut::CtrlV)
}

pub fn get_last_external_active_window() -> usize {
    AUTO_PASTE_STATE.last_external_hwnd()
}

pub fn record_external_active_window() {
    #[cfg(target_os = "windows")]
    imp_win32::record_foreground();
}

pub fn start_external_window_tracker() {
    #[cfg(target_os = "windows")]
    imp_win32::start_foreground_hook();
}

pub fn stop_external_window_tracker() {
    #[cfg(target_os = "windows")]
    imp_win32::stop_foreground_hook();
}

pub fn prepare_foreground_auto_paste() {
    #[cfg(target_os = "windows")]
    imp_win32::prepare_foreground_handoff();
    #[cfg(not(target_os = "windows"))]
    {
        let _ = &AUTO_PASTE_STATE.prepared_target;
    }
}

pub fn spawn_foreground_auto_paste() {
    let generation = next_auto_paste_generation();
    #[cfg(target_os = "windows")]
    {
        let prepared = AUTO_PASTE_STATE.take_prepared_target();
        let _ = std::thread::Builder::new()
            .name("qollect-auto-paste".to_string())
            .spawn(move || imp_win32::restore_focus_and_inject_paste_sync(prepared, generation));
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (
            generation,
            is_auto_paste_generation_current(generation),
            &AUTO_PASTE_STATE.mru,
            push_mru_entry as fn(&mut Vec<TrackedExternalWindow>, TrackedExternalWindow),
        );
    }
}

#[cfg(target_os = "windows")]
mod imp_win32 {
    use std::mem::size_of;
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows::Win32::System::Threading::{
        AttachThreadInput, GetCurrentProcessId, GetCurrentThreadId, OpenProcess,
        QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS,
        KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, VIRTUAL_KEY, VK_CONTROL,
        VK_INSERT, VK_LCONTROL, VK_LSHIFT, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT, VK_V,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, DispatchMessageW, GetAncestor, GetClassNameW,
        GetForegroundWindow, GetGUIThreadInfo, GetMessageW, GetWindowLongPtrW, GetWindowRect,
        GetWindowThreadProcessId, IsChild, IsIconic, IsWindow, IsWindowVisible, PeekMessageW,
        PostThreadMessageW, SetForegroundWindow, ShowWindow, TranslateMessage,
        EVENT_SYSTEM_FOREGROUND, GA_ROOT, GWL_EXSTYLE, GUITHREADINFO, MSG, PM_NOREMOVE,
        SW_RESTORE, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_QUIT, WS_EX_TOOLWINDOW,
    };

    use super::{
        compute_paste_strategy, is_auto_paste_generation_current, is_ignored_shell_class,
        should_continue_paste_wait, PasteShortcut, TrackedExternalWindow, AUTO_PASTE_STATE,
        FOREGROUND_HOOK, MAX_FG_WAIT_MS, MAX_MODIFIER_WAIT_MS, PASTE_CHORD_HOLD_MS,
    };

    fn is_valid_external_target(hwnd: HWND) -> bool {
        unsafe {
            if hwnd.is_invalid() || !IsWindow(Some(hwnd)).as_bool() || !IsWindowVisible(hwnd).as_bool() {
                return false;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == 0 || pid == GetCurrentProcessId() {
                return false;
            }
            let mut cloaked: u32 = 0;
            if DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                (&mut cloaked as *mut u32).cast(),
                size_of::<u32>() as u32,
            )
            .is_ok()
                && cloaked != 0
            {
                return false;
            }
            let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
                return false;
            }
            if !IsIconic(hwnd).as_bool() {
                let mut rect = RECT::default();
                if GetWindowRect(hwnd, &mut rect).is_ok()
                    && (rect.right <= rect.left || rect.bottom <= rect.top)
                {
                    return false;
                }
            }
            let mut class_buf = [0u16; 64];
            let len = GetClassNameW(hwnd, &mut class_buf);
            if len > 0 {
                let name = String::from_utf16_lossy(&class_buf[..len as usize]);
                if is_ignored_shell_class(&name) {
                    return false;
                }
            }
            true
        }
    }

    fn capture_child_focus_hwnd(root_hwnd: HWND) -> usize {
        unsafe {
            let tid = GetWindowThreadProcessId(root_hwnd, None);
            if tid == 0 {
                return 0;
            }
            let mut gui = GUITHREADINFO {
                cbSize: size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            if GetGUIThreadInfo(tid, &mut gui).is_ok()
                && !gui.hwndFocus.is_invalid()
                && gui.hwndFocus != root_hwnd
                && IsWindow(Some(gui.hwndFocus)).as_bool()
                && IsChild(root_hwnd, gui.hwndFocus).as_bool()
            {
                return gui.hwndFocus.0 as usize;
            }
            0
        }
    }

    fn record_hwnd(hwnd: HWND) {
        unsafe {
            let root = GetAncestor(hwnd, GA_ROOT);
            let target = if root.is_invalid() { hwnd } else { root };
            if is_valid_external_target(target) {
                let val = target.0 as usize;
                let focus_hwnd = capture_child_focus_hwnd(target);
                AUTO_PASTE_STATE.record_target(val, focus_hwnd);
            }
        }
    }

    pub fn record_foreground() {
        unsafe {
            record_hwnd(GetForegroundWindow());
        }
    }

    pub fn start_foreground_hook() {
        unsafe extern "system" fn hook_proc(
            _hook: HWINEVENTHOOK,
            _event: u32,
            hwnd: HWND,
            _id_object: i32,
            _id_child: i32,
            _id_event_thread: u32,
            _dwms_event_time: u32,
        ) {
            record_hwnd(hwnd);
        }

        record_foreground();
        if !FOREGROUND_HOOK.try_claim_start() {
            return;
        }
        let spawn_res = std::thread::Builder::new()
            .name("qollect-fg-hook".to_string())
            .spawn(|| unsafe {
                // Force creation of this thread's Win32 message queue BEFORE publishing TID
                // so an immediate stop_foreground_hook() PostThreadMessageW(WM_QUIT) is never lost.
                let mut msg = MSG::default();
                let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
                if !FOREGROUND_HOOK.publish_tid_or_abort(GetCurrentThreadId()) {
                    return;
                }
                let hook = SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    None,
                    Some(hook_proc),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                );
                if hook.is_invalid() {
                    FOREGROUND_HOOK.mark_exited();
                    return;
                }
                while !FOREGROUND_HOOK.is_stop_requested()
                    && GetMessageW(&mut msg, None, 0, 0).0 > 0
                {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                let _ = UnhookWinEvent(hook);
                FOREGROUND_HOOK.mark_exited();
            });
        if spawn_res.is_err() {
            FOREGROUND_HOOK.mark_exited();
        }
    }

    pub fn stop_foreground_hook() {
        let tid = FOREGROUND_HOOK.request_stop();
        if tid != 0 {
            unsafe {
                let _ = PostThreadMessageW(
                    tid,
                    WM_QUIT,
                    windows::Win32::Foundation::WPARAM(0),
                    windows::Win32::Foundation::LPARAM(0),
                );
            }
        }
    }

    fn query_hwnd_exe_basename(hwnd: HWND) -> Option<String> {
        unsafe {
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == 0 {
                return None;
            }
            let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut buf = [0u16; 512];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                proc,
                PROCESS_NAME_WIN32,
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok();
            let _ = windows::Win32::Foundation::CloseHandle(proc);
            if !ok || len == 0 {
                return None;
            }
            let full = String::from_utf16_lossy(&buf[..len as usize]);
            full.rsplit(['\\', '/']).next().map(ToString::to_string)
        }
    }

    fn key_input(vk: VIRTUAL_KEY, key_up: bool) -> INPUT {
        let scan = unsafe { MapVirtualKeyW(vk.0 as u32, MAPVK_VK_TO_VSC) } as u16;
        let mut flags = KEYBD_EVENT_FLAGS::default();
        if vk == VK_INSERT {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        if key_up {
            flags |= KEYEVENTF_KEYUP;
        }
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: scan,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    fn inject_paste_chord(shortcut: PasteShortcut, exe_name: Option<&str>) {
        let (down_inputs, up_inputs): (Vec<INPUT>, Vec<INPUT>) = match shortcut {
            PasteShortcut::CtrlV => (
                vec![key_input(VK_LCONTROL, false), key_input(VK_V, false)],
                vec![key_input(VK_V, true), key_input(VK_LCONTROL, true)],
            ),
            PasteShortcut::CtrlShiftV => (
                vec![
                    key_input(VK_LCONTROL, false),
                    key_input(VK_LSHIFT, false),
                    key_input(VK_V, false),
                ],
                vec![
                    key_input(VK_V, true),
                    key_input(VK_LSHIFT, true),
                    key_input(VK_LCONTROL, true),
                ],
            ),
            PasteShortcut::ShiftInsert => (
                vec![key_input(VK_LSHIFT, false), key_input(VK_INSERT, false)],
                vec![key_input(VK_INSERT, true), key_input(VK_LSHIFT, true)],
            ),
        };
        unsafe {
            let sent = SendInput(&down_inputs, size_of::<INPUT>() as i32);
            if sent > 0 {
                std::thread::sleep(Duration::from_millis(PASTE_CHORD_HOLD_MS));
                let _ = SendInput(&up_inputs, size_of::<INPUT>() as i32);
            } else {
                eprintln!(
                    "[qollect-paste] SendInput blocked (likely UIPI elevated target) exe={:?}",
                    exe_name
                );
                let is_zh = crate::tray_daemon::is_current_tray_zh();
                crate::tray_daemon::show_tray_balloon(
                    "Qollect",
                    if is_zh {
                        "已复制到剪贴板，目标窗口权限较高无法自动粘贴，请按 Ctrl+V"
                    } else {
                        "Copied — target window blocked auto-paste (UIPI). Press Ctrl+V."
                    },
                );
            }
        }
    }

    fn select_valid_target() -> Option<TrackedExternalWindow> {
        let candidates = AUTO_PASTE_STATE.mru_snapshot();
        candidates.into_iter().find(|entry| {
            let hwnd = HWND(entry.hwnd as *mut _);
            is_valid_external_target(hwnd)
        })
    }

    fn foreground_matches_target(root_hwnd: HWND) -> bool {
        unsafe {
            let fg = GetForegroundWindow();
            if fg.is_invalid() {
                return false;
            }
            let fg_root = GetAncestor(fg, GA_ROOT);
            let fg_eff = if fg_root.is_invalid() { fg } else { fg_root };
            if fg_eff == root_hwnd {
                return true;
            }
            let mut fg_pid = 0u32;
            let mut dst_pid = 0u32;
            GetWindowThreadProcessId(fg_eff, Some(&mut fg_pid));
            GetWindowThreadProcessId(root_hwnd, Some(&mut dst_pid));
            fg_pid != 0 && fg_pid == dst_pid
        }
    }

    pub fn prepare_foreground_handoff() {
        let Some(entry) = select_valid_target() else {
            AUTO_PASTE_STATE.set_prepared_target(0);
            return;
        };
        AUTO_PASTE_STATE.set_prepared_target(entry.hwnd);
        let root_hwnd = HWND(entry.hwnd as *mut _);
        unsafe {
            let mut target_pid = 0u32;
            GetWindowThreadProcessId(root_hwnd, Some(&mut target_pid));
            if target_pid != 0 {
                let _ = AllowSetForegroundWindow(target_pid);
            }
            if IsIconic(root_hwnd).as_bool() {
                let _ = ShowWindow(root_hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(root_hwnd);
        }
    }

    pub fn restore_focus_and_inject_paste_sync(prepared_hwnd: usize, generation: u64) {
        if !is_auto_paste_generation_current(generation) {
            return;
        }
        let root_hwnd_raw = if prepared_hwnd != 0
            && is_valid_external_target(HWND(prepared_hwnd as *mut _))
        {
            prepared_hwnd
        } else if let Some(entry) = select_valid_target() {
            entry.hwnd
        } else {
            return;
        };

        let root_hwnd = HWND(root_hwnd_raw as *mut _);
        let exe_name = query_hwnd_exe_basename(root_hwnd);
        let (settle_ms, shortcut) = compute_paste_strategy(exe_name.as_deref());

        let fg_start = Instant::now();
        let mut fallback_attempted = false;
        let mut matched = false;
        loop {
            if !is_auto_paste_generation_current(generation) {
                return;
            }
            if foreground_matches_target(root_hwnd) {
                matched = true;
                break;
            }
            if !fallback_attempted {
                fallback_attempted = true;
                unsafe {
                    // Initialize this worker thread's Win32 message queue before calling
                    // AttachThreadInput (which requires both threads to own message queues).
                    let mut msg = MSG::default();
                    let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);

                    if IsIconic(root_hwnd).as_bool() {
                        let _ = ShowWindow(root_hwnd, SW_RESTORE);
                    }
                    let mut dst_pid = 0u32;
                    let cur_tid = GetCurrentThreadId();
                    let dst_tid = GetWindowThreadProcessId(root_hwnd, Some(&mut dst_pid));
                    if dst_pid != 0 {
                        let _ = AllowSetForegroundWindow(dst_pid);
                    }
                    let attached = dst_tid != 0
                        && dst_tid != cur_tid
                        && AttachThreadInput(cur_tid, dst_tid, true).as_bool();
                    let _ = SetForegroundWindow(root_hwnd);
                    if attached {
                        let _ = AttachThreadInput(cur_tid, dst_tid, false);
                    }
                }
                if foreground_matches_target(root_hwnd) {
                    matched = true;
                    break;
                }
            }
            if fg_start.elapsed().as_millis() as u64 >= MAX_FG_WAIT_MS {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }

        if !matched {
            eprintln!(
                "[qollect-paste] foreground did not reach target exe={:?} (UIPI or focus changed); skipping paste",
                exe_name
            );
            let is_zh = crate::tray_daemon::is_current_tray_zh();
            crate::tray_daemon::show_tray_balloon(
                "Qollect",
                if is_zh {
                    "已复制到剪贴板，未能切回目标窗口，请按 Ctrl+V 手动粘贴"
                } else {
                    "Copied — could not refocus target window. Press Ctrl+V."
                },
            );
            return;
        }

        // Overlap physical modifier release with post-foreground settle margin so rapid
        // Ctrl+1..9 / Shift+Enter chords never pay both delays serially.
        let fg_ready_at = Instant::now();
        loop {
            if !is_auto_paste_generation_current(generation) {
                return;
            }
            let any_mod = crate::window_ctl::is_win32_vk_pressed(VK_SHIFT.0 as u32)
                || crate::window_ctl::is_win32_vk_pressed(VK_CONTROL.0 as u32)
                || crate::window_ctl::is_win32_vk_pressed(VK_MENU.0 as u32)
                || crate::window_ctl::is_win32_vk_pressed(VK_LWIN.0 as u32)
                || crate::window_ctl::is_win32_vk_pressed(VK_RWIN.0 as u32);
            let elapsed_ms = fg_ready_at.elapsed().as_millis() as u64;
            if !should_continue_paste_wait(elapsed_ms, settle_ms, any_mod, MAX_MODIFIER_WAIT_MS) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }

        // If Alt or Win is still physically held after MAX_MODIFIER_WAIT_MS, abort SendInput
        // so injecting paste chords cannot trigger OS/system shortcuts.
        let system_mod_held = crate::window_ctl::is_win32_vk_pressed(VK_MENU.0 as u32)
            || crate::window_ctl::is_win32_vk_pressed(VK_LWIN.0 as u32)
            || crate::window_ctl::is_win32_vk_pressed(VK_RWIN.0 as u32);
        if system_mod_held {
            let is_zh = crate::tray_daemon::is_current_tray_zh();
            crate::tray_daemon::show_tray_balloon(
                "Qollect",
                if is_zh {
                    "已复制到剪贴板，修饰键未释放，请按 Ctrl+V 手动粘贴"
                } else {
                    "Copied — modifier key still held. Press Ctrl+V."
                },
            );
            return;
        }

        // Verify target window still holds foreground focus and this paste wasn't superseded.
        if !is_auto_paste_generation_current(generation) || !foreground_matches_target(root_hwnd) {
            return;
        }

        inject_paste_chord(shortcut, exe_name.as_deref());
    }
}

#[cfg(test)]
mod tests {
    use super::ForegroundHookControl;

    #[test]
    fn foreground_hook_control_handles_double_start_and_early_stop_race() {
        let ctrl = ForegroundHookControl::new();
        assert!(ctrl.try_claim_start());
        assert!(!ctrl.try_claim_start(), "duplicate start must be rejected");

        // Stop arrives before worker publishes its TID -> publish must abort & reset active.
        assert_eq!(ctrl.request_stop(), 0);
        assert!(!ctrl.publish_tid_or_abort(4242));

        // Clean restart after abort succeeds and stop returns published TID exactly once.
        assert!(ctrl.try_claim_start());
        assert!(ctrl.publish_tid_or_abort(7777));
        assert_eq!(ctrl.request_stop(), 7777);
        assert_eq!(ctrl.request_stop(), 0);
        ctrl.mark_exited();
        assert!(ctrl.try_claim_start());
    }
}
