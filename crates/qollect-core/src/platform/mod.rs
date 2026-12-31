pub mod clipboard_trait;

#[cfg(target_os = "windows")]
pub mod windows;

#[cfg(target_os = "linux")]
pub mod linux;

use clipboard_trait::{ClipboardError, PlatformClipboard};
use std::sync::Arc;

pub fn create_platform() -> Result<Arc<dyn PlatformClipboard>, ClipboardError> {
    #[cfg(target_os = "windows")]
    {
        use windows::WindowsClipboard;
        Ok(Arc::new(WindowsClipboard::new()?))
    }

    #[cfg(target_os = "linux")]
    {
        use linux::LinuxClipboard;
        Ok(Arc::new(LinuxClipboard::new()?))
    }

    #[cfg(target_os = "macos")]
    {
        Err(ClipboardError::PlatformError(
            "macOS clipboard backend is not implemented".to_string(),
        ))
    }
}

/// Cleanly stop the OS clipboard listener thread during application shutdown.
pub fn stop_platform_clipboard_listener() {
    #[cfg(target_os = "windows")]
    windows::stop_windows_clipboard_listener();
    #[cfg(target_os = "linux")]
    linux::stop_linux_clipboard_listener();
}

/// Parse `SourceURL:` from the leading header of a Windows `CF_HTML` clipboard payload.
/// Scans at most the first 4096 bytes and accepts only clean `http://` or `https://` URLs (`<= 2048` chars).
pub fn parse_cf_html_source_url(raw_bytes: &[u8]) -> Option<String> {
    let head_len = raw_bytes.len().min(4096);
    let head = std::str::from_utf8(&raw_bytes[..head_len])
        .ok()
        .or_else(|| {
            let valid_up_to = std::str::from_utf8(&raw_bytes[..head_len])
                .err()
                .map(|e| e.valid_up_to())
                .unwrap_or(0);
            std::str::from_utf8(&raw_bytes[..valid_up_to]).ok()
        })?;
    for line in head.lines() {
        let trimmed = line.trim_end_matches('\r');
        if trimmed.is_empty() {
            break;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("<html") || lower.starts_with("<!--startfragment") {
            break;
        }
        if lower.starts_with("sourceurl:") {
            let candidate = trimmed["sourceurl:".len()..].trim();
            if candidate.is_empty() || candidate.len() > 2048 {
                return None;
            }
            let scheme_ok = candidate.len() > 7
                && (candidate[..7].eq_ignore_ascii_case("http://")
                    || (candidate.len() > 8 && candidate[..8].eq_ignore_ascii_case("https://")));
            if !scheme_ok {
                return None;
            }
            if candidate.chars().any(|c| c.is_whitespace() || c.is_control()) {
                return None;
            }
            return Some(candidate.to_string());
        }
    }
    None
}

/// Decide whether an OS clipboard snapshot carrying both image and text formats should be
/// captured as an image or as text.
///
/// Office/spreadsheet apps (Excel, WPS, Word, PowerPoint) routinely populate `CF_DIB`/`CF_BITMAP`
/// alongside `CF_UNICODETEXT` and `HTML Format`/`XML Spreadsheet` when copying plain cells or
/// formatted paragraphs. Capturing those as text preserves searchability and paste fidelity,
/// while screenshots and browser "Copy Image" payloads still capture as images.
pub fn should_prefer_image_over_text(
    has_explicit_png: bool,
    has_dib_or_bitmap: bool,
    has_rich_document_format: bool,
    unicode_text: Option<&str>,
) -> bool {
    if !has_explicit_png && !has_dib_or_bitmap {
        return false;
    }
    let trimmed = unicode_text.map(str::trim).unwrap_or("");
    if trimmed.is_empty() {
        return true;
    }
    // Browser "Copy Image" occasionally puts the image URL in CF_UNICODETEXT alongside PNG/DIB.
    let text_is_bare_url = crate::core::models::ClipboardItem::is_url(trimmed);
    if has_rich_document_format {
        return has_explicit_png && text_is_bare_url;
    }
    has_explicit_png && text_is_bare_url
}

/// Bounded FIFO string cache preventing full-flush thrashing when capacity is reached.
pub struct BoundedStringCache {
    map: std::collections::HashMap<String, String>,
    order: std::collections::VecDeque<String>,
    max_entries: usize,
}

impl BoundedStringCache {
    pub fn new(max_entries: usize) -> Self {
        Self {
            map: std::collections::HashMap::new(),
            order: std::collections::VecDeque::new(),
            max_entries: max_entries.max(1),
        }
    }

    pub fn get(&self, key: &str) -> Option<&String> {
        self.map.get(key)
    }

    pub fn insert(&mut self, key: String, value: String) {
        if self.map.contains_key(&key) {
            self.map.insert(key, value);
            return;
        }
        while self.map.len() >= self.max_entries {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.map.remove(&oldest);
        }
        self.order.push_back(key.clone());
        self.map.insert(key, value);
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::{BoundedStringCache, parse_cf_html_source_url, should_prefer_image_over_text};

    #[test]
    fn prefers_text_for_office_cells_and_image_for_screenshots_or_browser_copy_image() {
        // Pure screenshot (Snipping Tool / PixPin / WeChat): no text -> image
        assert!(should_prefer_image_over_text(true, true, false, None));
        assert!(should_prefer_image_over_text(false, true, false, Some("   ")));
        // Browser "Copy Image" carrying PNG + image URL -> image
        assert!(should_prefer_image_over_text(
            true,
            true,
            true,
            Some("https://cdn.example.com/photo.png")
        ));
        // Excel / WPS cell copy: CF_DIB + HTML/XML Spreadsheet + cell text -> text!
        assert!(!should_prefer_image_over_text(
            false,
            true,
            true,
            Some("12345\t67890")
        ));
        // Word / Feishu formatted paragraph with accompanying PNG/DIB preview -> text!
        assert!(!should_prefer_image_over_text(
            true,
            true,
            true,
            Some("季度复盘要点：第一项")
        ));
        // Plain text alongside CF_DIB without PNG -> text
        assert!(!should_prefer_image_over_text(
            false,
            true,
            false,
            Some("hello world")
        ));
        // No image formats at all -> text
        assert!(!should_prefer_image_over_text(false, false, false, None));
    }

    #[test]
    fn parses_cf_html_source_url_strictly() {
        let chrome = b"Version:0.9\r\nStartHTML:000001\r\nEndHTML:000099\r\nSourceURL:https://docs.rs/qollect/latest?a=1\r\n<html><body>hi</body></html>";
        assert_eq!(
            parse_cf_html_source_url(chrome).as_deref(),
            Some("https://docs.rs/qollect/latest?a=1")
        );

        let firefox = b"Version:0.9\nsourceurl: http://example.com/page\n\n<!--StartFragment-->hi";
        assert_eq!(
            parse_cf_html_source_url(firefox).as_deref(),
            Some("http://example.com/page")
        );

        assert!(parse_cf_html_source_url(b"SourceURL:about:blank\r\n<html>").is_none());
        assert!(parse_cf_html_source_url(b"SourceURL:chrome://settings\r\n<html>").is_none());
        assert!(parse_cf_html_source_url(b"SourceURL:file:///C:/a.html\r\n<html>").is_none());
        assert!(parse_cf_html_source_url(b"SourceURL:javascript:alert(1)\r\n<html>").is_none());
        assert!(parse_cf_html_source_url(b"Version:0.9\r\n\r\nSourceURL:https://late.example/\r\n").is_none());
        let huge = format!("SourceURL:https://example.com/{}\r\n", "a".repeat(2100));
        assert!(parse_cf_html_source_url(huge.as_bytes()).is_none());
    }

    #[test]
    fn bounded_string_cache_evicts_oldest_without_full_flush() {
        let mut cache = BoundedStringCache::new(2);
        cache.insert("a".into(), "A".into());
        cache.insert("b".into(), "B".into());
        assert_eq!(cache.len(), 2);

        cache.insert("c".into(), "C".into());
        assert_eq!(cache.len(), 2);
        assert!(cache.get("a").is_none());
        assert_eq!(cache.get("b").map(String::as_str), Some("B"));
        assert_eq!(cache.get("c").map(String::as_str), Some("C"));
    }
}
