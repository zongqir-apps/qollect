use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{App, Entity, Window, px, size};
use qollect_core::core::app_lock::AppLockState;
use qollect_core::core::clipboard_manager::ClipboardManager;
use qollect_host::{
    TrayDaemonEvent, TrayDaemonHandle, TrayMenuSnapshot, hide_win32_hwnd,
    is_win32_hwnd_visible_or_unbound, record_external_active_window, set_win32_hwnd_always_on_top,
    show_win32_hwnd_near_cursor, spawn_foreground_auto_paste, trim_win32_working_set,
};
use qollect_presenter::{PresenterAction, WindowDensity};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::hud_view::QollectHudView;
use crate::settings::SettingsRuntimeHandles;

pub const IDLE_MEMORY_TRIM_DELAY: Duration = Duration::from_secs(15);

/// Window pixel dimensions `(width, height)` for each HUD density mode:
/// - `Mini`: exact legacy compact dimensions (`320x450`, matching `windowLayoutStorage.js`)
/// - `Normal`: refined drawer-capable HUD (`480x560`, resizable via native Win11 edges)
pub fn window_size_for_density(density: WindowDensity) -> (f32, f32) {
    match density {
        WindowDensity::Normal => (480.0, 560.0),
        WindowDensity::Mini => (320.0, 450.0),
    }
}

/// Platform window/focus side-effect adapter invoked when `QollectPresenter` emits `ShellEffect`s.
pub trait HudShellHost: Send + Sync + 'static {
    fn on_before_show_hud(&self) {}
    fn on_show_window(&self) {}
    fn on_hide_window(&self);
    fn on_trigger_foreground_auto_paste(&self);
    fn set_always_on_top(&self, _always_on_top: bool) {}
    fn is_always_on_top(&self) -> bool {
        false
    }
    fn is_window_visible(&self) -> bool {
        true
    }
    fn is_exit_requested(&self) -> bool {
        false
    }
    fn request_exit(&self) {}
}

struct IdleTrimState {
    visible: AtomicBool,
    sleep_generation: AtomicU64,
}

/// Production warm-window lifecycle controller (`SW_HIDE` / `SW_SHOW` + `SetWindowPos` near cursor
/// + `on_window_should_close` tray residency + generation-guarded 15s idle RAM trim).
pub struct NativeShellHost {
    manager: Arc<ClipboardManager>,
    native_hwnd: AtomicUsize,
    always_on_top: AtomicBool,
    trim_state: Arc<IdleTrimState>,
    exit_requested: AtomicBool,
}

impl NativeShellHost {
    pub fn new(manager: Arc<ClipboardManager>, initial_visible: bool) -> Arc<Self> {
        Arc::new(Self {
            manager,
            native_hwnd: AtomicUsize::new(0),
            always_on_top: AtomicBool::new(false),
            trim_state: Arc::new(IdleTrimState {
                visible: AtomicBool::new(initial_visible),
                sleep_generation: AtomicU64::new(0),
            }),
            exit_requested: AtomicBool::new(false),
        })
    }

    /// Capture the native Win32 `HWND` from a newly created GPUI `Window`.
    pub fn bind_gpui_window(&self, window: &Window) {
        if let Ok(wh) = HasWindowHandle::window_handle(window) {
            if let RawWindowHandle::Win32(win32) = wh.as_raw() {
                let raw = win32.hwnd.get() as usize;
                self.native_hwnd.store(raw, Ordering::SeqCst);
                if !self.trim_state.visible.load(Ordering::SeqCst) {
                    hide_win32_hwnd(raw, false);
                }
            }
        }
    }

    pub fn native_hwnd(&self) -> usize {
        self.native_hwnd.load(Ordering::SeqCst)
    }

    /// True only when both our logical visibility flag AND (if bound on Windows) the OS `HWND`
    /// visibility agree — prevents the "have to press hotkey twice after Win+D" UX trap.
    pub fn is_effectively_visible(&self) -> bool {
        if !self.trim_state.visible.load(Ordering::SeqCst) {
            return false;
        }
        is_win32_hwnd_visible_or_unbound(self.native_hwnd.load(Ordering::SeqCst))
    }

