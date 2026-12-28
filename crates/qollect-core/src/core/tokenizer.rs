/// Cap per-field text length tokenized for FTS5 indexing so multi-megabyte
/// minified logs/base64 blobs cannot bloat `clipboard_fts` or stall inserts.
const MAX_FTS_INDEX_BYTES: usize = 65_536;

fn truncate_for_fts(text: &str) -> &str {
    if text.len() <= MAX_FTS_INDEX_BYTES {
        return text;
    }
    let mut end = MAX_FTS_INDEX_BYTES;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn is_cjk(c: char) -> bool {
    matches!(
        c,
        '\u{4E00}'..='\u{9FFF}'
            | '\u{3400}'..='\u{4DBF}'
            | '\u{F900}'..='\u{FAFF}'
    )
}

fn is_ascii_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn split_camel_case_tokens(word: &str) -> Vec<String> {
    if !word.is_ascii() || word.len() < 2 {
        return Vec::new();
    }
    let bytes = word.as_bytes();
    let mut parts: Vec<String> = Vec::new();
    let mut start = 0usize;

    let push_part = |parts: &mut Vec<String>, slice: &str| {
        if !slice.is_empty() {
            let lower = slice.to_ascii_lowercase();
            if !parts.contains(&lower) {
                parts.push(lower);
            }
        }
    };

    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'_' {
            push_part(&mut parts, &word[start..i]);
            start = i + 1;
            i += 1;
            continue;
        }
        if i > start {
            let prev = bytes[i - 1];
            let curr = bytes[i];
            let next = bytes.get(i + 1).copied();
            let boundary = (prev.is_ascii_lowercase() && curr.is_ascii_uppercase())
                || (prev.is_ascii_digit() && curr.is_ascii_uppercase())
                || (prev.is_ascii_uppercase()
                    && curr.is_ascii_uppercase()
                    && next.is_some_and(|n| n.is_ascii_lowercase()));
            if boundary {
                push_part(&mut parts, &word[start..i]);
                start = i;
            }
        }
        i += 1;
    }
    if start < bytes.len() {
        push_part(&mut parts, &word[start..]);
    }
    parts
}

fn push_unique_token(out: &mut Vec<String>, token: String) {
    if !token.is_empty() && !out.contains(&token) {
        out.push(token);
    }
}

/// Zero-dependency run-based tokenizer for SQLite FTS5 indexing (0 MB dictionary RAM):
/// - Contiguous CJK runs: adjacent 2-char bigrams + individual unigrams.
/// - Contiguous ASCII identifier/number runs: original token + camelCase/snake_case sub-tokens.
/// - Other Unicode alphabetic runs (Kana, Hangul, Cyrillic, accented Latin): lowercased run.
pub fn tokenize(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let bounded = truncate_for_fts(text);
    let mut tokens = Vec::new();
    let mut chars = bounded.chars().peekable();

    while let Some(&ch) = chars.peek() {
        if is_cjk(ch) {
            let mut run = Vec::new();
            while let Some(&c) = chars.peek() {
                if is_cjk(c) {
                    run.push(c);
                    chars.next();
                } else {
                    break;
                }
            }
            for pair in run.windows(2) {
                let mut bg = String::with_capacity(pair[0].len_utf8() + pair[1].len_utf8());
                bg.push(pair[0]);
                bg.push(pair[1]);
                tokens.push(bg);
            }
            for c in run {
                tokens.push(c.to_string());
            }
        } else if is_ascii_ident_char(ch) {
            let mut word = String::new();
            while let Some(&c) = chars.peek() {
                if is_ascii_ident_char(c) {
                    word.push(c);
                    chars.next();
                } else {
                    break;
                }
            }
            if word.bytes().any(|b| b.is_ascii_alphanumeric()) {
                tokens.push(word.clone());
                for sub in split_camel_case_tokens(&word) {
                    if !sub.eq_ignore_ascii_case(&word) {
                        tokens.push(sub);
                    }
                }
            }
        } else if ch.is_alphabetic() {
            let mut word = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_alphabetic() && !is_cjk(c) && !is_ascii_ident_char(c) {
                    word.push(c);
                    chars.next();
                } else {
                    break;
                }
            }
            if !word.is_empty() {
                tokens.push(word.to_lowercase());
            }
        } else {
            chars.next();
        }
    }

    tokens.join(" ")
}

