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
use qollect_presenter::{PresenterAction, SurfaceMode, WindowDensity};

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
            Some("History|cards=2|selected=0|density=Normal")
        );
        assert!(
            window.try_find("hud-preview-pane").is_none(),
            "preview drawer must start closed on initial mount (list-first)"
        );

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
                    .is_some_and(|lbl| lbl.contains("64") && (lbl.contains("1 行") || lbl.contains("1 line")))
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
