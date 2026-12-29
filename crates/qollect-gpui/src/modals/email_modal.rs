//! [CORE MANDATORY FEATURE — DO NOT REMOVE]
//! Standalone intranet SMTP Email Relay modal (`发到邮箱` + SMTP config/test).
//! Zero hardcoded CJK literals (uses `qollect_presenter::email_text`), zero `qollect_core::`, zero `unsafe`.

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{h_flex, input::{Input, InputState}, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, Entity, MouseButton, TestSupportExt as _, Window, div, px};
use qollect_presenter::{EmailRelayConfig, Locale, PresenterAction, email_text};

use crate::keymap::{HUD_QUICK_NOTE_CONTEXT, HudSaveQuickNote, HudSmartEscape};
use crate::theme::{MacHudPalette, lucide_icon, text_tooltip};

pub struct EmailModalState {
    pub item_id: String,
    pub item_summary: String,
    pub config_mode: bool,
    pub is_sending: bool,
    pub send_error: Option<String>,
    pub enabled: bool,
    pub allow_insecure_certs: bool,
    pub encryption: String,
    pub base_config: EmailRelayConfig,
    pub recipients: Entity<InputState>,
    pub subject: Entity<InputState>,
    pub note: Entity<InputState>,
    pub smtp_host: Entity<InputState>,
    pub smtp_port: Entity<InputState>,
    pub username: Entity<InputState>,
    pub password: Entity<InputState>,
    pub from_address: Entity<InputState>,
    pub default_recipients: Entity<InputState>,
}

impl EmailModalState {
    pub fn new(item_id: String, item_summary: String, cfg: &EmailRelayConfig, locale: Locale, window: &mut Window, cx: &mut App) -> Self {
        let t = email_text(locale);
        let mk = |ph: &'static str, val: String, w: &mut Window, cx: &mut App| cx.new(|cx| InputState::new(w, cx).placeholder(ph).default_value(val));
        let def_r = if !cfg.default_recipients.is_empty() { cfg.default_recipients.join(", ") } else if cfg.send_to_self_by_default { cfg.from_address.clone() } else { String::new() };
        let recipients = mk(t.ph_recipients, def_r, window, cx);
        let subject = mk(t.ph_subject, String::new(), window, cx);
        let note = mk(t.ph_note, String::new(), window, cx);
        let smtp_host = mk(t.ph_smtp_host, cfg.smtp_host.clone(), window, cx);
        let smtp_port = mk(t.ph_smtp_port, cfg.smtp_port.to_string(), window, cx);
        let username = mk(t.ph_username, cfg.username.clone(), window, cx);
        let pass_ph = if !cfg.password.is_empty() { t.ph_password_saved } else { t.ph_password_empty };
        let password = cx.new(|cx| InputState::new(window, cx).placeholder(pass_ph).masked(true));
        let from_address = mk(t.ph_from_address, cfg.from_address.clone(), window, cx);
        let default_recipients = mk(t.ph_default_recipients, cfg.default_recipients.join(", "), window, cx);
        let config_mode = !cfg.enabled || cfg.smtp_host.trim().is_empty();
        if config_mode { smtp_host.update(cx, |i, cx| i.focus(window, cx)); } else { recipients.update(cx, |i, cx| i.focus(window, cx)); }
        Self {
            item_id, item_summary, config_mode, is_sending: false, send_error: None,
            enabled: cfg.enabled || config_mode, allow_insecure_certs: cfg.allow_insecure_certs,
            encryption: if cfg.encryption.is_empty() { "tls".to_string() } else { cfg.encryption.clone() },
            base_config: cfg.clone(), recipients, subject, note, smtp_host, smtp_port, username, password, from_address, default_recipients,
        }
    }

    pub fn apply_local_event(&mut self, ev: EmailModalEvent, window: &mut Window, cx: &mut App) -> bool {
        match ev {
            EmailModalEvent::ToggleMode => {
                self.config_mode = !self.config_mode;
                if self.config_mode { self.smtp_host.update(cx, |i, cx| i.focus(window, cx)); } else { self.recipients.update(cx, |i, cx| i.focus(window, cx)); }
                true
            }
            EmailModalEvent::ToggleEnabled => { self.enabled = !self.enabled; true }
            EmailModalEvent::ToggleInsecureCerts => { self.allow_insecure_certs = !self.allow_insecure_certs; true }
            EmailModalEvent::CycleEncryption => {
                let (next_enc, next_port) = match self.encryption.as_str() { "tls" => ("starttls", "587"), "starttls" => ("none", "25"), _ => ("tls", "465") };
                self.encryption = next_enc.to_string();
                let cur = self.smtp_port.read(cx).value().trim().to_string();
                if matches!(cur.as_str(), "" | "465" | "587" | "25") { self.smtp_port.update(cx, |p, cx| p.set_value(next_port, window, cx)); }
                true
            }
            _ => false,
        }
    }

