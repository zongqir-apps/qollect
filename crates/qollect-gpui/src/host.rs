use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::Arc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{App, AppContext as _, Entity, Window, px, size};
use qollect_host::{
    TrayDaemonEvent, TrayDaemonHandle, TrayMenuSnapshot, apply_win32_rounded_corners,
    bind_hud_event_sink, hide_win32_hwnd, hud_lifecycle_epoch, hud_lifecycle_explicit_hide,
    hud_lifecycle_explicit_show, hud_lifecycle_is_visible, hud_lifecycle_try_blur_hide,
    hud_window_corner_radius_px, init_hud_lifecycle, is_win32_autostart_enabled,
    is_win32_hwnd_visible_or_unbound, launch_silent_windows_installer, parse_global_hotkey,
    record_external_active_window, register_hud_hwnd_and_install_guard_themed,
    resolve_startup_hotkey, set_hud_resize_bounds_logical, set_hud_target_logical_size,
    set_win32_autostart, set_win32_hwnd_always_on_top, trim_process_heap, trim_win32_working_set,
};
pub use qollect_host::{NativeDragBadgeTone, exceeded_drag_threshold};
pub use qollect_presenter::{
    DEEP_IDLE_MEMORY_TRIM_DELAY, IDLE_MEMORY_TRIM_DELAY, WORKING_SET_EMPTY_IDLE_DELAY,
};
use qollect_presenter::{
    PresenterAction, QollectPresenter, SystemIntegrationPort, wait_event_or_watch,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::hud_view::QollectHudView;
use crate::settings::SettingsRuntimeHandles;

const AUTOSTART_REG_NAME: &str = "Qollect";

/// Production Win32/OS implementation of [`SystemIntegrationPort`] owned by the shell host.
pub struct NativeSystemIntegrationPort {
    tray_daemon: Option<TrayDaemonHandle>,
}

impl NativeSystemIntegrationPort {
    pub fn new(tray_daemon: Option<TrayDaemonHandle>) -> Self {
        Self { tray_daemon }
    }
}

impl SystemIntegrationPort for NativeSystemIntegrationPort {
    fn has_native_autostart(&self) -> bool { cfg!(target_os = "windows") }
    fn is_autostart_enabled(&self) -> bool { is_win32_autostart_enabled(AUTOSTART_REG_NAME) }
    fn set_autostart(&self, enabled: bool) -> Result<(), String> {
        set_win32_autostart(AUTOSTART_REG_NAME, enabled, "--minimized")
    }
    fn parse_and_validate_hotkey(&self, raw: &str) -> Result<String, String> {
        parse_global_hotkey(raw).map(|parsed| parsed.canonical)
    }
    fn rebind_global_hotkey(&self, enabled: bool, shortcut: &str) -> Result<(), String> {
        let Some(ref daemon) = self.tray_daemon else { return Ok(()); };
        let parsed = resolve_startup_hotkey(enabled, shortcut);
        if enabled && parsed.is_none() {
            return Err(format!("Unsupported shortcut: {shortcut}"));
        }
        daemon.rebind_hotkey_sync(parsed)
    }
    fn suspend_global_hotkey(&self) {
        if let Some(ref daemon) = self.tray_daemon { let _ = daemon.rebind_hotkey_sync(None); }
    }
    fn restore_global_hotkey(&self, enabled: bool, shortcut: &str) {
        if let Some(ref daemon) = self.tray_daemon {
            let _ = daemon.rebind_hotkey_sync(resolve_startup_hotkey(enabled, shortcut));
        }
    }
    fn launch_installer_and_quit(&self, installer_path: &Path) -> Result<(), String> {
        launch_silent_windows_installer(installer_path)?;
        if let Some(ref daemon) = self.tray_daemon { daemon.request_graceful_quit(); }
        Ok(())
    }
    fn window_corner_radius_px(&self) -> f32 { hud_window_corner_radius_px() }
    fn prefers_reduced_motion(&self) -> bool { qollect_host::prefers_reduced_motion() }
    fn set_hud_position_mode(&self, mode: &str) {
        qollect_host::set_hud_position_mode(qollect_host::HudPositionMode::from_str_lossy(mode));
    }
    fn record_last_hud_position(&self, x: i32, y: i32) {
        qollect_host::record_last_hud_position(x, y);
    }
    fn last_hud_position(&self) -> Option<(i32, i32)> {
        qollect_host::last_hud_position()
    }
    fn trim_process_heap(&self) { trim_process_heap(); }
    fn trim_working_set(&self) { trim_win32_working_set(); }
}

pub const DEFAULT_HUD_WIDTH_PX: f32 = 420.0;
pub const DEFAULT_HUD_HEIGHT_PX: f32 = 540.0;
pub const MIN_HUD_WIDTH_PX: f32 = 300.0;
pub const MAX_HUD_WIDTH_PX: f32 = 960.0;
pub const MIN_HUD_HEIGHT_PX: f32 = 390.0;
pub const MAX_HUD_HEIGHT_PX: f32 = 900.0;

pub fn resolve_hud_window_size(
    saved_width: Option<f32>,
    saved_height: Option<f32>,
) -> (f32, f32) {
    resolve_hud_window_size_scaled(saved_width, saved_height, 1.0)
}

/// Scale the resolved 100%-base HUD window dimensions by `ui_scale` (`0.90..=1.35`).
pub fn resolve_hud_window_size_scaled(
    base_width: Option<f32>,
    base_height: Option<f32>,
    ui_scale: f32,
) -> (f32, f32) {
    let s = ui_scale.clamp(0.90, 1.35);
    let bw = base_width.unwrap_or(DEFAULT_HUD_WIDTH_PX).clamp(MIN_HUD_WIDTH_PX, MAX_HUD_WIDTH_PX);
    let bh = base_height.unwrap_or(DEFAULT_HUD_HEIGHT_PX).clamp(MIN_HUD_HEIGHT_PX, MAX_HUD_HEIGHT_PX);
    ((bw * s).round(), (bh * s).round())
}

/// Clamp logical `(win_w, win_h)` to a display work area with margin, never below `(min_w, min_h)`.
pub fn clamp_window_size_to_work_area(win_w: f32, win_h: f32, work_w: f32, work_h: f32, min_w: f32, min_h: f32, margin: f32) -> (f32, f32) {
    (win_w.min((work_w - margin).max(min_w)), win_h.min((work_h - margin).max(min_h)))
}

/// Resolve logical window dimensions for `show_window`; cross-scale or uninitialized viewports restore saved base size.
pub fn resolve_show_hud_window_size(cur_w: f32, cur_h: f32, saved_w: Option<f32>, saved_h: Option<f32>) -> (f32, f32) {
    resolve_show_hud_window_size_scaled(cur_w, cur_h, saved_w, saved_h, 1.0, 1.0)
}

pub fn resolve_show_hud_window_size_scaled(
    cur_w: f32, cur_h: f32, saved_base_w: Option<f32>, saved_base_h: Option<f32>, viewport_scale: f32, target_scale: f32,
) -> (f32, f32) {
    let (ts, vs) = (target_scale.clamp(0.90, 1.35), viewport_scale.clamp(0.90, 1.35));
    let (base_cur_w, base_cur_h) = (cur_w / ts, cur_h / ts);
    // Allow 2 DIP DPI-rounding tolerance around the minimum boundary before clamping.
    let valid = (vs - ts).abs() < 0.001
        && base_cur_w >= MIN_HUD_WIDTH_PX - 2.0
        && base_cur_h >= MIN_HUD_HEIGHT_PX - 2.0;
    resolve_hud_window_size_scaled(valid.then_some(base_cur_w).or(saved_base_w), valid.then_some(base_cur_h).or(saved_base_h), ts)
}

fn sync_hud_resize_bounds_for_scale(ui_scale_pct: u8) {
    let s = crate::theme::ui_scale_factor(ui_scale_pct);
    set_hud_resize_bounds_logical(
        (MIN_HUD_WIDTH_PX * s).round() as i32,
        (MIN_HUD_HEIGHT_PX * s).round() as i32,
        (MAX_HUD_WIDTH_PX * s).round() as i32,
        (MAX_HUD_HEIGHT_PX * s).round() as i32,
    );
}

/// Platform window/focus side-effect adapter invoked when `QollectPresenter` emits `ShellEffect`s.
pub trait HudShellHost: Send + Sync + 'static {
    fn on_before_show_hud(&self) {}
    fn on_show_window(&self) {}
    fn on_hide_window(&self);
    fn on_prepare_foreground_auto_paste(&self) {}
    fn on_trigger_foreground_auto_paste(&self);
    fn set_always_on_top(&self, _always_on_top: bool) {}
    fn is_always_on_top(&self) -> bool {
        false
    }
    fn clamp_to_work_area(&self, _logical_w: f32, _logical_h: f32) {}
    /// Returns `true` when backed by a bound native Win32 HWND that performs atomic
    /// move+resize via `resize_and_clamp_native` (which MUST run outside GPUI's `App` borrow).
    fn supports_native_resize(&self) -> bool {
        false
    }
    /// Atomically resize and clamp the native OS window when backed by a bound Win32 HWND.
    /// Must only be invoked on the UI thread outside GPUI's `App::borrow_mut()` scope so
    /// Win32's synchronous `WM_SIZE`/`WM_MOVE` callbacks cleanly update `Window.viewport_size`.
    fn resize_and_clamp_native(&self, _logical_w: f32, _logical_h: f32) -> bool {
        false
    }
    fn update_target_logical_size(&self, _logical_w: f32, _logical_h: f32) {}
    fn record_applied_scale_pct(&self, _pct: u8) {}
    fn try_blur_auto_hide(&self, _blocked_by_ui: bool) -> bool {
        false
    }
    fn is_window_visible(&self) -> bool {
        true
    }
    fn is_native_hud_visible(&self) -> bool {
        false
    }
    fn is_exit_requested(&self) -> bool { false }
    fn request_exit(&self) {}
    fn transparent_shadow_pad_dip(&self) -> f32 { 0.0 }
    fn request_native_drag(&self, _data: qollect_presenter::ResolvedDragData, _badge_tone: NativeDragBadgeTone) -> bool { false }
    fn is_native_drag_active(&self) -> bool { false }
}

