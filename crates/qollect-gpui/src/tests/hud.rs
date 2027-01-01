use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui_kit::base::Root;
use gpui_kit::test::{TestAppContextExt as _, TestWindowExt as _};
use gpui_kit::{AppContext as _, Role, TestAppContext, px, size};
use qollect_core::core::models::{ClipboardItem, WindowMetadata};
use qollect_host::{
    TrayDaemonEvent, TrayDaemonHandle, TrayMenuSnapshot, parse_global_hotkey,
};
use qollect_presenter::{PresenterAction, SurfaceMode};

use crate::host::{HudShellHost, attach_resident_daemon_coordinator};
use crate::hud_view::QollectHudView;
use crate::keymap::register_hud_keybindings;

use super::{
    REAL_32X32_PNG, build_populated_rig_with_visibility, ensure_tokio_reactor, mount_hud_window,
};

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
            Some("History|cards=2|selected=0")
        );
        assert!(
            window.try_find("hud-preview-pane").is_none(),
            "preview drawer must start closed on initial mount (list-first)"
        );

        // Click 1-click OTP quick entity button on top card (`839204`) -> hides HUD & auto-pastes!
        window.click(("card-entity", 0usize), cx);
    })
    .unwrap();

    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        !rig.clipboard.take_written().is_empty() && !hud.read(cx).snapshot().is_panel_visible
    })
    .await;
    assert_eq!(rig.shell_host.hide_count(), 1);
    assert_eq!(rig.shell_host.auto_paste_count(), 1);

    // Re-show HUD before switching to Collection tab and resizing to compact width (300x390)
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| v.dispatch_intent(PresenterAction::SetPanelVisible(true), window, cx));
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        hud.read(cx).snapshot().is_panel_visible
    })
    .await;

    // Switch to Collection tab and resize to narrow compact width (300x390)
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
        window.resize(size(px(300.), px(390.)));
        window.bounds_changed(cx);
        window.render_frame(cx);
    })
    .unwrap();

    cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
        window.try_find("hud-preview-pane").is_none()
            && (f32::from(window.viewport_size().width) - 300.0).abs() < 1.0
    })
    .await;

    // Unified single-window responsive layout: clicking a card focuses immediately without auto-drawer lag,
    // and Space/Right opens the full-width preview drawer cleanly at 300px compact width.
    cx.update_window(window.into(), |_, window, cx| {
        window.click(("hud-card", 0usize), cx);
        window.press("space", cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
        window.try_find("hud-preview-pane").is_some()
            && window.try_find("hud-preview-backdrop-strip").is_none()
            && window.try_find("btn-quick-note-create").is_some()
            && window.try_find("btn-open-settings").is_none()
    })
    .await;

    cx.update(|cx| {
        let snap = hud.read(cx).snapshot();
        assert_eq!(snap.surface_mode, SurfaceMode::Collection);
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

    // Wake focuses the search input directly so CJK IME / Latin typing work immediately,
    // while keeping recent-search chips collapsed until the user explicitly opens search.
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        hud.update(cx, |v, _| v.mark_shown_now());
        window.input("34C759", cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.update(|cx| {
        assert_eq!(hud.read(cx).search.input.read(cx).value().as_ref(), "34C759");
    });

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

    // Recent-search chips remain suppressed on wake, even when query is empty.
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find(("recent-search", 0usize)).is_none());
    })
    .unwrap();

    // Empty search box forwards `space` to toggle the preview drawer, and `ctrl-o` closes it.
    cx.update_window(window.into(), |_, window, cx| {
        window.press("space", cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
        window.try_find("hud-preview-pane").is_some()
    })
    .await;
    cx.update_window(window.into(), |_, window, cx| {
        window.press("ctrl-o", cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
        window.try_find("hud-preview-pane").is_none()
    })
    .await;

    cx.update_window(window.into(), |_, window, cx| {
        window.click(("hud-card", 0usize), cx);
        window.press("space", cx);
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
    qollect_host::init_hud_lifecycle(false, 420, 540);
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
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| v.open_preview_drawer(window, cx));
    })
    .unwrap();

    // Verify card thumbnail container, split-pane preview reusing thumbnail (NO raw image decode yet!), and OCR drawer!
    cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
        window.try_find(("hud-card-thumb-box", 0usize)).is_some()
            && window.try_find(("btn-card-paste", 0usize)).is_none()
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

    // Keyboard zoom (`+`, `-`, `0`) and `Ctrl+C` work while Lightbox is open without closing it.
    cx.update_window(window.into(), |_, window, cx| {
        window.press("=", cx);
        assert!((hud.read(cx).overlays.modal.lightbox().unwrap().zoom - 1.25).abs() < 1e-4);
        window.press("-", cx);
        assert!((hud.read(cx).overlays.modal.lightbox().unwrap().zoom - 1.0).abs() < 1e-4);
        window.press("=", cx);
        window.press("0", cx);
        assert!((hud.read(cx).overlays.modal.lightbox().unwrap().zoom - 1.0).abs() < 1e-4);
        let _ = rig.clipboard.take_written();
        window.press("ctrl-c", cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
        !rig.clipboard.take_written().is_empty() && window.try_find("hud-lightbox-backdrop").is_some()
    })
    .await;
    assert_eq!(rig.shell_host.hide_count(), 0);

    // Closing Lightbox evicts ONLY `shot_raw.png`, keeping `shot_thumb.png` warm (cache 2 -> 1).
    cx.update_window(window.into(), |_, window, cx| {
        window.click("btn-lb-close", cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
        window.try_find("hud-lightbox-backdrop").is_none()
            && hud.read(cx).cached_image_count(cx) == 1
            && !hud.read(cx).image_cache_contains_path(&raw_png_path, cx)
            && hud.read(cx).image_cache_contains_path(&thumb_png_path, cx)
    })
    .await;

    // 1-click OCR OTP Hero Paste extracted directly from the screenshot (`718293`) -> hides HUD & auto-pastes!
    cx.update_window(window.into(), |_, window, cx| {
        window.click("btn-preview-hero-paste", cx);
    })
    .unwrap();

    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        !rig.clipboard.take_written().is_empty() && !hud.read(cx).snapshot().is_panel_visible
    })
    .await;
    assert_eq!(rig.shell_host.hide_count(), 1);
    assert_eq!(rig.shell_host.auto_paste_count(), 1);

    // Re-show HUD so the Option B warm-cache hide grace flow starts from visible state with warm thumbnail.
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| v.dispatch_intent(PresenterAction::SetPanelVisible(true), window, cx));
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        hud.read(cx).snapshot().is_panel_visible && hud.read(cx).cached_image_count(cx) == 1
    })
    .await;

    // Option B warm cache: hiding keeps decoded thumbnail warm during grace window,
    // re-showing within the grace cancels eviction, and hiding past grace clears to 0.
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| {
            v.set_hidden_image_cache_grace_for_test(Duration::from_secs(10));
            v.dispatch_intent(PresenterAction::SetPanelVisible(false), window, cx);
        });
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        !hud.read(cx).snapshot().is_panel_visible
    })
    .await;
    cx.update(|cx| {
        assert_eq!(
            hud.read(cx).cached_image_count(cx),
            1,
            "thumbnail must stay warm immediately after hide"
        );
    });

    // Re-show before the 10s grace elapses -> cancels pending eviction even after advancing clock past 10s.
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| v.dispatch_intent(PresenterAction::SetPanelVisible(true), window, cx));
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        hud.read(cx).snapshot().is_panel_visible
    })
    .await;
    cx.executor().advance_clock(Duration::from_secs(15));
    cx.run_until_parked();
    cx.update(|cx| {
        assert_eq!(
            hud.read(cx).cached_image_count(cx),
            1,
            "re-show inside grace must cancel deferred eviction"
        );
    });

    // Hide again and advance past the 10s grace -> cache must drop to 0.
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| v.dispatch_intent(PresenterAction::SetPanelVisible(false), window, cx));
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        !hud.read(cx).snapshot().is_panel_visible
    })
    .await;
    cx.update(|cx| {
        assert_eq!(
            hud.read(cx).cached_image_count(cx),
            1,
            "thumbnail must remain cached while grace timer has not expired"
        );
    });
    cx.executor().advance_clock(Duration::from_secs(11));
    cx.run_until_parked();
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        hud.read(cx).cached_image_count(cx) == 0
    })
    .await;

    // Hiding while Lightbox is open must purge image_cache immediately even with 30s grace.
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| {
            v.set_hidden_image_cache_grace_for_test(Duration::from_secs(30));
            v.dispatch_intent(PresenterAction::SetPanelVisible(true), window, cx);
        });
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        hud.read(cx).snapshot().is_panel_visible
    })
    .await;
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| v.open_preview_drawer(window, cx));
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
        hud.read(cx).snapshot().is_panel_visible
            && window.try_find("hud-preview-image-box").is_some()
            && hud.read(cx).cached_image_count(cx) == 1
    })
    .await;
    cx.update_window(window.into(), |_, window, cx| {
        window.click("hud-preview-image-box", cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
        window.try_find("hud-lightbox-backdrop").is_some()
            && hud.read(cx).cached_image_count(cx) == 2
    })
    .await;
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
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| v.open_preview_drawer(window, cx));
    })
    .unwrap();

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

    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| v.open_preview_drawer(window, cx));
    })
    .unwrap();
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

    // Resize to compact width (300x390) and verify permanent hint bar stays omitted
    cx.update_window(window.into(), |_, window, cx| {
        window.resize(size(px(300.), px(390.)));
        window.bounds_changed(cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
        window.try_find("hud-key-hint-bar").is_none()
            && (f32::from(window.viewport_size().width) - 300.0).abs() < 1.0
    })
    .await;

    // Shortcut help overlay (? / F1) still opens on demand and closes via Esc
    cx.update_window(window.into(), |_, window, cx| {
        window.dispatch_action(Box::new(crate::keymap::HudToggleShortcutHelp), cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
        hud.read(cx).overlays.modal.is_shortcut_help()
            && window.try_find("hud-shortcut-help-backdrop").is_some()
    })
    .await;
    cx.update_window(window.into(), |_, window, cx| {
        window.dispatch_action(Box::new(crate::keymap::HudSmartEscape), cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
        !hud.read(cx).overlays.modal.is_shortcut_help()
            && window.try_find("hud-shortcut-help-backdrop").is_none()
    })
    .await;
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
            "https://github.com/zongqir-apps/qollect/releases/tag/gpui-v1.4.2".to_string(),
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
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| v.open_preview_drawer(window, cx));
    })
    .unwrap();

    // Index 0 is the pure link item -> structured Link Site Card renders with no redundant quick-entity chip.
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
        hud.read(cx).snapshot().preview.as_ref().is_some_and(|p| p.item_type == "link")
            && window.try_find("hud-preview-pane").is_some()
            && window.try_find("hud-preview-link-stage").is_some()
            && window.try_find(("preview-entity", 0usize)).is_none()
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

    // Favorites button is immediately uncovered because the preview drawer starts closed.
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