    pub fn apply_saved_config(&mut self, refreshed: EmailRelayConfig, window: &mut Window, cx: &mut App) {
        self.base_config = refreshed.clone();
        self.config_mode = false;
        if self.recipients.read(cx).value().trim().is_empty() {
            let recips = if !refreshed.default_recipients.is_empty() { refreshed.default_recipients.join(", ") } else { refreshed.from_address.clone() };
            if !recips.is_empty() { self.recipients.update(cx, |i, cx| i.set_value(recips, window, cx)); }
        }
        self.password.update(cx, |p, cx| p.set_value("", window, cx));
        self.recipients.update(cx, |i, cx| i.focus(window, cx));
    }

    pub fn build_send_action(&self, cx: &App) -> PresenterAction {
        PresenterAction::SendItemEmail {
            item_id: self.item_id.clone(),
            recipients: split_emails(&self.recipients.read(cx).value()),
            custom_subject: non_empty(&self.subject.read(cx).value()),
            body_note: non_empty(&self.note.read(cx).value()),
        }
    }

    pub fn build_config(&self, cx: &App) -> EmailRelayConfig {
        let entered_pass = self.password.read(cx).value().to_string();
        let mut cfg = self.base_config.clone();
        cfg.enabled = self.enabled;
        cfg.allow_insecure_certs = self.allow_insecure_certs;
        cfg.smtp_host = self.smtp_host.read(cx).value().trim().to_string();
        cfg.smtp_port = self.smtp_port.read(cx).value().trim().parse::<u16>().unwrap_or(465);
        cfg.encryption = self.encryption.clone();
        cfg.username = self.username.read(cx).value().trim().to_string();
        cfg.password = if entered_pass.is_empty() { self.base_config.password.clone() } else { entered_pass };
        cfg.from_address = self.from_address.read(cx).value().trim().to_string();
        cfg.default_recipients = split_emails(&self.default_recipients.read(cx).value());
        cfg
    }

    pub fn encryption_label(&self, locale: Locale) -> &'static str {
        let t = email_text(locale);
        match self.encryption.as_str() { "starttls" => t.label_enc_starttls, "none" => t.label_enc_none, _ => t.label_enc_tls }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmailModalEvent { Close, ToggleMode, ToggleEnabled, ToggleInsecureCerts, CycleEncryption, SaveConfig, TestConnection, SendNow }

fn split_emails(raw: &str) -> Vec<String> {
    raw.split([',', ';', '，', '；']).map(str::trim).filter(|s| !s.is_empty()).map(ToString::to_string).collect()
}

fn non_empty(raw: &str) -> Option<String> {
    let t = raw.trim();
    (!t.is_empty()).then(|| t.to_string())
}

fn field_box(state: &Entity<InputState>, id: &'static str, p: &MacHudPalette) -> impl IntoElement {
    div().w_full().h(px(30.)).px(px(8.)).rounded(px(7.)).bg(p.input_bg).border_1().border_color(p.input_border)
        .flex().items_center().child(Input::new(state).id(id).appearance(false).bordered(false).w_full())
}

fn chip_btn<V: 'static, F>(id: &'static str, label: &'static str, active: bool, p: &MacHudPalette, cx: &mut Context<V>, ev: EmailModalEvent, on_ev: F) -> impl IntoElement
where F: Fn(&mut V, EmailModalEvent, &mut Window, &mut Context<V>) + 'static {
    div().id(id).test_support().h(px(26.)).px(px(10.)).rounded(px(7.))
        .bg(if active { p.accent_soft_bg } else { p.chip_bg }).text_size(px(11.)).text_color(if active { p.accent } else { p.text_secondary })
        .flex().items_center().justify_center().cursor_pointer()
        .on_click(cx.listener(move |v, _, w, cx| { cx.stop_propagation(); on_ev(v, ev, w, cx); })).child(label)
}