/// Production warm-window lifecycle controller (`SW_HIDE` / `SW_SHOW` + `SetWindowPos` near cursor
/// + `on_window_should_close` tray residency; idle RAM trim is owned by `QollectPresenter`).
pub struct NativeShellHost {
    presenter: Arc<QollectPresenter>,
    native_hwnd: AtomicUsize,
    always_on_top: AtomicBool,
    visible: AtomicBool,
    exit_requested: AtomicBool,
    applied_scale_pct: AtomicU8,
}

/// Apply Win32 rounded corners + soft border tint to any GPUI window (HUD or Settings).
pub fn apply_window_rounding_for_gpui_window(window: &Window, is_dark: bool) {
    if let Ok(wh) = HasWindowHandle::window_handle(window) {
        if let RawWindowHandle::Win32(win32) = wh.as_raw() {
            apply_win32_rounded_corners(win32.hwnd.get() as usize, is_dark);
        }
    }
}

/// Refresh Win32 rounded corners + dark-mode frame tint for a non-HUD window (e.g. Settings)
/// during a live theme switch; skips the HUD HWND already updated by `apply_macos_theme_overrides`.
pub fn apply_window_rounding_for_secondary_window(window: &Window, is_dark: bool) {
    if let Ok(wh) = HasWindowHandle::window_handle(window) {
        if let RawWindowHandle::Win32(win32) = wh.as_raw() {
            let raw = win32.hwnd.get() as usize;
            if raw != 0 && raw != qollect_host::registered_hud_hwnd() {
                apply_win32_rounded_corners(raw, is_dark);
            }
        }
    }
}

