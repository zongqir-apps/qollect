#![forbid(unsafe_code)]

extern crate gpui_kit as gpui;

pub mod assets; pub use assets::QollectAssets;
pub mod bootstrap; pub use bootstrap::{APP_IDENTIFIER, BootstrappedRuntime, resolve_default_app_data_dir};
pub use modals::context_menu;
pub mod host; pub use host::{HudShellHost, IDLE_MEMORY_TRIM_DELAY, MAX_NORMAL_HEIGHT_PX, MAX_NORMAL_WIDTH_PX, MIN_NORMAL_HEIGHT_PX, MIN_NORMAL_WIDTH_PX, NativeShellHost, NativeSystemIntegrationPort, RecordingShellHost, attach_resident_daemon_coordinator, window_size_for_density};
pub mod hud_view; pub use hud_view::QollectHudView;
pub mod keymap; pub use keymap::{HUD_KEY_CONTEXT, register_hud_keybindings};
pub mod modals;
pub mod preview;
pub mod settings; pub use settings::SettingsRuntimeHandles;
pub mod theme;
pub use qollect_host::{
    DEFAULT_TOGGLE_SHORTCUT, ParsedGlobalHotkey, TrayDaemonEvent, TrayDaemonHandle, TrayMenuLabels,
    TrayMenuSnapshot, WIN32_MOD_ALT, WIN32_MOD_CONTROL, WIN32_MOD_NOREPEAT, WIN32_MOD_SHIFT,
    WIN32_MOD_WIN, build_tray_menu_labels, build_tray_tooltip, choose_window_position_near_cursor,
    is_reserved_system_shortcut, parse_global_hotkey, resolve_startup_hotkey,
    should_start_minimized_from_args,
};

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, OnceLock};
    use std::time::Duration;

    use async_trait::async_trait;
    use gpui_kit::base::Root;
    use gpui_kit::test::{TestAppContextExt as _, TestWindowExt as _};
    use gpui_kit::{AppContext as _, Entity, Role, TestAppContext, WindowHandle, px, size};
    use parking_lot::Mutex;
    use qollect_core::ai::AIConfig;
    use qollect_core::core::clipboard_manager::ClipboardManager;
    use qollect_core::core::models::{ClipboardContent, ClipboardItem, WindowMetadata};
    use qollect_core::platform::clipboard_trait::{
        ClipboardCallback, ClipboardError, PlatformClipboard,
    };
    use qollect_core::repository::clipboard_repo::ClipboardRepository;
    use qollect_core::repository::config_repo::ConfigRepository;
    use qollect_host::{
        TrayDaemonEvent, TrayDaemonHandle, TrayMenuSnapshot, parse_global_hotkey,
    };
    use qollect_presenter::{
        PresenterAction, PresenterEventBridge, QollectPresenter, SurfaceMode, WindowDensity,
    };

    use crate::host::{
        HudShellHost, RecordingShellHost, attach_resident_daemon_coordinator,
        window_size_for_density,
    };
    use crate::hud_view::QollectHudView;
    use crate::keymap::register_hud_keybindings;

    const MAX_HUD_SHELL_NON_TEST_LOC: usize = 4_250;
    const MAX_HUD_SINGLE_FILE_NON_TEST_LOC: usize = 1_000;
    const MAX_SETTINGS_WINDOW_NON_TEST_LOC: usize = 1_800;
    const REAL_32X32_PNG: &[u8] = include_bytes!("../../qollect-host/assets/icon-32x32.png");

    fn ensure_tokio_reactor() -> &'static tokio::runtime::Runtime {
        static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
        let rt = RT.get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("build shared test tokio runtime")
        });
        qollect_core::async_rt::init_runtime_handle(rt.handle().clone());
        rt
    }

    #[derive(Default)]
    struct RecordingClipboard {
        written: Mutex<Vec<String>>,
    }

    impl RecordingClipboard {
        fn take_written(&self) -> Vec<String> {
            std::mem::take(&mut *self.written.lock())
        }
    }

    #[async_trait]
    impl PlatformClipboard for RecordingClipboard {
        fn register_listener(&self, _callback: ClipboardCallback) -> Result<(), ClipboardError> {
            Ok(())
        }

        async fn get_content(&self) -> Result<ClipboardContent, ClipboardError> {
            Ok(ClipboardContent::Text(String::new()))
        }

        async fn set_content(&self, content: ClipboardContent) -> Result<(), ClipboardError> {
            self.written.lock().push(content.to_string());
            Ok(())
        }

        fn get_active_window_info(&self) -> Result<WindowMetadata, ClipboardError> {
            Ok(WindowMetadata {
                source_app: "gpui-test".to_string(),
                window_title: "GPUI Headless Window".to_string(),
                source_url: None,
                is_self: false,
            })
        }

        async fn clear(&self) -> Result<(), ClipboardError> {
            self.written.lock().clear();
            Ok(())
        }
    }

    struct UiTestRig {
        temp_dir: PathBuf,
        clipboard: Arc<RecordingClipboard>,
        shell_host: Arc<RecordingShellHost>,
        manager: Arc<ClipboardManager>,
        presenter: Arc<QollectPresenter>,
    }

    impl Drop for UiTestRig {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.temp_dir);
        }
    }

    fn build_populated_rig_with_visibility(initial_visible: bool) -> UiTestRig {
        let rt = ensure_tokio_reactor();
        let temp_dir = std::env::temp_dir().join(format!(
            "qollect-gpui-headless-test-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&temp_dir).expect("create temp test dir");
        let db_path = temp_dir.join("gpui_test.db");

        let clipboard = Arc::new(RecordingClipboard::default());
        let shell_host = RecordingShellHost::with_initial_visibility(initial_visible);

        let (manager, presenter) = rt.block_on(async {
            let repo = ClipboardRepository::new(db_path)
                .await
                .expect("init clipboard repo");
            let config_repo = Arc::new(ConfigRepository::new(repo.pool().clone()));
            config_repo.init_table().await.expect("init config table");

            let bridge = PresenterEventBridge::new();
            let manager = Arc::new(ClipboardManager::new(
                clipboard.clone(),
                repo,
                config_repo,
                temp_dir.clone(),
                Arc::new(Mutex::new(AIConfig::default())),
                Arc::new(Mutex::new(None)),
                bridge.as_event_sink(),
            ));

            let fixed_now = 1_775_100_000;
            let meta = WindowMetadata {
                source_app: "WeChat".to_string(),
                window_title: "研发群".to_string(),
                source_url: None,
                is_self: false,
            };

            let mut item_fav = ClipboardItem::new_text("#34C759".to_string(), meta.clone());
            item_fav.created_at = fixed_now - 120;
            item_fav.updated_at = fixed_now - 120;
            item_fav.is_favorite = true;
            manager.insert_item(&item_fav).await.expect("insert fav");

            let mut item_otp = ClipboardItem::new_text(
                "【钉钉】登录验证码 839204，5分钟内有效".to_string(),
                meta,
            );
            item_otp.created_at = fixed_now - 30;
            item_otp.updated_at = fixed_now - 30;
            manager.insert_item(&item_otp).await.expect("insert otp");

            let presenter =
                QollectPresenter::with_clock(Arc::clone(&manager), Arc::new(move || fixed_now));
            bridge.bind(&presenter);
            presenter
                .dispatch(PresenterAction::Initialize)
                .await
                .expect("initialize presenter");
            presenter
                .dispatch(PresenterAction::SetPanelVisible(initial_visible))
                .await
                .expect("set panel visible");
            (manager, presenter)
        });

        UiTestRig {
            temp_dir,
            clipboard,
            shell_host,
            manager,
            presenter,
        }
    }

    fn mount_hud_window(
        cx: &mut TestAppContext,
        presenter: Arc<QollectPresenter>,
        shell_host: Arc<RecordingShellHost>,
    ) -> (WindowHandle<Root>, Entity<QollectHudView>) {
        cx.executor().allow_parking();
        cx.update(|cx| {
            gpui_kit::init(cx);
            register_hud_keybindings(cx);
        });
        let mut hud_entity = None;
        let window = cx.open_window(size(px(880.), px(620.)), |window, cx| {
            let view = cx.new(|cx| QollectHudView::new(presenter, shell_host, window, cx));
            hud_entity = Some(view.clone());
            Root::new(view, window, cx)
        });
        (window, hud_entity.expect("mounted QollectHudView"))
    }

    /// Compile/test-time thin-shell firewall:
    /// 1) `qollect-gpui` must never depend on `sqlx`, `reqwest`, `jieba-rs`, `tauri`, `webview2`, or direct `windows` FFI;
    /// 2) Total non-test source lines across `crates/qollect-gpui/src/` must stay strictly `< 4,000` LOC (target `< 2,800` LOC).
    #[test]
    fn enforces_thin_shell_dependency_zero_unsafe_and_loc_budget_firewall() {
        assert_eq!(window_size_for_density(WindowDensity::Normal), (480.0, 560.0));
        assert_eq!(window_size_for_density(WindowDensity::Mini), (320.0, 450.0));

        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let cargo_toml = std::fs::read_to_string(manifest_dir.join("Cargo.toml"))
            .expect("read qollect-gpui Cargo.toml");

        let forbidden = [
            "sqlx",
            "reqwest",
            "jieba-rs",
            "tauri",
            "webview2",
            "wry",
            "tao",
            "windows",
        ];
        let prod_forbidden = ["qollect-core", "tokio"];

        let mut in_prod_deps = false;
        for line in cargo_toml.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if trimmed.starts_with('[') && trimmed.ends_with(']') {
                in_prod_deps = trimmed == "[dependencies]"
                    || (trimmed.starts_with("[target.") && trimmed.ends_with(".dependencies]"));
                continue;
            }
            if let Some((dep_key, _)) = trimmed.split_once('=') {
                let dep_name = dep_key.trim();
                for banned in &forbidden {
                    assert!(
                        dep_name != *banned && !dep_name.starts_with(&format!("{banned}-")),
                        "Architectural violation: qollect-gpui must not depend on '{dep_name}' (use qollect-host for OS FFI)"
                    );
                }
                if in_prod_deps {
                    for banned in &prod_forbidden {
                        assert!(
                            dep_name != *banned && !dep_name.starts_with(&format!("{banned}-")),
                            "Architectural violation: qollect-gpui production dependencies must not include '{dep_name}' (route through qollect-presenter)"
                        );
                    }
                }
            }
        }

        let src_dir = manifest_dir.join("src");
        let assert_clean_prod = |path: &std::path::Path, non_test_body: &str| {
            for (line_no, line) in non_test_body.lines().enumerate() {
                let t = line.trim_start();
                if t.starts_with("//") {
                    continue;
                }
                assert!(
                    !t.contains("unsafe {") && !t.contains("unsafe fn"),
                    "Zero-unsafe violation in {}:{}",
                    path.display(),
                    line_no + 1
                );
                assert!(
                    !t.contains("qollect_core::"),
                    "Layer-leak violation ('qollect_core::') in {}:{}",
                    path.display(),
                    line_no + 1
                );
                assert!(
                    !t.contains("tokio::"),
                    "Layer-leak violation ('tokio::') in {}:{}",
                    path.display(),
                    line_no + 1
                );
                assert!(
                    !t.contains(".manager()"),
                    "Layer-leak violation ('.manager()') in {}:{}",
                    path.display(),
                    line_no + 1
                );
                assert!(
                    !t.contains(".font_semibold()"),
                    "Typography violation ('.font_semibold()'; use '.font_medium()') in {}:{}",
                    path.display(),
                    line_no + 1
                );
                assert!(
                    !t.contains(".font_family(\"Consolas\")"),
                    "Typography violation (hardcoded 'Consolas'; use theme.mono_font_family) in {}:{}",
                    path.display(),
                    line_no + 1
                );
                if path.file_name().and_then(|s| s.to_str()) != Some("theme.rs") {
                    assert!(
                        !t.contains("rgba_alpha("),
                        "Theme token violation ('rgba_alpha(' outside theme.rs) in {}:{}",
                        path.display(),
                        line_no + 1
                    );
                }
                assert!(
                    !t.contains("rounded(px(99.))")
                        && !t.contains("ButtonRounded::Size(px(99.))"),
                    "Radius token violation ('99px' literal; use RADIUS_PILL for tags/dots/FABs or RADIUS_MD for buttons) in {}:{}",
                    path.display(),
                    line_no + 1
                );
                assert!(
                    !t.contains("text_size(px(10.5))"),
                    "Typography violation ('text_size(px(10.5))'; use TEXT_MICRO) in {}:{}",
                    path.display(),
                    line_no + 1
                );
                if path.file_name().and_then(|s| s.to_str()) != Some("theme.rs") {
                    let has_raw_radius = t.match_indices("rounded(px(").any(|(i, _)| {
                        t[i + "rounded(px(".len()..].starts_with(|c: char| c.is_ascii_digit())
                    });
                    assert!(
                        !has_raw_radius,
                        "Radius token violation (hardcoded 'rounded(px(<digit>))'; use RADIUS_*) in {}:{}",
                        path.display(),
                        line_no + 1
                    );
                }
                let has_raw_accent_border = t.contains("border_color(")
                    && ["palette.accent", "p.accent"].iter().any(|needle| {
                        t.match_indices(needle).any(|(idx, _)| {
                            t.as_bytes().get(idx + needle.len()).copied() != Some(b'_')
                        })
                    });
                assert!(
                    !has_raw_accent_border,
                    "Neon border violation ('border_color(accent)'; use accent_focus_border()) in {}:{}",
                    path.display(),
                    line_no + 1
                );
            }
        };

        let mut hud_prod_lines = 0usize;
        for dir in [src_dir.clone(), src_dir.join("hud_view")] {
            for entry in std::fs::read_dir(&dir).expect("read qollect-gpui hud source dir") {
                let entry = entry.expect("dir entry");
                let path = entry.path();
                if path.extension().and_then(|s| s.to_str()) == Some("rs") {
                    let content = std::fs::read_to_string(&path).expect("read rust source");
                    let non_test_body = content.split("#[cfg(test)]").next().unwrap_or(&content);
                    assert_clean_prod(&path, non_test_body);
                    let file_loc = non_test_body.lines().count();
                    assert!(
                        file_loc < MAX_HUD_SINGLE_FILE_NON_TEST_LOC,
                        "Single-file HUD budget exceeded in {}: {file_loc} LOC >= {MAX_HUD_SINGLE_FILE_NON_TEST_LOC} LOC",
                        path.display()
                    );
                    hud_prod_lines += file_loc;
                }
            }
        }
        assert!(
            hud_prod_lines < MAX_HUD_SHELL_NON_TEST_LOC,
            "HUD thin-shell budget exceeded: {hud_prod_lines} LOC >= {MAX_HUD_SHELL_NON_TEST_LOC} LOC"
        );

        for subdir in ["hud_view", "settings", "modals", "preview"] {
            let sub_path = src_dir.join(subdir);
            let mut sub_prod_lines = 0usize;
            for entry in std::fs::read_dir(&sub_path).expect("read qollect-gpui subdir") {
                let entry = entry.expect("dir entry");
                let path = entry.path();
                if path.extension().and_then(|s| s.to_str()) == Some("rs") {
                    let content = std::fs::read_to_string(&path).expect("read subdir rust source");
                    let non_test_body = content.split("#[cfg(test)]").next().unwrap_or(&content);
                    for (line_no, line) in non_test_body.lines().enumerate() {
                        let t = line.trim_start();
                        if t.starts_with("//") {
                            continue;
                        }
                        assert!(
                            !t.contains("qollect_host::") && !t.contains("use qollect_host"),
                            "Host-layer leak in view module {}:{}: route OS side-effects through qollect-presenter SystemIntegrationPort",
                            path.display(),
                            line_no + 1
                        );
                    }
                    if subdir == "hud_view" {
                        continue;
                    }
                    assert_clean_prod(&path, non_test_body);
                    let file_loc = non_test_body.lines().count();
                    assert!(
                        file_loc < MAX_HUD_SINGLE_FILE_NON_TEST_LOC,
                        "Single-file {subdir} budget exceeded in {}: {file_loc} LOC >= {MAX_HUD_SINGLE_FILE_NON_TEST_LOC} LOC",
                        path.display()
                    );
                    sub_prod_lines += file_loc;
                }
            }
            if subdir != "hud_view" {
                assert!(
                    sub_prod_lines < MAX_SETTINGS_WINDOW_NON_TEST_LOC,
                    "On-demand {subdir} budget exceeded: {sub_prod_lines} LOC >= {MAX_SETTINGS_WINDOW_NON_TEST_LOC} LOC"
                );
            }
        }
    }

    #[gpui_kit::test]
    async fn renders_hud_switches_surfaces_and_pastes_quick_otp_entity(cx: &mut TestAppContext) {
        let rig = build_populated_rig_with_visibility(true);
        let (window, hud) = mount_hud_window(
            cx,
            Arc::clone(&rig.presenter),
            Arc::clone(&rig.shell_host),
        );

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let status = window.find("hud-status-summary");
            assert_eq!(status.role(), Some(Role::Status));
            assert_eq!(
                status.label(),
                Some("History|cards=2|selected=0|density=Normal")
            );
            assert!(window.try_find("hud-preview-pane").is_some());

            // Click 1-click OTP quick entity button on top card (`839204`) -> copies WITHOUT hiding HUD!
            window.click(("card-entity", 0usize), cx);
        })
        .unwrap();

        cx.wait_for(window.into(), Duration::from_secs(2), |_, _| {
            !rig.clipboard.take_written().is_empty()
        })
        .await;
        assert_eq!(rig.shell_host.hide_count(), 0);
        assert_eq!(rig.shell_host.auto_paste_count(), 0);

        // Switch to Collection tab and toggle Mini density via real GPUI button clicks
        cx.update_window(window.into(), |_, window, cx| {
            window.click("tab-collection", cx);
        })
        .unwrap();

        cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
            window
                .find("hud-status-summary")
                .label()
                .is_some_and(|l| l.starts_with("Collection|cards=1|"))
        })
        .await;

        cx.update_window(window.into(), |_, window, cx| {
            window.click("btn-density-toggle", cx);
        })
        .unwrap();

        cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
            window.try_find("hud-preview-pane").is_none()
                && hud.read(cx).snapshot().density == WindowDensity::Mini
        })
        .await;

        // Unified single-window layout: clicking a card in Mini density still opens preview drawer!
        cx.update_window(window.into(), |_, window, cx| {
            window.click(("hud-card", 0usize), cx);
        })
        .unwrap();
        cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
            window.try_find("hud-preview-pane").is_some()
                && window.try_find("hud-preview-backdrop-strip").is_none()
                && window.try_find("btn-quick-note-create").is_some()
                && window.try_find("btn-open-settings").is_none()
                && hud.read(cx).snapshot().density == WindowDensity::Mini
        })
        .await;

        cx.update(|cx| {
            let snap = hud.read(cx).snapshot();
            assert_eq!(snap.surface_mode, SurfaceMode::Collection);
            assert_eq!(snap.density, WindowDensity::Mini);
            assert_eq!(snap.cards.len(), 1);
            assert_eq!(snap.cards[0].snippet, "#34C759");
        });
    }

    #[gpui_kit::test]
    async fn spotlight_keyboard_navigation_debounced_search_and_quick_note_roundtrip(
        cx: &mut TestAppContext,
    ) {
        let rig = build_populated_rig_with_visibility(true);
        let (window, hud) = mount_hud_window(
            cx,
            Arc::clone(&rig.presenter),
            Arc::clone(&rig.shell_host),
        );

        // Regression proof: on HUD wake, focus rests on root (no active input_handler / IME),
        // so stray hotkey characters like 'x' cannot leak into the search box until the user
        // explicitly enters search via click, '/', or Ctrl+F.
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            hud.update(cx, |v, _| v.mark_shown_now());
            window.input("x", cx);
            window.render_frame(cx);
        })
        .unwrap();
        cx.update(|cx| {
            assert_eq!(hud.read(cx).snapshot().active_filter.input_query, "");
        });

        cx.update_window(window.into(), |_, window, cx| {
            window.press("ctrl-f", cx);
        })
        .unwrap();

        cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
            window.try_find("hud-preview-pane").is_none()
        })
        .await;

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.input("34C759", cx);
        })
        .unwrap();

        cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
            window
                .find("hud-status-summary")
                .label()
                .is_some_and(|l| l.contains("cards=1|"))
        })
        .await;

        cx.update_window(window.into(), |_, window, cx| {
            window.press("escape", cx);
        })
        .unwrap();

        cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
            window
                .find("hud-status-summary")
                .label()
                .is_some_and(|l| l.contains("cards=2|"))
        })
        .await;

        cx.update_window(window.into(), |_, window, cx| {
            window.click(("hud-card", 0usize), cx);
        })
        .unwrap();

        cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
            window.try_find("btn-preview-note").is_some()
        })
        .await;

        cx.update_window(window.into(), |_, window, cx| {
            window.click("btn-preview-note", cx);
        })
        .unwrap();

        cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
            window.try_find("hud-overlay-input").is_some()
        })
        .await;

        cx.update_window(window.into(), |_, window, cx| {
            window.click("hud-overlay-input", cx);
            window.input("钉钉登录动态码", cx);
            window.click("btn-overlay-save", cx);
        })
        .unwrap();

        cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
            hud.read(cx).snapshot().cards[0].user_note.as_deref() == Some("钉钉登录动态码")
        })
        .await;
    }

    #[gpui_kit::test]
    async fn rapid_three_cycle_toggle_and_stale_epoch_sync_events_never_stall(
        cx: &mut TestAppContext,
    ) {
        let rig = build_populated_rig_with_visibility(false);
        qollect_host::init_hud_lifecycle(false, 480, 560);
        let hk = parse_global_hotkey("Alt+X").expect("parse Alt+X");
        let tray_daemon = TrayDaemonHandle::headless_for_test(
            Some(hk),
            TrayMenuSnapshot {
                is_hud_visible: false,
                ..TrayMenuSnapshot::default()
            },
        );
        cx.executor().allow_parking();
        cx.update(|cx| {
            gpui_kit::init(cx);
            register_hud_keybindings(cx);
        });
        let presenter_for_win = Arc::clone(&rig.presenter);
        let shell_for_win = Arc::clone(&rig.shell_host);
        let host_dyn: Arc<dyn HudShellHost> = shell_for_win.clone();
        let tray_for_win = tray_daemon.clone();
        let mut hud_opt = None;
        let window = cx.open_window(size(px(880.), px(620.)), |window, cx| {
            let view = cx.new(|cx| {
                QollectHudView::new(presenter_for_win, Arc::clone(&host_dyn), window, cx)
            });
            attach_resident_daemon_coordinator(
                window,
                view.clone(),
                host_dyn,
                None,
                Some("Alt+X".to_string()),
                tray_for_win,
                None,
                Rc::new(|_, _| {}),
                cx,
            );
            hud_opt = Some(view.clone());
            Root::new(view, window, cx)
        });
        let hud = hud_opt.expect("mounted hud");

        // Verify 1st open -> 2nd close -> 3rd open -> 4th close -> 5th open.
        for cycle in 1..=3 {
            tray_daemon.push_event(TrayDaemonEvent::ToggleHud);
            cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
                rig.shell_host.is_window_visible() && hud.read(cx).snapshot().is_panel_visible
            })
            .await;
            assert_eq!(rig.shell_host.show_count(), cycle);
            if cycle < 3 {
                tray_daemon.push_event(TrayDaemonEvent::ToggleHud);
                cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
                    !rig.shell_host.is_window_visible()
                        && !hud.read(cx).snapshot().is_panel_visible
                })
                .await;
                assert_eq!(rig.shell_host.hide_count(), cycle);
            }
        }

        // Advance host epoch and send a stale HudHiddenSync -> open HUD must NOT hide.
        let current_epoch = qollect_host::hud_lifecycle_epoch();
        tray_daemon.push_event(TrayDaemonEvent::HudHiddenSync {
            epoch: current_epoch.saturating_sub(1),
        });
        tray_daemon.push_event(TrayDaemonEvent::TogglePauseRecording);
        cx.wait_for(window.into(), Duration::from_secs(2), |_, _| {
            rig.manager.is_paused()
        })
        .await;
        assert!(rig.shell_host.is_window_visible());
        assert!(hud.read_with(cx, |v, _| v.snapshot().is_panel_visible));

        tray_daemon.shutdown();
    }

    #[gpui_kit::test]
    async fn resident_hotkey_toggle_tray_pause_lock_and_graceful_quit_lifecycle(
        cx: &mut TestAppContext,
    ) {
        let rig = build_populated_rig_with_visibility(false);
        let hk = parse_global_hotkey("Alt+X").expect("parse Alt+X");
        let tray_daemon = TrayDaemonHandle::headless_for_test(
            Some(hk),
            TrayMenuSnapshot {
                is_hud_visible: false,
                ..TrayMenuSnapshot::default()
            },
        );
        let quit_observed = Arc::new(AtomicBool::new(false));
        let quit_flag_for_cb = Arc::clone(&quit_observed);

        cx.executor().allow_parking();
        cx.update(|cx| {
            gpui_kit::init(cx);
            register_hud_keybindings(cx);
        });

        let presenter_for_win = Arc::clone(&rig.presenter);
        let shell_for_win = Arc::clone(&rig.shell_host);
        let host_dyn: Arc<dyn HudShellHost> = shell_for_win.clone();
        let tray_for_win = tray_daemon.clone();

        let mut hud_opt = None;
        let window = cx.open_window(size(px(880.), px(620.)), |window, cx| {
            let view = cx.new(|cx| {
                QollectHudView::new(presenter_for_win, Arc::clone(&host_dyn), window, cx)
            });
            attach_resident_daemon_coordinator(
                window,
                view.clone(),
                host_dyn,
                None,
                Some("Alt+X".to_string()),
                tray_for_win,
                None,
                Rc::new(move |_window, _cx| {
                    quit_flag_for_cb.store(true, Ordering::SeqCst);
                }),
                cx,
            );
            hud_opt = Some(view.clone());
            Root::new(view, window, cx)
        });
        let hud = hud_opt.expect("mounted resident QollectHudView");

        assert!(!rig.shell_host.is_window_visible());
        assert_eq!(rig.shell_host.show_count(), 0);

        tray_daemon.push_event(TrayDaemonEvent::ToggleHud);
        cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
            rig.shell_host.is_window_visible() && hud.read(cx).snapshot().is_panel_visible
        })
        .await;
        assert_eq!(rig.shell_host.show_count(), 1);
        assert!(tray_daemon.current_menu_snapshot().is_hud_visible);

        tray_daemon.push_event(TrayDaemonEvent::ToggleHud);
        cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
            !rig.shell_host.is_window_visible() && !hud.read(cx).snapshot().is_panel_visible
        })
        .await;
        assert_eq!(rig.shell_host.hide_count(), 1);
        assert!(!tray_daemon.current_menu_snapshot().is_hud_visible);

        tray_daemon.push_event(TrayDaemonEvent::TogglePauseRecording);
        cx.wait_for(window.into(), Duration::from_secs(2), |_, _| {
            rig.manager.is_paused() && tray_daemon.current_menu_snapshot().is_paused
        })
        .await;

        tray_daemon.push_event(TrayDaemonEvent::ShowHud);
        cx.wait_for(window.into(), Duration::from_secs(2), |_, _| {
            rig.shell_host.is_window_visible()
        })
        .await;

        tray_daemon.push_event(TrayDaemonEvent::QuitApp);
        cx.wait_for(window.into(), Duration::from_secs(2), |_, _| {
            quit_observed.load(Ordering::SeqCst)
        })
        .await;
        assert!(rig.shell_host.is_exit_requested());
        assert!(tray_daemon.is_stopped());
        assert!(rig.manager.is_shutting_down());
    }

    #[gpui_kit::test]
    async fn renders_local_png_thumbnail_and_full_preview_and_evicts_gpu_cache_on_tray_hide(
        cx: &mut TestAppContext,
    ) {
        let rig = build_populated_rig_with_visibility(true);
        let rt = ensure_tokio_reactor();

        // Write real PNG files into managed `images/` directory and insert an image item with OCR OTP text
        let raw_png_path = rig.manager.image_dir().join("shot_raw.png");
        let thumb_png_path = rig.manager.image_dir().join("shot_thumb.png");
        std::fs::write(&raw_png_path, REAL_32X32_PNG).expect("write raw png");
        std::fs::write(&thumb_png_path, REAL_32X32_PNG).expect("write thumb png");

        rt.block_on(async {
            let meta = WindowMetadata {
                source_app: "Snipaste".to_string(),
                window_title: "Screen Capture".to_string(),
                source_url: None,
                is_self: false,
            };
            let mut img_item = ClipboardItem::new_image(
                raw_png_path.to_string_lossy().to_string(),
                thumb_png_path.to_string_lossy().to_string(),
                meta,
            );
            img_item.created_at = 1_775_100_010;
            img_item.updated_at = 1_775_100_010;
            img_item.ocr_text = Some("会议室截图 验证码 718293".to_string());
            rig.manager
                .insert_item(&img_item)
                .await
                .expect("insert image item");
            rig.presenter
                .dispatch(PresenterAction::RefreshFromCore)
                .await
                .expect("refresh presenter with image item");
            rig.presenter
                .dispatch(PresenterAction::FocusIndex(0))
                .await
                .expect("focus newly inserted top image card");
        });

        let (window, hud) = mount_hud_window(
            cx,
            Arc::clone(&rig.presenter),
            Arc::clone(&rig.shell_host),
        );

        // Verify card thumbnail container, split-pane preview reusing thumbnail (NO raw image decode yet!), and OCR drawer!
        cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
            window.try_find(("hud-card-thumb-box", 0usize)).is_some()
                && window.try_find("hud-preview-image-box").is_some()
                && window.try_find("hud-preview-ocr-drawer").is_some()
                && hud.read(cx).cached_image_count(cx) == 1
        })
        .await;

        cx.update_window(window.into(), |_, window, cx| {
            assert_eq!(
                window.find("hud-preview-ocr-drawer").label(),
                Some("会议室截图 验证码 718293")
            );
            assert_eq!(hud.read(cx).cached_image_count(cx), 1);
        })
        .unwrap();

        // Clicking preview image opens Lightbox which decodes `shot_raw.png` on demand (cache grows 1 -> 2).
        cx.update_window(window.into(), |_, window, cx| {
            window.click("hud-preview-image-box", cx);
        })
        .unwrap();
        cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
            window.try_find("hud-lightbox-backdrop").is_some()
                && hud.read(cx).cached_image_count(cx) == 2
        })
        .await;

        // Closing Lightbox clears the image cache immediately (evicting `shot_raw.png`); the next
        // visible frame reloads only the thumbnail (`shot_thumb.png`), dropping cache count 2 -> 1.
        cx.update_window(window.into(), |_, window, cx| {
            window.click("btn-lb-close", cx);
        })
        .unwrap();
        cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
            window.try_find("hud-lightbox-backdrop").is_none()
                && hud.read(cx).cached_image_count(cx) == 1
        })
        .await;

        // 1-click OCR OTP extracted directly from the screenshot (`718293`) -> copies WITHOUT hiding HUD!
        cx.update_window(window.into(), |_, window, cx| {
            window.click(("preview-entity", 0usize), cx);
        })
        .unwrap();

        cx.wait_for(window.into(), Duration::from_secs(2), |_, _| {
            !rig.clipboard.take_written().is_empty()
        })
        .await;
        assert_eq!(rig.shell_host.hide_count(), 0);

        // Hiding the HUD via SetPanelVisible(false) must purge 100% of decoded images from RetainAllImageCache!
        cx.update_window(window.into(), |_, window, cx| {
            hud.update(cx, |v, cx| v.dispatch_intent(PresenterAction::SetPanelVisible(false), window, cx));
        })
        .unwrap();

        cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
            !hud.read(cx).snapshot().is_panel_visible && hud.read(cx).cached_image_count(cx) == 0
        })
        .await;
    }

    #[gpui_kit::test]
    async fn renders_two_state_history_image_cards_with_and_without_ocr(cx: &mut TestAppContext) {
        let rig = build_populated_rig_with_visibility(true);
        let rt = ensure_tokio_reactor();
        let ocr_thumb = rig.manager.image_dir().join("with_ocr_thumb.png");
        let pure_thumb = rig.manager.image_dir().join("no_ocr_thumb.png");
        std::fs::write(&ocr_thumb, REAL_32X32_PNG).expect("write ocr thumb");
        std::fs::write(&pure_thumb, REAL_32X32_PNG).expect("write pure thumb");

        rt.block_on(async {
            let meta = WindowMetadata {
                source_app: "Snipaste".to_string(),
                window_title: "Screen Capture".to_string(),
                source_url: None,
                is_self: false,
            };
            let mut img_with_ocr = ClipboardItem::new_image(
                ocr_thumb.to_string_lossy().to_string(),
                ocr_thumb.to_string_lossy().to_string(),
                meta.clone(),
            );
            img_with_ocr.created_at = 1_775_100_020;
            img_with_ocr.updated_at = 1_775_100_020;
            img_with_ocr.ocr_text = Some("OCR   line one\nline two".to_string());
            let mut img_no_ocr = ClipboardItem::new_image(
                pure_thumb.to_string_lossy().to_string(),
                pure_thumb.to_string_lossy().to_string(),
                meta,
            );
            img_no_ocr.created_at = 1_775_100_010;
            img_no_ocr.updated_at = 1_775_100_010;
            img_no_ocr.ocr_text = None;
            rig.manager.insert_item(&img_with_ocr).await.expect("insert ocr image");
            rig.manager.insert_item(&img_no_ocr).await.expect("insert pure image");
            rig.presenter
                .dispatch(PresenterAction::RefreshFromCore)
                .await
                .expect("refresh presenter");
        });

        let (window, _) = mount_hud_window(
            cx,
            Arc::clone(&rig.presenter),
            Arc::clone(&rig.shell_host),
        );

        cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
            window.try_find(("hud-card-thumb-box", 0usize)).is_some()
                && window.try_find(("hud-card-ocr-preview", 0usize)).is_some()
                && window.try_find(("hud-card-thumb-box", 1usize)).is_some()
        })
        .await;

        cx.update_window(window.into(), |_, window, _| {
            assert_eq!(
                window.find(("hud-card-ocr-preview", 0usize)).label(),
                Some("OCR line one line two")
            );
            assert!(
                window.try_find(("hud-card-ocr-preview", 1usize)).is_none(),
                "pure screenshot without OCR must not render an OCR preview column"
            );
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn renders_smart_transform_buttons_in_preview_supports_preview_toggle_and_one_click_paste(
        cx: &mut TestAppContext,
    ) {
        let rig = build_populated_rig_with_visibility(true);
        let rt = ensure_tokio_reactor();

        let compact_json = r#"{"tool":"Qollect","native":true}"#;
        rt.block_on(async {
            let meta = WindowMetadata {
                source_app: "WindowsTerminal".to_string(),
                window_title: "PowerShell".to_string(),
                source_url: None,
                is_self: false,
            };
            let mut item = ClipboardItem::new_text(compact_json.to_string(), meta);
            item.created_at = 1_775_100_020;
            item.updated_at = 1_775_100_020;
            rig.manager.insert_item(&item).await.expect("insert json item");
            rig.presenter
                .dispatch(PresenterAction::RefreshFromCore)
                .await
                .expect("refresh presenter");
            rig.presenter
                .dispatch(PresenterAction::FocusIndex(0))
                .await
                .expect("focus json item");
        });

        let (window, hud) = mount_hud_window(
            cx,
            Arc::clone(&rig.presenter),
            Arc::clone(&rig.shell_host),
        );

        cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
            window.try_find("hud-preview-transforms").is_some()
                && window.try_find(("preview-transform-toggle", 0usize)).is_some()
        })
        .await;

        // Click flat transform icon button ("格式化 JSON") -> previews in-place AND copies WITHOUT closing HUD!
        cx.update_window(window.into(), |_, window, cx| {
            window.click(("preview-transform-toggle", 0usize), cx);
        })
        .unwrap();

        cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
            window
                .try_find("hud-preview-body")
                .and_then(|node| node.label().map(|s| s.to_string()))
                .is_some_and(|text| text.contains("\n  \"native\": true"))
        })
        .await;
        assert!(hud.read_with(cx, |v, _| v.snapshot().is_panel_visible));
        assert_eq!(rig.shell_host.hide_count(), 0);
        let preview_copied = rig.clipboard.take_written();
        assert_eq!(preview_copied.len(), 1);
        assert!(preview_copied[0].contains("\n  \"tool\": \"Qollect\""));

        // Click reset banner ("切回原文") -> reverts preview back to raw JSON without closing HUD!
        cx.update_window(window.into(), |_, window, cx| {
            window.click("btn-preview-reset-transform", cx);
        })
        .unwrap();

        cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
            window
                .try_find("hud-preview-body")
                .and_then(|node| node.label().map(|s| s.to_string()))
                .is_some_and(|text| text == compact_json)
        })
        .await;
        assert!(hud.read_with(cx, |v, _| v.snapshot().is_panel_visible));
        assert_eq!(rig.shell_host.hide_count(), 0);
    }

    #[gpui_kit::test]
    async fn calibrates_theme_tokens_and_renders_migrated_settings_controls_in_light_and_dark_modes(
        cx: &mut TestAppContext,
    ) {
        use gpui_kit::component::ActiveTheme as _;
        use qollect_presenter::UpdateManifestDto;

        use crate::settings::{SettingsRuntimeHandles, SettingsTab, SettingsWindowView};
        use crate::theme;

        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::apply_theme_mode("light", None, cx);
            assert_eq!(cx.theme().tokens.primary.color, theme::rgba_alpha(0x007AFF, 1.0));
            assert_eq!(
                cx.theme().tokens.button_primary.color,
                theme::rgba_alpha(0x007AFF, 1.0)
            );
            assert_eq!(
                cx.theme().tokens.progress_bar.color,
                theme::rgba_alpha(0x007AFF, 1.0)
            );
            assert_eq!(
                cx.theme().tokens.switch.color,
                theme::rgba_alpha(0x8E8E93, 0.35)
            );
            assert_eq!(
                cx.theme().tokens.switch_thumb.color,
                theme::rgba_alpha(0xFFFFFF, 1.0)
            );
            assert_eq!(cx.theme().tokens.background.color.a, 0.0);

            theme::apply_theme_mode("dark", None, cx);
            assert_eq!(cx.theme().tokens.primary.color, theme::rgba_alpha(0x0A84FF, 1.0));
            assert_eq!(
                cx.theme().tokens.button_primary.color,
                theme::rgba_alpha(0x0A84FF, 1.0)
            );
            assert_eq!(cx.theme().tokens.background.color.a, 0.0);
        });

        let rig = build_populated_rig_with_visibility(true);
        let handles = SettingsRuntimeHandles::new(Arc::clone(&rig.presenter));
        handles.set_available_update(Some(UpdateManifestDto {
            version: "9.9.9".to_string(),
            tag: "gpui-v9.9.9".to_string(),
            notes: "Test release".to_string(),
            url: "https://dl.zongqir.com/releases/latest/Qollect-Setup-9.9.9-x64.exe".to_string(),
            sha256: "0".repeat(64),
            size_bytes: Some(1024),
        }));

        cx.executor().allow_parking();
        let mut settings_entity = None;
        let window = cx.open_window(size(px(720.), px(560.)), |window, cx| {
            let my_handle = window.window_handle();
            let view = cx.new(|cx| SettingsWindowView::new(handles, my_handle, window, cx));
            settings_entity = Some(view.clone());
            Root::new(view, window, cx)
        });
        let settings = settings_entity.expect("mounted SettingsWindowView");

        for tab in [
            SettingsTab::General,
            SettingsTab::Shortcuts,
            SettingsTab::Integrations,
            SettingsTab::Data,
            SettingsTab::About,
        ] {
            cx.update_window(window.into(), |_, window, cx| {
                settings.update(cx, |v, cx| {
                    v.active_tab = tab;
                    if tab == SettingsTab::Integrations {
                        v.ocr.engine = qollect_presenter::OcrEngineKind::AiVision;
                    }
                    if tab == SettingsTab::About {
                        v.update_progress = Some((50, Some(100)));
                    }
                    cx.notify();
                });
                window.render_frame(cx);
            })
            .unwrap();
            if tab == SettingsTab::Integrations {
                cx.update_window(window.into(), |_, window, _| {
                    assert!(window.try_find("st-em-save-wrap").is_none(), "disabled SMTP card should collapse");
                    assert!(window.try_find("st-sr-save-wrap").is_none(), "disabled Share Relay card should collapse");
                })
                .unwrap();
                cx.update_window(window.into(), |_, window, cx| {
                    settings.update(cx, |v, cx| {
                        v.email.enabled = true;
                        v.ocr.enabled = true;
                        v.share_relay.enabled = true;
                        cx.notify();
                    });
                    window.render_frame(cx);
                })
                .unwrap();
                cx.update_window(window.into(), |_, window, _| {
                    let vp_w = f32::from(window.viewport_size().width);
                    for id in ["st-em-port-wrap", "st-em-save-wrap", "st-ocr-save-wrap", "st-sr-save-wrap"] {
                        let el = window.try_find(id).unwrap_or_else(|| panic!("missing {id}"));
                        let b = el.bounds();
                        let right = f32::from(b.origin.x) + f32::from(b.size.width);
                        assert!(
                            right <= vp_w + 0.5,
                            "Settings control '{id}' clipped horizontally: right={right} > vp_w={vp_w}"
                        );
                    }
                })
                .unwrap();
            }
        }
    }

    #[gpui_kit::test]
    async fn undo_toast_restores_deleted_card_and_hud_omits_permanent_key_hint_bar(
        cx: &mut TestAppContext,
    ) {
        let rig = build_populated_rig_with_visibility(true);
        let (window, hud) = mount_hud_window(
            cx,
            Arc::clone(&rig.presenter),
            Arc::clone(&rig.shell_host),
        );

        cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
            window.try_find("hud-key-hint-bar").is_none()
                && window
                    .find("hud-status-summary")
                    .label()
                    .is_some_and(|l| l.contains("cards=2|"))
        })
        .await;

        // Trigger delete via preview delete button twice (arm -> confirm)
        cx.update_window(window.into(), |_, window, cx| {
            window.click("btn-preview-delete", cx);
        })
        .unwrap();
        cx.update_window(window.into(), |_, window, cx| {
            window.click("btn-preview-delete", cx);
        })
        .unwrap();

        cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
            window.try_find("btn-toast-undo").is_some()
                && window
                    .find("hud-status-summary")
                    .label()
                    .is_some_and(|l| l.contains("cards=1|"))
        })
        .await;

        // Click Undo button on the 4s Toast -> restores deleted card immediately
        cx.update_window(window.into(), |_, window, cx| {
            window.click("btn-toast-undo", cx);
        })
        .unwrap();

        cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
            window.try_find("btn-toast-undo").is_none()
                && window
                    .find("hud-status-summary")
                    .label()
                    .is_some_and(|l| l.contains("cards=2|"))
                && hud.read(cx).snapshot().focused_index == Some(0)
        })
        .await;

        // Toggle Mini density and verify permanent hint bar stays omitted
        cx.update_window(window.into(), |_, window, cx| {
            window.click("btn-density-toggle", cx);
        })
        .unwrap();
        cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
            window.try_find("hud-key-hint-bar").is_none()
                && hud.read(cx).snapshot().density == WindowDensity::Mini
        })
        .await;

        // Shortcut help overlay (? / F1) still opens on demand and closes via Esc
        cx.update_window(window.into(), |_, window, cx| {
            window.dispatch_action(Box::new(crate::keymap::HudToggleShortcutHelp), cx);
        })
        .unwrap();
        cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
            hud.read(cx).shortcut_help_open
                && window.try_find("hud-shortcut-help-backdrop").is_some()
        })
        .await;
        cx.update_window(window.into(), |_, window, cx| {
            window.dispatch_action(Box::new(crate::keymap::HudSmartEscape), cx);
        })
        .unwrap();
        cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
            !hud.read(cx).shortcut_help_open
                && window.try_find("hud-shortcut-help-backdrop").is_none()
        })
        .await;
    }

    #[test]
    fn enforces_single_source_version_metadata() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let repo_root = manifest_dir
            .parent()
            .and_then(|p| p.parent())
            .expect("resolve repo root");

        assert!(
            !manifest_dir.join("assets/qollect-gpui.rc").exists(),
            "stale assets/qollect-gpui.rc must stay deleted (version comes from Cargo.toml)"
        );

        let http_client =
            std::fs::read_to_string(repo_root.join("crates/qollect-core/src/http_client.rs"))
                .expect("read http_client.rs");
        assert!(
            http_client.contains("CARGO_PKG_VERSION"),
            "http_client.rs user_agent must derive from CARGO_PKG_VERSION"
        );

        let iss = std::fs::read_to_string(repo_root.join("packaging/windows/qollect-gpui.iss"))
            .expect("read qollect-gpui.iss");
        assert!(
            !iss.contains("\"1.1.0\""),
            "qollect-gpui.iss must not keep hardcoded fallback version \"1.1.0\""
        );

        let release_yml =
            std::fs::read_to_string(repo_root.join(".github/workflows/release-gpui.yml"))
                .expect("read release-gpui.yml");
        assert!(
            !release_yml.contains("'1.1.0'") && !release_yml.contains("\"1.1.0\""),
            "release-gpui.yml must not hardcode fallback version 1.1.0"
        );
    }

    #[gpui_kit::test]
    async fn bounded_image_cache_evicts_only_lru_entries_and_clears_on_hide(
        cx: &mut TestAppContext,
    ) {
        use crate::hud_view::BoundedImageCache;
        use gpui_kit::{ImageCache as _, Resource, Styled as _};

        let dir = std::env::temp_dir().join(format!(
            "qollect-bounded-cache-test-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).expect("create temp image dir");
        let resources: Vec<Resource> = (0..5)
            .map(|i| {
                let p = dir.join(format!("img_{i}.png"));
                std::fs::write(&p, REAL_32X32_PNG).expect("write png");
                Resource::from(p)
            })
            .collect();

        struct CacheProbeView {
            cache: gpui_kit::Entity<BoundedImageCache>,
            resources: Vec<Resource>,
            verified: std::sync::Arc<std::sync::atomic::AtomicBool>,
        }
        impl gpui_kit::Render for CacheProbeView {
            fn render(
                &mut self,
                _: &mut gpui_kit::Window,
                _: &mut gpui_kit::Context<Self>,
            ) -> impl gpui_kit::IntoElement {
                let cache = self.cache.clone();
                let r = self.resources.clone();
                let verified = std::sync::Arc::clone(&self.verified);
                gpui_kit::canvas(
                    |_, _, _| {},
                    move |_, _, window, cx| {
                        if verified.swap(true, std::sync::atomic::Ordering::SeqCst) {
                            return;
                        }
                        cache.update(cx, |c, cx| {
                            for res in &r[..3] {
                                let _ = c.load(res, window, cx);
                            }
                            assert_eq!(c.len(cx), 3);
                            // Touch r[0] so r[1] becomes least recently used.
                            let _ = c.load(&r[0], window, cx);
                            let _ = c.load(&r[3], window, cx);
                            let _ = c.load(&r[4], window, cx);
                            assert_eq!(c.len(cx), 3);
                            assert!(c.contains(&r[0]), "recently touched entry must stay cached");
                            assert!(!c.contains(&r[1]), "oldest entry r[1] must be evicted");
                            assert!(!c.contains(&r[2]), "second-oldest entry r[2] must be evicted");
                            assert!(c.contains(&r[3]));
                            assert!(c.contains(&r[4]));

                            c.clear(window, cx);
                            assert_eq!(c.len(cx), 0);
                            assert!(c.is_empty(cx));
                        });
                    },
                )
                .size_full()
            }
        }

        cx.executor().allow_parking();
        cx.update(|cx| gpui_kit::init(cx));
        let verified = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let verified_check = std::sync::Arc::clone(&verified);
        let r = resources.clone();
        let _window = cx.open_window(size(px(200.), px(200.)), |_window, cx| {
            let cache = BoundedImageCache::new(3, cx);
            CacheProbeView {
                cache,
                resources: r,
                verified,
            }
        });
        cx.run_until_parked();
        assert!(
            verified_check.load(std::sync::atomic::Ordering::SeqCst),
            "paint callback must have executed BoundedImageCache LRU assertions"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[gpui_kit::test]
    async fn tag_filter_dropdown_excludes_ai_only_tags_while_preserving_fts_search(
        cx: &mut TestAppContext,
    ) {
        let rig = build_populated_rig_with_visibility(true);
        let rt = ensure_tokio_reactor();
        let meta = WindowMetadata {
            source_app: "WeChat".to_string(),
            window_title: "产品群".to_string(),
            source_url: None,
            is_self: false,
        };
        let ai_only_id = rt.block_on(async {
            let mut ai_item = ClipboardItem::new_text("季度预算草稿内容".to_string(), meta.clone());
            ai_item.created_at = 1_775_100_010;
            ai_item.updated_at = 1_775_100_010;
            ai_item.tags = Some(r#"["AI:自动噪声"]"#.to_string());
            let id = ai_item.id.clone();
            rig.manager.insert_item(&ai_item).await.expect("insert ai tagged item");
            rig.presenter
                .dispatch(PresenterAction::Initialize)
                .await
                .expect("refresh presenter with ai tag");
            id
        });

        let (window, hud) = mount_hud_window(
            cx,
            Arc::clone(&rig.presenter),
            Arc::clone(&rig.shell_host),
        );

        // Only AI tags exist -> filter button stays hidden.
        cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
            hud.read(cx).snapshot().tag_facets.iter().any(|f| f.is_ai_only)
                && window.try_find("btn-tag-filter-menu").is_none()
        })
        .await;

        // Add a manual tag on another item -> filter button appears, dropdown shows only manual tag.
        rt.block_on(async {
            let mut manual_item = ClipboardItem::new_text("周报正文".to_string(), meta);
            manual_item.created_at = 1_775_100_020;
            manual_item.updated_at = 1_775_100_020;
            manual_item.tags = Some(r#"["工作"]"#.to_string());
            rig.manager.insert_item(&manual_item).await.expect("insert manual tagged item");
            rig.presenter
                .dispatch(PresenterAction::Initialize)
                .await
                .expect("refresh presenter with manual tag");
        });
        cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
            hud.read(cx).snapshot().tag_facets.iter().any(|f| !f.is_ai_only)
                && window.try_find("btn-tag-filter-menu").is_some()
        })
        .await;
        cx.update_window(window.into(), |_, window, cx| {
            window.click("btn-preview-back", cx);
        })
        .unwrap();
        cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
            window.try_find("hud-preview-pane").is_none()
        })
        .await;
        cx.update_window(window.into(), |_, window, cx| {
            window.click("btn-tag-filter-menu", cx);
        })
        .unwrap();
        cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
            window.try_find(("filter-tag", 0usize)).is_some()
                && window.try_find(("filter-tag", 1usize)).is_none()
        })
        .await;
        // Stream cards show manual tag pill on card 0 ("工作") and hide AI-only pill on card 1 ("AI:自动噪声").
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window.try_find(("card-tag-pill", 0usize)).is_some(),
                "expected manual tag pill on card 0"
            );
            assert!(
                window.try_find(("card-tag-pill", 10usize)).is_none(),
                "expected AI-only tag pill on card 1 to be hidden"
            );
        })
        .unwrap();

        // Searching the AI tag text still matches via FTS5.
        cx.update_window(window.into(), |_, window, cx| {
            hud.update(cx, |view, cx| {
                view.dispatch_intent(
                    PresenterAction::SearchImmediate("自动噪声".to_string()),
                    window,
                    cx,
                );
            });
        })
        .unwrap();
        cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
            let cards = &hud.read(cx).snapshot().cards;
            cards.len() == 1 && cards[0].id.as_ref() == ai_only_id.as_str()
        })
        .await;
    }

    #[gpui_kit::test]
    async fn email_relay_modal_opens_from_preview_and_saves_smtp_config(
        cx: &mut TestAppContext,
    ) {
        let rig = build_populated_rig_with_visibility(true);
        let (window, _hud) = mount_hud_window(
            cx,
            Arc::clone(&rig.presenter),
            Arc::clone(&rig.shell_host),
        );

        cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
            window.try_find("btn-preview-email").is_some()
        })
        .await;

        cx.update_window(window.into(), |_, window, cx| {
            window.click("btn-preview-email", cx);
        })
        .unwrap();

        cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
            window.try_find("hud-email-modal").is_some()
                && window.try_find("btn-email-save-cfg").is_some()
        })
        .await;

        // Close & reopen cleanly
        cx.update_window(window.into(), |_, window, cx| {
            window.click("btn-email-close", cx);
        })
        .unwrap();
        cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
            window.try_find("hud-email-modal").is_none()
        })
        .await;
    }

    #[gpui_kit::test]
    async fn switches_locale_live_across_hud_preview_modals_and_mini(cx: &mut TestAppContext) {
        let rt = ensure_tokio_reactor();
        let rig = build_populated_rig_with_visibility(true);
        let (window, hud) = mount_hud_window(
            cx,
            Arc::clone(&rig.presenter),
            Arc::clone(&rig.shell_host),
        );

        cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
            window.try_find("btn-preview-email").is_some()
        })
        .await;

        let settings = rig.presenter.settings();
        let mut dto = settings.load_snapshot_sync().general;
        if dto.language != "zh-CN" {
            dto.language = "zh-CN".to_string();
            let saved_zh = rt.block_on(settings.save_general_async(dto.clone()));
            assert!(saved_zh.is_ok(), "save zh-CN general settings failed: {saved_zh:?}");
        }
        cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
            hud.read(cx).snapshot().language == "zh-CN"
        })
        .await;

        dto.language = "en-US".to_string();
        let saved = rt.block_on(settings.save_general_async(dto));
        assert!(saved.is_ok(), "save en-US general settings failed: {saved:?}");

        cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
            hud.read(cx).snapshot().language == "en-US"
        })
        .await;

        let has_cjk = |s: &str| s.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
        let en_locale = qollect_presenter::Locale::EnUs;
        let en_ph = qollect_presenter::i18n::hud::search_placeholder(
            en_locale,
            SurfaceMode::History,
        );
        assert!(!has_cjk(en_ph), "English search placeholder leaked CJK: {en_ph}");

        // Open email modal under en-US and verify live modal render + close.
        cx.update_window(window.into(), |_, window, cx| {
            window.click("btn-preview-email", cx);
        })
        .unwrap();
        cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
            window.try_find("hud-email-modal").is_some()
                && window.try_find("btn-email-save-cfg").is_some()
        })
        .await;
        cx.update_window(window.into(), |_, window, cx| {
            window.click("btn-email-close", cx);
        })
        .unwrap();
        cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
            window.try_find("hud-email-modal").is_none()
        })
        .await;

        // Toggle Mini density under en-US and verify zero errors.
        cx.update_window(window.into(), |_, window, cx| {
            window.click("btn-density-toggle", cx);
        })
        .unwrap();
        cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
            hud.read(cx).snapshot().density == WindowDensity::Mini
        })
        .await;

        // Verify host tray tooltip & menu labels in en-US contain zero CJK.
        let tray_state = TrayMenuSnapshot {
            language: "en-US".to_string(),
            hotkey_label: Some("Alt+X".to_string()),
            is_hud_visible: true,
            is_paused: false,
            today_count: 5,
            has_update: false,
            just_copied: false,
        };
        let tip = crate::build_tray_tooltip(&tray_state);
        let menu = crate::build_tray_menu_labels(&tray_state);
        for s in [
            tip.as_str(),
            menu.toggle_hud.as_str(),
            menu.toggle_pause.as_str(),
            menu.open_settings.as_str(),
            menu.quit_app.as_str(),
        ] {
            assert!(!has_cjk(s), "en-US tray string leaked CJK: {s}");
        }
    }

    fn wcag_contrast(fg: gpui_kit::Hsla, bg: gpui_kit::Hsla) -> f32 {
        let rel_lum = |c: gpui_kit::Hsla| {
            let rgb = c.to_rgb();
            let lin = |ch: f32| {
                if ch <= 0.03928 { ch / 12.92 } else { ((ch + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * lin(rgb.r) + 0.7152 * lin(rgb.g) + 0.0722 * lin(rgb.b)
        };
        let (l1, l2) = (rel_lum(fg), rel_lum(bg));
        (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
    }

    #[test]
    fn light_theme_has_three_layer_luminance_and_calm_accent_selection() {
        let light = crate::theme::MacHudPalette::resolve(false, 0.98);
        let light_min = crate::theme::MacHudPalette::resolve(false, 0.40);
        let dark = crate::theme::MacHudPalette::resolve(true, 0.98);
        assert!(light.window_bg.a >= 0.985, "default light window_bg alpha must resist bleed-through: {}", light.window_bg.a);
        assert!(light_min.window_bg.a >= 0.85, "min light window_bg alpha must stay >= 0.85: {}", light_min.window_bg.a);
        assert!(crate::theme::TEXT_MICRO >= 11.0, "TEXT_MICRO must stay >= 11.0px");
        assert_ne!(light.window_bg, light.drawer_bg, "light window_bg must differ from drawer_bg");
        assert_ne!(light.window_bg, light.input_bg, "light window_bg must differ from input_bg");
        assert_ne!(
            light.window_bg, light.collection_card_bg,
            "light window_bg must differ from collection_card_bg"
        );
        assert!(
            light.text_primary.l < light.text_secondary.l
                && light.text_secondary.l < light.text_tertiary.l
                && light.text_tertiary.l < light.window_bg.l,
            "light ink hierarchy must stay monotonic"
        );
        for (name, ink) in [
            ("primary", light.text_primary),
            ("secondary", light.text_secondary),
            ("tertiary", light.text_tertiary),
        ] {
            let ratio = wcag_contrast(ink, light.window_bg);
            assert!(ratio >= 4.5, "light text_{name} contrast {ratio:.2} < 4.5 on window_bg");
        }
        let hue_diff = |a: f32, b: f32| {
            let d = (a - b).abs();
            d.min(1.0 - d)
        };
        assert!(
            hue_diff(light.row_selected_bg.h, light.accent.h) < 0.05,
            "light row_selected_bg hue {} should match accent hue {}",
            light.row_selected_bg.h,
            light.accent.h
        );
        assert!(
            hue_diff(dark.row_selected_bg.h, dark.accent.h) < 0.05,
            "dark row_selected_bg hue {} should match accent hue {}",
            dark.row_selected_bg.h,
            dark.accent.h
        );
        assert_eq!(light.search_well_bg(false), light.chip_bg, "light idle search well must match sibling filter chips");
        assert_eq!(light.search_well_bg(true), light.input_bg, "light active search well must lift to input_bg");
        assert_eq!(light.search_well_border(false).a, 0.0, "light idle search well border must be transparent");
        assert_eq!(light.search_well_border(true), light.accent_focus_border(), "light active search well must show soft accent border");
        assert_ne!(light.field_surface_bg(), light.drawer_bg, "light modal/drawer input field must differ from white drawer_bg");
        assert_ne!(light.surface_inset_bg(), light.drawer_bg, "light read-only inset panel must differ from white drawer_bg");
        assert!(
            light.accent_soft_hover_bg().a > light.accent_soft_bg.a && light.accent_soft_hover_bg().a < 0.35,
            "light accent_soft_hover_bg alpha {} must gently exceed accent_soft_bg {} and stay < 0.35",
            light.accent_soft_hover_bg().a,
            light.accent_soft_bg.a
        );
        assert!(
            light.drawer_strip_scrim().a >= 0.15,
            "light drawer_strip_scrim alpha {} must be >= 0.15 to calm underlying list text",
            light.drawer_strip_scrim().a
        );
    }

    #[test]
    fn dark_theme_luminance_and_mineral_palette_invariants() {
        use crate::theme::{CARD_BG_PRESETS, MacHudPalette, QuickNoteThemeId};

        let dark = MacHudPalette::resolve(true, 0.98);
        assert!(
            dark.text_primary.l > dark.text_secondary.l
                && dark.text_secondary.l > dark.text_tertiary.l
                && dark.text_tertiary.l > dark.drawer_bg.l,
            "dark ink hierarchy must stay monotonic"
        );
        for (name, ink) in [
            ("primary", dark.text_primary),
            ("secondary", dark.text_secondary),
            ("tertiary", dark.text_tertiary),
        ] {
            let ratio = wcag_contrast(ink, dark.drawer_bg);
            assert!(ratio >= 4.5, "dark text_{name} contrast {ratio:.2} < 4.5 on drawer_bg");
        }
        assert!(
            dark.window_bg.l < dark.input_bg.l && dark.input_bg.l < dark.drawer_bg.l,
            "dark elevation must rise strictly: L0={} < L1={} < L2={}",
            dark.window_bg.l,
            dark.input_bg.l,
            dark.drawer_bg.l
        );
        assert!(
            dark.window_bg.l < dark.collection_card_bg.l
                && dark.collection_card_bg.l < dark.drawer_bg.l,
            "dark card must sit strictly between L0 and L2: L0={} < card={} < L2={}",
            dark.window_bg.l,
            dark.collection_card_bg.l,
            dark.drawer_bg.l
        );
        assert!(
            dark.accent_focus_border().a < 0.55,
            "dark focus border must stay soft, not full-bright neon: alpha={}",
            dark.accent_focus_border().a
        );
        assert_eq!(dark.search_well_bg(false), dark.input_bg, "dark idle search well must stay on L1 input_bg");
        assert_eq!(dark.field_surface_bg(), dark.input_bg, "dark input field must stay on L1 input_bg");
        assert_eq!(dark.surface_inset_bg(), dark.input_bg, "dark read-only inset panel must stay on L1 input_bg");
        assert!(
            dark.accent_soft_hover_bg().a > dark.accent_soft_bg.a && dark.accent_soft_hover_bg().a < 0.35,
            "dark accent_soft_hover_bg alpha {} must gently exceed accent_soft_bg {} and stay < 0.35",
            dark.accent_soft_hover_bg().a,
            dark.accent_soft_bg.a
        );
        assert!(
            dark.drawer_strip_scrim().a >= 0.34,
            "dark drawer_strip_scrim alpha {} must be >= 0.34 to calm underlying list text",
            dark.drawer_strip_scrim().a
        );

        assert_eq!(QuickNoteThemeId::default(), QuickNoteThemeId::Default);
        assert_eq!(QuickNoteThemeId::ALL.len(), CARD_BG_PRESETS.len());

        let light = MacHudPalette::resolve(false, 0.40);
        assert!(
            light.quick_note_shell_bg().a >= 0.98 && dark.quick_note_shell_bg().a >= 0.98,
            "quick note shell must remain opaque even at low glass opacity"
        );
        let neutral_editor = dark.quick_note_editor_bg(None);
        let tinted_editor = dark.quick_note_editor_bg(Some("sky"));
        assert!(neutral_editor.a >= 0.99 && tinted_editor.a >= 0.99);
        assert_ne!(neutral_editor, tinted_editor, "mineral tint must subtly shift L1 editor bg");
        assert!(
            (tinted_editor.l - neutral_editor.l).abs() < 0.12,
            "mineral tint must stay restrained (neutral text remains readable)"
        );
    }

    #[gpui_kit::test]
    async fn renders_date_group_headers_and_search_hit_highlights(cx: &mut TestAppContext) {
        let rt = ensure_tokio_reactor();
        let rig = build_populated_rig_with_visibility(true);
        let fixed_now = 1_775_100_000;
        let older_ix = rt.block_on(async {
            let meta = WindowMetadata {
                source_app: "Notes".to_string(),
                window_title: "Archive".to_string(),
                source_url: None,
                is_self: false,
            };
            let mut old_item = ClipboardItem::new_text("legacy invoice alpha".to_string(), meta);
            old_item.created_at = fixed_now - 10 * 86_400;
            old_item.updated_at = fixed_now - 10 * 86_400;
            rig.manager.insert_item(&old_item).await.expect("insert older item");
            rig.presenter
                .dispatch(PresenterAction::Initialize)
                .await
                .expect("refresh presenter");
            rig.presenter
                .snapshot()
                .timeline_offsets
                .older
                .expect("older bucket offset")
        });

        let (window, hud) = mount_hud_window(
            cx,
            Arc::clone(&rig.presenter),
            Arc::clone(&rig.shell_host),
        );

        cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
            window.try_find(("hud-date-group", 0usize)).is_none()
                && window.try_find(("hud-date-group", older_ix)).is_some()
        })
        .await;

        // Close the preview drawer before clicking top-bar controls covered by the overlay.
        if cx
            .update_window(window.into(), |_, window, _| {
                window.try_find("hud-preview-pane").is_some()
            })
            .unwrap()
        {
            cx.update_window(window.into(), |_, window, cx| {
                window.click("btn-preview-back", cx);
            })
            .unwrap();
            cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
                window.try_find("hud-preview-pane").is_none()
            })
            .await;
        }

        // Date group headers disappear in Collection mode.
        cx.update_window(window.into(), |_, window, cx| {
            window.click("tab-collection", cx);
        })
        .unwrap();
        cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
            hud.read(cx).snapshot().surface_mode == SurfaceMode::Collection
                && window.try_find(("hud-date-group", 0usize)).is_none()
                && window.try_find(("hud-date-group", older_ix)).is_none()
        })
        .await;

        // Switch back to History mode and verify search hit highlighting.
        cx.update_window(window.into(), |_, window, cx| {
            window.click("tab-collection", cx);
        })
        .unwrap();
        cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
            hud.read(cx).snapshot().surface_mode == SurfaceMode::History
        })
        .await;
        cx.update_window(window.into(), |_, window, cx| {
            hud.update(cx, |view, cx| {
                view.dispatch_intent(
                    PresenterAction::SearchImmediate("invoice".to_string()),
                    window,
                    cx,
                );
            });
        })
        .unwrap();
        cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
            window.try_find(("card-search-hit", 0usize)).is_some()
        })
        .await;

        // Favorite the matching invoice card, switch to Collection mode, and verify the
        // multi-line StyledText highlight path renders cleanly with the same test ID.
        cx.update_window(window.into(), |_, window, cx| {
            hud.update(cx, |view, cx| {
                let inv_id = view
                    .snapshot()
                    .cards
                    .iter()
                    .find(|c| c.snippet.contains("invoice"))
                    .expect("invoice card visible")
                    .id
                    .to_string();
                view.dispatch_intent(
                    PresenterAction::ToggleCollectionFavorite {
                        item_id: Some(inv_id),
                    },
                    window,
                    cx,
                );
            });
        })
        .unwrap();
        cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
            hud.read(cx)
                .snapshot()
                .cards
                .iter()
                .any(|c| c.snippet.contains("invoice") && c.is_collection_favorite)
        })
        .await;
        cx.update_window(window.into(), |_, window, cx| {
            window.click("tab-collection", cx);
        })
        .unwrap();
        cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
            hud.read(cx).snapshot().surface_mode == SurfaceMode::Collection
        })
        .await;
        cx.update_window(window.into(), |_, window, cx| {
            hud.update(cx, |view, cx| {
                view.dispatch_intent(
                    PresenterAction::SearchImmediate("invoice".to_string()),
                    window,
                    cx,
                );
            });
        })
        .unwrap();
        cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
            window.try_find(("card-search-hit", 0usize)).is_some()
        })
        .await;
    }

    #[gpui_kit::test]
    async fn ctrl_number_quick_pastes_and_enter_during_debounce_pastes_filtered_match(
        cx: &mut TestAppContext,
    ) {
        let rig = build_populated_rig_with_visibility(true);
        let (window, hud) = mount_hud_window(
            cx,
            Arc::clone(&rig.presenter),
            Arc::clone(&rig.shell_host),
        );

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.press("ctrl-2", cx);
        })
        .unwrap();

        cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
            !hud.read(cx).snapshot().is_panel_visible
        })
        .await;
        assert_eq!(rig.shell_host.hide_count(), 1);
        assert_eq!(rig.clipboard.take_written().len(), 1);

        // Re-open, wait for SetPanelVisible(true), type query, immediately hit Enter within 40ms debounce.
        cx.update_window(window.into(), |_, window, cx| {
            hud.update(cx, |v, cx| {
                v.dispatch_intent(PresenterAction::SetPanelVisible(true), window, cx);
                v.focus_search_box(window, cx);
            });
        })
        .unwrap();
        cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
            hud.read(cx).snapshot().is_panel_visible
        })
        .await;

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.input("34C759", cx);
            window.press("enter", cx);
        })
        .unwrap();

        cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
            !hud.read(cx).snapshot().is_panel_visible
        })
        .await;
        assert_eq!(rig.clipboard.take_written(), vec!["#34C759"]);
    }

    #[gpui_kit::test]
    async fn preview_drawer_hides_duplicate_entity_pill_on_pure_link_and_keeps_mixed_text_pills(
        cx: &mut TestAppContext,
    ) {
        let rig = build_populated_rig_with_visibility(true);
        let rt = ensure_tokio_reactor();
        rt.block_on(async {
            let meta = WindowMetadata {
                source_app: "Edge".to_string(),
                window_title: "GitHub".to_string(),
                source_url: None,
                is_self: false,
            };
            let mut pure_link = ClipboardItem::new_text(
                "https://github.com/zongqir-apps/qollector/releases/tag/gpui-v1.4.2".to_string(),
                meta.clone(),
            );
            pure_link.type_ = "link".to_string();
            pure_link.created_at = 1_775_100_010;
            pure_link.updated_at = 1_775_100_010;
            rig.manager.insert_item(&pure_link).await.expect("insert pure link");

            let mut mixed = ClipboardItem::new_text(
                "Read https://example.com/guide code 839204".to_string(),
                meta,
            );
            mixed.created_at = 1_775_100_005;
            mixed.updated_at = 1_775_100_005;
            rig.manager.insert_item(&mixed).await.expect("insert mixed text");

            rig.presenter
                .dispatch(PresenterAction::RefreshFromCore)
                .await
                .expect("refresh stream");
        });

        let (window, hud) = mount_hud_window(
            cx,
            Arc::clone(&rig.presenter),
            Arc::clone(&rig.shell_host),
        );

        // Index 0 is the pure link item -> no redundant quick-entity chip.
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
        })
        .unwrap();
        cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
            hud.read(cx).snapshot().preview.as_ref().is_some_and(|p| p.item_type == "link")
                && window.try_find("hud-preview-pane").is_some()
                && window.try_find(("preview-entity", 0usize)).is_none()
                && window.try_find("hud-preview-stats").is_some_and(|el| {
                    el.label()
                        .is_some_and(|lbl| lbl.contains("66") && (lbl.contains("1 行") || lbl.contains("1 line")))
                })
        })
        .await;

        // Index 1 is mixed text containing URL + OTP -> quick-entity chip renders.
        cx.update_window(window.into(), |_, window, cx| {
            hud.update(cx, |v, cx| v.dispatch_intent(PresenterAction::FocusIndex(1), window, cx));
        })
        .unwrap();
        cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
            hud.read(cx).snapshot().preview.as_ref().is_some_and(|p| p.item_type == "text")
                && window.try_find(("preview-entity", 0usize)).is_some()
        })
        .await;
    }

    #[gpui_kit::test]
    async fn titlebar_drag_area_remains_blank_across_surface_modes(
        cx: &mut TestAppContext,
    ) {
        let rig = build_populated_rig_with_visibility(true);
        let (window, hud) = mount_hud_window(
            cx,
            Arc::clone(&rig.presenter),
            Arc::clone(&rig.shell_host),
        );

        // Default History view -> blank drag bar
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
        })
        .unwrap();
        let drag_el = cx.update_window(window.into(), |_, window, _| {
            window.try_find("hud-titlebar-drag-area").map(|el| el.label().map(str::to_string))
        }).unwrap();
        assert_eq!(drag_el, Some(None), "initial titlebar drag area should have no text label");

        // Close preview drawer so Favorites button is uncovered, then verify blank drag bar in Favorites.
        cx.update_window(window.into(), |_, window, cx| {
            window.click("btn-preview-back", cx);
        })
        .unwrap();
        cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
            window.try_find("hud-preview-pane").is_none()
        })
        .await;
        cx.update_window(window.into(), |_, window, cx| {
            window.click("tab-collection", cx);
        })
        .unwrap();
        cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
            hud.read(cx).snapshot().surface_mode == SurfaceMode::Collection
                && window.try_find("hud-titlebar-drag-area").is_some_and(|el| el.label().is_none())
        })
        .await;

        // Return to History and apply a filter -> still blank drag bar.
        cx.update_window(window.into(), |_, window, cx| {
            window.click("tab-collection", cx);
        })
        .unwrap();
        cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
            hud.read(cx).snapshot().surface_mode == SurfaceMode::History
        })
        .await;
        cx.update_window(window.into(), |_, window, cx| {
            hud.update(cx, |v, cx| {
                v.dispatch_intent(PresenterAction::SearchImmediate("34C759".to_string()), window, cx);
            });
        })
        .unwrap();
        cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
            hud.read(cx).snapshot().surface_mode == SurfaceMode::History
                && hud.read(cx).snapshot().active_filter.has_user_applied_filters()
                && window.try_find("hud-titlebar-drag-area").is_some_and(|el| el.label().is_none())
        })
        .await;
    }

    #[test]
    fn enforces_ui_cjk_ratchet_firewall() {
        fn collect_rs(dir: &std::path::Path, out: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).expect("read qollect-gpui src dir") {
                let path = entry.expect("dir entry").path();
                if path.is_dir() {
                    collect_rs(&path, out);
                } else if path.extension().and_then(|s| s.to_str()) == Some("rs") {
                    out.push(path);
                }
            }
        }

        let src_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        collect_rs(&src_dir, &mut files);
        let mut cjk_files = Vec::new();
        for path in files {
            let raw = std::fs::read_to_string(&path).expect("read rust source");
            let non_test = raw.split("#[cfg(test)]").next().unwrap_or(&raw);
            let has_cjk = non_test.lines().any(|line| {
                let trimmed = line.trim_start();
                !trimmed.starts_with("//")
                    && trimmed.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
            });
            if has_cjk {
                let rel = path
                    .strip_prefix(&src_dir)
                    .expect("strip prefix")
                    .to_string_lossy()
                    .replace('\\', "/");
                cjk_files.push(rel);
            }
        }
        assert!(
            cjk_files.is_empty(),
            "UI CJK ratchet requires 0 files with hardcoded CJK, found {}: {:?}",
            cjk_files.len(),
            cjk_files
        );
    }

    #[gpui_kit::test]
    async fn source_app_visible_image_context_menu_has_share_and_share_modal_fits_mini(
        cx: &mut TestAppContext,
    ) {
        use crate::context_menu::CardContextMenuState;
        use crate::modals::{ShareModalPhase, ShareModalState};
        use gpui_kit::point;

        let rig = build_populated_rig_with_visibility(true);
        cx.executor().allow_parking();
        cx.update(|cx| {
            gpui_kit::init(cx);
            register_hud_keybindings(cx);
        });
        let mut hud_entity = None;
        let window = cx.open_window(size(px(320.), px(450.)), |window, cx| {
            let view = cx.new(|cx| {
                let shell: Arc<dyn HudShellHost> = Arc::clone(&rig.shell_host) as Arc<dyn HudShellHost>;
                QollectHudView::new(Arc::clone(&rig.presenter), shell, window, cx)
            });
            hud_entity = Some(view.clone());
            Root::new(view, window, cx)
        });
        let hud = hud_entity.expect("mounted Mini HUD");

        // 1. Copy source app is visible on history card WITHOUT hovering.
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window.try_find(("hud-card-source-app", 0usize)).is_some(),
                "expected hud-card-source-app on card 0 without hovering"
            );
        })
        .unwrap();

        // 2. Right-click context menu on an image card exposes QR share (`ctx-share`).
        cx.update_window(window.into(), |_, window, cx| {
            hud.update(cx, |v, cx| {
                let mut img_card = v.snapshot().cards[0].clone();
                img_card.item_type = "image".to_string();
                v.context_menu = Some(CardContextMenuState::from_card(
                    0,
                    &img_card,
                    false,
                    vec![],
                    point(px(20.), px(40.)),
                ));
                cx.notify();
            });
            window.render_frame(cx);
            assert!(
                window.try_find("ctx-share").is_some(),
                "expected ctx-share menu row on image card"
            );
            hud.update(cx, |v, cx| {
                v.context_menu = None;
                cx.notify();
            });
        })
        .unwrap();

        // 3. Share modal NeedsCloudConfirm card & upload button fit horizontally inside Mini (320px).
        cx.update_window(window.into(), |_, window, cx| {
            hud.update(cx, |v, cx| {
                let mut modal = ShareModalState::loading(1, "item-1".into(), "long text".into());
                modal.phase = ShareModalPhase::NeedsCloudConfirm {
                    content_type: "text".into(),
                    filename: None,
                    payload_bytes: 939,
                    relay_endpoint: "https://qollect-share.zongqir.com".into(),
                };
                v.share_modal = Some(modal);
                cx.notify();
            });
            window.render_frame(cx);
            let vp_w = f32::from(window.viewport_size().width);
            for id in ["hud-share-modal-card", "btn-share-confirm-upload-wrap"] {
                let el = window.try_find(id).unwrap_or_else(|| panic!("missing {id}"));
                let b = el.bounds();
                let right = f32::from(b.origin.x) + f32::from(b.size.width);
                assert!(
                    right <= vp_w + 0.5,
                    "Mini share modal control '{id}' clipped: right={right} > vp_w={vp_w}"
                );
            }
        })
        .unwrap();
    }
}
