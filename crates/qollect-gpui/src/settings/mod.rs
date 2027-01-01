//! Independent on-demand `720x560` GPUI Settings Window (0 MB idle memory when closed).
//! Covers General, Capture, Shortcuts (live Win32 hotkey rebind), Integrations (SMTP, AI, OCR, Collector), and Data.

mod actions;
mod handles;
mod panels;

pub use handles::SettingsRuntimeHandles;

use gpui_kit::component::{
    ActiveTheme as _, h_flex,
    input::{InputEvent, InputState},
    v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyWindowHandle, App, Context, Entity, FocusHandle, Focusable as _, KeyDownEvent, SharedString,
    Subscription, Window, div, px,
};
use qollect_presenter::{
    AiProviderKind, AiSettingsDto, CollectorSettingsDto, EmailRelayConfig, GeneralSettingsDto,
    Locale, OcrSettingsDto, PlatformCapabilitiesDto, SettingsSnapshot, ShareRelaySettingsDto,
    StorageSummaryDto, settings_text,
};

use crate::theme::{DEFAULT_GLASS_OPACITY, MacHudPalette, RADIUS_MD, RADIUS_PILL, TEXT_META, TEXT_MICRO, TEXT_SUBTITLE, lucide_icon, spx, text_tooltip};

pub const SETTINGS_WINDOW_WIDTH: f32 = 720.0;
pub const SETTINGS_WINDOW_HEIGHT: f32 = 560.0;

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
    pub const ALL: [(Self, &'static str); 6] = [
        (Self::General, "sliders-horizontal"),
        (Self::Capture, "radar"),
        (Self::Shortcuts, "keyboard"),
        (Self::Integrations, "plug"),
        (Self::Data, "database"),
        (Self::About, "info"),
    ];

    pub fn label(self, locale: Locale) -> &'static str {
        let s = settings_text(locale);
        match self {
            Self::General => s.tab_general,
            Self::Capture => s.tab_capture,
            Self::Shortcuts => s.tab_shortcuts,
            Self::Integrations => s.tab_integrations,
            Self::Data => s.tab_data,
            Self::About => s.tab_about,
        }
    }
}

pub(crate) struct SettingsWindowView {
    pub(super) handles: SettingsRuntimeHandles,
    pub(super) window_handle: AnyWindowHandle,
    pub(super) focus_handle: FocusHandle,
    _activation_sub: Subscription,
    pub(super) active_tab: SettingsTab,
    pub(super) general: GeneralSettingsDto,
    pub(super) email: EmailRelayConfig,
    pub(super) autostart_actual: bool,
    pub(super) glass_opacity_pct: u8,
    pub(super) ui_scale_pct: u8,
    pub(super) ai: AiSettingsDto,
    pub(super) ocr: OcrSettingsDto,
    pub(super) collector: CollectorSettingsDto,
    pub(super) share_relay: ShareRelaySettingsDto,
    pub(super) storage: StorageSummaryDto,
    pub(super) capabilities: PlatformCapabilitiesDto,
    pub(super) dirty_baseline: SettingsDirtyBaseline,
    pub(super) ai_drafts: std::collections::HashMap<AiProviderKind, (String, String)>,
    pub(super) recording_shortcut: bool,
    pub(super) clear_all_armed: bool,
    pub(super) clear_all_seq: u64,
    pub(super) unsaved_close_armed: bool,
    pub(super) unsaved_close_seq: u64,
    pub(super) update_checking: bool,
    pub(super) update_status: Option<String>,
    pub(super) update_error: Option<String>,
    pub(super) busy_ops: std::collections::HashSet<&'static str>,
    pub(super) toast: Option<(SharedString, bool)>,
    pub(super) toast_seq: u64,
    // Form input entities
    pub(super) shortcut_input: Entity<InputState>,
    _shortcut_sub: Subscription,
    pub(super) excluded_apps_input: Entity<InputState>,
    pub(super) cleanup_max_items_input: Entity<InputState>,
    pub(super) cleanup_max_days_input: Entity<InputState>,
    // Email inputs [CORE MANDATORY FEATURE — DO NOT REMOVE]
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
    pub(super) ocr_vision_url: Entity<InputState>,
    pub(super) ocr_vision_key: Entity<InputState>,
    pub(super) ocr_vision_model: Entity<InputState>,
    // Collector & Share Relay inputs
    pub(super) collector_endpoint: Entity<InputState>,
    pub(super) collector_token: Entity<InputState>,
    pub(super) share_endpoint: Entity<InputState>,
    pub(super) share_token: Entity<InputState>,
}

