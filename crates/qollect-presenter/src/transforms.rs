//! Pure-Rust smart text parsers and transformers migrated from legacy JS
//! `src/utils/transforms/rules/*` (17 rule files, 18 transform rules).
//!
//! Zero GUI dependencies, zero regex-backtracking risk, and 100% char-boundary-safe UTF-8.

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine as _;
use chrono::{Local, TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Number, Value};

pub const MAX_TRANSFORM_MATCH_LENGTH: usize = 200_000;
const MAX_JSON_PARSE_LENGTH: usize = 500_000;
const MIN_REASONABLE_TIMESTAMP_MS: i64 = 946_684_800_000; // 2000-01-01T00:00:00Z
const MAX_REASONABLE_TIMESTAMP_MS: i64 = 4_102_444_800_000; // 2100-01-01T00:00:00Z

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransformCategory {
    Clean,
    Convert,
    Decode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransformRuleId {
    UnicodeDecode,
    TerminalClean,
    LineNumbersStrip,
    WindowsPathPosix,
    UnwrapPdfLines,
    TokenSanitize,
    StringUnescape,
    JwtDecode,
    Base64Decode,
    UrlDecode,
    UrlQueryToJson,
    TsvToMarkdownTable,
    JsObjectToJson,
    JsonPretty,
    JsonCompact,
    EnvStripExport,
    GitShortHash,
    TimestampConvert,
}

pub const ALL_TRANSFORM_RULES: &[TransformRuleId] = &[
    TransformRuleId::UnicodeDecode,
    TransformRuleId::TerminalClean,
    TransformRuleId::LineNumbersStrip,
    TransformRuleId::WindowsPathPosix,
    TransformRuleId::UnwrapPdfLines,
    TransformRuleId::TokenSanitize,
    TransformRuleId::StringUnescape,
    TransformRuleId::JwtDecode,
    TransformRuleId::Base64Decode,
    TransformRuleId::UrlDecode,
    TransformRuleId::UrlQueryToJson,
    TransformRuleId::TsvToMarkdownTable,
    TransformRuleId::JsObjectToJson,
    TransformRuleId::JsonPretty,
    TransformRuleId::JsonCompact,
    TransformRuleId::EnvStripExport,
    TransformRuleId::GitShortHash,
    TransformRuleId::TimestampConvert,
];

impl TransformRuleId {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnicodeDecode => "unicode_decode",
            Self::TerminalClean => "terminal_clean",
            Self::LineNumbersStrip => "line_numbers_strip",
            Self::WindowsPathPosix => "windows_path_posix",
            Self::UnwrapPdfLines => "unwrap_pdf_lines",
            Self::TokenSanitize => "token_sanitize",
            Self::StringUnescape => "string_unescape",
            Self::JwtDecode => "jwt_decode",
            Self::Base64Decode => "base64_decode",
            Self::UrlDecode => "url_decode",
            Self::UrlQueryToJson => "url_query_to_json",
            Self::TsvToMarkdownTable => "tsv_to_markdown_table",
            Self::JsObjectToJson => "js_object_to_json",
            Self::JsonPretty => "json_pretty",
            Self::JsonCompact => "json_compact",
            Self::EnvStripExport => "env_strip_export",
            Self::GitShortHash => "git_short_hash",
            Self::TimestampConvert => "timestamp_convert",
        }
    }

    pub const fn category(self) -> TransformCategory {
        match self {
            Self::TerminalClean
            | Self::LineNumbersStrip
            | Self::UnwrapPdfLines
            | Self::TokenSanitize
            | Self::StringUnescape
            | Self::EnvStripExport => TransformCategory::Clean,
            Self::UnicodeDecode | Self::UrlDecode => TransformCategory::Decode,
            Self::WindowsPathPosix
            | Self::JwtDecode
            | Self::Base64Decode
            | Self::UrlQueryToJson
            | Self::TsvToMarkdownTable
            | Self::JsObjectToJson
            | Self::JsonPretty
            | Self::JsonCompact
            | Self::GitShortHash
            | Self::TimestampConvert => TransformCategory::Convert,
        }
    }

    pub const fn priority(self) -> u16 {
        match self {
            Self::UnicodeDecode => 10,
            Self::TerminalClean => 20,
            Self::LineNumbersStrip => 25,
            Self::WindowsPathPosix => 30,
            Self::UnwrapPdfLines => 35,
            Self::TokenSanitize => 40,
            Self::StringUnescape => 45,
            Self::JwtDecode => 48,
            Self::Base64Decode => 50,
            Self::UrlDecode => 50,
            Self::UrlQueryToJson => 55,
            Self::TsvToMarkdownTable => 58,
            Self::JsObjectToJson => 59,
            Self::JsonPretty => 60,
            Self::JsonCompact => 61,
            Self::EnvStripExport => 70,
            Self::GitShortHash => 80,
            Self::TimestampConvert => 90,
        }
    }

    pub const fn previewable(self) -> bool {
        matches!(
            self,
            Self::UnicodeDecode
                | Self::UrlDecode
                | Self::EnvStripExport
                | Self::TimestampConvert
        )
    }

    pub fn label(self, language: &str) -> &'static str {
        let is_zh = is_zh_locale(language);
        match (self, is_zh) {
            (Self::UnicodeDecode, true) => "解码 Unicode",
            (Self::UnicodeDecode, false) => "Decode Unicode",
            (Self::TerminalClean, true) => "清洗命令",
            (Self::TerminalClean, false) => "Clean Command",
            (Self::LineNumbersStrip, true) => "剥离行号",
            (Self::LineNumbersStrip, false) => "Strip Line Numbers",
            (Self::WindowsPathPosix, true) => "转 POSIX 斜杠",
            (Self::WindowsPathPosix, false) => "To POSIX Path",
            (Self::UnwrapPdfLines, true) => "合并折行",
            (Self::UnwrapPdfLines, false) => "Unwrap Lines",
            (Self::TokenSanitize, true) => "净化密文",
            (Self::TokenSanitize, false) => "Sanitize Secret",
            (Self::StringUnescape, true) => "去转义",
            (Self::StringUnescape, false) => "Unescape",
            (Self::JwtDecode, true) => "解码 JWT",
            (Self::JwtDecode, false) => "Decode JWT",
            (Self::Base64Decode, true) => "Base64 解码",
            (Self::Base64Decode, false) => "Base64 Decode",
            (Self::UrlDecode, true) => "解码 URL",
            (Self::UrlDecode, false) => "Decode URL",
            (Self::UrlQueryToJson, true) => "参数转 JSON",
            (Self::UrlQueryToJson, false) => "Query to JSON",
            (Self::TsvToMarkdownTable, true) => "转 MD 表格",
            (Self::TsvToMarkdownTable, false) => "TSV to MD",
            (Self::JsObjectToJson, true) => "JS对象转 JSON",
            (Self::JsObjectToJson, false) => "JS to JSON",
            (Self::JsonPretty, true) => "格式化 JSON",
            (Self::JsonPretty, false) => "Format JSON",
            (Self::JsonCompact, true) => "压缩单行 JSON",
            (Self::JsonCompact, false) => "Compact JSON",
            (Self::EnvStripExport, true) => "转纯 .env",
            (Self::EnvStripExport, false) => "Strip Export",
            (Self::GitShortHash, true) => "复制短 Hash",
            (Self::GitShortHash, false) => "Copy Short SHA",
            (Self::TimestampConvert, true) => "转本地时间",
            (Self::TimestampConvert, false) => "Convert Time",
        }
    }

    pub fn title(self, language: &str) -> &'static str {
        let is_zh = is_zh_locale(language);
        match (self, is_zh) {
            (Self::UnicodeDecode, true) => "将 \\uXXXX 转义序列还原为可读明文",
            (Self::UnicodeDecode, false) => "Decode \\uXXXX escape sequences to readable text",
            (Self::TerminalClean, true) => "剥离终端提示符（$、#、>、PS>）与括号粘贴残渣",
            (Self::TerminalClean, false) => "Strip terminal prompts and bracketed paste noise",
            (Self::LineNumbersStrip, true) => "剥离代码片段开头的连续行号前缀并保留相对缩进",
            (Self::LineNumbersStrip, false) => "Strip sequential code line numbers preserving indent",
            (Self::WindowsPathPosix, true) => "将 Windows 路径反斜杠转为正斜杠",
            (Self::WindowsPathPosix, false) => "Convert Windows backslashes to forward slashes",
            (Self::UnwrapPdfLines, true) => "消除 PDF / 窄屏复制产生的硬换行并拼接连字符断词",
            (Self::UnwrapPdfLines, false) => "Unwrap hard line breaks and heal hyphenated words",
            (Self::TokenSanitize, true) => "剔除 Token / 密文中的隐形空白与意外断行",
            (Self::TokenSanitize, false) => "Strip whitespace and line breaks from token or secret",
            (Self::StringUnescape, true) => "还原包含 \\\"、\\n 等转义序列的原始明文或 JSON",
            (Self::StringUnescape, false) => "Unescape string literals and format embedded JSON",
            (Self::JwtDecode, true) => "离线解析 JWT Token 载荷并换算过期时间",
            (Self::JwtDecode, false) => "Decode JWT payload offline and convert expiration time",
            (Self::Base64Decode, true) => "离线将 Base64 还原为 UTF-8 明文或 JSON",
            (Self::Base64Decode, false) => "Decode Base64 data to UTF-8 text or JSON offline",
            (Self::UrlDecode, true) => "解码 URL 百分号编码为可读文本",
            (Self::UrlDecode, false) => "Decode percent-encoded URL to readable text",
            (Self::UrlQueryToJson, true) => "解析 URL 查询参数并转换为格式化 JSON",
            (Self::UrlQueryToJson, false) => "Parse URL query parameters into formatted JSON",
            (Self::TsvToMarkdownTable, true) => "将制表符分隔表格（Excel/网页复制）转为 Markdown 表格",
            (Self::TsvToMarkdownTable, false) => "Convert tab-separated table into Markdown table",
            (Self::JsObjectToJson, true) => "将单引号或无引号键名的 JS 对象字面量转为标准 JSON",
            (Self::JsObjectToJson, false) => "Convert JS object literal into standard JSON",
            (Self::JsonPretty, true) => "美化展开 JSON 缩进排版",
            (Self::JsonPretty, false) => "Format JSON with indentation",
            (Self::JsonCompact, true) => "压缩 JSON 为纯单行，供命令行或环境变量使用",
            (Self::JsonCompact, false) => "Compact JSON into a single line",
            (Self::EnvStripExport, true) => "剥离 export 前缀转为纯配置键值对",
            (Self::EnvStripExport, false) => "Strip export prefixes into plain .env pairs",
            (Self::GitShortHash, true) => "提取 7 位 Git 短 Commit Hash",
            (Self::GitShortHash, false) => "Extract 7-character short Git commit hash",
            (Self::TimestampConvert, true) => "将 Unix 时间戳转为本地格式化日期",
            (Self::TimestampConvert, false) => "Convert Unix timestamp to local formatted date",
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

/// Evaluate all 18 smart transform rules against `text` and return matched options sorted by priority.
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
        if matches_rule(rule_id, text, ctx, &mut cache) {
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

/// Apply a single transform rule against `text`. Returns `None` if the rule does not apply or makes no change.
pub fn apply_transform(
    rule_id: TransformRuleId,
    text: &str,
    ctx: &TransformContext<'_>,
) -> Option<String> {
    if text.is_empty() || text.len() > MAX_TRANSFORM_MATCH_LENGTH {
        return None;
    }
    let mut cache = EvalCache::default();
    match rule_id {
        TransformRuleId::UnicodeDecode => {
            let out = decode_unicode_escapes(text);
            (out != text).then_some(out)
        }
        TransformRuleId::TerminalClean => {
            if !match_terminal_clean(text, ctx.code_language) {
                return None;
            }
            let out = apply_terminal_clean(text);
            (out != text).then_some(out)
        }
        TransformRuleId::LineNumbersStrip => strip_line_numbers(text),
        TransformRuleId::WindowsPathPosix => {
            if !match_windows_drive_path(text) {
                return None;
            }
            let out = convert_windows_paths_to_posix(text);
            (out != text).then_some(out)
        }
        TransformRuleId::UnwrapPdfLines => unwrap_pdf_lines(text),
        TransformRuleId::TokenSanitize => sanitize_token(text),
        TransformRuleId::StringUnescape => safe_unescape(text),
        TransformRuleId::JwtDecode => safe_jwt_decode(text, ctx.language, ctx.now_secs),
        TransformRuleId::Base64Decode => safe_base64_decode(text),
        TransformRuleId::UrlDecode => decode_url_percent(text),
        TransformRuleId::UrlQueryToJson => parse_query_to_json(text),
        TransformRuleId::TsvToMarkdownTable => parse_tsv_to_markdown(text),
        TransformRuleId::JsObjectToJson => convert_js_object_to_json(text, &mut cache),
        TransformRuleId::JsonPretty => {
            let parsed = cache.parsed_json(text)?;
            let formatted = serde_json::to_string_pretty(parsed).ok()?;
            let trimmed = text.trim();
            if !trimmed.contains('\n') || formatted != trimmed {
                Some(formatted)
            } else {
                None
            }
        }
        TransformRuleId::JsonCompact => {
            if !text.contains('\n') {
                return None;
            }
            let parsed = cache.parsed_json(text)?;
            serde_json::to_string(parsed).ok()
        }
        TransformRuleId::EnvStripExport => strip_env_export(text),
        TransformRuleId::GitShortHash => extract_git_short_hash(text),
        TransformRuleId::TimestampConvert => convert_timestamp_local(text),
    }
}

fn matches_rule(
    rule_id: TransformRuleId,
    text: &str,
    ctx: &TransformContext<'_>,
    cache: &mut EvalCache,
) -> bool {
    match rule_id {
        TransformRuleId::UnicodeDecode => decode_unicode_escapes(text) != text,
        TransformRuleId::TerminalClean => match_terminal_clean(text, ctx.code_language),
        TransformRuleId::LineNumbersStrip => strip_line_numbers(text).is_some(),
        TransformRuleId::WindowsPathPosix => match_windows_drive_path(text),
        TransformRuleId::UnwrapPdfLines => unwrap_pdf_lines(text).is_some(),
        TransformRuleId::TokenSanitize => sanitize_token(text).is_some(),
        TransformRuleId::StringUnescape => safe_unescape(text).is_some(),
        TransformRuleId::JwtDecode => safe_jwt_decode(text, ctx.language, ctx.now_secs).is_some(),
        TransformRuleId::Base64Decode => safe_base64_decode(text).is_some(),
        TransformRuleId::UrlDecode => decode_url_percent(text).is_some(),
        TransformRuleId::UrlQueryToJson => parse_query_to_json(text).is_some(),
        TransformRuleId::TsvToMarkdownTable => parse_tsv_to_markdown(text).is_some(),
        TransformRuleId::JsObjectToJson => convert_js_object_to_json(text, cache).is_some(),
        TransformRuleId::JsonPretty => {
            let Some(parsed) = cache.parsed_json(text) else {
                return false;
            };
            let trimmed = text.trim();
            if !trimmed.contains('\n') {
                return true;
            }
            serde_json::to_string_pretty(parsed)
                .map(|formatted| formatted != trimmed)
                .unwrap_or(false)
        }
        TransformRuleId::JsonCompact => text.contains('\n') && cache.parsed_json(text).is_some(),
        TransformRuleId::EnvStripExport => strip_env_export(text).is_some(),
        TransformRuleId::GitShortHash => extract_git_short_hash(text).is_some(),
        TransformRuleId::TimestampConvert => detect_timestamp_candidate(text).is_some(),
    }
}

fn is_zh_locale(language: &str) -> bool {
    language.is_empty() || language.to_ascii_lowercase().starts_with("zh")
}

// ---------------------------------------------------------------------------
// 1. Unicode Escape Decoder (\uXXXX + UTF-16 surrogate pair support)
// ---------------------------------------------------------------------------

fn parse_u16_hex4(bytes: &[u8], start: usize) -> Option<u16> {
    let slice = bytes.get(start..start + 4)?;
    if !slice.iter().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let hex_str = std::str::from_utf8(slice).ok()?;
    u16::from_str_radix(hex_str, 16).ok()
}

fn is_safe_decoded_code_unit(unit: u16) -> bool {
    unit >= 0x20 || unit == 0x09 || unit == 0x0a || unit == 0x0d
}

pub fn decode_unicode_escapes(text: &str) -> String {
    if !text.contains("\\u") {
        return text.to_string();
    }
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] == b'\\' {
            let slash_start = i;
            while i < bytes.len() && bytes[i] == b'\\' {
                i += 1;
            }
            let slash_count = i - slash_start;
            // Odd number of backslashes means the final `\` starts `\uXXXX`
            // (equivalent to JS `(\\*)\\u` where `slashes.length % 2 == 0`).
            if slash_count % 2 == 1 && bytes.get(i) == Some(&b'u') {
                if let Some(unit) = parse_u16_hex4(bytes, i + 1) {
                    let preceding_slashes = slash_count - 1;
                    // Check UTF-16 surrogate pair (`\uD800..\uDBFF` followed by `\uDC00..\uDFFF`).
                    if (0xD800..=0xDBFF).contains(&unit)
                        && bytes.get(i + 5) == Some(&b'\\')
                        && bytes.get(i + 6) == Some(&b'u')
                    {
                        if let Some(low) = parse_u16_hex4(bytes, i + 7) {
                            if (0xDC00..=0xDFFF).contains(&low) {
                                let cp = 0x10000
                                    + (((unit as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                                if let Some(ch) = char::from_u32(cp) {
                                    for _ in 0..preceding_slashes {
                                        out.push('\\');
                                    }
                                    out.push(ch);
                                    i += 11;
                                    continue;
                                }
                            }
                        }
                    }
                    if is_safe_decoded_code_unit(unit) {
                        if let Some(ch) = char::from_u32(unit as u32) {
                            for _ in 0..preceding_slashes {
                                out.push('\\');
                            }
                            out.push(ch);
                            i += 5;
                            continue;
                        }
                    }
                }
            }
            for _ in 0..slash_count {
                out.push('\\');
            }
            continue;
        }
        let ch = text[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

// ---------------------------------------------------------------------------
// 2. Terminal Command Cleaner (prompts + bracketed paste noise)
// ---------------------------------------------------------------------------

const COMMAND_KEYWORDS: &[&str] = &[
    "npm", "pnpm", "yarn", "bun", "npx", "git", "cargo", "rustc", "docker", "docker-compose",
    "podman", "kubectl", "sudo", "curl", "wget", "systemctl", "service", "journalctl", "apt",
    "apt-get", "brew", "dnf", "pacman", "yum", "python", "python3", "pip", "pip3", "node", "deno",
    "bash", "sh", "zsh", "make", "cmake", "go", "uv", "rye", "cat", "grep", "ls", "find", "chmod",
    "chown", "kill", "pkill", "taskctl", "dagu", "rtk", "tar", "unzip", "zip", "mkdir", "rm", "cp",
    "mv", "cd", "echo", "touch", "source", "ssh", "scp", "rsync", "tail", "head", "sed", "awk",
    "env", "export",
];

const COMMENT_HEADER_PREFIXES: &[&str] = &[
    "todo", "note", "fixme", "warn", "warning", "tip", "important", "caution", "debug", "info",
    "notice", "bug", "xxx", "see", "hack", "author", "license", "copyright", "config",
    "configuration", "params", "title", "description", "setup", "installation", "usage", "example",
    "examples", "build", "option", "options",
];

fn is_command_keyword(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    COMMAND_KEYWORDS.iter().any(|&kw| kw == lower)
}

fn is_comment_header_word(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    COMMENT_HEADER_PREFIXES.iter().any(|&kw| kw == lower)
}

fn is_natural_language_prefix(full_cmd: &str) -> bool {
    let mut parts = full_cmd.split_whitespace();
    let Some(first) = parts.next() else {
        return false;
    };
    let Some(second) = parts.next() else {
        return false;
    };
    let w1 = first.to_ascii_lowercase();
    let w2 = second.to_ascii_lowercase();
    match w1.as_str() {
        "make" => w2 == "sure",
        "go" => w2 == "to",
        "find" => matches!(w2.as_str(), "a" | "the" | "some" | "any" | "out"),
        "cat" => matches!(w2.as_str(), "and" | "is" | "in" | "a" | "the"),
        "ls" => w2 == "is",
        _ => false,
    }
}

fn contains_cjk(text: &str) -> bool {
    text.chars().any(|c| ('\u{4E00}'..='\u{9FA5}').contains(&c))
}

fn strip_bracketed_paste(text: &str) -> (String, bool) {
    let mut s = text;
    let mut matched = false;

    for prefix in ["\x1b[200~", "^[[200~", "[200~"] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest.trim_start();
            matched = true;
            break;
        }
    }
    for suffix in ["\x1b[201~", "^[[201~", "[201~"] {
        if let Some(rest) = s.strip_suffix(suffix) {
            s = rest.trim_end();
            matched = true;
            break;
        }
    }

    if let Some(inner) = s
        .strip_prefix("200~")
        .or_else(|| s.strip_prefix("~200"))
        .and_then(|r| r.strip_suffix("201~").or_else(|| r.strip_suffix("~201")))
    {
        let inner_trimmed = inner.trim();
        if !inner_trimmed.is_empty() {
            s = inner_trimmed;
            matched = true;
        }
    }

    (s.to_string(), matched)
}

pub fn is_markdown_document(text: &str) -> bool {
    let trimmed = text.trim();
    // YAML frontmatter
    if trimmed.starts_with("---\n") || trimmed.starts_with("---\r\n") {
        let after_first = if let Some(r) = trimmed.strip_prefix("---\r\n") {
            r
        } else {
            &trimmed[4..]
        };
        if after_first.lines().any(|l| l.trim() == "---") {
            return true;
        }
    }

    for line in text.lines() {
        let l = line.trim_end_matches('\r');
        // ATX headings ##..######
        let hashes = l.bytes().take_while(|&b| b == b'#').count();
        if (2..=6).contains(&hashes) {
            if let Some(after) = l.get(hashes..) {
                if after.starts_with(' ') && !after.trim().is_empty() {
                    return true;
                }
            }
        }
        // Code fence ``` or ~~~
        if (l.starts_with("```") || l.starts_with("~~~"))
            && l[3..]
                .trim_end()
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return true;
        }
        // Markdown table separator row `|---|---|`
        let lt = l.trim();
        if lt.starts_with('|') && lt.ends_with('|') && lt.len() >= 5 {
            let cells: Vec<&str> = lt[1..lt.len() - 1].split('|').collect();
            if !cells.is_empty()
                && cells.iter().all(|c| {
                    let ct = c.trim();
                    !ct.is_empty()
                        && ct.contains('-')
                        && ct.bytes().all(|b| b == b'-' || b == b':')
                })
            {
                return true;
            }
        }
        // Task list `- [ ] ...` or `* [x] ...`
        let l_trim_start = l.trim_start();
        if let Some(rest) = l_trim_start
            .strip_prefix("- [")
            .or_else(|| l_trim_start.strip_prefix("* ["))
        {
            if let Some(after_box) = rest
                .strip_prefix(" ] ")
                .or_else(|| rest.strip_prefix("x] "))
                .or_else(|| rest.strip_prefix("X] "))
            {
                if !after_box.trim().is_empty() {
                    return true;
                }
            }
        }
    }
    false
}

fn has_cli_flag_or_pipe(rest: &str) -> bool {
    let bytes = rest.as_bytes();
    for i in 0..bytes.len() {
        if bytes[i].is_ascii_whitespace() {
            if let Some(after) = rest.get(i + 1..) {
                if after.starts_with("&&") || after.starts_with('|') {
                    return true;
                }
                if let Some(flag_body) = after.strip_prefix("--").or_else(|| after.strip_prefix('-'))
                {
                    if flag_body
                        .as_bytes()
                        .first()
                        .is_some_and(|b| b.is_ascii_alphanumeric())
                    {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn match_powershell_prompt(s: &str) -> Option<&str> {
    let after_ps = s.strip_prefix("PS").or_else(|| s.strip_prefix("ps"))?;
    let gt_idx = after_ps.find('>')?;
    let middle = &after_ps[..gt_idx];
    let valid_middle = middle.is_empty()
        || (middle.starts_with(' ')
            && {
                let path_part = middle.trim_start();
                (path_part.len() >= 2
                    && path_part.as_bytes()[0].is_ascii_alphabetic()
                    && path_part.as_bytes()[1] == b':')
                    || path_part.starts_with('~')
                    || path_part.starts_with('/')
            });
    if !valid_middle {
        return None;
    }
    let cmd = after_ps[gt_idx + 1..].trim_start();
    (!cmd.is_empty()).then_some(cmd)
}

fn match_host_prompt(s: &str) -> Option<&str> {
    let mut cur = s;
    // Optional leading virtualenv `(base) ` or `[tag] `
    if let Some(after) = cur.strip_prefix('(') {
        if let Some(close) = after.find(')') {
            let env_name = &after[..close];
            if !env_name.is_empty()
                && env_name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
            {
                let rem = after[close + 1..].trim_start();
                if rem.len() < after[close + 1..].len() {
                    cur = rem;
                }
            }
        }
    }

    // Find prompt terminator `$ ` or `# `
    for (idx, ch) in cur.char_indices() {
        if (ch == '$' || ch == '#') && idx > 0 {
            let prefix = cur[..idx].trim_end();
            let rest = cur[idx + 1..].trim_start();
            if rest.is_empty() || cur[idx + 1..].len() == rest.len() {
                continue;
            }
            if prefix.starts_with("http:")
                || prefix.starts_with("https:")
                || prefix.starts_with("ftp:")
                || prefix.starts_with("file:")
            {
                continue;
            }
            let has_user_at_host = prefix.contains('@')
                && prefix
                    .trim_matches(|c| matches!(c, '[' | ']' | '(' | ')'))
                    .split_once('@')
                    .is_some_and(|(u, h)| {
                        !u.is_empty()
                            && u.bytes().all(|b| {
                                b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-')
                            })
                            && !h.is_empty()
                            && (!h.contains(' ')
                                || (h.contains(' ')
                                    && (prefix.starts_with('[') || h.contains('['))))
                    });
            let has_host_colon_dir = prefix.split_once(':').is_some_and(|(host, dir)| {
                !host.is_empty()
                    && host
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
                    && (dir.starts_with('~') || dir.starts_with('/') || dir.starts_with('.'))
                    && !dir.contains(' ')
            });
            if has_user_at_host || has_host_colon_dir {
                return Some(rest);
            }
        }
    }
    None
}

fn split_first_cmd_word(s: &str) -> Option<(&str, &str)> {
    let end = s
        .find(|c: char| {
            !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '/' | '-'))
        })
        .unwrap_or(s.len());
    if end == 0 {
        return None;
    }
    Some((&s[..end], &s[end..]))
}

pub fn clean_terminal_command_line(line: &str) -> (bool, String) {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return (false, line.to_string());
    }
    let indent_len = line.len() - line.trim_start().len();
    let indent = &line[..indent_len];

    let (stripped, has_bracketed_paste) = strip_bracketed_paste(trimmed);

    if let Some(cmd) = match_powershell_prompt(&stripped) {
        return (true, format!("{indent}{cmd}"));
    }
    if let Some(cmd) = match_host_prompt(&stripped) {
        return (true, format!("{indent}{cmd}"));
    }

    // `$ cmd`
    if let Some(after_dollar) = stripped.strip_prefix('$') {
        if after_dollar.starts_with(char::is_whitespace) {
            let body = after_dollar.trim_start();
            if let Some((first_word, rest)) = split_first_cmd_word(body) {
                let full_cmd = body.trim();
                let is_pure_number = first_word
                    .bytes()
                    .all(|b| b.is_ascii_digit() || b == b'.')
                    && first_word.bytes().any(|b| b.is_ascii_digit());
                if !is_pure_number && !is_natural_language_prefix(full_cmd) {
                    if is_command_keyword(first_word)
                        || first_word.starts_with("./")
                        || first_word.starts_with('/')
                        || has_cli_flag_or_pipe(rest)
                    {
                        return (true, format!("{indent}{full_cmd}"));
                    }
                }
            }
        }
    }

    // `# cmd` (root prompt, guarding Markdown headings & comments)
    if let Some(after_hash) = stripped.strip_prefix('#') {
        if after_hash.starts_with(char::is_whitespace) && !contains_cjk(&stripped) {
            let body = after_hash.trim_start();
            if let Some((first_word, rest)) = split_first_cmd_word(body) {
                let full_cmd = body.trim();
                let starts_upper = first_word
                    .as_bytes()
                    .first()
                    .is_some_and(|b| b.is_ascii_uppercase());
                if !starts_upper
                    && !is_comment_header_word(first_word)
                    && !is_natural_language_prefix(full_cmd)
                {
                    if is_command_keyword(first_word)
                        || first_word.starts_with("./")
                        || first_word.starts_with('/')
                        || has_cli_flag_or_pipe(rest)
                    {
                        return (true, format!("{indent}{full_cmd}"));
                    }
                }
            }
        }
    }

    // `> cmd`
    if let Some(after_gt) = stripped.strip_prefix('>') {
        if after_gt.starts_with(char::is_whitespace) && !contains_cjk(&stripped) {
            let body = after_gt.trim_start();
            if let Some((first_word, _rest)) = split_first_cmd_word(body) {
                let full_cmd = body.trim();
                let starts_upper = first_word
                    .as_bytes()
                    .first()
                    .is_some_and(|b| b.is_ascii_uppercase());
                if !starts_upper && !is_natural_language_prefix(full_cmd) {
                    if is_command_keyword(first_word)
                        || first_word.starts_with("./")
                        || first_word.starts_with('/')
                    {
                        return (true, format!("{indent}{full_cmd}"));
                    }
                }
            }
        }
    }

    if has_bracketed_paste && !stripped.is_empty() {
        return (true, format!("{indent}{stripped}"));
    }

    (false, line.to_string())
}

fn match_terminal_clean(text: &str, code_language: Option<&str>) -> bool {
    if text.is_empty() {
        return false;
    }
    if code_language.is_some_and(|lang| lang.eq_ignore_ascii_case("markdown")) {
        return false;
    }
    if strip_bracketed_paste(text.trim()).1 {
        return true;
    }
    if is_markdown_document(text) {
        return false;
    }

    let non_empty: Vec<&str> = text
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect();
    if non_empty.is_empty() {
        return false;
    }
    let command_count = non_empty
        .iter()
        .filter(|&&line| clean_terminal_command_line(line).0)
        .count();
    if command_count == 0 {
        return false;
    }
    if non_empty.len() == 1 {
        command_count == 1
    } else {
        (command_count as f64 / non_empty.len() as f64) >= 0.5
    }
}

fn apply_terminal_clean(text: &str) -> String {
    let sep = if text.contains("\r\n") { "\r\n" } else { "\n" };
    text.split('\n')
        .map(|raw| {
            let line = raw.strip_suffix('\r').unwrap_or(raw);
            clean_terminal_command_line(line).1
        })
        .collect::<Vec<_>>()
        .join(sep)
}

// ---------------------------------------------------------------------------
// 3. Sequential Code Line Numbers Stripper
// ---------------------------------------------------------------------------

struct ParsedLineNo<'a> {
    num: usize,
    sep: char,
    post_spaces: &'a str,
    rest: &'a str,
}

fn parse_line_number_prefix(line: &str) -> Option<ParsedLineNo<'_>> {
    let trimmed = line.trim_start();
    let digit_end = trimmed
        .bytes()
        .take_while(|b| b.is_ascii_digit())
        .count();
    if digit_end == 0 {
        return None;
    }
    let num: usize = trimmed[..digit_end].parse().ok()?;
    let after_digits = &trimmed[digit_end..];
    let sep = after_digits.chars().next()?;
    if !matches!(sep, ' ' | '\t' | '.' | ':' | '|') {
        return None;
    }
    let after_sep = &after_digits[sep.len_utf8()..];
    let post_space_len = after_sep
        .bytes()
        .take_while(|b| *b == b' ' || *b == b'\t')
        .count();
    let post_spaces = &after_sep[..post_space_len];
    let rest = &after_sep[post_space_len..];
    Some(ParsedLineNo {
        num,
        sep,
        post_spaces,
        rest,
    })
}

fn has_code_syntax_hint(s: &str) -> bool {
    if s.chars()
        .any(|c| matches!(c, '{' | '}' | '(' | ')' | ';' | '=' | '<' | '>' | '[' | ']'))
    {
        return true;
    }
    for word in s.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
        if matches!(
            word,
            "def"
                | "function"
                | "const"
                | "let"
                | "var"
                | "return"
                | "import"
                | "export"
                | "class"
                | "if"
                | "for"
                | "while"
                | "fn"
                | "pub"
                | "struct"
                | "impl"
        ) {
            return true;
        }
    }
    false
}

pub fn strip_line_numbers(text: &str) -> Option<String> {
    let line_sep = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let lines: Vec<&str> = text
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    if lines.len() < 2 {
        return None;
    }
    let non_empty: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|l| !l.trim().is_empty())
        .collect();
    if non_empty.len() < 2 {
        return None;
    }

    let mut match_count = 0usize;
    let mut dot_sep_count = 0usize;
    let mut code_like_count = 0usize;
    let mut last_num: Option<usize> = None;
    let mut is_sequential = true;
    let mut min_post_spaces = usize::MAX;

    for &line in &non_empty {
        if let Some(parsed) = parse_line_number_prefix(line) {
            match_count += 1;
            if let Some(prev) = last_num {
                if parsed.num != prev + 1 {
                    is_sequential = false;
                }
            }
            last_num = Some(parsed.num);
            if parsed.sep == '.' {
                dot_sep_count += 1;
            }
            if has_code_syntax_hint(parsed.rest) {
                code_like_count += 1;
            }
            if !parsed.rest.is_empty() && parsed.post_spaces.len() < min_post_spaces {
                min_post_spaces = parsed.post_spaces.len();
            }
        }
    }

    if !((match_count as f64 / non_empty.len() as f64) >= 0.75 && is_sequential && match_count >= 2)
    {
        return None;
    }
    if dot_sep_count == match_count && code_like_count == 0 {
        return None;
    }

    let gutter_spaces = if min_post_spaces == usize::MAX {
        0
    } else {
        min_post_spaces
    };

    let cleaned: Vec<String> = lines
        .iter()
        .map(|&line| {
            let Some(parsed) = parse_line_number_prefix(line) else {
                return line.to_string();
            };
            let preserved = if parsed.post_spaces.len() > gutter_spaces {
                &parsed.post_spaces[gutter_spaces..]
            } else {
                ""
            };
            format!("{preserved}{}", parsed.rest)
        })
        .collect();

    Some(cleaned.join(line_sep))
}

// ---------------------------------------------------------------------------
// 4. Windows Path -> POSIX Slashes
// ---------------------------------------------------------------------------

fn is_win_path_boundary(b: u8) -> bool {
    b.is_ascii_whitespace()
        || matches!(b, b'"' | b'\'' | b'(' | b'[' | b'{' | b',' | b';')
}

fn is_win_path_forbidden_char(ch: char) -> bool {
    matches!(
        ch,
        '<' | '>' | ':' | '"' | '\'' | '|' | '?' | '*' | ',' | ';' | ')' | ']' | '}' | '\r' | '\n'
    )
}

fn find_windows_drive_path_end(text: &str, start: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    if start + 3 > bytes.len() {
        return None;
    }
    if !bytes[start].is_ascii_alphabetic() || bytes[start + 1] != b':' || bytes[start + 2] != b'\\'
    {
        return None;
    }
    if start > 0 && !is_win_path_boundary(bytes[start - 1]) {
        return None;
    }
    let mut end = start + 3;
    for (rel, ch) in text[start + 3..].char_indices() {
        if is_win_path_forbidden_char(ch) {
            break;
        }
        end = start + 3 + rel + ch.len_utf8();
    }
    Some(end)
}

fn match_windows_drive_path(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i + 2 < bytes.len() {
        if bytes[i].is_ascii_alphabetic()
            && bytes[i + 1] == b':'
            && bytes[i + 2] == b'\\'
            && find_windows_drive_path_end(text, i).is_some()
        {
            return true;
        }
        i += 1;
    }
    false
}

pub fn convert_windows_paths_to_posix(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    while i < text.len() {
        if let Some(end) = find_windows_drive_path_end(text, i) {
            let segment = &text[i..end];
            let mut prev_slash = false;
            for ch in segment.chars() {
                if ch == '\\' {
                    if !prev_slash {
                        out.push('/');
                        prev_slash = true;
                    }
                } else {
                    prev_slash = false;
                    out.push(ch);
                }
            }
            i = end;
        } else {
            let ch = text[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

// ---------------------------------------------------------------------------
// 5. PDF / Narrow-Column Hard Line Unwrapper
// ---------------------------------------------------------------------------

fn is_cjk_or_fullwidth(ch: char) -> bool {
    ('\u{4E00}'..='\u{9FA5}').contains(&ch)
        || ('\u{3000}'..='\u{303F}').contains(&ch)
        || ('\u{FF00}'..='\u{FFEF}').contains(&ch)
}

fn is_list_line(line: &str) -> bool {
    let t = line.trim_start();
    if let Some(first) = t.chars().next() {
        if matches!(first, '-' | '*' | '+') {
            if t[1..].starts_with(char::is_whitespace) {
                return true;
            }
        }
    }
    parse_line_number_prefix(line).is_some()
}

pub fn unwrap_pdf_lines(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if !trimmed.contains('\n') {
        return None;
    }
    let lines: Vec<&str> = trimmed.lines().collect();
    if lines.len() < 2 {
        return None;
    }

    let list_count = lines.iter().filter(|&&l| is_list_line(l)).count();
    if (list_count as f64 / lines.len() as f64) > 0.4 {
        return None;
    }

    let code_punct = trimmed
        .chars()
        .filter(|c| matches!(c, '{' | '}' | ';' | '=' | '<' | '>' | '(' | ')' | '[' | ']'))
        .count();
    let char_len = trimmed.chars().count().max(1);
    if (code_punct as f64 / char_len as f64) > 0.08 {
        return None;
    }

    // Split paragraphs on blank lines (`\n\s*\n`)
    let mut paragraphs: Vec<Vec<&str>> = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            if !current.is_empty() {
                paragraphs.push(std::mem::take(&mut current));
            }
        } else {
            current.push(line);
        }
    }
    if !current.is_empty() {
        paragraphs.push(current);
    }

    let mut changed = false;
    let mut merged_paragraphs: Vec<String> = Vec::with_capacity(paragraphs.len());

    for para in paragraphs {
        if para.len() <= 1 {
            merged_paragraphs.push(para.first().copied().unwrap_or_default().to_string());
            continue;
        }
        let mut res = para[0].to_string();
        for &line in &para[1..] {
            let ends_with_alpha_hyphen = {
                let mut rev = res.chars().rev();
                let last = rev.next();
                let prev = rev.next();
                last == Some('-') && prev.is_some_and(|c| c.is_ascii_alphabetic())
            };
            let starts_with_alpha = line.chars().next().is_some_and(|c| c.is_ascii_alphabetic());

            if ends_with_alpha_hyphen && starts_with_alpha {
                res.pop();
                res.push_str(line);
                changed = true;
            } else {
                let last_ch = res.chars().last();
                let next_ch = line.chars().next();
                let both_cjk = last_ch.is_some_and(is_cjk_or_fullwidth)
                    && next_ch.is_some_and(is_cjk_or_fullwidth);
                if both_cjk {
                    res.push_str(line);
                } else {
                    res.push(' ');
                    res.push_str(line);
                }
                changed = true;
            }
        }
        merged_paragraphs.push(res);
    }

    changed.then(|| merged_paragraphs.join("\n\n"))
}

// ---------------------------------------------------------------------------
// 6. Token / Secret Sanitizer
// ---------------------------------------------------------------------------

const TOKEN_PREFIXES: &[&str] = &["sk-", "ghp_", "gho_", "glpat-"];

fn strip_bearer_prefix(s: &str) -> Option<&str> {
    if s.len() < 7 {
        return None;
    }
    let head = s.get(..6)?;
    if !head.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let after = &s[6..];
    if after.starts_with(char::is_whitespace) {
        Some(after.trim_start())
    } else {
        None
    }
}

fn looks_like_wrapped_token_blob(trimmed: &str) -> bool {
    if trimmed.len() < 24 {
        return false;
    }
    if !trimmed.bytes().all(|b| {
        b.is_ascii_alphanumeric()
            || matches!(b, b'_' | b'-' | b'+' | b'/' | b'=' | b' ' | b'\t' | b'\r' | b'\n')
    }) {
        return false;
    }
    let words: Vec<&str> = trimmed.split_whitespace().collect();
    if words.len() > 2 {
        let short_word_count = words
            .iter()
            .filter(|&&w| {
                (1..=12).contains(&w.len())
                    && w.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-')
            })
            .count();
        if (short_word_count as f64 / words.len() as f64) >= 0.5 {
            return false;
        }
    }
    let compact: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.len() < 24 {
        return false;
    }
    let has_digits = compact.bytes().any(|b| b.is_ascii_digit());
    let has_mixed_case = compact.bytes().any(|b| b.is_ascii_lowercase())
        && compact.bytes().any(|b| b.is_ascii_uppercase());
    let has_symbol = compact
        .bytes()
        .any(|b| matches!(b, b'+' | b'/' | b'=' | b'_'));
    has_digits || has_mixed_case || has_symbol
}

pub fn sanitize_token(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if !(20..=4096).contains(&trimmed.len()) {
        return None;
    }
    let has_impurity = text.contains('\r')
        || text.contains('\n')
        || text.contains('\t')
        || text.contains("  ")
        || text.len() != trimmed.len();
    if !has_impurity {
        return None;
    }

    if let Some(after_bearer) = strip_bearer_prefix(trimmed) {
        let rest: String = after_bearer
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        return (rest.len() >= 12).then(|| format!("Bearer {rest}"));
    }

    let has_known_prefix = TOKEN_PREFIXES.iter().any(|p| trimmed.starts_with(p));
    if has_known_prefix || looks_like_wrapped_token_blob(trimmed) {
        let cleaned: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
        return (cleaned != text).then_some(cleaned);
    }
    None
}

// ---------------------------------------------------------------------------
// 7. Single-Pass String Unescaper
// ---------------------------------------------------------------------------

fn looks_like_raw_windows_path(trimmed: &str) -> bool {
    if trimmed.contains('"') || trimmed.contains('\r') || trimmed.contains('\n') {
        return false;
    }
    let bytes = trimmed.as_bytes();
    let drive_path =
        bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\';
    let unc_path = trimmed.starts_with("\\\\")
        && trimmed[2..]
            .find('\\')
            .is_some_and(|idx| idx > 0 && !trimmed[2..2 + idx].contains(['/', ' ']));
    drive_path || unc_path
}

fn contains_escape_seq(s: &str) -> bool {
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i + 1 < bytes.len() {
        if bytes[i] == b'\\'
            && matches!(bytes[i + 1], b'"' | b'n' | b'r' | b't' | b'\\' | b'/')
        {
            return true;
        }
        i += 1;
    }
    false
}

fn single_pass_unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.peek().copied() {
                Some('"') => {
                    chars.next();
                    out.push('"');
                }
                Some('n') => {
                    chars.next();
                    out.push('\n');
                }
                Some('r') => {
                    chars.next();
                    out.push('\r');
                }
                Some('t') => {
                    chars.next();
                    out.push('\t');
                }
                Some('/') => {
                    chars.next();
                    out.push('/');
                }
                Some('\\') => {
                    chars.next();
                    out.push('\\');
                }
                _ => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

pub fn safe_unescape(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.len() < 6 {
        return None;
    }
    if looks_like_raw_windows_path(trimmed)
        && !trimmed.contains("\\\\")
        && !trimmed.contains("\\\"")
    {
        return None;
    }
    if !contains_escape_seq(trimmed) {
        return None;
    }

    let mut unescaped = trimmed.to_string();
    let mut parsed_by_json = false;
    if trimmed.starts_with('"') && trimmed.ends_with('"') {
        if let Ok(parsed) = serde_json::from_str::<String>(trimmed) {
            unescaped = parsed;
            parsed_by_json = true;
        }
    }
    if !parsed_by_json && contains_escape_seq(&unescaped) {
        unescaped = single_pass_unescape(&unescaped);
    }

    if let Ok(json_val) = serde_json::from_str::<Value>(&unescaped) {
        if json_val.is_object() || json_val.is_array() {
            if let Ok(pretty) = serde_json::to_string_pretty(&json_val) {
                return Some(pretty);
            }
        }
    }

    (unescaped != trimmed).then_some(unescaped)
}

// ---------------------------------------------------------------------------
// 8. Base64 & 9. JWT Offline Decoders
// ---------------------------------------------------------------------------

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
    let has_control = decoded.bytes().any(|b| {
        b <= 0x08 || b == 0x0B || b == 0x0C || (0x0E..=0x1F).contains(&b)
    });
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

fn format_local_epoch_secs(secs: i64) -> Option<String> {
    let dt = Local.timestamp_opt(secs, 0).single()?;
    Some(dt.format("%Y-%m-%d %H:%M:%S").to_string())
}

fn to_epoch_seconds(ts: f64) -> i64 {
    if ts > 1e11 {
        (ts / 1000.0).floor() as i64
    } else {
        ts.floor() as i64
    }
}

pub fn safe_jwt_decode(text: &str, language: &str, now_secs: i64) -> Option<String> {
    let trimmed = text.trim();
    let mut parts = trimmed.split('.');
    let (Some(p0), Some(p1), Some(p2), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    let valid_part = |p: &str| {
        !p.is_empty()
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    };
    if !valid_part(p0) || !valid_part(p1) || !valid_part(p2) {
        return None;
    }

    let header_str = decode_base64_url_or_std(p0)?;
    let payload_str = decode_base64_url_or_std(p1)?;
    let header: Value = serde_json::from_str(&header_str).ok()?;
    let payload: Value = serde_json::from_str(&payload_str).ok()?;
    if !header.is_object() || !payload.is_object() {
        return None;
    }

    let is_zh = is_zh_locale(language);
    let mut meta = Map::new();

    if let Some(exp_num) = payload.get("exp").and_then(|v| v.as_f64()) {
        if exp_num.is_finite() && exp_num > 0.0 {
            let exp_sec = to_epoch_seconds(exp_num);
            if let Some(exp_date) = format_local_epoch_secs(exp_sec) {
                let is_expired = exp_sec < now_secs;
                let diff_sec = (exp_sec - now_secs).abs();
                let diff_min = ((diff_sec as f64 / 60.0).round() as i64).max(1);
                let diff_hours = format!("{:.1}", diff_sec as f64 / 3600.0);
                let use_hours = diff_min > 120;
                meta.insert("expires_at".to_string(), Value::String(exp_date));
                let status = if is_zh {
                    let span = if use_hours {
                        format!("{diff_hours}小时")
                    } else {
                        format!("{diff_min}分钟")
                    };
                    if is_expired {
                        format!("EXPIRED (已过期 {span}前)")
                    } else {
                        format!("VALID (剩余约 {span})")
                    }
                } else {
                    let span = if use_hours {
                        format!("{diff_hours}h")
                    } else {
                        format!("{diff_min}m")
                    };
                    if is_expired {
                        format!("EXPIRED ({span} ago)")
                    } else {
                        format!("VALID ({span} remaining)")
                    }
                };
                meta.insert("status".to_string(), Value::String(status));
            }
        }
    }

    if let Some(iat_num) = payload.get("iat").and_then(|v| v.as_f64()) {
        if iat_num.is_finite() && iat_num > 0.0 {
            let iat_sec = to_epoch_seconds(iat_num);
            if let Some(iat_date) = format_local_epoch_secs(iat_sec) {
                meta.insert("issued_at".to_string(), Value::String(iat_date));
            }
        }
    }

    let mut result = Map::new();
    if !meta.is_empty() {
        result.insert("_meta".to_string(), Value::Object(meta));
    }
    result.insert("header".to_string(), header);
    result.insert("payload".to_string(), payload);

    serde_json::to_string_pretty(&Value::Object(result)).ok()
}

// ---------------------------------------------------------------------------
// 10. URL Percent-Encoding Decoder (greedy UTF-8 partial recovery)
// ---------------------------------------------------------------------------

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
            // Collect consecutive `%XX` run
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
                // Greedy 4/3/2/1-byte UTF-8 recovery preserving invalid `%XX` tokens verbatim.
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

// ---------------------------------------------------------------------------
// 11. URL Query Parameters -> Formatted JSON
// ---------------------------------------------------------------------------

fn is_valid_query_key(key: &str) -> bool {
    !key.is_empty()
        && !matches!(key, "__proto__" | "constructor" | "prototype")
        && key.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(b, b'_' | b'.' | b'-' | b'[' | b']' | b'%')
        })
}

fn coerce_query_value(value: &str) -> Value {
    if value == "true" {
        return Value::Bool(true);
    }
    if value == "false" {
        return Value::Bool(false);
    }
    if is_strict_json_number(value) {
        if value.contains('.') {
            if value.len() <= 15 {
                if let Ok(f) = value.parse::<f64>() {
                    if f.is_finite() {
                        if let Some(num) = Number::from_f64(f) {
                            if num.to_string() == value {
                                return Value::Number(num);
                            }
                        }
                    }
                }
            }
        } else if let Ok(i) = value.parse::<i64>() {
            // Keep JS MAX_SAFE_INTEGER compatibility so large Snowflake IDs remain strings.
            if (-9_007_199_254_740_991..=9_007_199_254_740_991).contains(&i) {
                return Value::Number(Number::from(i));
            }
        }
    }
    Value::String(value.to_string())
}

fn is_strict_json_number(s: &str) -> bool {
    let body = s.strip_prefix('-').unwrap_or(s);
    if body.is_empty() {
        return false;
    }
    let (int_part, frac_part) = match body.split_once('.') {
        Some((a, b)) => (a, Some(b)),
        None => (body, None),
    };
    let int_ok = int_part == "0"
        || (!int_part.is_empty()
            && matches!(int_part.as_bytes()[0], b'1'..=b'9')
            && int_part.bytes().all(|b| b.is_ascii_digit()));
    if !int_ok {
        return false;
    }
    match frac_part {
        Some(f) => !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit()),
        None => true,
    }
}

pub fn parse_query_to_json(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.contains('\n') || trimmed.contains('\r') {
        return None;
    }

    let query_str = if let Some(q_idx) = trimmed.find('?') {
        let before = &trimmed[..q_idx];
        if before.chars().any(char::is_whitespace) {
            return None;
        }
        &trimmed[q_idx + 1..]
    } else if trimmed.contains('&') && trimmed.contains('=') {
        if trimmed.chars().any(char::is_whitespace)
            || trimmed.contains("&&")
            || trimmed.contains("==")
        {
            return None;
        }
        trimmed
    } else {
        return None;
    };

    let query_str = query_str
        .split_once('#')
        .map(|(q, _)| q)
        .unwrap_or(query_str);
    if !query_str.contains('=') || query_str.chars().any(char::is_whitespace) {
        return None;
    }

    let mut result = Map::new();
    let mut count = 0usize;
    for (k_cow, v_cow) in url::form_urlencoded::parse(query_str.as_bytes()) {
        let key = k_cow.into_owned();
        if key.is_empty() || matches!(key.as_str(), "__proto__" | "constructor" | "prototype") {
            continue;
        }
        if !is_valid_query_key(&key) {
            return None;
        }
        count += 1;
        let parsed_val = coerce_query_value(&v_cow);
        match result.get_mut(&key) {
            Some(Value::Array(arr)) => arr.push(parsed_val),
            Some(existing) => {
                let prev = std::mem::replace(existing, Value::Null);
                *existing = Value::Array(vec![prev, parsed_val]);
            }
            None => {
                result.insert(key, parsed_val);
            }
        }
    }

    if count < 2 {
        return None;
    }
    serde_json::to_string_pretty(&Value::Object(result)).ok()
}

// ---------------------------------------------------------------------------
// 12. TSV -> Markdown Table
// ---------------------------------------------------------------------------

pub fn parse_tsv_to_markdown(text: &str) -> Option<String> {
    if text.contains("| --- |") || text.contains("|:---|") {
        return None;
    }
    let lines: Vec<&str> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .collect();
    if lines.len() < 2 || lines.iter().any(|l| !l.contains('\t')) {
        return None;
    }

    let matrix: Vec<Vec<String>> = lines
        .iter()
        .map(|line| {
            line.split('\t')
                .map(|cell| cell.trim().replace('|', "\\|"))
                .collect()
        })
        .collect();

    let min_cols = matrix.iter().map(Vec::len).min().unwrap_or(0);
    let col_count = matrix.iter().map(Vec::len).max().unwrap_or(0);
    if col_count < 2 || (col_count - min_cols) > 1 {
        return None;
    }
    if col_count == 2 && matrix.iter().all(|row| row[0].is_empty()) {
        return None;
    }

    let mut rows = Vec::with_capacity(matrix.len() + 1);
    for (idx, mut row) in matrix.into_iter().enumerate() {
        while row.len() < col_count {
            row.push(String::new());
        }
        rows.push(format!("| {} |", row.join(" | ")));
        if idx == 0 {
            let sep = vec!["---"; col_count].join(" | ");
            rows.push(format!("| {sep} |"));
        }
    }

    Some(rows.join("\n"))
}

// ---------------------------------------------------------------------------
// 13. Loose JS Object Literal -> Standard JSON
// ---------------------------------------------------------------------------

fn is_js_ident_start(ch: char) -> bool {
    ch.is_ascii_alphabetic() || ch == '_' || ch == '$'
}

fn is_js_ident_continue(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || ch == '$'
}

fn convert_js_object_to_json(text: &str, cache: &mut EvalCache) -> Option<String> {
    let trimmed = text.trim();
    if !((trimmed.starts_with('{') && trimmed.ends_with('}'))
        || (trimmed.starts_with('[') && trimmed.ends_with(']')))
    {
        return None;
    }
    // Already valid strict JSON -> handled by json_pretty / json_compact instead.
    if cache.parsed_json(text).is_some() {
        return None;
    }

    let normalized = normalize_js_object_literal(trimmed)?;
    let parsed: Value = serde_json::from_str(&normalized).ok()?;
    if parsed.is_object() || parsed.is_array() {
        serde_json::to_string_pretty(&parsed).ok()
    } else {
        None
    }
}

fn normalize_js_object_literal(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len() + 16);
    let mut i = 0usize;

    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' {
            // Preserve double-quoted string verbatim
            let start = i;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            out.push_str(&input[start..i]);
        } else if b == b'\'' {
            // Convert single-quoted JS string into JSON double-quoted string
            out.push('"');
            i += 1;
            let mut closed = false;
            while i < bytes.len() {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    let next = input[i + 1..].chars().next()?;
                    if next == '\'' {
                        out.push('\'');
                    } else {
                        out.push('\\');
                        out.push(next);
                    }
                    i += 1 + next.len_utf8();
                    continue;
                }
                if bytes[i] == b'\'' {
                    i += 1;
                    closed = true;
                    break;
                }
                let ch = input[i..].chars().next()?;
                if ch == '"' {
                    out.push_str("\\\"");
                } else {
                    out.push(ch);
                }
                i += ch.len_utf8();
            }
            if !closed {
                return None;
            }
            out.push('"');
        } else if b == b',' {
            // Drop trailing comma before `}` or `]`
            let mut look = i + 1;
            while look < bytes.len() && bytes[look].is_ascii_whitespace() {
                look += 1;
            }
            if bytes.get(look).is_some_and(|&c| c == b'}' || c == b']') {
                out.push_str(&input[i + 1..look]);
                i = look;
            } else {
                out.push(',');
                i += 1;
            }
        } else {
            let ch = input[i..].chars().next()?;
            if is_js_ident_start(ch) {
                let ident_start = i;
                i += ch.len_utf8();
                while i < bytes.len() {
                    let c2 = input[i..].chars().next()?;
                    if is_js_ident_continue(c2) {
                        i += c2.len_utf8();
                    } else {
                        break;
                    }
                }
                let ident = &input[ident_start..i];
                let mut look = i;
                while look < bytes.len() && bytes[look].is_ascii_whitespace() {
                    look += 1;
                }
                if bytes.get(look) == Some(&b':') {
                    out.push('"');
                    out.push_str(ident);
                    out.push('"');
                    out.push_str(&input[i..look + 1]);
                    i = look + 1;
                } else {
                    out.push_str(ident);
                }
            } else {
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }

    Some(out)
}

// ---------------------------------------------------------------------------
// 16. Env `export KEY=VAL` -> Plain `.env`
// ---------------------------------------------------------------------------

fn strip_export_line(line: &str) -> Option<String> {
    let trimmed = line.trim_start();
    let after_export = trimmed.strip_prefix("export")?;
    if !after_export.starts_with(char::is_whitespace) {
        return None;
    }
    let rest = after_export.trim_start();
    let eq_idx = rest.find('=')?;
    let key = rest[..eq_idx].trim_end();
    if key.is_empty() {
        return None;
    }
    let key_bytes = key.as_bytes();
    if !(key_bytes[0].is_ascii_alphabetic() || key_bytes[0] == b'_')
        || !key_bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'_')
    {
        return None;
    }
    Some(rest.to_string())
}

