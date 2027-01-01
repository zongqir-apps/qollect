use std::path::{Path, PathBuf};

const DANGEROUS_EXECUTABLE_EXTENSIONS: &[&str] = &[
    "exe",
    "bat",
    "cmd",
    "ps1",
    "psm1",
    "psd1",
    "vbs",
    "vbe",
    "js",
    "jse",
    "wsf",
    "wsh",
    "scr",
    "msi",
    "msp",
    "com",
    "pif",
    "hta",
    "lnk",
    "reg",
    "inf",
    "cpl",
    "jar",
    "sh",
    "command",
    "app",
    "desktop",
    "url",
    "scf",
    "library-ms",
    "searchconnector-ms",
    "settingcontent-ms",
    "chm",
    "msc",
    "diagcab",
    "msix",
    "appx",
    "appinstaller",
    "application",
    "iso",
    "img",
    "vhd",
    "vhdx",
    "py",
    "pyw",
    "pkg",
    "dmg",
    "workflow",
    "scpt",
    "appimage",
];

/// Validate an external web URL strictly to `http` or `https` with zero control characters.
pub fn validate_http_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("URL cannot be empty".to_string());
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err("URL contains control characters".to_string());
    }
    let parsed = url::Url::parse(trimmed).map_err(|_| "Invalid URL".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(format!("Unsupported URL scheme: {}", parsed.scheme()));
    }
    if parsed.host_str().is_none() {
        return Err("URL must include a host".to_string());
    }
    Ok(parsed.as_str().to_string())
}

pub fn is_unc_or_network_path(raw: &str) -> bool {
    let bytes = raw.trim().as_bytes();
    bytes.len() >= 2 && matches!(bytes[0], b'\\' | b'/') && matches!(bytes[1], b'\\' | b'/')
}

pub fn is_dangerous_executable_path(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    let lower = ext.to_ascii_lowercase();
    DANGEROUS_EXECUTABLE_EXTENSIONS.contains(&lower.as_str())
}

/// Canonical containment check preventing path traversal / symlink escape outside `base_dir`.
pub fn is_path_within_dir(candidate: &Path, base_dir: &Path) -> bool {
    let Ok(canonical_base) = std::fs::canonicalize(base_dir) else {
        return false;
    };
    let Ok(canonical_candidate) = std::fs::canonicalize(candidate) else {
        return false;
    };
    canonical_candidate.starts_with(&canonical_base)
}

/// Strip Windows `\\?\` verbatim prefix ONLY for local drive paths (`\\?\C:\...`),
/// keeping extended UNC (`\\?\UNC\...`) and device paths untouched.
fn strip_local_verbatim_prefix(path: PathBuf) -> PathBuf {
    let raw = path.to_string_lossy();
    let bytes = raw.as_bytes();
    if bytes.len() >= 7
        && raw.starts_with(r"\\?\")
        && bytes[4].is_ascii_alphabetic()
        && bytes[5] == b':'
        && bytes[6] == b'\\'
    {
        PathBuf::from(&raw[4..])
    } else {
        path
    }
}

/// Canonicalize a local filesystem path while rejecting both literal UNC paths and symlinks
/// resolving to remote UNC shares (`\\?\UNC\...`).
///
/// On Windows, strips the local verbatim `\\?\` prefix (`\\?\C:\...` -> `C:\...`) so returned
/// paths remain idempotent under repeated `canonicalize_non_unc_path` calls and compatible with
/// Win32 Shell / Explorer (`reveal_path_in_explorer`, `CF_HDROP`).
pub fn canonicalize_non_unc_path(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("File path is empty".to_string());
    }
    if is_unc_or_network_path(trimmed) {
        return Err("Remote UNC/network paths are blocked for security".to_string());
    }
    let canonical = std::fs::canonicalize(Path::new(trimmed))
        .map_err(|_| "Local file or directory does not exist".to_string())?;
    let canonical_str = canonical.to_string_lossy();
    if canonical_str.len() >= 8 && canonical_str[..8].eq_ignore_ascii_case(r"\\?\UNC\") {
        return Err("Remote UNC/network paths are blocked for security".to_string());
    }
    Ok(strip_local_verbatim_prefix(canonical))
}

