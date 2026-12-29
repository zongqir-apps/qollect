//! Runtime handle & on-demand window lifecycle controller for `SettingsWindowView`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, WindowBackgroundAppearance, WindowBounds,
    WindowKind, WindowOptions, px, size,
};
use parking_lot::Mutex;
use qollect_host::TrayDaemonHandle;
use qollect_presenter::{
    QollectPresenter, SettingsPresenter, UpdateCheckResult, UpdateManifestDto,
};

use super::{SETTINGS_WINDOW_HEIGHT, SETTINGS_WINDOW_WIDTH, SettingsWindowView};

#[derive(Clone)]
pub struct SettingsRuntimeHandles {
    pub presenter: Arc<QollectPresenter>,
    settings: SettingsPresenter,
    pub tray_daemon: Option<TrayDaemonHandle>,
    available_update: Arc<Mutex<Option<UpdateManifestDto>>>,
    active_window: Arc<Mutex<Option<AnyWindowHandle>>>,
    opening: Arc<AtomicBool>,
    hud_window: Arc<Mutex<Option<AnyWindowHandle>>>,
    auto_update_enabled: Arc<AtomicBool>,
    update_check_started: Arc<AtomicBool>,
}

impl SettingsRuntimeHandles {
    pub fn new(
        presenter: Arc<QollectPresenter>,
        tray_daemon: Option<TrayDaemonHandle>,
    ) -> Self {
        let settings = presenter.settings();
        Self {
            presenter,
            settings,
            tray_daemon,
            available_update: Arc::new(Mutex::new(None)),
            active_window: Arc::new(Mutex::new(None)),
            opening: Arc::new(AtomicBool::new(false)),
            hud_window: Arc::new(Mutex::new(None)),
            auto_update_enabled: Arc::new(AtomicBool::new(false)),
            update_check_started: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn enable_auto_update_check(&self) {
        self.auto_update_enabled.store(true, Ordering::SeqCst);
    }

    /// Trigger the silent update check once on first user reveal or Settings open
    /// (never during `--minimized` cold startup).
    pub fn trigger_deferred_update_check_once(&self, cx: &mut App) {
        if !self.auto_update_enabled.load(Ordering::SeqCst) {
            return;
        }
        if self
            .update_check_started
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        let handles = self.clone();
        let settings = self.settings.clone();
        let current_ver = env!("QOLLECT_APP_VERSION").to_string();
        cx.spawn(async move |cx| {
            let res = settings.check_for_update_async(current_ver).await;
            if let Ok(UpdateCheckResult::Available(manifest)) = res {
                handles.set_available_update(Some(manifest));
                let _ = cx.update(|cx| cx.refresh_windows());
            }
        })
        .detach();
    }

    pub fn settings(&self) -> &SettingsPresenter {
        &self.settings
    }

    pub fn available_update(&self) -> Option<UpdateManifestDto> {
        self.available_update.lock().clone()
    }

    pub fn set_available_update(&self, manifest: Option<UpdateManifestDto>) {
        *self.available_update.lock() = manifest;
    }

    pub fn bind_hud_window(&self, handle: AnyWindowHandle) {
        *self.hud_window.lock() = Some(handle);
    }

    pub fn is_open(&self) -> bool {
        self.opening.load(Ordering::SeqCst) || self.active_window.lock().is_some()
    }

    pub fn activate_hud_window(&self, cx: &mut App) {
        if let Some(hud) = *self.hud_window.lock() {
            let _ = cx.update_window(hud, |_, window, _| {
                window.activate_window();
            });
        }
    }

    pub(super) fn clear_window_slot(&self, handle: AnyWindowHandle) {
        let mut slot = self.active_window.lock();
        if *slot == Some(handle) {
            *slot = None;
        }
    }

    /// Open the independent `720×560` Settings Window on demand, or activate the existing one.
    pub fn open_or_focus(&self, cx: &mut App) {
        self.trigger_deferred_update_check_once(cx);
        if let Some(existing) = *self.active_window.lock() {
            let focused = cx
                .update_window(existing, |_, window, _| {
                    window.activate_window();
                })
                .is_ok();
            if focused {
                return;
            }
            *self.active_window.lock() = None;
        }
        if self
            .opening
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }

        let handles = self.clone();
        let bounds = Bounds::centered(
            None,
            size(px(SETTINGS_WINDOW_WIDTH), px(SETTINGS_WINDOW_HEIGHT)),
            cx,
        );
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(620.), px(460.))),
            titlebar: None,
            window_background: WindowBackgroundAppearance::Transparent,
            kind: WindowKind::Normal,
            focus: true,
            show: true,
            is_movable: true,
            is_resizable: true,
            is_minimizable: true,
            app_id: Some(crate::APP_IDENTIFIER.to_string()),
            ..WindowOptions::default()
        };

        let active_slot = Arc::clone(&self.active_window);
        let opening_flag = Arc::clone(&self.opening);
        let opening_err = Arc::clone(&self.opening);
        let task = gpui_kit::open_window(options, cx, move |window, cx| {
            crate::host::apply_window_rounding_for_gpui_window(window, cx.theme().is_dark());
            let my_handle = window.window_handle();
            *active_slot.lock() = Some(my_handle);
            opening_flag.store(false, Ordering::SeqCst);
            let slot_close = Arc::clone(&active_slot);
            let view = cx.new(|cx| SettingsWindowView::new(handles, my_handle, window, cx));
            let view_close = view.downgrade();
            window.on_window_should_close(cx, move |_, cx| {
                let _ = view_close.update(cx, |v, _| v.cancel_shortcut_recording());
                let mut slot = slot_close.lock();
                if *slot == Some(my_handle) {
                    *slot = None;
                }
                true
            });
            view
        });
        cx.spawn(async move |_| {
            if let Err(err) = task.await {
                opening_err.store(false, Ordering::SeqCst);
                eprintln!("[qollect-gpui] failed to open settings window: {err}");
            }
        })
        .detach();
    }
}
