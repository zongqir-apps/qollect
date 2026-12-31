use std::collections::BTreeSet;

/// Win32 `RegisterHotKey` modifier bitflags (ABI-stable constants from `WinUser.h`).
pub const WIN32_MOD_ALT: u32 = 0x0001;
pub const WIN32_MOD_CONTROL: u32 = 0x0002;
pub const WIN32_MOD_SHIFT: u32 = 0x0004;
pub const WIN32_MOD_WIN: u32 = 0x0008;
pub const WIN32_MOD_NOREPEAT: u32 = 0x4000;

pub const DEFAULT_TOGGLE_SHORTCUT: &str = "alt+x";
pub const HOTKEY_SUPPRESS_MAX_MS: u64 = 450;
pub const HOTKEY_POST_KEYUP_DRAIN_MS: u64 = 60;
pub const HOTKEY_TOGGLE_DEBOUNCE_MS: u64 = 120;
pub const HOTKEY_RECENT_SHOW_GRACE_MS: u64 = 450;

/// Deterministic decision returned on global `WM_HOTKEY` toggle presses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyToggleDecision {
    IgnoreDebounce,
    HideHud,
    ShowHud,
}

/// Resolve whether a global hotkey press should debounce, hide, or show the HUD.
/// Prevents `Alt+X` from stalling when Windows foreground-lock silently rejects `SetForegroundWindow`
/// or when a second press arrives before the UI thread finishes activating the newly shown window.
pub fn decide_hotkey_toggle(
    now_ms: u64,
    last_accepted_ms: u64,
    last_show_dispatched_ms: u64,
    is_visible_not_iconic: bool,
    is_foreground: bool,
    _is_always_on_top: bool,
    _is_occluded_by_foreground: bool,
) -> HotkeyToggleDecision {
    if last_accepted_ms != 0 && now_ms.saturating_sub(last_accepted_ms) < HOTKEY_TOGGLE_DEBOUNCE_MS {
        return HotkeyToggleDecision::IgnoreDebounce;
    }
    let recently_shown = last_show_dispatched_ms != 0
        && now_ms.saturating_sub(last_show_dispatched_ms) <= HOTKEY_RECENT_SHOW_GRACE_MS;
    if is_visible_not_iconic && (is_foreground || recently_shown) {
        HotkeyToggleDecision::HideHud
    } else {
        HotkeyToggleDecision::ShowHud
    }
}

/// Parsed global hotkey specification ready for Win32 `RegisterHotKey` and tray UI display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedGlobalHotkey {
    /// Canonical lowercase representation (e.g. `"ctrl+shift+v"`).
    pub canonical: String,
    /// Human-readable display label for tray menu & tooltip (e.g. `"Alt+X"`, `"Ctrl+Shift+V"`).
    pub display_label: String,
    /// Win32 `fsModifiers` bitmask including `MOD_NOREPEAT`.
    pub win32_modifiers: u32,
    /// Win32 virtual-key code (`VK_*`).
    pub win32_vk: u32,
}

/// Deterministic state machine for Win32 `WndProc`-level global hotkey character & IME suppression.
/// Armed synchronously on `WM_HOTKEY` (both open and close) and held until the trigger key is
/// released plus a short post-keyup drain window (capped at `HOTKEY_SUPPRESS_MAX_MS`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HotkeySuppressionState {
    pub suppressed_vk: u32,
    pub deadline_ms: u64,
    pub key_released: bool,
}

impl HotkeySuppressionState {
    pub fn arm(&mut self, vk: u32, now_ms: u64) {
        self.suppressed_vk = vk;
        self.deadline_ms = now_ms.saturating_add(HOTKEY_SUPPRESS_MAX_MS);
        self.key_released = false;
    }

    pub fn on_key_up(&mut self, vk: u32, now_ms: u64) {
        if self.deadline_ms == 0 || (self.suppressed_vk != 0 && vk != self.suppressed_vk) {
            return;
        }
        self.key_released = true;
        let drain_deadline = now_ms.saturating_add(HOTKEY_POST_KEYUP_DRAIN_MS);
        if drain_deadline < self.deadline_ms {
            self.deadline_ms = drain_deadline;
        }
    }

    /// Evaluate whether an arriving `WM_CHAR` / `WM_IME_*` message should be suppressed at `WndProc`.
    pub fn should_suppress(&mut self, now_ms: u64, trigger_vk_still_pressed: bool) -> bool {
        if self.deadline_ms == 0 || now_ms > self.deadline_ms {
            *self = Self::default();
            return false;
        }
        if !self.key_released && !trigger_vk_still_pressed {
            self.key_released = true;
            let drain_deadline = now_ms.saturating_add(HOTKEY_POST_KEYUP_DRAIN_MS);
            if drain_deadline < self.deadline_ms {
                self.deadline_ms = drain_deadline;
            }
        }
        now_ms <= self.deadline_ms
    }