#[gpui_kit::test]
async fn smart_escape_hides_sync_when_clean_and_dedups_snapshot_revision_and_wake_timestamp(
    cx: &mut TestAppContext,
) {
    let rig = build_populated_rig_with_visibility(true);
    let (window, hud) = mount_hud_window(
        cx,
        Arc::clone(&rig.presenter),
        Arc::clone(&rig.shell_host),
    );

    // Wait for initial populated snapshot while visible.
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        hud.read(cx).snapshot().is_panel_visible && hud.read(cx).snapshot().revision > 0
    })
    .await;

    // 1. Active filter/query: HudSmartEscape clears the filter without hiding the HUD.
    let hides_before = rig.shell_host.hide_count();
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| {
            v.dispatch_intent(PresenterAction::SearchImmediate("34C759".to_string()), window, cx);
        });
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        hud.read(cx).snapshot().active_filter.has_user_applied_filters()
    })
    .await;
    cx.update_window(window.into(), |_, window, cx| {
        window.dispatch_action(Box::new(crate::keymap::HudSmartEscape), cx);
    })
    .unwrap();
    assert_eq!(
        rig.shell_host.hide_count(),
        hides_before,
        "escape with active filter must not hide synchronously"
    );
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        !hud.read(cx).snapshot().active_filter.has_user_applied_filters()
    })
    .await;
    assert_eq!(rig.shell_host.hide_count(), hides_before);

    // 2. Same snapshot revision is ignored (no-op) and never mutates visible state.
    cx.update_window(window.into(), |_, window, cx| {
        let mut duplicate = (*hud.read(cx).snapshot()).clone();
        duplicate.is_panel_visible = false;
        let rev = duplicate.revision;
        hud.update(cx, |v, cx| {
            v.apply_snapshot_for_test(Arc::new(duplicate), window, cx);
        });
        assert_eq!(hud.read(cx).snapshot().revision, rev);
        assert!(hud.read(cx).snapshot().is_panel_visible);
    })
    .unwrap();

    // 3. Clean state: HudSmartEscape hides synchronously on UI thread before async roundtrip.
    cx.update_window(window.into(), |_, window, cx| {
        window.dispatch_action(Box::new(crate::keymap::HudSmartEscape), cx);
    })
    .unwrap();
    assert_eq!(
        rig.shell_host.hide_count(),
        hides_before + 1,
        "clean escape must call on_hide_window synchronously"
    );
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        !hud.read(cx).snapshot().is_panel_visible
    })
    .await;

    // 4. Re-show via SetPanelVisible(true) after mark_shown_now() does not overwrite last_shown_at.
    let marked_at = cx
        .update_window(window.into(), |_, _, cx| {
            hud.update(cx, |v, _| {
                v.mark_shown_now();
                v.last_shown_at()
            })
        })
        .unwrap();
    std::thread::sleep(Duration::from_millis(10));
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| {
            v.dispatch_intent(PresenterAction::SetPanelVisible(true), window, cx);
        });
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        hud.read(cx).snapshot().is_panel_visible
    })
    .await;
    cx.update(|cx| {
        assert_eq!(
            hud.read(cx).last_shown_at(),
            marked_at,
            "SetPanelVisible(true) must not reset last_shown_at stamped at wake time"
        );
    });
}

