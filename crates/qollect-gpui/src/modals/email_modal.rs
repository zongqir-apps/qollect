//! [CORE MANDATORY FEATURE — DO NOT REMOVE]
//! Standalone intranet SMTP Email Relay modal (`发到邮箱` + SMTP config/test).
//! Zero hardcoded CJK literals (uses `qollect_presenter::email_text`), zero `qollect_core::`, zero `unsafe`.

use std::sync::atomic::{AtomicU64, Ordering};

use gpui_kit::component::{h_flex, input::InputState, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, Context, Entity, MouseButton,
    TestSupportExt as _, Window, div, ease_out_quint, px,
};
use qollect_presenter::{
    EmailRelayConfig, Locale, PresenterAction, build_merged_email_relay_config,
    cycle_smtp_encryption, email_text, split_email_recipients,
};

use crate::keymap::{HudSaveQuickNote, HudSmartEscape};
use crate::modals::{
    field_input_box, modal_backdrop, modal_card, modal_card_max_height, modal_close_btn,
    modal_header,
};
use crate::theme::{ANIM_FAST_MS, MacHudPalette, RADIUS_MD, TEXT_META, TEXT_MICRO, rect_action_btn, spx};

static EMAIL_MODAL_SEQ: AtomicU64 = AtomicU64::new(1);

pub struct EmailModalState {
    pub seq: u64,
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
            seq: EMAIL_MODAL_SEQ.fetch_add(1, Ordering::Relaxed),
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
                let cur = self.smtp_port.read(cx).value().to_string();
                let (next_enc, next_port) = cycle_smtp_encryption(&self.encryption, &cur);
                self.encryption = next_enc.to_string();
                if let Some(port) = next_port {
                    self.smtp_port.update(cx, |p, cx| p.set_value(port, window, cx));
                }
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
            recipients: split_email_recipients(&self.recipients.read(cx).value()),
            custom_subject: non_empty(&self.subject.read(cx).value()),
            body_note: non_empty(&self.note.read(cx).value()),
        }
    }

    pub fn build_config(&self, cx: &App) -> EmailRelayConfig {
        build_merged_email_relay_config(
            &self.base_config,
            self.enabled,
            self.allow_insecure_certs,
            &self.smtp_host.read(cx).value(),
            &self.smtp_port.read(cx).value(),
            &self.encryption,
            &self.username.read(cx).value(),
            &self.password.read(cx).value(),
            &self.from_address.read(cx).value(),
            &self.default_recipients.read(cx).value(),
            false,
        )
    }

    pub fn encryption_label(&self, locale: Locale) -> &'static str {
        let t = email_text(locale);
        match self.encryption.as_str() { "starttls" => t.label_enc_starttls, "none" => t.label_enc_none, _ => t.label_enc_tls }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmailModalEvent { Close, ToggleMode, ToggleEnabled, ToggleInsecureCerts, CycleEncryption, SaveConfig, TestConnection, SendNow }

fn non_empty(raw: &str) -> Option<String> {
    let t = raw.trim();
    (!t.is_empty()).then(|| t.to_string())
}

fn chip_btn<V: 'static, F>(id: &'static str, label: &'static str, active: bool, p: &MacHudPalette, cx: &mut Context<V>, ev: EmailModalEvent, on_ev: F) -> impl IntoElement
where F: Fn(&mut V, EmailModalEvent, &mut Window, &mut Context<V>) + 'static {
    let hover_bg = if active { p.accent_soft_bg } else { p.hover_pill_bg };
    div().id(id).test_support().h(spx(26.)).px(spx(10.)).rounded(spx(RADIUS_MD))
        .bg(if active { p.accent_soft_bg } else { p.chip_bg }).text_size(spx(TEXT_META)).text_color(if active { p.accent } else { p.text_secondary })
        .flex().items_center().justify_center().cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .on_click(cx.listener(move |v, _, w, cx| { cx.stop_propagation(); on_ev(v, ev, w, cx); })).child(label)
}

fn labeled_email_field(label: &'static str, state: &Entity<InputState>, id: &'static str, p: &MacHudPalette) -> impl IntoElement {
    v_flex().w_full().min_w_0().gap(spx(2.))
        .child(div().text_size(spx(TEXT_MICRO)).text_color(p.text_tertiary).truncate().child(label))
        .child(field_input_box(state, id, Some(label), p))
}

