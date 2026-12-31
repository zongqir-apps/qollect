use serde::{Deserialize, Serialize};
use url::Url;

use super::truncate_chars_safe;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum QuickEntityKind {
    VerificationCode,
    MeetingId,
    Url,
    Email,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickEntity {
    pub kind: QuickEntityKind,
    pub label: String,
    pub value: String,
}

/// Extract 1-click actionable sub-entities (OTP verification codes, meeting IDs, URLs, emails)
/// from multi-line chat/notification text, bounded to the first 4 KB for O(1) UI responsiveness.
pub fn extract_quick_entities(text: &str) -> Vec<QuickEntity> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let (bounded, _) = truncate_chars_safe(trimmed, 2_000);
    let mut entities: Vec<QuickEntity> = Vec::new();

    let mut push_unique = |kind: QuickEntityKind, label: String, value: String| {
        if entities.len() >= 6 {
            return;
        }
        if !entities.iter().any(|e| e.value == value) {
            entities.push(QuickEntity { kind, label, value });
        }
    };

    let lower = bounded.to_lowercase();
    let has_otp_word = |needle: &str| {
        lower.match_indices(needle).any(|(idx, _)| {
            let before_ok = lower[..idx]
                .chars()
                .next_back()
                .is_none_or(|c| !c.is_ascii_alphanumeric());
            let after_ok = lower[idx + needle.len()..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_ascii_alphanumeric());
            before_ok && after_ok
        })
    };
    let has_otp_context = crate::i18n::patterns::OTP_CONTEXT_KEYWORDS_CJK
        .iter()
        .any(|kw| lower.contains(kw))
        || [
            "verification code",
            "verify code",
            "auth code",
            "login code",
            "security code",
            "passcode",
            "one-time",
        ]
        .iter()
        .any(|kw| lower.contains(kw))
        || has_otp_word("otp");
    let has_meeting_context = crate::i18n::patterns::MEETING_CONTEXT_KEYWORDS_CJK
        .iter()
        .any(|kw| lower.contains(kw))
        || ["meeting id", "meeting:", "zoom"]
            .iter()
            .any(|kw| lower.contains(kw));

    // Prioritize highest-value single-click entities first so history rows (`take(1)`)
    // never hide an OTP verification code or meeting ID behind a trailing URL or email.
    if has_otp_context {
        for code in find_digit_runs(&bounded, 4, 8) {
            if code.len() == 4 {
                if let Ok(num) = code.parse::<u16>() {
                    if (2020..=2035).contains(&num) {
                        continue;
                    }
                }
            }
            push_unique(QuickEntityKind::VerificationCode, code.clone(), code);
            break;
        }
    }

    if has_meeting_context {
        for line in bounded.lines() {
            if let Some((display, digits)) = find_grouped_meeting_id(line) {
                push_unique(QuickEntityKind::MeetingId, display, digits);
            }
        }
    }

    let is_entity_delim = |c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '"' | '\'' | '(' | ')' | '[' | ']' | '<' | '>' | '{' | '}'
                    | '，' | '。' | '；' | '！' | '？' | '：' | '、'
                    | '（' | '）' | '【' | '】' | '《' | '》' | '“' | '”' | '‘' | '’'
                    | ',' | ';'
            )
    };
    fn trim_url_tail(s: &str) -> &str {
        s.trim_end_matches(|c: char| matches!(c, '.' | '!' | '?' | ':' | '/' | '-'))
    }
    for raw_seg in bounded.split(is_entity_delim) {
        let seg = raw_seg.trim();
        if seg.is_empty() {
            continue;
        }
        if let Some(pos) = seg.find("https://").or_else(|| seg.find("http://")) {
            let token = trim_url_tail(&seg[pos..]);
            if let Ok(parsed) = Url::parse(token) {
                let host = parsed.host_str().unwrap_or("URL");
                push_unique(
                    QuickEntityKind::Url,
                    host.strip_prefix("www.").unwrap_or(host).to_string(),
                    token.to_string(),
                );
            }
            continue;
        }
        if seg.contains('@') {
            for sub in seg.split(|c: char| !c.is_ascii()) {
                let token = sub.trim_matches(|c: char| matches!(c, '.' | '!' | '?' | ':'));
                if token.contains('@') && !token.starts_with('@') && !token.ends_with('@') {
                    let parts: Vec<&str> = token.split('@').collect();
                    if parts.len() == 2
                        && !parts[0].is_empty()
                        && parts[1].contains('.')
                        && parts[0]
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"._%+-".contains(&b))
                        && parts[1]
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
                    {
                        push_unique(QuickEntityKind::Email, token.to_string(), token.to_string());
                    }
                }
            }
        }
    }

    entities
}