#[gpui_kit::test]
async fn confirm_paste_prepares_foreground_before_hide_and_preserves_queue_mid_drain(
    cx: &mut TestAppContext,
) {
    let rig = build_populated_rig_with_visibility(true);
    let (window, hud) = mount_hud_window(
        cx,
        Arc::clone(&rig.presenter),
        Arc::clone(&rig.shell_host),
    );

    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        hud.read(cx).snapshot().is_panel_visible && hud.read(cx).snapshot().cards.len() >= 2
    })
    .await;

    // 1. Normal ConfirmPaste: prepare foreground handoff -> hide -> trigger auto-paste.
    let _ = rig.shell_host.take_events();
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| {
            v.dispatch_intent(
                PresenterAction::ConfirmPaste {
                    plain_text_only: false,
                },
                window,
                cx,
            );
        });
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        !hud.read(cx).snapshot().is_panel_visible
    })
    .await;
    assert_eq!(
        rig.shell_host.take_events(),
        vec!["prepare_auto_paste", "hide", "trigger_auto_paste"],
        "normal ConfirmPaste must hand off foreground before hiding"
    );

    // 2. Re-show HUD, select 2 items in FIFO paste queue, confirm first paste without hiding.
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| {
            v.dispatch_intent(PresenterAction::SetPanelVisible(true), window, cx);
        });
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        hud.read(cx).snapshot().is_panel_visible && hud.read(cx).snapshot().cards.len() >= 2
    })
    .await;
    let (id1, id2) = cx
        .update(|cx| {
            let snap = hud.read(cx).snapshot();
            (snap.cards[0].id.to_string(), snap.cards[1].id.to_string())
        });
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| {
            v.dispatch_intent(
                PresenterAction::SetPasteQueueMode(qollect_presenter::PasteQueueMode::Fifo),
                window,
                cx,
            );
            v.dispatch_intent(PresenterAction::ToggleSelectItem(id1), window, cx);
            v.dispatch_intent(PresenterAction::ToggleSelectItem(id2), window, cx);
        });
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        let snap = hud.read(cx).snapshot();
        snap.queue_mode == qollect_presenter::PasteQueueMode::Fifo
            && snap.selected_ids.len() == 2
    })
    .await;

    let _ = rig.shell_host.take_events();
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| {
            v.dispatch_intent(
                PresenterAction::ConfirmPaste {
                    plain_text_only: true,
                },
                window,
                cx,
            );
        });
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        hud.read(cx).snapshot().selected_ids.len() == 1
    })
    .await;
    assert_eq!(
        rig.shell_host.take_events(),
        vec!["prepare_auto_paste", "trigger_auto_paste"],
        "paste queue mid-drain must prepare and trigger auto-paste without hiding"
    );
}

