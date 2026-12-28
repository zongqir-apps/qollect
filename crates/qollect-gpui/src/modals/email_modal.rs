//! Standalone Email Relay UI module (`发到邮箱` + SMTP 配置/测试连接).
//! Strictly decoupled from `hud_view.rs`: reads masked `EmailRelayConfig` and dispatches
//! `PresenterAction::{SendItemEmail, SaveEmailRelayConfig, TestEmailRelayConnection}`.

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{
    h_flex,
    input::{Input, InputState},
    v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, Entity, MouseButton, Window, WindowControlArea, div, px};
use qollect_presenter::{EmailRelayConfig, PresenterAction};

use crate::keymap::{HUD_QUICK_NOTE_CONTEXT, HudSaveQuickNote, HudSmartEscape};
use crate::theme::{MacHudPalette, lucide_icon};

pub struct EmailModalState {
    pub item_id: String,
    pub item_summary: String,
    pub config_mode: bool,
    pub is_sending: bool,
    pub send_error: Option<String>,
    pub enabled: bool,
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
    pub fn new(
        item_id: String,
        item_summary: String,
        cfg: &EmailRelayConfig,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let mk = |ph: &'static str, val: String, window: &mut Window, cx: &mut App| {
            cx.new(|cx| InputState::new(window, cx).placeholder(ph).default_value(val))
        };
        let default_recips = if !cfg.default_recipients.is_empty() {
            cfg.default_recipients.join(", ")
        } else if cfg.send_to_self_by_default && !cfg.from_address.is_empty() {
            cfg.from_address.clone()
        } else {
            String::new()
        };
        let recipients = mk("收件人邮箱 (多个用逗号分隔，留空发给默认收件人)", default_recips.clone(), window, cx);
        let subject = mk("自定义主题 (留空自动生成)", String::new(), window, cx);
        let note = mk("附言备注 (可选)", String::new(), window, cx);
        let smtp_host = mk("smtp.exmail.qq.com", cfg.smtp_host.clone(), window, cx);
        let smtp_port = mk("465", cfg.smtp_port.to_string(), window, cx);
        let username = mk("SMTP 登录账号 (通常同发件人邮箱)", cfg.username.clone(), window, cx);
        let has_saved_password = !cfg.password.is_empty();
        let password = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(if has_saved_password {
                    "已保存密码/授权码，留空保持不变"
                } else {
                    "SMTP 密码 / 授权码"
                })
                .masked(true)
        });
        let from_address = mk("发件人邮箱", cfg.from_address.clone(), window, cx);
        let default_recipients = mk("默认收件人 (逗号分隔)", cfg.default_recipients.join(", "), window, cx);

        let config_mode = !cfg.enabled || cfg.smtp_host.trim().is_empty();
        if config_mode {
            smtp_host.update(cx, |i, cx| i.focus(window, cx));
        } else {
            recipients.update(cx, |i, cx| i.focus(window, cx));
        }

        Self {
            item_id,
            item_summary,
            config_mode,
            is_sending: false,
            send_error: None,
            enabled: cfg.enabled || config_mode,
            encryption: if cfg.encryption.is_empty() { "tls".to_string() } else { cfg.encryption.clone() },
            base_config: cfg.clone(),
            recipients,
            subject,
            note,
            smtp_host,
            smtp_port,
            username,
            password,
            from_address,
            default_recipients,
        }
    }

    pub fn build_send_action(&self, cx: &App) -> PresenterAction {
        let recipients = split_emails(&self.recipients.read(cx).value());
        let custom_subject = non_empty(&self.subject.read(cx).value());
        let body_note = non_empty(&self.note.read(cx).value());
        PresenterAction::SendItemEmail {
            item_id: self.item_id.clone(),
            recipients,
            custom_subject,
            body_note,
        }
    }

    pub fn build_config(&self, cx: &App) -> EmailRelayConfig {
        let port = self.smtp_port.read(cx).value().trim().parse::<u16>().unwrap_or(465);
        let entered_pass = self.password.read(cx).value().to_string();
        let password = if entered_pass.is_empty() {
            self.base_config.password.clone()
        } else {
            entered_pass
        };
        let mut cfg = self.base_config.clone();
        cfg.enabled = self.enabled;
        cfg.smtp_host = self.smtp_host.read(cx).value().trim().to_string();
        cfg.smtp_port = port;
        cfg.encryption = self.encryption.clone();
        cfg.username = self.username.read(cx).value().trim().to_string();
        cfg.password = password;
        cfg.from_address = self.from_address.read(cx).value().trim().to_string();
        cfg.default_recipients = split_emails(&self.default_recipients.read(cx).value());
        cfg
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmailModalEvent {
    Close,
    ToggleMode,
    ToggleEnabled,
    CycleEncryption,
    SaveConfig,
    TestConnection,
    SendNow,
}

pub fn render_email_modal<V: 'static, F>(
    modal: &EmailModalState,
    corner_r: f32,
    palette: &MacHudPalette,
    cx: &mut Context<V>,
    on_event: F,
) -> AnyElement
where
    F: Fn(&mut V, EmailModalEvent, &mut Window, &mut Context<V>) + Clone + 'static,
{
    let field = |label: &'static str, input: &Entity<InputState>, id: &'static str, secret: bool| {
        let inp = Input::new(input).id(id).appearance(false).bordered(false).w_full();
        v_flex().w_full().gap(px(4.))
            .child(div().text_size(px(11.)).text_color(palette.text_secondary).child(label))
            .child(
                div().w_full().h(px(30.)).px(px(8.)).rounded(px(7.))
                    .bg(palette.input_bg).border_1().border_color(palette.input_border)
                    .flex().items_center()
                    .child(if secret { inp.mask_toggle() } else { inp }),
            )
    };

    let pill_btn = |id: &'static str, label: &'static str, primary: bool, ev: EmailModalEvent, on_ev: &F, cx: &mut Context<V>| {
        let on_ev = on_ev.clone();
        div()
            .id(id).h(px(28.)).px(px(13.)).rounded(px(99.))
            .bg(if primary { palette.accent } else { palette.chip_bg })
            .text_color(if primary { palette.text_on_accent } else { palette.text_primary })
            .text_size(px(11.5)).font_semibold().flex().items_center().justify_center().cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                on_ev(this, ev, window, cx);
            }))
            .child(label)
    };

    let ev_close = on_event.clone();
    let ev_esc = on_event.clone();
    let ev_ctrl_enter = on_event.clone();
    let is_cfg = modal.config_mode;
    let ev_mode = on_event.clone();
    let ev_enc = on_event.clone();
    let ev_en = on_event.clone();

    v_flex()
        .id("hud-email-modal")
        .key_context(HUD_QUICK_NOTE_CONTEXT)
        .occlude()
        .absolute()
        .inset_0()
        .size_full()
        .rounded(px(corner_r))
        .bg(palette.drawer_bg)
        .text_color(palette.text_primary)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_action(cx.listener(move |this, _: &HudSmartEscape, window, cx| {
            cx.stop_propagation();
            ev_esc(this, EmailModalEvent::Close, window, cx);
        }))
        .on_action(cx.listener(move |this, _: &HudSaveQuickNote, window, cx| {
            cx.stop_propagation();
            ev_ctrl_enter(this, if is_cfg { EmailModalEvent::SaveConfig } else { EmailModalEvent::SendNow }, window, cx);
        }))
        .child(
            h_flex().w_full().h(px(42.)).px(px(14.)).items_center().justify_between()
                .border_b_1().border_color(palette.hairline)
                .child(
                    h_flex().items_center().gap(px(7.))
                        .child(lucide_icon("mail", 14.0, palette.accent))
                        .child(div().text_size(px(12.5)).font_semibold().child(if modal.config_mode { "发件邮箱 SMTP 配置" } else { "发到邮箱" })),
                )
                .child(div().flex_1().h_full().window_control_area(WindowControlArea::Drag))
                .child(
                    h_flex().items_center().gap(px(6.))
                        .child(
                            div().id("btn-email-mode-toggle").px(px(8.)).py(px(3.)).rounded(px(6.))
                                .bg(palette.chip_bg).text_size(px(11.)).text_color(palette.text_secondary).cursor_pointer()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    ev_mode(this, EmailModalEvent::ToggleMode, window, cx);
                                }))
                                .child(if modal.config_mode { "返回发送" } else { "SMTP 配置" }),
                        )
                        .child(
                            div().id("btn-email-close").w(px(26.)).h(px(26.)).rounded(px(99.))
                                .bg(palette.chip_bg).flex().items_center().justify_center().cursor_pointer()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    ev_close(this, EmailModalEvent::Close, window, cx);
                                }))
                                .child(lucide_icon("x", 13.0, palette.text_secondary)),
                        ),
                ),
        )
        .child(if modal.config_mode {
            v_flex().id("email-config-scroll").flex_1().w_full().p(px(14.)).gap(px(8.)).overflow_y_scroll()
                .child(
                    h_flex().w_full().gap(px(8.))
                        .child(div().flex_1().child(field("SMTP 服务器", &modal.smtp_host, "email-smtp-host", false)))
                        .child(div().w(px(74.)).child(field("端口", &modal.smtp_port, "email-smtp-port", false))),
                )
                .child(field("发件人邮箱", &modal.from_address, "email-from", false))
                .child(field("登录账号", &modal.username, "email-user", false))
                .child(field("授权码 / 密码", &modal.password, "email-pass", true))
                .child(field("默认收件人", &modal.default_recipients, "email-default-recips", false))
                .child(
                    h_flex().w_full().items_center().gap(px(8.)).pt(px(2.))
                        .child(
                            div().id("btn-email-enc").px(px(8.)).py(px(3.)).rounded(px(6.))
                                .bg(palette.chip_bg).text_size(px(11.)).text_color(palette.text_secondary).cursor_pointer()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    ev_enc(this, EmailModalEvent::CycleEncryption, window, cx);
                                }))
                                .child(format!("加密: {}", modal.encryption.to_uppercase())),
                        )
                        .child(
                            div().id("btn-email-enabled").px(px(8.)).py(px(3.)).rounded(px(6.))
                                .bg(if modal.enabled { palette.accent_soft_bg } else { palette.chip_bg })
                                .text_size(px(11.)).text_color(if modal.enabled { palette.accent } else { palette.text_secondary })
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    ev_en(this, EmailModalEvent::ToggleEnabled, window, cx);
                                }))
                                .child(if modal.enabled { "状态: 已启用" } else { "状态: 已停用" }),
                        ),
                )
        } else {
            v_flex().id("email-send-scroll").flex_1().w_full().p(px(14.)).gap(px(10.)).overflow_y_scroll()
                .child(
                    div().w_full().p(px(8.)).rounded(px(7.)).bg(palette.input_bg).border_1().border_color(palette.hairline)
                        .text_size(px(11.5)).text_color(palette.text_secondary).truncate()
                        .child(format!("待发内容: {}", modal.item_summary)),
                )
                .child(field("收件人", &modal.recipients, "email-recipients", false))
                .child(field("邮件主题 (可选)", &modal.subject, "email-subject", false))
                .child(field("附言备注 (可选)", &modal.note, "email-note", false))
                .when_some(modal.send_error.clone(), |col, err| {
                    col.child(
                        div().w_full().p(px(8.)).rounded(px(7.)).bg(palette.danger_hover_bg)
                            .text_size(px(11.)).text_color(palette.danger_fg).child(err),
                    )
                })
        })
        .child(
            h_flex().w_full().h(px(46.)).px(px(14.)).items_center().justify_between()
                .border_t_1().border_color(palette.hairline)
                .child(div().text_size(px(10.5)).text_color(palette.text_tertiary).child("Ctrl+Enter 发送 · Esc 返回"))
                .child(if modal.config_mode {
                    h_flex().items_center().gap(px(6.))
                        .child(pill_btn("btn-email-test", "测试连接", false, EmailModalEvent::TestConnection, &on_event, cx))
                        .child(pill_btn("btn-email-save-cfg", "保存配置", true, EmailModalEvent::SaveConfig, &on_event, cx))
                } else {
                    let send_lbl = if modal.is_sending { "发送中..." } else if modal.send_error.is_some() { "重试发送" } else { "立即发送" };
                    h_flex().items_center().gap(px(6.))
                        .child(pill_btn("btn-email-send", send_lbl, true, EmailModalEvent::SendNow, &on_event, cx))
                }),
        )
        .into_any_element()
}

fn split_emails(raw: &str) -> Vec<String> {
    raw.split([',', '，', ';', '；', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect()
}

fn non_empty(raw: &str) -> Option<String> {
    let t = raw.trim();
    (!t.is_empty()).then(|| t.to_string())
}
