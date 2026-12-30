pub mod hotkey;
pub mod hud_lifecycle;
pub mod tray_daemon;
pub mod win32_paste;
pub mod window_ctl;

pub use mimalloc::MiMalloc;

pub use hotkey::{
    decide_hotkey_toggle, is_reserved_system_shortcut, parse_global_hotkey, resolve_startup_hotkey,
    HotkeySuppressionState, HotkeyToggleDecision, ParsedGlobalHotkey, DEFAULT_TOGGLE_SHORTCUT,
    HOTKEY_POST_KEYUP_DRAIN_MS, HOTKEY_RECENT_SHOW_GRACE_MS, HOTKEY_SUPPRESS_MAX_MS,
    HOTKEY_TOGGLE_DEBOUNCE_MS, WIN32_MOD_ALT, WIN32_MOD_CONTROL, WIN32_MOD_NOREPEAT,
    WIN32_MOD_SHIFT, WIN32_MOD_WIN,
};
pub use hud_lifecycle::{
    HudLifecycleState, HudTransition, BLUR_SETTLE_GRACE_MS, TRAY_CLICK_AFTER_BLUR_SUPPRESS_MS,
};
pub use tray_daemon::{
    build_tray_menu_labels, build_tray_tooltip, render_tray_icon_dib, resolve_tray_visual_state,
    wake_existing_instance, TrayDaemonEvent, TrayDaemonHandle, TrayIconTheme, TrayIconVisualState,
    TrayMenuLabels, TrayMenuSnapshot,
};
pub use win32_paste::{
    compute_paste_strategy, get_last_external_active_window, is_ignored_shell_class,
    push_mru_entry, record_external_active_window, spawn_foreground_auto_paste,
    start_external_window_tracker, stop_external_window_tracker, PasteShortcut,
    TrackedExternalWindow, MAX_EXTERNAL_WINDOW_MRU,
};
pub use window_ctl::{
    acquire_single_instance, active_hud_hotkey, apply_win32_rounded_corners,
    arm_hotkey_suppression, bind_hud_event_sink, choose_window_position_near_cursor,
    choose_window_position_near_cursor_scaled, clamp_win32_hwnd_to_work_area,
    compute_clamped_physical_popup_size, ensure_win32_user_font_installed, hide_win32_hwnd,
    hud_lifecycle_epoch, hud_lifecycle_explicit_hide, hud_lifecycle_explicit_show,
    hud_lifecycle_is_visible, hud_lifecycle_try_blur_hide, hud_window_corner_radius_px,
    init_hud_lifecycle, is_hud_always_on_top, is_win32_autostart_enabled,
    is_win32_hwnd_foreground, is_win32_hwnd_occluded_by_foreground,
    is_win32_hwnd_visible_not_iconic, is_win32_hwnd_visible_or_unbound, is_win32_vk_pressed,
    launch_silent_windows_installer, rebind_hud_hotkey, register_hud_hwnd_and_install_guard,
    registered_hud_hwnd, resolve_default_app_data_dir, set_hud_target_logical_size,
    set_win32_autostart, set_win32_hwnd_always_on_top, should_start_minimized_from_args,
    show_win32_hwnd_near_cursor, show_win32_hwnd_near_cursor_with_topmost, trim_process_heap,
    trim_win32_working_set, unregister_hud_hotkey, HudWindowCommand, SingleInstanceGuard,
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
            "qollect-core",
            "qollect-presenter",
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

        fn check_loc_under_limit(dir: &std::path::Path) {
            for entry in std::fs::read_dir(dir).expect("read qollect-host src dir") {
                let path = entry.expect("dir entry").path();
                if path.is_dir() {
                    check_loc_under_limit(&path);
                } else if path.extension().and_then(|s| s.to_str()) == Some("rs") {
                    let content = std::fs::read_to_string(&path).expect("read host rs file");
                    let prod = content.split("#[cfg(test)]").next().unwrap_or(&content);
                    let loc = prod.lines().count();
                    assert!(
                        loc < 1_000,
                        "Single-file LOC limit exceeded in {}: {loc} >= 1000",
                        path.display()
                    );
                }
            }
        }
        check_loc_under_limit(&manifest_dir.join("src"));
    }

    #[test]
    fn hud_lifecycle_handles_10_rapid_open_close_cycles_without_stall() {
        use crate::{HudLifecycleState, HudTransition};
        let mut st = HudLifecycleState::new(false, 480, 560);
        let mut now = 1_000u64;
        for cycle in 0..10 {
            let tr_open = st.on_hotkey_press(now, false, false, false);
            assert!(
                matches!(tr_open, HudTransition::Show { .. }),
                "cycle {cycle} failed to open: {tr_open:?}"
            );
            assert!(st.visible);
            // Simulate a rapid bounce inside 120ms debounce -> ignored.
            assert_eq!(
                st.on_hotkey_press(now + 40, true, true, false),
                HudTransition::Noop
            );
            now += 600;
            let tr_close = st.on_hotkey_press(now, true, true, false);
            assert!(
                matches!(tr_close, HudTransition::Hide { .. }),
                "cycle {cycle} failed to close: {tr_close:?}"
            );
            assert!(!st.visible);
            now += 600;
        }
    }

    #[test]
    fn hud_lifecycle_discards_stale_async_blur_from_prior_epoch() {
        use crate::{HudLifecycleState, HudTransition, BLUR_SETTLE_GRACE_MS};
        let mut st = HudLifecycleState::new(false, 480, 560);
        let HudTransition::Show { epoch: e1 } = st.on_hotkey_press(1_000, false, false, false)
        else {
            panic!("expected show");
        };
        // OS delivers WM_ACTIVATE(WA_INACTIVE) stamped with e1.
        st.record_os_inactive();
        assert_eq!(st.last_inactive_epoch, e1);
        // User hides and immediately re-opens before GPUI runs the queued blur observer.
        assert!(matches!(
            st.on_hotkey_press(1_500, true, true, false),
            HudTransition::Hide { .. }
        ));
        let HudTransition::Show { epoch: e3 } = st.on_hotkey_press(2_000, false, false, false)
        else {
            panic!("expected re-open");
        };
        assert_ne!(e3, e1);
        // Stale async blur arrives well past grace period -> must be dropped!
        assert_eq!(
            st.on_blur(2_000 + BLUR_SETTLE_GRACE_MS + 500, false),
            HudTransition::Noop
        );
        assert!(st.visible);
    }

    #[test]
    fn hud_lifecycle_blur_hides_in_same_epoch_and_suppresses_tray_bounce() {
        use crate::{
            HudLifecycleState, HudTransition, BLUR_SETTLE_GRACE_MS,
            TRAY_CLICK_AFTER_BLUR_SUPPRESS_MS,
        };
        let mut st = HudLifecycleState::new(false, 480, 560);
        assert!(matches!(
            st.on_hotkey_press(1_000, false, false, false),
            HudTransition::Show { .. }
        ));
        st.record_os_inactive();
        // Inside settle grace -> ignored.
        assert_eq!(
            st.on_blur(1_000 + BLUR_SETTLE_GRACE_MS - 10, false),
            HudTransition::Noop
        );
        // Blocked by modal/settings -> ignored.
        assert_eq!(st.on_blur(2_000, true), HudTransition::Noop);
        // Valid same-epoch blur after grace -> hides.
        assert!(matches!(st.on_blur(2_000, false), HudTransition::Hide { .. }));
        assert!(!st.visible);
        // Tray click immediately following blur-hide is suppressed as a bounce.
        assert_eq!(
            st.on_tray_toggle(2_000 + TRAY_CLICK_AFTER_BLUR_SUPPRESS_MS, false),
            HudTransition::Noop
        );
        // Tray click after suppress window opens normally.
        assert!(matches!(
            st.on_tray_toggle(2_000 + TRAY_CLICK_AFTER_BLUR_SUPPRESS_MS + 1, false),
            HudTransition::Show { .. }
        ));
    }

    #[test]
    fn hud_lifecycle_respects_occluded_raise_policy_pinned_toggle_and_win_d_recovery() {
        use crate::{HudLifecycleState, HudTransition};
        let mut st = HudLifecycleState::new(false, 480, 560);
        // Show non-pinned HUD at t=1000.
        assert!(matches!(
            st.on_hotkey_press(1_000, false, false, false),
            HudTransition::Show { .. }
        ));
        // Outside 450ms grace, non-pinned & occluded by another window -> raise (Show)!
        assert!(matches!(
            st.on_hotkey_press(2_000, true, false, true),
            HudTransition::Show { .. }
        ));
        // Next press when focused -> Hide!
        assert!(matches!(
            st.on_hotkey_press(2_600, true, true, false),
            HudTransition::Hide { .. }
        ));
        // Pinned HUD visible & occluded -> Hide (never raises endlessly).
        assert!(matches!(
            st.on_hotkey_press(3_200, false, false, false),
            HudTransition::Show { .. }
        ));
        st.set_always_on_top(true);
        assert!(matches!(
            st.on_hotkey_press(4_200, true, false, true),
            HudTransition::Hide { .. }
        ));
        // Win+D minimized recovery: logical visible=true, os_visible_not_iconic=false -> Show!
        st.set_always_on_top(false);
        assert!(matches!(st.on_explicit_show(5_000), HudTransition::Show { .. }));
        assert!(matches!(
            st.on_hotkey_press(6_000, false, false, false),
            HudTransition::Show { .. }
        ));
    }

    #[test]
    fn tray_daemon_mpsc_preserves_rapid_events_in_strict_fifo_order() {
        let daemon = TrayDaemonHandle::headless_for_test(None, TrayMenuSnapshot::default());
        let expected = vec![
            TrayDaemonEvent::ShowHud,
            TrayDaemonEvent::HideHud,
            TrayDaemonEvent::HudShownSync { epoch: 4 },
            TrayDaemonEvent::HudHiddenSync { epoch: 5 },
            TrayDaemonEvent::TogglePauseRecording,
            TrayDaemonEvent::SyncTray,
        ];
        for ev in &expected {
            daemon.push_event(*ev);
        }
        assert_eq!(daemon.drain_events(), expected);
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
            today_count: 5,
            has_update: true,
            just_copied: true,
        };
        assert_eq!(
            build_tray_tooltip(&tray_snap),
            "Qollect (记录已暂停) · Alt+X"
        );
        let labels = build_tray_menu_labels(&tray_snap);
        assert_eq!(labels.toggle_hud, "显示主面板\tAlt+X");
        assert_eq!(labels.toggle_pause, "继续剪贴板记录");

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
    fn oversized_popup_dimensions_clamp_strictly_within_work_area() {
        let (pw, ph) = crate::compute_clamped_physical_popup_size(1280, 1080, 1.5, 1920, 1040);
        assert_eq!(pw, 1920);
        assert_eq!(ph, 1040);
    }

    #[test]
    fn decide_hotkey_toggle_covers_all_seven_branches() {
        use crate::{decide_hotkey_toggle, HotkeyToggleDecision};
        // 1. Hidden -> Show
        assert_eq!(
            decide_hotkey_toggle(1000, 0, 0, false, false, false, false),
            HotkeyToggleDecision::ShowHud
        );
        // 2. Foreground visible -> Hide
        assert_eq!(
            decide_hotkey_toggle(1000, 500, 0, true, true, false, false),
            HotkeyToggleDecision::HideHud
        );
        // 3. Visible, SetForegroundWindow failed, not occluded -> Hide
        assert_eq!(
            decide_hotkey_toggle(1000, 500, 0, true, false, false, false),
            HotkeyToggleDecision::HideHud
        );
        // 4. Rapid second press inside 450ms show grace (even if temporarily occluded) -> Hide
        assert_eq!(
            decide_hotkey_toggle(1300, 1000, 1000, true, false, false, true),
            HotkeyToggleDecision::HideHud
        );
        // 5. Pinned (always on top) non-foreground -> Hide
        assert_eq!(
            decide_hotkey_toggle(2000, 1000, 0, true, false, true, true),
            HotkeyToggleDecision::HideHud
        );
        // 6. Non-pinned, visible, occluded by another foreground window, outside grace -> Show
        assert_eq!(
            decide_hotkey_toggle(2000, 1000, 1000, true, false, false, true),
            HotkeyToggleDecision::ShowHud
        );
        // 7. Bounce inside 120ms debounce window -> IgnoreDebounce
        assert_eq!(
            decide_hotkey_toggle(1080, 1000, 1000, true, true, false, false),
            HotkeyToggleDecision::IgnoreDebounce
        );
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

    #[test]
    fn hotkey_suppression_state_machine_blocks_chord_until_keyup_drain_and_caps_safely() {
        use crate::hotkey::{
            HotkeySuppressionState, HOTKEY_POST_KEYUP_DRAIN_MS, HOTKEY_SUPPRESS_MAX_MS,
        };

        let mut st = HotkeySuppressionState::default();
        assert!(!st.should_suppress(100, false));

        // Arm on WM_HOTKEY for Alt+X (VK_X = 0x58) at t=1000ms
        st.arm(0x58, 1000);
        // While X is still held after Alt is released, WndProc drops WM_CHAR / WM_IME_*
        assert!(st.should_suppress(1030, true));
        assert!(st.should_suppress(1120, true));
        // Unrelated key-up does not cancel X's suppression
        st.on_key_up(0x12, 1130); // VK_MENU (Alt)
        assert!(st.should_suppress(1140, true));
        // X key-up narrows deadline to t + drain window
        st.on_key_up(0x58, 1150);
        assert!(st.should_suppress(1150 + HOTKEY_POST_KEYUP_DRAIN_MS, false));
        assert!(!st.should_suppress(1150 + HOTKEY_POST_KEYUP_DRAIN_MS + 1, false));

        // If WM_KEYUP was eaten by another window, observing !pressed clamps to drain window
        st.arm(0x58, 2000);
        assert!(st.should_suppress(2020, false));
        assert!(st.should_suppress(2020 + HOTKEY_POST_KEYUP_DRAIN_MS, false));
        assert!(!st.should_suppress(2020 + HOTKEY_POST_KEYUP_DRAIN_MS + 1, false));

        // Hard safety cap prevents stuck suppression even if key stays held forever
        st.arm(0x58, 3000);
        assert!(st.should_suppress(3000 + HOTKEY_SUPPRESS_MAX_MS, true));
        assert!(!st.should_suppress(3000 + HOTKEY_SUPPRESS_MAX_MS + 1, true));
    }

    #[test]
    fn single_instance_key_normalization_and_tray_title_share_identical_hash() {
        use crate::tray_daemon::{instance_window_title_for_key, tray_primary_hud_event};
        use crate::window_ctl::{normalized_instance_hash, single_instance_mutex_name};

        let a = r"  C:\Users\测试用户\AppData\Roaming\Qollect\  ";
        let b = r"c:\users\测试用户\appdata\roaming\qollect/";
        let c = r"C:\Users\测试用户\AppData\Roaming\Qollect";

        let ha = normalized_instance_hash(a);
        assert_eq!(ha, normalized_instance_hash(b));
        assert_eq!(ha, normalized_instance_hash(c));

        // Long paths > 96 chars that differ only near the tail must NOT collide.
        let prefix = "C:\\Users\\VeryLongEnterpriseUserProfileDirectoryName\\AppData\\Roaming\\Organizations\\QollectorWorkspace\\";
        let p1 = format!("{prefix}profile_alpha");
        let p2 = format!("{prefix}profile_beta");
        assert!(p1.len() > 96);
        assert_ne!(normalized_instance_hash(&p1), normalized_instance_hash(&p2));

        // Mutex name and tray daemon wake window title must embed the exact same 16-hex hash.
        let expected_hex = format!("{ha:016x}");
        assert_eq!(
            single_instance_mutex_name(a),
            format!("Local\\QollectGpui_{expected_hex}")
        );
        assert_eq!(
            instance_window_title_for_key(b),
            format!("QollectTrayDaemon_{expected_hex}")
        );

        // Tray right-click primary item maps snapshot visibility deterministically.
        assert_eq!(tray_primary_hud_event(true), TrayDaemonEvent::HideHud);
        assert_eq!(tray_primary_hud_event(false), TrayDaemonEvent::ShowHud);
    }

    #[test]
    fn heterogeneous_dpi_popup_sizing_clamps_to_work_area_and_scales_gap_and_avoid_rect() {
        use crate::window_ctl::{
            choose_window_position_near_cursor_scaled, compute_clamped_physical_popup_size,
        };

        // 200% DPI on a compact 1280x720 work area: 760x560 logical -> 1520x1120 raw -> clamped to 1280x720.
        let (pw, ph) = compute_clamped_physical_popup_size(760, 560, 2.0, 1280, 720);
        assert_eq!((pw, ph), (1280, 720));

        // 150% DPI on a 2560x1400 work area: 400x520 logical -> 600x780 physical (unclamped).
        let (pw2, ph2) = compute_clamped_physical_popup_size(400, 520, 1.5, 2560, 1400);
        assert_eq!((pw2, ph2), (600, 780));

        // Secondary monitor with negative coordinates at 200% DPI: gap scales to 36px,
        // and final rect remains strictly inside the monitor's work area.
        let (scr_x, scr_y, scr_w, scr_h) = (-3840, 0, 3840, 2080);
        let (cx, cy) = (-2000, 1000);
        let (x, y) = choose_window_position_near_cursor_scaled(
            cx, cy, 720, 960, scr_x, scr_y, scr_w, scr_h, 2.0,
        );
        assert!(x >= scr_x && x + 720 <= scr_x + scr_w);
        assert!(y >= scr_y && y + 960 <= scr_y + scr_h);
        // At 200% scale, gap = 36px and avoid_rect is 600x168 around cursor, so the candidate
        // placed to the right or left must clear the cursor by at least 36px horizontally.
        assert!((x - cx).abs() >= 36);
    }

    #[test]
    fn tray_icons_and_tooltips_cover_all_four_states_and_both_taskbar_themes() {
        use crate::tray_daemon::{
            render_tray_icon_dib, resolve_tray_visual_state, TrayIconTheme, TrayIconVisualState,
        };

        let mut base = TrayMenuSnapshot {
            today_count: 12,
            hotkey_label: Some("Alt+X".to_string()),
            ..TrayMenuSnapshot::default()
        };
        assert_eq!(resolve_tray_visual_state(&base), TrayIconVisualState::Idle);
        assert_eq!(
            build_tray_tooltip(&base),
            "Qollect · 运行中 · 今日 12 条 · Alt+X"
        );

        base.has_update = true;
        assert_eq!(
            resolve_tray_visual_state(&base),
            TrayIconVisualState::UpdateAvailable
        );
        assert_eq!(
            build_tray_tooltip(&base),
            "Qollect · 发现新版本 · Alt+X"
        );

        base.just_copied = true;
        assert_eq!(
            resolve_tray_visual_state(&base),
            TrayIconVisualState::JustCopied
        );
        assert_eq!(
            build_tray_tooltip(&base),
            "Qollect · 已捕获新记录 · Alt+X"
        );

        base.is_paused = true;
        assert_eq!(
            resolve_tray_visual_state(&base),
            TrayIconVisualState::Paused
        );
        assert_eq!(
            build_tray_tooltip(&base),
            "Qollect (记录已暂停) · Alt+X"
        );

        // Verify all 8 DIB icons (4 states × 2 taskbar themes) have valid headers and distinct pixels.
        let mut rendered = Vec::new();
        for theme in [TrayIconTheme::DarkTaskbar, TrayIconTheme::LightTaskbar] {
            for state in TrayIconVisualState::ALL {
                let dib = render_tray_icon_dib(state, theme, 16);
                let bi_size = u32::from_le_bytes(dib[0..4].try_into().unwrap());
                let bi_w = i32::from_le_bytes(dib[4..8].try_into().unwrap());
                let bi_h = i32::from_le_bytes(dib[8..12].try_into().unwrap());
                assert_eq!(bi_size, 40);
                assert_eq!(bi_w, 16);
                assert_eq!(bi_h, 32);
                assert!(dib.len() == 40 + 16 * 16 * 4 + 16 * 4);
                let xor_pixels = &dib[40..40 + 16 * 16 * 4];
                assert!(xor_pixels.iter().any(|&b| b != 0));
                // Outer corners must stay fully transparent so the icon adapts to any taskbar.
                assert_eq!(xor_pixels[3], 0, "bottom-left corner alpha must be 0");
                assert_eq!(xor_pixels[(15 * 16) * 4 + 3], 0, "top-left corner alpha must be 0");
                rendered.push(dib);
            }
        }
        for i in 0..rendered.len() {
            for j in (i + 1)..rendered.len() {
                assert_ne!(rendered[i], rendered[j], "icons {i} and {j} must differ");
            }
        }
    }

    #[test]
    fn english_tray_tooltips_and_menu_labels_contain_zero_cjk_across_all_states() {
        let has_cjk = |s: &str| s.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
        let states = [
            (false, false, false, false),
            (true, false, false, false),
            (false, true, false, false),
            (false, false, true, false),
            (false, false, false, true),
        ];
        for (is_hud_visible, is_paused, has_update, just_copied) in states {
            let snap = TrayMenuSnapshot {
                language: "en-US".to_string(),
                hotkey_label: Some("Alt+X".to_string()),
                is_hud_visible,
                is_paused,
                today_count: 7,
                has_update,
                just_copied,
            };
            let tip = build_tray_tooltip(&snap);
            let labels = build_tray_menu_labels(&snap);
            assert!(!has_cjk(&tip), "CJK leaked into EN tray tooltip: {tip}");
            for lbl in [
                &labels.toggle_hud,
                &labels.toggle_pause,
                &labels.open_settings,
                &labels.quit_app,
            ] {
                assert!(!has_cjk(lbl), "CJK leaked into EN tray label: {lbl}");
                assert!(!lbl.trim().is_empty());
            }
        }
    }
}
