use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::LazyLock;

use parking_lot::Mutex;

pub const MAX_EXTERNAL_WINDOW_MRU: usize = 8;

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

static LAST_EXTERNAL_ACTIVE_HWND: AtomicUsize = AtomicUsize::new(0);
static EXTERNAL_WINDOW_MRU: LazyLock<Mutex<Vec<TrackedExternalWindow>>> =
    LazyLock::new(|| Mutex::new(Vec::with_capacity(MAX_EXTERNAL_WINDOW_MRU)));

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
        "mstsc.exe",
        "vmware-view.exe",
        "omnissa-view.exe",
        "vmware.exe",
        "vmware-vmx.exe",
        "virtualboxvm.exe",
        "vmconnect.exe",
        "wfica32.exe",
        "cdviewer.exe",
        "hdpclient.exe",
        "cloudclient.exe",
        "workspaceclient.exe",
        "adesk.exe",
        "sangforclient.exe",
        "sangforvdi.exe",
        "wuying.exe",
        "aliyun_wuying.exe",
        "teamviewer.exe",
        "anydesk.exe",
        "vncviewer.exe",
        "rustdesk.exe",
        "todesk.exe",
        "sunloginclient.exe",
        "parsec.exe",
        "moonlight.exe",
    ];
    if RDP_VDI_EXES.contains(&lower.as_str()) {
        return (220, PasteShortcut::CtrlV);
    }

    const SHIFT_INSERT_TERMINALS: &[&str] = &[
        "putty.exe",
        "superputty.exe",
        "mintty.exe",
        "xshell.exe",
        "mobaxterm.exe",
        "securecrt.exe",
    ];
    if SHIFT_INSERT_TERMINALS.contains(&lower.as_str()) {
        return (75, PasteShortcut::ShiftInsert);
    }

    const CTRL_SHIFT_V_TERMINALS: &[&str] = &[
        "windowsterminal.exe",
        "alacritty.exe",
        "wezterm-gui.exe",
        "kitty.exe",
        "tabby.exe",
        "hyper.exe",
        "warp.exe",
        "rio.exe",
        "ghostty.exe",
        "electerm.exe",
        "windterm.exe",
        "finalshell.exe",
    ];
    if CTRL_SHIFT_V_TERMINALS.contains(&lower.as_str()) {
        return (80, PasteShortcut::CtrlShiftV);
    }

    const HEAVY_RENDERER_EXES: &[&str] = &[
        "chrome.exe",
        "msedge.exe",
        "brave.exe",
        "firefox.exe",
        "code.exe",
        "cursor.exe",
        "windsurf.exe",
        "feishu.exe",
        "lark.exe",
        "dingtalk.exe",
        "wxwork.exe",
        "wechat.exe",
        "weixin.exe",
        "slack.exe",
        "discord.exe",
        "notion.exe",
        "obsidian.exe",
        "teams.exe",
        "ms-teams.exe",
        "winword.exe",
        "excel.exe",
        "powerpnt.exe",
    ];
    if HEAVY_RENDERER_EXES.contains(&lower.as_str()) {
        return (95, PasteShortcut::CtrlV);
    }

    (65, PasteShortcut::CtrlV)
}