/// Returns `true` when `canonical` points inside Qollect's private app data directory
/// (`qollect.db`, `config.master.key`, logs, etc.), excluding the managed `images/` folder.
pub fn is_sensitive_app_data_path(canonical: &Path) -> bool {
    let app_dir = crate::config::secure_store::authoritative_app_data_dir();
    let Ok(canonical_app_dir) = std::fs::canonicalize(&app_dir) else {
        return false;
    };
    let normalized = std::fs::canonicalize(canonical).unwrap_or_else(|_| canonical.to_path_buf());
    if !normalized.starts_with(&canonical_app_dir) {
        return false;
    }
    let images_dir = app_dir.join("images");
    if let Ok(canonical_images) = std::fs::canonicalize(&images_dir) {
        if normalized.starts_with(&canonical_images) {
            return false;
        }
    }
    true
}

#[cfg(target_os = "windows")]
fn to_wide_null(s: &str) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(target_os = "windows")]
fn shell_execute_open(target: &str) -> Result<(), String> {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let verb = to_wide_null("open");
    let file = to_wide_null(target);
    let result = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    let code = result.0 as isize;
    if code <= 32 {
        return Err(format!("ShellExecuteW failed with code {}", code));
    }
    Ok(())
}

/// Safely open an `http://` or `https://` URL directly via OS shell API (never `cmd /C start`).
pub fn open_http_url(raw: &str) -> Result<(), String> {
    let validated = validate_http_url(raw)?;

    #[cfg(target_os = "windows")]
    {
        return shell_execute_open(&validated);
    }

    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&validated)
            .spawn()
            .map_err(|e| format!("Failed to open URL: {}", e))?;
        return Ok(());
    }

    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(&validated)
            .spawn()
            .map_err(|e| format!("Failed to open URL: {}", e))?;
        return Ok(());
    }

    #[allow(unreachable_code)]
    Ok(())
}

/// Safely open an existing local non-UNC, non-executable file or directory.
pub fn open_local_file_safely(raw_path: &str) -> Result<(), String> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err("File path is empty".to_string());
    }
    if is_unc_or_network_path(trimmed) {
        return Err("Opening remote UNC/network paths directly is blocked for security".to_string());
    }
    let path = Path::new(trimmed);
    let canonical = std::fs::canonicalize(path)
        .map_err(|_| "Local file or directory does not exist".to_string())?;
    let canonical_str = canonical.to_string_lossy();
    // On Windows canonicalize adds `\\?\` prefix for local paths; strip only for local drive paths,
    // while explicitly rejecting `\\?\UNC\...`.
    if canonical_str.starts_with("\\\\?\\UNC\\") {
        return Err("Opening remote UNC/network paths directly is blocked for security".to_string());
    }
    let clean_display = canonical_str
        .strip_prefix("\\\\?\\")
        .unwrap_or(&canonical_str);

    if is_sensitive_app_data_path(&canonical) {
        return Err("Opening internal application data files is blocked for security".to_string());
    }

    // Check executable/script extensions on BOTH files and directory bundles (macOS `.app`/`.workflow`)
    if is_dangerous_executable_path(&canonical) {
        return Err(
            "Direct execution of scripts/executables is blocked for security; use Reveal in Folder instead"
                .to_string(),
        );
    }

    #[cfg(target_os = "windows")]
    {
        return shell_execute_open(clean_display);
    }

    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(clean_display)
            .spawn()
            .map_err(|e| format!("Failed to open file: {}", e))?;
        return Ok(());
    }

    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(clean_display)
            .spawn()
            .map_err(|e| format!("Failed to open file: {}", e))?;
        return Ok(());
    }

    #[allow(unreachable_code)]
    Ok(())
}

/// Safely open an existing local non-UNC directory (e.g. app data dir) in the OS file manager.
/// Unlike `open_local_file_safely`, this permits opening the app's own data directory itself
/// while strictly rejecting files, scripts, executables, and UNC/network paths.
pub fn open_directory_safely(dir_path: &Path) -> Result<(), String> {
    let raw = dir_path.to_string_lossy();
    let canonical = canonicalize_non_unc_path(&raw)?;
    if !canonical.is_dir() {
        return Err("Target path is not a directory".to_string());
    }
    if is_dangerous_executable_path(&canonical) {
        return Err("Opening executable bundle directories directly is blocked for security".to_string());
    }
    let canonical_str = canonical.to_string_lossy();
    let clean_display = canonical_str
        .strip_prefix("\\\\?\\")
        .unwrap_or(&canonical_str);

    #[cfg(target_os = "windows")]
    {
        return shell_execute_open(clean_display);
    }

    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(clean_display)
            .spawn()
            .map_err(|e| format!("Failed to open directory: {}", e))?;
        return Ok(());
    }

    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(clean_display)
            .spawn()
            .map_err(|e| format!("Failed to open directory: {}", e))?;
        return Ok(());
    }

    #[allow(unreachable_code)]
    Ok(())
}

