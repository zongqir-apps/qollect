//! Zero-dependency lightweight syntax highlighter for preview drawer code snippets.
//! Scoped to the first 32 KB for predictable sub-millisecond latency with zero background threads.

use std::ops::Range;
use std::rc::Rc;

use gpui_kit::base::input::EditorState;
use gpui_kit::component::input::{FoldRange, HighlightStyleResolver, InputEdit, InputHighlighter};
use gpui_kit::{AppContext as _, Context, Entity, HighlightStyle, SharedString, Window};
use ropey::Rope;

use crate::hud_view::QollectHudView;

const MAX_HIGHLIGHT_BYTES: usize = 32 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LangKind { Json, Sql, Bash, Html, GenericHash, GenericSlash }

fn classify_language(raw: &str) -> Option<LangKind> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "json" | "jsonc" => Some(LangKind::Json),
        "sql" => Some(LangKind::Sql),
        "bash" | "sh" | "zsh" | "shell" => Some(LangKind::Bash),
        "html" | "xml" | "svg" => Some(LangKind::Html),
        "python" | "py" | "yaml" | "yml" | "toml" => Some(LangKind::GenericHash),
        "rust" | "rs" | "js" | "javascript" | "ts" | "typescript" | "go" | "css" | "c" | "cpp" | "java" | "csharp" | "cs" => Some(LangKind::GenericSlash),
        _ => None,
    }
}

pub(crate) fn create_preview_highlighter(language: &str) -> Option<Box<dyn InputHighlighter>> {
    let kind = classify_language(language)?;
    Some(Box::new(LiteCodeHighlighter { lang: SharedString::from(language.trim().to_ascii_lowercase()), kind, tokens: Vec::new() }))
}

pub(crate) fn new_preview_editor_state(initial_lang: Option<&str>, initial_text: String, window: &mut Window, cx: &mut Context<QollectHudView>) -> Entity<EditorState> {
    let lang = initial_lang.unwrap_or("plaintext").to_ascii_lowercase();
    cx.new(|cx| {
        let mut st = EditorState::new(window, cx).language(lang).line_number(false).folding(false).soft_wrap(true).default_value(initial_text);
        st.set_highlighter_factory(Rc::new(create_preview_highlighter), cx);
        st
    })
}

pub(crate) fn sync_preview_editor_language(editor: &Entity<EditorState>, current: &mut Option<String>, next: Option<&str>, cx: &mut Context<QollectHudView>) {
    let norm = next.map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty());
    if norm == *current { return; }
    *current = norm.clone();
    let target = norm.unwrap_or_else(|| "plaintext".to_string());
    editor.update(cx, |st, cx| st.set_highlighter(target, cx));
}

struct LiteCodeHighlighter {
    lang: SharedString,
    kind: LangKind,
    tokens: Vec<(Range<usize>, &'static str)>,
}

impl InputHighlighter for LiteCodeHighlighter {
    fn language(&self) -> SharedString { self.lang.clone() }
    fn update(&mut self, _edit: Option<InputEdit>, text: &Rope, _folding: bool, _w: &mut Window, _cx: &mut Context<EditorState>) {
        let full = text.to_string();
        self.tokens = tokenize_bounded(&full[..clamp_char_boundary(&full, MAX_HIGHLIGHT_BYTES)], self.kind);
    }
    fn styles(&self, range: &Range<usize>, resolver: &dyn HighlightStyleResolver) -> Vec<(Range<usize>, HighlightStyle)> {
        if range.start >= range.end { return Vec::new(); }
        let is_dark = resolver.style("string").and_then(|s| s.color).is_some_and(|c| c.l > 0.50);
        let (mut out, mut cursor) = (Vec::new(), range.start);
        let first_idx = self.tokens.partition_point(|(r, _)| r.end <= range.start);
        for (tok_range, name) in &self.tokens[first_idx..] {
            if tok_range.start >= range.end { break; }
            let (s, e) = (tok_range.start.max(cursor), tok_range.end.min(range.end));
            if s > cursor { out.push((cursor..s, HighlightStyle::default())); }
            if e > s {
                let style = if is_dark {
                    resolver.style(name).unwrap_or_default()
                } else {
                    crate::theme::light_syntax_highlight_style(name).or_else(|| resolver.style(name)).unwrap_or_default()
                };
                out.push((s..e, style));
                cursor = e;
            }
        }
        if cursor < range.end { out.push((cursor..range.end, HighlightStyle::default())); }
        out
    }
    fn fold_ranges(&self, _text: &Rope) -> Vec<FoldRange> { Vec::new() }
}

fn clamp_char_boundary(s: &str, max_bytes: usize) -> usize {
    if s.len() <= max_bytes { return s.len(); }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) { end -= 1; }
    end
}