pub fn get_last_external_active_window() -> usize {
    LAST_EXTERNAL_ACTIVE_HWND.load(Ordering::SeqCst)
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

pub fn spawn_foreground_auto_paste() {
    #[cfg(target_os = "windows")]
    {
        qollect_core::async_rt::spawn(async move {
            imp_win32::restore_focus_and_inject_paste().await;
        });
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (
            &LAST_EXTERNAL_ACTIVE_HWND,
            &*EXTERNAL_WINDOW_MRU,
            push_mru_entry as fn(&mut Vec<TrackedExternalWindow>, TrackedExternalWindow),
        );
    }
}

#[cfg(target_os = "windows")]
mod imp_win32 {
    use std::mem::size_of;
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows::Win32::System::Threading::{
        AttachThreadInput, GetCurrentProcessId, GetCurrentThreadId, OpenProcess,
        QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, SetFocus, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
        VIRTUAL_KEY, VK_CONTROL, VK_INSERT, VK_LSHIFT, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT, VK_V,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GetAncestor, GetClassNameW, GetForegroundWindow, GetGUIThreadInfo,
        GetMessageW, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, IsChild, IsIconic,
        IsWindow, IsWindowVisible, PeekMessageW, PostThreadMessageW, SetForegroundWindow,
        ShowWindow, TranslateMessage, EVENT_SYSTEM_FOREGROUND, GA_ROOT, GWL_EXSTYLE, GUITHREADINFO,
        MSG, PM_NOREMOVE, SW_RESTORE, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_QUIT,
        WS_EX_TOOLWINDOW,
    };

    static FOREGROUND_HOOK_TID: std::sync::atomic::AtomicU32 =
        std::sync::atomic::AtomicU32::new(0);

    use super::{
        compute_paste_strategy, is_ignored_shell_class, push_mru_entry, PasteShortcut,
        TrackedExternalWindow, EXTERNAL_WINDOW_MRU, LAST_EXTERNAL_ACTIVE_HWND,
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
                LAST_EXTERNAL_ACTIVE_HWND.store(val, Ordering::SeqCst);
                let mut mru = EXTERNAL_WINDOW_MRU.lock();
                push_mru_entry(
                    &mut mru,
                    TrackedExternalWindow {
                        hwnd: val,
                        focus_hwnd,
                    },
                );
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
        std::thread::spawn(|| unsafe {
            FOREGROUND_HOOK_TID.store(GetCurrentThreadId(), Ordering::SeqCst);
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
                FOREGROUND_HOOK_TID.store(0, Ordering::SeqCst);
                return;
            }
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let _ = UnhookWinEvent(hook);
            FOREGROUND_HOOK_TID.store(0, Ordering::SeqCst);
        });
    }

    pub fn stop_foreground_hook() {
        let tid = FOREGROUND_HOOK_TID.swap(0, Ordering::SeqCst);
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
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: if key_up {
                        KEYEVENTF_KEYUP
                    } else {
                        Default::default()
                    },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    fn inject_paste_chord(shortcut: PasteShortcut) {
        let inputs: Vec<INPUT> = match shortcut {
            PasteShortcut::CtrlV => vec![
                key_input(VK_CONTROL, false),
                key_input(VK_V, false),
                key_input(VK_V, true),
                key_input(VK_CONTROL, true),
            ],
            PasteShortcut::CtrlShiftV => vec![
                key_input(VK_CONTROL, false),
                key_input(VK_LSHIFT, false),
                key_input(VK_V, false),
                key_input(VK_V, true),
                key_input(VK_LSHIFT, true),
                key_input(VK_CONTROL, true),
            ],
            PasteShortcut::ShiftInsert => vec![
                key_input(VK_LSHIFT, false),
                key_input(VK_INSERT, false),
                key_input(VK_INSERT, true),
                key_input(VK_LSHIFT, true),
            ],
        };
        unsafe {
            let _ = SendInput(&inputs, size_of::<INPUT>() as i32);
        }
    }

    pub async fn restore_focus_and_inject_paste() {
        let candidates = EXTERNAL_WINDOW_MRU.lock().clone();
        let target = candidates.into_iter().find(|entry| {
            let hwnd = HWND(entry.hwnd as *mut _);
            is_valid_external_target(hwnd)
        });
        let Some(entry) = target else {
            return;
        };

        let root_hwnd_raw = entry.hwnd;
        let focus_hwnd_raw = entry.focus_hwnd;
        let Ok((settle_ms, shortcut)) = tokio::task::spawn_blocking(move || {
            let root_hwnd = HWND(root_hwnd_raw as *mut _);
            let exe_name = query_hwnd_exe_basename(root_hwnd);
            let strategy = compute_paste_strategy(exe_name.as_deref());

            unsafe {
                // Initialize this blocking worker thread's Win32 message queue before calling
                // AttachThreadInput (which requires both threads to own message queues).
                let mut msg = MSG::default();
                let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);

                if IsIconic(root_hwnd).as_bool() {
                    let _ = ShowWindow(root_hwnd, SW_RESTORE);
                }
                let cur_tid = GetCurrentThreadId();
                let dst_tid = GetWindowThreadProcessId(root_hwnd, None);
                let attached = dst_tid != 0
                    && dst_tid != cur_tid
                    && AttachThreadInput(cur_tid, dst_tid, true).as_bool();
                let _ = SetForegroundWindow(root_hwnd);
                if focus_hwnd_raw != 0 {
                    let child = HWND(focus_hwnd_raw as *mut _);
                    if IsWindow(Some(child)).as_bool() && IsChild(root_hwnd, child).as_bool() {
                        let _ = SetFocus(Some(child));
                    }
                }
                if attached {
                    let _ = AttachThreadInput(cur_tid, dst_tid, false);
                }
            }
            strategy
        })
        .await
        else {
            return;
        };

        tokio::time::sleep(Duration::from_millis(settle_ms)).await;

        // Wait for physical modifier keys (e.g. Shift/Alt/Ctrl/Win from trigger chords)
        // to be released so SendInput(Ctrl+V) is not corrupted into system shortcuts.
        for _ in 0..30 {
            let any_mod = crate::window_ctl::is_win32_vk_pressed(VK_SHIFT.0 as u32)
                || crate::window_ctl::is_win32_vk_pressed(VK_CONTROL.0 as u32)
                || crate::window_ctl::is_win32_vk_pressed(VK_MENU.0 as u32)
                || crate::window_ctl::is_win32_vk_pressed(VK_LWIN.0 as u32)
                || crate::window_ctl::is_win32_vk_pressed(VK_RWIN.0 as u32);
            if !any_mod {
                break;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }

        // If Alt or Win is still physically held after 450ms, abort SendInput so injecting
        // paste chords cannot trigger OS/system shortcuts.
        let system_mod_held = crate::window_ctl::is_win32_vk_pressed(VK_MENU.0 as u32)
            || crate::window_ctl::is_win32_vk_pressed(VK_LWIN.0 as u32)
            || crate::window_ctl::is_win32_vk_pressed(VK_RWIN.0 as u32);
        if system_mod_held {
            return;
        }

        // Verify target window actually gained foreground focus (guards against UIPI refusal or user focus switch).
        let fg_matches = unsafe {
            let root_hwnd = HWND(root_hwnd_raw as *mut _);
            let fg = GetForegroundWindow();
            if fg.is_invalid() {
                false
            } else {
                let fg_root = GetAncestor(fg, GA_ROOT);
                let fg_eff = if fg_root.is_invalid() { fg } else { fg_root };
                if fg_eff == root_hwnd {
                    true
                } else {
                    let mut fg_pid = 0u32;
                    let mut dst_pid = 0u32;
                    GetWindowThreadProcessId(fg_eff, Some(&mut fg_pid));
                    GetWindowThreadProcessId(root_hwnd, Some(&mut dst_pid));
                    fg_pid != 0 && fg_pid == dst_pid
                }
            }
        };
        if !fg_matches {
            return;
        }

        inject_paste_chord(shortcut);
    }
}
