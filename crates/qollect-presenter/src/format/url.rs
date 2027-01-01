//! Pure offline URL decomposition, query percent-decoding, and tracking-parameter sanitization
//! for structured link preview cards (zero network I/O, zero privacy leakage).

use serde::{Deserialize, Serialize};
use url::Url;

const MAX_URL_PARAMS: usize = 32;

/// Tracking / marketing query keys stripped during one-click URL sanitization
/// (covers both global and Chinese web ecosystems: UTM, Bilibili, Taobao, Xiaohongshu, etc.).
const TRACKING_EXACT_KEYS: &[&str] = &[
    "fbclid",
    "gclid",
    "dclid",
    "msclkid",
    "yclid",
    "spm",
    "spm_id_from",
    "from_spmid",
    "vd_source",
    "buvid",
    "mid_from",
    "is_story_h5",
    "share_source",
    "share_medium",
    "share_plat",
    "share_from",
    "share_session_id",
    "share_tag",
    "xsec_source",
    "tt_from",
    "ref",
    "ref_src",
    "ref_url",
    "igsh",
    "igshid",
    "mc_cid",
    "mc_eid",
    "si",
    "_hsenc",
    "_hsmi",
];

const BROWSER_TITLE_SUFFIXES: &[&str] = &[
    " - Google Chrome",
    " - Microsoft\u{200b} Edge",
    " - Microsoft Edge",
    " — Mozilla Firefox",
    " - Mozilla Firefox",
    " - Brave",
    " - Arc",
    " - Vivaldi",
    " - Opera",
    " - Safari",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UrlQueryParam {
    pub key: String,
    pub raw_value: String,
    pub decoded_value: String,
    pub was_decoded: bool,
    pub is_tracking: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UrlPreviewDetail {
    pub raw_url: String,
    pub scheme: String,
    pub is_secure: bool,
    pub host: String,
    pub path: String,
    pub fragment: Option<String>,
    pub source_title: Option<String>,
    pub params: Vec<UrlQueryParam>,
    pub cleaned_url: Option<String>,
    pub stripped_tracking_count: usize,
}

pub fn is_tracking_query_key(key: &str) -> bool {
    let lower = key.trim().to_ascii_lowercase();
    lower.starts_with("utm_") || TRACKING_EXACT_KEYS.contains(&lower.as_str())
}

fn decode_query_component(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| raw.to_string())
}

const fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn clean_browser_window_title(window_title: &str, host: &str, raw_url: &str) -> Option<String> {
    let mut title = window_title.trim();
    if title.is_empty() {
        return None;
    }
    for suffix in BROWSER_TITLE_SUFFIXES {
        if let Some(stripped) = title.strip_suffix(suffix) {
            title = stripped.trim();
            break;
        }
    }
    if title.is_empty()
        || title.eq_ignore_ascii_case(host)
        || title.eq_ignore_ascii_case(raw_url)
        || title.starts_with("http://")
        || title.starts_with("https://")
    {
        return None;
    }
    Some(title.to_string())
}

/// Parse a link item into structured offline preview metadata (host, scheme, cleaned tracking URL,
/// decoded query parameters, and sanitized browser window title).
pub fn parse_url_preview_detail(raw_input: &str, window_title: &str) -> Option<UrlPreviewDetail> {
    let trimmed = raw_input.trim();
    if trimmed.is_empty() || trimmed.contains(['\r', '\n']) {
        return None;
    }
    let parsed = Url::parse(trimmed)
        .or_else(|_| Url::parse(&format!("https://{trimmed}")))
        .ok()?;
    let host_only = parsed.host_str()?.trim();
    if host_only.is_empty() {
        return None;
    }
    let host = match parsed.port() {
        Some(port) => format!("{host_only}:{port}"),
        None => host_only.to_string(),
    };
    let scheme = parsed.scheme().to_ascii_uppercase();
    let is_secure = parsed.scheme().eq_ignore_ascii_case("https");
    let raw_path = parsed.path();
    let path = if raw_path == "/" {
        String::new()
    } else {
        decode_query_component(raw_path)
    };
    let fragment = parsed
        .fragment()
        .map(str::trim)
        .filter(|f| !f.is_empty())
        .map(ToString::to_string);

    let mut params = Vec::new();
    let mut kept_pairs = Vec::new();
    let mut stripped_tracking_count = 0usize;

    if let Some(raw_query) = parsed.query() {
        for pair in raw_query.split('&') {
            if pair.is_empty() {
                continue;
            }
            let (raw_k, raw_v) = pair.split_once('=').unwrap_or((pair, ""));
            let key = decode_query_component(raw_k);
            let is_tracking = is_tracking_query_key(&key);
            if is_tracking {
                stripped_tracking_count += 1;
            } else {
                kept_pairs.push(pair);
            }
            if params.len() < MAX_URL_PARAMS {
                let decoded_value = decode_query_component(raw_v);
                let was_decoded = decoded_value != raw_v;
                params.push(UrlQueryParam {
                    key,
                    raw_value: raw_v.to_string(),
                    decoded_value,
                    was_decoded,
                    is_tracking,
                });
            }
        }
    }

    let cleaned_url = if stripped_tracking_count > 0 {
        let base_before_query = trimmed.split_once('?').map_or(trimmed, |(b, _)| b);
        let base_before_frag = base_before_query
            .split_once('#')
            .map_or(base_before_query, |(b, _)| b);
        let mut rebuilt = String::from(base_before_frag);
        if !kept_pairs.is_empty() {
            rebuilt.push('?');
            rebuilt.push_str(&kept_pairs.join("&"));
        }
        if let Some(ref frag) = fragment {
            rebuilt.push('#');
            rebuilt.push_str(frag);
        }
        Some(rebuilt)
    } else {
        None
    };

    let source_title = clean_browser_window_title(window_title, &host, trimmed);

    Some(UrlPreviewDetail {
        raw_url: trimmed.to_string(),
        scheme,
        is_secure,
        host,
        path,
        fragment,
        source_title,
        params,
        cleaned_url,
        stripped_tracking_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_url_decodes_cjk_query_values_and_strips_tracking_params() {
        let raw = "https://search.bilibili.com/all?keyword=%E5%89%AA%E8%B4%B4%E6%9D%BF+Rust&spm_id_from=333.1007&utm_source=share&page=2#top";
        let detail =
            parse_url_preview_detail(raw, "剪贴板 Rust - 哔哩哔哩 - Google Chrome").unwrap();

        assert_eq!(detail.scheme, "HTTPS");
        assert!(detail.is_secure);
        assert_eq!(detail.host, "search.bilibili.com");
        assert_eq!(detail.path, "/all");
        assert_eq!(detail.fragment.as_deref(), Some("top"));
        assert_eq!(detail.source_title.as_deref(), Some("剪贴板 Rust - 哔哩哔哩"));
        assert_eq!(detail.stripped_tracking_count, 2);
        assert_eq!(
            detail.cleaned_url.as_deref(),
            Some("https://search.bilibili.com/all?keyword=%E5%89%AA%E8%B4%B4%E6%9D%BF+Rust&page=2#top")
        );
        assert_eq!(detail.params.len(), 4);
        assert_eq!(detail.params[0].key, "keyword");
        assert_eq!(detail.params[0].decoded_value, "剪贴板 Rust");
        assert!(detail.params[0].was_decoded);
        assert!(!detail.params[0].is_tracking);
        assert!(detail.params[1].is_tracking);
        assert!(detail.params[2].is_tracking);
        assert!(!detail.params[3].is_tracking);
    }

    #[test]
    fn handles_clean_http_url_and_filters_redundant_window_title() {
        let raw = "http://localhost:8080/api/v1/items";
        let detail = parse_url_preview_detail(raw, "http://localhost:8080/api/v1/items").unwrap();
        assert_eq!(detail.scheme, "HTTP");
        assert!(!detail.is_secure);
        assert_eq!(detail.host, "localhost:8080");
        assert!(detail.cleaned_url.is_none());
        assert_eq!(detail.stripped_tracking_count, 0);
        assert!(detail.source_title.is_none());
    }
}