#[gpui_kit::test]
async fn preview_editor_focus_unlocks_enter_paste_and_non_tag_tab_switches_surface(
    cx: &mut TestAppContext,
) {
    let rig = build_populated_rig_with_visibility(true);
    let (window, hud) = mount_hud_window(
        cx,
        Arc::clone(&rig.presenter),
        Arc::clone(&rig.shell_host),
    );

    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        hud.read(cx).snapshot().is_panel_visible && hud.read(cx).snapshot().cards.len() >= 2
    })
    .await;

    // 1. Open preview drawer via Space, focus readonly preview Editor, press Enter -> pastes & hides.
    let _ = rig.clipboard.take_written();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.press("space", cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
        window.try_find("hud-preview-pane").is_some()
    })
    .await;
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| {
            v.preview.textarea.update(cx, |ed, cx| ed.focus(window, cx));
        });
        window.render_frame(cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        !hud.read(cx).snapshot().is_panel_visible
    })
    .await;
    assert_eq!(rig.clipboard.take_written().len(), 1);

    // 2. Re-show HUD, type non-tag query in search box, press Tab -> switches to Collection surface.
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| {
            v.dispatch_intent(PresenterAction::SetPanelVisible(true), window, cx);
            v.focus_search_box_for_wake(window, cx);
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
        window.render_frame(cx);
        window.press("tab", cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        hud.read(cx).snapshot().surface_mode == qollect_presenter::SurfaceMode::Collection
    })
    .await;

    // 3. Switch back to History with empty search box focused; Ctrl+C copies focused card without hiding.
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| {
            v.dispatch_intent(
                PresenterAction::SetSurfaceMode(qollect_presenter::SurfaceMode::History),
                window,
                cx,
            );
            v.dispatch_intent(PresenterAction::ClearActiveFilters, window, cx);
            v.focus_search_box_for_wake(window, cx);
        });
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        hud.read(cx).snapshot().surface_mode == qollect_presenter::SurfaceMode::History
            && hud.read(cx).snapshot().active_filter.input_query.is_empty()
            && !hud.read(cx).snapshot().cards.is_empty()
    })
    .await;
    let _ = rig.clipboard.take_written();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.press("ctrl-c", cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |_, _| {
        !rig.clipboard.take_written().is_empty()
    })
    .await;
    assert!(cx.update(|cx| hud.read(cx).snapshot().is_panel_visible));
}

#[gpui_kit::test]
async fn preview_more_menu_dismisses_on_backdrop_click(cx: &mut TestAppContext) {
    let rig = build_populated_rig_with_visibility(true);
    cx.executor().allow_parking();
    cx.update(|cx| {
        gpui_kit::init(cx);
        register_hud_keybindings(cx);
    });
    let mut hud_entity = None;
    let window = cx.open_window(size(px(340.), px(460.)), |window, cx| {
        let view = cx.new(|cx| {
            let shell: Arc<dyn HudShellHost> = Arc::clone(&rig.shell_host) as Arc<dyn HudShellHost>;
            QollectHudView::new(Arc::clone(&rig.presenter), shell, window, cx)
        });
        hud_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let hud = hud_entity.expect("mounted Mini HUD");

    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| {
            v.open_preview_drawer(window, cx);
            v.overlays.more_actions_open = true;
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.try_find("hud-preview-more-backdrop").is_some());
        window.click("hud-preview-more-backdrop", cx);
        window.render_frame(cx);
        assert!(!hud.read(cx).overlays.more_actions_open);
        assert!(window.try_find("hud-preview-more-backdrop").is_none());
    })
    .unwrap();
}

#[test]
fn lightbox_pan_release_suppresses_accidental_backdrop_close_and_search_window_centers_late_hit() {
    use crate::modals::{LightboxEvent, LightboxLocalOutcome, LightboxState};
    use crate::preview::overlays::window_snippet_around_first_hit;

    let mut lb = LightboxState::new("img-1".into(), "/tmp/a.png".into());
    lb.zoom = 2.0;
    assert_eq!(lb.apply_local_event(LightboxEvent::DragStart(100.0, 100.0), 420.0, 540.0), LightboxLocalOutcome::Updated);
    assert_eq!(lb.apply_local_event(LightboxEvent::DragMove(130.0, 115.0), 420.0, 540.0), LightboxLocalOutcome::Updated);
    assert_eq!(lb.apply_local_event(LightboxEvent::DragEnd, 420.0, 540.0), LightboxLocalOutcome::Updated);
    // Backdrop click right after dragging out of frame must be swallowed once.
    assert_eq!(lb.apply_local_event(LightboxEvent::BackdropClick, 420.0, 540.0), LightboxLocalOutcome::Ignored);
    // Next plain backdrop click closes normally.
    assert_eq!(lb.apply_local_event(LightboxEvent::BackdropClick, 420.0, 540.0), LightboxLocalOutcome::Unhandled);

    let long_cn = "这是一段非常长的前置上下文内容用来测试在窄窗口下搜索后半段关键词订单号39204的高亮定位效果";
    let windowed = window_snippet_around_first_hit(long_cn, "39204", 10);
    assert!(windowed.starts_with('…'));
    assert!(windowed.contains("39204"));
    assert!(windowed.chars().count() < long_cn.chars().count());
}

