//! [CORE MANDATORY FEATURE — DO NOT REMOVE]
//! Bilingual UI copy and toast formatters for intranet SMTP Email Relay.
//! Keeps `modals/email_modal.rs` and `presenter/dispatch_items.rs` free of hardcoded CJK literals.

use super::Locale;

#[derive(Debug, Clone, Copy)]
pub struct EmailText {
    pub modal_title_send: &'static str,
    pub modal_title_config: &'static str,
    pub btn_config: &'static str,
    pub btn_back_send: &'static str,
    pub btn_close: &'static str,
    pub btn_send: &'static str,
    pub btn_sending: &'static str,
    pub btn_save_cfg: &'static str,
    pub btn_test_cfg: &'static str,
    pub label_enable_relay: &'static str,
    pub label_insecure_certs: &'static str,
    pub label_enc_tls: &'static str,
    pub label_enc_starttls: &'static str,
    pub label_enc_none: &'static str,
    pub ph_recipients: &'static str,
    pub ph_subject: &'static str,
    pub ph_note: &'static str,
    pub ph_smtp_host: &'static str,
    pub ph_smtp_port: &'static str,
    pub ph_from_address: &'static str,
    pub ph_username: &'static str,
    pub ph_password_saved: &'static str,
    pub ph_password_empty: &'static str,
    pub ph_default_recipients: &'static str,
    pub lbl_recipients: &'static str,
    pub lbl_subject: &'static str,
    pub lbl_note: &'static str,
    pub lbl_smtp_host: &'static str,
    pub lbl_smtp_port: &'static str,
    pub lbl_from_address: &'static str,
    pub lbl_username: &'static str,
    pub lbl_password: &'static str,
    pub lbl_default_recipients: &'static str,
    pub summary_empty: &'static str,
    pub sending_wait: &'static str,
    pub not_enabled_err: &'static str,
    pub saved_config: &'static str,
}

pub static EMAIL_ZH: EmailText = EmailText {
    modal_title_send: "发到邮箱",
    modal_title_config: "邮箱中继设置",
    btn_config: "SMTP 设置",
    btn_back_send: "返回发送",
    btn_close: "关闭",
    btn_send: "立即发送",
    btn_sending: "发送中...",
    btn_save_cfg: "保存配置",
    btn_test_cfg: "测试连接",
    label_enable_relay: "启用邮件中继",
    label_insecure_certs: "允许内网自签证书",
    label_enc_tls: "加密: TLS (465)",
    label_enc_starttls: "加密: STARTTLS (587)",
    label_enc_none: "加密: 无 (25)",
    ph_recipients: "收件人邮箱（多个用逗号分隔，留空发给默认收件人）",
    ph_subject: "自定义主题（留空自动生成）",
    ph_note: "附言备注（可选）",
    ph_smtp_host: "SMTP 服务器，如 smtp.internal.local",
    ph_smtp_port: "端口（465 / 587 / 25）",
    ph_from_address: "发件人邮箱",
    ph_username: "SMTP 账号（通常同发件人邮箱，匿名可留空）",
    ph_password_saved: "已保存密码/授权码，留空保持不变",
    ph_password_empty: "SMTP 密码 / 授权码（匿名内网中继可留空）",
    ph_default_recipients: "默认收件人（逗号分隔，可选）",
    lbl_recipients: "收件人",
    lbl_subject: "主题",
    lbl_note: "附言",
    lbl_smtp_host: "SMTP 服务器",
    lbl_smtp_port: "端口",
    lbl_from_address: "发件邮箱",
    lbl_username: "SMTP 账号",
    lbl_password: "授权码 / 密码",
    lbl_default_recipients: "默认收件人",
    summary_empty: "（无文本摘要，将按原资产类型发送）",
    sending_wait: "邮件正在发送中，请稍候...",
    not_enabled_err: "邮件中继尚未启用，请先配置 SMTP 并开启",
    saved_config: "邮箱中继配置已保存",
};

