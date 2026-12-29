use parking_lot::Mutex;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const LOG_MAX_BYTES: usize = 512 * 1024;
const LOG_KEEP_BYTES: usize = 256 * 1024;
const MAX_RUNTIME_MSG_CHARS: usize = 600;

static LOG_WRITE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn log_write_lock() -> &'static Mutex<()> {
    LOG_WRITE_LOCK.get_or_init(|| Mutex::new(()))
}

fn crash_log_path() -> PathBuf {
    crate::config::secure_store::authoritative_app_data_dir().join("crash.log")
}

fn runtime_log_path() -> PathBuf {
    crate::config::secure_store::authoritative_app_data_dir().join("runtime.log")
}

fn trim_utf8_tail_at_line(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut start = text.len() - max_bytes;
    while start < text.len() && !text.is_char_boundary(start) {
        start += 1;
    }
    if let Some(rel) = text[start..].find('\n') {
        let next = start + rel + 1;
        if next < text.len() {
            return &text[next..];
        }
    }
    &text[start..]
}

fn append_bounded_line(path: &Path, entry: &str) {
    let Some(_guard) = log_write_lock().try_lock() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let existing_len = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0) as usize;
    if existing_len + entry.len() > LOG_MAX_BYTES {
        let prev = std::fs::read_to_string(path).unwrap_or_default();
        let mut combined = String::with_capacity(prev.len() + entry.len());
        combined.push_str(&prev);
        combined.push_str(entry);
        let kept = trim_utf8_tail_at_line(&combined, LOG_KEEP_BYTES);
        let _ = std::fs::write(path, kept);
        return;
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = file.write_all(entry.as_bytes());
        let _ = file.flush();
    }
}

fn is_sensitive_key(key: &str) -> bool {
    matches!(
        key,
        "api_key"
            | "apikey"
            | "api-key"
            | "x-api-key"
            | "token"
            | "access_token"
            | "refresh_token"
            | "id_token"
            | "password"
            | "passwd"
            | "pwd"
            | "secret"
            | "secret_key"
            | "client_secret"
            | "authorization"
            | "qollect_token"
            | "auth_token"
    )
}

fn is_secret_token(token: &str) -> bool {
    (token.starts_with("sk-") && token.len() >= 16)
        || (token.starts_with("ghp_") && token.len() >= 16)
        || (token.starts_with("github_pat_") && token.len() >= 20)
        || (token.starts_with("glpat-") && token.len() >= 16)
        || (token.starts_with("AIza") && token.len() >= 20)
        || ((token.starts_with("AKIA") || token.starts_with("ASIA"))
            && token.len() == 20
            && token.bytes().all(|b| b.is_ascii_alphanumeric()))
        || (token.starts_with("eyJ")
            && token.len() >= 36
            && token.split('.').count() == 3)
}

/// Flatten newlines, redact common credentials/URL userinfo, and truncate safely.
pub fn sanitize_log_message(input: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(input.len().min(max_chars + 16));
    let mut words = input.split_whitespace().peekable();
    let mut first = true;

    while let Some(word) = words.next() {
        if !first {
            out.push(' ');
        }
        first = false;

        let lower = word
            .trim_matches(|c: char| matches!(c, '"' | '\'' | ',' | ';'))
            .to_ascii_lowercase();
        if lower == "bearer" || lower == "basic" {
            out.push_str(if lower == "bearer" { "Bearer" } else { "Basic" });
            if words.peek().is_some() {
                let _ = words.next();
                out.push_str(" [REDACTED]");
            }
            continue;
        }

        if let Some(scheme_pos) = word.find("://") {
            let auth_start = scheme_pos + 3;
            let auth_end = word[auth_start..]
                .find(|c| matches!(c, '/' | '?' | '#'))
                .map(|i| auth_start + i)
                .unwrap_or(word.len());
            if let Some(at_rel) = word[auth_start..auth_end].rfind('@') {
                let mut redacted = word.to_string();
                redacted.replace_range(auth_start..auth_start + at_rel, "[REDACTED]");
                out.push_str(&redacted);
                continue;
            }
        }

        if let Some(sep) = word.find('=').or_else(|| word.find(':')) {
            let key = word[..sep]
                .trim_matches(|c: char| matches!(c, '"' | '\'' | '(' | '{' | '['))
                .to_ascii_lowercase();
            if is_sensitive_key(&key) {
                out.push_str(&word[..=sep]);
                if word[sep + 1..].is_empty() {
                    if words.peek().is_some() {
                        let _ = words.next();
                        out.push_str(" [REDACTED]");
                    }
                } else {
                    out.push_str("[REDACTED]");
                }
                continue;
            }
        }

        let stripped = word.trim_matches(|c: char| {
            matches!(c, '"' | '\'' | ',' | ';' | ')' | '(' | '{' | '}' | '[' | ']')
        });
        if is_secret_token(stripped) {
            out.push_str("[REDACTED]");
        } else {
            out.push_str(word);
        }
    }

    if out.chars().count() <= max_chars {
        out
    } else {
        let mut truncated: String = out.chars().take(max_chars).collect();
        truncated.push_str("...");
        truncated
    }
}

