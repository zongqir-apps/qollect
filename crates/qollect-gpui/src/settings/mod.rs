//! Independent on-demand `720×560` GPUI Settings Window (0 MB idle memory when closed).
//! Covers General, Capture, Shortcuts (live Win32 hotkey rebind), Integrations (AI, Native OCR, Collector), and Data.

mod panels;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{
    ActiveTheme as _, h_flex,
    input::{InputEvent, InputState},
    v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyWindowHandle, App, Bounds, Context, Entity, FocusHandle, KeyDownEvent, SharedString,
    Subscription, Window, WindowBackgroundAppearance, WindowBounds, WindowControlArea, WindowKind,
    WindowOptions, div, px, size,
};
use parking_lot::Mutex;
use qollect_host::{
    DEFAULT_TOGGLE_SHORTCUT, TrayDaemonHandle, is_win32_autostart_enabled, parse_global_hotkey,
    resolve_startup_hotkey, set_win32_autostart,
};
use qollect_presenter::{
    AiSaveRequest, AiSettingsDto, CollectorSaveRequest, CollectorSettingsDto, GeneralSettingsDto,
    OcrSettingsDto, QollectPresenter, SettingsPresenter, StorageSummaryDto, UpdateCheckResult,
    UpdateDownloadProgress, UpdateManifestDto,
};

use crate::theme::{DEFAULT_GLASS_OPACITY, MacHudPalette, lucide_icon, rgba_alpha};

pub const SETTINGS_WINDOW_WIDTH: f32 = 720.0;
pub const SETTINGS_WINDOW_HEIGHT: f32 = 560.0;
const AUTOSTART_REG_NAME: &str = "Qollect";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    General,
    Capture,
    Shortcuts,
    Integrations,
    Data,
    About,
}

impl SettingsTab {
    pub const ALL: [(Self, &'static str, &'static str); 6] = [
        (Self::General, "常规与行为", "sliders-horizontal"),
        (Self::Capture, "采集与感知", "radar"),
        (Self::Shortcuts, "快捷键", "keyboard"),
        (Self::Integrations, "集成与识别", "plug"),
        (Self::Data, "数据与维护", "database"),
        (Self::About, "关于与更新", "info"),
    ];
}

