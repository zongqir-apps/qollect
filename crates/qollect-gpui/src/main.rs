#![forbid(unsafe_code)]
#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

extern crate gpui_kit as gpui;

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::prelude::*;
use gpui_kit::{
    Bounds, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, px, size,
};
use qollect_gpui::{
    BootstrappedRuntime, HudShellHost, NativeShellHost, QollectHudView, TrayDaemonHandle,
    TrayMenuSnapshot, attach_resident_daemon_coordinator, register_hud_keybindings,
    resolve_startup_hotkey, window_size_for_density,
};
use qollect_presenter::WindowDensity;

fn main() {
    let runtime = BootstrappedRuntime::start(None).unwrap_or_else(|err| {
        eprintln!("[qollect-gpui] Fatal startup failure: {err}");
        std::process::exit(1);
    });

    let initial_visible = !runtime.start_minimized;
    let presenter = Arc::clone(&runtime.presenter);
    let manager = Arc::clone(&runtime.manager);
    let app_lock = Arc::clone(&runtime.app_lock);
    let general_cfg = runtime.general_config.clone();

    let shortcut_override = std::env::var("QOLLECT_TOGGLE_SHORTCUT")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let (hk_enabled, hk_spec) = match shortcut_override.as_deref() {
        Some(spec) => (true, spec),
        None => (
            general_cfg.toggle_window_shortcut_enabled,
            general_cfg.toggle_window_shortcut.as_str(),
        ),
    };
    let startup_hotkey = resolve_startup_hotkey(hk_enabled, hk_spec);
    let hotkey_label = startup_hotkey.as_ref().map(|hk| hk.display_label.clone());
    let can_lock = general_cfg
        .lock_password_hash
        .as_deref()
        .is_some_and(|h| !h.trim().is_empty());

    let initial_snap = presenter.snapshot();
    let tray_daemon = TrayDaemonHandle::spawn(
        startup_hotkey,
        TrayMenuSnapshot {
            language: initial_snap.language.clone(),
            hotkey_label: hotkey_label.clone(),
            is_hud_visible: initial_visible,
            is_paused: manager.is_paused(),
            is_mini_density: initial_snap.density == WindowDensity::Mini,
            can_lock,
        },
    );

    let native_host = NativeShellHost::new(Arc::clone(&manager), initial_visible);

    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            qollect_gpui::theme::register_bundled_fonts(cx);
            qollect_gpui::theme::apply_macos_theme_overrides(cx);
            register_hud_keybindings(cx);

            let initial_density = presenter.snapshot().density;
            let (win_w, win_h) = window_size_for_density(initial_density);
            let bounds = Bounds::centered(None, size(px(win_w), px(win_h)), cx);

            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: None,
                window_background: WindowBackgroundAppearance::MicaBackdrop,
                kind: WindowKind::PopUp,
                focus: initial_visible,
                show: initial_visible,
                is_movable: true,
                is_minimizable: false,
                app_id: Some(qollect_gpui::APP_IDENTIFIER.to_string()),
                ..WindowOptions::default()
            };

            let presenter_for_win = Arc::clone(&presenter);
            let native_for_win = Arc::clone(&native_host);
            let host_dyn: Arc<dyn HudShellHost> = native_host.clone();
            let manager_for_win = Arc::clone(&manager);
            let lock_for_win = Arc::clone(&app_lock);
            let tray_for_win = tray_daemon.clone();
            let hk_label_for_win = hotkey_label.clone();

            gpui_kit::open_window(options, cx, move |window, cx| {
                let hud = cx.new(|cx| {
                    QollectHudView::new(
                        presenter_for_win,
                        Arc::clone(&host_dyn),
                        window,
                        cx,
                    )
                });
                attach_resident_daemon_coordinator(
                    window,
                    hud.clone(),
                    host_dyn,
                    Some(native_for_win),
                    manager_for_win,
                    lock_for_win,
                    can_lock,
                    hk_label_for_win,
                    tray_for_win,
                    Rc::new(|_window, cx| cx.quit()),
                    cx,
                );
                hud
            })
            .detach_and_log_err(cx);
        });
}