pub fn log_runtime(level: &str, scope: &str, message: &str) {
    if cfg!(test) {
        return;
    }
    let ts = chrono::Utc::now().format("%Y-%m-%d %H:%M:%S UTC");
    let clean = sanitize_log_message(message, MAX_RUNTIME_MSG_CHARS);
    let line = format!("[{ts}] [{level}] [{scope}] {clean}\n");
    append_bounded_line(&runtime_log_path(), &line);
}

pub fn format_lifecycle_event(event: &str, details: &str, ts: &str, pid: u32) -> String {
    let clean = sanitize_log_message(details, 400);
    format!(
        "=== EVENT {event} at {ts} ===\nVersion: Qollect v{} ({}/{})\nPID: {pid}\nDetails: {clean}\n\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
    )
}

pub fn format_panic_entry(
    raw_message: &str,
    location: &str,
    backtrace: &str,
    ts: &str,
    pid: u32,
) -> String {
    let message = sanitize_log_message(raw_message, 1000);
    format!(
        "=== CRASH at {ts} ===\nVersion: Qollect v{} ({}/{})\nPID: {pid}\nMessage: {message}\nLocation: {location}\nBacktrace:\n{backtrace}\n\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
    )
}

pub fn record_lifecycle_event(event: &str, details: &str) {
    if cfg!(test) {
        return;
    }
    let ts = chrono::Utc::now().format("%Y-%m-%d %H:%M:%S UTC").to_string();
    let entry = format_lifecycle_event(event, details, &ts, std::process::id());
    append_bounded_line(&crash_log_path(), &entry);
}

#[cfg(target_os = "windows")]
mod windows_seh {
    use parking_lot::Mutex;
    use std::ffi::c_void;
    use std::io::Write;
    use std::path::PathBuf;
    use std::sync::OnceLock;

    const EXCEPTION_CONTINUE_SEARCH: i32 = 0;

    #[repr(C)]
    struct ExceptionRecord {
        exception_code: u32,
        exception_flags: u32,
        exception_record: *const ExceptionRecord,
        exception_address: *const c_void,
        number_parameters: u32,
    }

    #[repr(C)]
    struct ExceptionPointers {
        exception_record: *const ExceptionRecord,
        context_record: *const c_void,
    }

    type UnhandledExceptionFilter =
        unsafe extern "system" fn(exception_info: *const ExceptionPointers) -> i32;

    extern "system" {
        fn SetUnhandledExceptionFilter(
            lp_top_level_exception_filter: Option<UnhandledExceptionFilter>,
        ) -> Option<UnhandledExceptionFilter>;
    }

    static SEH_LOG_PATH: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();

