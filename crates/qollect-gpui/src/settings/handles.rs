//! Runtime handle & on-demand window lifecycle controller for `SettingsWindowView`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, TitlebarOptions, WindowBackgroundAppearance,
    WindowBounds, WindowKind, WindowOptions, px, size,
};
use parking_lot::Mutex;
use qollect_presenter::{
    Locale, QollectPresenter, SettingsPresenter, UpdateCheckResult, UpdateDownloadProgress,
    UpdateManifestDto, settings_text,
};

use super::{SETTINGS_WINDOW_HEIGHT, SETTINGS_WINDOW_WIDTH, SettingsWindowView};

#[derive(Debug, Clone, Default)]
pub struct UpdateDownloadState {
    pub downloading: bool,
    pub progress: Option<(u64, Option<u64>)>,
    pub status: Option<String>,
    pub error: Option<String>,
}

#[derive(Clone)]
pub struct SettingsRuntimeHandles {
    pub presenter: Arc<QollectPresenter>,
    settings: SettingsPresenter,
    available_update: Arc<Mutex<Option<UpdateManifestDto>>>,
    update_state: Arc<Mutex<UpdateDownloadState>>,
    active_window: Arc<Mutex<Option<AnyWindowHandle>>>,
    opening: Arc<AtomicBool>,
    returning_to_hud: Arc<AtomicBool>,
    hud_window: Arc<Mutex<Option<AnyWindowHandle>>>,
    auto_update_enabled: Arc<AtomicBool>,
    update_check_started: Arc<AtomicBool>,
}