    /// Instantly surface the warm GPUI window near the active cursor without recreating Direct3D resources,
    /// preserving any manual edge-resize the user performed.
    pub fn show_window_near_cursor(&self, window: &mut Window, density: WindowDensity) {
        self.trim_state
            .sleep_generation
            .fetch_add(1, Ordering::SeqCst);
        self.trim_state.visible.store(true, Ordering::SeqCst);

        let vp = window.viewport_size();
        let (default_w, default_h) = window_size_for_density(density);
        let cur_w = f32::from(vp.width);
        let cur_h = f32::from(vp.height);
        let (win_w, win_h) = if cur_w >= 290.0 && cur_h >= 340.0 {
            (cur_w, cur_h)
        } else {
            window.resize(size(px(default_w), px(default_h)));
            (default_w, default_h)
        };

        let raw_hwnd = self.native_hwnd.load(Ordering::SeqCst);
        show_win32_hwnd_near_cursor(raw_hwnd, win_w as i32, win_h as i32);
        if !self.always_on_top.load(Ordering::SeqCst) {
            set_win32_hwnd_always_on_top(raw_hwnd, false);
        }
        window.activate_window();
    }

    /// Hide the warm GPUI window to the system tray (`SW_HIDE`) and arm the debounced 15s RAM trim.
    pub fn hide_window_to_tray(self: &Arc<Self>, synchronous_on_ui_thread: bool) {
        self.trim_state.visible.store(false, Ordering::SeqCst);
        hide_win32_hwnd(
            self.native_hwnd.load(Ordering::SeqCst),
            synchronous_on_ui_thread,
        );
        self.schedule_debounced_idle_memory_trim();
    }

    fn schedule_debounced_idle_memory_trim(&self) {
        let target_gen = self
            .trim_state
            .sleep_generation
            .fetch_add(1, Ordering::SeqCst)
            + 1;
        let trim_state = Arc::clone(&self.trim_state);
        let manager = Arc::clone(&self.manager);
        qollect_core::async_rt::spawn(async move {
            tokio::time::sleep(IDLE_MEMORY_TRIM_DELAY).await;
            if trim_state.sleep_generation.load(Ordering::SeqCst) != target_gen
                || trim_state.visible.load(Ordering::SeqCst)
            {
                return;
            }
            manager.shrink_database_memory().await;
            trim_win32_working_set();
        });
    }
}

impl HudShellHost for NativeShellHost {
    fn on_before_show_hud(&self) {
        record_external_active_window();
    }

    fn on_show_window(&self) {
        self.trim_state
            .sleep_generation
            .fetch_add(1, Ordering::SeqCst);
        self.trim_state.visible.store(true, Ordering::SeqCst);
    }

    fn on_hide_window(&self) {
        self.trim_state.visible.store(false, Ordering::SeqCst);
        hide_win32_hwnd(self.native_hwnd.load(Ordering::SeqCst), false);
        self.schedule_debounced_idle_memory_trim();
    }

    fn on_trigger_foreground_auto_paste(&self) {
        spawn_foreground_auto_paste();
    }

    fn set_always_on_top(&self, always_on_top: bool) {
        self.always_on_top.store(always_on_top, Ordering::SeqCst);
        set_win32_hwnd_always_on_top(self.native_hwnd.load(Ordering::SeqCst), always_on_top);
    }

    fn is_always_on_top(&self) -> bool {
        self.always_on_top.load(Ordering::SeqCst)
    }

    fn is_window_visible(&self) -> bool {
        self.is_effectively_visible()
    }

    fn is_exit_requested(&self) -> bool {
        self.exit_requested.load(Ordering::SeqCst)
    }

    fn request_exit(&self) {
        self.exit_requested.store(true, Ordering::SeqCst);
    }
}

/// Deterministic shell host recorder for headless `#[gpui_kit::test]` UI integration tests.
pub struct RecordingShellHost {
    visible: AtomicBool,
    always_on_top: AtomicBool,
    exit_requested: AtomicBool,
    show_count: AtomicUsize,
    hide_count: AtomicUsize,
    auto_paste_count: AtomicUsize,
}

impl Default for RecordingShellHost {
    fn default() -> Self {
        Self {
            visible: AtomicBool::new(true),
            always_on_top: AtomicBool::new(false),
            exit_requested: AtomicBool::new(false),
            show_count: AtomicUsize::new(0),
            hide_count: AtomicUsize::new(0),
            auto_paste_count: AtomicUsize::new(0),
        }
    }
}

impl RecordingShellHost {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn with_initial_visibility(visible: bool) -> Arc<Self> {
        let host = Self::default();
        host.visible.store(visible, Ordering::SeqCst);
        Arc::new(host)
    }

    pub fn show_count(&self) -> usize {
        self.show_count.load(Ordering::SeqCst)
    }