/// Reveal an existing local file or image inside the OS file manager (selecting the target on Windows/macOS).
pub fn reveal_path_in_explorer(path: &Path) -> Result<(), String> {
    let canonical = canonicalize_non_unc_path(&path.to_string_lossy())?;
    let path = canonical.as_path();
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let path_str = path.to_string_lossy();
        let clean = path_str.strip_prefix("\\\\?\\").unwrap_or(&path_str);
        if clean.contains('"') || clean.chars().any(|c| c.is_control()) {
            return Err("Invalid characters in file path".to_string());
        }
        std::process::Command::new("explorer")
            .raw_arg(format!("/select,\"{}\"", clean))
            .spawn()
            .map_err(|e| format!("Failed to reveal in folder: {}", e))?;
    }

    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg("-R")
            .arg(path)
            .spawn()
            .map_err(|e| format!("Failed to reveal in folder: {}", e))?;
    }

    #[cfg(target_os = "linux")]
    {
        if let Some(parent) = path.parent() {
            std::process::Command::new("xdg-open")
                .arg(parent)
                .spawn()
                .map_err(|e| format!("Failed to reveal in folder: {}", e))?;
        } else {
            return Err("Cannot determine parent folder".to_string());
        }
    }

    Ok(())
}

/// Safe metadata & bounded 4KB UTF-8 text preview for file clipboard items (blocks UNC paths).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ImageFileMeta {
    pub width: u32,
    pub height: u32,
    pub file_size_bytes: u64,
    pub format_label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntryPreview {
    pub path: String,
    pub name: String,
    pub parent_dir: String,
    pub exists: bool,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub text_snippet: Option<String>,
    pub image_meta: Option<ImageFileMeta>,
}

const MAX_PREVIEW_IMAGE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_PREVIEW_IMAGE_DIMENSION: u32 = 32_768;

fn is_previewable_image_extension(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "ico" | "tif" | "tiff"
    )
}

fn image_format_label(fmt: Option<image::ImageFormat>, path: &Path) -> String {
    if let Some(f) = fmt {
        let label = match f {
            image::ImageFormat::Png => "PNG",
            image::ImageFormat::Jpeg => "JPEG",
            image::ImageFormat::WebP => "WEBP",
            image::ImageFormat::Gif => "GIF",
            image::ImageFormat::Bmp => "BMP",
            image::ImageFormat::Ico => "ICO",
            image::ImageFormat::Tiff => "TIFF",
            _ => "",
        };
        if !label.is_empty() {
            return label.to_string();
        }
    }
    path.extension()
        .and_then(|e| e.to_str())
        .map(|s| s.trim().to_ascii_uppercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "IMG".to_string())
}

fn probe_canonical_image_meta(canonical: &Path, size_bytes: u64) -> Option<ImageFileMeta> {
    if size_bytes == 0 || size_bytes > MAX_PREVIEW_IMAGE_BYTES {
        return None;
    }
    let reader = image::ImageReader::open(canonical)
        .ok()?
        .with_guessed_format()
        .ok()?;
    let format_label = image_format_label(reader.format(), canonical);
    let (width, height) = reader.into_dimensions().ok()?;
    if width == 0
        || height == 0
        || width > MAX_PREVIEW_IMAGE_DIMENSION
        || height > MAX_PREVIEW_IMAGE_DIMENSION
    {
        return None;
    }
    Some(ImageFileMeta {
        width,
        height,
        file_size_bytes: size_bytes,
        format_label,
    })
}