#[gpui_kit::test]
async fn ux_regressions_settings_button_visible_question_mark_in_search_ai_tag_filter_and_email_esc_guard(
    cx: &mut TestAppContext,
) {
    let rig = build_populated_rig_with_visibility(true);
    let settings_handles = crate::SettingsRuntimeHandles::new(Arc::clone(&rig.presenter));
    let (window, hud) = mount_hud_window(
        cx,
        Arc::clone(&rig.presenter),
        Arc::clone(&rig.shell_host),
    );

    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| {
            v.set_settings_handles(settings_handles.clone());
            cx.notify();
        });
        window.render_frame(cx);
        // Settings gear is always reachable in the top bar even without a pending update.
        assert!(window.try_find("btn-open-settings").is_some());

        // Typing '?' inside empty focused search box must enter '?' instead of opening shortcut help.
        window.input("?id=42", cx);
        window.render_frame(cx);
        assert!(!hud.read(cx).overlays.modal.is_shortcut_help());
        assert_eq!(hud.read(cx).search.input.read(cx).value().as_ref(), "?id=42");

        // Sending email modal must not be forcefully destroyed by close_overlay (Esc).
        let cfg = qollect_presenter::EmailRelayConfig::default();
        hud.update(cx, |v, cx| {
            let mut m = crate::modals::EmailModalState::new(
                "item-1".into(),
                "summary".into(),
                &cfg,
                qollect_presenter::Locale::ZhCn,
                window,
                cx,
            );
            m.is_sending = true;
            v.overlays.open_modal(crate::hud_view::ActiveModal::Email(m));
            v.close_overlay(window, cx);
            assert!(v.overlays.modal.email().is_some(), "close_overlay must preserve in-flight sending email modal");
            v.overlays.modal = crate::hud_view::ActiveModal::None;
        });
    })
    .unwrap();
}

#[gpui_kit::test]
async fn active_paste_queue_auto_pins_hud_shows_paste_next_button_and_unpins_on_clear(
    cx: &mut TestAppContext,
) {
    let rig = build_populated_rig_with_visibility(true);
    let (window, hud) = mount_hud_window(
        cx,
        Arc::clone(&rig.presenter),
        Arc::clone(&rig.shell_host),
    );

    let first_id = cx.update(|cx| hud.read(cx).snapshot().cards[0].id.to_string());
    assert!(!rig.shell_host.is_always_on_top());

    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| {
            v.dispatch_intent(PresenterAction::ToggleSelectItem(first_id.clone()), window, cx);
            v.dispatch_intent(
                PresenterAction::SetPasteQueueMode(qollect_presenter::PasteQueueMode::Fifo),
                window,
                cx,
            );
        });
    })
    .unwrap();

    cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
        window.try_find("btn-ms-paste-next").is_some()
            && rig.shell_host.is_always_on_top()
            && hud.read(cx).queue_auto_pinned
    })
    .await;

    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| {
            v.dispatch_intent(PresenterAction::ClearSelection, window, cx);
        });
    })
    .unwrap();

    cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
        window.try_find("btn-ms-paste-next").is_none()
            && !rig.shell_host.is_always_on_top()
            && !hud.read(cx).queue_auto_pinned
    })
    .await;
}