fn find_grouped_meeting_id(line: &str) -> Option<(String, String)> {
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let start = i;
            let mut digits = String::new();
            let mut raw_span = String::new();
            let mut sep_count = 0usize;
            while i < chars.len() {
                let c = chars[i];
                if c.is_ascii_digit() {
                    digits.push(c);
                    raw_span.push(c);
                    i += 1;
                } else if (c == ' ' || c == '-')
                    && i + 1 < chars.len()
                    && chars[i + 1].is_ascii_digit()
                {
                    sep_count += 1;
                    raw_span.push(c);
                    i += 1;
                } else {
                    break;
                }
            }
            if (9..=11).contains(&digits.len()) && sep_count <= 3 {
                let prev_digit = start > 0 && chars[start - 1].is_ascii_digit();
                if !prev_digit {
                    return Some((raw_span.trim().to_string(), digits));
                }
            }
        } else {
            i += 1;
        }
    }
    None
}

/// Split `text` into `(slice, is_hit)` spans highlighting non-overlapping case-insensitive
/// matches of search terms in `raw_query` while skipping `#tag` / `source:` / `type:` filter tokens.
/// Safe across UTF-8 multi-byte boundaries (CJK, Emoji, non-ASCII case folding).
pub fn split_search_highlight_spans<'a>(text: &'a str, raw_query: &str) -> Vec<(&'a str, bool)> {
    if text.is_empty() || raw_query.trim().is_empty() {
        return vec![(text, false)];
    }
    let src_prefix_cjk = crate::i18n::patterns::FILTER_PREFIX_SOURCE_CJK;
    let type_prefix_cjk = crate::i18n::patterns::FILTER_PREFIX_TYPE_CJK;
    let terms: Vec<Vec<char>> = raw_query
        .split_whitespace()
        .filter(|tok| {
            !tok.is_empty()
                && !tok.starts_with('#')
                && !tok.to_ascii_lowercase().starts_with("source:")
                && !tok.to_ascii_lowercase().starts_with("type:")
                && !tok.starts_with(src_prefix_cjk)
                && !tok.starts_with(type_prefix_cjk)
        })
        .map(|tok| tok.chars().flat_map(char::to_lowercase).collect::<Vec<_>>())
        .filter(|chars| !chars.is_empty())
        .collect();
    if terms.is_empty() {
        return vec![(text, false)];
    }

    let mut folded: Vec<char> = Vec::with_capacity(text.len());
    let mut char_ranges: Vec<(usize, usize)> = Vec::with_capacity(text.len());
    for (byte_start, ch) in text.char_indices() {
        let byte_end = byte_start + ch.len_utf8();
        for fc in ch.to_lowercase() {
            folded.push(fc);
            char_ranges.push((byte_start, byte_end));
        }
    }

    let mut raw_hits: Vec<(usize, usize)> = Vec::new();
    let n = folded.len();
    for term in &terms {
        let m = term.len();
        if m == 0 || m > n {
            continue;
        }
        let mut i = 0;
        while i + m <= n {
            if folded[i..i + m] == term[..] {
                let start_byte = char_ranges[i].0;
                let end_byte = char_ranges[i + m - 1].1;
                raw_hits.push((start_byte, end_byte));
                i += m;
            } else {
                i += 1;
            }
        }
    }
    if raw_hits.is_empty() {
        return vec![(text, false)];
    }
    raw_hits.sort_by_key(|&(s, e)| (s, std::cmp::Reverse(e)));
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(raw_hits.len());
    for (s, e) in raw_hits {
        if let Some(last) = merged.last_mut() {
            if s <= last.1 {
                last.1 = last.1.max(e);
                continue;
            }
        }
        merged.push((s, e));
    }

    let mut spans = Vec::with_capacity(merged.len() * 2 + 1);
    let mut cursor = 0usize;
    for (s, e) in merged {
        if s > cursor {
            spans.push((&text[cursor..s], false));
        }
        spans.push((&text[s..e], true));
        cursor = e;
    }
    if cursor < text.len() {
        spans.push((&text[cursor..], false));
    }
    spans
}

fn find_digit_runs(text: &str, min_len: usize, max_len: usize) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            let len = i - start;
            if (min_len..=max_len).contains(&len) {
                let prev = if start > 0 { Some(bytes[start - 1]) } else { None };
                let next = if i < bytes.len() { Some(bytes[i]) } else { None };
                let attached = matches!(prev, Some(b':' | b'.' | b'/' | b'-' | b'a'..=b'z' | b'A'..=b'Z'))
                    || matches!(next, Some(b':' | b'.' | b'/' | b'-' | b'a'..=b'z' | b'A'..=b'Z'));
                if !attached {
                    out.push(String::from_utf8_lossy(&bytes[start..i]).to_string());
                }
            }
        } else {
            i += 1;
        }
    }
    out
}
