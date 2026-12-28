use jieba_rs::Jieba;
use parking_lot::RwLock;

static JIEBA: RwLock<Option<Jieba>> = RwLock::new(None);

/// Cap per-field text length sent to Jieba for FTS5 indexing so multi-megabyte
/// minified logs/base64 blobs cannot bloat `clipboard_fts` or stall inserts.
const MAX_FTS_INDEX_BYTES: usize = 65_536;

fn with_jieba<R>(f: impl FnOnce(&Jieba) -> R) -> R {
    {
        let guard = JIEBA.read();
        if let Some(ref jieba) = *guard {
            return f(jieba);
        }
    }
    let mut write_guard = JIEBA.write();
    let jieba = write_guard.get_or_insert_with(Jieba::new);
    f(jieba)
}

/// Pre-warm the global Jieba dictionary on demand.
#[allow(dead_code)]
pub fn prewarm() {
    with_jieba(|_| {});
}

/// Drop the loaded Jieba dictionary (~20-25 MB heap) when the app enters idle tray sleep.
/// Returns `true` if a loaded dictionary was actually released.
/// Subsequent search or indexing calls transparently re-initialize it on demand.
pub fn release_memory() -> bool {
    let mut write_guard = JIEBA.write();
    write_guard.take().is_some()
}

/// Returns whether the Jieba dictionary is currently resident in memory.
pub fn is_loaded() -> bool {
    JIEBA.read().is_some()
}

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

/// Tokenize text for FTS5 indexing: segment with jieba, join with spaces.
/// - For multi-char CJK words, emit whole word + adjacent CJK bigrams + individual characters
///   so both single-char and 2-char subword queries match directly via FTS5.
/// - For ASCII camelCase / snake_case identifiers (e.g. `getAuthToken`), also emit lowercase
///   sub-tokens (`get`, `auth`, `token`) while preserving the original identifier.
pub fn tokenize(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let bounded = truncate_for_fts(text);
    with_jieba(|jieba| {
        let words = jieba.cut(bounded, true);
        let mut tokens = Vec::new();
        for w in words {
            let w = w.trim();
            if w.is_empty() {
                continue;
            }
            tokens.push(w.to_string());
            let chars: Vec<char> = w.chars().collect();
            if chars.len() > 1 && chars.iter().any(|c| is_cjk(*c)) {
                // Adjacent CJK bigrams for subword recall (skip duplicating 2-char whole words)
                for pair in chars.windows(2) {
                    if is_cjk(pair[0]) && is_cjk(pair[1]) {
                        let mut bigram = String::with_capacity(pair[0].len_utf8() + pair[1].len_utf8());
                        bigram.push(pair[0]);
                        bigram.push(pair[1]);
                        if bigram != w {
                            tokens.push(bigram);
                        }
                    }
                }
                // Individual characters for single-char recall
                for ch in &chars {
                    tokens.push(ch.to_string());
                }
            } else {
                for sub in split_camel_case_tokens(w) {
                    tokens.push(sub);
                }
            }
        }
        tokens.join(" ")
    })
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
            if !lower.eq_ignore_ascii_case(word) && !parts.contains(&lower) {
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

fn is_cjk(c: char) -> bool {
    matches!(c,
        '\u{4E00}'..='\u{9FFF}'
        | '\u{3400}'..='\u{4DBF}'
        | '\u{F900}'..='\u{FAFF}'
    )
}

/// Tokenize a search query into an FTS5 MATCH expression.
/// Each token uses prefix matching ("token"*) so that a single character
/// like "拖" can match longer words like "拖曳" or "拖拽".
/// Pure-punctuation tokens (e.g. `-`, `+`, `.`, `/`) are stripped because SQLite
/// FTS5 `unicode61` does not index standalone punctuation; keeping them caused
/// queries like `C++`, `foo-bar`, `v0.7.15`, or URLs to return 0 rows.
pub fn tokenize_for_query(query: &str) -> String {
    if query.is_empty() {
        return String::new();
    }
    with_jieba(|jieba| {
        let words = jieba.cut(query, true);
        let tokens: Vec<String> = words
            .into_iter()
            .map(str::trim)
            // Require characters indexed by SQLite FTS5 unicode61 (letters or ASCII digits),
            // excluding Unicode Other_Number symbols like ①/²/½ which unicode61 treats as separators.
            .filter(|w| !w.is_empty() && w.chars().any(|c| c.is_alphabetic() || c.is_ascii_digit()))
            .map(|w| format!("\"{}\"*", w.replace('"', "\"\"")))
            .collect();
        if tokens.is_empty() {
            return String::new();
        }
        tokens.join(" AND ")
    })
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
        assert!(!cpp.is_empty());
        assert!(cpp.contains('C'));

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
    fn release_memory_drops_dictionary_and_rebuilds_on_demand() {
        prewarm();
        assert!(is_loaded());
        assert!(release_memory());
        let rebuilt = tokenize_for_query("剪贴板测试");
        assert!(is_loaded());
        assert!(!rebuilt.is_empty());
    }

    #[test]
    fn emits_cjk_bigrams_and_preserves_whole_word_and_unigrams() {
        let out = tokenize("人工智能");
        let parts: Vec<&str> = out.split_whitespace().collect();
        assert!(parts.contains(&"人工智能"));
        assert!(parts.contains(&"人工"));
        assert!(parts.contains(&"工智"));
        assert!(parts.contains(&"智能"));
        assert!(parts.contains(&"人"));
        assert!(parts.contains(&"工"));
        assert!(parts.contains(&"智"));
        assert!(parts.contains(&"能"));
    }

    #[test]
    fn splits_ascii_camel_case_and_acronyms_while_preserving_original() {
        let out = tokenize("getAuthToken HTTPSConnection parseJSONData");
        let parts: Vec<&str> = out.split_whitespace().collect();
        assert!(parts.contains(&"getAuthToken"));
        assert!(parts.contains(&"get"));
        assert!(parts.contains(&"auth"));
        assert!(parts.contains(&"token"));
        assert!(parts.contains(&"HTTPSConnection"));
        assert!(parts.contains(&"https"));
        assert!(parts.contains(&"connection"));
        assert!(parts.contains(&"parseJSONData"));
        assert!(parts.contains(&"parse"));
        assert!(parts.contains(&"json"));
        assert!(parts.contains(&"data"));
    }
}
