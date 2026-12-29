use std::path::Path;

use proptest::prelude::*;
use qollect_core::core::safe_open::{
    canonicalize_non_unc_path, inspect_file_entries, is_dangerous_executable_path,
    is_unc_or_network_path, validate_http_url,
};
use qollect_core::core::tokenizer::{tokenize, tokenize_for_query};

fn arb_utf8_chunk() -> impl Strategy<Value = String> {
    prop::collection::vec(
        prop_oneof![
            4 => prop::char::range(' ', '~'),
            3 => prop::char::range('\u{4E00}', '\u{9FFF}'),
            2 => prop::sample::select(vec![
                '🚀', '🎉', '🧪', '中', '文', '剪', '贴', '板', 'é', 'ß', '日', '한', 'Д', '\n',
                '\t', '_', '-', '+', '/', '"', '%', '\\',
            ]),
            1 => prop::char::any(),
        ],
        0..128,
    )
    .prop_map(|chars| chars.into_iter().collect())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn tokenizer_handles_arbitrary_utf8_cjk_emoji_and_punctuation(input in arb_utf8_chunk()) {
        let indexed = tokenize(&input);
        let query = tokenize_for_query(&input);

        if input.is_empty() {
            prop_assert!(indexed.is_empty());
            prop_assert!(query.is_empty());
        }

        if !query.is_empty() {
            for clause in query.split(" AND ") {
                prop_assert!(
                    clause.starts_with('"') && (clause.ends_with('"') || clause.ends_with("\"*")),
                    "unexpected FTS query clause: {clause}"
                );
            }
        }
    }

    #[test]
    fn tokenizer_handles_oversized_inputs_across_fts_cap(seed in arb_utf8_chunk()) {
        let base = if seed.is_empty() { "剪贴板测试_CamelCase🚀" } else { seed.as_str() };
        let mut oversized = base.to_string();
        while oversized.len() <= 65_536 {
            let chunk = oversized.clone();
            oversized.push_str(&chunk);
        }
        let indexed = tokenize(&oversized);
        prop_assert!(std::str::from_utf8(indexed.as_bytes()).is_ok());
    }

    #[test]
    fn safe_open_rejects_unc_and_network_prefixes(
        prefix in prop::sample::select(vec![r"\\", "//", r"\/", r"/\", r"  \\", "\t//"]),
        tail in arb_utf8_chunk(),
    ) {
        let candidate = format!("{prefix}{tail}");
        prop_assert!(is_unc_or_network_path(&candidate));
        prop_assert!(canonicalize_non_unc_path(&candidate).is_err());
    }

    #[test]
    fn safe_open_validate_http_url_rejects_non_http_schemes_and_control_chars(
        scheme in prop::sample::select(vec![
            "file", "javascript", "data", "ftp", "ftps", "ms-msdt", "vbscript", "mailto", "about",
        ]),
        ctrl in prop::sample::select(vec!['\0', '\x07', '\n', '\r', '\t', '\x1b', '\x7f']),
        tail in arb_utf8_chunk(),
    ) {
        let non_http = format!("{scheme}://example.com/{tail}");
        prop_assert!(validate_http_url(&non_http).is_err());

        let with_ctrl = format!("https://example.com/a{ctrl}b{tail}");
        prop_assert!(validate_http_url(&with_ctrl).is_err());
    }

    #[test]
    fn safe_open_helpers_never_panic_on_arbitrary_utf8(input in arb_utf8_chunk()) {
        if let Ok(validated) = validate_http_url(&input) {
            prop_assert!(validated.starts_with("http://") || validated.starts_with("https://"));
            prop_assert!(!validated.chars().any(|c| c.is_control()));
        }
        let _ = is_unc_or_network_path(&input);
        let _ = is_dangerous_executable_path(Path::new(&input));
        let previews = inspect_file_entries(&input);
        prop_assert!(previews.len() <= 12);
    }
}