#[gpui_kit::test]
async fn source_app_chip_active_filters_and_preview_find_bar_work_end_to_end(
    cx: &mut TestAppContext,
) {
    let rig = build_populated_rig_with_visibility(true);
    let (window, hud) = mount_hud_window(
        cx,
        Arc::clone(&rig.presenter),
        Arc::clone(&rig.shell_host),
    );

    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        hud.read(cx).snapshot().is_panel_visible && !hud.read(cx).snapshot().cards.is_empty()
    })
    .await;

    // 1. Clicking source app badge activates visible source filter chip + result count.
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(("hud-card-source-app", 0usize), cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
        window.try_find("active-source-chip").is_some()
            && window.try_find("hud-filter-count").is_some()
            && window.try_find(("hud-card-source-app", 0usize)).is_none()
            && hud.read(cx).snapshot().active_filter.source_app.is_some()
    })
    .await;

    // Clear source chip via click.
    cx.update_window(window.into(), |_, window, cx| {
        window.click("active-source-chip", cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
        window.try_find("active-source-chip").is_none()
            && window.try_find(("hud-card-source-app", 0usize)).is_some()
            && hud.read(cx).snapshot().active_filter.source_app.is_none()
    })
    .await;

    // 2. Open preview drawer and toggle in-preview Ctrl+F find bar.
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| v.open_preview_drawer(window, cx));
        window.render_frame(cx);
        hud.update(cx, |v, cx| v.open_preview_find(window, cx));
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
        window.try_find("hud-preview-find-bar").is_some() && hud.read(cx).preview.find_open
    })
    .await;

    // 3. Typing inside preview find input + pressing Enter/Delete must NOT trigger paste or delete!
    cx.update_window(window.into(), |_, window, cx| {
        window.input("a", cx);
        window.press("enter", cx);
        window.press("delete", cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(rig.shell_host.hide_count(), 0, "Enter in preview find box must not paste/hide HUD");
    assert!(
        hud.read_with(cx, |v, _| v.ephemeral.pending_delete_id.is_none()),
        "Delete in preview find box must not arm card deletion"
    );

    // 4. Escape inside preview find input closes ONLY the find bar, keeping preview drawer open.
    cx.update_window(window.into(), |_, window, cx| {
        window.press("escape", cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
        window.try_find("hud-preview-find-bar").is_none()
            && !hud.read(cx).preview.find_open
            && hud.read(cx).preview.open
    })
    .await;
}

#[gpui_kit::test]
async fn native_scale_resize_defers_outside_app_borrow_so_reentrant_wm_size_succeeds(
    cx: &mut TestAppContext,
) {
    use std::cell::RefCell;
    use std::sync::atomic::AtomicUsize;

    thread_local! {
        static REENTRANT_WM_SIZE: RefCell<Option<Box<dyn FnMut(f32, f32)>>> = RefCell::new(None);
    }

    let rig = build_populated_rig_with_visibility(true);
    cx.executor().allow_parking();
    cx.update(|cx| {
        gpui_kit::init(cx);
        register_hud_keybindings(cx);
    });
    let mut hud_entity = None;
    let window = cx.open_window(size(px(420.), px(540.)), |window, cx| {
        let view = cx.new(|cx| {
            let shell: Arc<dyn HudShellHost> = Arc::clone(&rig.shell_host) as Arc<dyn HudShellHost>;
            QollectHudView::new(Arc::clone(&rig.presenter), shell, window, cx)
        });
        hud_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let hud = hud_entity.expect("mounted QollectHudView");

    // Simulate Win32 SetWindowPos synchronously firing WM_SIZE -> GPUI on_resize ->
    // AsyncApp::update_window(win_handle, |_, w, cx| w.bounds_changed(cx)).
    let reentrant_ok = Arc::new(AtomicUsize::new(0));
    let reentrant_err = Arc::new(AtomicUsize::new(0));
    let ok_ref = Arc::clone(&reentrant_ok);
    let err_ref = Arc::clone(&reentrant_err);
    let mut async_app = cx.to_async();
    let any_win: gpui_kit::AnyWindowHandle = window.into();
    REENTRANT_WM_SIZE.with(|slot| {
        *slot.borrow_mut() = Some(Box::new(move |w, h| {
            match async_app.update_window(any_win, |_, win, cx| {
                win.resize(size(px(w), px(h)));
                win.bounds_changed(cx);
            }) {
                Ok(()) => {
                    ok_ref.fetch_add(1, Ordering::SeqCst);
                }
                Err(_) => {
                    err_ref.fetch_add(1, Ordering::SeqCst);
                }
            }
        }));
    });
    rig.shell_host.enable_native_resize_with_hook(|w, h| {
        REENTRANT_WM_SIZE.with(|slot| {
            if let Some(cb) = slot.borrow_mut().as_mut() {
                cb(w, h);
            }
        });
    });

    // 100% -> 115%
    let _ = ensure_tokio_reactor().block_on(rig.presenter.set_ui_scale_pct_live(115));
    cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
        hud.read(cx).snapshot().ui_scale_pct == 115
            && (f32::from(window.viewport_size().width) - 483.0).abs() < 1.0
            && (f32::from(window.viewport_size().height) - 621.0).abs() < 1.0
    })
    .await;

    // 115% -> 100%
    let _ = ensure_tokio_reactor().block_on(rig.presenter.set_ui_scale_pct_live(100));
    cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
        hud.read(cx).snapshot().ui_scale_pct == 100
            && (f32::from(window.viewport_size().width) - 420.0).abs() < 1.0
            && (f32::from(window.viewport_size().height) - 540.0).abs() < 1.0
    })
    .await;

    REENTRANT_WM_SIZE.with(|slot| *slot.borrow_mut() = None);
    assert_eq!(reentrant_err.load(Ordering::SeqCst), 0, "WM_SIZE callback must never hit BorrowMutError");
    assert_eq!(reentrant_ok.load(Ordering::SeqCst), 2, "both scale native resizes must update viewport");
    assert_eq!(rig.shell_host.native_resizes(), vec![(483.0, 621.0), (420.0, 540.0)]);
}

#[gpui_kit::test]
async fn color_picker_only_in_collection_and_clears_on_surface_switch(cx: &mut TestAppContext) {
    let rig = build_populated_rig_with_visibility(true);
    cx.executor().allow_parking();
    let (window, hud) = mount_hud_window(
        cx,
        Arc::clone(&rig.presenter),
        Arc::clone(&rig.shell_host),
    );

    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        hud.read(cx).snapshot().is_panel_visible && !hud.read(cx).snapshot().cards.is_empty()
    })
    .await;

    let first_id = cx.update(|cx| Arc::clone(&hud.read(cx).snapshot().cards[0].id));

    // 1. History hover pill exposes paste/fav but NEVER renders a palette button or color strip.
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| {
            v.stream.hovered_card_id = Some(Arc::clone(&first_id));
            cx.notify();
        });
        window.render_frame(cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
        window.try_find(("btn-card-paste", 0usize)).is_some()
    })
    .await;
    cx.update_window(window.into(), |_, window, _| {
        assert!(window.try_find(("btn-card-color", 0usize)).is_none());
        assert!(window.try_find(("btn-coll-color", 0usize)).is_none());
        assert!(window.try_find(("card-bg-dot", 0usize)).is_none());
    })
    .unwrap();

    // 2. Favorite the item and switch to Collection: palette button appears and applies a card tint.
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| {
            v.dispatch_intent(
                PresenterAction::ToggleCollectionFavorite { item_id: Some(first_id.to_string()) },
                window,
                cx,
            );
            v.dispatch_intent(PresenterAction::SetSurfaceMode(SurfaceMode::Collection), window, cx);
        });
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        let snap = hud.read(cx).snapshot();
        snap.surface_mode == SurfaceMode::Collection
            && snap.cards.iter().any(|c| c.id == first_id)
    })
    .await;

    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| {
            v.stream.hovered_card_id = Some(Arc::clone(&first_id));
            cx.notify();
        });
        window.render_frame(cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
        window.try_find(("btn-coll-color", 0usize)).is_some()
    })
    .await;

    cx.update_window(window.into(), |_, window, cx| {
        window.click(("btn-coll-color", 0usize), cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
        hud.read(cx).overlays.color_picker_item_id.as_deref() == Some(first_id.as_ref())
            && window.try_find(("card-bg-dot", 1usize)).is_some()
    })
    .await;

    cx.update_window(window.into(), |_, window, cx| {
        window.click(("card-bg-dot", 1usize), cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        hud.read(cx).overlays.color_picker_item_id.is_none()
            && hud
                .read(cx)
                .snapshot()
                .cards
                .iter()
                .find(|c| c.id == first_id)
                .and_then(|c| c.card_background.as_deref())
                == Some("sand")
    })
    .await;

    // 3. Re-open color picker in Collection, then switch to History:
    //    picker state must clear automatically, History still has no palette button,
    //    and the item retains its persisted card_background for read-only tinting (Option A).
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| {
            v.stream.hovered_card_id = Some(Arc::clone(&first_id));
            cx.notify();
        });
        window.render_frame(cx);
        window.click(("btn-coll-color", 0usize), cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        hud.read(cx).overlays.color_picker_item_id.as_deref() == Some(first_id.as_ref())
    })
    .await;

    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| {
            v.dispatch_intent(PresenterAction::SetSurfaceMode(SurfaceMode::History), window, cx);
        });
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        hud.read(cx).snapshot().surface_mode == SurfaceMode::History
    })
    .await;

    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| {
            v.stream.hovered_card_id = Some(Arc::clone(&first_id));
            cx.notify();
        });
        window.render_frame(cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
        window.try_find(("btn-card-paste", 0usize)).is_some()
    })
    .await;
    cx.update_window(window.into(), |_, window, cx| {
        assert!(hud.read(cx).overlays.color_picker_item_id.is_none());
        assert!(window.try_find(("btn-card-color", 0usize)).is_none());
        assert!(window.try_find(("btn-coll-color", 0usize)).is_none());
        assert!(window.try_find(("card-bg-dot", 0usize)).is_none());
        let snap = hud.read(cx).snapshot();
        let tinted = snap
            .cards
            .iter()
            .find(|c| c.id == first_id)
            .and_then(|c| c.card_background.as_deref());
        assert_eq!(tinted, Some("sand"));
    })
    .unwrap();
}

