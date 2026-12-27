/// Detect the OS UI language and map it to supported language codes (`zh-CN` / `en-US`).
pub fn get_system_language() -> String {
    static CACHED_SYSTEM_LANG: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    CACHED_SYSTEM_LANG
        .get_or_init(|| {
            if let Some(lang) = detect_os_language() {
                return lang;
            }
            if let Ok(val) = std::env::var("LANG").or_else(|_| std::env::var("LANGUAGE")) {
                let lower = val.to_lowercase();
                if lower.starts_with("zh") {
                    return "zh-CN".to_string();
                }
            }
            "en-US".to_string()
        })
        .clone()
}

#[cfg(target_os = "windows")]
fn detect_os_language() -> Option<String> {
    extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    let langid = unsafe { GetUserDefaultUILanguage() };
    let primary = langid & 0x3FF;
    if primary == 0x04 {
        Some("zh-CN".to_string())
    } else {
        Some("en-US".to_string())
    }
}

#[cfg(target_os = "macos")]
fn detect_os_language() -> Option<String> {
    let output = std::process::Command::new("defaults")
        .args(["read", "-g", "AppleLanguages"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout).to_lowercase();
    if text.contains("zh") {
        Some("zh-CN".to_string())
    } else {
        Some("en-US".to_string())
    }
}

#[cfg(target_os = "linux")]
fn detect_os_language() -> Option<String> {
    None
}
