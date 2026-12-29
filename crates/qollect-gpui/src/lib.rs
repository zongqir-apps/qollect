#![forbid(unsafe_code)]

extern crate gpui_kit as gpui;

pub mod bootstrap;
pub use modals::context_menu;
pub mod host;
pub mod hud_view;
pub mod keymap;
pub mod modals;
pub mod preview;
pub mod settings;
pub mod theme;

pub use bootstrap::{APP_IDENTIFIER, BootstrappedRuntime, resolve_default_app_data_dir};
pub use host::{
    HudShellHost, IDLE_MEMORY_TRIM_DELAY, NativeShellHost, RecordingShellHost,
    attach_resident_daemon_coordinator, window_size_for_density,
};
pub use hud_view::QollectHudView;
pub use keymap::{HUD_KEY_CONTEXT, register_hud_keybindings};
pub use settings::SettingsRuntimeHandles;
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

        for subdir in ["settings", "modals", "preview"] {
            let sub_path = src_dir.join(subdir);
            let mut sub_prod_lines = 0usize;
            for entry in std::fs::read_dir(&sub_path).expect("read qollect-gpui subdir") {
                let entry = entry.expect("dir entry");
                let path = entry.path();
                if path.extension().and_then(|s| s.to_str()) == Some("rs") {
                    let content = std::fs::read_to_string(&path).expect("read subdir rust source");
                    let non_test_body = content.split("#[cfg(test)]").next().unwrap_or(&content);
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
            assert!(
                sub_prod_lines < MAX_SETTINGS_WINDOW_NON_TEST_LOC,
                "On-demand {subdir} budget exceeded: {sub_prod_lines} LOC >= {MAX_SETTINGS_WINDOW_NON_TEST_LOC} LOC"
            );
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
        tray_daemon.push_event(TrayDaemonEvent::ToggleDensity);
        cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
            rig.manager.is_paused()
                && hud.read(cx).snapshot().density == WindowDensity::Mini
                && tray_daemon.current_menu_snapshot().is_paused
                && tray_daemon.current_menu_snapshot().is_mini_density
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
        let handles = SettingsRuntimeHandles::new(Arc::clone(&rig.presenter), None);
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
            SettingsTab::Data,
            SettingsTab::About,
        ] {
            cx.update_window(window.into(), |_, window, cx| {
                settings.update(cx, |v, cx| {
                    v.active_tab = tab;
                    if tab == SettingsTab::About {
                        v.update_progress = Some((50, Some(100)));
                    }
                    cx.notify();
                });
                window.render_frame(cx);
            })
            .unwrap();
        }
    }

    #[gpui_kit::test]
    async fn undo_toast_restores_deleted_card_and_key_hint_bar_renders_in_normal_and_mini(
        cx: &mut TestAppContext,
    ) {
        let rig = build_populated_rig_with_visibility(true);
        let (window, hud) = mount_hud_window(
            cx,
            Arc::clone(&rig.presenter),
            Arc::clone(&rig.shell_host),
        );

        cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
            window.try_find("hud-key-hint-bar").is_some()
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

        // Toggle Mini density and verify hint bar remains present
        cx.update_window(window.into(), |_, window, cx| {
            window.click("btn-density-toggle", cx);
        })
        .unwrap();
        cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
            window.try_find("hud-key-hint-bar").is_some()
                && hud.read(cx).snapshot().density == WindowDensity::Mini
        })
        .await;
    }
}
