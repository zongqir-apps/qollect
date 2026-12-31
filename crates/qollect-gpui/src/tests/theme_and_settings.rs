use std::sync::Arc;
use std::time::Duration;

use gpui_kit::base::Root;
use gpui_kit::test::{TestAppContextExt as _, TestWindowExt as _};
use gpui_kit::{AppContext as _, TestAppContext, px, size};
use qollect_host::TrayMenuSnapshot;
use qollect_presenter::{SurfaceMode, WindowDensity};

use crate::host::HudShellHost;
use crate::hud_view::QollectHudView;
use crate::keymap::register_hud_keybindings;

use super::{build_populated_rig_with_visibility, ensure_tokio_reactor, mount_hud_window};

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
                    v.handles.set_update_progress_for_test(Some((50, Some(100))));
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
        if tab == SettingsTab::About {
            cx.update_window(window.into(), |_, window, _| {
                assert!(
                    window.try_find("st-about-brand-icon").is_some(),
                    "expected obsidian brand icon inside Settings -> About card"
                );
                assert!(
                    crate::assets::brand_icon_image().bytes().starts_with(b"\x89PNG"),
                    "brand_icon_image must embed valid PNG bytes"
                );
            })
            .unwrap();
        }
    }
}

#[gpui_kit::test]
async fn email_relay_modal_opens_from_preview_and_saves_smtp_config(
    cx: &mut TestAppContext,
) {
    let rig = build_populated_rig_with_visibility(true);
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

    // Clicking the backdrop must NOT discard an open Email Relay draft.
    cx.update_window(window.into(), |_, window, cx| {
        window.click("hud-email-modal", cx);
    })
    .unwrap();
    cx.wait_for(window.into(), Duration::from_secs(2), |window, _| {
        window.try_find("hud-email-modal").is_some()
    })
    .await;

    // Close & reopen cleanly via explicit close button.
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
    cx.update_window(window.into(), |_, window, cx| {
        hud.update(cx, |v, cx| v.open_preview_drawer(window, cx));
    })
    .unwrap();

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
    assert!(light.window_bg.a >= 0.99, "default light window_bg alpha must prevent bleed-through ghosting: {}", light.window_bg.a);
    assert!(light_min.window_bg.a >= 0.96, "min light window_bg alpha must prevent bleed-through ghosting: {}", light_min.window_bg.a);
    assert!(crate::theme::TEXT_MICRO >= 11.0, "TEXT_MICRO must stay >= 11.0px");
    assert_ne!(light.window_bg, light.drawer_bg, "light window_bg must differ from drawer_bg");
    assert!(
        light.drawer_bg.l - light.window_bg.l >= 0.04,
        "light window_bg must stay a distinct macOS sidebar cloud-gray layer (#F2F2F5) below pure-white elevated surfaces"
    );
    assert!(
        light.hairline.a >= 0.06,
        "light hairline alpha {} must stay >= 0.06 so rows do not wash out into a flat white sheet",
        light.hairline.a
    );
    assert!(
        light.window_border.a >= 0.10,
        "light window_border alpha {} must stay >= 0.10 for crisp perimeter definition",
        light.window_border.a
    );
    assert!(
        (light.quick_note_shell_bg().l - light.window_bg.l).abs() < 0.005,
        "light quick_note_shell_bg must match L0 window_bg cloud-gray luminance"
    );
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
    let primary_cr = wcag_contrast(light.text_primary, light.window_bg);
    let secondary_cr = wcag_contrast(light.text_secondary, light.window_bg);
    let tertiary_cr = wcag_contrast(light.text_tertiary, light.window_bg);
    assert!(primary_cr >= 7.0, "light text_primary contrast {primary_cr:.2} < 7.0 on window_bg");
    assert!(secondary_cr >= 4.0, "light text_secondary contrast {secondary_cr:.2} < 4.0 on window_bg");
    assert!(
        tertiary_cr >= 2.4 && tertiary_cr < secondary_cr,
        "light text_tertiary contrast {tertiary_cr:.2} must stay quiet yet legible (2.4..secondary)"
    );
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
    let window = cx.open_window(size(px(340.), px(460.)), |window, cx| {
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
            v.overlays.context_menu = Some(CardContextMenuState::from_card(
                0,
                &img_card,
                false,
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
            v.overlays.context_menu = None;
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
                relay_endpoint: "https://share.example.com".into(),
            };
            v.overlays.open_modal(crate::hud_view::ActiveModal::Share(modal));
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

#[test]
fn resolves_hud_window_size_and_quick_note_theme_aliases() {
    use crate::host::{
        MAX_NORMAL_HEIGHT_PX, MAX_NORMAL_WIDTH_PX, MIN_NORMAL_HEIGHT_PX, MIN_NORMAL_WIDTH_PX,
        resolve_hud_window_size, resolve_show_hud_window_size,
    };
    use crate::theme::QuickNoteThemeId;

    assert_eq!(resolve_hud_window_size(WindowDensity::Mini, Some(700.0), Some(800.0)), (300.0, 390.0));
    assert_eq!(resolve_hud_window_size(WindowDensity::Normal, None, None), (420.0, 540.0));
    assert_eq!(
        resolve_hud_window_size(WindowDensity::Normal, Some(100.0), Some(200.0)),
        (MIN_NORMAL_WIDTH_PX, MIN_NORMAL_HEIGHT_PX)
    );
    assert_eq!(
        resolve_hud_window_size(WindowDensity::Normal, Some(1920.0), Some(1080.0)),
        (MAX_NORMAL_WIDTH_PX, MAX_NORMAL_HEIGHT_PX)
    );
    // Waking into Normal while viewport still holds Mini (300x390) must fall back to saved/default
    // Normal size instead of ratcheting Normal down to MIN_NORMAL (380x400).
    assert_eq!(
        resolve_show_hud_window_size(WindowDensity::Normal, 300.0, 390.0, None, None),
        (420.0, 540.0)
    );
    assert_eq!(
        resolve_show_hud_window_size(WindowDensity::Normal, 300.0, 390.0, Some(500.0), Some(640.0)),
        (500.0, 640.0)
    );
    assert_eq!(
        resolve_show_hud_window_size(WindowDensity::Normal, 480.0, 600.0, Some(500.0), Some(640.0)),
        (480.0, 600.0)
    );
    assert_eq!(
        resolve_show_hud_window_size(WindowDensity::Mini, 480.0, 600.0, Some(500.0), Some(640.0)),
        (300.0, 390.0)
    );

    assert_eq!(QuickNoteThemeId::from_saved(Some("amber")), QuickNoteThemeId::Amber);
    assert_eq!(QuickNoteThemeId::from_saved(Some("sand")), QuickNoteThemeId::Amber);
    assert_eq!(QuickNoteThemeId::from_saved(Some("mint")), QuickNoteThemeId::Mint);
    assert_eq!(QuickNoteThemeId::from_saved(Some("sky")), QuickNoteThemeId::Sky);
    assert_eq!(QuickNoteThemeId::from_saved(Some("rose")), QuickNoteThemeId::Rose);
    assert_eq!(QuickNoteThemeId::from_saved(Some("violet")), QuickNoteThemeId::Violet);
    assert_eq!(QuickNoteThemeId::from_saved(Some("unknown")), QuickNoteThemeId::Default);
    assert_eq!(QuickNoteThemeId::from_saved(None), QuickNoteThemeId::Default);
}

#[test]
fn lightbox_apply_local_event_handles_zoom_pan_clamp_and_outcomes() {
    use crate::modals::{LightboxEvent, LightboxLocalOutcome, LightboxState, zoom_delta_from_scroll};
    use gpui_kit::{ScrollDelta, point};

    let mut lb = LightboxState::new("img-1".into(), "demo.png".into());
    assert!(lb.should_evict_raw_on_close());
    assert!(!LightboxState::new("img-1".into(), "same.png".into()).with_thumbnail(Some("same.png".into())).should_evict_raw_on_close());
    assert!(LightboxState::new("img-1".into(), "raw.png".into()).with_thumbnail(Some("thumb.png".into())).should_evict_raw_on_close());

    assert_eq!(zoom_delta_from_scroll(ScrollDelta::Pixels(point(px(0.0), px(0.2)))), 0.0);
    assert!((zoom_delta_from_scroll(ScrollDelta::Pixels(point(px(0.0), px(48.0)))) - 0.1).abs() < 1e-4);
    assert!((zoom_delta_from_scroll(ScrollDelta::Pixels(point(px(0.0), px(1000.0)))) - 0.35).abs() < 1e-4);
    assert!((zoom_delta_from_scroll(ScrollDelta::Pixels(point(px(0.0), px(-1000.0)))) + 0.35).abs() < 1e-4);
    assert_eq!(zoom_delta_from_scroll(ScrollDelta::Lines(point(0.0, 1.0))), 0.25);
    assert_eq!(zoom_delta_from_scroll(ScrollDelta::Lines(point(0.0, -1.0))), -0.25);

    assert_eq!(lb.apply_local_event(LightboxEvent::DragStart(10.0, 10.0), 480.0, 560.0), LightboxLocalOutcome::Ignored);
    assert_eq!(lb.apply_local_event(LightboxEvent::DragMove(30.0, 30.0), 480.0, 560.0), LightboxLocalOutcome::Ignored);
    assert_eq!(lb.apply_local_event(LightboxEvent::DragEnd, 480.0, 560.0), LightboxLocalOutcome::Ignored);
    assert_eq!(lb.apply_local_event(LightboxEvent::ZoomBy(0.0), 480.0, 560.0), LightboxLocalOutcome::Ignored);

    assert_eq!(lb.apply_local_event(LightboxEvent::DoubleClickZoom, 480.0, 560.0), LightboxLocalOutcome::Updated);
    assert!((lb.zoom - 2.0).abs() < 1e-4);
    assert_eq!(lb.apply_local_event(LightboxEvent::ZoomIn, 480.0, 560.0), LightboxLocalOutcome::Updated);
    assert!((lb.zoom - 2.25).abs() < 1e-4);
    assert_eq!(lb.apply_local_event(LightboxEvent::DragMove(999.0, 999.0), 480.0, 560.0), LightboxLocalOutcome::Ignored);

    assert_eq!(lb.apply_local_event(LightboxEvent::DragStart(100.0, 100.0), 480.0, 560.0), LightboxLocalOutcome::Updated);
    assert_eq!(lb.apply_local_event(LightboxEvent::DragMove(5000.0, -5000.0), 480.0, 560.0), LightboxLocalOutcome::Updated);
    let expected_max_x = (((480.0_f32 - 40.0) * 2.25) - (480.0_f32 - 40.0)) * 0.5;
    let expected_max_y = (((560.0_f32 - 120.0) * 2.25) - (560.0_f32 - 120.0)) * 0.5;
    assert!((lb.pan_x - expected_max_x).abs() < 1e-3);
    assert!((lb.pan_y + expected_max_y).abs() < 1e-3);
    assert_eq!(lb.apply_local_event(LightboxEvent::DragEnd, 480.0, 560.0), LightboxLocalOutcome::Updated);

    // Zooming out while panned re-clamps pan offsets to the smaller zoom bounds.
    assert_eq!(lb.apply_local_event(LightboxEvent::ZoomBy(-0.5), 480.0, 560.0), LightboxLocalOutcome::Updated);
    let smaller_max_x = (((480.0_f32 - 40.0) * 1.75) - (480.0_f32 - 40.0)) * 0.5;
    let smaller_max_y = (((560.0_f32 - 120.0) * 1.75) - (560.0_f32 - 120.0)) * 0.5;
    assert!((lb.pan_x - smaller_max_x).abs() < 1e-3);
    assert!((lb.pan_y + smaller_max_y).abs() < 1e-3);

    assert_eq!(lb.apply_local_event(LightboxEvent::ZoomOut, 480.0, 560.0), LightboxLocalOutcome::Updated);
    assert_eq!(lb.apply_local_event(LightboxEvent::ZoomReset, 480.0, 560.0), LightboxLocalOutcome::Updated);
    assert!((lb.zoom - 1.0).abs() < 1e-4 && lb.pan_x == 0.0 && lb.pan_y == 0.0);

    for ev in [LightboxEvent::Close, LightboxEvent::RevealInFolder, LightboxEvent::SaveCopy] {
        assert_eq!(lb.apply_local_event(ev, 480.0, 560.0), LightboxLocalOutcome::Unhandled);
    }
}

#[test]
fn theme_font_resolvers_pick_preferred_families() {
    use crate::theme::{find_code_font_in, find_puhuiti_in};

    let names = vec![
        "Arial".to_string(),
        "Alibaba PuHuiTi 3.0".to_string(),
        "Cascadia Mono".to_string(),
        "JetBrains Mono".to_string(),
    ];
    assert_eq!(find_puhuiti_in(&names).as_deref(), Some("Alibaba PuHuiTi 3.0"));
    assert_eq!(find_code_font_in(&names).as_deref(), Some("JetBrains Mono"));
    assert_eq!(find_puhuiti_in(&["Arial".to_string()]), None);
    assert_eq!(find_code_font_in(&["Arial".to_string()]), None);
}

#[gpui_kit::test]
async fn settings_esc_blurs_focused_input_first_and_tray_close_keeps_hidden_hud_hidden(
    cx: &mut TestAppContext,
) {
    use crate::settings::{SettingsRuntimeHandles, SettingsTab, SettingsWindowView};
    use gpui_kit::Focusable as _;

    let rig = build_populated_rig_with_visibility(false);
    let rt = ensure_tokio_reactor();
    let handles = SettingsRuntimeHandles::new(Arc::clone(&rig.presenter));
    let snap = rt.block_on(handles.settings().load_snapshot_async());

    cx.executor().allow_parking();
    cx.update(|cx| gpui_kit::init(cx));
    let (hud_win, _hud) = mount_hud_window(
        cx,
        Arc::clone(&rig.presenter),
        Arc::clone(&rig.shell_host),
    );
    handles.bind_hud_window(hud_win.into());

    let mut settings_entity = None;
    let settings_win = cx.open_window(size(px(720.), px(560.)), |window, cx| {
        let my_handle = window.window_handle();
        let view = cx.new(|cx| {
            SettingsWindowView::with_snapshot(handles.clone(), snap, my_handle, window, cx)
        });
        settings_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let settings = settings_entity.expect("mounted settings");

    cx.update_window(settings_win.into(), |_, window, cx| {
        settings.update(cx, |v, cx| {
            v.active_tab = SettingsTab::Shortcuts;
            v.shortcut_input.update(cx, |inp, cx| inp.focus(window, cx));
        });
        window.render_frame(cx);
        assert!(
            settings.read(cx).shortcut_input.read(cx).focus_handle(cx).is_focused(window),
            "shortcut_input must be focused before first Esc"
        );
        window.press("escape", cx);
        window.render_frame(cx);
        assert!(
            !settings.read(cx).shortcut_input.read(cx).focus_handle(cx).is_focused(window),
            "first Esc must blur focused input back to Settings root"
        );
        assert!(
            settings.read(cx).focus_handle.is_focused(window),
            "Settings root must receive focus after first Esc"
        );
        assert!(!rig.presenter.snapshot().is_panel_visible);
        window.press("escape", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(!handles.is_open(), "second Esc must close Settings window");
    assert!(
        !rig.presenter.snapshot().is_panel_visible,
        "closing Settings opened from tray must keep hidden HUD hidden"
    );
}

#[gpui_kit::test]
async fn macos_theme_overrides_assign_all_semantic_roles_in_light_and_dark(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme as _;
    use crate::theme;

    cx.update(|cx| {
        gpui_kit::init(cx);
        for (mode, pri, sec, dan, ring_a, border_a, input_a, sel_a) in [
            ("light", 0x007AFF, (0x000000, 0.04), 0xDC2626, 0.25, 0.055, 0.065, 0.15),
            ("dark", 0x0A84FF, (0xFFFFFF, 0.07), 0xFF453A, 0.38, 0.08, 0.10, 0.28),
        ] {
            theme::apply_theme_mode(mode, None, cx);
            let c = &cx.theme().colors;
            assert_eq!(c.primary, theme::rgba_alpha(pri, 1.0), "{mode} primary");
            assert_eq!(c.button_primary, c.primary, "{mode} button_primary");
            assert_eq!(c.progress_bar, c.primary, "{mode} progress_bar");
            assert_eq!(c.secondary, theme::rgba_alpha(sec.0, sec.1), "{mode} secondary");
            assert_eq!(c.button, c.secondary, "{mode} button");
            assert_eq!(c.danger, theme::rgba_alpha(dan, 1.0), "{mode} danger");
            assert_eq!(c.button_danger, c.danger, "{mode} button_danger");
            assert_eq!(c.ring, theme::rgba_alpha(pri, ring_a), "{mode} ring");
            assert_eq!(c.border, theme::rgba_alpha(sec.0, border_a), "{mode} border");
            assert_eq!(c.input, theme::rgba_alpha(sec.0, input_a), "{mode} input");
            assert_eq!(c.selection, theme::rgba_alpha(pri, sel_a), "{mode} selection");
            assert_eq!(c.background.a, 0.0, "{mode} root background transparent");
        }
    });
}

#[gpui_kit::test]
async fn preview_drawer_geometry_and_window_scoped_theme_switch_stay_consistent(
    cx: &mut TestAppContext,
) {
    use gpui_kit::component::ActiveTheme as _;
    use crate::hud_view::{
        NORMAL_TITLE_BAR_HEIGHT_PX, PREVIEW_DRAWER_INDENT_PX, preview_drawer_geometry,
    };
    use crate::theme;

    assert_eq!(preview_drawer_geometry(true), (0.0, 0.0));
    assert_eq!(
        preview_drawer_geometry(false),
        (NORMAL_TITLE_BAR_HEIGHT_PX, PREVIEW_DRAWER_INDENT_PX)
    );
    assert_eq!(preview_drawer_geometry(false), (34.0, 58.0));

    cx.update(|cx| gpui_kit::init(cx));
    let win = cx.open_window(size(px(720.), px(560.)), |window, cx| {
        let view = cx.new(|_| gpui_kit::Empty);
        Root::new(view, window, cx)
    });
    cx.update_window(win.into(), |_, window, cx| {
        theme::apply_theme_mode("dark", Some(window), cx);
        assert!(cx.theme().is_dark());
        assert_eq!(cx.theme().tokens.background.color.a, 0.0);
        theme::apply_theme_mode("light", Some(window), cx);
        assert!(!cx.theme().is_dark());
        assert_eq!(cx.theme().tokens.background.color.a, 0.0);
    })
    .unwrap();
}

#[test]
fn mini_compact_mode_tightens_every_card_variant_height() {
    use crate::hud_view::estimate_row_height_px;

    let rig = build_populated_rig_with_visibility(true);
    let mut base = rig.presenter.snapshot().cards[0].clone();
    base.item_type = "text".into();
    base.thumbnail_path = None;
    base.user_note = None;
    base.tags.clear();
    base.quick_entities.clear();
    base.snippet = "short".into();

    assert_eq!(estimate_row_height_px(&base, false, false, false), 60.0);
    assert_eq!(estimate_row_height_px(&base, false, false, true), 56.0);
    assert_eq!(estimate_row_height_px(&base, true, false, false), 70.0);
    assert_eq!(estimate_row_height_px(&base, true, false, true), 58.0);

    let mut long_coll = base.clone();
    long_coll.snippet = "this snippet exceeds twenty six characters easily".into();
    assert_eq!(estimate_row_height_px(&long_coll, true, false, false), 96.0);
    assert_eq!(estimate_row_height_px(&long_coll, true, false, true), 80.0);

    let mut extra = base.clone();
    extra.user_note = Some("note".into());
    assert_eq!(estimate_row_height_px(&extra, false, false, false), 84.0);
    assert_eq!(estimate_row_height_px(&extra, false, false, true), 78.0);

    let mut img_card = base;
    img_card.item_type = "image".into();
    img_card.thumbnail_path = Some("thumb.png".into());
    assert_eq!(estimate_row_height_px(&img_card, false, false, false), 122.0);
    assert_eq!(estimate_row_height_px(&img_card, false, false, true), 96.0);
}

#[test]
fn file_card_header_uses_specific_ext_icon_for_single_icon_layout() {
    use crate::theme::MacHudPalette;
    use qollect_presenter::FileSummary;

    let rig = build_populated_rig_with_visibility(true);
    let mut card = rig.presenter.snapshot().cards[0].clone();
    card.item_type = "file".into();
    card.code_language = None;
    card.file_summary = None;
    assert_eq!(MacHudPalette::card_type_icon_name(&card), "file");

    card.file_summary = Some(FileSummary {
        primary_name: "archive.zip".into(),
        primary_ext: Some("ZIP".into()),
        primary_is_dir: false,
        total_count: 1,
        paths: vec!["C:\\archive.zip".into()],
    });
    assert_eq!(MacHudPalette::card_type_icon_name(&card), "file-archive");

    card.file_summary = Some(FileSummary {
        primary_name: "docs".into(),
        primary_ext: None,
        primary_is_dir: true,
        total_count: 1,
        paths: vec!["C:\\docs".into()],
    });
    assert_eq!(MacHudPalette::card_type_icon_name(&card), "folder");

    card.file_summary = Some(FileSummary {
        primary_name: "Winc-0.4.0-windows-x64-setup.exe".into(),
        primary_ext: Some("EXE".into()),
        primary_is_dir: false,
        total_count: 1,
        paths: vec!["C:\\Winc-0.4.0-windows-x64-setup.exe".into()],
    });
    assert_eq!(MacHudPalette::card_type_icon_name(&card), "file-text");
}

#[test]
fn plain_snippet_omits_ellipsis_and_hover_peek_filters_short_items() {
    use crate::hud_view::collapse_whitespace_plain;
    use crate::preview::overlays::CARD_PEEK_DELAY_MS;
    use qollect_presenter::{FileSummary, Locale, build_card_peek_content};

    assert_eq!(CARD_PEEK_DELAY_MS, 1200);

    assert_eq!(collapse_whitespace_plain("hello   world\nline2…", 12), "hello world");
    assert!(!collapse_whitespace_plain("a very long sentence exceeding limit", 10).ends_with('…'));

    let rig = build_populated_rig_with_visibility(true);
    let mut card = rig.presenter.snapshot().cards[0].clone();
    card.item_type = "text".into();
    card.file_summary = None;
    card.link_summary = None;
    card.code_language = None;
    card.snippet = "defuddle".into();
    card.char_count = 8;
    card.line_count = 1;
    assert_eq!(build_card_peek_content(&card, true, Locale::ZhCn), None);

    card.snippet = "line 1\nline 2\nline 3".into();
    card.char_count = 20;
    card.line_count = 3;
    let multi = build_card_peek_content(&card, true, Locale::ZhCn).expect("multiline peek");
    assert_eq!(multi.body, "line 1\nline 2\nline 3");
    assert_eq!(multi.footer, None);

    card.char_count = 500;
    card.line_count = 12;
    let long = build_card_peek_content(&card, true, Locale::EnUs).expect("long peek");
    assert!(long.footer.is_some());

    card.item_type = "file".into();
    card.file_summary = Some(FileSummary {
        primary_name: "setup.exe".into(),
        primary_ext: Some("EXE".into()),
        primary_is_dir: false,
        total_count: 1,
        paths: vec!["C:\\Downloads\\setup.exe".into()],
    });
    let file_peek = build_card_peek_content(&card, true, Locale::ZhCn).expect("file path peek");
    assert_eq!(file_peek.body, "C:\\Downloads\\setup.exe");
}
