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
pub const FILTER_PREFIX_SOURCE_CJK_FULL: &str = "来源：";
pub const FILTER_PREFIX_APP_CJK: &str = "应用:";
pub const FILTER_PREFIX_APP_CJK_FULL: &str = "应用：";
pub const FILTER_PREFIX_TYPE_CJK: &str = "类型:";
pub const FILTER_PREFIX_TYPE_CJK_FULL: &str = "类型：";
pub const FILTER_TYPE_IMAGE_CJK: &str = "图片";
pub const FILTER_TYPE_TEXT_CJK: &str = "文本";
pub const FILTER_TYPE_LINK_CJK: &str = "链接";
pub const FILTER_TYPE_FILE_CJK: &str = "文件";
pub const FILTER_TYPE_CODE_CJK: &str = "代码";

pub const FONT_PUHUITI_CN_ALIAS: &str = "阿里巴巴普惠体 3.0";
pub const FONT_PUHUITI_CN_SUBSTR: &str = "普惠体";

/// Language self-names displayed in the language selector (never translated).
pub const LANG_OPT_ZH: &str = "简体中文";
pub const LANG_OPT_EN: &str = "English";

/// Normalize Chinese calendar tokens (`2026年12月31日 20:45:12`) to ASCII ISO-like separators
/// (`2026-12-31 20:45:12`) so datetime parsers stay free of raw CJK literals.
pub fn normalize_cjk_datetime_input(input: &str) -> Option<String> {
    if !input.contains('年') || !input.contains('月') {
        return None;
    }
    let normalized = input
        .replace('年', "-")
        .replace('月', "-")
        .replace(['日', '号'], " ")
        .replace('时', ":")
        .replace('分', ":")
        .replace('秒', "");
    let collapsed = normalized
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let cleaned = collapsed.trim_end_matches(':').to_string();
    (!cleaned.is_empty()).then_some(cleaned)
}