#[gpui_kit::test]
async fn dismissless_top_bar_layout_and_free_compact_resize_work_cleanly(
    cx: &mut TestAppContext,
) {
    let rig = build_populated_rig_with_visibility(true);
    let handles = crate::SettingsRuntimeHandles::new(Arc::clone(&rig.presenter));
    let (window, hud) = mount_hud_window(
        cx,
        Arc::clone(&rig.presenter),
        Arc::clone(&rig.shell_host),
    );
    cx.update_window(window.into(), |_, _, cx| {
        hud.update(cx, |v, cx| {
            v.set_settings_handles(handles.clone());
            cx.notify();
        });
    })
    .unwrap();

    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        hud.read(cx).snapshot().is_panel_visible && !hud.read(cx).snapshot().cards.is_empty()
    })
    .await;

    // 1. Top bar omits both `btn-hide-to-tray` and `btn-density-toggle`, ordering left [Settings] and right [Quick Note][Pin].
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("btn-hide-to-tray").is_none(), "HUD must not render close × button");
        assert!(window.try_find("btn-density-toggle").is_none(), "HUD must not render Mini/Normal toggle button");
        let settings_x = f32::from(window.find("btn-open-settings").bounds().origin.x);
        let note_x = f32::from(window.find("btn-quick-note-create").bounds().origin.x);
        let pin_x = f32::from(window.find("btn-always-on-top").bounds().origin.x);
        assert!(settings_x < note_x && note_x < pin_x, "expected left [Settings] -> right [Quick Note][Pin], got {settings_x}, {note_x}, {pin_x}");
        assert_eq!(hud.read(cx).ephemeral.wake_seq.get(), 0);
    })
    .unwrap();

    // 2. Pinned state also omits `btn-hide-to-tray`; unpinning restores blur-dismiss semantics.
    cx.update_window(window.into(), |_, window, cx| {
        window.click("btn-always-on-top", cx);
        window.render_frame(cx);
        assert!(rig.shell_host.is_always_on_top());
        assert!(window.try_find("btn-hide-to-tray").is_none(), "Pinned HUD must not render close × button");
        window.click("btn-always-on-top", cx);
        window.render_frame(cx);
        assert!(!rig.shell_host.is_always_on_top());
    })
    .unwrap();

    // 3. Free drag-resize down to 300x390 renders compact layout cleanly and persists the narrow size on hide.
    cx.update_window(window.into(), |_, window, cx| {
        window.resize(size(px(300.), px(390.)));
        window.bounds_changed(cx);
        window.render_frame(cx);
        assert!(window.try_find("btn-hide-to-tray").is_none());
        assert!(window.try_find("btn-density-toggle").is_none());
        assert!(window.try_find("btn-open-settings").is_some());
        assert!(window.try_find("btn-always-on-top").is_some());
    })
    .unwrap();

    // 4. Each wake advances `wake_seq` cleanly and renders without panic; Esc hides and persists 300x390.
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| {
            v.mark_shown_now();
            assert_eq!(v.ephemeral.wake_seq.get(), 1);
            cx.notify();
        });
        window.render_frame(cx);
        hud.update(cx, |v, cx| {
            v.mark_shown_now();
            assert_eq!(v.ephemeral.wake_seq.get(), 2);
            cx.notify();
        });
        window.render_frame(cx);
        window.press("escape", cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |_, _| {
        rig.shell_host.hide_count() == 1
            && rig.presenter.load_ui_prefs().normal_width == Some(300.0)
            && rig.presenter.load_ui_prefs().normal_height == Some(390.0)
    })
    .await;
}

