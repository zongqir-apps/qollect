use pinyin::{ToPinyin, ToPinyinMulti};
use std::collections::HashSet;

/// Cap per-field text length tokenized for FTS5 indexing so multi-megabyte
/// minified logs/base64 blobs cannot bloat `clipboard_fts` or stall inserts.
const MAX_FTS_INDEX_BYTES: usize = 65_536;

/// Cap per-field Hanzi characters converted to pinyin tokens so giant pasted
/// documents stay sub-millisecond on insert while everyday clips get full pinyin recall.
const MAX_PINYIN_INDEX_CHARS: usize = 2_048;

/// Maximum syllables per sliding full-pinyin prefix window (e.g. `"baoxiaocanfei"`).
const MAX_PINYIN_WINDOW_SYLLABLES: usize = 4;

/// Maximum characters per sliding initials prefix window (e.g. `"wxbxcf"`).
const MAX_INITIALS_WINDOW_CHARS: usize = 8;

/// Maximum contiguous CJK run length for emitting a single whole-run concatenated pinyin token.
const MAX_WHOLE_RUN_PINYIN_CHARS: usize = 16;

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

/// Emit bounded full-pinyin and initial-letter sliding prefix tokens for a contiguous CJK run
/// so FTS5 prefix queries (`"baoxiao"*`, `"bx"*`, `"yinhang"*`, `"yh"*`) match both start and
/// mid-sentence Chinese phrases without full-table LIKE scans.
fn append_cjk_pinyin_tokens(run: &[char], budget_left: &mut usize, tokens: &mut Vec<String>) {
    let take_len = run.len().min(*budget_left);
    if take_len == 0 {
        return;
    }
    *budget_left -= take_len;
    let slice = &run[..take_len];

    let mut primary_syllables: Vec<&'static str> = Vec::with_capacity(slice.len());
    let mut primary_initials: Vec<char> = Vec::with_capacity(slice.len());
    let mut alt_readings: Vec<Option<&'static str>> = Vec::with_capacity(slice.len());

    for &ch in slice {
        let Some(py) = ch.to_pinyin() else {
            continue;
        };
        let plain = py.plain();
        if plain.is_empty() {
            continue;
        }
        let first = plain.as_bytes()[0] as char;
        primary_syllables.push(plain);
        primary_initials.push(first);

        let mut alt: Option<&'static str> = None;
        if let Some(multi) = ch.to_pinyin_multi() {
            for candidate in multi.into_iter().take(3) {
                let c_plain = candidate.plain();
                if !c_plain.is_empty() && c_plain != plain {
                    alt = Some(c_plain);
                    break;
                }
            }
        }
        alt_readings.push(alt);
    }

    let n = primary_syllables.len();
    if n == 0 {
        return;
    }

    let mut seen: HashSet<String> = HashSet::with_capacity(n * 3);
    let mut emit = |tok: String| {
        if !tok.is_empty() && seen.insert(tok.clone()) {
            tokens.push(tok);
        }
    };

    // 1. Whole-run full pinyin for short phrases (e.g. `"rengongzhineng"`, `"zhonghuarenmin"`).
    if n > MAX_PINYIN_WINDOW_SYLLABLES && n <= MAX_WHOLE_RUN_PINYIN_CHARS {
        let joined: String = primary_syllables.iter().copied().collect();
        emit(joined);
    }

    // 2. Per-position sliding full-pinyin prefix window (up to 4 syllables) & initials window (up to 8 chars).
    for start in 0..n {
        let end = (start + MAX_PINYIN_WINDOW_SYLLABLES).min(n);
        let mut joined = String::with_capacity((end - start) * 4);
        for &syl in &primary_syllables[start..end] {
            joined.push_str(syl);
        }
        emit(joined);

        let init_end = (start + MAX_INITIALS_WINDOW_CHARS).min(n);
        if init_end - start >= 2 {
            let initials: String = primary_initials[start..init_end].iter().collect();
            emit(initials);
        }
    }

    // 3. Polyphonic 2-char bigram rescue (e.g. `"银行"` -> `yinhang` / `yh`, `"重庆"` -> `chongqing` / `cq`).
    for i in 0..n.saturating_sub(1) {
        let a0 = primary_syllables[i];
        let b0 = primary_syllables[i + 1];
        let a_alt = alt_readings[i];
        let b_alt = alt_readings[i + 1];
        if a_alt.is_none() && b_alt.is_none() {
            continue;
        }
        let pairs = [
            a_alt.map(|a| (a, b0)),
            b_alt.map(|b| (a0, b)),
            a_alt.zip(b_alt),
        ];
        for (a, b) in pairs.into_iter().flatten() {
            let mut full = String::with_capacity(a.len() + b.len());
            full.push_str(a);
            full.push_str(b);
            emit(full);

            let mut init = String::with_capacity(2);
            init.push(a.as_bytes()[0] as char);
            init.push(b.as_bytes()[0] as char);
            emit(init);
        }
    }
}

/// Zero-dependency run-based tokenizer for SQLite FTS5 indexing (plus static pinyin lookup):
/// - Contiguous CJK runs: adjacent 2-char bigrams, individual unigrams, and bounded full-pinyin/initials prefix windows.
/// - Contiguous ASCII identifier/number runs: original token + camelCase/snake_case sub-tokens.
/// - Other Unicode alphabetic runs (Kana, Hangul, Cyrillic, accented Latin): lowercased run.
pub fn tokenize(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let bounded = truncate_for_fts(text);
    let mut tokens = Vec::new();
    let mut pinyin_budget = MAX_PINYIN_INDEX_CHARS;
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
            for &c in &run {
                tokens.push(c.to_string());
            }
            append_cjk_pinyin_tokens(&run, &mut pinyin_budget, &mut tokens);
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

    #[test]
    fn emits_cjk_full_pinyin_initials_and_polyphonic_bigrams() {
        let out = tokenize("我今天去报销餐费 微信");
        let parts: Vec<&str> = out.split_whitespace().collect();
        // Mid-sentence full-pinyin prefix window covers `"baoxiao"*`
        assert!(
            parts.iter().any(|p| p.starts_with("baoxiao")),
            "expected baoxiao prefix token in: {out}"
        );
        // Mid-sentence initials window covers `"bx"*` and `"bxcf"*`
        assert!(
            parts.iter().any(|p| p.starts_with("bxcf")),
            "expected bxcf initials token in: {out}"
        );
        // Short phrase full pinyin + initials
        assert!(parts.contains(&"weixin"), "expected weixin in: {out}");
        assert!(parts.contains(&"wx"), "expected wx in: {out}");

        // Polyphonic 2-char bigram rescue (`银行` -> `yinhang` / `yh`)
        let bank = tokenize("招商银行卡");
        let bank_parts: Vec<&str> = bank.split_whitespace().collect();
        assert!(
            bank_parts.iter().any(|p| p.starts_with("yinhang")),
            "expected yinhang polyphonic token in: {bank}"
        );
        assert!(
            bank_parts.iter().any(|p| p.starts_with("yh")),
            "expected yh polyphonic initials in: {bank}"
        );
    }
}