    pub fn hide_count(&self) -> usize {
        self.hide_count.load(Ordering::SeqCst)
    }

    pub fn auto_paste_count(&self) -> usize {
        self.auto_paste_count.load(Ordering::SeqCst)
    }
}

impl HudShellHost for RecordingShellHost {
    fn on_show_window(&self) {
        self.visible.store(true, Ordering::SeqCst);
        self.show_count.fetch_add(1, Ordering::SeqCst);
    }

    fn on_hide_window(&self) {
        self.visible.store(false, Ordering::SeqCst);
        self.hide_count.fetch_add(1, Ordering::SeqCst);
    }

    fn on_trigger_foreground_auto_paste(&self) {
        self.auto_paste_count.fetch_add(1, Ordering::SeqCst);
    }

    fn set_always_on_top(&self, always_on_top: bool) {
        self.always_on_top.store(always_on_top, Ordering::SeqCst);
    }

    fn is_always_on_top(&self) -> bool {
        self.always_on_top.load(Ordering::SeqCst)
    }

    fn is_window_visible(&self) -> bool {
        self.visible.load(Ordering::SeqCst)
    }

    fn is_exit_requested(&self) -> bool {
        self.exit_requested.load(Ordering::SeqCst)
    }

    fn request_exit(&self) {
        self.exit_requested.store(true, Ordering::SeqCst);
    }
}