pub static EMAIL_EN: EmailText = EmailText {
    modal_title_send: "Send Email",
    modal_title_config: "SMTP Relay Setup",
    btn_config: "SMTP Setup",
    btn_back_send: "Back",
    btn_close: "Close",
    btn_send: "Send",
    btn_sending: "Sending...",
    btn_save_cfg: "Save",
    btn_test_cfg: "Test",
    label_enable_relay: "Enable Relay",
    label_insecure_certs: "Allow Self-Signed Cert",
    label_enc_tls: "TLS (465)",
    label_enc_starttls: "STARTTLS (587)",
    label_enc_none: "None (25)",
    ph_recipients: "Recipients (comma-separated; blank uses default)",
    ph_subject: "Custom subject (optional)",
    ph_note: "Note (optional)",
    ph_smtp_host: "SMTP host, e.g. smtp.internal.local",
    ph_smtp_port: "Port (465 / 587 / 25)",
    ph_from_address: "From email address",
    ph_username: "SMTP user (blank for anonymous relay)",
    ph_password_saved: "Password saved (leave blank to keep)",
    ph_password_empty: "SMTP password / auth code (optional)",
    ph_default_recipients: "Default recipients (comma-separated)",
    lbl_recipients: "To",
    lbl_subject: "Subject",
    lbl_note: "Note",
    lbl_smtp_host: "SMTP Host",
    lbl_smtp_port: "Port",
    lbl_from_address: "From",
    lbl_username: "Username",
    lbl_password: "Password",
    lbl_default_recipients: "Default To",
    summary_empty: "(No text summary; sends original asset)",
    sending_wait: "Sending email, please wait...",
    not_enabled_err: "Email relay is disabled. Configure and enable SMTP first.",
    saved_config: "Email relay settings saved",
};

pub const fn email_text(locale: Locale) -> &'static EmailText {
    match locale {
        Locale::ZhCn => &EMAIL_ZH,
        Locale::EnUs => &EMAIL_EN,
    }
}

pub fn sent_to(locale: Locale, recipients: &str) -> String {
    match locale {
        Locale::ZhCn => format!("已发送至 {recipients}"),
        Locale::EnUs => format!("Sent to {recipients}"),
    }
}

pub fn load_failed(locale: Locale, err: &str) -> String {
    match locale {
        Locale::ZhCn => format!("读取邮箱配置失败: {err}"),
        Locale::EnUs => format!("Failed to load email config: {err}"),
    }
}

pub fn save_failed(locale: Locale, err: &str) -> String {
    match locale {
        Locale::ZhCn => format!("保存邮箱配置失败: {err}"),
        Locale::EnUs => format!("Failed to save email config: {err}"),
    }
}

pub fn test_failed(locale: Locale, err: &str) -> String {
    match locale {
        Locale::ZhCn => format!("SMTP 测试失败: {err}"),
        Locale::EnUs => format!("SMTP test failed: {err}"),
    }
}

#[cfg(test)]
impl EmailText {
    pub fn all_fields(&self) -> Vec<(&'static str, &'static str)> {
        vec![
            ("modal_title_send", self.modal_title_send),
            ("modal_title_config", self.modal_title_config),
            ("btn_config", self.btn_config),
            ("btn_back_send", self.btn_back_send),
            ("btn_close", self.btn_close),
            ("btn_send", self.btn_send),
            ("btn_sending", self.btn_sending),
            ("btn_save_cfg", self.btn_save_cfg),
            ("btn_test_cfg", self.btn_test_cfg),
            ("label_enable_relay", self.label_enable_relay),
            ("label_insecure_certs", self.label_insecure_certs),
            ("label_enc_tls", self.label_enc_tls),
            ("label_enc_starttls", self.label_enc_starttls),
            ("label_enc_none", self.label_enc_none),
            ("ph_recipients", self.ph_recipients),
            ("ph_subject", self.ph_subject),
            ("ph_note", self.ph_note),
            ("ph_smtp_host", self.ph_smtp_host),
            ("ph_smtp_port", self.ph_smtp_port),
            ("ph_from_address", self.ph_from_address),
            ("ph_username", self.ph_username),
            ("ph_password_saved", self.ph_password_saved),
            ("ph_password_empty", self.ph_password_empty),
            ("ph_default_recipients", self.ph_default_recipients),
            ("lbl_recipients", self.lbl_recipients),
            ("lbl_subject", self.lbl_subject),
            ("lbl_note", self.lbl_note),
            ("lbl_smtp_host", self.lbl_smtp_host),
            ("lbl_smtp_port", self.lbl_smtp_port),
            ("lbl_from_address", self.lbl_from_address),
            ("lbl_username", self.lbl_username),
            ("lbl_password", self.lbl_password),
            ("lbl_default_recipients", self.lbl_default_recipients),
            ("summary_empty", self.summary_empty),
            ("sending_wait", self.sending_wait),
            ("not_enabled_err", self.not_enabled_err),
            ("saved_config", self.saved_config),
        ]
    }
}
