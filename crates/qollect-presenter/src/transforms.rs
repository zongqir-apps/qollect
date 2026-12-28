//! Pure-Rust smart text transformers — slimmed to 5 high-frequency deterministic rules:
//! `JsonPretty`, `JsonCompact`, `TimestampConvert`, `UrlDecode`, and `Base64Decode`.
//!
//! Zero GUI dependencies, zero regex-backtracking risk, and 100% char-boundary-safe UTF-8.

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine as _;
use chrono::{Local, TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const MAX_TRANSFORM_MATCH_LENGTH: usize = 200_000;
const MAX_JSON_PARSE_LENGTH: usize = 500_000;
const MIN_REASONABLE_TIMESTAMP_MS: i64 = 946_684_800_000; // 2000-01-01T00:00:00Z
const MAX_REASONABLE_TIMESTAMP_MS: i64 = 4_102_444_800_000; // 2100-01-01T00:00:00Z

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransformCategory {
    Convert,
    Decode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransformRuleId {
    JsonPretty,
    JsonCompact,
    TimestampConvert,
    UrlDecode,
    Base64Decode,
}

pub const ALL_TRANSFORM_RULES: &[TransformRuleId] = &[
    TransformRuleId::JsonPretty,
    TransformRuleId::JsonCompact,
    TransformRuleId::TimestampConvert,
    TransformRuleId::UrlDecode,
    TransformRuleId::Base64Decode,
];

impl TransformRuleId {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::JsonPretty => "json_pretty",
            Self::JsonCompact => "json_compact",
            Self::TimestampConvert => "timestamp_convert",
            Self::UrlDecode => "url_decode",
            Self::Base64Decode => "base64_decode",
        }
    }

    pub const fn category(self) -> TransformCategory {
        match self {
            Self::JsonPretty | Self::JsonCompact | Self::TimestampConvert => {
                TransformCategory::Convert
            }
            Self::UrlDecode | Self::Base64Decode => TransformCategory::Decode,
        }
    }

    pub const fn priority(self) -> u16 {
        match self {
            Self::JsonPretty => 10,
            Self::JsonCompact => 20,
            Self::TimestampConvert => 30,
            Self::UrlDecode => 40,
            Self::Base64Decode => 50,
        }
    }

    pub const fn previewable(self) -> bool {
        matches!(self, Self::TimestampConvert | Self::UrlDecode)
    }

    pub fn label(self, language: &str) -> &'static str {
        let is_zh = is_zh_locale(language);
        match (self, is_zh) {
            (Self::JsonPretty, true) => "格式化 JSON",
            (Self::JsonPretty, false) => "Format JSON",
            (Self::JsonCompact, true) => "压缩单行 JSON",
            (Self::JsonCompact, false) => "Compact JSON",
            (Self::TimestampConvert, true) => "转本地时间",
            (Self::TimestampConvert, false) => "Convert Time",
            (Self::UrlDecode, true) => "解码 URL",
            (Self::UrlDecode, false) => "Decode URL",
            (Self::Base64Decode, true) => "Base64 解码",
            (Self::Base64Decode, false) => "Base64 Decode",
        }
    }

    pub fn title(self, language: &str) -> &'static str {
        let is_zh = is_zh_locale(language);
        match (self, is_zh) {
            (Self::JsonPretty, true) => "美化展开 JSON 缩进排版",
            (Self::JsonPretty, false) => "Format JSON with indentation",
            (Self::JsonCompact, true) => "压缩 JSON 为纯单行，供命令行或环境变量使用",
            (Self::JsonCompact, false) => "Compact JSON into a single line",
            (Self::TimestampConvert, true) => "将 Unix 时间戳转为本地格式化日期",
            (Self::TimestampConvert, false) => "Convert Unix timestamp to local formatted date",
            (Self::UrlDecode, true) => "解码 URL 百分号编码为可读文本",
            (Self::UrlDecode, false) => "Decode percent-encoded URL to readable text",
            (Self::Base64Decode, true) => "离线将 Base64 还原为 UTF-8 明文或 JSON",
            (Self::Base64Decode, false) => "Decode Base64 data to UTF-8 text or JSON offline",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransformOption {
    pub id: TransformRuleId,
    pub category: TransformCategory,
    pub label: String,
    pub title: String,
    pub previewable: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct TransformContext<'a> {
    pub language: &'a str,
    pub code_language: Option<&'a str>,
    pub now_secs: i64,
}

impl<'a> TransformContext<'a> {
    pub fn new(language: &'a str, code_language: Option<&'a str>, now_secs: i64) -> Self {
        Self {
            language,
            code_language,
            now_secs,
        }
    }
}

fn is_zh_locale(language: &str) -> bool {
    let lower = language.trim().to_ascii_lowercase();
    lower.is_empty() || lower.starts_with("zh")
}

#[derive(Default)]
struct EvalCache {
    json_checked: bool,
    json_value: Option<Value>,
}

impl EvalCache {
    fn parsed_json(&mut self, text: &str) -> Option<&Value> {
        if !self.json_checked {
            self.json_checked = true;
            let trimmed = text.trim();
            if !trimmed.is_empty()
                && trimmed.len() <= MAX_JSON_PARSE_LENGTH
                && ((trimmed.starts_with('{') && trimmed.ends_with('}'))
                    || (trimmed.starts_with('[') && trimmed.ends_with(']')))
            {
                self.json_value = serde_json::from_str::<Value>(trimmed).ok();
            }
        }
        self.json_value.as_ref()
    }
}

/// Evaluate all 5 smart transform rules against `text` and return matched options sorted by priority.
pub fn resolve_matching_transforms(
    text: &str,
    ctx: &TransformContext<'_>,
) -> Vec<TransformOption> {
    if text.is_empty() || text.len() > MAX_TRANSFORM_MATCH_LENGTH {
        return Vec::new();
    }

    let mut cache = EvalCache::default();
    let mut matched_ids = Vec::new();

    for &rule_id in ALL_TRANSFORM_RULES {
        if matches_rule(rule_id, text, &mut cache) {
            matched_ids.push(rule_id);
        }
    }

    matched_ids.sort_by_key(|id| id.priority());
    matched_ids
        .into_iter()
        .map(|id| TransformOption {
            id,
            category: id.category(),
            label: id.label(ctx.language).to_string(),
            title: id.title(ctx.language).to_string(),
            previewable: id.previewable(),
        })
        .collect()
}

/// Apply the requested transform rule against `text`, returning `None` when inapplicable or unchanged.
pub fn apply_transform(
    rule_id: TransformRuleId,
    text: &str,
    _ctx: &TransformContext<'_>,
) -> Option<String> {
    if text.is_empty() {
        return None;
    }
    let mut cache = EvalCache::default();
    let out = match rule_id {
        TransformRuleId::JsonPretty => {
            let val = cache.parsed_json(text)?;
            serde_json::to_string_pretty(val).ok()?
        }
        TransformRuleId::JsonCompact => {
            let val = cache.parsed_json(text)?;
            serde_json::to_string(val).ok()?
        }
        TransformRuleId::TimestampConvert => convert_timestamp_local(text)?,
        TransformRuleId::UrlDecode => decode_url_percent(text)?,
        TransformRuleId::Base64Decode => safe_base64_decode(text)?,
    };
    (out != text).then_some(out)
}

fn matches_rule(rule_id: TransformRuleId, text: &str, cache: &mut EvalCache) -> bool {
    match rule_id {
        TransformRuleId::JsonPretty => cache
            .parsed_json(text)
            .and_then(|val| serde_json::to_string_pretty(val).ok())
            .is_some_and(|pretty| pretty != text.trim()),
        TransformRuleId::JsonCompact => cache
            .parsed_json(text)
            .and_then(|val| serde_json::to_string(val).ok())
            .is_some_and(|compact| compact != text.trim()),
        TransformRuleId::TimestampConvert => detect_timestamp_candidate(text).is_some(),
        TransformRuleId::UrlDecode => decode_url_percent(text).is_some(),
        TransformRuleId::Base64Decode => safe_base64_decode(text).is_some(),
    }
}

fn decode_base64_url_or_std(input: &str) -> Option<String> {
    let mut standard = String::with_capacity(input.len() + 3);
    for ch in input.chars() {
        match ch {
            '-' => standard.push('+'),
            '_' => standard.push('/'),
            c if c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=') => standard.push(c),
            _ => return None,
        }
    }
    while standard.len() % 4 != 0 {
        standard.push('=');
    }
    let bytes = BASE64_STANDARD.decode(standard.as_bytes()).ok()?;
    String::from_utf8(bytes).ok()
}

pub fn safe_base64_decode(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if !(16..=500_000).contains(&trimmed.len()) {
        return None;
    }
    let decoded = decode_base64_url_or_std(trimmed)?;
    if decoded.is_empty() || decoded == trimmed {
        return None;
    }
    let has_control = decoded
        .bytes()
        .any(|b| b <= 0x08 || b == 0x0B || b == 0x0C || (0x0E..=0x1F).contains(&b));
    if has_control {
        return None;
    }

    if let Ok(val) = serde_json::from_str::<Value>(&decoded) {
        if val.is_object() || val.is_array() {
            if let Ok(pretty) = serde_json::to_string_pretty(&val) {
                return Some(pretty);
            }
        }
    }
    Some(decoded)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn parse_percent_byte(bytes: &[u8], idx: usize) -> Option<u8> {
    if bytes.get(idx) != Some(&b'%') {
        return None;
    }
    let hi = hex_nibble(*bytes.get(idx + 1)?)?;
    let lo = hex_nibble(*bytes.get(idx + 2)?)?;
    Some((hi << 4) | lo)
}

pub fn decode_url_percent(text: &str) -> Option<String> {
    if !text.contains('%') {
        return None;
    }
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    let mut decoded_any = false;

    while i < bytes.len() {
        if parse_percent_byte(bytes, i).is_some() {
            let run_start = i;
            let mut run_bytes = Vec::new();
            while let Some(b) = parse_percent_byte(bytes, i) {
                run_bytes.push(b);
                i += 3;
            }
            if let Ok(full_str) = std::str::from_utf8(&run_bytes) {
                out.push_str(full_str);
                decoded_any = true;
            } else {
                let mut pos = 0usize;
                while pos < run_bytes.len() {
                    let mut matched_len = 0usize;
                    let max_len = (run_bytes.len() - pos).min(4);
                    for len in (1..=max_len).rev() {
                        if let Ok(seg) = std::str::from_utf8(&run_bytes[pos..pos + len]) {
                            out.push_str(seg);
                            decoded_any = true;
                            matched_len = len;
                            break;
                        }
                    }
                    if matched_len > 0 {
                        pos += matched_len;
                    } else {
                        let raw_offset = run_start + pos * 3;
                        out.push_str(&text[raw_offset..raw_offset + 3]);
                        pos += 1;
                    }
                }
            }
        } else {
            let ch = text[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }

    (decoded_any && out != text).then_some(out)
}

fn trim_quoted_timestamp(value: &str) -> &str {
    let trimmed = value.trim();
    if (trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2)
        || (trimmed.starts_with('\'') && trimmed.ends_with('\'') && trimmed.len() >= 2)
    {
        trimmed[1..trimmed.len() - 1].trim()
    } else {
        trimmed
    }
}

pub fn detect_timestamp_candidate(text: &str) -> Option<i64> {
    let candidate = trim_quoted_timestamp(text);
    if candidate.is_empty() || !candidate.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let ms = match candidate.len() {
        10 => candidate.parse::<i64>().ok()?.checked_mul(1000)?,
        13 => candidate.parse::<i64>().ok()?,
        _ => return None,
    };
    if (MIN_REASONABLE_TIMESTAMP_MS..=MAX_REASONABLE_TIMESTAMP_MS).contains(&ms) {
        Some(ms)
    } else {
        None
    }
}

pub fn convert_timestamp_local(text: &str) -> Option<String> {
    let ms = detect_timestamp_candidate(text)?;
    let dt = Local.timestamp_millis_opt(ms).single()?;
    Some(dt.format("%Y-%m-%d %H:%M:%S").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zh_ctx() -> TransformContext<'static> {
        TransformContext::new("zh-CN", None, 1_750_000_000)
    }

    #[test]
    fn json_pretty_and_compact_roundtrip() {
        let compact = r#"{"a":1,"b":[2,3]}"#;
        let opts = resolve_matching_transforms(compact, &zh_ctx());
        assert!(opts.iter().any(|o| o.id == TransformRuleId::JsonPretty));
        assert!(!opts.iter().any(|o| o.id == TransformRuleId::JsonCompact));

        let pretty = apply_transform(TransformRuleId::JsonPretty, compact, &zh_ctx()).unwrap();
        assert!(pretty.contains('\n'));
        assert_eq!(
            apply_transform(TransformRuleId::JsonCompact, &pretty, &zh_ctx()).as_deref(),
            Some(compact)
        );
    }

    #[test]
    fn url_decode_handles_full_and_partial_invalid_percent_sequences() {
        let encoded = "https://example.com/?q=%E4%B8%AD%E6%96%87&bad=%ZZ";
        let decoded = apply_transform(TransformRuleId::UrlDecode, encoded, &zh_ctx()).unwrap();
        assert_eq!(decoded, "https://example.com/?q=中文&bad=%ZZ");
    }

    #[test]
    fn base64_decode_formats_json_and_rejects_binary() {
        let b64 = BASE64_STANDARD.encode(r#"{"hello":"world"}"#);
        let decoded = apply_transform(TransformRuleId::Base64Decode, &b64, &zh_ctx()).unwrap();
        assert!(decoded.contains("\"hello\": \"world\""));

        let bin = BASE64_STANDARD.encode([0u8, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14]);
        assert!(apply_transform(TransformRuleId::Base64Decode, &bin, &zh_ctx()).is_none());
    }

    #[test]
    fn timestamp_convert_handles_seconds_and_millis() {
        let ts_sec = "1700000000";
        let ts_ms = "\"1700000000000\"";
        assert_eq!(
            apply_transform(TransformRuleId::TimestampConvert, ts_sec, &zh_ctx()),
            apply_transform(TransformRuleId::TimestampConvert, ts_ms, &zh_ctx())
        );
        assert!(detect_timestamp_candidate("12345").is_none());
    }

    #[test]
    fn resolve_matching_transforms_sorts_by_priority_and_respects_length_limit() {
        let huge = "a".repeat(MAX_TRANSFORM_MATCH_LENGTH + 1);
        assert!(resolve_matching_transforms(&huge, &zh_ctx()).is_empty());

        let opts = resolve_matching_transforms("1700000000", &zh_ctx());
        assert_eq!(opts.len(), 1);
        assert_eq!(opts[0].id, TransformRuleId::TimestampConvert);
    }
}
