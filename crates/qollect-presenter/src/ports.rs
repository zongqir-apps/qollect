//! Hexagonal OS integration ports and pure cross-layer domain rules owned by `qollect-presenter`.
//! Thin UI shells implement [`SystemIntegrationPort`] via `qollect-host` and inject it at startup;
//! view modules never import OS/Win32 crates or orchestrate side-effect rollbacks directly.

use std::path::Path;
use std::time::Duration;

use qollect_core::email::EmailRelayConfig;

pub const DEFAULT_TOGGLE_SHORTCUT: &str = "alt+x";
/// Tiered idle memory reclamation offsets after the HUD hides:
/// - `15s`: compact process heap without evicting hot working-set pages;
/// - `60s`: shrink SQLite page cache + passive WAL checkpoint + compact heap;
/// - `3600s`: deep unattended idle working-set trim (kept at 1h to avoid wakeup page-fault stutter).
pub const IDLE_MEMORY_TRIM_DELAY: Duration = Duration::from_secs(15);
pub const DEEP_IDLE_MEMORY_TRIM_DELAY: Duration = Duration::from_secs(60);
pub const WORKING_SET_EMPTY_IDLE_DELAY: Duration = Duration::from_secs(3600);

/// Platform side-effect boundary injected into `QollectPresenter` by desktop shells.
pub trait SystemIntegrationPort: Send + Sync + 'static {
    /// True when backed by a real OS autostart registry/integration provider.
    fn has_native_autostart(&self) -> bool {
        false
    }

    fn is_autostart_enabled(&self) -> bool {
        false
    }

    fn set_autostart(&self, _enabled: bool) -> Result<(), String> {
        Ok(())
    }

    /// Validate and normalize a global hotkey string (returns canonical lowercase spec).
    fn parse_and_validate_hotkey(&self, raw: &str) -> Result<String, String> {
        let trimmed = raw.trim().to_ascii_lowercase();
        if trimmed.is_empty() {
            return Err("Global shortcut cannot be empty".to_string());
        }
        Ok(trimmed)
    }

    fn rebind_global_hotkey(&self, _enabled: bool, _shortcut: &str) -> Result<(), String> {
        Ok(())
    }

    fn suspend_global_hotkey(&self) {}

    fn restore_global_hotkey(&self, _enabled: bool, _shortcut: &str) {}

    fn launch_installer_and_quit(&self, _installer_path: &Path) -> Result<(), String> {
        Ok(())
    }

    fn window_corner_radius_px(&self) -> f32 {
        10.0
    }

    fn prefers_reduced_motion(&self) -> bool {
        false
    }

    fn set_hud_position_mode(&self, _mode: &str) {}

    fn record_last_hud_position(&self, _x: i32, _y: i32) {}

    fn last_hud_position(&self) -> Option<(i32, i32)> {
        None
    }

    fn trim_process_heap(&self) {}

    fn trim_working_set(&self) {}
}

/// Safe default implementation used in headless tests and non-desktop environments.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopSystemIntegrationPort;

impl SystemIntegrationPort for NoopSystemIntegrationPort {}

/// Split comma/semicolon (ASCII or fullwidth) separated email recipient lists cleanly.
pub fn split_email_recipients(raw: &str) -> Vec<String> {
    raw.split([',', ';', '\u{ff0c}', '\u{ff1b}'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect()
}

/// Cycle SMTP encryption mode (`tls -> starttls -> none -> tls`) and return an optional
/// default port when the current port is empty or matches a standard SMTP port.
pub fn cycle_smtp_encryption(
    current_enc: &str,
    current_port: &str,
) -> (&'static str, Option<&'static str>) {
    let (next_enc, default_port) = match current_enc {
        "tls" => ("starttls", "587"),
        "starttls" => ("none", "25"),
        _ => ("tls", "465"),
    };
    let port_trim = current_port.trim();
    let suggested = matches!(port_trim, "" | "465" | "587" | "25").then_some(default_port);
    (next_enc, suggested)
}

/// Merge form field values into an [`EmailRelayConfig`] while preserving stored passwords cleanly.
#[allow(clippy::too_many_arguments)]
pub fn build_merged_email_relay_config(
    base: &EmailRelayConfig,
    enabled: bool,
    allow_insecure_certs: bool,
    smtp_host: &str,
    smtp_port_raw: &str,
    encryption: &str,
    username: &str,
    password_input: &str,
    from_address: &str,
    default_recipients_raw: &str,
    mask_empty_password: bool,
) -> EmailRelayConfig {
    let mut cfg = base.clone();
    cfg.enabled = enabled;
    cfg.allow_insecure_certs = allow_insecure_certs;
    cfg.smtp_host = smtp_host.trim().to_string();
    cfg.smtp_port = smtp_port_raw.trim().parse::<u16>().unwrap_or(465);
    cfg.encryption = if encryption.trim().is_empty() {
        "tls".to_string()
    } else {
        encryption.trim().to_string()
    };
    cfg.username = username.trim().to_string();
    cfg.password = if password_input.trim().is_empty() {
        if mask_empty_password {
            qollect_core::email::MASKED_EMAIL_PASSWORD.to_string()
        } else {
            base.password.clone()
        }
    } else {
        password_input.to_string()
    };
    cfg.from_address = from_address.trim().to_string();
    cfg.default_recipients = split_email_recipients(default_recipients_raw);
    cfg
}