#[derive(Clone)]
pub struct SettingsRuntimeHandles {
    pub presenter: Arc<QollectPresenter>,
    settings: SettingsPresenter,
    pub tray_daemon: Option<TrayDaemonHandle>,
    available_update: Arc<Mutex<Option<UpdateManifestDto>>>,
    active_window: Arc<Mutex<Option<AnyWindowHandle>>>,
    opening: Arc<AtomicBool>,
    hud_window: Arc<Mutex<Option<AnyWindowHandle>>>,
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
        }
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

    /// Open the independent `720×560` Settings Window on demand, or activate the existing one.
    pub fn open_or_focus(&self, cx: &mut App) {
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

pub(super) struct SettingsWindowView {
    pub(super) handles: SettingsRuntimeHandles,
    window_handle: AnyWindowHandle,
    focus_handle: FocusHandle,
    _activation_sub: Subscription,
    pub(super) active_tab: SettingsTab,
    pub(super) general: GeneralSettingsDto,
    pub(super) autostart_actual: bool,
    pub(super) ai: AiSettingsDto,
    pub(super) ocr: OcrSettingsDto,
    pub(super) collector: CollectorSettingsDto,
    pub(super) storage: StorageSummaryDto,
    pub(super) recording_shortcut: bool,
    pub(super) clear_all_armed: bool,
    clear_all_seq: u64,
    pub(super) update_checking: bool,
    pub(super) update_downloading: bool,
    pub(super) update_progress: Option<(u64, Option<u64>)>,
    pub(super) update_status: Option<String>,
    pub(super) update_error: Option<String>,
    pub(super) toast: Option<(SharedString, bool)>,
    toast_seq: u64,
    // Form input entities
    pub(super) shortcut_input: Entity<InputState>,
    _shortcut_sub: Subscription,
    pub(super) cleanup_max_items_input: Entity<InputState>,
    pub(super) cleanup_max_days_input: Entity<InputState>,
    // AI inputs
    pub(super) ai_key: Entity<InputState>,
    pub(super) ai_model: Entity<InputState>,
    pub(super) ai_custom_url: Entity<InputState>,
    // Collector inputs
    pub(super) collector_endpoint: Entity<InputState>,
    pub(super) collector_token: Entity<InputState>,
}

const STORED_SECRET_PH: &str = "已保存密钥（留空保持不变，输入即覆盖）";

impl Drop for SettingsWindowView {
    fn drop(&mut self) {
        if self.recording_shortcut {
            self.recording_shortcut = false;
            self.restore_current_hotkey();
        }
        let mut slot = self.handles.active_window.lock();
        if *slot == Some(self.window_handle) {
            *slot = None;
        }
    }
}

impl SettingsWindowView {
    pub fn new(
        handles: SettingsRuntimeHandles,
        window_handle: AnyWindowHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let snap = handles.settings.load_snapshot_sync();
        let general = snap.general;
        let ai = snap.ai;
        let ocr = snap.ocr;
        let collector = snap.collector;
        let storage = snap.storage;

        let autostart_actual = if cfg!(target_os = "windows") {
            is_win32_autostart_enabled(AUTOSTART_REG_NAME)
        } else {
            general.autostart_enabled
        };

        let mk = |ph: &'static str, val: String, w: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| InputState::new(w, cx).placeholder(ph).default_value(val))
        };
        let mk_secret = |has_stored: bool, ph: &'static str, w: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| {
                InputState::new(w, cx)
                    .masked(true)
                    .placeholder(if has_stored { STORED_SECRET_PH } else { ph })
            })
        };

        let custom_url_init = ai.custom_base_url.clone();

        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);
        let activation_sub = cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() && this.recording_shortcut {
                this.cancel_shortcut_recording();
                cx.notify();
            }
        });
        let shortcut_input = mk("alt+x", general.toggle_window_shortcut.clone(), window, cx);
        let shortcut_sub = cx.subscribe_in(&shortcut_input, window, |this, _, ev: &InputEvent, window, cx| {
            match ev {
                InputEvent::PressEnter { .. } => this.apply_hotkey(window, cx),
                InputEvent::Focus => {
                    if this.recording_shortcut {
                        this.cancel_shortcut_recording();
                        cx.notify();
                    }
                }
                _ => {}
            }
        });

        Self {
            handles,
            window_handle,
            focus_handle,
            _activation_sub: activation_sub,
            active_tab: SettingsTab::General,
            shortcut_input,
            _shortcut_sub: shortcut_sub,
            cleanup_max_items_input: mk("50000", general.cleanup_max_items.to_string(), window, cx),
            cleanup_max_days_input: mk("90", general.cleanup_max_age_days.to_string(), window, cx),
            ai_key: mk_secret(ai.has_api_key, "API Key", window, cx),
            ai_model: mk("模型名称", ai.model.clone(), window, cx),
            ai_custom_url: mk("https://api.example.com/v1", custom_url_init, window, cx),
            collector_endpoint: mk("https://collector.example.com/ingest", collector.endpoint.clone(), window, cx),
            collector_token: mk_secret(collector.has_token, "Bearer Token", window, cx),
            general,
            autostart_actual,
            ai,
            ocr,
            collector,
            storage,
            recording_shortcut: false,
            clear_all_armed: false,
            clear_all_seq: 0,
            update_checking: false,
            update_downloading: false,
            update_progress: None,
            update_status: None,
            update_error: None,
            toast: None,
            toast_seq: 0,
        }
    }

    pub(super) fn show_toast(&mut self, msg: impl Into<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.push_toast(msg.into(), false, window, cx);
    }

    pub(super) fn show_error_toast(&mut self, msg: impl Into<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.push_toast(msg.into(), true, window, cx);
    }

    fn push_toast(&mut self, msg: String, is_error: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.toast_seq = self.toast_seq.wrapping_add(1);
        let seq = self.toast_seq;
        self.toast = Some((SharedString::from(msg), is_error));
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(2800)).await;
            let _ = this.update(cx, |view, cx| {
                if view.toast_seq == seq {
                    view.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn reset_default_hotkey(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.recording_shortcut = false;
        self.shortcut_input.update(cx, |i, cx| i.set_value(DEFAULT_TOGGLE_SHORTCUT.to_string(), window, cx));
        self.apply_hotkey(window, cx);
    }

    pub(super) fn toggle_shortcut_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.recording_shortcut = !self.recording_shortcut;
        if self.recording_shortcut {
            // Temporarily pause the active OS hotkey so pressing the current chord is captured here
            // instead of hiding/showing the HUD.
            if let Some(ref daemon) = self.handles.tray_daemon {
                let _ = daemon.rebind_hotkey_sync(None);
            }
            self.focus_handle.focus(window, cx);
            self.show_toast("请直接按下目标组合键（Esc 取消）", window, cx);
        } else {
            self.restore_current_hotkey();
        }
        cx.notify();
    }

    fn restore_current_hotkey(&self) {
        if let Some(ref daemon) = self.handles.tray_daemon {
            let parsed = resolve_startup_hotkey(
                self.general.toggle_window_shortcut_enabled,
                &self.general.toggle_window_shortcut,
            );
            let _ = daemon.rebind_hotkey_sync(parsed);
        }
    }

    pub(super) fn save_general_now(&mut self, toast_msg: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let cfg = self.general.clone();
        let settings = self.handles.settings.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { settings.save_general_sync(&cfg) })
                .await;
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok(saved) => {
                    view.general = saved;
                    view.show_toast(toast_msg, window, cx);
                }
                Err(e) => view.show_toast(format!("保存失败: {e}"), window, cx),
            });
        })
        .detach();
    }

    pub(super) fn toggle_autostart(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = !self.autostart_actual;
        match set_win32_autostart(AUTOSTART_REG_NAME, next, "--minimized") {
            Ok(()) => {
                self.autostart_actual = next;
                self.general.autostart_enabled = next;
                self.save_general_now(
                    if next { "已开启开机自启动（静默驻托盘）" } else { "已关闭开机自启动" },
                    window,
                    cx,
                );
            }
            Err(err) => self.show_toast(err, window, cx),
        }
    }

    pub(super) fn cancel_shortcut_recording(&mut self) {
        if self.recording_shortcut {
            self.recording_shortcut = false;
            self.restore_current_hotkey();
        }
    }

    pub(super) fn apply_hotkey(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let was_recording = self.recording_shortcut;
        self.recording_shortcut = false;
        let raw = self.shortcut_input.read(cx).value().trim().to_ascii_lowercase();
        if raw.is_empty() {
            if was_recording {
                self.restore_current_hotkey();
            }
            self.show_error_toast("快捷键不能为空（例如 alt+x）", window, cx);
            return;
        }
        let parsed = resolve_startup_hotkey(self.general.toggle_window_shortcut_enabled, &raw);
        if self.general.toggle_window_shortcut_enabled && parsed.is_none() {
            if was_recording {
                self.restore_current_hotkey();
            }
            self.show_error_toast(format!("不支持或系统保留的快捷键: {raw}"), window, cx);
            return;
        }
        if let Some(daemon) = self.handles.tray_daemon.clone() {
            let fallback = resolve_startup_hotkey(
                self.general.toggle_window_shortcut_enabled,
                &self.general.toggle_window_shortcut,
            );
            cx.spawn_in(window, async move |this, cx| {
                let res = cx
                    .background_executor()
                    .spawn(async move {
                        let r = daemon.rebind_hotkey_sync(parsed);
                        if r.is_err() {
                            let _ = daemon.rebind_hotkey_sync(fallback);
                        }
                        r
                    })
                    .await;
                let _ = this.update_in(cx, |view, window, cx| match res {
                    Ok(()) => {
                        view.general.toggle_window_shortcut = raw;
                        view.save_general_now("全局快捷键已保存并实时生效", window, cx);
                    }
                    Err(err) => {
                        view.shortcut_input.update(cx, |i, cx| {
                            i.set_value(view.general.toggle_window_shortcut.clone(), window, cx);
                        });
                        view.show_error_toast(err, window, cx);
                    }
                });
            })
            .detach();
            return;
        }
        self.general.toggle_window_shortcut = raw;
        self.save_general_now("全局快捷键已保存并实时生效", window, cx);
    }

    pub(super) fn save_or_test_ai(&mut self, test_only: bool, window: &mut Window, cx: &mut Context<Self>) {
        let req = AiSaveRequest {
            enabled: self.ai.enabled,
            provider: self.ai.provider,
            custom_base_url: self.ai_custom_url.read(cx).value().trim().to_string(),
            api_key_input: self.ai_key.read(cx).value().to_string(),
            model_input: self.ai_model.read(cx).value().to_string(),
        };
        let settings = self.handles.settings.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { settings.save_or_test_ai_sync(req, test_only) })
                .await;
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok((saved, msg)) => {
                    if !test_only {
                        let ph = if saved.has_api_key { STORED_SECRET_PH } else { "API Key" };
                        view.ai = saved;
                        view.ai_key.update(cx, |i, cx| {
                            i.set_value(String::new(), window, cx);
                            i.set_placeholder(ph, window, cx);
                        });
                    }
                    view.show_toast(msg, window, cx);
                }
                Err(e) => view.show_error_toast(format!("AI 操作失败: {e}"), window, cx),
            });
        }).detach();
    }

    pub(super) fn save_or_test_ocr(&mut self, test_only: bool, window: &mut Window, cx: &mut Context<Self>) {
        let cfg = self.ocr.clone();
        let settings = self.handles.settings.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { settings.save_or_test_ocr_sync(cfg, test_only) })
                .await;
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok((saved, msg)) => {
                    if !test_only {
                        view.ocr = saved;
                    }
                    view.show_toast(msg, window, cx);
                }
                Err(e) => view.show_error_toast(format!("OCR 操作失败: {e}"), window, cx),
            });
        }).detach();
    }

    pub(super) fn save_or_test_collector(&mut self, test_only: bool, window: &mut Window, cx: &mut Context<Self>) {
        let req = CollectorSaveRequest {
            enabled: self.collector.enabled,
            endpoint_input: self.collector_endpoint.read(cx).value().to_string(),
            token_input: self.collector_token.read(cx).value().to_string(),
        };
        let settings = self.handles.settings.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { settings.save_or_test_collector_sync(req, test_only) })
                .await;
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok((saved, msg)) => {
                    if !test_only {
                        let ph = if saved.has_token { STORED_SECRET_PH } else { "Bearer Token" };
                        view.collector = saved;
                        view.collector_token.update(cx, |i, cx| {
                            i.set_value(String::new(), window, cx);
                            i.set_placeholder(ph, window, cx);
                        });
                    }
                    view.show_toast(msg, window, cx);
                }
                Err(e) => view.show_error_toast(format!("Collector 失败: {e}"), window, cx),
            });
        }).detach();
    }

    pub(super) fn sync_collector_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = self.handles.settings.clone();
        self.show_toast("正在触发 Collector 同步...", window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { settings.sync_collector_now_sync() })
                .await;
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok(r) => view.show_toast(
                    format!("同步完成：本次上传 {} 条，今日共 {} 条，待传 {} 条", r.uploaded, r.today_uploaded, r.pending),
                    window,
                    cx,
                ),
                Err(e) => view.show_error_toast(format!("同步失败: {e}"), window, cx),
            });
        }).detach();
    }

    pub(super) fn save_cleanup_policy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let items_raw = self.cleanup_max_items_input.read(cx).value().to_string();
        let days_raw = self.cleanup_max_days_input.read(cx).value().to_string();
        let base = self.general.clone();
        let settings = self.handles.settings.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    settings.validate_and_save_cleanup_policy_sync(&base, &items_raw, &days_raw)
                })
                .await;
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok(saved) => {
                    view.general = saved;
                    view.show_toast("自动清理策略已保存", window, cx);
                }
                Err(e) => view.show_error_toast(e, window, cx),
            });
        })
        .detach();
    }

    pub(super) fn compact_db(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = self.handles.settings.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { settings.compact_database_sync() })
                .await;
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok(storage) => {
                    view.storage = storage;
                    view.show_toast("数据库已完成 WAL 刷盘与 VACUUM 压缩", window, cx);
                }
                Err(e) => view.show_error_toast(format!("压缩失败: {e}"), window, cx),
            });
        })
        .detach();
    }

    pub(super) fn open_data_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = self.handles.settings.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { settings.open_data_folder_sync() })
                .await;
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok(()) => view.show_toast("已打开数据目录", window, cx),
                Err(e) => view.show_error_toast(format!("打开目录失败: {e}"), window, cx),
            });
        })
        .detach();
    }

    pub(super) fn check_for_updates_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.update_checking || self.update_downloading {
            return;
        }
        self.update_checking = true;
        self.update_error = None;
        self.update_status = Some("正在检查最新版本...".into());
        cx.notify();
        let current_ver = env!("QOLLECT_APP_VERSION").to_string();
        let handles = self.handles.clone();
        let settings = self.handles.settings.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { settings.check_for_update_sync(&current_ver) })
                .await;
            let _ = this.update_in(cx, |v, _, cx| {
                v.update_checking = false;
                match res {
                    Ok(UpdateCheckResult::Available(manifest)) => {
                        v.update_status = Some(format!("发现新版本 v{}", manifest.version));
                        handles.set_available_update(Some(manifest));
                    }
                    Ok(UpdateCheckResult::UpToDate { current }) => {
                        v.update_status = Some(format!("当前已是最新版本 v{current}"));
                        handles.set_available_update(None);
                    }
                    Err(err) => {
                        v.update_status = None;
                        v.update_error = Some(err);
                    }
                }
                cx.notify();
            });
        }).detach();
    }

    pub(super) fn download_and_install_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.update_downloading {
            return;
        }
        let Some(manifest) = self.handles.available_update() else {
            return;
        };
        self.update_downloading = true;
        self.update_error = None;
        self.update_progress = Some((0, None));
        self.update_status = Some("正在下载安装包...".into());
        cx.notify();
        let shared_prog = Arc::new(Mutex::new((0u64, None::<u64>)));
        let prog_reader = Arc::clone(&shared_prog);
        let prog_writer = Arc::clone(&shared_prog);
        let done_flag = Arc::new(AtomicBool::new(false));
        let done_poll = Arc::clone(&done_flag);
        cx.spawn_in(window, async move |this, cx| {
            while !done_poll.load(Ordering::Relaxed) {
                cx.background_executor().timer(Duration::from_millis(120)).await;
                let snap = *prog_reader.lock();
                if this.update(cx, |v, cx| {
                    v.update_progress = Some(snap);
                    cx.notify();
                }).is_err() { break; }
            }
        }).detach();
        let settings = self.handles.settings.clone();
        let tray = self.handles.tray_daemon.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    settings.download_and_verify_update_sync(
                        &manifest,
                        |p: UpdateDownloadProgress| {
                            *prog_writer.lock() = (p.downloaded_bytes, p.total_bytes);
                        },
                    )
                })
                .await;
            done_flag.store(true, Ordering::Relaxed);
            let _ = this.update_in(cx, |v, w, cx| {
                v.update_downloading = false;
                match res {
                    Ok(exe_path) => {
                        v.update_status = Some("SHA-256 校验通过，正在启动静默安装并重启...".into());
                        match qollect_host::launch_silent_windows_installer(&exe_path) {
                            Ok(()) => {
                                if let Some(ref d) = tray { d.request_graceful_quit(); }
                            }
                            Err(err) => v.update_error = Some(err),
                        }
                    }
                    Err(err) => {
                        v.update_error = Some(err);
                        v.update_status = None;
                        v.show_error_toast("更新下载失败", w, cx);
                    }
                }
                cx.notify();
            });
        }).detach();
    }

    pub(super) fn arm_or_confirm_clear_all_data(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.clear_all_armed {
            self.clear_all_armed = true;
            self.clear_all_seq = self.clear_all_seq.wrapping_add(1);
            let seq = self.clear_all_seq;
            self.show_error_toast("高危操作：4 秒内再次点击以永久清空全部剪贴板数据", window, cx);
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(4)).await;
                let _ = this.update(cx, |v, cx| {
                    if v.clear_all_seq == seq {
                        v.clear_all_armed = false;
                        cx.notify();
                    }
                });
            })
            .detach();
            cx.notify();
            return;
        }
        self.clear_all_armed = false;
        let settings = self.handles.settings.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { settings.clear_all_data_sync() })
                .await;
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok(storage) => {
                    view.storage = storage;
                    view.show_toast("已清空全部本地剪贴板历史与收藏", window, cx);
                }
                Err(e) => view.show_error_toast(format!("清空失败: {e}"), window, cx),
            });
        })
        .detach();
    }

    pub(super) fn cycle_ai_provider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next_provider = self.ai.provider.next();
        self.ai.provider = next_provider;
        let (next_model, has_key) = self
            .ai
            .profile_for(next_provider)
            .map(|p| (p.model.clone(), p.has_api_key))
            .unwrap_or_else(|| (next_provider.default_model(), false));
        self.ai.model = next_model.clone();
        self.ai.has_api_key = has_key;
        self.ai_model.update(cx, |i, cx| i.set_value(next_model, window, cx));
        self.ai_key.update(cx, |i, cx| {
            i.set_value(String::new(), window, cx);
            i.set_placeholder(if has_key { STORED_SECRET_PH } else { "API Key" }, window, cx);
        });
        cx.notify();
    }

    fn close_and_return_to_hud(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_shortcut_recording();
        let mut slot = self.handles.active_window.lock();
        if *slot == Some(self.window_handle) {
            *slot = None;
        }
        drop(slot);
        let handles = self.handles.clone();
        window.remove_window();
        cx.defer(move |cx| {
            handles.activate_hud_window(cx);
        });
    }
}

