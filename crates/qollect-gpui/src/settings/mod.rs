//! Independent on-demand `720×560` GPUI Settings Window (0 MB idle memory when closed).
//! Covers all 5 user-approved domains: General, Capture (WeChat/WeCom split + Input Capture),
//! Shortcuts (live Win32 hotkey rebind), Integrations (Email, AI, OCR, Collector, Share), and Data.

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
use qollect_core::ai::{AIConfig, AIProvider, AIService};
use qollect_core::config::{CollectorConfig, GeneralConfig};
use qollect_core::core::clipboard_manager::ClipboardManager;
use qollect_core::email::config::MASKED_EMAIL_PASSWORD;
use qollect_core::email::{EmailRelayConfig, EmailService};
use qollect_core::input_capture::InputCaptureState;
use qollect_core::ocr::{OcrConfig, OcrProviderType};
use qollect_core::share::ShareConfig;
use qollect_core::updater::{DownloadProgress, UpdateCheckOutcome, UpdateManifest};
use qollect_host::{
    DEFAULT_TOGGLE_SHORTCUT, TrayDaemonHandle, is_win32_autostart_enabled, parse_global_hotkey,
    resolve_startup_hotkey, set_win32_autostart,
};
use qollect_presenter::{PresenterAction, QollectPresenter};

use crate::theme::{DEFAULT_GLASS_OPACITY, MacHudPalette, lucide_icon, rgba_alpha};

pub const SETTINGS_WINDOW_WIDTH: f32 = 720.0;
pub const SETTINGS_WINDOW_HEIGHT: f32 = 560.0;
const AUTOSTART_REG_NAME: &str = "Qollect";
const MASK_SENTINEL: &str = MASKED_EMAIL_PASSWORD;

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
    pub manager: Arc<ClipboardManager>,
    pub presenter: Arc<QollectPresenter>,
    pub input_capture: Arc<InputCaptureState>,
    pub tray_daemon: Option<TrayDaemonHandle>,
    available_update: Arc<Mutex<Option<UpdateManifest>>>,
    active_window: Arc<Mutex<Option<AnyWindowHandle>>>,
    opening: Arc<AtomicBool>,
    hud_window: Arc<Mutex<Option<AnyWindowHandle>>>,
}

impl SettingsRuntimeHandles {
    pub fn new(
        manager: Arc<ClipboardManager>,
        presenter: Arc<QollectPresenter>,
        input_capture: Arc<InputCaptureState>,
        tray_daemon: Option<TrayDaemonHandle>,
    ) -> Self {
        Self {
            manager,
            presenter,
            input_capture,
            tray_daemon,
            available_update: Arc::new(Mutex::new(None)),
            active_window: Arc::new(Mutex::new(None)),
            opening: Arc::new(AtomicBool::new(false)),
            hud_window: Arc::new(Mutex::new(None)),
        }
    }

    pub fn available_update(&self) -> Option<UpdateManifest> {
        self.available_update.lock().clone()
    }