/// Zero-dependency query tokenizer matching `tokenize()` symmetrically so FTS5 directly recalls
/// multi-char CJK words via bigrams and camelCase/snake_case slices without full-table LIKE scans.
pub fn tokenize_for_query(query: &str) -> String {
    if query.is_empty() {
        return String::new();
    }
    let mut terms: Vec<String> = Vec::new();
    let mut chars = query.chars().peekable();

    while let Some(&ch) = chars.peek() {
        if is_cjk(ch) {
            let mut run = Vec::new();
            while let Some(&c) = chars.peek() {
                if is_cjk(c) {
                    run.push(c);
                    chars.next();
                } else {
                    break;
                }
            }
            if run.len() == 1 {
                let term = format!("\"{}\"*", run[0]);
                push_unique_token(&mut terms, term);
            } else {
                for pair in run.windows(2) {
                    let mut bg = String::with_capacity(pair[0].len_utf8() + pair[1].len_utf8());
                    bg.push(pair[0]);
                    bg.push(pair[1]);
                    push_unique_token(&mut terms, format!("\"{bg}\""));
                }
            }
        } else if is_ascii_ident_char(ch) {
            let mut word = String::new();
            while let Some(&c) = chars.peek() {
                if is_ascii_ident_char(c) {
                    word.push(c);
                    chars.next();
                } else {
                    break;
                }
            }
            if !word.bytes().any(|b| b.is_ascii_alphanumeric()) {
                continue;
            }
            let subs = split_camel_case_tokens(&word);
            if subs.len() > 1 {
                for sub in subs {
                    if sub.bytes().any(|b| b.is_ascii_alphanumeric()) {
                        push_unique_token(&mut terms, format!("\"{sub}\"*"));
                    }
                }
            } else {
                let clean = word.replace('"', "\"\"");
                push_unique_token(&mut terms, format!("\"{clean}\"*"));
            }
        } else if ch.is_alphabetic() {
            let mut word = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_alphabetic() && !is_cjk(c) && !is_ascii_ident_char(c) {
                    word.push(c);
                    chars.next();
                } else {
                    break;
                }
            }
            if !word.is_empty() {
                let clean = word.to_lowercase().replace('"', "\"\"");
                push_unique_token(&mut terms, format!("\"{clean}\"*"));
            }
        } else {
            chars.next();
        }
    }

    if terms.is_empty() {
        String::new()
    } else {
        terms.join(" AND ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_standalone_punctuation_tokens_for_fts_queries() {
        let q = tokenize_for_query("foo-bar v0.7.15");
        assert!(!q.contains("\"-\"*"));
        assert!(!q.contains("\".\"*"));
        assert!(q.contains("\"foo\"*"));
        assert!(q.contains("\"bar\"*"));

        let cpp = tokenize_for_query("C++");
        assert!(!cpp.contains("\"+\"*"));
        assert_eq!(cpp, "\"C\"*");

        let plus = tokenize_for_query("alpha + beta / gamma");
        assert!(!plus.contains("\"+\"*"));
        assert!(!plus.contains("\"/\"*"));
        assert!(plus.contains("\"alpha\"*"));
        assert!(plus.contains("\"beta\"*"));
        assert!(plus.contains("\"gamma\"*"));

        assert_eq!(tokenize_for_query("--->"), "");
    }

    #[test]
    fn truncates_oversized_multibyte_text_safely_on_utf8_boundary() {
        let huge = "剪贴板测试内容".repeat(5000); // > 100 KB of 3-byte UTF-8 chars
        assert!(huge.len() > MAX_FTS_INDEX_BYTES);
        let sliced = truncate_for_fts(&huge);
        assert!(sliced.len() <= MAX_FTS_INDEX_BYTES);
        assert!(sliced.is_char_boundary(sliced.len()));
        assert!(!tokenize(&huge).is_empty());
    }

    #[test]
    fn emits_cjk_bigrams_and_unigrams_for_index_and_symmetric_query_bigrams() {
        let out = tokenize("人工智能");
        let parts: Vec<&str> = out.split_whitespace().collect();
        assert!(parts.contains(&"人工"));
        assert!(parts.contains(&"工智"));
        assert!(parts.contains(&"智能"));
        assert!(parts.contains(&"人"));
        assert!(parts.contains(&"工"));
        assert!(parts.contains(&"智"));
        assert!(parts.contains(&"能"));

        assert_eq!(
            tokenize_for_query("人工智能"),
            "\"人工\" AND \"工智\" AND \"智能\""
        );
        assert_eq!(tokenize_for_query("剪"), "\"剪\"*");
        assert_eq!(tokenize_for_query("工智"), "\"工智\"");
    }

    #[test]
    fn splits_ascii_camel_case_and_snake_case_symmetrically() {
        let out = tokenize("getAuthToken HTTPSConnection parse_json_data");
        let parts: Vec<&str> = out.split_whitespace().collect();
        assert!(parts.contains(&"getAuthToken"));
        assert!(parts.contains(&"get"));
        assert!(parts.contains(&"auth"));
        assert!(parts.contains(&"token"));
        assert!(parts.contains(&"HTTPSConnection"));
        assert!(parts.contains(&"https"));
        assert!(parts.contains(&"connection"));
        assert!(parts.contains(&"parse_json_data"));
        assert!(parts.contains(&"parse"));
        assert!(parts.contains(&"json"));
        assert!(parts.contains(&"data"));

        assert_eq!(tokenize_for_query("AuthToken"), "\"auth\"* AND \"token\"*");
        assert_eq!(tokenize_for_query("foo_bar"), "\"foo\"* AND \"bar\"*");
    }
}