    fn seh_log_path_slot() -> &'static Mutex<Option<PathBuf>> {
        SEH_LOG_PATH.get_or_init(|| Mutex::new(None))
    }

    unsafe extern "system" fn unhandled_exception_handler(
        exception_info: *const ExceptionPointers,
    ) -> i32 {
        let (code, flags, addr) = if !exception_info.is_null() {
            let rec = (*exception_info).exception_record;
            if !rec.is_null() {
                (
                    (*rec).exception_code,
                    (*rec).exception_flags,
                    (*rec).exception_address as usize,
                )
            } else {
                (0, 0, 0)
            }
        } else {
            (0, 0, 0)
        };

        if let Some(path) = seh_log_path_slot().try_lock().and_then(|g| g.clone()) {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
            {
                let ts = chrono::Utc::now().format("%Y-%m-%d %H:%M:%S UTC");
                let _ = writeln!(
                    file,
                    "=== SEH CRASH at {ts} ===\nVersion: Qollect v{} ({}/{})\nPID: {}\nExceptionCode: 0x{code:08X}\nExceptionFlags: 0x{flags:08X}\nExceptionAddress: 0x{addr:016X}\n",
                    env!("CARGO_PKG_VERSION"),
                    std::env::consts::OS,
                    std::env::consts::ARCH,
                    std::process::id(),
                );
                let _ = file.flush();
            }
        }
        EXCEPTION_CONTINUE_SEARCH
    }

    pub fn update_log_path(log_path: PathBuf) {
        *seh_log_path_slot().lock() = Some(log_path);
    }

    pub fn install(log_path: PathBuf) {
        update_log_path(log_path);
        unsafe {
            let _ = SetUnhandledExceptionFilter(Some(unhandled_exception_handler));
        }
    }
}

pub fn refresh_log_paths() {
    #[cfg(target_os = "windows")]
    windows_seh::update_log_path(crash_log_path());
}

pub fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    #[cfg(target_os = "windows")]
    windows_seh::install(crash_log_path());

    std::panic::set_hook(Box::new(move |info| {
        let ts = chrono::Utc::now().format("%Y-%m-%d %H:%M:%S UTC");
        let raw_message = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "unknown panic".to_string()
        };
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "unknown location".to_string());
        let backtrace = std::backtrace::Backtrace::force_capture().to_string();
        let entry = format_panic_entry(
            &raw_message,
            &location,
            &backtrace,
            &ts.to_string(),
            std::process::id(),
        );
        append_bounded_line(&crash_log_path(), &entry);
        default_hook(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_secrets_and_flattens_newlines() {
        let raw = "auth failed\nBearer secret_jwt api_key=my_key_999 sk-1234567890abcdef1234 password=hunter2";
        let clean = sanitize_log_message(raw, 200);
        assert!(!clean.contains('\n'));
        assert!(!clean.contains("secret_jwt"));
        assert!(!clean.contains("my_key_999"));
        assert!(!clean.contains("sk-1234567890abcdef1234"));
        assert!(!clean.contains("hunter2"));
        assert!(clean.contains("Bearer [REDACTED]"));
        assert!(clean.contains("api_key=[REDACTED]"));
        assert!(clean.contains("password=[REDACTED]"));
    }

    #[test]
    fn trims_utf8_tail_at_line_boundary() {
        let sample = "第一行\n第二行中文\n第三行中文\n";
        let kept = trim_utf8_tail_at_line(sample, 20);
        assert!(kept.len() <= 20);
        assert!(sample.ends_with(kept));
    }

    #[test]
    fn crash_and_lifecycle_entries_include_version_os_and_redact_secrets() {
        let expected_ver = format!(
            "Version: Qollect v{} ({}/{})",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH
        );
        let ev = format_lifecycle_event(
            "FATAL_STARTUP",
            "db open failed api_key=secret123",
            "2026-12-29 14:00:00 UTC",
            42,
        );
        assert!(ev.contains("=== EVENT FATAL_STARTUP at 2026-12-29 14:00:00 UTC ==="));
        assert!(ev.contains(&expected_ver));
        assert!(ev.contains("PID: 42"));
        assert!(ev.contains("api_key=[REDACTED]"));
        assert!(!ev.contains("secret123"));

        let crash = format_panic_entry(
            "boom Bearer jwt_secret_token",
            "crates/qollect-gpui/src/main.rs:10:5",
            "0: test_frame",
            "2026-12-29 14:01:00 UTC",
            99,
        );
        assert!(crash.contains("=== CRASH at 2026-12-29 14:01:00 UTC ==="));
        assert!(crash.contains(&expected_ver));
        assert!(crash.contains("PID: 99"));
        assert!(crash.contains("Bearer [REDACTED]"));
        assert!(!crash.contains("jwt_secret_token"));
        assert!(crash.contains("Location: crates/qollect-gpui/src/main.rs:10:5"));
    }
}