impl Drop for SettingsWindowView {
    fn drop(&mut self) {
        if self.recording_shortcut {
            self.recording_shortcut = false;
            self.restore_current_hotkey();
        }
        self.handles.clear_window_slot(self.window_handle);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SettingsDirtyBaseline {
    pub email_enabled: bool,
    pub email_encryption: String,
    pub email_insecure: bool,
    pub ai_enabled: bool,
    pub ai_provider: AiProviderKind,
    pub ocr_enabled: bool,
    pub ocr_engine: qollect_presenter::OcrEngineKind,
    pub ocr_auto: bool,
    pub collector_enabled: bool,
    pub share_enabled: bool,
}

impl SettingsWindowView {
    #[inline]
    pub(super) fn locale(&self) -> Locale {
        Locale::from_tag(&self.general.language)
    }

    pub(super) fn current_dirty_baseline(&self) -> SettingsDirtyBaseline {
        SettingsDirtyBaseline {
            email_enabled: self.email.enabled,
            email_encryption: self.email.encryption.clone(),
            email_insecure: self.email.allow_insecure_certs,
            ai_enabled: self.ai.enabled,
            ai_provider: self.ai.provider,
            ocr_enabled: self.ocr.enabled,
            ocr_engine: self.ocr.engine,
            ocr_auto: self.ocr.auto_ocr,
            collector_enabled: self.collector.enabled,
            share_enabled: self.share_relay.enabled,
        }
    }

    pub(crate) fn with_snapshot(
        handles: SettingsRuntimeHandles,
        snap: SettingsSnapshot,
        window_handle: AnyWindowHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let general = snap.general;
        let autostart_actual = snap.autostart_actual;
        let glass_opacity_pct = snap.glass_opacity_pct;
        let ui_scale_pct = crate::theme::apply_ui_scale(snap.ui_scale_pct, cx);
        let email = snap.email;
        let ai = snap.ai;
        let ocr = snap.ocr;
        let collector = snap.collector;
        let share_relay = snap.share_relay;
        let storage = snap.storage;
        let capabilities = snap.capabilities;
        let s = settings_text(Locale::from_tag(&general.language));

        let mk = |ph: &'static str, val: String, w: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| InputState::new(w, cx).placeholder(ph).default_value(val))
        };
        let mk_secret = |has_stored: bool, ph: &'static str, w: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| {
                InputState::new(w, cx)
                    .masked(true)
                    .placeholder(if has_stored { s.ph_stored_secret } else { ph })
            })
        };

        let custom_url_init = ai.custom_base_url.clone();

        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);
        let mut scale_rx = handles.presenter.subscribe();
        let _ = scale_rx.borrow_and_update();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let (next_rx, next_pct) = cx.background_executor().spawn(async move {
                    let ok = scale_rx.changed().await.is_ok();
                    let pct = ok.then(|| scale_rx.borrow_and_update().ui_scale_pct);
                    (scale_rx, pct)
                }).await;
                scale_rx = next_rx;
                let Some(pct) = next_pct else { break; };
                if this.update_in(cx, |v, w, cx| v.sync_external_ui_scale(pct, w, cx)).is_err() { break; }
            }
        }).detach();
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

        let dirty_baseline = SettingsDirtyBaseline {
            email_enabled: email.enabled, email_encryption: email.encryption.clone(), email_insecure: email.allow_insecure_certs,
            ai_enabled: ai.enabled, ai_provider: ai.provider, ocr_enabled: ocr.enabled, ocr_engine: ocr.engine,
            ocr_auto: ocr.auto_ocr, collector_enabled: collector.enabled, share_enabled: share_relay.enabled,
        };
        Self {
            handles,
            window_handle,
            focus_handle,
            _activation_sub: activation_sub,
            active_tab: SettingsTab::General,
            shortcut_input,
            _shortcut_sub: shortcut_sub,
            excluded_apps_input: mk(s.cap_excl_ph, general.excluded_apps.join(", "), window, cx),
            cleanup_max_items_input: mk("50000", general.cleanup_max_items.to_string(), window, cx),
            cleanup_max_days_input: mk("90", general.cleanup_max_age_days.to_string(), window, cx),
            email_host: mk("smtp.internal.local", email.smtp_host.clone(), window, cx),
            email_port: mk("465", email.smtp_port.to_string(), window, cx),
            email_from: mk(s.ph_email_from, email.from_address.clone(), window, cx),
            email_user: mk(s.ph_email_user, email.username.clone(), window, cx),
            email_pass: mk_secret(!email.password.is_empty(), s.ph_email_pass, window, cx),
            email_recips: mk(s.ph_email_recips, email.default_recipients.join(", "), window, cx),
            ai_key: mk_secret(ai.has_api_key, "API Key", window, cx),
            ai_model: mk(s.ph_ai_model, ai.model.clone(), window, cx),
            ai_custom_url: mk("https://api.example.com/v1", custom_url_init, window, cx),
            ocr_vision_url: mk("https://api.siliconflow.cn/v1", ocr.ai_vision_base_url.clone(), window, cx),
            ocr_vision_key: mk_secret(ocr.has_vision_api_key, s.ph_ocr_vision_key, window, cx),
            ocr_vision_model: mk(s.ph_ocr_vision_model, ocr.ai_vision_model.clone(), window, cx),
            collector_endpoint: mk("https://collector.example.com", collector.endpoint.clone(), window, cx),
            collector_token: mk_secret(collector.has_token, "Bearer Token", window, cx),
            share_endpoint: mk("https://share.example.com", share_relay.endpoint.clone(), window, cx),
            share_token: mk_secret(share_relay.has_token, "Bearer Token", window, cx),
            general,
            email,
            autostart_actual,
            glass_opacity_pct,
            ui_scale_pct,
            ai,
            ocr,
            collector,
            share_relay,
            storage,
            capabilities,
            dirty_baseline,
            ai_drafts: std::collections::HashMap::new(),
            recording_shortcut: false,
            clear_all_armed: false,
            clear_all_seq: 0,
            unsaved_close_armed: false,
            unsaved_close_seq: 0,
            update_checking: false,
            update_status: None,
            update_error: None,
            busy_ops: std::collections::HashSet::new(),
            toast: None,
            toast_seq: 0,
        }
    }

    fn focused_input_composing(&self, window: &Window, cx: &App) -> Option<bool> {
        let inputs = [
            &self.shortcut_input, &self.excluded_apps_input, &self.cleanup_max_items_input, &self.cleanup_max_days_input,
            &self.email_host, &self.email_port, &self.email_from, &self.email_user, &self.email_pass, &self.email_recips,
            &self.ai_key, &self.ai_model, &self.ai_custom_url,
            &self.ocr_vision_url, &self.ocr_vision_key, &self.ocr_vision_model,
            &self.collector_endpoint, &self.collector_token, &self.share_endpoint, &self.share_token,
        ];
        inputs.into_iter().find_map(|inp| {
            let s = inp.read(cx);
            s.focus_handle(cx).is_focused(window).then(|| s.is_composing())
        })
    }

    pub(super) fn refresh_locale_placeholders(&self, window: &mut Window, cx: &mut Context<Self>) {
        let s = settings_text(self.locale());
        self.excluded_apps_input.update(cx, |i, cx| i.set_placeholder(s.cap_excl_ph, window, cx));
        self.email_from.update(cx, |i, cx| i.set_placeholder(s.ph_email_from, window, cx));
        self.email_user.update(cx, |i, cx| i.set_placeholder(s.ph_email_user, window, cx));
        let ep = if !self.email.password.is_empty() { s.ph_stored_secret } else { s.ph_email_pass };
        self.email_pass.update(cx, |i, cx| i.set_placeholder(ep, window, cx));
        self.email_recips.update(cx, |i, cx| i.set_placeholder(s.ph_email_recips, window, cx));
        let ap = if self.ai.has_api_key { s.ph_stored_secret } else { "API Key" };
        self.ai_key.update(cx, |i, cx| i.set_placeholder(ap, window, cx));
        self.ai_model.update(cx, |i, cx| i.set_placeholder(s.ph_ai_model, window, cx));
        let op = if self.ocr.has_vision_api_key { s.ph_stored_secret } else { s.ph_ocr_vision_key };
        self.ocr_vision_key.update(cx, |i, cx| i.set_placeholder(op, window, cx));
        self.ocr_vision_model.update(cx, |i, cx| i.set_placeholder(s.ph_ocr_vision_model, window, cx));
        let cp = if self.collector.has_token { s.ph_stored_secret } else { "Bearer Token" };
        self.collector_token.update(cx, |i, cx| i.set_placeholder(cp, window, cx));
        let sp = if self.share_relay.has_token { s.ph_stored_secret } else { "Bearer Token" };
        self.share_token.update(cx, |i, cx| i.set_placeholder(sp, window, cx));
    }

    pub(super) fn is_tab_dirty(&self, tab: SettingsTab, cx: &App) -> bool {
        let eq = |inp: &Entity<InputState>, saved: &str| inp.read(cx).value().as_ref() != saved;
        match tab {
            SettingsTab::Capture => eq(&self.excluded_apps_input, &self.general.excluded_apps.join(", ")),
            SettingsTab::Shortcuts => eq(&self.shortcut_input, &self.general.toggle_window_shortcut),
            SettingsTab::Data => eq(&self.cleanup_max_items_input, &self.general.cleanup_max_items.to_string())
                || eq(&self.cleanup_max_days_input, &self.general.cleanup_max_age_days.to_string()),
            SettingsTab::Integrations => self.current_dirty_baseline() != self.dirty_baseline
                || eq(&self.email_host, &self.email.smtp_host)
                || eq(&self.email_port, &self.email.smtp_port.to_string())
                || eq(&self.email_from, &self.email.from_address)
                || eq(&self.email_user, &self.email.username)
                || !self.email_pass.read(cx).value().is_empty()
                || eq(&self.email_recips, &self.email.default_recipients.join(", "))
                || !self.ai_key.read(cx).value().is_empty()
                || eq(&self.ai_model, &self.ai.model)
                || eq(&self.ai_custom_url, &self.ai.custom_base_url)
                || self.ai_drafts.values().any(|(k, _)| !k.is_empty())
                || eq(&self.ocr_vision_url, &self.ocr.ai_vision_base_url)
                || !self.ocr_vision_key.read(cx).value().is_empty()
                || eq(&self.ocr_vision_model, &self.ocr.ai_vision_model)
                || eq(&self.collector_endpoint, &self.collector.endpoint)
                || !self.collector_token.read(cx).value().is_empty()
                || eq(&self.share_endpoint, &self.share_relay.endpoint)
                || !self.share_token.read(cx).value().is_empty(),
            _ => false,
        }
    }

    pub(super) fn is_dirty(&self, cx: &App) -> bool {
        [SettingsTab::Capture, SettingsTab::Shortcuts, SettingsTab::Integrations, SettingsTab::Data]
            .into_iter()
            .any(|t| self.is_tab_dirty(t, cx))
    }
}

