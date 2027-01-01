use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeneralConfig {
    /// 界面语言（zh-CN 或 en-US）
    #[serde(default = "default_language")]
    pub language: String,
    /// 主题模式（light / dark / system）
    #[serde(default = "default_theme_mode")]
    pub theme_mode: String,
    /// Enable global show/hide main window shortcut.
    #[serde(default = "default_toggle_window_shortcut_enabled")]
    pub toggle_window_shortcut_enabled: bool,
    /// Global shortcut for show/hide main window.
    #[serde(default = "default_toggle_window_shortcut")]
    pub toggle_window_shortcut: String,
    /// Double-click auto-paste: copy and paste to foreground app.
    #[serde(default)]
    pub auto_paste_on_double_click: bool,
    /// Allow copy actions for items captured from Qollect itself.
    #[serde(default = "default_copy_qollect_source_items")]
    pub copy_qollect_source_items: bool,
    /// Enable automatic cleanup of old data.
    #[serde(default = "default_auto_cleanup_enabled")]
    pub auto_cleanup_enabled: bool,
    /// Max number of items to keep (100–999999).
    #[serde(default = "default_cleanup_max_items")]
    pub cleanup_max_items: u32,
    /// Max age in days for items (1–3650).
    #[serde(default = "default_cleanup_max_age_days")]
    pub cleanup_max_age_days: u32,
    /// Whether startup should default to favorites-only history view.
    #[serde(default)]
    pub startup_favorites_view_enabled: bool,
    /// Enable autostart on system boot.
    #[serde(default = "default_autostart_enabled")]
    pub autostart_enabled: bool,
    /// Filter out meaningless micro text (<= 2 routine chars) and noisy isolated verification digits (3-6 digits).
    #[serde(default = "default_filter_noise_digits_enabled")]
    pub filter_noise_digits_enabled: bool,
    /// Ignore sensitive clipboard entries from password managers (1Password, Bitwarden, KeePassXC).
    #[serde(default = "default_ignore_sensitive_clipboard_enabled")]
    pub ignore_sensitive_clipboard_enabled: bool,
    /// Automatically collapse duplicate/identical hash items and touch updated_at to move to top.
    #[serde(default = "default_collapse_duplicate_items_enabled")]
    pub collapse_duplicate_items_enabled: bool,
    /// User-configured application names/executables excluded from clipboard capture (case-insensitive, `.exe` optional).
    #[serde(default)]
    pub excluded_apps: Vec<String>,
    /// HUD wake placement strategy: `"center"` (default upper-center), `"cursor"` (near mouse), `"caret"` (near input caret with cursor fallback), or `"last"` (remembered drag position).
    #[serde(default = "default_hud_position_mode")]
    pub hud_position_mode: String,
    /// Single-click card behavior: `"focus"` (instant select, default) or `"paste"` (immediate paste).
    #[serde(default = "default_single_click_action")]
    pub single_click_action: String,
}

fn default_hud_position_mode() -> String {
    "center".to_string()
}

fn default_single_click_action() -> String {
    "focus".to_string()
}

fn default_collapse_duplicate_items_enabled() -> bool {
    true
}

fn default_ignore_sensitive_clipboard_enabled() -> bool {
    true
}

fn default_filter_noise_digits_enabled() -> bool {
    false
}

fn default_language() -> String {
    "zh-CN".to_string()
}

fn default_theme_mode() -> String {
    "system".to_string()
}

fn default_toggle_window_shortcut_enabled() -> bool {
    true
}

fn default_toggle_window_shortcut() -> String {
    "alt+x".to_string()
}

fn default_auto_cleanup_enabled() -> bool {
    true
}

fn default_copy_qollect_source_items() -> bool {
    false
}

fn default_cleanup_max_items() -> u32 {
    50000
}

fn default_cleanup_max_age_days() -> u32 {
    90
}

fn default_autostart_enabled() -> bool {
    true
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            language: crate::locale::get_system_language(),
            theme_mode: "system".to_string(),
            toggle_window_shortcut_enabled: true,
            toggle_window_shortcut: default_toggle_window_shortcut(),
            auto_paste_on_double_click: true,
            copy_qollect_source_items: default_copy_qollect_source_items(),
            auto_cleanup_enabled: true,
            cleanup_max_items: 50000,
            cleanup_max_age_days: 90,
            startup_favorites_view_enabled: false,
            autostart_enabled: default_autostart_enabled(),
            filter_noise_digits_enabled: default_filter_noise_digits_enabled(),
            ignore_sensitive_clipboard_enabled: default_ignore_sensitive_clipboard_enabled(),
            collapse_duplicate_items_enabled: default_collapse_duplicate_items_enabled(),
            excluded_apps: Vec::new(),
            hud_position_mode: default_hud_position_mode(),
            single_click_action: default_single_click_action(),
        }
    }
}