impl NativeShellHost {
    pub fn new(presenter: Arc<QollectPresenter>, initial_visible: bool) -> Arc<Self> {
        let initial_scale_pct = presenter.snapshot().ui_scale_pct;
        init_hud_lifecycle(initial_visible, DEFAULT_HUD_WIDTH_PX as i32, DEFAULT_HUD_HEIGHT_PX as i32);
        Arc::new(Self {
            presenter,
            native_hwnd: AtomicUsize::new(0),
            always_on_top: AtomicBool::new(false),
            visible: AtomicBool::new(initial_visible),
            exit_requested: AtomicBool::new(false),
            applied_scale_pct: AtomicU8::new(initial_scale_pct),
        })
    }

    /// Capture the native Win32 `HWND`, install the UI-thread hotkey/lifecycle WndProc guard,
    /// and bind the tray daemon's `mpsc` event sender.
    pub fn bind_gpui_window(
        &self,
        window: &Window,
        initial_w: f32,
        initial_h: f32,
        is_dark: bool,
        tray_daemon: &TrayDaemonHandle,
    ) {
        let initial_visible = self.visible.load(Ordering::SeqCst);
        let init_scale_pct = self.presenter.snapshot().ui_scale_pct;
        self.applied_scale_pct.store(init_scale_pct, Ordering::SeqCst);
        sync_hud_resize_bounds_for_scale(init_scale_pct);
        init_hud_lifecycle(initial_visible, initial_w.round() as i32, initial_h.round() as i32);
        if let Ok(wh) = HasWindowHandle::window_handle(window) {
            if let RawWindowHandle::Win32(win32) = wh.as_raw() {
                let raw = win32.hwnd.get() as usize;
                self.native_hwnd.store(raw, Ordering::SeqCst);
                register_hud_hwnd_and_install_guard_themed(raw, is_dark);
                if !initial_visible {
                    hide_win32_hwnd(raw, true);
                }
            }
        }
        bind_hud_event_sink(tray_daemon);
    }