#[inline]
fn push_tok(out: &mut Vec<(Range<usize>, &'static str)>, start: usize, end: usize, kind: &'static str) {
    if end > start { out.push((start..end, kind)); }
}

fn scan_quoted(b: &[u8], start: usize, quote: u8) -> usize {
    let mut i = start + 1;
    while i < b.len() {
        if b[i] == b'\\' && i + 1 < b.len() { i += 2; continue; }
        if b[i] == quote { return i + 1; }
        i += 1;
    }
    b.len()
}

fn scan_number(b: &[u8], start: usize) -> usize {
    let mut i = if b.get(start) == Some(&b'-') { start + 1 } else { start };
    while i < b.len() && (b[i].is_ascii_digit() || matches!(b[i], b'.' | b'e' | b'E' | b'_' | b'x' | b'a'..=b'f' | b'A'..=b'F')) { i += 1; }
    i
}

fn scan_until(b: &[u8], start: usize, close: &[u8]) -> usize {
    let mut i = start;
    while i + close.len() <= b.len() {
        if &b[i..i + close.len()] == close { return i + close.len(); }
        i += 1;
    }
    b.len()
}

fn scan_line_end(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i] != b'\n' { i += 1; }
    i
}

#[inline] fn is_ident_start(b: u8) -> bool { b.is_ascii_alphabetic() || b == b'_' }
#[inline] fn is_ident_cont(b: u8) -> bool { b.is_ascii_alphanumeric() || b == b'_' || b == b'-' }

fn is_keyword(kind: LangKind, word: &str) -> bool {
    match kind {
        LangKind::Sql => matches!(word.to_ascii_uppercase().as_str(),
            "SELECT" | "FROM" | "WHERE" | "INSERT" | "INTO" | "VALUES" | "UPDATE" | "SET" | "DELETE" | "CREATE" | "ALTER" | "DROP" | "TABLE"
            | "INDEX" | "VIEW" | "JOIN" | "LEFT" | "RIGHT" | "INNER" | "OUTER" | "ON" | "AND" | "OR" | "NOT" | "NULL" | "AS" | "WITH" | "GROUP"
            | "BY" | "ORDER" | "LIMIT" | "OFFSET" | "HAVING" | "UNION" | "ALL" | "DISTINCT" | "CASE" | "WHEN" | "THEN" | "ELSE" | "END" | "IN"
            | "IS" | "LIKE" | "BETWEEN" | "EXISTS" | "PRIMARY" | "KEY" | "DEFAULT" | "ASC" | "DESC" | "TRUE" | "FALSE"),
        LangKind::Bash => matches!(word,
            "if" | "then" | "else" | "elif" | "fi" | "for" | "in" | "do" | "done" | "while" | "until" | "case" | "esac" | "function"
            | "export" | "local" | "return" | "exit" | "echo" | "printf" | "cd" | "set" | "unset" | "source" | "curl" | "grep" | "awk"
            | "sed" | "cat" | "ls" | "rm" | "mkdir" | "true" | "false"),
        _ => matches!(word,
            "fn" | "pub" | "let" | "mut" | "const" | "static" | "struct" | "enum" | "impl" | "trait" | "use" | "mod" | "match" | "if" | "else"
            | "for" | "while" | "loop" | "return" | "async" | "await" | "true" | "false" | "null" | "None" | "Some" | "Ok" | "Err" | "def"
            | "class" | "import" | "from" | "as" | "elif" | "except" | "try" | "finally" | "function" | "var" | "export" | "new" | "this"
            | "func" | "package" | "type" | "interface" | "void" | "int" | "bool" | "True" | "False" | "not" | "and" | "or" | "in" | "is"
            | "pass" | "break" | "continue"),
    }
}