pub fn normalize_excluded_app_token(raw: &str) -> String {
    let trimmed = raw.trim().to_ascii_lowercase();
    let basename = trimmed.rsplit(['\\', '/']).next().unwrap_or(&trimmed);
    basename
        .strip_suffix(".exe")
        .or_else(|| basename.strip_suffix(".app"))
        .unwrap_or(basename)
        .trim()
        .to_string()
}

pub fn parse_excluded_apps_list(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    for token in raw.split([',', ';', '\n', '\u{ff0c}', '\u{ff1b}']) {
        let norm = normalize_excluded_app_token(token);
        if !norm.is_empty() && !out.iter().any(|existing: &String| existing == &norm) {
            out.push(norm);
        }
    }
    out
}

impl GeneralConfig {
    /// Returns true if `source_app` matches any user-configured excluded app entry
    /// (case-insensitive, ignoring `.exe` / `.app` suffix).
    pub fn is_source_app_excluded(&self, source_app: &str) -> bool {
        if self.excluded_apps.is_empty() {
            return false;
        }
        let target = normalize_excluded_app_token(source_app);
        if target.is_empty() || target == "unknown" {
            return false;
        }
        self.excluded_apps
            .iter()
            .any(|entry| normalize_excluded_app_token(entry) == target)
    }

    /// 验证并修正配置值
    pub fn validate(&mut self) {
        if !["light", "dark", "system"].contains(&self.theme_mode.as_str()) {
            self.theme_mode = "system".to_string();
        }
        self.toggle_window_shortcut = self.toggle_window_shortcut.trim().to_ascii_lowercase();
        if self.toggle_window_shortcut.is_empty() {
            self.toggle_window_shortcut = default_toggle_window_shortcut();
        }
        self.cleanup_max_items = self.cleanup_max_items.clamp(100, 999999);
        self.cleanup_max_age_days = self.cleanup_max_age_days.clamp(1, 3650);
        if !["center", "cursor", "caret", "last"].contains(&self.hud_position_mode.as_str()) {
            self.hud_position_mode = default_hud_position_mode();
        }
        if !["focus", "paste"].contains(&self.single_click_action.as_str()) {
            self.single_click_action = default_single_click_action();
        }
        let mut deduped = Vec::with_capacity(self.excluded_apps.len());
        for raw in &self.excluded_apps {
            let norm = normalize_excluded_app_token(raw);
            if !norm.is_empty() && !deduped.iter().any(|e| e == &norm) {
                deduped.push(norm);
            }
        }
        self.excluded_apps = deduped;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_general_config_json_ignores_removed_fields() {
        let legacy_json = r#"{
            "language": "zh-CN",
            "theme_mode": "dark",
            "chat_context_capture_enabled": true,
            "chat_context_capture_mode": "cloud_llm",
            "lock_password_hash": "legacy-hash",
            "workbench_panel_enabled": true,
            "copy_on_select_enabled": true,
            "copy_on_select_double_click_enabled": false,
            "copy_on_select_smart_replace_enabled": false,
            "copy_on_select_key_fallback_enabled": true,
            "text_chunk_splitter_enabled": true,
            "history_tag_shortcut_enabled": true,
            "auto_layout_switch_enabled": false,
            "accent_color": "purple",
            "input_capture_enabled": true
        }"#;
        let parsed: GeneralConfig =
            serde_json::from_str(legacy_json).expect("deserialize legacy GeneralConfig");
        assert_eq!(parsed.language, "zh-CN");
        assert_eq!(parsed.theme_mode, "dark");
        assert!(!parsed.copy_qollect_source_items);
    }

    #[test]
    fn default_config_keeps_noise_digit_filter_disabled() {
        assert!(!GeneralConfig::default().filter_noise_digits_enabled);
        let parsed: GeneralConfig = serde_json::from_str("{}").expect("default json");
        assert!(!parsed.filter_noise_digits_enabled);
        assert_eq!(parsed.hud_position_mode, "center");
        assert_eq!(parsed.single_click_action, "focus");
        assert!(parsed.excluded_apps.is_empty());
    }

    #[test]
    fn excluded_apps_matching_normalizes_case_and_exe_suffix() {
        let mut cfg = GeneralConfig {
            excluded_apps: parse_excluded_apps_list("KeePass.exe, 1Password，Bitwarden.app ; keepass"),
            hud_position_mode: "invalid".into(),
            single_click_action: "invalid".into(),
            ..GeneralConfig::default()
        };
        cfg.validate();
        assert_eq!(cfg.excluded_apps, vec!["keepass", "1password", "bitwarden"]);
        assert_eq!(cfg.hud_position_mode, "center");
        assert_eq!(cfg.single_click_action, "focus");
        cfg.hud_position_mode = "caret".into();
        cfg.validate();
        assert_eq!(cfg.hud_position_mode, "caret");
        assert!(cfg.is_source_app_excluded("KeePass.exe"));
        assert!(cfg.is_source_app_excluded("C:\\Program Files\\KeePass\\keepass.exe"));
        assert!(cfg.is_source_app_excluded("1password"));
        assert!(!cfg.is_source_app_excluded("Code.exe"));
        assert!(!cfg.is_source_app_excluded("Unknown"));
    }
}
