//! Independent on-demand `720x560` GPUI Settings Window (0 MB idle memory when closed).
//! Covers General, Capture, Shortcuts (live Win32 hotkey rebind), Integrations (SMTP, AI, OCR, Collector), and Data.

mod actions;
mod handles;
mod panels;

pub use handles::SettingsRuntimeHandles;

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{
    ActiveTheme as _, h_flex,
    input::{InputEvent, InputState},
    v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyWindowHandle, Context, Entity, FocusHandle, KeyDownEvent, SharedString, Subscription,
    Window, WindowControlArea, div, px,
};
use qollect_presenter::{
    AiSettingsDto, CollectorSettingsDto, EmailRelayConfig, GeneralSettingsDto, Locale,
    OcrSettingsDto, ShareRelaySettingsDto, StorageSummaryDto, settings_text,
};

use crate::theme::{DEFAULT_GLASS_OPACITY, MacHudPalette, RADIUS_MD, RADIUS_PILL, RADIUS_SM, TEXT_MICRO, lucide_icon};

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
    pub(super) ai: AiSettingsDto,
    pub(super) ocr: OcrSettingsDto,
    pub(super) collector: CollectorSettingsDto,
    pub(super) share_relay: ShareRelaySettingsDto,
    pub(super) storage: StorageSummaryDto,
    pub(super) recording_shortcut: bool,
    pub(super) clear_all_armed: bool,
    pub(super) clear_all_seq: u64,
    pub(super) update_checking: bool,
    pub(super) update_downloading: bool,
    pub(super) update_progress: Option<(u64, Option<u64>)>,
    pub(super) update_status: Option<String>,
    pub(super) update_error: Option<String>,
    pub(super) toast: Option<(SharedString, bool)>,
    pub(super) toast_seq: u64,
    // Form input entities
    pub(super) shortcut_input: Entity<InputState>,
    _shortcut_sub: Subscription,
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

impl SettingsWindowView {
    #[inline]
    pub(super) fn locale(&self) -> Locale {
        Locale::from_tag(&self.general.language)
    }

    pub(crate) fn new(
        handles: SettingsRuntimeHandles,
        window_handle: AnyWindowHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let snap = handles.settings().load_snapshot_sync();
        let general = snap.general;
        let autostart_actual = snap.autostart_actual;
        let email = snap.email;
        let ai = snap.ai;
        let ocr = snap.ocr;
        let collector = snap.collector;
        let share_relay = snap.share_relay;
        let storage = snap.storage;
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
            ai,
            ocr,
            collector,
            share_relay,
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

    pub(super) fn refresh_locale_placeholders(&self, window: &mut Window, cx: &mut Context<Self>) {
        let s = settings_text(self.locale());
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
}

impl Render for SettingsWindowView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = MacHudPalette::resolve(cx.theme().is_dark(), DEFAULT_GLASS_OPACITY);
        let loc = self.locale();
        let s = settings_text(loc);

        v_flex()
            .id("qollect-settings-root")
            .track_focus(&self.focus_handle)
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
            .rounded(px(self.handles.settings().window_corner_radius_px()))
            .border_1()
            .border_color(palette.window_border)
            .overflow_hidden()
            .bg(palette.window_bg)
            .shadow(palette.window_rim_shadows())
            .text_color(palette.text_primary)
            .child(
                h_flex()
                    .w_full().h(px(40.)).px(px(12.)).items_center().justify_between()
                    .border_b_1().border_color(palette.hairline)
                    .child(
                        h_flex().items_center().gap(px(8.))
                            .child(lucide_icon("settings", 14.0, palette.accent))
                            .child(div().text_size(px(13.)).font_medium().child(s.window_title)),
                    )
                    .child(div().flex_1().h_full().window_control_area(WindowControlArea::Drag))
                    .child(
                        div().id("btn-settings-close").w(px(26.)).h(px(26.)).rounded(px(RADIUS_SM))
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
                    .min_w_0()
                    .w_full()
                    .overflow_hidden()
                    .child(
                        v_flex()
                            .flex_shrink_0()
                            .w(px(164.))
                            .h_full()
                            .p(px(10.))
                            .gap(px(4.))
                            .bg(palette.input_bg)
                            .border_r_1()
                            .border_color(palette.hairline)
                            .children(SettingsTab::ALL.into_iter().map(|(tab, icon)| {
                                let active = self.active_tab == tab;
                                h_flex()
                                    .id(("settings-tab", tab as usize))
                                    .w_full().h(px(34.)).px(px(10.)).gap(px(8.)).items_center()
                                    .rounded(px(RADIUS_MD)).cursor_pointer()
                                    .bg(if active { palette.accent_soft_bg } else { palette.transparent_bg() })
                                    .hover(|s| s.bg(if active { palette.accent_soft_bg } else { palette.hover_pill_bg }))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if this.active_tab != tab {
                                            this.cancel_shortcut_recording();
                                            this.active_tab = tab;
                                            cx.notify();
                                        }
                                    }))
                                    .child(lucide_icon(icon, 14.0, if active { palette.accent } else { palette.text_secondary }))
                                    .child(div().flex_1().text_size(px(12.5)).text_color(if active { palette.accent } else { palette.text_primary }).child(tab.label(loc)))
                                    .when(tab == SettingsTab::About && self.handles.available_update().is_some(), |r| {
                                        r.child(div().w(px(6.)).h(px(6.)).rounded(px(RADIUS_PILL)).bg(palette.accent))
                                    })
                            }))
                            .child(div().flex_1())
                            .child(
                                div().px(px(8.)).py(px(4.)).font_family(cx.theme().mono_font_family.clone()).text_size(px(TEXT_MICRO)).text_color(palette.text_tertiary)
                                    .child(format!("Qollect v{}", env!("QOLLECT_APP_VERSION"))),
                            ),
                    )
                    .child(
                        div()
                            .id("settings-scroll-body")
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_hidden()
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
                let toast_bg = palette.toast_bg(is_error);
                root.child(
                    div().absolute().bottom(px(14.)).left(px(180.)).right(px(18.)).flex().justify_center().child(
                        div().px(px(14.)).py(px(6.)).rounded(px(RADIUS_PILL)).bg(toast_bg)
                            .border_1().border_color(palette.toast_border())
                            .text_size(px(11.5)).text_color(palette.text_on_accent).shadow(palette.drawer_shadows())
                            .child(msg),
                    ),
                )
            })
    }
}
