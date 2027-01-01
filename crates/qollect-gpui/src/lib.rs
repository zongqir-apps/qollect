#![forbid(unsafe_code)]

extern crate gpui_kit as gpui;

pub mod assets; pub use assets::QollectAssets;
pub mod bootstrap; pub use bootstrap::{APP_IDENTIFIER, BootstrappedRuntime, resolve_default_app_data_dir};
pub use modals::context_menu;
pub mod host; pub use host::{DEFAULT_HUD_HEIGHT_PX, DEFAULT_HUD_WIDTH_PX, HudShellHost, IDLE_MEMORY_TRIM_DELAY, MAX_HUD_HEIGHT_PX, MAX_HUD_WIDTH_PX, MIN_HUD_HEIGHT_PX, MIN_HUD_WIDTH_PX, NativeShellHost, NativeSystemIntegrationPort, attach_resident_daemon_coordinator, clamp_window_size_to_work_area, resolve_hud_window_size, resolve_hud_window_size_scaled, resolve_show_hud_window_size, resolve_show_hud_window_size_scaled};
pub mod hud_view; pub use hud_view::QollectHudView;
pub mod keymap; pub use keymap::{HUD_KEY_CONTEXT, register_hud_keybindings};
pub mod modals;
pub mod preview;
pub mod settings; pub use settings::SettingsRuntimeHandles;
pub mod theme;
pub use qollect_host::{
    DEFAULT_TOGGLE_SHORTCUT, ParsedGlobalHotkey, TrayDaemonEvent, TrayDaemonHandle, TrayMenuLabels,
    TrayMenuSnapshot, WIN32_MOD_ALT, WIN32_MOD_CONTROL, WIN32_MOD_NOREPEAT, WIN32_MOD_SHIFT,
    WIN32_MOD_WIN, build_tray_menu_labels, build_tray_tooltip, choose_window_position_centered_upper,
    is_reserved_system_shortcut, parse_global_hotkey, resolve_startup_hotkey,
    should_start_minimized_from_args,
};


#[cfg(test)]
mod tests;
