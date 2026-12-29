use super::Locale;
use crate::transforms::TransformRuleId;

pub const fn transform_label(rule: TransformRuleId, locale: Locale) -> &'static str {
    match (rule, locale) {
        (TransformRuleId::JsonPretty, Locale::ZhCn) => "格式化 JSON",
        (TransformRuleId::JsonPretty, Locale::EnUs) => "Format JSON",
        (TransformRuleId::JsonCompact, Locale::ZhCn) => "压缩单行 JSON",
        (TransformRuleId::JsonCompact, Locale::EnUs) => "Compact JSON",
        (TransformRuleId::TimestampConvert, Locale::ZhCn) => "转本地时间",
        (TransformRuleId::TimestampConvert, Locale::EnUs) => "Convert Time",
        (TransformRuleId::UrlDecode, Locale::ZhCn) => "解码 URL",
        (TransformRuleId::UrlDecode, Locale::EnUs) => "Decode URL",
        (TransformRuleId::Base64Decode, Locale::ZhCn) => "Base64 解码",
        (TransformRuleId::Base64Decode, Locale::EnUs) => "Base64 Decode",
    }
}

pub const fn transform_title(rule: TransformRuleId, locale: Locale) -> &'static str {
    match (rule, locale) {
        (TransformRuleId::JsonPretty, Locale::ZhCn) => "美化展开 JSON 缩进排版",
        (TransformRuleId::JsonPretty, Locale::EnUs) => "Format JSON with indentation",
        (TransformRuleId::JsonCompact, Locale::ZhCn) => "压缩 JSON 为纯单行，供命令行或环境变量使用",
        (TransformRuleId::JsonCompact, Locale::EnUs) => "Compact JSON into a single line",
        (TransformRuleId::TimestampConvert, Locale::ZhCn) => "将 Unix 时间戳转为本地格式化日期",
        (TransformRuleId::TimestampConvert, Locale::EnUs) => {
            "Convert Unix timestamp to local formatted date"
        }
        (TransformRuleId::UrlDecode, Locale::ZhCn) => "解码 URL 百分号编码为可读文本",
        (TransformRuleId::UrlDecode, Locale::EnUs) => {
            "Decode percent-encoded URL to readable text"
        }
        (TransformRuleId::Base64Decode, Locale::ZhCn) => "离线将 Base64 还原为 UTF-8 明文或 JSON",
        (TransformRuleId::Base64Decode, Locale::EnUs) => {
            "Decode Base64 data to UTF-8 text or JSON offline"
        }
    }
}