    pub fn native_hwnd(&self) -> usize {
        self.native_hwnd.load(Ordering::SeqCst)
    }

    /// True only when the unified lifecycle state AND (if bound on Windows) OS `HWND` visibility agree.
    pub fn is_effectively_visible(&self) -> bool {
        hud_lifecycle_is_visible() && is_win32_hwnd_visible_or_unbound(self.native_hwnd())
    }

    pub fn on_synced_hidden_from_host(&self) {
        self.visible.store(false, Ordering::SeqCst);
        self.presenter.arm_idle_memory_trim();
    }

    /// Instantly surface the warm HUD centered slightly above vertical center via UI-thread
    /// Win32 APIs (zero synthetic Alt keys, zero async `window.resize()` race on Windows).
    pub fn show_window(self: &Arc<Self>, window: &mut Window, cx: &mut App) {
        self.on_show_window();
        let vp = window.viewport_size();
        let pad2 = self.transparent_shadow_pad_dip() * 2.0;
        let (cur_w, cur_h) = ((f32::from(vp.width) - pad2).max(0.0), (f32::from(vp.height) - pad2).max(0.0));
        let prefs = self.presenter.load_ui_prefs();
        let target_pct = qollect_presenter::normalize_ui_scale_pct(prefs.ui_scale_pct.unwrap_or(qollect_presenter::DEFAULT_UI_SCALE_PCT));
        sync_hud_resize_bounds_for_scale(target_pct);
        let (scale, prev_scale) = (crate::theme::ui_scale_factor(target_pct), crate::theme::ui_scale_factor(self.applied_scale_pct.swap(target_pct, Ordering::SeqCst)));
        let (win_w, win_h) = resolve_show_hud_window_size_scaled(cur_w, cur_h, prefs.normal_width, prefs.normal_height, prev_scale, scale);
        set_hud_target_logical_size(win_w.round() as i32, win_h.round() as i32);
        #[cfg(target_os = "windows")]
        {
            let host = Arc::clone(self);
            let win_handle = Window::window_handle(window);
            cx.spawn(async move |cx| {
                if !host.visible.load(Ordering::SeqCst) {
                    return;
                }
                // Run Win32 SetWindowPos outside GPUI's active App::borrow_mut() scope so
                // synchronous WM_SIZE / WM_MOVE / WM_DPICHANGED callbacks cleanly update
                // Window.viewport_size and Window.scale_factor.
                let _ = hud_lifecycle_explicit_show();
                let _ = cx.update_window(win_handle, |_, window, cx| {
                    window.bounds_changed(cx);
                });
            })
            .detach();
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = cx;
            let _ = hud_lifecycle_explicit_show();
            if (cur_w - win_w).abs() > 1.0 || (cur_h - win_h).abs() > 1.0 {
                window.resize(size(px(win_w), px(win_h)));
            }
            window.activate_window();
        }
    }
}

impl HudShellHost for NativeShellHost {
    fn on_before_show_hud(&self) {
        record_external_active_window();
    }

    fn on_show_window(&self) {
        self.visible.store(true, Ordering::SeqCst);
        self.presenter.cancel_idle_memory_trim();
    }

    fn on_hide_window(&self) {
        self.visible.store(false, Ordering::SeqCst);
        let _ = hud_lifecycle_explicit_hide();
        self.presenter.arm_idle_memory_trim();
    }

