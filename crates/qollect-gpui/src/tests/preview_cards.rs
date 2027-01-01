//! Integration tests for Preview Drawer v2 structured stages:
//! Color dedicated stage, Link site card (clean copy + decoded query), Timestamp stage,
//! Hero OTP card, and Image 2.0 metadata capsule + backdrop toggle + single-image file preview.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{AppContext as _, TestAppContext};
use gpui_kit::test::{TestAppContextExt as _, TestWindowExt as _};
use qollect_core::core::models::{ClipboardItem, WindowMetadata};
use qollect_presenter::PresenterAction;

use super::{
    REAL_32X32_PNG, build_populated_rig_with_visibility, ensure_tokio_reactor, mount_hud_window,
};
use crate::preview::ImageBackdropMode;

#[gpui_kit::test]
async fn structured_preview_stages_render_color_link_timestamp_and_hero_otp_with_copy_only_click(
    cx: &mut TestAppContext,
) {
    let rig = build_populated_rig_with_visibility(true);
    let fixed_now = 1_775_100_000;
    ensure_tokio_reactor().block_on(async {
        let mut link_item = ClipboardItem::new_text(
            "https://search.bilibili.com/all?keyword=%E5%89%AA%E8%B4%B4%E6%9D%BF&spm_id_from=333.1007&page=2".into(),
            WindowMetadata {
                source_app: "Chrome".into(),
                window_title: "剪贴板 - 哔哩哔哩 - Google Chrome".into(),
                source_url: None,
                is_self: false,
            },
        );
        link_item.created_at = fixed_now - 300;
        link_item.updated_at = fixed_now - 300;
        rig.manager.insert_item(&link_item).await.unwrap();

        let mut ts_item = ClipboardItem::new_text(
            "1767225300".into(),
            WindowMetadata {
                source_app: "Terminal".into(),
                window_title: "logs".into(),
                source_url: None,
                is_self: false,
            },
        );
        ts_item.created_at = fixed_now - 60;
        ts_item.updated_at = fixed_now - 60;
        rig.manager.insert_item(&ts_item).await.unwrap();

        let mut dt_item = ClipboardItem::new_text(
            "2025-12-31T23:55:00Z".into(),
            WindowMetadata {
                source_app: "Logs".into(),
                window_title: "server.log".into(),
                source_url: None,
                is_self: false,
            },
        );
        dt_item.created_at = fixed_now - 80;
        dt_item.updated_at = fixed_now - 80;
        rig.manager.insert_item(&dt_item).await.unwrap();

        rig.presenter
            .dispatch(PresenterAction::RefreshFromCore)
            .await
            .unwrap();
        rig.presenter
            .dispatch(PresenterAction::FocusIndex(0))
            .await
            .unwrap();
    });

    // Order by updated_at desc:
    // 0: OTP ("【钉钉】登录验证码 839204，5分钟内有效", fixed_now - 30)
    // 1: Timestamp ("1767225300", fixed_now - 60)
    // 2: Color ("#34C759", fixed_now - 120)
    // 3: Link (bilibili search URL, fixed_now - 300)
    let (window, hud) = mount_hud_window(
        cx,
        Arc::clone(&rig.presenter),
        Arc::clone(&rig.shell_host),
    );
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| v.open_preview_drawer(window, cx));
    })
    .unwrap();

    // 1. Focused item 0 is OTP message -> Hero OTP strip + seamless text body with no hidden fold gutter; clicking Hero Copy copies WITHOUT hiding HUD.
    cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
        window.try_find("hud-preview-hero-entity").is_some()
            && window.try_find("btn-preview-hero-copy").is_some()
            && window.try_find("hud-preview-body").is_some()
    })
    .await;
    if let Some(origin_x) = hud.read_with(cx, |v, cx| v.preview.textarea.read(cx).text_origin_offset()) {
        assert!(
            f32::from(origin_x) <= 10.0,
            "preview Editor must disable folding gutter so left margin stays symmetric (got origin_x={origin_x:?})"
        );
    }
    cx.update_window(window.into(), |_, window, cx| {
        window.click("btn-preview-hero-copy", cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        hud.read(cx).preview.is_inline_copied("hero-entity-copy")
            && !rig.clipboard.take_written().is_empty()
    })
    .await;
    assert_eq!(rig.shell_host.hide_count(), 0);

    // 2. Move down to item 1 (Timestamp) -> Timestamp dedicated stage replaces raw Editor.
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| {
            v.dispatch_intent(PresenterAction::MoveFocusDown, window, cx);
        });
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
        window.try_find("hud-preview-timestamp-stage").is_some()
            && window.try_find("hud-preview-body").is_none()
            && window.try_find("ts-row-utc").is_some()
    })
    .await;
    cx.update_window(window.into(), |_, window, cx| {
        window.click("ts-row-utc", cx);
    })
    .unwrap();
    let mut ts_copied = Vec::new();
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        let got = rig.clipboard.take_written();
        if !got.is_empty() {
            ts_copied.extend(got);
        }
        hud.read(cx).preview.is_inline_copied("ts-row-utc") && !ts_copied.is_empty()
    })
    .await;
    assert_eq!(rig.shell_host.hide_count(), 0);
    assert_eq!(ts_copied, vec!["2025-12-31T23:55:00Z"]);

    // 2b. Move down to item 2 (Human DateTime "2025-12-31T23:55:00Z") -> bidirectional card converts to Unix seconds!
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| {
            v.dispatch_intent(PresenterAction::MoveFocusDown, window, cx);
        });
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
        window.try_find("hud-preview-timestamp-stage").is_some()
            && window.try_find("hud-preview-body").is_none()
            && window.try_find("ts-row-sec").is_some()
    })
    .await;
    cx.update_window(window.into(), |_, window, cx| {
        window.click("ts-row-sec", cx);
    })
    .unwrap();
    let mut dt_sec_copied = Vec::new();
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        let got = rig.clipboard.take_written();
        if !got.is_empty() {
            dt_sec_copied.extend(got);
        }
        hud.read(cx).preview.is_inline_copied("ts-row-sec") && !dt_sec_copied.is_empty()
    })
    .await;
    assert_eq!(rig.shell_host.hide_count(), 0);
    assert_eq!(dt_sec_copied, vec!["1767225300"]);

    // 3. Move down to item 3 (Color "#34C759") -> Color dedicated stage replaces raw Editor; OKLCH tile rendered.
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| {
            v.dispatch_intent(PresenterAction::MoveFocusDown, window, cx);
        });
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
        window.try_find("hud-preview-color-stage").is_some()
            && window.try_find("hud-preview-color-hero").is_some()
            && window.try_find("hud-preview-color-contrast").is_some()
            && window.try_find("color-var-tint").is_some()
            && window.try_find("color-var-base").is_some()
            && window.try_find("color-var-shade").is_some()
            && window.try_find("btn-swatch-oklch").is_some()
            && window.try_find("hud-preview-body").is_none()
    })
    .await;
    cx.update_window(window.into(), |_, window, _| {
        let hero_x = f32::from(window.find("hud-preview-color-hero").bounds().origin.x);
        let hex_x = f32::from(window.find("btn-swatch-hex").bounds().origin.x);
        assert!(
            hex_x > hero_x,
            "wide preview drawer must place unified format table ({hex_x}) to the right of Pantone specimen card ({hero_x})"
        );
    })
    .unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        window.click("btn-swatch-hex", cx);
    })
    .unwrap();
    let mut hex_copied = Vec::new();
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        let got = rig.clipboard.take_written();
        if !got.is_empty() {
            hex_copied.extend(got);
        }
        hud.read(cx).preview.is_inline_copied("btn-swatch-hex") && !hex_copied.is_empty()
    })
    .await;
    assert_eq!(rig.shell_host.hide_count(), 0);
    assert_eq!(hex_copied, vec!["#34C759"]);

    // 4. Move down to item 3 (Link) -> Link site card renders clean-copy button + decoded CJK param.
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| {
            v.dispatch_intent(PresenterAction::MoveFocusDown, window, cx);
        });
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
        window.try_find("hud-preview-link-stage").is_some()
            && window.try_find("btn-preview-link-clean").is_some()
            && window.try_find("preview-link-param-0").is_some()
            && window.try_find("hud-preview-body").is_none()
    })
    .await;
    cx.update_window(window.into(), |_, window, cx| {
        window.click("preview-link-param-0", cx);
    })
    .unwrap();
    let mut param_copied = Vec::new();
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        let got = rig.clipboard.take_written();
        if !got.is_empty() {
            param_copied.extend(got);
        }
        hud.read(cx).preview.is_inline_copied("link-param-0") && !param_copied.is_empty()
    })
    .await;
    assert_eq!(param_copied, vec!["剪贴板"]);

    cx.update_window(window.into(), |_, window, cx| {
        window.click("btn-preview-link-clean", cx);
    })
    .unwrap();
    let mut clean_copied = Vec::new();
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        let got = rig.clipboard.take_written();
        if !got.is_empty() {
            clean_copied.extend(got);
        }
        hud.read(cx).preview.is_inline_copied("link-clean") && !clean_copied.is_empty()
    })
    .await;
    assert_eq!(rig.shell_host.hide_count(), 0);
    assert_eq!(
        clean_copied,
        vec!["https://search.bilibili.com/all?keyword=%E5%89%AA%E8%B4%B4%E6%9D%BF&page=2"]
    );
}