    /// Evaluate whether an arriving `WM_KEYDOWN` / `WM_SYSKEYDOWN` should be suppressed at `WndProc`.
    /// Blocks repeats of `suppressed_vk` and IME `VK_PROCESSKEY` while the trigger key is still held;
    /// once the trigger key is released, a distinct non-modifier keydown immediately disarms the
    /// post-keyup drain window so the user's first search character (ASCII or IME) is never eaten.
    pub fn should_suppress_key_down(
        &mut self,
        incoming_vk: u32,
        is_ime_process_key: bool,
        is_modifier_key: bool,
        now_ms: u64,
        trigger_vk_still_pressed: bool,
    ) -> bool {
        if !self.should_suppress(now_ms, trigger_vk_still_pressed) {
            return false;
        }
        if self.suppressed_vk != 0 && incoming_vk == self.suppressed_vk && trigger_vk_still_pressed {
            return true;
        }
        if is_ime_process_key && trigger_vk_still_pressed {
            return true;
        }
        if !trigger_vk_still_pressed && !is_modifier_key {
            *self = Self::default();
        }
        false
    }
}

const RESERVED_WINDOWS_CHORDS: &[&str] = &[
    "alt+tab",
    "alt+f4",
    "alt+space",
    "super+l",
    "super+d",
    "super+tab",
    "super+v",
    "ctrl+alt+delete",
    "ctrl+c",
    "ctrl+v",
    "ctrl+x",
    "ctrl+z",
    "ctrl+a",
    "ctrl+s",
];

fn normalize_token(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "control" | "ctrl" | "commandorcontrol" | "cmdorctrl" => "ctrl".to_string(),
        "alt" | "option" => "alt".to_string(),
        "shift" => "shift".to_string(),
        "super" | "win" | "windows" | "meta" | "cmd" | "command" => "super".to_string(),
        "return" | "enter" => "enter".to_string(),
        "escape" | "esc" => "esc".to_string(),
        "del" | "delete" => "delete".to_string(),
        "ins" | "insert" => "insert".to_string(),
        "spacebar" | "space" => "space".to_string(),
        "backquote" | "grave" | "`" => "`".to_string(),
        "minus" | "-" => "-".to_string(),
        "equal" | "equals" | "=" => "=".to_string(),
        "bracketleft" | "[" => "[".to_string(),
        "bracketright" | "]" => "]".to_string(),
        "backslash" | "\\" => "\\".to_string(),
        "semicolon" | ";" => ";".to_string(),
        "quote" | "apostrophe" | "'" => "'".to_string(),
        "comma" | "," => ",".to_string(),
        "period" | "." => ".".to_string(),
        "slash" | "/" => "/".to_string(),
        "arrowup" | "up" => "up".to_string(),
        "arrowdown" | "down" => "down".to_string(),
        "arrowleft" | "left" => "left".to_string(),
        "arrowright" | "right" => "right".to_string(),
        "pageup" | "pgup" => "pageup".to_string(),
        "pagedown" | "pgdn" => "pagedown".to_string(),
        other => other.to_string(),
    }
}

fn token_set(raw: &str) -> BTreeSet<String> {
    raw.split('+')
        .map(normalize_token)
        .filter(|t| !t.is_empty())
        .collect()
}

pub fn is_reserved_system_shortcut(raw: &str) -> bool {
    let candidate = token_set(raw);
    if candidate.is_empty() {
        return false;
    }
    RESERVED_WINDOWS_CHORDS
        .iter()
        .any(|reserved| token_set(reserved) == candidate)
}

fn parse_virtual_key(token: &str) -> Option<(u32, String)> {
    if token.len() == 1 {
        let b = token.as_bytes()[0];
        if b.is_ascii_lowercase() {
            let upper = (b - b'a') + b'A';
            return Some((upper as u32, (upper as char).to_string()));
        }
        if b.is_ascii_digit() {
            return Some((b as u32, (b as char).to_string()));
        }
    }

    if let Some(f_num) = token
        .strip_prefix('f')
        .and_then(|rest| rest.parse::<u32>().ok())
    {
        if (1..=24).contains(&f_num) {
            return Some((0x70 + (f_num - 1), format!("F{f_num}")));
        }
    }

    match token {
        "space" => Some((0x20, "Space".to_string())),
        "tab" => Some((0x09, "Tab".to_string())),
        "enter" => Some((0x0D, "Enter".to_string())),
        "esc" => Some((0x1B, "Esc".to_string())),
        "backspace" => Some((0x08, "Backspace".to_string())),
        "insert" => Some((0x2D, "Insert".to_string())),
        "delete" => Some((0x2E, "Delete".to_string())),
        "home" => Some((0x24, "Home".to_string())),
        "end" => Some((0x23, "End".to_string())),
        "pageup" => Some((0x21, "PageUp".to_string())),
        "pagedown" => Some((0x22, "PageDown".to_string())),
        "left" => Some((0x25, "Left".to_string())),
        "up" => Some((0x26, "Up".to_string())),
        "right" => Some((0x27, "Right".to_string())),
        "down" => Some((0x28, "Down".to_string())),
        "`" => Some((0xC0, "`".to_string())),
        "-" => Some((0xBD, "-".to_string())),
        "=" => Some((0xBB, "=".to_string())),
        "[" => Some((0xDB, "[".to_string())),
        "]" => Some((0xDD, "]".to_string())),
        "\\" => Some((0xDC, "\\".to_string())),
        ";" => Some((0xBA, ";".to_string())),
        "'" => Some((0xDE, "'".to_string())),
        "," => Some((0xBC, ",".to_string())),
        "." => Some((0xBE, ".".to_string())),
        "/" => Some((0xBF, "/".to_string())),
        _ => None,
    }
}

