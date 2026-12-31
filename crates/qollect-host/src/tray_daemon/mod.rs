pub mod icons;
#[cfg(target_os = "windows")]
mod win32;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
#[cfg(target_os = "windows")]
use std::time::Duration;

#[cfg(target_os = "windows")]
use parking_lot::Condvar;
use parking_lot::Mutex;
use tokio::sync::mpsc;

use crate::hotkey::ParsedGlobalHotkey;
pub use icons::{render_tray_icon_dib, TrayIconTheme};

/// 4-state visual representation for the system tray icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayIconVisualState {
    Idle = 0,
    JustCopied = 1,
    Paused = 2,
    UpdateAvailable = 3,
}

impl TrayIconVisualState {
    pub const ALL: [Self; 4] = [
        Self::Idle,
        Self::JustCopied,
        Self::Paused,
        Self::UpdateAvailable,
    ];
}

/// System-level events emitted by the global hotkey listener & system tray daemon,
/// consumed on GPUI's foreground UI thread so Win32 window mutations never cross thread boundaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayDaemonEvent {
    ToggleHud,
    ShowHud,
    HideHud,
    HudShownSync { epoch: u64 },
    HudHiddenSync { epoch: u64 },
    SyncTray,
    TogglePauseRecording,
    OpenSettings,
    QuitApp,
}

/// Current application state projected into the system tray tooltip, icon, and context menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayMenuSnapshot {
    pub language: String,
    pub hotkey_label: Option<String>,
    pub is_hud_visible: bool,
    pub is_paused: bool,
    pub today_count: usize,
    pub has_update: bool,
    pub just_copied: bool,
}

impl Default for TrayMenuSnapshot {
    fn default() -> Self {
        Self {
            language: "zh-CN".to_string(),
            hotkey_label: Some("Alt+X".to_string()),
            is_hud_visible: false,
            is_paused: false,
            today_count: 0,
            has_update: false,
            just_copied: false,
        }
    }
}