    fn try_blur_auto_hide(&self, blocked_by_ui: bool) -> bool {
        if hud_lifecycle_try_blur_hide(blocked_by_ui).is_some() {
            self.visible.store(false, Ordering::SeqCst);
            self.presenter.arm_idle_memory_trim();
            true
        } else {
            false
        }
    }

    fn update_target_logical_size(&self, logical_w: f32, logical_h: f32) {
        set_hud_target_logical_size(logical_w.round() as i32, logical_h.round() as i32);
    }

    fn record_applied_scale_pct(&self, pct: u8) {
        let norm = qollect_presenter::normalize_ui_scale_pct(pct);
        self.applied_scale_pct.store(norm, Ordering::SeqCst);
        sync_hud_resize_bounds_for_scale(norm);
    }

    fn on_prepare_foreground_auto_paste(&self) {
        qollect_host::prepare_foreground_auto_paste();
    }

    fn on_trigger_foreground_auto_paste(&self) {
        qollect_host::spawn_foreground_auto_paste();
    }

    fn set_always_on_top(&self, always_on_top: bool) {
        self.always_on_top.store(always_on_top, Ordering::SeqCst);
        set_win32_hwnd_always_on_top(self.native_hwnd.load(Ordering::SeqCst), always_on_top);
    }

    fn clamp_to_work_area(&self, logical_w: f32, logical_h: f32) {
        qollect_host::clamp_win32_hwnd_to_work_area(
            self.native_hwnd.load(Ordering::SeqCst),
            logical_w.round() as i32,
            logical_h.round() as i32,
        );
    }

    fn supports_native_resize(&self) -> bool {
        cfg!(target_os = "windows") && self.native_hwnd.load(Ordering::SeqCst) != 0
    }

    fn resize_and_clamp_native(&self, logical_w: f32, logical_h: f32) -> bool {
        let hwnd = self.native_hwnd.load(Ordering::SeqCst);
        if cfg!(target_os = "windows") && hwnd != 0 {
            qollect_host::clamp_win32_hwnd_to_work_area(
                hwnd,
                logical_w.round() as i32,
                logical_h.round() as i32,
            );
            true
        } else {
            false
        }
    }

    fn request_native_drag(&self, data: qollect_presenter::ResolvedDragData, badge_tone: NativeDragBadgeTone) -> bool {
        let hwnd = self.native_hwnd.load(Ordering::SeqCst);
        let payload = match data {
            qollect_presenter::ResolvedDragData::Text { plain, html, url } => qollect_host::NativeDragPayload::Text { plain, html, url },
            qollect_presenter::ResolvedDragData::Files(paths) => qollect_host::NativeDragPayload::Files(paths),
        };
        cfg!(target_os = "windows") && hwnd != 0 && qollect_host::request_native_drag_out(hwnd, qollect_host::NativeDragRequest { payload, badge_tone })
    }
    fn is_native_drag_active(&self) -> bool { qollect_host::is_native_drag_active() }

    fn is_always_on_top(&self) -> bool {
        self.always_on_top.load(Ordering::SeqCst)
    }

    fn is_window_visible(&self) -> bool {
        self.is_effectively_visible()
    }

    fn is_native_hud_visible(&self) -> bool {
        hud_lifecycle_is_visible()
    }

    fn is_exit_requested(&self) -> bool {
        self.exit_requested.load(Ordering::SeqCst)
    }

    fn request_exit(&self) { self.exit_requested.store(true, Ordering::SeqCst); }
    fn transparent_shadow_pad_dip(&self) -> f32 {
        if cfg!(target_os = "windows") { qollect_host::HUD_SHADOW_PAD_DIP } else { 0.0 }
    }
}