impl Render for SettingsWindowView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = MacHudPalette::resolve(cx.theme().is_dark(), DEFAULT_GLASS_OPACITY);

        v_flex()
            .id("qollect-settings-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                if this.recording_shortcut {
                    cx.stop_propagation();
                    let k = ev.keystroke.key.to_ascii_lowercase();
                    if k == "escape" {
                        this.recording_shortcut = false;
                        this.restore_current_hotkey();
                        this.show_toast("已取消热键录制", window, cx);
                        return;
                    }
                    if matches!(k.as_str(), "control" | "alt" | "shift" | "platform" | "meta" | "super" | "command") {
                        return;
                    }
                    let mut parts: Vec<String> = Vec::new();
                    if ev.keystroke.modifiers.control { parts.push("ctrl".into()); }
                    if ev.keystroke.modifiers.alt { parts.push("alt".into()); }
                    if ev.keystroke.modifiers.shift { parts.push("shift".into()); }
                    if ev.keystroke.modifiers.platform { parts.push("win".into()); }
                    parts.push(k);
                    let spec = parts.join("+");
                    match parse_global_hotkey(&spec) {
                        Ok(parsed) => {
                            this.recording_shortcut = false;
                            this.shortcut_input.update(cx, |i, cx| i.set_value(parsed.canonical.clone(), window, cx));
                            this.apply_hotkey(window, cx);
                        }
                        Err(err) => this.show_error_toast(format!("无效组合键 ({spec}): {err}"), window, cx),
                    }
                    return;
                }
                if ev.keystroke.key == "escape"
                    && !ev.keystroke.modifiers.control
                    && !ev.keystroke.modifiers.alt
                {
                    cx.stop_propagation();
                    this.close_and_return_to_hud(window, cx);
                }
            }))
            .relative()
            .size_full()
            .rounded(px(qollect_host::hud_window_corner_radius_px()))
            .border_1()
            .border_color(palette.window_border)
            .overflow_hidden()
            .bg(palette.window_bg)
            .text_color(palette.text_primary)
            .child(
                h_flex()
                    .w_full().h(px(40.)).px(px(12.)).items_center().justify_between()
                    .border_b_1().border_color(palette.hairline)
                    .child(
                        h_flex().items_center().gap(px(8.))
                            .child(
                                h_flex()
                                    .id("btn-settings-back")
                                    .h(px(26.)).px(px(8.)).gap(px(4.)).items_center().rounded(px(6.))
                                    .cursor_pointer().bg(palette.chip_bg)
                                    .hover(|s| s.bg(palette.hover_pill_bg))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.close_and_return_to_hud(window, cx);
                                    }))
                                    .child(lucide_icon("arrow-left", 13.0, palette.text_primary))
                                    .child(div().text_size(px(11.5)).text_color(palette.text_primary).child("返回")),
                            )
                            .child(div().w(px(1.)).h(px(14.)).bg(palette.hairline))
                            .child(lucide_icon("settings", 14.0, palette.accent))
                            .child(div().text_size(px(13.)).font_semibold().child("Qollect 设置")),
                    )
                    .child(div().flex_1().h_full().window_control_area(WindowControlArea::Drag))
                    .child(
                        div().id("btn-settings-close").w(px(26.)).h(px(26.)).rounded(px(6.))
                            .flex().items_center().justify_center().cursor_pointer()
                            .hover(|s| s.bg(palette.hover_pill_bg))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close_and_return_to_hud(window, cx);
                            }))
                            .child(lucide_icon("x", 14.0, palette.text_secondary)),
                    ),
            )
            .child(
                h_flex()
                    .flex_1()
                    .w_full()
                    .overflow_hidden()
                    .child(
                        v_flex()
                            .w(px(164.))
                            .h_full()
                            .p(px(10.))
                            .gap(px(4.))
                            .bg(palette.input_bg)
                            .border_r_1()
                            .border_color(palette.hairline)
                            .children(SettingsTab::ALL.into_iter().map(|(tab, label, icon)| {
                                let active = self.active_tab == tab;
                                h_flex()
                                    .id(("settings-tab", tab as usize))
                                    .w_full().h(px(34.)).px(px(10.)).gap(px(8.)).items_center()
                                    .rounded(px(8.)).cursor_pointer()
                                    .bg(if active { palette.accent_soft_bg } else { rgba_alpha(0x000000, 0.0) })
                                    .hover(|s| s.bg(if active { palette.accent_soft_bg } else { palette.hover_pill_bg }))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if this.active_tab != tab {
                                            this.cancel_shortcut_recording();
                                            this.active_tab = tab;
                                            cx.notify();
                                        }
                                    }))
                                    .child(lucide_icon(icon, 14.0, if active { palette.accent } else { palette.text_secondary }))
                                    .child(div().flex_1().text_size(px(12.5)).text_color(if active { palette.accent } else { palette.text_primary }).child(label))
                                    .when(tab == SettingsTab::About && self.handles.available_update().is_some(), |r| {
                                        r.child(div().w(px(6.)).h(px(6.)).rounded(px(99.)).bg(palette.accent))
                                    })
                            }))
                            .child(div().flex_1())
                            .child(
                                div().px(px(8.)).py(px(4.)).text_size(px(10.5)).text_color(palette.text_tertiary)
                                    .child(format!("Native GPUI v{}", env!("QOLLECT_APP_VERSION"))),
                            ),
                    )
                    .child(
                        div()
                            .id("settings-scroll-body")
                            .flex_1()
                            .h_full()
                            .overflow_y_scroll()
                            .p(px(18.))
                            .child(match self.active_tab {
                                SettingsTab::General => self.render_general_tab(&palette, cx),
                                SettingsTab::Capture => self.render_capture_tab(&palette, cx),
                                SettingsTab::Shortcuts => self.render_shortcuts_tab(&palette, cx),
                                SettingsTab::Integrations => self.render_integrations_tab(&palette, cx),
                                SettingsTab::Data => self.render_data_tab(&palette, cx),
                                SettingsTab::About => self.render_about_tab(&palette, cx),
                            }),
                    ),
            )
            .when_some(self.toast.clone(), |root, (msg, is_error)| {
                let toast_bg = if is_error {
                    rgba_alpha(0xD92D20, 0.94)
                } else if palette.is_dark {
                    rgba_alpha(0x2C2C2E, 0.96)
                } else {
                    rgba_alpha(0x1D1D1F, 0.92)
                };
                root.child(
                    div().absolute().bottom(px(14.)).left(px(180.)).right(px(18.)).flex().justify_center().child(
                        div().px(px(14.)).py(px(6.)).rounded(px(99.)).bg(toast_bg)
                            .border_1().border_color(rgba_alpha(0xFFFFFF, 0.12))
                            .text_size(px(11.5)).text_color(palette.text_on_accent).shadow(palette.drawer_shadows())
                            .child(msg),
                    ),
                )
            })
    }
}