impl SettingsRuntimeHandles {
    pub fn new(presenter: Arc<QollectPresenter>) -> Self {
        let settings = presenter.settings();
        Self {
            presenter,
            settings,
            available_update: Arc::new(Mutex::new(None)),
            update_state: Arc::new(Mutex::new(UpdateDownloadState::default())),
            active_window: Arc::new(Mutex::new(None)),
            opening: Arc::new(AtomicBool::new(false)),
            returning_to_hud: Arc::new(AtomicBool::new(false)),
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

    pub fn update_download_state(&self) -> UpdateDownloadState {
        self.update_state.lock().clone()
    }

    /// Run update download/verify/install on the app-level executor so closing
    /// Settings mid-download never cancels progress reporting or installer launch.
    pub fn start_update_download(&self, locale: Locale, cx: &mut App) {
        let Some(manifest) = self.available_update() else {
            return;
        };
        {
            let mut st = self.update_state.lock();
            if st.downloading {
                return;
            }
            st.downloading = true;
            st.error = None;
            st.progress = Some((0, None));
            st.status = Some(settings_text(locale).status_downloading_update.into());
        }
        cx.refresh_windows();

        let shared_prog = Arc::new(Mutex::new((0u64, None::<u64>)));
        let prog_reader = Arc::clone(&shared_prog);
        let prog_writer = Arc::clone(&shared_prog);
        let done_flag = Arc::new(AtomicBool::new(false));
        let done_poll = Arc::clone(&done_flag);
        let state_poll = Arc::clone(&self.update_state);
        cx.spawn(async move |cx| {
            while !done_poll.load(Ordering::Relaxed) {
                cx.background_executor().timer(Duration::from_millis(120)).await;
                let snap = *prog_reader.lock();
                state_poll.lock().progress = Some(snap);
                let _ = cx.update(|cx| cx.refresh_windows());
            }
        })
        .detach();

        let settings = self.settings.clone();
        let settings_install = settings.clone();
        let state_done = Arc::clone(&self.update_state);
        cx.spawn(async move |cx| {
            let res = settings
                .download_and_verify_update_async(
                    manifest,
                    move |p: UpdateDownloadProgress| {
                        *prog_writer.lock() = (p.downloaded_bytes, p.total_bytes);
                    },
                )
                .await;
            done_flag.store(true, Ordering::Relaxed);
            {
                let s = settings_text(locale);
                let mut st = state_done.lock();
                st.downloading = false;
                match res {
                    Ok(exe_path) => {
                        st.status = Some(s.status_installing_update.into());
                        if let Err(err) = settings_install.launch_installer_and_quit(&exe_path) {
                            st.error = Some(err);
                            st.status = None;
                        }
                    }
                    Err(err) => {
                        st.error = Some(format!("{} ({})", s.toast_update_dl_failed, err.localized(locale)));
                        st.status = None;
                    }
                }
            }
            let _ = cx.update(|cx| cx.refresh_windows());
        })
        .detach();
    }

    pub fn bind_hud_window(&self, handle: AnyWindowHandle) {
        *self.hud_window.lock() = Some(handle);
    }

    pub fn is_open(&self) -> bool {
        self.opening.load(Ordering::SeqCst)
            || self.returning_to_hud.load(Ordering::SeqCst)
            || self.active_window.lock().is_some()
    }

    pub(super) fn schedule_return_to_hud(&self, cx: &mut App) {
        self.returning_to_hud.store(true, Ordering::SeqCst);
        let handles = self.clone();
        cx.defer(move |cx| {
            handles.activate_hud_window(cx);
            handles.returning_to_hud.store(false, Ordering::SeqCst);
        });
    }

    pub fn activate_hud_window(&self, cx: &mut App) {
        if !self.presenter.snapshot().is_panel_visible {
            return;
        }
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
        let settings = self.settings.clone();
        let active_slot = Arc::clone(&self.active_window);
        let opening_flag = Arc::clone(&self.opening);
        cx.spawn(async move |cx| {
            struct OpeningGuard(Arc<AtomicBool>);
            impl Drop for OpeningGuard {
                fn drop(&mut self) { self.0.store(false, Ordering::SeqCst); }
            }
            let _guard = OpeningGuard(Arc::clone(&opening_flag));
            let snap = settings.load_snapshot_async().await;
            let open_res = cx.update(|cx| {
                if let Some(existing) = *active_slot.lock() {
                    if cx.update_window(existing, |_, w, _| w.activate_window()).is_ok() {
                        return None;
                    }
                    *active_slot.lock() = None;
                }
                let s = crate::theme::ui_scale_factor(snap.ui_scale_pct);
                let (tw, th) = (
                    crate::theme::scale_px(SETTINGS_WINDOW_WIDTH, s),
                    crate::theme::scale_px(SETTINGS_WINDOW_HEIGHT, s),
                );
                let (win_w, win_h) = cx.primary_display().map_or((tw, th), |disp| {
                    let db = disp.visible_bounds();
                    crate::host::clamp_window_size_to_work_area(tw, th, f32::from(db.size.width), f32::from(db.size.height), 450.0, 324.0, 48.0)
                });
                let bounds = Bounds::centered(None, size(px(win_w), px(win_h)), cx);
                let title_str = settings_text(Locale::from_tag(&snap.general.language)).window_title;
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(450.), px(324.))),
                    titlebar: Some(TitlebarOptions {
                        title: Some(title_str.into()),
                        appears_transparent: false,
                        ..Default::default()
                    }),
                    window_background: WindowBackgroundAppearance::Opaque,
                    kind: WindowKind::Normal,
                    focus: true, show: true, is_movable: true, is_resizable: true, is_minimizable: true,
                    app_id: Some(crate::APP_IDENTIFIER.to_string()),
                    ..WindowOptions::default()
                };
                let active_win = Arc::clone(&active_slot);
                Some(gpui_kit::open_window(options, cx, move |window, cx| {
                    crate::host::apply_window_rounding_for_gpui_window(window, cx.theme().is_dark());
                    let my_handle = window.window_handle();
                    *active_win.lock() = Some(my_handle);
                    let slot_close = Arc::clone(&active_win);
                    let handles_close = handles.clone();
                    let view = cx.new(|cx| SettingsWindowView::with_snapshot(handles, snap, my_handle, window, cx));
                    let view_close = view.downgrade();
                    window.on_window_should_close(cx, move |window, cx| {
                        let allow = view_close
                            .update(cx, |v, cx| v.request_close_with_dirty_guard(window, cx))
                            .unwrap_or(true);
                        if !allow {
                            return false;
                        }
                        let _ = view_close.update(cx, |v, _| v.cancel_shortcut_recording());
                        let mut slot = slot_close.lock();
                        if *slot == Some(my_handle) { *slot = None; }
                        handles_close.schedule_return_to_hud(cx);
                        true
                    });
                    view
                }))
            });
            if let Some(task) = open_res && let Err(err) = task.await {
                eprintln!("[qollect-gpui] failed to open settings window: {err}");
            }
        })
        .detach();
    }
}

#[cfg(test)]
impl SettingsRuntimeHandles {
    pub(crate) fn set_update_progress_for_test(&self, progress: Option<(u64, Option<u64>)>) {
        self.update_state.lock().progress = progress;
    }
}