fn tokenize_bounded(src: &str, kind: LangKind) -> Vec<(Range<usize>, &'static str)> {
    match kind { LangKind::Json => tokenize_json(src), LangKind::Html => tokenize_html(src), other => tokenize_code(src, other) }
}

fn tokenize_json(src: &str) -> Vec<(Range<usize>, &'static str)> {
    let (b, mut out, mut i) = (src.as_bytes(), Vec::new(), 0);
    while i < b.len() {
        match b[i] {
            b'"' => {
                let end = scan_quoted(b, i, b'"');
                let mut k = end;
                while k < b.len() && b[k].is_ascii_whitespace() { k += 1; }
                push_tok(&mut out, i, end, if b.get(k) == Some(&b':') { "property" } else { "string" });
                i = end;
            }
            b'0'..=b'9' => { let end = scan_number(b, i); push_tok(&mut out, i, end, "number"); i = end; }
            b'-' if b.get(i + 1).is_some_and(u8::is_ascii_digit) => { let end = scan_number(b, i); push_tok(&mut out, i, end, "number"); i = end; }
            c if c.is_ascii_alphabetic() => {
                let mut end = i + 1;
                while end < b.len() && b[end].is_ascii_alphabetic() { end += 1; }
                match &src[i..end] { "true" | "false" => push_tok(&mut out, i, end, "boolean"), "null" => push_tok(&mut out, i, end, "constant"), _ => {} }
                i = end;
            }
            _ => i += 1,
        }
    }
    out
}

fn tokenize_html(src: &str) -> Vec<(Range<usize>, &'static str)> {
    let (b, mut out, mut i) = (src.as_bytes(), Vec::new(), 0);
    while i < b.len() {
        if b[i..].starts_with(b"<!--") { let end = scan_until(b, i + 4, b"-->"); push_tok(&mut out, i, end, "comment"); i = end; continue; }
        if b[i] != b'<' { i += 1; continue; }
        let mut k = i + 1 + usize::from(matches!(b.get(i + 1), Some(b'/') | Some(b'!') | Some(b'?')));
        let name_start = k;
        while k < b.len() && (b[k].is_ascii_alphanumeric() || matches!(b[k], b'-' | b'_' | b':')) { k += 1; }
        if k > name_start { push_tok(&mut out, name_start, k, "tag"); }
        i = k;
        while i < b.len() && b[i] != b'>' {
            if b[i] == b'"' || b[i] == b'\'' { let end = scan_quoted(b, i, b[i]); push_tok(&mut out, i, end, "string"); i = end; }
            else if is_ident_start(b[i]) {
                let mut end = i + 1;
                while end < b.len() && (is_ident_cont(b[end]) || b[end] == b':') { end += 1; }
                let mut look = end;
                while look < b.len() && b[look].is_ascii_whitespace() { look += 1; }
                if b.get(look) == Some(&b'=') { push_tok(&mut out, i, end, "attribute"); }
                i = end;
            } else { i += 1; }
        }
        i = (i + 1).min(b.len());
    }
    out
}

