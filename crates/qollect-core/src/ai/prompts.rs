use serde::Deserialize;
use std::collections::HashSet;
use std::sync::LazyLock;

// System prompts configuration (embedded in EXE)
const SYSTEM_PROMPTS_JSON: &str = include_str!("../../prompts/ai_tag_generation.json");
const MAX_AI_TAGS: usize = 20;

#[derive(Debug, Deserialize)]
struct SystemPrompts {
    #[serde(rename = "zh-CN")]
    zh_cn: PromptConfig,
    #[serde(rename = "en-US")]
    en_us: PromptConfig,
}

#[derive(Debug, Deserialize)]
struct PromptConfig {
    system_prompt: String,
}

// Lazy load system prompts
static SYSTEM_PROMPTS: LazyLock<SystemPrompts> = LazyLock::new(|| {
    serde_json::from_str(SYSTEM_PROMPTS_JSON).unwrap_or_else(|err| {
        eprintln!("[qollect-core] failed to parse embedded system prompts JSON: {err}");
        SystemPrompts {
            zh_cn: PromptConfig {
                system_prompt: String::new(),
            },
            en_us: PromptConfig {
                system_prompt: String::new(),
            },
        }
    })
});

/// Get system prompt (by language)
pub fn get_system_prompt(language: &str) -> &'static str {
    match language {
        "zh-CN" | "zh" => &SYSTEM_PROMPTS.zh_cn.system_prompt,
        "en-US" | "en" => &SYSTEM_PROMPTS.en_us.system_prompt,
        _ => &SYSTEM_PROMPTS.zh_cn.system_prompt, // Default to Chinese
    }
}

fn is_placeholder_ai_token(value: &str) -> bool {
    let lower = value.trim().to_ascii_lowercase();
    matches!(lower.as_str(), "" | "none" | "null" | "n/a" | "na" | "无")
}

pub(super) fn parse_ai_tag_output(
    raw_text: &str,
) -> (Vec<String>, Option<String>, Option<String>, Vec<String>) {
    let normalized_lines: Vec<&str> = raw_text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("```"))
        .collect();

    let mut code_language: Option<String> = None;
    let mut ai_title: Option<String> = None;
    let mut ai_queries: Vec<String> = Vec::new();
    let mut tag_lines: Vec<String> = Vec::new();
    let mut fallback_lines: Vec<String> = Vec::new();
    let mut saw_structured_field = false;
    let mut expecting_tags_continuation = false;

    for line in normalized_lines {
        if let Some(lang_val) = strip_prefixed_value(line, "LANG") {
            saw_structured_field = true;
            expecting_tags_continuation = false;
            if code_language.is_none() {
                code_language = normalize_optional_text(Some(lang_val))
                    .map(|lang| lang.to_lowercase())
                    .filter(|lang| !matches!(lang.as_str(), "plaintext" | "plain" | "text" | "txt"));
            }
            continue;
        }
        if let Some(title_val) = strip_prefixed_value(line, "TITLE") {
            saw_structured_field = true;
            expecting_tags_continuation = false;
            if ai_title.is_none() {
                ai_title = normalize_optional_text(Some(title_val));
            }
            continue;
        }

        if let Some(queries_part) = strip_prefixed_value(line, "QUERIES") {
            saw_structured_field = true;
            expecting_tags_continuation = false;
            let clean = queries_part.trim();
            if !is_placeholder_ai_token(clean) {
                ai_queries = clean
                    .split(&['|', ';', '；', '\n'][..])
                    .map(|s| {
                        s.trim()
                            .trim_matches(|c| matches!(c, '"' | '\'' | '`' | '*' | '-'))
                            .to_string()
                    })
                    .filter(|s| !is_placeholder_ai_token(s))
                    .collect();
            }
            continue;
        }

        if let Some(tags_part) = strip_prefixed_value(line, "TAGS") {
            saw_structured_field = true;
            let clean = tags_part.trim();
            if clean.is_empty() {
                expecting_tags_continuation = true;
            } else {
                expecting_tags_continuation = false;
                if !is_placeholder_ai_token(clean) {
                    tag_lines.push(clean.to_string());
                }
            }
            continue;
        }

        if expecting_tags_continuation {
            // Stay in continuation mode for multi-line bullet lists (`TAGS:\n- rust\n- tauri`)
            // until another recognized header is encountered; exit after a plain non-bullet line.
            let is_bullet_line =
                line.starts_with("- ") || line.starts_with("* ") || line.starts_with("• ");
            if !is_bullet_line {
                expecting_tags_continuation = false;
            }
            if !is_placeholder_ai_token(line) {
                tag_lines.push(line.to_string());
            }
            continue;
        }

        if !saw_structured_field {
            fallback_lines.push(line.to_string());
        }
    }

    if !saw_structured_field {
        tag_lines = fallback_lines;
    }

    let tags_text: String = tag_lines.join("\n");
    let mut seen = HashSet::new();
    let tags: Vec<String> = tags_text
        .split(&[',', '\u{ff0c}', '\n'][..])
        .map(|s| {
            s.trim()
                .trim_matches(|c| matches!(c, '"' | '\'' | '`' | '*' | '-'))
                .to_string()
        })
        .filter(|s| {
            !is_placeholder_ai_token(s)
                && strip_prefixed_value(s, "LANG").is_none()
                && strip_prefixed_value(s, "TITLE").is_none()
                && strip_prefixed_value(s, "QUERIES").is_none()
                && strip_prefixed_value(s, "TAGS").is_none()
        })
        .filter(|s| seen.insert(s.to_lowercase()))
        .take(MAX_AI_TAGS)
        .collect();

    (tags, code_language, ai_title, ai_queries)
}

fn strip_prefixed_value<'a>(value: &'a str, key: &str) -> Option<&'a str> {
    let key = key.trim_end_matches(':');
    // Strip common markdown list/heading prefixes (`- `, `* `, `• `, `**`)
    let mut s = value.trim();
    loop {
        if let Some(rest) = s
            .strip_prefix("- ")
            .or_else(|| s.strip_prefix("* "))
            .or_else(|| s.strip_prefix("• "))
        {
            s = rest.trim_start();
            continue;
        }
        if let Some(rest) = s.strip_prefix("**") {
            s = rest.trim_start();
            continue;
        }
        break;
    }

    let s_bytes = s.as_bytes();
    let key_bytes = key.as_bytes();
    if s_bytes.len() < key_bytes.len()
        || !s_bytes[..key_bytes.len()].eq_ignore_ascii_case(key_bytes)
    {
        return None;
    }

    let mut rest = &s[key_bytes.len()..];
    // Allow optional closing bold markers before the colon (e.g. `**TITLE**: foo` or `**TITLE:** foo`)
    rest = rest.trim_start();
    if let Some(after_bold) = rest.strip_prefix("**") {
        rest = after_bold.trim_start();
    }
    let rest = rest
        .strip_prefix(':')
        .or_else(|| rest.strip_prefix('：'))?;
    let mut cleaned = rest.trim();
    if let Some(after_bold) = cleaned.strip_prefix("**") {
        cleaned = after_bold.trim();
    }
    if let Some(before_bold) = cleaned.strip_suffix("**") {
        cleaned = before_bold.trim();
    }
    Some(cleaned)
}

fn normalize_optional_text(value: Option<&str>) -> Option<String> {
    let normalized = value
        .unwrap_or("")
        .trim()
        .trim_matches(|c| matches!(c, '"' | '\'' | '`'));
    if is_placeholder_ai_token(normalized) {
        None
    } else {
        Some(normalized.to_string())
    }
}