    pub fn set_available_update(&self, manifest: Option<UpdateManifest>) {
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
    pub(super) general: GeneralConfig,
    pub(super) autostart_actual: bool,
    pub(super) email: EmailRelayConfig,
    pub(super) ai: AIConfig,
    pub(super) ocr: OcrConfig,
    pub(super) collector: CollectorConfig,
    pub(super) share: ShareConfig,
    pub(super) storage_count: i64,
    pub(super) storage_bytes: u64,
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
    // Email inputs
    pub(super) email_host: Entity<InputState>,
    pub(super) email_port: Entity<InputState>,
    pub(super) email_from: Entity<InputState>,
    pub(super) email_user: Entity<InputState>,
    pub(super) email_pass: Entity<InputState>,
    pub(super) email_recips: Entity<InputState>,
    // AI inputs
    pub(super) ai_key: Entity<InputState>,
    pub(super) ai_model: Entity<InputState>,
    pub(super) ai_custom_url: Entity<InputState>,
    // OCR inputs
    pub(super) ocr_key: Entity<InputState>,
    pub(super) ocr_model: Entity<InputState>,
    // Collector inputs
    pub(super) collector_endpoint: Entity<InputState>,
    pub(super) collector_token: Entity<InputState>,
    // Share inputs
    pub(super) share_relay_url: Entity<InputState>,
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
        let (general, email, ai, ocr, collector, share, (storage_count, storage_bytes)) =
            qollect_core::async_rt::block_on(async {
                let m = &handles.manager;
                let g = m.load_general_config().await.unwrap_or_default();
                let em = m
                    .load_email_relay_config()
                    .await
                    .unwrap_or_default()
                    .masked_for_client();
                let a = m.load_ai_config().await.unwrap_or_default();
                let o = m.load_ocr_config().await.unwrap_or_default();
                let c = m.load_collector_config().await.unwrap_or_default();
                let s = m.load_share_config().await.unwrap_or_default();
                let st = m.get_storage_summary().await;
                (g, em, a, o, c, s, st)
            });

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

        let custom_url_init = match &ai.current_provider {
            AIProvider::Custom { base_url, .. } => base_url.clone(),
            _ => String::new(),
        };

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
            email_host: mk("smtp.exmail.qq.com", email.smtp_host.clone(), window, cx),
            email_port: mk("465", email.smtp_port.to_string(), window, cx),
            email_from: mk("发件人邮箱", email.from_address.clone(), window, cx),
            email_user: mk("SMTP 账号", email.username.clone(), window, cx),
            email_pass: mk_secret(!email.password.is_empty(), "授权码 / 密码", window, cx),
            email_recips: mk("默认收件人 (逗号分隔)", email.default_recipients.join(", "), window, cx),
            ai_key: mk_secret(!ai.get_current_api_key().is_empty(), "API Key", window, cx),
            ai_model: mk("模型名称", ai.get_current_model(), window, cx),
            ai_custom_url: mk("https://api.example.com/v1", custom_url_init, window, cx),
            ocr_key: mk_secret(!ocr.get_current_api_key().unwrap_or_default().is_empty(), "OCR API Key (云端引擎需要)", window, cx),
            ocr_model: mk("OCR 模型 (可选)", ocr.get_current_model().unwrap_or_default(), window, cx),
            collector_endpoint: mk("https://collector.example.com/ingest", collector.endpoint.clone(), window, cx),
            collector_token: mk_secret(!collector.token.trim().is_empty(), "Bearer Token", window, cx),
            share_relay_url: mk("https://qollect-share.zongqir.com", share.relay_url.clone().unwrap_or_default(), window, cx),
            general,
            autostart_actual,
            email,
            ai,
            ocr,
            collector,
            share,
            storage_count,
            storage_bytes,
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
        self.general.validate();
        let cfg = self.general.clone();
        qollect_core::platform::clipboard_trait::set_ignore_sensitive_clipboard(
            cfg.ignore_sensitive_clipboard_enabled,
        );
        self.handles.input_capture.set_enabled(cfg.input_capture_enabled);

        let manager = Arc::clone(&self.handles.manager);
        let presenter = Arc::clone(&self.handles.presenter);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    qollect_core::async_rt::block_on(async move {
                        manager.save_general_config(&cfg).await.map_err(|e| e.to_string())?;
                        let _ = presenter.dispatch(PresenterAction::RefreshFromCore).await;
                        Ok::<_, String>(())
                    })
                })
                .await;
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok(()) => view.show_toast(toast_msg, window, cx),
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

    pub(super) fn save_email(&mut self, test_only: bool, window: &mut Window, cx: &mut Context<Self>) {
        let port = self.email_port.read(cx).value().trim().parse::<u16>().unwrap_or(465);
        let mut cfg = self.email.clone();
        cfg.smtp_host = self.email_host.read(cx).value().trim().to_string();
        cfg.smtp_port = port;
        cfg.from_address = self.email_from.read(cx).value().trim().to_string();
        cfg.username = self.email_user.read(cx).value().trim().to_string();
        let raw_pass = self.email_pass.read(cx).value().to_string();
        cfg.password = if raw_pass.trim().is_empty() { MASK_SENTINEL.to_string() } else { raw_pass };
        cfg.default_recipients = split_csv(&self.email_recips.read(cx).value());
        self.email = cfg.clone();

        let manager = Arc::clone(&self.handles.manager);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx.background_executor().spawn(async move {
                qollect_core::async_rt::block_on(async move {
                    let stored = manager.load_email_relay_config().await.unwrap_or_default();
                    cfg.resolve_password_with_stored(&stored.password);
                    if test_only {
                        let target = (!cfg.from_address.is_empty()).then(|| cfg.from_address.clone());
                        let msg = EmailService::test_connection(&cfg, target).await?;
                        Ok::<_, String>((!cfg.password.trim().is_empty(), msg))
                    } else {
                        cfg.validate()?;
                        manager.save_email_relay_config(&cfg).await.map_err(|e| e.to_string())?;
                        Ok((!cfg.password.trim().is_empty(), "SMTP 发件配置已保存".to_string()))
                    }
                })
            }).await;
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok((has_pass, msg)) => {
                    if !test_only {
                        let ph = if has_pass { STORED_SECRET_PH } else { "授权码 / 密码" };
                        view.email_pass.update(cx, |i, cx| { i.set_value(String::new(), window, cx); i.set_placeholder(ph, window, cx); });
                    }
                    view.show_toast(msg, window, cx);
                }
                Err(e) => view.show_error_toast(format!("失败: {e}"), window, cx),
            });
        }).detach();
    }

    pub(super) fn save_or_test_ai(&mut self, test_only: bool, window: &mut Window, cx: &mut Context<Self>) {
        let key_raw = self.ai_key.read(cx).value().trim().to_string();
        let model = self.ai_model.read(cx).value().trim().to_string();
        let custom_url = self.ai_custom_url.read(cx).value().trim().to_string();
        let mut cfg = self.ai.clone();
        if let AIProvider::Custom { ref mut base_url, .. } = cfg.current_provider {
            *base_url = custom_url;
        }
        let manager = Arc::clone(&self.handles.manager);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx.background_executor().spawn(async move {
                qollect_core::async_rt::block_on(async move {
                    let mut stored = manager.load_ai_config().await.unwrap_or_default();
                    // Look up the stored key for the TARGET provider (never the previous provider).
                    stored.current_provider = cfg.current_provider.clone();
                    let final_key = if key_raw.is_empty() || key_raw == MASK_SENTINEL { stored.get_current_api_key() } else { key_raw };
                    let final_model = if model.is_empty() { cfg.current_provider.default_model() } else { model };
                    cfg.set_current_credentials(final_key, final_model);
                    if test_only {
                        let svc = AIService::new(cfg.clone());
                        svc.test_connection().await.map_err(|e| e.to_string())?;
                        Ok::<_, String>((cfg, "AI 连通性测试通过".to_string()))
                    } else {
                        manager.save_ai_config(&cfg).await.map_err(|e| e.to_string())?;
                        Ok((cfg, "AI 配置已保存并实时生效".to_string()))
                    }
                })
            }).await;
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok((saved, msg)) => {
                    if !test_only {
                        let has_key = !saved.get_current_api_key().trim().is_empty();
                        view.ai = saved;
                        let ph = if has_key { STORED_SECRET_PH } else { "API Key" };
                        view.ai_key.update(cx, |i, cx| { i.set_value(String::new(), window, cx); i.set_placeholder(ph, window, cx); });
                    }
                    view.show_toast(msg, window, cx);
                }
                Err(e) => view.show_error_toast(format!("AI 操作失败: {e}"), window, cx),
            });
        }).detach();
    }

    pub(super) fn save_or_test_ocr(&mut self, test_only: bool, window: &mut Window, cx: &mut Context<Self>) {
        let key_raw = self.ocr_key.read(cx).value().trim().to_string();
        let model_raw = self.ocr_model.read(cx).value().trim().to_string();
        let mut cfg = self.ocr.clone();
        let manager = Arc::clone(&self.handles.manager);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx.background_executor().spawn(async move {
                qollect_core::async_rt::block_on(async move {
                    let mut stored = manager.load_ocr_config().await.unwrap_or_default();
                    // Look up the stored key for the TARGET OCR provider (never the previous provider).
                    stored.current_provider = cfg.current_provider.clone();
                    let final_key = if key_raw.is_empty() || key_raw == MASK_SENTINEL { stored.get_current_api_key() } else { Some(key_raw) };
                    let final_model = (!model_raw.is_empty()).then_some(model_raw);
                    cfg.set_current_credentials(final_key, None, final_model);
                    if test_only {
                        let msg = ClipboardManager::test_ocr_config(&cfg)?;
                        Ok::<_, String>((cfg, msg))
                    } else {
                        manager.save_ocr_config(&cfg).await.map_err(|e| e.to_string())?;
                        Ok((cfg, "文字识别 OCR 配置已保存并热加载".to_string()))
                    }
                })
            }).await;
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok((saved, msg)) => {
                    if !test_only {
                        let has_key = !saved.get_current_api_key().unwrap_or_default().trim().is_empty();
                        view.ocr = saved;
                        let ph = if has_key { STORED_SECRET_PH } else { "OCR API Key (云端引擎需要)" };
                        view.ocr_key.update(cx, |i, cx| { i.set_value(String::new(), window, cx); i.set_placeholder(ph, window, cx); });
                    }
                    view.show_toast(msg, window, cx);
                }
                Err(e) => view.show_error_toast(format!("OCR 操作失败: {e}"), window, cx),
            });
        }).detach();
    }

    pub(super) fn save_or_test_collector(&mut self, test_only: bool, window: &mut Window, cx: &mut Context<Self>) {
        let endpoint = self.collector_endpoint.read(cx).value().trim().to_string();
        let token_raw = self.collector_token.read(cx).value().trim().to_string();
        let mut cfg = self.collector.clone();
        cfg.endpoint = endpoint;
        let manager = Arc::clone(&self.handles.manager);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx.background_executor().spawn(async move {
                qollect_core::async_rt::block_on(async move {
                    let stored = manager.load_collector_config().await.unwrap_or_default();
                    cfg.token = if token_raw.is_empty() || token_raw == MASK_SENTINEL { stored.token } else { token_raw };
                    cfg.validate();
                    if cfg.enabled && !cfg.endpoint.is_empty() && !qollect_core::collector::is_allowed_collector_endpoint(&cfg.endpoint) {
                        return Err("远程 Collector 端点必须使用 HTTPS（仅本机允许 HTTP）".to_string());
                    }
                    if test_only {
                        qollect_core::collector::test_connection(&cfg).await?;
                        Ok::<_, String>((cfg, "Collector 端点连通性测试通过".to_string()))
                    } else {
                        manager.save_collector_config(&cfg).await.map_err(|e| e.to_string())?;
                        Ok((cfg, "自托管分析收集配置已保存".to_string()))
                    }
                })
            }).await;
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok((saved, msg)) => {
                    if !test_only {
                        let has_tok = !saved.token.trim().is_empty();
                        view.collector = saved;
                        let ph = if has_tok { STORED_SECRET_PH } else { "Bearer Token" };
                        view.collector_token.update(cx, |i, cx| { i.set_value(String::new(), window, cx); i.set_placeholder(ph, window, cx); });
                    }
                    view.show_toast(msg, window, cx);
                }
                Err(e) => view.show_error_toast(format!("Collector 失败: {e}"), window, cx),
            });
        }).detach();
    }

    pub(super) fn sync_collector_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let manager = Arc::clone(&self.handles.manager);
        self.show_toast("正在触发 Collector 同步...", window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx.background_executor().spawn(async move {
                qollect_core::async_rt::block_on(async move { manager.sync_collector_items().await })
            }).await;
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

    pub(super) fn save_or_test_share(&mut self, test_only: bool, window: &mut Window, cx: &mut Context<Self>) {
        let url_raw = self.share_relay_url.read(cx).value().trim().to_string();
        self.share.relay_url = (!url_raw.is_empty()).then_some(url_raw);
        let cfg = self.share.clone();
        let manager = Arc::clone(&self.handles.manager);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx.background_executor().spawn(async move {
                qollect_core::async_rt::block_on(async move {
                    if test_only {
                        qollect_core::share::test_share_relay_health(cfg.relay_url.as_deref()).await.map_err(|e| e.to_string())
                    } else {
                        if let Some(ref url) = cfg.relay_url {
                            qollect_core::share::validate_share_relay_url(Some(url.as_str())).map_err(|e| e.to_string())?;
                        }
                        manager.save_share_config(&cfg).await.map_err(|e| e.to_string())?;
                        Ok("分享中继配置已保存".to_string())
                    }
                })
            }).await;
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok(msg) => view.show_toast(msg, window, cx),
                Err(e) => view.show_error_toast(format!("分享中继失败: {e}"), window, cx),
            });
        }).detach();
    }

    pub(super) fn save_cleanup_policy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let items_raw = self.cleanup_max_items_input.read(cx).value().trim().to_string();
        let days_raw = self.cleanup_max_days_input.read(cx).value().trim().to_string();
        let Ok(items) = items_raw.parse::<u32>() else {
            self.show_error_toast("最大保留条数必须为整数（范围 100 ~ 999999）", window, cx);
            return;
        };
        if !(100..=999_999).contains(&items) {
            self.show_error_toast("最大保留条数须在 100 ~ 999999 之间（禁止填 0 防误删）", window, cx);
            return;
        }
        let Ok(days) = days_raw.parse::<u32>() else {
            self.show_error_toast("最长保留天数必须为整数（范围 1 ~ 3650）", window, cx);
            return;
        };
        if !(1..=3650).contains(&days) {
            self.show_error_toast("最长保留天数须在 1 ~ 3650 天之间（禁止填 0 防误删）", window, cx);
            return;
        }
        self.general.cleanup_max_items = items;
        self.general.cleanup_max_age_days = days;
        self.general.validate();
        self.save_general_now("自动清理策略已保存", window, cx);
    }

    pub(super) fn compact_db(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let manager = Arc::clone(&self.handles.manager);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    qollect_core::async_rt::block_on(async move {
                        manager.compact_database().await?;
                        Ok::<_, String>(manager.get_storage_summary().await)
                    })
                })
                .await;
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok((count, bytes)) => {
                    view.storage_count = count;
                    view.storage_bytes = bytes;
                    view.show_toast("数据库已完成 WAL 刷盘与 VACUUM 压缩", window, cx);
                }
                Err(e) => view.show_error_toast(format!("压缩失败: {e}"), window, cx),
            });
        })
        .detach();
    }

    pub(super) fn open_data_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dir = self.handles.manager.data_dir().to_path_buf();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { qollect_core::core::safe_open::open_directory_safely(&dir) })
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
        cx.spawn_in(window, async move |this, cx| {
            let res = cx.background_executor().spawn(async move {
                qollect_core::async_rt::block_on(async move {
                    qollect_core::updater::check_for_update(&current_ver).await
                })
            }).await;
            let _ = this.update_in(cx, |v, _, cx| {
                v.update_checking = false;
                match res {
                    Ok(UpdateCheckOutcome::Available(manifest)) => {
                        v.update_status = Some(format!("发现新版本 v{}", manifest.version));
                        handles.set_available_update(Some(manifest));
                    }
                    Ok(UpdateCheckOutcome::UpToDate { current }) => {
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
        let dest_dir = self.handles.manager.data_dir().join("updates");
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
        let tray = self.handles.tray_daemon.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx.background_executor().spawn(async move {
                qollect_core::async_rt::block_on(async move {
                    qollect_core::updater::download_and_verify_installer(&manifest, &dest_dir, |p: DownloadProgress| {
                        *prog_writer.lock() = (p.downloaded_bytes, p.total_bytes);
                    }).await
                })
            }).await;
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
        let manager = Arc::clone(&self.handles.manager);
        let presenter = Arc::clone(&self.handles.presenter);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    qollect_core::async_rt::block_on(async move {
                        manager.clear_all_data().await?;
                        let _ = presenter.dispatch(PresenterAction::RefreshFromCore).await;
                        Ok::<_, String>(manager.get_storage_summary().await)
                    })
                })
                .await;
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok((count, bytes)) => {
                    view.storage_count = count;
                    view.storage_bytes = bytes;
                    view.show_toast("已清空全部本地剪贴板历史与收藏", window, cx);
                }
                Err(e) => view.show_error_toast(format!("清空失败: {e}"), window, cx),
            });
        })
        .detach();
    }

    pub(super) fn cycle_ai_provider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let cur_custom_url = self.ai_custom_url.read(cx).value().trim().to_string();
        self.ai.current_provider = match &self.ai.current_provider {
            AIProvider::SiliconFlow => AIProvider::Volcano,
            AIProvider::Volcano => AIProvider::Alibaba,
            AIProvider::Alibaba => AIProvider::OpenAI,
            AIProvider::OpenAI => AIProvider::Gemini,
            AIProvider::Gemini => AIProvider::Custom {
                name: "Custom".to_string(),
                base_url: cur_custom_url,
            },
            AIProvider::Custom { .. } => AIProvider::SiliconFlow,
        };
        let next_model = self.ai.get_current_model();
        let has_key = !self.ai.get_current_api_key().is_empty();
        self.ai_model.update(cx, |i, cx| i.set_value(next_model, window, cx));
        self.ai_key.update(cx, |i, cx| {
            i.set_value(String::new(), window, cx);
            i.set_placeholder(if has_key { STORED_SECRET_PH } else { "API Key" }, window, cx);
        });
        cx.notify();
    }

    pub(super) fn cycle_ocr_provider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ocr.current_provider = match self.ocr.current_provider {
            OcrProviderType::Native => OcrProviderType::Local,
            OcrProviderType::Local => OcrProviderType::SiliconFlow,
            OcrProviderType::SiliconFlow => OcrProviderType::DeepSeek,
            OcrProviderType::DeepSeek => OcrProviderType::Native,
        };
        let next_model = self.ocr.get_current_model().unwrap_or_default();
        let has_key = !self.ocr.get_current_api_key().unwrap_or_default().is_empty();
        self.ocr_model.update(cx, |i, cx| i.set_value(next_model, window, cx));
        self.ocr_key.update(cx, |i, cx| {
            i.set_value(String::new(), window, cx);
            i.set_placeholder(if has_key { STORED_SECRET_PH } else { "OCR API Key (云端引擎需要)" }, window, cx);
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

fn split_csv(raw: &str) -> Vec<String> {
    raw.split([',', '，', ';', '；', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect()
}