/// Wire a warm GPUI `QollectHudView` window to close-interception (`SW_HIDE` to tray) and
/// foreground polling of `TrayDaemonEvent`s (`WM_HOTKEY` toggle, tray show/hide, density switch,
/// pause/resume recording, and WAL-flushing quit).
#[allow(clippy::too_many_arguments)]
pub fn attach_resident_daemon_coordinator(
    window: &mut Window,
    hud: Entity<QollectHudView>,
    shell_host: Arc<dyn HudShellHost>,
    native_host_opt: Option<Arc<NativeShellHost>>,
    hotkey_label: Option<String>,
    tray_daemon: TrayDaemonHandle,
    settings_handles: Option<SettingsRuntimeHandles>,
    on_quit: Rc<dyn Fn(&mut Window, &mut App)>,
    cx: &mut App,
) {
    let _ = hotkey_label;
    if let Some(ref native_host) = native_host_opt {
        let vp = window.viewport_size();
        let (def_w, def_h) = (DEFAULT_HUD_WIDTH_PX, DEFAULT_HUD_HEIGHT_PX);
        let pad2 = native_host.transparent_shadow_pad_dip() * 2.0;
        let (w, h) = ((f32::from(vp.width) - pad2).max(0.0), (f32::from(vp.height) - pad2).max(0.0));
        native_host.bind_gpui_window(
            window,
            if w >= 200.0 { w } else { def_w },
            if h >= 200.0 { h } else { def_h },
            cx.theme().is_dark(),
            &tray_daemon,
        );
        apply_window_rounding_for_gpui_window(window, cx.theme().is_dark());
        let settings_for_blur = settings_handles.clone();
        hud.update(cx, |view, cx| {
            view.enable_blur_auto_hide(settings_for_blur, window, cx);
        });
    }

    let host_for_close = Arc::clone(&shell_host);
    let hud_for_close = hud.downgrade();
    let tray_for_close = tray_daemon.clone();
    window.on_window_should_close(cx, move |window, cx| {
        if host_for_close.is_exit_requested() {
            return true;
        }
        host_for_close.on_hide_window();
        let _ = hud_for_close.update(cx, |view, cx| {
            view.dispatch_intent(PresenterAction::SetPanelVisible(false), window, cx);
        });
        tray_for_close.wake_coordinator();
        false
    });

    let hud_weak = hud.downgrade();
    let hud_window = Window::window_handle(window);
    let presenter_for_sync = Arc::clone(hud.read(cx).presenter());
    let mut presenter_watch = presenter_for_sync.subscribe();
    let _ = presenter_watch.borrow_and_update();
    // App-level coordinator loop backed by cancel-safe mpsc events + presenter watch.
    cx.spawn(async move |cx| {
        let mut last_synced: Option<TrayMenuSnapshot> = None;
        let mut last_capture_seq: u64 = 0;
        let mut pending_event: Option<TrayDaemonEvent> = None;
        loop {
            let mut events = tray_daemon.drain_events();
            if let Some(ev) = pending_event.take() {
                events.insert(0, ev);
            }
            let mut quit_triggered = false;

            cx.update(|cx| {
                let mut hud_missing = false;
                let update_hud = |cx: &mut App, f: &mut dyn FnMut(&Entity<QollectHudView>, &mut Window, &mut App)| -> bool {
                    let res = cx.update_window(hud_window, |_, w, cx| {
                        let Some(e) = hud_weak.upgrade() else { return false; };
                        f(&e, w, cx);
                        true
                    });
                    matches!(res, Ok(true))
                };
                for ev in events {
                    let ok = match ev {
                        TrayDaemonEvent::SyncTray => true,
                        TrayDaemonEvent::HudShownSync { epoch } if epoch == hud_lifecycle_epoch() => {
                            update_hud(cx, &mut |e, w, cx| {
                                shell_host.on_show_window();
                                if let Some(h) = settings_handles.as_ref() { h.trigger_deferred_update_check_once(cx); }
                                e.update(cx, |v, cx| { v.mark_shown_now(); v.focus_search_box_for_wake(w, cx); v.dispatch_intent(PresenterAction::SetPanelVisible(true), w, cx); });
                            })
                        }
                        TrayDaemonEvent::HudHiddenSync { epoch } if epoch == hud_lifecycle_epoch() => {
                            update_hud(cx, &mut |e, w, cx| {
                                if let Some(ref nh) = native_host_opt { nh.on_synced_hidden_from_host(); } else { shell_host.on_hide_window(); }
                                e.update(cx, |v, cx| { v.focus_root(w, cx); v.dispatch_intent(PresenterAction::SetPanelVisible(false), w, cx); });
                            })
                        }
                        TrayDaemonEvent::HudShownSync { .. } | TrayDaemonEvent::HudHiddenSync { .. } => true,
                        TrayDaemonEvent::ToggleHud => {
                            update_hud(cx, &mut |e, w, cx| {
                                if shell_host.is_window_visible() {
                                    hide_hud_on_ui_thread(&shell_host, e, w, cx);
                                } else {
                                    show_hud_on_ui_thread(&shell_host, native_host_opt.as_ref(), settings_handles.as_ref(), e, w, cx);
                                }
                            })
                        }
                        TrayDaemonEvent::ShowHud => update_hud(cx, &mut |e, w, cx| show_hud_on_ui_thread(&shell_host, native_host_opt.as_ref(), settings_handles.as_ref(), e, w, cx)),
                        TrayDaemonEvent::HideHud => update_hud(cx, &mut |e, w, cx| hide_hud_on_ui_thread(&shell_host, e, w, cx)),
                        TrayDaemonEvent::TogglePauseRecording => { presenter_for_sync.toggle_pause(); true }
                        TrayDaemonEvent::OpenSettings => { if let Some(ref h) = settings_handles { h.open_or_focus(cx); } true }
                        TrayDaemonEvent::QuitApp => {
                            shell_host.request_exit();
                            qollect_host::stop_external_window_tracker();
                            tray_daemon.shutdown();
                            presenter_for_sync.shutdown_sync();
                            let _ = cx.update_window(hud_window, |_, w, cx| on_quit(w, cx));
                            quit_triggered = true;
                            break;
                        }
                    };
                    if !ok { hud_missing = true; break; }
                }
                if hud_missing { quit_triggered = true; return; }

                let snap = presenter_for_sync.snapshot();
                if snap.latest_capture_seq != last_capture_seq {
                    last_capture_seq = snap.latest_capture_seq;
                    if last_capture_seq != 0 { tray_daemon.trigger_copy_pulse(); }
                }
                let next_menu = TrayMenuSnapshot {
                    language: snap.language.clone(),
                    hotkey_label: tray_daemon.current_hotkey_label(),
                    is_hud_visible: shell_host.is_window_visible(),
                    is_paused: presenter_for_sync.is_paused(),
                    today_count: snap.today_count,
                    has_update: settings_handles.as_ref().is_some_and(|h| h.available_update().is_some()),
                    just_copied: false,
                };
                if last_synced.as_ref() != Some(&next_menu) {
                    tray_daemon.sync_tray_state(next_menu.clone());
                    last_synced = Some(next_menu);
                }
            });

            if quit_triggered || tray_daemon.is_stopped() { break; }
            let daemon_for_wait = tray_daemon.clone();
            let mut watch = presenter_watch.clone();
            pending_event = cx.background_executor().spawn(async move {
                wait_event_or_watch(daemon_for_wait.recv_event(), async { let _ = watch.changed().await; let _ = watch.borrow_and_update(); }).await
            }).await;
            let _ = presenter_watch.borrow_and_update();
        }
    }).detach();
}