/// Parse a user-configured Qollect shortcut string (from `GeneralConfig.toggle_window_shortcut`)
/// into Win32 `RegisterHotKey` flags + virtual key code.
pub fn parse_global_hotkey(raw: &str) -> Result<ParsedGlobalHotkey, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Global shortcut cannot be empty".to_string());
    }
    if is_reserved_system_shortcut(trimmed) {
        return Err(format!("Shortcut '{trimmed}' is reserved by the operating system"));
    }

    let mut has_ctrl = false;
    let mut has_alt = false;
    let mut has_shift = false;
    let mut has_super = false;
    let mut trigger_key: Option<(String, u32, String)> = None;

    for part in trimmed.split('+') {
        let norm = normalize_token(part);
        if norm.is_empty() {
            return Err(format!("Malformed shortcut '{trimmed}': empty key segment"));
        }
        match norm.as_str() {
            "ctrl" => has_ctrl = true,
            "alt" => has_alt = true,
            "shift" => has_shift = true,
            "super" => has_super = true,
            other => {
                if trigger_key.is_some() {
                    return Err(format!(
                        "Shortcut '{trimmed}' cannot contain multiple non-modifier keys"
                    ));
                }
                let (vk, disp) = parse_virtual_key(other)
                    .ok_or_else(|| format!("Unsupported shortcut key '{part}' in '{trimmed}'"))?;
                trigger_key = Some((other.to_string(), vk, disp));
            }
        }
    }

    if !(has_ctrl || has_alt || has_shift || has_super) {
        return Err(format!(
            "Shortcut '{trimmed}' must include at least one modifier (Ctrl/Alt/Shift/Win)"
        ));
    }

    let (key_canon, win32_vk, key_disp) = trigger_key.ok_or_else(|| {
        format!("Shortcut '{trimmed}' must include a trigger key alongside modifiers")
    })?;

    let mut win32_modifiers = WIN32_MOD_NOREPEAT;
    let mut canon_parts = Vec::with_capacity(5);
    let mut disp_parts = Vec::with_capacity(5);

    if has_ctrl {
        win32_modifiers |= WIN32_MOD_CONTROL;
        canon_parts.push("ctrl".to_string());
        disp_parts.push("Ctrl".to_string());
    }
    if has_alt {
        win32_modifiers |= WIN32_MOD_ALT;
        canon_parts.push("alt".to_string());
        disp_parts.push("Alt".to_string());
    }
    if has_shift {
        win32_modifiers |= WIN32_MOD_SHIFT;
        canon_parts.push("shift".to_string());
        disp_parts.push("Shift".to_string());
    }
    if has_super {
        win32_modifiers |= WIN32_MOD_WIN;
        canon_parts.push("super".to_string());
        disp_parts.push("Win".to_string());
    }

    canon_parts.push(key_canon);
    disp_parts.push(key_disp);

    Ok(ParsedGlobalHotkey {
        canonical: canon_parts.join("+"),
        display_label: disp_parts.join("+"),
        win32_modifiers,
        win32_vk,
    })
}

/// Resolve the active startup hotkey from `GeneralConfig` (`toggle_window_shortcut_enabled` +
/// `toggle_window_shortcut`), falling back safely to `Alt+X` only when the string is blank.
pub fn resolve_startup_hotkey(enabled: bool, raw_shortcut: &str) -> Option<ParsedGlobalHotkey> {
    if !enabled {
        return None;
    }
    let effective = if raw_shortcut.trim().is_empty() {
        DEFAULT_TOGGLE_SHORTCUT
    } else {
        raw_shortcut.trim()
    };
    match parse_global_hotkey(effective) {
        Ok(parsed) => Some(parsed),
        Err(err) => {
            eprintln!("[qollect-gpui] Ignoring invalid global shortcut '{effective}': {err}");
            None
        }
    }
}
