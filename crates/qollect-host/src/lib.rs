pub mod hotkey;
pub mod tray_daemon;
pub mod win32_paste;
pub mod window_ctl;

pub use hotkey::{
    is_reserved_system_shortcut, parse_global_hotkey, resolve_startup_hotkey, ParsedGlobalHotkey,
    DEFAULT_TOGGLE_SHORTCUT, WIN32_MOD_ALT, WIN32_MOD_CONTROL, WIN32_MOD_NOREPEAT,
    WIN32_MOD_SHIFT, WIN32_MOD_WIN,
};
pub use tray_daemon::{
    build_tray_menu_labels, build_tray_tooltip, wake_existing_instance, TrayDaemonEvent,
    TrayDaemonHandle, TrayMenuLabels, TrayMenuSnapshot,
};
pub use win32_paste::{
    compute_paste_strategy, get_last_external_active_window, is_ignored_shell_class,
    push_mru_entry, record_external_active_window, spawn_foreground_auto_paste,
    start_external_window_tracker, PasteShortcut, TrackedExternalWindow, MAX_EXTERNAL_WINDOW_MRU,
};
pub use window_ctl::{
    acquire_single_instance, choose_window_position_near_cursor, ensure_win32_user_font_installed,
    hide_win32_hwnd, is_win32_autostart_enabled, is_win32_hwnd_visible_or_unbound,
    resolve_default_app_data_dir, set_win32_autostart, set_win32_hwnd_always_on_top,
    should_start_minimized_from_args, show_win32_hwnd_near_cursor, trim_win32_working_set,
    SingleInstanceGuard,
};

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use crate::hotkey::{
        parse_global_hotkey, resolve_startup_hotkey, WIN32_MOD_ALT, WIN32_MOD_CONTROL,
        WIN32_MOD_NOREPEAT, WIN32_MOD_SHIFT, WIN32_MOD_WIN,
    };
    use crate::tray_daemon::{
        build_tray_menu_labels, build_tray_tooltip, TrayDaemonEvent, TrayDaemonHandle,
        TrayMenuSnapshot,
    };
    use crate::win32_paste::{
        compute_paste_strategy, is_ignored_shell_class, push_mru_entry, PasteShortcut,
        TrackedExternalWindow,
    };
    use crate::window_ctl::{choose_window_position_near_cursor, should_start_minimized_from_args};

    /// Architectural firewall: `qollect-host` must NEVER depend on ANY UI widget framework
    /// (`gpui`, `gpui-kit`, `gpui-component`, `tauri`, `webview2`, `egui`, `iced`, `slint`, `dioxus`)
    /// OR direct SQL/HTTP storage crates (`sqlx`, `reqwest`, `jieba-rs`), so every desktop shell
    /// can reuse it permanently without widget-framework coupling.
    #[test]
    fn enforces_zero_ui_framework_and_zero_storage_firewall() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let cargo_toml = std::fs::read_to_string(manifest_dir.join("Cargo.toml"))
            .expect("read qollect-host Cargo.toml");

        let forbidden = [
            "gpui",
            "gpui-kit",
            "gpui-component",
            "gpui-base",
            "tauri",
            "webview2",
            "wry",
            "tao",
            "winit",
            "egui",
            "eframe",
            "iced",
            "slint",
            "dioxus",
            "sqlx",
            "reqwest",
            "jieba-rs",
        ];

        for line in cargo_toml.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('[') {
                continue;
            }
            if let Some((dep_key, _)) = trimmed.split_once('=') {
                let dep_name = dep_key.trim();
                for banned in &forbidden {
                    assert!(
                        dep_name != *banned && !dep_name.starts_with(&format!("{banned}-")),
                        "Architectural violation: qollect-host must never depend on '{dep_name}'"
                    );
                }
            }
        }
    }

    #[test]
    fn global_hotkey_parser_reserved_chords_and_tray_daemon_work_reliably() {
        let alt_x = parse_global_hotkey(" alt+x ").expect("parse alt+x");
        assert_eq!(alt_x.canonical, "alt+x");
        assert_eq!(alt_x.display_label, "Alt+X");
        assert_eq!(alt_x.win32_modifiers, WIN32_MOD_NOREPEAT | WIN32_MOD_ALT);
        assert_eq!(alt_x.win32_vk, b'X' as u32);

        let cmd_shift_v =
            parse_global_hotkey("CommandOrControl+Shift+V").expect("parse tauri legacy chord");
        assert_eq!(cmd_shift_v.canonical, "ctrl+shift+v");
        assert_eq!(cmd_shift_v.display_label, "Ctrl+Shift+V");
        assert_eq!(
            cmd_shift_v.win32_modifiers,
            WIN32_MOD_NOREPEAT | WIN32_MOD_CONTROL | WIN32_MOD_SHIFT
        );
        assert_eq!(cmd_shift_v.win32_vk, b'V' as u32);

        let win_space = parse_global_hotkey("Win+Space").expect("parse win+space");
        assert_eq!(
            win_space.win32_modifiers,
            WIN32_MOD_NOREPEAT | WIN32_MOD_WIN
        );
        assert_eq!(win_space.win32_vk, 0x20);

        let f12 = parse_global_hotkey("Ctrl+Alt+F12").expect("parse F12");
        assert_eq!(f12.win32_vk, 0x7B);

        assert!(parse_global_hotkey("x").is_err());
        assert!(parse_global_hotkey("Alt+X+Y").is_err());
        assert!(parse_global_hotkey("Alt+Tab").is_err());
        assert!(parse_global_hotkey("Alt+F4").is_err());
        assert!(parse_global_hotkey("Win+L").is_err());
        assert!(parse_global_hotkey("Ctrl+Alt+Delete").is_err());

        assert!(resolve_startup_hotkey(false, "Alt+X").is_none());
        assert_eq!(
            resolve_startup_hotkey(true, "").unwrap().display_label,
            "Alt+X"
        );

        let tray_snap = TrayMenuSnapshot {
            language: "zh-CN".to_string(),
            hotkey_label: Some("Alt+X".to_string()),
            is_hud_visible: false,
            is_paused: true,
            is_mini_density: false,
            can_lock: true,
        };
        assert_eq!(
            build_tray_tooltip(&tray_snap),
            "Qollect (记录已暂停) · Alt+X"
        );
        let labels = build_tray_menu_labels(&tray_snap);
        assert_eq!(labels.toggle_hud, "显示主面板\tAlt+X");
        assert_eq!(labels.toggle_pause, "继续剪贴板记录");
        assert_eq!(labels.toggle_density, "切换极简悬浮视图");

        let daemon = TrayDaemonHandle::headless_for_test(Some(alt_x), tray_snap);
        assert!(daemon.is_hotkey_registered());
        daemon.push_event(TrayDaemonEvent::ToggleHud);
        assert_eq!(daemon.drain_events(), vec![TrayDaemonEvent::ToggleHud]);
        daemon.rebind_hotkey(None);
        assert!(!daemon.is_hotkey_registered());
        daemon.shutdown();
        assert!(daemon.is_stopped());
    }

    #[test]
    fn cursor_positioning_cli_flags_and_win32_paste_strategies_behave_deterministically() {
        assert!(should_start_minimized_from_args(["--minimized"]));
        assert!(should_start_minimized_from_args(["--tray"]));
        assert!(!should_start_minimized_from_args(["--open"]));

        let (x, y) = choose_window_position_near_cursor(500, 400, 360, 500, 0, 0, 1920, 1080);
        assert!((0..=1560).contains(&x));
        assert!((0..=580).contains(&y));

        assert!(is_ignored_shell_class("Shell_TrayWnd"));
        assert!(is_ignored_shell_class("XamlExplorerHostIslandWindow"));
        assert!(!is_ignored_shell_class("CASCADIA_HOSTING_WINDOW_CLASS"));

        assert_eq!(
            compute_paste_strategy(Some("WindowsTerminal.exe")),
            (80, PasteShortcut::CtrlShiftV)
        );
        assert_eq!(
            compute_paste_strategy(Some("putty.exe")),
            (75, PasteShortcut::ShiftInsert)
        );
        assert_eq!(
            compute_paste_strategy(Some("mstsc.exe")),
            (220, PasteShortcut::CtrlV)
        );
        assert_eq!(
            compute_paste_strategy(Some("Code.exe")),
            (95, PasteShortcut::CtrlV)
        );

        let mut mru = Vec::new();
        push_mru_entry(
            &mut mru,
            TrackedExternalWindow {
                hwnd: 42,
                focus_hwnd: 420,
            },
        );
        push_mru_entry(
            &mut mru,
            TrackedExternalWindow {
                hwnd: 99,
                focus_hwnd: 990,
            },
        );
        push_mru_entry(
            &mut mru,
            TrackedExternalWindow {
                hwnd: 42,
                focus_hwnd: 0,
            },
        );
        assert_eq!(
            mru[0],
            TrackedExternalWindow {
                hwnd: 42,
                focus_hwnd: 420
            }
        );
    }
}