fn show_hud_on_ui_thread(
    shell_host: &Arc<dyn HudShellHost>, native_host_opt: Option<&Arc<NativeShellHost>>,
    settings_handles: Option<&SettingsRuntimeHandles>, hud: &Entity<QollectHudView>,
    window: &mut Window, cx: &mut App,
) {
    if let Some(handles) = settings_handles { handles.trigger_deferred_update_check_once(cx); }
    hud.update(cx, |v, cx| { v.mark_shown_now(); v.focus_search_box_for_wake(window, cx); });
    if let Some(nh) = native_host_opt { nh.show_window(window, cx); } else {
        shell_host.on_show_window();
        let scale = crate::theme::ui_scale_factor(hud.read(cx).snapshot().ui_scale_pct);
        let prefs = hud.read(cx).presenter().load_ui_prefs();
        let (w, h) = resolve_hud_window_size_scaled(prefs.normal_width, prefs.normal_height, scale);
        window.resize(size(px(w), px(h)));
    }
    hud.update(cx, |v, cx| v.dispatch_intent(PresenterAction::SetPanelVisible(true), window, cx));
}

fn hide_hud_on_ui_thread(
    shell_host: &Arc<dyn HudShellHost>, hud: &Entity<QollectHudView>, window: &mut Window, cx: &mut App,
) {
    hud.update(cx, |v, cx| v.focus_root(window, cx));
    shell_host.on_hide_window();
    hud.update(cx, |v, cx| v.dispatch_intent(PresenterAction::SetPanelVisible(false), window, cx));
}