#[gpui_kit::test]
async fn shortcut_badges_render_right_aligned_for_top_9_and_yield_to_hover_pill(
    cx: &mut TestAppContext,
) {
    let rig = build_populated_rig_with_visibility(true);
    ensure_tokio_reactor().block_on(async {
        let fixed_now = 1_775_100_000;
        let meta = WindowMetadata {
            source_app: "WeChat".to_string(),
            window_title: "研发群".to_string(),
            source_url: None,
            is_self: false,
        };
        for i in 0..8_i64 {
            let mut item = ClipboardItem::new_text(
                format!("Extra history item #{i} with enough detail for testing"),
                meta.clone(),
            );
            item.created_at = fixed_now - 300 - i * 10;
            item.updated_at = fixed_now - 300 - i * 10;
            rig.manager.insert_item(&item).await.expect("insert extra item");
        }
        rig.presenter
            .dispatch(PresenterAction::Initialize)
            .await
            .expect("refresh presenter");
    });

    let (window, hud) = mount_hud_window(
        cx,
        Arc::clone(&rig.presenter),
        Arc::clone(&rig.shell_host),
    );
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        hud.read(cx).snapshot().cards.len() >= 10
    })
    .await;

    // Resize tall enough so rows 0..=9 are all realized in the virtual list.
    cx.update_window(window.into(), |_, window, cx| {
        window.resize(size(px(880.), px(880.)));
        window.bounds_changed(cx);
        window.render_frame(cx);
    })
    .unwrap();

    let first_id = cx.update(|cx| Arc::clone(&hud.read(cx).snapshot().cards[0].id));

    // 1. History default state: top-9 badges sit on the right of metadata; 10th row omits badge; no hover peek overlay.
    cx.update_window(window.into(), |_, window, _| {
        let src_x = f32::from(window.find(("hud-card-source-app", 0usize)).bounds().origin.x);
        let badge_x = f32::from(window.find(("card-shortcut-badge", 0usize)).bounds().origin.x);
        assert!(
            badge_x > src_x,
            "expected right-aligned shortcut badge ({badge_x}) after source app ({src_x})"
        );
        assert!(window.try_find(("card-shortcut-badge", 8usize)).is_some());
        assert!(window.try_find(("card-shortcut-badge", 9usize)).is_none());
        assert!(window.try_find("hud-docked-peek-card").is_none());
    })
    .unwrap();

    // 2. Hovering row 0 hides its shortcut badge in favor of the hover action pill; row 1 keeps its badge.
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| {
            v.stream.hovered_card_id = Some(Arc::clone(&first_id));
            cx.notify();
        });
        window.render_frame(cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
        window.try_find(("btn-card-paste", 0usize)).is_some()
    })
    .await;
    cx.update_window(window.into(), |_, window, _| {
        assert!(
            window.try_find(("card-shortcut-badge", 0usize)).is_none(),
            "hovered history row must hide shortcut badge so hover pill takes the right slot"
        );
        assert!(window.try_find(("card-shortcut-badge", 1usize)).is_some());
        assert!(window.try_find("hud-docked-peek-card").is_none());
    })
    .unwrap();

    // 3. Collection view: badge sits right of metadata & left of star, and yields to hover actions on hover.
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| {
            v.dispatch_intent(PresenterAction::SetSurfaceMode(SurfaceMode::Collection), window, cx);
        });
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |window, cx| {
        hud.read(cx).snapshot().surface_mode == SurfaceMode::Collection
            && window.try_find(("coll-shortcut-badge", 0usize)).is_some()
    })
    .await;

    let coll_first_id = cx.update(|cx| Arc::clone(&hud.read(cx).snapshot().cards[0].id));
    cx.update_window(window.into(), |_, window, _| {
        let src_x = f32::from(window.find(("coll-card-source-app", 0usize)).bounds().origin.x);
        let badge_x = f32::from(window.find(("coll-shortcut-badge", 0usize)).bounds().origin.x);
        let fav_x = f32::from(window.find(("btn-card-fav", 0usize)).bounds().origin.x);
        assert!(
            src_x < badge_x && badge_x < fav_x,
            "expected collection shortcut badge ({badge_x}) between source ({src_x}) and star ({fav_x})"
        );
    })
    .unwrap();

    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| {
            v.stream.hovered_card_id = Some(Arc::clone(&coll_first_id));
            cx.notify();
        });
        window.render_frame(cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
        window.try_find(("btn-coll-paste", 0usize)).is_some()
    })
    .await;
    cx.update_window(window.into(), |_, window, _| {
        assert!(
            window.try_find(("coll-shortcut-badge", 0usize)).is_none(),
            "hovered collection card must hide shortcut badge when hover actions appear"
        );
        assert!(window.try_find(("btn-card-fav", 0usize)).is_some());
    })
    .unwrap();
}