#[gpui_kit::test]
async fn image_preview_v2_shows_metadata_cycles_backdrop_and_renders_single_local_image_file(
    cx: &mut TestAppContext,
) {
    let rig = build_populated_rig_with_visibility(true);
    let local_png = rig.temp_dir.join("local-sample.png");
    std::fs::write(&local_png, REAL_32X32_PNG).unwrap();
    let raw_png = rig.temp_dir.join("clip-raw.png");
    let thumb_png = rig.temp_dir.join("clip-thumb.png");
    std::fs::write(&raw_png, REAL_32X32_PNG).unwrap();
    std::fs::write(&thumb_png, REAL_32X32_PNG).unwrap();
    let fixed_now = 1_775_100_000;

    ensure_tokio_reactor().block_on(async {
        let mut file_item = ClipboardItem::new_text(
            local_png.to_string_lossy().to_string(),
            WindowMetadata {
                source_app: "Explorer".into(),
                window_title: "Pictures".into(),
                source_url: None,
                is_self: false,
            },
        );
        file_item.type_ = "file".to_string();
        file_item.created_at = fixed_now + 10;
        file_item.updated_at = fixed_now + 10;
        rig.manager.insert_item(&file_item).await.unwrap();

        let mut img_item = ClipboardItem::new_image(
            raw_png.to_string_lossy().to_string(),
            thumb_png.to_string_lossy().to_string(),
            WindowMetadata {
                source_app: "Snip".into(),
                window_title: "Capture".into(),
                source_url: None,
                is_self: false,
            },
        );
        img_item.created_at = fixed_now + 20;
        img_item.updated_at = fixed_now + 20;
        rig.manager.insert_item(&img_item).await.unwrap();

        rig.presenter
            .dispatch(PresenterAction::RefreshFromCore)
            .await
            .unwrap();
        rig.presenter
            .dispatch(PresenterAction::FocusIndex(0))
            .await
            .unwrap();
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

    // 1. Clipboard image shows metadata capsule and supports 3-state backdrop toggle.
    cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
        window.try_find("hud-preview-image-box").is_some()
            && window.try_find("hud-preview-image-meta").is_some()
            && window.try_find("btn-preview-img-backdrop").is_some()
    })
    .await;
    assert_eq!(hud.read_with(cx, |v, _| v.preview.image_backdrop), ImageBackdropMode::Auto);
    cx.update_window(window.into(), |_, window, cx| {
        window.click("btn-preview-img-backdrop", cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        hud.read(cx).preview.image_backdrop == ImageBackdropMode::Checkerboard
    })
    .await;
    cx.update_window(window.into(), |_, window, cx| {
        window.click("btn-preview-img-backdrop", cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |_, cx| {
        hud.read(cx).preview.image_backdrop == ImageBackdropMode::Dark
    })
    .await;

    // 2. Single local image file renders file row + interactive image canvas + metadata pill.
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| {
            v.dispatch_intent(PresenterAction::MoveFocusDown, window, cx);
        });
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
        window.try_find("hud-preview-file-stage").is_some()
            && window.try_find("hud-preview-file-image-box").is_some()
            && window.try_find("hud-preview-image-meta").is_some()
    })
    .await;
}