/// Header-only, zero-pixel-decode image metadata probe (dimensions, byte size, format).
/// Rejects UNC/network paths to avoid UI/background stalls on unreachable shares.
pub fn probe_image_file_meta(raw_path: &str) -> Option<ImageFileMeta> {
    let clean = raw_path.trim().trim_matches('"');
    if clean.is_empty() {
        return None;
    }
    let canonical = canonicalize_non_unc_path(clean).ok()?;
    let meta = std::fs::metadata(&canonical).ok()?;
    if meta.is_dir() {
        return None;
    }
    probe_canonical_image_meta(&canonical, meta.len())
}

fn is_previewable_text_extension(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "txt"
            | "md"
            | "markdown"
            | "json"
            | "yaml"
            | "yml"
            | "toml"
            | "xml"
            | "csv"
            | "tsv"
            | "ini"
            | "conf"
            | "cfg"
            | "env"
            | "log"
            | "rs"
            | "py"
            | "js"
            | "jsx"
            | "ts"
            | "tsx"
            | "go"
            | "java"
            | "c"
            | "h"
            | "cpp"
            | "hpp"
            | "cs"
            | "sh"
            | "ps1"
            | "bat"
            | "cmd"
            | "sql"
            | "html"
            | "css"
            | "scss"
    )
}

/// Return the longest prefix length of `buf` that does not split a trailing multi-byte UTF-8
/// codepoint (e.g. when reading a fixed 4KB byte window of a UTF-8 file containing CJK text).
fn utf8_safe_prefix_len(buf: &[u8]) -> usize {
    if buf.is_empty() {
        return 0;
    }
    match std::str::from_utf8(buf) {
        Ok(_) => return buf.len(),
        Err(err) if err.error_len().is_none() => return err.valid_up_to(),
        Err(_) => {}
    }
    let len = buf.len();
    let max_back = len.min(3);
    let mut start = len - 1;
    let mut cont_count = 0usize;
    while cont_count < max_back && (buf[start] & 0xC0) == 0x80 {
        if start == 0 {
            return len;
        }
        start -= 1;
        cont_count += 1;
    }
    let lead = buf[start];
    let expected_len = if lead & 0x80 == 0x00 {
        1
    } else if lead & 0xE0 == 0xC0 {
        2
    } else if lead & 0xF0 == 0xE0 {
        3
    } else if lead & 0xF8 == 0xF0 {
        4
    } else {
        return len;
    };
    if expected_len > 1 && len - start < expected_len {
        start
    } else {
        len
    }
}

fn is_readable_text_preview(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    let mut total = 0usize;
    let mut suspicious = 0usize;
    for ch in trimmed.chars() {
        total += 1;
        if ch == '\u{FFFD}' || (ch.is_control() && !matches!(ch, '\n' | '\r' | '\t')) {
            suspicious += 1;
        }
    }
    total > 0 && suspicious.saturating_mul(20) <= total
}

fn decode_text_preview_snippet(buf: &[u8]) -> Option<String> {
    if buf.is_empty() {
        return None;
    }
    // 1. UTF-16 LE / BE BOM
    if let Some(rest) = buf.strip_prefix(&[0xFF, 0xFE]) {
        let even_len = rest.len() & !1;
        if even_len == 0 {
            return None;
        }
        let mut decoder = encoding_rs::UTF_16LE.new_decoder_without_bom_handling();
        let mut out = String::with_capacity(even_len);
        let (_, _, had_errors) = decoder.decode_to_string(&rest[..even_len], &mut out, false);
        if had_errors || !is_readable_text_preview(&out) {
            return None;
        }
        return Some(out.trim().to_string());
    }
    if let Some(rest) = buf.strip_prefix(&[0xFE, 0xFF]) {
        let even_len = rest.len() & !1;
        if even_len == 0 {
            return None;
        }
        let mut decoder = encoding_rs::UTF_16BE.new_decoder_without_bom_handling();
        let mut out = String::with_capacity(even_len);
        let (_, _, had_errors) = decoder.decode_to_string(&rest[..even_len], &mut out, false);
        if had_errors || !is_readable_text_preview(&out) {
            return None;
        }
        return Some(out.trim().to_string());
    }
    // 2. UTF-8 BOM
    if let Some(rest) = buf.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        let safe_len = utf8_safe_prefix_len(rest);
        let text = std::str::from_utf8(&rest[..safe_len]).ok()?;
        if !is_readable_text_preview(text) {
            return None;
        }
        return Some(text.trim().to_string());
    }
    // 3. No BOM: reject binary NUL bytes
    if buf.contains(&0) {
        return None;
    }
    // Try strict UTF-8 first (zero allocation/overhead for valid UTF-8)
    let safe_len = utf8_safe_prefix_len(buf);
    if let Ok(text) = std::str::from_utf8(&buf[..safe_len]) {
        if is_readable_text_preview(text) {
            return Some(text.trim().to_string());
        }
        return None;
    }
    // Fallback to GB18030 (superset of GBK/GB2312) for common Chinese Windows text files
    let mut decoder = encoding_rs::GB18030.new_decoder();
    let mut out = String::with_capacity(buf.len().saturating_mul(2));
    let (_, _, had_errors) = decoder.decode_to_string(buf, &mut out, false);
    if had_errors || !is_readable_text_preview(&out) {
        return None;
    }
    Some(out.trim().to_string())
}