pub fn render_email_modal<V: 'static, F>(modal: &EmailModalState, locale: Locale, corner_r: f32, p: &MacHudPalette, cx: &mut Context<V>, on_event: F) -> AnyElement
where F: Fn(&mut V, EmailModalEvent, &mut Window, &mut Context<V>) + Clone + 'static {
    let t = email_text(locale);
    let title = if modal.config_mode { t.modal_title_config } else { t.modal_title_send };
    let summary = if modal.item_summary.trim().is_empty() { t.summary_empty } else { modal.item_summary.as_str() };
    let (on_bg, on_esc, on_enter, on_x) = (on_event.clone(), on_event.clone(), on_event.clone(), on_event.clone());
    let primary_ev = if modal.config_mode { EmailModalEvent::SaveConfig } else { EmailModalEvent::SendNow };
    let body = if modal.config_mode {
        v_flex().w_full().gap(px(6.))
            .child(h_flex().w_full().gap(px(6.)).child(div().flex_1().child(field_box(&modal.smtp_host, "em-host", p))).child(div().w(px(74.)).child(field_box(&modal.smtp_port, "em-port", p))))
            .child(field_box(&modal.from_address, "em-from", p)).child(field_box(&modal.username, "em-user", p))
            .child(field_box(&modal.password, "em-pass", p)).child(field_box(&modal.default_recipients, "em-def-recips", p))
            .child(h_flex().w_full().flex_wrap().gap(px(5.))
                .child(chip_btn("btn-email-enable", t.label_enable_relay, modal.enabled, p, cx, EmailModalEvent::ToggleEnabled, on_event.clone()))
                .child(chip_btn("btn-email-enc", modal.encryption_label(locale), true, p, cx, EmailModalEvent::CycleEncryption, on_event.clone()))
                .child(chip_btn("btn-email-insecure", t.label_insecure_certs, modal.allow_insecure_certs, p, cx, EmailModalEvent::ToggleInsecureCerts, on_event.clone())))
            .into_any_element()
    } else {
        v_flex().w_full().gap(px(6.))
            .child(div().w_full().px(px(8.)).py(px(5.)).rounded(px(7.)).bg(p.chip_bg).text_size(px(11.)).text_color(p.text_secondary).truncate().child(summary.to_string()))
            .child(field_box(&modal.recipients, "em-recips", p)).child(field_box(&modal.subject, "em-subject", p)).child(field_box(&modal.note, "em-note", p))
            .into_any_element()
    };
    let (on_mode, on_test, on_pri) = (on_event.clone(), on_event.clone(), on_event);
    div().id("hud-email-modal").test_support().key_context(HUD_QUICK_NOTE_CONTEXT).occlude().absolute().inset_0().size_full()
        .rounded(px(corner_r)).bg(p.modal_scrim()).flex().items_center().justify_center().px(px(14.))
        .on_action(cx.listener(move |v, _: &HudSmartEscape, w, cx| { cx.stop_propagation(); on_esc(v, EmailModalEvent::Close, w, cx); }))
        .on_action(cx.listener(move |v, _: &HudSaveQuickNote, w, cx| { cx.stop_propagation(); on_enter(v, primary_ev, w, cx); }))
        .on_mouse_down(MouseButton::Left, cx.listener(move |v, _, w, cx| { cx.stop_propagation(); on_bg(v, EmailModalEvent::Close, w, cx); }))
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .child(
            v_flex().id("hud-email-card").w_full().max_w(px(360.)).max_h(px(410.)).overflow_y_scroll().p(px(12.)).gap(px(8.)).rounded(px(12.))
                .bg(p.drawer_bg).border_1().border_color(p.input_border).shadow(p.drawer_shadows())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(h_flex().w_full().items_center().justify_between()
                    .child(h_flex().items_center().gap(px(5.)).child(lucide_icon("mail", 13.0, p.accent)).child(div().text_size(px(12.5)).font_medium().text_color(p.text_primary).child(title)))
                    .child(div().id("btn-email-close").test_support().w(px(22.)).h(px(22.)).rounded(px(99.)).bg(p.chip_bg).flex().items_center().justify_center().cursor_pointer()
                        .tooltip(text_tooltip(t.btn_close)).on_click(cx.listener(move |v, _, w, cx| { cx.stop_propagation(); on_x(v, EmailModalEvent::Close, w, cx); })).child(lucide_icon("x", 11.5, p.text_secondary))))
                .child(body)
                .when_some(modal.send_error.clone(), |col, err| col.child(div().text_size(px(11.)).text_color(p.danger_fg).child(err)))
                .child(h_flex().w_full().items_center().justify_between().gap(px(6.))
                    .child(chip_btn("btn-email-toggle-mode", if modal.config_mode { t.btn_back_send } else { t.btn_config }, false, p, cx, EmailModalEvent::ToggleMode, on_mode))
                    .child(h_flex().gap(px(6.))
                        .when(modal.config_mode, |r| r.child(chip_btn("btn-email-test-cfg", t.btn_test_cfg, false, p, cx, EmailModalEvent::TestConnection, on_test)))
                        .child(div().id(if modal.config_mode { "btn-email-save-cfg" } else { "btn-email-send" }).test_support().h(px(26.)).px(px(12.)).rounded(px(99.)).bg(p.accent)
                            .text_size(px(11.5)).font_medium().text_color(p.text_on_accent).flex().items_center().justify_center().cursor_pointer()
                            .on_click(cx.listener(move |v, _, w, cx| { cx.stop_propagation(); on_pri(v, primary_ev, w, cx); }))
                            .child(if modal.config_mode { t.btn_save_cfg } else if modal.is_sending { t.btn_sending } else { t.btn_send })))),
        )
        .into_any_element()
}