impl Render for SettingsWindowView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = MacHudPalette::resolve(cx.theme().is_dark(), DEFAULT_GLASS_OPACITY);
        let loc = self.locale();
        let scale = crate::theme::ui_scale_factor(self.ui_scale_pct);
        let compact_sidebar = (f32::from(window.viewport_size().width) / scale) < 620.0;

        v_flex().id("qollect-settings-root").track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                let loc = this.locale();
                let s = settings_text(loc);
                if this.recording_shortcut {
                    cx.stop_propagation();
                    let k = ev.keystroke.key.to_ascii_lowercase();
                    if k == "escape" {
                        this.recording_shortcut = false;
                        this.restore_current_hotkey();
                        this.show_toast(s.toast_hk_cancelled, window, cx);
                        return;
                    }
                    if matches!(k.as_str(), "control" | "alt" | "shift" | "platform" | "meta" | "super" | "command") { return; }
                    let mut parts: Vec<String> = Vec::new();
                    if ev.keystroke.modifiers.control { parts.push("ctrl".into()); }
                    if ev.keystroke.modifiers.alt { parts.push("alt".into()); }
                    if ev.keystroke.modifiers.shift { parts.push("shift".into()); }
                    if ev.keystroke.modifiers.platform { parts.push("win".into()); }
                    parts.push(k);
                    let spec = parts.join("+");
                    match this.handles.settings().validate_hotkey(&spec) {
                        Ok(canonical) => {
                            this.recording_shortcut = false;
                            this.shortcut_input.update(cx, |i, cx| i.set_value(canonical, window, cx));
                            this.apply_hotkey(window, cx);
                        }
                        Err(err) => this.show_error_toast(qollect_presenter::i18n::settings::invalid_hotkey(loc, &spec, &err), window, cx),
                    }
                    return;
                }
                let m = &ev.keystroke.modifiers;
                let zoom_mod = if cx.platform_info().is_mac() { m.platform && !m.control && !m.alt } else { m.control && !m.alt && !m.platform };
                if zoom_mod {
                    let delta = match ev.keystroke.key.as_str() { "=" | "+" => Some(1), "-" => Some(-1), "0" => Some(0), _ => None };
                    if let Some(d) = delta {
                        cx.stop_propagation();
                        let target = if d == 0 { qollect_presenter::DEFAULT_UI_SCALE_PCT } else { qollect_presenter::step_ui_scale_pct(this.ui_scale_pct, d) };
                        this.apply_ui_scale_pct(target, window, cx);
                        return;
                    }
                }
                if ev.keystroke.key == "escape" && !ev.keystroke.modifiers.control && !ev.keystroke.modifiers.alt {
                    if let Some(composing) = this.focused_input_composing(window, cx) {
                        if !composing { cx.stop_propagation(); this.focus_handle.focus(window, cx); cx.notify(); }
                    } else {
                        cx.stop_propagation();
                        this.close_and_return_to_hud(window, cx);
                    }
                }
            }))
            .relative().size_full().overflow_hidden().bg(palette.window_bg)
            .text_color(palette.text_primary)
            .child(
                h_flex().flex_1().min_w_0().w_full().overflow_hidden()
                    .child(
                        v_flex().flex_shrink_0().w(spx(if compact_sidebar { 48.0 } else { 164.0 })).h_full()
                            .p(spx(if compact_sidebar { 6.0 } else { 10.0 })).gap(spx(4.)).bg(palette.input_bg).border_r_1().border_color(palette.hairline)
                            .children(SettingsTab::ALL.into_iter().map(|(tab, icon)| {
                                let active = self.active_tab == tab;
                                h_flex().id(("settings-tab", tab as usize)).relative().w_full().h(spx(34.))
                                    .when(compact_sidebar, |r| r.justify_center().px(px(0.)).tooltip(text_tooltip(tab.label(loc))))
                                    .when(!compact_sidebar, |r| r.px(spx(10.)).gap(spx(8.)).items_center())
                                    .items_center().rounded(spx(RADIUS_MD)).cursor_pointer()
                                    .bg(if active { palette.accent_soft_bg } else { palette.transparent_bg() })
                                    .hover(|s| s.bg(if active { palette.accent_soft_bg } else { palette.hover_pill_bg }))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if this.active_tab != tab { this.cancel_shortcut_recording(); this.active_tab = tab; cx.notify(); }
                                    }))
                                    .child(lucide_icon(icon, 14.0, if active { palette.accent } else { palette.text_secondary }))
                                    .when(!compact_sidebar, |r| r.child(div().flex_1().truncate().text_size(spx(TEXT_SUBTITLE)).text_color(if active { palette.accent } else { palette.text_primary }).child(tab.label(loc))))
                                    .when(tab == SettingsTab::About && self.handles.available_update().is_some(), |r| {
                                        r.child(div().when(compact_sidebar, |d| d.absolute().top(spx(6.)).right(spx(6.))).w(spx(6.)).h(spx(6.)).rounded(spx(RADIUS_PILL)).bg(palette.accent))
                                    })
                                    .when(self.is_tab_dirty(tab, cx), |r| {
                                        r.child(div().when(compact_sidebar, |d| d.absolute().top(spx(6.)).right(spx(6.))).w(spx(6.)).h(spx(6.)).rounded(spx(RADIUS_PILL)).bg(palette.favorite_gold))
                                    })
                            }))
                            .child(div().flex_1())
                            .when(!compact_sidebar, |col| col.child(div().px(spx(8.)).py(spx(4.)).font_family(cx.theme().mono_font_family.clone()).text_size(spx(TEXT_MICRO)).text_color(palette.text_tertiary).child(format!("Qollect v{}", env!("QOLLECT_APP_VERSION"))))),
                    )
                    .child(
                        div().id("settings-scroll-body").flex_1().min_w_0().h_full().overflow_hidden().overflow_y_scroll().p(spx(18.))
                            .child(match self.active_tab {
                                SettingsTab::General => self.render_general_tab(compact_sidebar, &palette, cx),
                                SettingsTab::Capture => self.render_capture_tab(&palette, cx),
                                SettingsTab::Shortcuts => self.render_shortcuts_tab(&palette, cx),
                                SettingsTab::Integrations => self.render_integrations_tab(&palette, cx),
                                SettingsTab::Data => self.render_data_tab(&palette, cx),
                                SettingsTab::About => self.render_about_tab(&palette, cx),
                            }),
                    ),
            )
            .when_some(self.toast.clone(), |root, (msg, is_error)| {
                let toast_bg = palette.toast_bg(is_error);
                root.child(div().absolute().bottom(spx(14.)).left(spx(if compact_sidebar { 62.0 } else { 180.0 })).right(spx(18.)).flex().justify_center()
                    .child(div().px(spx(14.)).py(spx(6.)).rounded(spx(RADIUS_PILL)).bg(toast_bg).border_1().border_color(palette.toast_border()).text_size(spx(TEXT_META)).text_color(palette.text_on_accent).shadow(palette.drawer_shadows()).child(msg)))
            })
    }
}

#[cfg(test)]
impl SettingsWindowView {
    pub(crate) fn new(
        handles: SettingsRuntimeHandles,
        window_handle: AnyWindowHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let snap = handles.settings().load_snapshot_sync();
        Self::with_snapshot(handles, snap, window_handle, window, cx)
    }
}