/// Resolve the active tray visual state with deterministic precedence:
/// `Paused > JustCopied > UpdateAvailable > Idle`.
pub fn resolve_tray_visual_state(state: &TrayMenuSnapshot) -> TrayIconVisualState {
    if state.is_paused {
        TrayIconVisualState::Paused
    } else if state.just_copied {
        TrayIconVisualState::JustCopied
    } else if state.has_update {
        TrayIconVisualState::UpdateAvailable
    } else {
        TrayIconVisualState::Idle
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayMenuLabels {
    pub toggle_hud: String,
    pub toggle_pause: String,
    pub open_settings: String,
    pub quit_app: String,
}

pub fn build_tray_tooltip(state: &TrayMenuSnapshot) -> String {
    let is_zh = state.language.to_ascii_lowercase().starts_with("zh");
    let mut tip = match (resolve_tray_visual_state(state), is_zh) {
        (TrayIconVisualState::Paused, true) => "Qollect (记录已暂停)".to_string(),
        (TrayIconVisualState::Paused, false) => "Qollect (Recording Paused)".to_string(),
        (TrayIconVisualState::JustCopied, true) => "Qollect · 已捕获新记录".to_string(),
        (TrayIconVisualState::JustCopied, false) => "Qollect · Captured".to_string(),
        (TrayIconVisualState::UpdateAvailable, true) => "Qollect · 发现新版本".to_string(),
        (TrayIconVisualState::UpdateAvailable, false) => "Qollect · Update Available".to_string(),
        (TrayIconVisualState::Idle, true) => {
            format!("Qollect · 运行中 · 今日 {} 条", state.today_count)
        }
        (TrayIconVisualState::Idle, false) => {
            format!("Qollect · Running · {} today", state.today_count)
        }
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

    let quit_app = if is_zh {
        "退出 Qollect".to_string()
    } else {
        "Quit Qollect".to_string()
    };

    TrayMenuLabels {
        toggle_hud,
        toggle_pause,
        open_settings,
        quit_app,
    }
}

pub(crate) struct SharedDaemonState {
    pub(crate) event_tx: mpsc::UnboundedSender<TrayDaemonEvent>,
    pub(crate) event_rx: tokio::sync::Mutex<mpsc::UnboundedReceiver<TrayDaemonEvent>>,
    pub(crate) menu_snapshot: Mutex<TrayMenuSnapshot>,
    pub(crate) desired_hotkey: Mutex<Option<ParsedGlobalHotkey>>,
    pub(crate) hotkey_registered: AtomicBool,
    pub(crate) stopped: AtomicBool,
    pub(crate) has_synced_once: AtomicBool,
    #[cfg(target_os = "windows")]
    pub(crate) shutdown_done: (Mutex<bool>, Condvar),
    #[cfg(target_os = "windows")]
    pub(crate) instance_hash: u64,
    #[cfg(target_os = "windows")]
    pub(crate) instance_window_title: Option<String>,
    #[cfg(target_os = "windows")]
    pub(crate) helper_hwnd: std::sync::atomic::AtomicUsize,
}

impl SharedDaemonState {
    pub(crate) fn enqueue_event(&self, event: TrayDaemonEvent) {
        if !self.stopped.load(Ordering::SeqCst) {
            let _ = self.event_tx.send(event);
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

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn tray_pause_balloon_message(is_zh: bool, is_paused: bool) -> &'static str {
    match (is_zh, is_paused) {
        (true, true) => "剪贴板记录已暂停（中键托盘可恢复）",
        (true, false) => "剪贴板记录已恢复",
        (false, true) => "Recording paused (middle-click tray to resume)",
        (false, false) => "Recording resumed",
    }
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn show_tray_balloon(title: &str, message: &str) {
    #[cfg(target_os = "windows")]
    win32::post_tray_balloon(title, message);
    #[cfg(not(target_os = "windows"))]
    let _ = (title, message);
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn is_current_tray_zh() -> bool {
    #[cfg(target_os = "windows")]
    {
        win32::is_current_tray_zh()
    }
    #[cfg(not(target_os = "windows"))]
    {
        true
    }
}

#[cfg(target_os = "windows")]
pub fn wake_existing_instance(instance_key: &str) -> bool {
    win32::wake_existing_window(&instance_window_title_for_key(instance_key))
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
        let (event_tx, event_rx) = mpsc::unbounded_channel();
        let inner = Arc::new(SharedDaemonState {
            event_tx,
            event_rx: tokio::sync::Mutex::new(event_rx),
            menu_snapshot: Mutex::new(initial_snapshot),
            desired_hotkey: Mutex::new(initial_hotkey),
            hotkey_registered: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            has_synced_once: AtomicBool::new(false),
            #[cfg(target_os = "windows")]
            shutdown_done: (Mutex::new(false), Condvar::new()),
            #[cfg(target_os = "windows")]
            instance_hash: instance_key
                .map(crate::window_ctl::normalized_instance_hash)
                .unwrap_or(0x514C_0001_2026_1229),
            #[cfg(target_os = "windows")]
            instance_window_title: instance_key.map(instance_window_title_for_key),
            #[cfg(target_os = "windows")]
            helper_hwnd: std::sync::atomic::AtomicUsize::new(0),
        });

        #[cfg(target_os = "windows")]
        win32::spawn_win32_daemon_thread(Arc::clone(&inner));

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
        let (event_tx, event_rx) = mpsc::unbounded_channel();
        Self {
            inner: Arc::new(SharedDaemonState {
                event_tx,
                event_rx: tokio::sync::Mutex::new(event_rx),
                menu_snapshot: Mutex::new(initial_snapshot),
                desired_hotkey: Mutex::new(initial_hotkey),
                hotkey_registered: AtomicBool::new(has_hk),
                stopped: AtomicBool::new(false),
                has_synced_once: AtomicBool::new(false),
                #[cfg(target_os = "windows")]
                shutdown_done: (Mutex::new(true), Condvar::new()),
                #[cfg(target_os = "windows")]
                instance_hash: 0x514C_0001_2026_1229,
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

    pub async fn recv_event(&self) -> Option<TrayDaemonEvent> {
        let mut rx = self.inner.event_rx.lock().await;
        rx.recv().await
    }

    pub(crate) fn event_sender(&self) -> mpsc::UnboundedSender<TrayDaemonEvent> {
        self.inner.event_tx.clone()
    }

    pub(crate) fn sync_registered_hotkey_state(
        &self,
        active: Option<ParsedGlobalHotkey>,
        update_desired: bool,
    ) {
        self.inner
            .hotkey_registered
            .store(active.is_some(), Ordering::SeqCst);
        if update_desired {
            *self.inner.desired_hotkey.lock() = active;
        }
        self.inner.enqueue_event(TrayDaemonEvent::SyncTray);
    }

    pub fn wake_coordinator(&self) {
        self.inner.enqueue_event(TrayDaemonEvent::SyncTray);
    }

    pub fn request_graceful_quit(&self) {
        self.inner.enqueue_event(TrayDaemonEvent::QuitApp);
    }

    pub fn drain_events(&self) -> Vec<TrayDaemonEvent> {
        let mut out = Vec::new();
        if let Ok(mut rx) = self.inner.event_rx.try_lock() {
            while let Ok(ev) = rx.try_recv() {
                out.push(ev);
            }
        }
        out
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

    pub fn has_synced_once(&self) -> bool {
        self.inner.has_synced_once.load(Ordering::SeqCst)
    }

    pub fn sync_tray_state(&self, mut snapshot: TrayMenuSnapshot) {
        let pause_transition = {
            let mut cur = self.inner.menu_snapshot.lock();
            let prev_paused = cur.is_paused;
            let initialized = self.inner.has_synced_once.swap(true, Ordering::SeqCst);
            let is_zh = snapshot.language.to_ascii_lowercase().starts_with("zh");
            let next_paused = snapshot.is_paused;
            // Preserve live transient copy pulse state owned by the Win32 timer thread.
            snapshot.just_copied = cur.just_copied;
            *cur = snapshot;
            (initialized && prev_paused != next_paused).then_some((is_zh, next_paused))
        };
        #[cfg(target_os = "windows")]
        {
            win32::post_helper_command(&self.inner, win32::WM_APP_SYNC_TRAY);
            if let Some((is_zh, is_paused)) = pause_transition {
                win32::post_tray_balloon("Qollect", tray_pause_balloon_message(is_zh, is_paused));
            }
        }
        #[cfg(not(target_os = "windows"))]
        let _ = pause_transition;
    }

    /// Briefly pulse the tray icon accent blue (500ms) after capturing a new clipboard item.
    pub fn trigger_copy_pulse(&self) {
        #[cfg(target_os = "windows")]
        win32::post_helper_command(&self.inner, win32::WM_APP_COPY_PULSE);
        #[cfg(not(target_os = "windows"))]
        {
            let _ = self;
        }
    }

    pub fn rebind_hotkey(&self, next_hotkey: Option<ParsedGlobalHotkey>) {
        let _ = self.rebind_hotkey_sync(next_hotkey);
    }

    pub fn rebind_hotkey_sync(
        &self,
        next_hotkey: Option<ParsedGlobalHotkey>,
    ) -> Result<(), String> {
        let has_hk = next_hotkey.is_some();
        #[cfg(target_os = "windows")]
        {
            if crate::window_ctl::registered_hud_hwnd() != 0 {
                let is_zh = self
                    .inner
                    .menu_snapshot
                    .lock()
                    .language
                    .to_ascii_lowercase()
                    .starts_with("zh");
                return match crate::window_ctl::rebind_hud_hotkey(next_hotkey.clone(), is_zh) {
                    Ok(()) => {
                        *self.inner.desired_hotkey.lock() = next_hotkey;
                        self.inner.hotkey_registered.store(has_hk, Ordering::SeqCst);
                        self.inner.enqueue_event(TrayDaemonEvent::SyncTray);
                        Ok(())
                    }
                    Err(err) => {
                        let active = crate::window_ctl::active_hud_hotkey();
                        self.sync_registered_hotkey_state(active, true);
                        Err(err)
                    }
                };
            }
        }
        *self.inner.desired_hotkey.lock() = next_hotkey;
        self.inner.hotkey_registered.store(has_hk, Ordering::SeqCst);
        self.inner.enqueue_event(TrayDaemonEvent::SyncTray);
        Ok(())
    }

    pub fn shutdown(&self) {
        if self.inner.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        self.inner.hotkey_registered.store(false, Ordering::SeqCst);
        crate::window_ctl::unregister_hud_hotkey();
        let _ = self.inner.event_tx.send(TrayDaemonEvent::SyncTray);
        #[cfg(target_os = "windows")]
        {
            if self.inner.helper_hwnd.load(Ordering::SeqCst) != 0 {
                win32::post_helper_command(&self.inner, win32::WM_APP_SHUTDOWN);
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