pub fn strip_env_export(text: &str) -> Option<String> {
    let line_sep = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut changed = false;
    let out: Vec<String> = text
        .split('\n')
        .map(|raw| {
            let line = raw.strip_suffix('\r').unwrap_or(raw);
            if let Some(stripped) = strip_export_line(line) {
                changed = true;
                stripped
            } else {
                line.to_string()
            }
        })
        .collect();
    changed.then(|| out.join(line_sep))
}

// ---------------------------------------------------------------------------
// 17. Git Full 40-char SHA -> 7-char Short Hash
// ---------------------------------------------------------------------------

pub fn extract_git_short_hash(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.len() == 40 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(trimmed[..7].to_string())
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// 18. Unix Timestamp (10-digit sec / 13-digit ms) -> Local Formatted Time
// ---------------------------------------------------------------------------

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

    fn en_ctx() -> TransformContext<'static> {
        TransformContext::new("en-US", None, 1_750_000_000)
    }

    #[test]
    fn unicode_decode_handles_chinese_surrogates_and_escaped_backslashes() {
        let input = r#"hello \u4f60\u597d \\u4e16\u754c \uD83D\uDE00 \u0000"#;
        let out = apply_transform(TransformRuleId::UnicodeDecode, input, &zh_ctx())
            .expect("unicode decode should match");
        assert_eq!(out, r#"hello 你好 \\u4e16界 😀 \u0000"#);
        assert!(apply_transform(TransformRuleId::UnicodeDecode, "纯中文无转义", &zh_ctx()).is_none());
    }

    #[test]
    fn terminal_clean_strips_prompts_and_protects_markdown() {
        let cmd = "$ cargo test --workspace\nPS C:\\Users\\zongqir> git status\nroot@nas:~# docker ps";
        let out = apply_transform(TransformRuleId::TerminalClean, cmd, &zh_ctx())
            .expect("terminal commands should match");
        assert_eq!(out, "cargo test --workspace\ngit status\ndocker ps");

        let bracketed = "\x1b[200~echo hello\x1b[201~";
        assert_eq!(
            apply_transform(TransformRuleId::TerminalClean, bracketed, &zh_ctx()).as_deref(),
            Some("echo hello")
        );

        let md = "# Git Workflow\n## Architecture\n- [x] Done";
        assert!(apply_transform(TransformRuleId::TerminalClean, md, &zh_ctx()).is_none());

        let price = "$ 29.99";
        assert!(apply_transform(TransformRuleId::TerminalClean, price, &zh_ctx()).is_none());

        let cjk_heading = "# 你好世界";
        assert!(apply_transform(TransformRuleId::TerminalClean, cjk_heading, &zh_ctx()).is_none());
    }

    #[test]
    fn line_numbers_strip_preserves_indent_and_skips_prose_lists() {
        let numbered_code = "1  fn main() {\n2      println!(\"hi\");\n3  }";
        let out = apply_transform(TransformRuleId::LineNumbersStrip, numbered_code, &zh_ctx())
            .expect("numbered code should match");
        assert_eq!(out, "fn main() {\n    println!(\"hi\");\n}");

        let grocery = "1. Buy milk\n2. Walk dog\n3. Sleep";
        assert!(apply_transform(TransformRuleId::LineNumbersStrip, grocery, &zh_ctx()).is_none());
    }

    #[test]
    fn windows_path_posix_converts_drive_paths_only() {
        let input = r#"Open "C:\Users\zongqir\\Documents\测试.md" now"#;
        let out = apply_transform(TransformRuleId::WindowsPathPosix, input, &zh_ctx())
            .expect("windows path should match");
        assert_eq!(out, r#"Open "C:/Users/zongqir/Documents/测试.md" now"#);
        assert!(apply_transform(TransformRuleId::WindowsPathPosix, "/usr/local/bin", &zh_ctx()).is_none());
    }

    #[test]
    fn unwrap_pdf_lines_heals_hyphenation_and_cjk_breaks_without_touching_code() {
        let pdf = "This is a configu-\nration guide.\n\n中文段落被硬\n断行了。";
        let out = apply_transform(TransformRuleId::UnwrapPdfLines, pdf, &zh_ctx())
            .expect("pdf lines should match");
        assert_eq!(out, "This is a configuration guide.\n\n中文段落被硬断行了。");

        let code = "fn a() {\n  let x = (1 + 2);\n  if x > 0 { return; }\n}";
        assert!(apply_transform(TransformRuleId::UnwrapPdfLines, code, &zh_ctx()).is_none());
    }

    #[test]
    fn token_sanitize_cleans_wrapped_secrets_and_rejects_normal_prose() {
        let bearer = "  Bearer eyJhbGciOi\n  JIUzI1NiJ9.abc123  ";
        let out = apply_transform(TransformRuleId::TokenSanitize, bearer, &zh_ctx())
            .expect("wrapped bearer token should match");
        assert_eq!(out, "Bearer eyJhbGciOiJIUzI1NiJ9.abc123");

        let api_key = "sk-proj-abc123\ndef456ghi789jkl012";
        assert_eq!(
            apply_transform(TransformRuleId::TokenSanitize, api_key, &zh_ctx()).as_deref(),
            Some("sk-proj-abc123def456ghi789jkl012")
        );

        let prose = "this is a very normal english sentence with multiple spaces";
        assert!(apply_transform(TransformRuleId::TokenSanitize, prose, &zh_ctx()).is_none());
    }

    #[test]
    fn string_unescape_handles_json_string_and_protects_raw_windows_paths() {
        let escaped_json = r#"{\"user\":\"宗旗\",\"ok\":true}"#;
        let out = apply_transform(TransformRuleId::StringUnescape, escaped_json, &zh_ctx())
            .expect("escaped json should match");
        assert!(out.contains("\"user\": \"宗旗\""));
        assert!(out.contains('\n'));

        let quoted = r#""line1\nline2""#;
        assert_eq!(
            apply_transform(TransformRuleId::StringUnescape, quoted, &zh_ctx()).as_deref(),
            Some("line1\nline2")
        );

        let raw_win = r#"C:\new_folder\test.txt"#;
        assert!(apply_transform(TransformRuleId::StringUnescape, raw_win, &zh_ctx()).is_none());
    }

    #[test]
    fn jwt_decode_extracts_header_payload_and_expiry_meta() {
        // header: {"alg":"HS256","typ":"JWT"}
        // payload: {"sub":"zongqir","iat":1749990000,"exp":1750003600}
        let header_b64 = BASE64_STANDARD
            .encode(r#"{"alg":"HS256","typ":"JWT"}"#)
            .trim_end_matches('=')
            .replace('+', "-")
            .replace('/', "_");
        let payload_b64 = BASE64_STANDARD
            .encode(r#"{"sub":"zongqir","iat":1749990000,"exp":1750003600}"#)
            .trim_end_matches('=')
            .replace('+', "-")
            .replace('/', "_");
        let jwt = format!("{header_b64}.{payload_b64}.signaturePart123");

        let out_zh = apply_transform(TransformRuleId::JwtDecode, &jwt, &zh_ctx())
            .expect("jwt decode should match");
        assert!(out_zh.contains("VALID (剩余约 60分钟)"));
        assert!(out_zh.contains("\"sub\": \"zongqir\""));

        let out_en = apply_transform(TransformRuleId::JwtDecode, &jwt, &en_ctx())
            .expect("jwt decode en should match");
        assert!(out_en.contains("VALID (60m remaining)"));
    }

    #[test]
    fn base64_decode_formats_utf8_and_json_and_rejects_binary() {
        let b64_json = BASE64_STANDARD.encode(r#"{"msg":"你好Qollect","count":3}"#);
        let out = apply_transform(TransformRuleId::Base64Decode, &b64_json, &zh_ctx())
            .expect("base64 json should match");
        assert!(out.contains("\"msg\": \"你好Qollect\""));

        let b64_bin = BASE64_STANDARD.encode([0u8, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14]);
        assert!(apply_transform(TransformRuleId::Base64Decode, &b64_bin, &zh_ctx()).is_none());
    }

    #[test]
    fn url_decode_handles_full_and_partial_invalid_percent_sequences() {
        let full = "https://example.com/?q=%E4%BD%A0%E5%A5%BD%20Rust";
        assert_eq!(
            apply_transform(TransformRuleId::UrlDecode, full, &zh_ctx()).as_deref(),
            Some("https://example.com/?q=你好 Rust")
        );

        let partial = "%FF%E4%B8%AD%E6%96%87%ZZ";
        assert_eq!(
            apply_transform(TransformRuleId::UrlDecode, partial, &zh_ctx()).as_deref(),
            Some("%FF中文%ZZ")
        );
    }

    #[test]
    fn url_query_to_json_parses_typed_values_arrays_and_rejects_shell() {
        let url = "https://api.example.com/search?q=rust&page=2&active=true&tag=a&tag=b#top";
        let out = apply_transform(TransformRuleId::UrlQueryToJson, url, &zh_ctx())
            .expect("query params should match");
        let parsed: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(parsed["q"], "rust");
        assert_eq!(parsed["page"], 2);
        assert_eq!(parsed["active"], true);
        assert_eq!(parsed["tag"], serde_json::json!(["a", "b"]));

        let shell = "export A=1 && export B=2";
        assert!(apply_transform(TransformRuleId::UrlQueryToJson, shell, &zh_ctx()).is_none());
    }

    #[test]
    fn tsv_to_markdown_table_escapes_pipes_and_rejects_tab_indented_code() {
        let tsv = "Name\tRole\tNote\nAlice\tDev\ta|b\nBob\tOps\t";
        let out = apply_transform(TransformRuleId::TsvToMarkdownTable, tsv, &zh_ctx())
            .expect("tsv should match");
        assert_eq!(
            out,
            "| Name | Role | Note |\n| --- | --- | --- |\n| Alice | Dev | a\\|b |\n| Bob | Ops |  |"
        );

        let indented_code = "\tfoo()\n\tbar()";
        assert!(
            apply_transform(TransformRuleId::TsvToMarkdownTable, indented_code, &zh_ctx()).is_none()
        );
    }

    #[test]
    fn js_object_to_json_and_json_pretty_compact_cooperate_cleanly() {
        let js_obj = "{ name: '宗旗', url: 'https://a.com/x:y', items: [1, 2,], }";
        let converted = apply_transform(TransformRuleId::JsObjectToJson, js_obj, &zh_ctx())
            .expect("js object should match");
        let parsed: Value = serde_json::from_str(&converted).unwrap();
        assert_eq!(parsed["name"], "宗旗");
        assert_eq!(parsed["url"], "https://a.com/x:y");

        // Compact JSON triggers JsonPretty, not JsObjectToJson or JsonCompact
        let compact = r#"{"a":1,"b":[2,3]}"#;
        let matched = resolve_matching_transforms(compact, &zh_ctx());
        let ids: Vec<TransformRuleId> = matched.iter().map(|m| m.id).collect();
        assert!(ids.contains(&TransformRuleId::JsonPretty));
        assert!(!ids.contains(&TransformRuleId::JsObjectToJson));
        assert!(!ids.contains(&TransformRuleId::JsonCompact));

        let pretty = apply_transform(TransformRuleId::JsonPretty, compact, &zh_ctx()).unwrap();
        let matched_pretty = resolve_matching_transforms(&pretty, &zh_ctx());
        let pretty_ids: Vec<TransformRuleId> = matched_pretty.iter().map(|m| m.id).collect();
        assert!(!pretty_ids.contains(&TransformRuleId::JsonPretty));
        assert!(pretty_ids.contains(&TransformRuleId::JsonCompact));

        let back = apply_transform(TransformRuleId::JsonCompact, &pretty, &zh_ctx()).unwrap();
        assert_eq!(back, compact);
    }

    #[test]
    fn env_git_hash_and_timestamp_rules_work_accurately() {
        let env_text = "export API_KEY=secret123\n  export PORT=8080\nPLAIN=1";
        assert_eq!(
            apply_transform(TransformRuleId::EnvStripExport, env_text, &zh_ctx()).as_deref(),
            Some("API_KEY=secret123\nPORT=8080\nPLAIN=1")
        );

        let sha = "a50ef491234567890abcdef1234567890abcdef1";
        assert_eq!(
            apply_transform(TransformRuleId::GitShortHash, sha, &zh_ctx()).as_deref(),
            Some("a50ef49")
        );
        assert!(apply_transform(TransformRuleId::GitShortHash, "a50ef49", &zh_ctx()).is_none());

        let ts_sec = "\"1700000000\"";
        let formatted = apply_transform(TransformRuleId::TimestampConvert, ts_sec, &zh_ctx())
            .expect("10-digit timestamp should match");
        assert_eq!(formatted.len(), 19); // YYYY-MM-DD HH:MM:SS

        let ts_ms = "1700000000000";
        assert_eq!(
            apply_transform(TransformRuleId::TimestampConvert, ts_ms, &zh_ctx()).as_deref(),
            Some(formatted.as_str())
        );

        // Out-of-range numeric ID should not match
        assert!(apply_transform(TransformRuleId::TimestampConvert, "123456789012345", &zh_ctx()).is_none());
    }

    #[test]
    fn resolve_matching_transforms_sorts_by_priority_and_respects_length_limit() {
        let input = r#"{"msg":"\u4f60\u597d"}"#;
        let matched = resolve_matching_transforms(input, &zh_ctx());
        assert!(matched.len() >= 2);
        assert_eq!(matched[0].id, TransformRuleId::UnicodeDecode);
        assert_eq!(matched[0].label, "解码 Unicode");
        assert!(matched.iter().any(|m| m.id == TransformRuleId::JsonPretty));

        let huge = "a".repeat(MAX_TRANSFORM_MATCH_LENGTH + 1);
        assert!(resolve_matching_transforms(&huge, &zh_ctx()).is_empty());
    }
}