pub fn inspect_file_entries(raw_paths: &str) -> Vec<FileEntryPreview> {
    use std::io::Read as _;

    let lines: Vec<&str> = raw_paths
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take(12)
        .collect();
    let allow_text_snippet = lines.len() == 1;

    lines
        .into_iter()
        .map(|raw| {
            let clean = raw.trim_matches('"');
            let p = Path::new(clean);
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(clean)
                .to_string();
            let parent_dir = p
                .parent()
                .map(|d| d.to_string_lossy().to_string())
                .unwrap_or_default();

            // Canonicalize upfront to reject UNC/network paths (including symlinks resolving to UNC)
            // and normalize Windows `\\?\` prefixes before sensitive app-data containment checks.
            let Ok(canonical) = canonicalize_non_unc_path(clean) else {
                return FileEntryPreview {
                    path: clean.to_string(),
                    name,
                    parent_dir,
                    exists: false,
                    is_dir: false,
                    size_bytes: 0,
                    text_snippet: None,
                    image_meta: None,
                };
            };

            match std::fs::metadata(&canonical) {
                Ok(meta) => {
                    let is_dir = meta.is_dir();
                    let size_bytes = if is_dir { 0 } else { meta.len() };
                    let ext = canonical.extension().and_then(|e| e.to_str());
                    let is_safe_single =
                        allow_text_snippet && !is_dir && size_bytes > 0 && !is_sensitive_app_data_path(&canonical);
                    let text_snippet = if is_safe_single
                        && ext.is_some_and(is_previewable_text_extension)
                    {
                        std::fs::File::open(&canonical).ok().and_then(|mut f| {
                            let mut buf = vec![0u8; (size_bytes as usize).min(4096)];
                            let n = f.read(&mut buf).ok()?;
                            buf.truncate(n);
                            decode_text_preview_snippet(&buf)
                        })
                    } else {
                        None
                    };
                    let image_meta = if is_safe_single
                        && ext.is_some_and(is_previewable_image_extension)
                    {
                        probe_canonical_image_meta(&canonical, size_bytes)
                    } else {
                        None
                    };
                    FileEntryPreview {
                        path: clean.to_string(),
                        name,
                        parent_dir,
                        exists: true,
                        is_dir,
                        size_bytes,
                        text_snippet,
                        image_meta,
                    }
                }
                Err(_) => FileEntryPreview {
                    path: clean.to_string(),
                    name,
                    parent_dir,
                    exists: false,
                    is_dir: false,
                    size_bytes: 0,
                    text_snippet: None,
                    image_meta: None,
                },
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_http_urls_and_blocks_dangerous_schemes_and_injection() {
        assert_eq!(
            validate_http_url("https://translate.google.com/?sl=auto&tl=zh-CN&text=hi").unwrap(),
            "https://translate.google.com/?sl=auto&tl=zh-CN&text=hi"
        );
        assert!(validate_http_url("http://example.com/path?a=1&b=2").is_ok());
        assert!(validate_http_url("file:///C:/Windows/win.ini").is_err());
        assert!(validate_http_url("javascript:alert(1)").is_err());
        assert!(validate_http_url("ms-msdt:/id").is_err());
        assert!(validate_http_url("calc.exe").is_err());
        assert!(validate_http_url("https://example.com\ncalc.exe").is_err());
    }

    #[test]
    fn blocks_unc_paths_and_executable_extensions() {
        assert!(is_unc_or_network_path(r"\\attacker\share\payload.exe"));
        assert!(is_unc_or_network_path("//attacker/share/doc.pdf"));
        assert!(!is_unc_or_network_path(r"C:\Users\demo\report.pdf"));

        assert!(is_dangerous_executable_path(Path::new("setup.exe")));
        assert!(is_dangerous_executable_path(Path::new("SCRIPT.PS1")));
        assert!(is_dangerous_executable_path(Path::new("shortcut.lnk")));
        assert!(is_dangerous_executable_path(Path::new("run.bat")));
        assert!(!is_dangerous_executable_path(Path::new("report.pdf")));
        assert!(!is_dangerous_executable_path(Path::new("photo.png")));
    }

    #[test]
    fn enforces_directory_containment() {
        let dir = std::env::temp_dir().join(format!("qollect_contain_{}", uuid::Uuid::new_v4()));
        let outside = std::env::temp_dir().join(format!("qollect_outside_{}.txt", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let inside = dir.join("ok.png");
        std::fs::write(&inside, b"png").unwrap();
        std::fs::write(&outside, b"secret").unwrap();

        assert!(is_path_within_dir(&inside, &dir));
        assert!(!is_path_within_dir(&outside, &dir));

        // Calling `canonicalize_non_unc_path` twice (as in RevealItemInFolder -> reveal_path_in_explorer)
        // must remain idempotent and never misclassify a stripped Windows local path as UNC.
        let once = canonicalize_non_unc_path(&inside.to_string_lossy()).unwrap();
        let twice = canonicalize_non_unc_path(&once.to_string_lossy()).unwrap();
        assert_eq!(once, twice);
        assert!(!once.to_string_lossy().starts_with(r"\\?\"));
        assert_eq!(
            strip_local_verbatim_prefix(PathBuf::from(r"\\?\C:\Users\demo\pic.png")),
            PathBuf::from(r"C:\Users\demo\pic.png")
        );
        assert_eq!(
            strip_local_verbatim_prefix(PathBuf::from(r"\\?\UNC\srv\share\pic.png")),
            PathBuf::from(r"\\?\UNC\srv\share\pic.png")
        );

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_file(&outside);
    }

    #[test]
    fn utf8_safe_prefix_len_never_splits_trailing_multibyte_chars() {
        assert_eq!(utf8_safe_prefix_len(b""), 0);
        assert_eq!(utf8_safe_prefix_len(b"ascii"), 5);

        let zh = "中文测试".as_bytes(); // 12 bytes (4 x 3)
        assert_eq!(utf8_safe_prefix_len(zh), 12);
        assert_eq!(utf8_safe_prefix_len(&zh[..11]), 9); // 2 bytes of 4th char trimmed
        assert_eq!(utf8_safe_prefix_len(&zh[..10]), 9); // 1 byte of 4th char trimmed
        assert_eq!(utf8_safe_prefix_len(&zh[..9]), 9);

        let emoji = "hi🚀".as_bytes(); // 2 + 4 = 6 bytes
        assert_eq!(utf8_safe_prefix_len(emoji), 6);
        assert_eq!(utf8_safe_prefix_len(&emoji[..5]), 2);
        assert_eq!(utf8_safe_prefix_len(&emoji[..4]), 2);
        assert_eq!(utf8_safe_prefix_len(&emoji[..3]), 2);

        // Earlier invalid byte + truncated trailing UTF-8 char
        let mixed = [0xFF, b'a', 0xE4, 0xB8];
        assert_eq!(utf8_safe_prefix_len(&mixed), 2);
    }

    #[test]
    fn inspect_file_entries_truncates_4kb_cjk_preview_without_replacement_char() {
        let path = std::env::temp_dir().join(format!("qollect_utf8_preview_{}.txt", uuid::Uuid::new_v4()));
        // 4096 % 3 == 1, so repeating 3-byte Chinese chars splits mid-character at 4096 bytes.
        let body = "剪".repeat(2000); // 6000 bytes
        std::fs::write(&path, body.as_bytes()).unwrap();

        let entries = inspect_file_entries(&path.to_string_lossy());
        assert_eq!(entries.len(), 1);
        assert!(entries[0].exists);
        let snippet = entries[0].text_snippet.as_deref().expect("text snippet");
        assert!(!snippet.contains('\u{FFFD}'));
        assert!(snippet.len() <= 4096);
        assert_eq!(snippet.len() % 3, 0);

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn decode_text_preview_supports_utf8_bom_utf16le_gb18030_and_rejects_garble() {
        // UTF-8 BOM
        let mut utf8_bom = vec![0xEF, 0xBB, 0xBF];
        utf8_bom.extend_from_slice("你好 UTF-8 BOM".as_bytes());
        assert_eq!(
            decode_text_preview_snippet(&utf8_bom).as_deref(),
            Some("你好 UTF-8 BOM")
        );

        // GB18030 / GBK Chinese
        let (gbk_bytes, _, had_err) = encoding_rs::GB18030.encode("账单明细：玩玩爱情的游戏 106.1KB");
        assert!(!had_err);
        assert_eq!(
            decode_text_preview_snippet(&gbk_bytes).as_deref(),
            Some("账单明细：玩玩爱情的游戏 106.1KB")
        );

        // UTF-16 LE BOM Chinese
        let mut utf16_le = vec![0xFF, 0xFE];
        for unit in "你好 UTF-16 预览".encode_utf16() {
            utf16_le.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(
            decode_text_preview_snippet(&utf16_le).as_deref(),
            Some("你好 UTF-16 预览")
        );

        // Non-NUL garbled/control byte stream triggers hard melt-down (>5% invalid/control)
        let garble: Vec<u8> = [0x01u8, 0x02, 0x03, 0x04, 0xFF, 0xFE, 0x81, 0x30]
            .into_iter()
            .cycle()
            .take(128)
            .collect();
        // Also test a non-BOM stream with control chars and invalid GB18030 tail/sequences
        let non_bom_garble: Vec<u8> = [0x01u8, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08]
            .into_iter()
            .cycle()
            .take(64)
            .collect();
        assert_eq!(decode_text_preview_snippet(&non_bom_garble), None);
        assert_eq!(decode_text_preview_snippet(&garble), None);

        // Wait: ensure UTF-8 with valid Chinese chars + trailing split byte still works
        let mut utf8_split = "中文截断测试".as_bytes().to_vec();
        utf8_split.push(0xE4); // incomplete 3-byte lead
        assert_eq!(
            decode_text_preview_snippet(&utf8_split).as_deref(),
            Some("中文截断测试")
        );
    }

    #[test]
    fn probe_image_file_meta_reads_png_header_and_single_file_preview_populates_it() {
        let dir = std::env::temp_dir().join(format!(
            "qollect-img-probe-test-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let img_path = dir.join("sample.png");
        let img = image::RgbaImage::from_pixel(32, 18, image::Rgba([0x10, 0x80, 0xFF, 0xFF]));
        img.save(&img_path).unwrap();

        let meta = probe_image_file_meta(img_path.to_str().unwrap()).expect("png header meta");
        assert_eq!(meta.width, 32);
        assert_eq!(meta.height, 18);
        assert_eq!(meta.format_label, "PNG");
        assert!(meta.file_size_bytes > 0);

        // Single image file entry carries image_meta without text_snippet.
        let single = inspect_file_entries(img_path.to_str().unwrap());
        assert_eq!(single.len(), 1);
        assert!(single[0].exists);
        assert_eq!(single[0].image_meta, Some(meta.clone()));
        assert!(single[0].text_snippet.is_none());

        // Multi-file selection skips single-file image probing to keep list fast.
        let second_path = dir.join("second.png");
        std::fs::copy(&img_path, &second_path).unwrap();
        let multi = inspect_file_entries(&format!(
            "{}\n{}",
            img_path.display(),
            second_path.display()
        ));
        assert_eq!(multi.len(), 2);
        assert!(multi[0].image_meta.is_none());
        assert!(multi[1].image_meta.is_none());

        // Non-image / missing paths return None cleanly.
        let txt_path = dir.join("note.txt");
        std::fs::write(&txt_path, "hello").unwrap();
        assert!(probe_image_file_meta(txt_path.to_str().unwrap()).is_none());
        assert!(probe_image_file_meta(dir.join("missing.png").to_str().unwrap()).is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
