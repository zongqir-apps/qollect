//! Non-display CJK detection tokens & OS font-family lookup aliases.
//! Keeping them here ensures non-`i18n` modules in `qollect-presenter` and `qollect-gpui`
//! carry zero raw CJK literals.

pub const OTP_CONTEXT_KEYWORDS_CJK: &[&str] = &[
    "验证码",
    "校验码",
    "动态码",
    "安全码",
    "一次性密码",
];

pub const MEETING_CONTEXT_KEYWORDS_CJK: &[&str] = &[
    "会议号",
    "腾讯会议",
    "钉钉会议",
    "飞书会议",
];

pub const FILTER_PREFIX_SOURCE_CJK: &str = "来源:";
pub const FILTER_PREFIX_TYPE_CJK: &str = "类型:";

pub const FONT_PUHUITI_CN_ALIAS: &str = "阿里巴巴普惠体 3.0";
pub const FONT_PUHUITI_CN_SUBSTR: &str = "普惠体";

/// Language self-names displayed in the language selector (never translated).
pub const LANG_OPT_ZH: &str = "简体中文";
pub const LANG_OPT_EN: &str = "English";