fn tokenize_code(src: &str, kind: LangKind) -> Vec<(Range<usize>, &'static str)> {
    let (b, mut out, mut i) = (src.as_bytes(), Vec::new(), 0);
    while i < b.len() {
        if kind == LangKind::Sql && b[i..].starts_with(b"--") { let e = scan_line_end(b, i + 2); push_tok(&mut out, i, e, "comment"); i = e; continue; }
        if matches!(kind, LangKind::Bash | LangKind::GenericHash) && b[i] == b'#' { let e = scan_line_end(b, i + 1); push_tok(&mut out, i, e, "comment"); i = e; continue; }
        if matches!(kind, LangKind::GenericSlash | LangKind::Sql) && b[i..].starts_with(b"/*") { let e = scan_until(b, i + 2, b"*/"); push_tok(&mut out, i, e, "comment"); i = e; continue; }
        if kind == LangKind::GenericSlash && b[i..].starts_with(b"//") { let e = scan_line_end(b, i + 2); push_tok(&mut out, i, e, "comment"); i = e; continue; }
        if b[i] == b'"' || b[i] == b'\'' { let e = scan_quoted(b, i, b[i]); push_tok(&mut out, i, e, "string"); i = e; continue; }
        if kind == LangKind::Bash && b[i] == b'$' {
            if b.get(i + 1) == Some(&b'{') {
                let mut e = i + 2;
                while e < b.len() && b[e] != b'}' { e += 1; }
                let e = (e + 1).min(b.len());
                push_tok(&mut out, i, e, "variable"); i = e; continue;
            }
            if b.get(i + 1).is_some_and(|c| is_ident_start(*c)) {
                let mut e = i + 2;
                while e < b.len() && (b[e].is_ascii_alphanumeric() || b[e] == b'_') { e += 1; }
                push_tok(&mut out, i, e, "variable"); i = e; continue;
            }
        }
        if b[i].is_ascii_digit() { let e = scan_number(b, i); push_tok(&mut out, i, e, "number"); i = e; continue; }
        if is_ident_start(b[i]) {
            let mut e = i + 1;
            while e < b.len() && (b[e].is_ascii_alphanumeric() || b[e] == b'_') { e += 1; }
            if is_keyword(kind, &src[i..e]) { push_tok(&mut out, i, e, "keyword"); }
            i = e; continue;
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NameResolver;
    impl HighlightStyleResolver for NameResolver {
        fn style(&self, name: &str) -> Option<HighlightStyle> {
            let c = match name {
                "property" => 0x010101,
                "string" => 0x020202,
                "number" => 0x030303,
                "boolean" => 0x040404,
                "constant" => 0x050505,
                "comment" => 0x060606,
                "keyword" => 0x070707,
                "variable" => 0x080808,
                "tag" => 0x090909,
                "attribute" => 0x0a0a0a,
                _ => return None,
            };
            Some(HighlightStyle {
                color: Some(gpui_kit::rgba((c << 8) | 0xff).into()),
                ..Default::default()
            })
        }
    }

    fn assert_full_non_overlapping_coverage(src: &str, kind: LangKind, range: Range<usize>) {
        let h = LiteCodeHighlighter {
            lang: SharedString::from("test"),
            kind,
            tokens: tokenize_bounded(src, kind),
        };
        let runs = h.styles(&range, &NameResolver);
        let mut expected = range.start;
        for (r, _) in &runs {
            assert_eq!(r.start, expected, "gap or overlap in styles for {src:?}");
            assert!(r.end > r.start, "empty run emitted for {src:?}");
            expected = r.end;
        }
        assert_eq!(expected, range.end, "styles did not cover full range for {src:?}");
    }

    #[test]
    fn skips_plaintext_and_tokenizes_core_languages_with_full_coverage() {
        assert!(create_preview_highlighter("plaintext").is_none());
        assert!(create_preview_highlighter("").is_none());
        assert!(create_preview_highlighter("json").is_some());

        let json = "{\"name\": \"qollect\", \"ver\": 1, \"ok\": true, \"extra\": null}";
        let j_toks = tokenize_bounded(json, LangKind::Json);
        assert!(j_toks.iter().any(|(_, k)| *k == "property"));
        assert!(j_toks.iter().any(|(_, k)| *k == "string"));
        assert!(j_toks.iter().any(|(_, k)| *k == "number"));
        assert!(j_toks.iter().any(|(_, k)| *k == "boolean"));
        assert!(j_toks.iter().any(|(_, k)| *k == "constant"));
        assert_full_non_overlapping_coverage(json, LangKind::Json, 0..json.len());
        assert_full_non_overlapping_coverage(json, LangKind::Json, 5..30);

        let sql = "-- fetch\nSELECT id FROM items WHERE name = 'ok' LIMIT 10;";
        let s_toks = tokenize_bounded(sql, LangKind::Sql);
        assert!(s_toks.iter().any(|(_, k)| *k == "comment"));
        assert!(s_toks.iter().any(|(_, k)| *k == "keyword"));
        assert!(s_toks.iter().any(|(_, k)| *k == "string"));
        assert!(s_toks.iter().any(|(_, k)| *k == "number"));
        assert_full_non_overlapping_coverage(sql, LangKind::Sql, 0..sql.len());

        let bash = "# run\necho \"hello $USER\"\nexport FOO=${BAR}";
        let b_toks = tokenize_bounded(bash, LangKind::Bash);
        assert!(b_toks.iter().any(|(_, k)| *k == "comment"));
        assert!(b_toks.iter().any(|(_, k)| *k == "keyword"));
        assert!(b_toks.iter().any(|(_, k)| *k == "string"));
        assert!(b_toks.iter().any(|(_, k)| *k == "variable"));
        assert_full_non_overlapping_coverage(bash, LangKind::Bash, 0..bash.len());

        let html = "<!-- note --><div class=\"card\">hi</div>";
        let h_toks = tokenize_bounded(html, LangKind::Html);
        assert!(h_toks.iter().any(|(_, k)| *k == "comment"));
        assert!(h_toks.iter().any(|(_, k)| *k == "tag"));
        assert!(h_toks.iter().any(|(_, k)| *k == "attribute"));
        assert!(h_toks.iter().any(|(_, k)| *k == "string"));
        assert_full_non_overlapping_coverage(html, LangKind::Html, 0..html.len());

        let rust = "// comment\npub fn main() { let x = 42; let s = \"你好\"; }";
        let r_toks = tokenize_bounded(rust, LangKind::GenericSlash);
        assert!(r_toks.iter().any(|(_, k)| *k == "comment"));
        assert!(r_toks.iter().any(|(_, k)| *k == "keyword"));
        assert!(r_toks.iter().any(|(_, k)| *k == "number"));
        assert!(r_toks.iter().any(|(_, k)| *k == "string"));
        assert_full_non_overlapping_coverage(rust, LangKind::GenericSlash, 0..rust.len());
    }

    #[test]
    fn light_theme_calibrates_syntax_colors_while_dark_preserves_resolver() {
        struct ModeResolver { dark: bool }
        impl HighlightStyleResolver for ModeResolver {
            fn style(&self, name: &str) -> Option<HighlightStyle> {
                let hex = if self.dark {
                    match name {
                        "string" => 0xA3E09F,
                        "boolean" => 0xCC9E00,
                        "number" => 0xCC9E00,
                        "property" => 0xECECF0,
                        _ => 0xB3C5F3,
                    }
                } else {
                    match name {
                        "string" => 0x036A07,
                        "boolean" => 0xD21F07,
                        "number" => 0x0433FF,
                        "property" => 0x111111,
                        _ => 0x0433FF,
                    }
                };
                Some(HighlightStyle {
                    color: Some(crate::theme::rgba_alpha(hex, 1.0)),
                    ..Default::default()
                })
            }
        }

        let json = r#"{"ok": true, "n": 42, "s": "hi"}"#;
        let h = LiteCodeHighlighter {
            lang: SharedString::from("json"),
            kind: LangKind::Json,
            tokens: tokenize_bounded(json, LangKind::Json),
        };

        let light_runs = h.styles(&(0..json.len()), &ModeResolver { dark: false });
        let dark_runs = h.styles(&(0..json.len()), &ModeResolver { dark: true });

        let color_of = |runs: &[(Range<usize>, HighlightStyle)], needle: &str| {
            let start = json.find(needle).unwrap();
            runs.iter().find(|(r, _)| r.start == start).and_then(|(_, st)| st.color)
        };

        assert_eq!(color_of(&light_runs, "\"ok\""), Some(crate::theme::rgba_alpha(0x36363C, 1.0)));
        assert_eq!(color_of(&light_runs, "true"), Some(crate::theme::rgba_alpha(0x9A5B25, 1.0)));
        assert_eq!(color_of(&light_runs, "42"), Some(crate::theme::rgba_alpha(0x2B6CB0, 1.0)));
        assert_eq!(color_of(&light_runs, "\"hi\""), Some(crate::theme::rgba_alpha(0x2E7D5B, 1.0)));

        assert_eq!(color_of(&dark_runs, "\"ok\""), Some(crate::theme::rgba_alpha(0xECECF0, 1.0)));
        assert_eq!(color_of(&dark_runs, "true"), Some(crate::theme::rgba_alpha(0xCC9E00, 1.0)));
        assert_eq!(color_of(&dark_runs, "42"), Some(crate::theme::rgba_alpha(0xCC9E00, 1.0)));
        assert_eq!(color_of(&dark_runs, "\"hi\""), Some(crate::theme::rgba_alpha(0xA3E09F, 1.0)));
    }
}
