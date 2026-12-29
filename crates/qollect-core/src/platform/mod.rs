pub mod clipboard_trait;

#[cfg(target_os = "windows")]
pub mod windows;

#[cfg(target_os = "linux")]
pub mod linux;

#[cfg(target_os = "macos")]
pub mod macos;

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
        use macos::MacosClipboard;
        Ok(Arc::new(MacosClipboard::new()?))
    }
}

/// Cleanly stop the OS clipboard listener thread during application shutdown.
pub fn stop_platform_clipboard_listener() {
    #[cfg(target_os = "windows")]
    windows::stop_windows_clipboard_listener();
    #[cfg(target_os = "linux")]
    linux::stop_linux_clipboard_listener();
    #[cfg(target_os = "macos")]
    macos::stop_macos_clipboard_listener();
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
    use super::{BoundedStringCache, parse_cf_html_source_url};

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