pub fn render_email_modal<V: 'static, F>(modal: &EmailModalState, locale: Locale, corner_r: f32, p: &MacHudPalette, window: &Window, cx: &mut Context<V>, on_event: F) -> AnyElement
where F: Fn(&mut V, EmailModalEvent, &mut Window, &mut Context<V>) + Clone + 'static {
    let t = email_text(locale);
    let title = if modal.config_mode { t.modal_title_config } else { t.modal_title_send };
    let summary = if modal.item_summary.trim().is_empty() { t.summary_empty } else { modal.item_summary.as_str() };
    let (on_esc, on_enter, on_x) = (on_event.clone(), on_event.clone(), on_event.clone());
    let primary_ev = if modal.config_mode { EmailModalEvent::SaveConfig } else { EmailModalEvent::SendNow };
    let body = if modal.config_mode {
        v_flex().w_full().gap(spx(6.))
            .child(h_flex().w_full().min_w_0().gap(spx(6.)).child(div().flex_1().min_w_0().child(labeled_email_field(t.lbl_smtp_host, &modal.smtp_host, "em-host", p))).child(div().w(spx(74.)).flex_shrink_0().child(labeled_email_field(t.lbl_smtp_port, &modal.smtp_port, "em-port", p))))
            .child(labeled_email_field(t.lbl_from_address, &modal.from_address, "em-from", p))
            .child(labeled_email_field(t.lbl_username, &modal.username, "em-user", p))
            .child(labeled_email_field(t.lbl_password, &modal.password, "em-pass", p))
            .child(labeled_email_field(t.lbl_default_recipients, &modal.default_recipients, "em-def-recips", p))
            .child(h_flex().w_full().flex_wrap().gap(spx(5.))
                .child(chip_btn("btn-email-enable", t.label_enable_relay, modal.enabled, p, cx, EmailModalEvent::ToggleEnabled, on_event.clone()))
                .child(chip_btn("btn-email-enc", modal.encryption_label(locale), true, p, cx, EmailModalEvent::CycleEncryption, on_event.clone()))
                .child(chip_btn("btn-email-insecure", t.label_insecure_certs, modal.allow_insecure_certs, p, cx, EmailModalEvent::ToggleInsecureCerts, on_event.clone())))
            .into_any_element()
    } else {
        v_flex().w_full().gap(spx(6.))
            .child(div().w_full().px(spx(8.)).py(spx(5.)).rounded(spx(RADIUS_MD)).bg(p.chip_bg).text_size(spx(TEXT_META)).text_color(p.text_secondary).truncate().child(summary.to_string()))
            .child(labeled_email_field(t.lbl_recipients, &modal.recipients, "em-recips", p))
            .child(labeled_email_field(t.lbl_subject, &modal.subject, "em-subject", p))
            .child(labeled_email_field(t.lbl_note, &modal.note, "em-note", p))
            .into_any_element()
    };
    let (on_mode, on_test, on_pri) = (on_event.clone(), on_event.clone(), on_event);
    let close_btn = modal_close_btn("btn-email-close", Some(t.btn_close), p)
        .on_click(cx.listener(move |v, _, w, cx| { cx.stop_propagation(); on_x(v, EmailModalEvent::Close, w, cx); }));
    modal_backdrop("hud-email-modal", corner_r, p)
        .on_action(cx.listener(move |v, _: &HudSmartEscape, w, cx| { cx.stop_propagation(); on_esc(v, EmailModalEvent::Close, w, cx); }))
        .on_action(cx.listener(move |v, _: &HudSaveQuickNote, w, cx| { cx.stop_propagation(); on_enter(v, primary_ev, w, cx); }))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            modal_card("hud-email-card", 360.0, p).max_h(px(modal_card_max_height(window))).overflow_y_scroll()
                .child(modal_header("mail", title, close_btn, p))
                .child(body)
                .when_some(modal.send_error.clone(), |col, err| col.child(div().text_size(spx(TEXT_META)).text_color(p.danger_fg).child(err)))
                .child(h_flex().w_full().items_center().justify_between().gap(spx(6.))
                    .child(chip_btn("btn-email-toggle-mode", if modal.config_mode { t.btn_back_send } else { t.btn_config }, false, p, cx, EmailModalEvent::ToggleMode, on_mode))
                    .child(h_flex().gap(spx(6.))
                        .when(modal.config_mode, |r| r.child(chip_btn("btn-email-test-cfg", t.btn_test_cfg, false, p, cx, EmailModalEvent::TestConnection, on_test)))
                        .child(rect_action_btn(
                            if modal.config_mode { "btn-email-save-cfg" } else { "btn-email-send" },
                            if modal.config_mode { t.btn_save_cfg } else if modal.is_sending { t.btn_sending } else { t.btn_send },
                            !modal.is_sending, p,
                        ).h(spx(26.)).px(spx(12.)).on_click(cx.listener(move |v, _, w, cx| { cx.stop_propagation(); on_pri(v, primary_ev, w, cx); })))))
                .with_animation(
                    ("hud-email-card-anim", modal.seq),
                    Animation::new(crate::theme::anim_duration(ANIM_FAST_MS)).with_easing(ease_out_quint()),
                    |el, d| el.opacity(0.35 + 0.65 * d).mt(spx((1.0 - d) * 6.0)),
                ),
        )
        .into_any_element()
}
