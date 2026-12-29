use crate::core::content_policy;
use crate::core::models::ClipboardItem;

const LOCAL_CODE_DETECT_MIN_CHARS: usize = 12;
const LOCAL_CODE_DETECT_MAX_CHARS: usize = 20_000;

/// Populate `item.code_language` locally for text items that do not already carry a language.
pub fn populate_local_code_language(item: &mut ClipboardItem) {
    if item.type_ != "text" || item.code_language.is_some() {
        return;
    }
    let Some(content) = item.content.as_deref() else {
        return;
    };
    item.code_language = detect_local_code_language(content);
}

/// Fast local heuristic code language detection without external models or blocking I/O.
/// Intentionally scoped to 4 high-precision formats (`json`, `sql`, `bash`, `html`) to avoid
/// false positives on prose and notes.
pub fn detect_local_code_language(content: &str) -> Option<String> {
    let trimmed = content.trim();
    if trimmed.len() < LOCAL_CODE_DETECT_MIN_CHARS || trimmed.len() > LOCAL_CODE_DETECT_MAX_CHARS {
        return None;
    }

    let ascii_bytes = trimmed.as_bytes().iter().filter(|b| b.is_ascii()).count();
    if ascii_bytes == 0 {
        return None;
    }
    let non_ascii_ratio = 1.0f32 - (ascii_bytes as f32 / trimmed.len() as f32);
    if non_ascii_ratio > 0.35 {
        return None;
    }

    if !content_policy::looks_like_code_fast(trimmed) {
        return None;
    }

    if (trimmed.starts_with('{') || trimmed.starts_with('['))
        && serde_json::from_str::<serde_json::Value>(trimmed)
            .is_ok_and(|v| v.is_object() || v.is_array())
    {
        return Some("json".to_string());
    }

    let lower = trimmed.to_ascii_lowercase();
    let upper = trimmed.to_ascii_uppercase();

    if (upper.contains("SELECT ") && upper.contains(" FROM "))
        || upper.contains("INSERT INTO ")
        || (upper.contains("UPDATE ") && upper.contains(" SET "))
        || upper.contains("DELETE FROM ")
        || upper.contains("CREATE TABLE ")
        || upper.contains("ALTER TABLE ")
        || (upper.contains("WITH ") && upper.contains(" AS ("))
    {
        return Some("sql".to_string());
    }

    if lower.contains("#!/bin/bash")
        || lower.contains("#!/bin/sh")
        || lower.contains("#!/usr/bin/env bash")
        || lower.contains("#!/usr/bin/env sh")
        || lower.contains("#!/usr/bin/env zsh")
        || ((lower.contains("echo ") || lower.contains("export ") || lower.contains("curl "))
            && (lower.contains("$(")
                || lower.contains(" | ")
                || lower.contains("fi\n")
                || lower.ends_with("\nfi")
                || lower.contains("done")))
    {
        return Some("bash".to_string());
    }

    if lower.contains("<?xml")
        || lower.contains("<!doctype html")
        || lower.contains("<html")
        || (lower.contains("</") && lower.contains('>') && lower.contains('<'))
    {
        return Some("html".to_string());
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_four_high_precision_formats_and_ignores_prose_and_other_languages() {
        assert_eq!(
            detect_local_code_language(r#"{"name":"qollect","version":1}"#).as_deref(),
            Some("json")
        );
        assert_eq!(
            detect_local_code_language("SELECT id, content FROM clipboard_items WHERE is_deleted = 0;")
                .as_deref(),
            Some("sql")
        );
        assert_eq!(
            detect_local_code_language("UPDATE users SET name = 'bob' WHERE id = 1;").as_deref(),
            Some("sql")
        );
        assert_eq!(
            detect_local_code_language("#!/usr/bin/env bash\necho $(date)").as_deref(),
            Some("bash")
        );
        assert_eq!(
            detect_local_code_language("<div class=\"card\"><span>ok</span></div>").as_deref(),
            Some("html")
        );
        assert_eq!(
            detect_local_code_language("Please UPDATE your profile settings soon."),
            None
        );
        assert_eq!(
            detect_local_code_language("pub fn greet() {\n    let x = 1;\n    println!(\"{}\", x);\n}"),
            None
        );
        assert_eq!(
            detect_local_code_language("const sum = (a, b) => a + b;"),
            None
        );
        assert_eq!(
            detect_local_code_language("title: notes\nowner: alice\nstatus: draft"),
            None
        );
        assert_eq!(
            detect_local_code_language("今天天气不错，下午三点开会讨论需求。"),
            None
        );
    }
}