/// Wire a warm GPUI `QollectHudView` window to close-interception (`SW_HIDE` to tray) and
/// foreground polling of `TrayDaemonEvent`s (`WM_HOTKEY` toggle, tray show/hide, density switch,
/// pause/resume recording, app lock, and WAL-flushing quit).
#[allow(clippy::too_many_arguments)]
pub fn attach_resident_daemon_coordinator(
    window: &mut Window,
    hud: Entity<QollectHudView>,
    shell_host: Arc<dyn HudShellHost>,
    native_host_opt: Option<Arc<NativeShellHost>>,
    manager: Arc<ClipboardManager>,
    app_lock: Arc<AppLockState>,
    can_lock: bool,
    hotkey_label: Option<String>,
    tray_daemon: TrayDaemonHandle,
    settings_handles: Option<SettingsRuntimeHandles>,
    on_quit: Rc<dyn Fn(&mut Window, &mut App)>,
    cx: &mut App,
) {
    if let Some(ref native_host) = native_host_opt {
        native_host.bind_gpui_window(window);
        if !native_host.is_window_visible() {
            // Cold `--minimized` tray boot should also run the 15s idle memory trim so SQLite
            // caches and Windows working-set pages shrink cleanly without waiting for a hide event.
            native_host.schedule_debounced_idle_memory_trim();
        }
    }

    let host_for_close = Arc::clone(&shell_host);
    let native_for_close = native_host_opt.clone();
    let hud_for_close = hud.downgrade();
    window.on_window_should_close(cx, move |window, cx| {
        if host_for_close.is_exit_requested() {
            return true;
        }
        if let Some(ref native_host) = native_for_close {
            native_host.hide_window_to_tray(true);
        } else {
            host_for_close.on_hide_window();
        }
        let _ = hud_for_close.update(cx, |view, cx| {
            view.dispatch_intent(PresenterAction::SetPanelVisible(false), window, cx);
        });
        false
    });

    let hud_weak = hud.downgrade();
    window
        .spawn(cx, async move |cx| {
            let mut last_synced: Option<TrayMenuSnapshot> = None;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(25))
                    .await;

                if tray_daemon.is_stopped() {
                    break;
                }

                let events = tray_daemon.drain_events();
                let mut quit_triggered = false;

                let step_ok = cx.update(|window, cx| {
                    let Some(hud_entity) = hud_weak.upgrade() else {
                        quit_triggered = true;
                        return;
                    };

                    for ev in events {
                        match ev {
                            TrayDaemonEvent::ToggleHud => {
                                if shell_host.is_window_visible() {
                                    hide_hud_on_ui_thread(
                                        &shell_host,
                                        native_host_opt.as_ref(),
                                        &hud_entity,
                                        window,
                                        cx,
                                    );
                                } else {
                                    show_hud_on_ui_thread(
                                        &shell_host,
                                        native_host_opt.as_ref(),
                                        &hud_entity,
                                        window,
                                        cx,
                                    );
                                }
                            }
                            TrayDaemonEvent::ShowHud => {
                                if !shell_host.is_window_visible() {
                                    show_hud_on_ui_thread(
                                        &shell_host,
                                        native_host_opt.as_ref(),
                                        &hud_entity,
                                        window,
                                        cx,
                                    );
                                }
                            }
                            TrayDaemonEvent::HideHud => {
                                if shell_host.is_window_visible() {
                                    hide_hud_on_ui_thread(
                                        &shell_host,
                                        native_host_opt.as_ref(),
                                        &hud_entity,
                                        window,
                                        cx,
                                    );
                                }
                            }
                            TrayDaemonEvent::ToggleDensity => {
                                hud_entity.update(cx, |view, cx| {
                                    let target = match view.snapshot().density {
                                        WindowDensity::Normal => WindowDensity::Mini,
                                        WindowDensity::Mini => WindowDensity::Normal,
                                    };
                                    view.dispatch_intent(
                                        PresenterAction::SetWindowDensity(target),
                                        window,
                                        cx,
                                    );
                                });
                            }
                            TrayDaemonEvent::TogglePauseRecording => {
                                if manager.is_paused() {
                                    manager.resume();
                                } else {
                                    manager.pause();
                                }
                            }
                            TrayDaemonEvent::LockApp => {
                                if can_lock {
                                    app_lock.lock();
                                    hide_hud_on_ui_thread(
                                        &shell_host,
                                        native_host_opt.as_ref(),
                                        &hud_entity,
                                        window,
                                        cx,
                                    );
                                }
                            }
                            TrayDaemonEvent::OpenSettings => {
                                if let Some(ref handles) = settings_handles {
                                    handles.open_or_focus(cx);
                                }
                            }
                            TrayDaemonEvent::QuitApp => {
                                shell_host.request_exit();
                                tray_daemon.shutdown();
                                qollect_core::platform::stop_platform_clipboard_listener();
                                let mgr_for_shutdown = Arc::clone(&manager);
                                qollect_core::async_rt::block_on(async move {
                                    mgr_for_shutdown.prepare_shutdown().await;
                                });
                                let db_path = manager.data_dir().join("qollect.db");
                                if let Err(err) = qollect_core::core::db_obfuscate::obfuscate_db(&db_path) {
                                    eprintln!("[qollect-gpui] DB obfuscate on exit warning: {err}");
                                }
                                qollect_core::crash_log::record_lifecycle_event(
                                    "SHUTDOWN",
                                    "qollect-gpui graceful exit",
                                );
                                on_quit(window, cx);
                                quit_triggered = true;
                                return;
                            }
                        }
                    }

                    let snap = hud_entity.read(cx).snapshot();
                    let live_hotkey_label =
                        tray_daemon.current_hotkey_label().or_else(|| hotkey_label.clone());
                    let next_menu = TrayMenuSnapshot {
                        language: snap.language.clone(),
                        hotkey_label: live_hotkey_label,
                        is_hud_visible: shell_host.is_window_visible(),
                        is_paused: manager.is_paused(),
                        is_mini_density: snap.density == WindowDensity::Mini,
                        can_lock,
                    };
                    if last_synced.as_ref() != Some(&next_menu) {
                        tray_daemon.sync_tray_state(next_menu.clone());
                        last_synced = Some(next_menu);
                    }
                });

                if step_ok.is_err() || quit_triggered {
                    break;
                }
            }
        })
        .detach();
}

fn show_hud_on_ui_thread(
    shell_host: &Arc<dyn HudShellHost>,
    native_host_opt: Option<&Arc<NativeShellHost>>,
    hud: &Entity<QollectHudView>,
    window: &mut Window,
    cx: &mut App,
) {
    let density = hud.read(cx).snapshot().density;
    if let Some(native_host) = native_host_opt {
        native_host.show_window_near_cursor(window, density);
    } else {
        shell_host.on_show_window();
        let (w, h) = window_size_for_density(density);
        window.resize(size(px(w), px(h)));
    }
    hud.update(cx, |view, cx| {
        view.dispatch_intent(PresenterAction::SetPanelVisible(true), window, cx);
    });
}

fn hide_hud_on_ui_thread(
    shell_host: &Arc<dyn HudShellHost>,
    native_host_opt: Option<&Arc<NativeShellHost>>,
    hud: &Entity<QollectHudView>,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(native_host) = native_host_opt {
        native_host.hide_window_to_tray(true);
    } else {
        shell_host.on_hide_window();
    }
    hud.update(cx, |view, cx| {
        view.dispatch_intent(PresenterAction::SetPanelVisible(false), window, cx);
    });
}
