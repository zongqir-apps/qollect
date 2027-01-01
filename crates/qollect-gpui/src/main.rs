#![forbid(unsafe_code)]
#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

extern crate gpui_kit as gpui;

// Windows uses the native OS heap (`std::alloc::System`) to avoid mimalloc's arena commit
// charge overhead; keep mimalloc on non-Windows targets.
#[cfg(not(target_os = "windows"))]
#[global_allocator]
static GLOBAL: qollect_host::MiMalloc = qollect_host::MiMalloc;

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::prelude::*;
use gpui_kit::{
    Bounds, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, px, size,
};
use qollect_gpui::{
    BootstrappedRuntime, HudShellHost, NativeShellHost, NativeSystemIntegrationPort,
    QollectHudView, SettingsRuntimeHandles, TrayDaemonHandle, TrayMenuSnapshot,
    attach_resident_daemon_coordinator, clamp_window_size_to_work_area, register_hud_keybindings,
    resolve_default_app_data_dir, resolve_hud_window_size_scaled, resolve_startup_hotkey,
};

fn main() {
    let data_dir = resolve_default_app_data_dir();
    let instance_key = data_dir.to_string_lossy().to_string();
    let _single_instance_guard = match qollect_host::acquire_single_instance(&instance_key) {
        Some(guard) => guard,
        None => {
            let _ = qollect_host::wake_existing_instance(&instance_key);
            eprintln!(
                "[qollect-gpui] Another instance is already running for {} (wakeup sent)",
                data_dir.display()
            );
            return;
        }
    };

    let runtime = BootstrappedRuntime::start(Some(data_dir)).unwrap_or_else(|err| {
        eprintln!("[qollect-gpui] Fatal startup failure: {err}");
        std::process::exit(1);
    });

    let initial_visible = !runtime.start_minimized;
    let presenter = Arc::clone(runtime.presenter());
    let startup_cfg = runtime.startup_config().clone();

    let shortcut_override = std::env::var("QOLLECT_TOGGLE_SHORTCUT")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let (hk_enabled, hk_spec) = match shortcut_override.as_deref() {
        Some(spec) => (true, spec),
        None => (
            startup_cfg.toggle_window_shortcut_enabled,
            startup_cfg.toggle_window_shortcut.as_str(),
        ),
    };
    let startup_hotkey = resolve_startup_hotkey(hk_enabled, hk_spec);
    let hotkey_label = startup_hotkey.as_ref().map(|hk| hk.display_label.clone());

    let initial_snap = presenter.snapshot();
    let tray_daemon = TrayDaemonHandle::spawn_with_instance_key(
        startup_hotkey,
        TrayMenuSnapshot {
            language: initial_snap.language.clone(),
            hotkey_label: hotkey_label.clone(),
            is_hud_visible: initial_visible,
            is_paused: presenter.is_paused(),
            today_count: initial_snap.today_count,
            has_update: false,
            just_copied: false,
        },
        Some(&instance_key),
    );

    presenter.set_system_port(Arc::new(NativeSystemIntegrationPort::new(Some(
        tray_daemon.clone(),
    ))));
    if !initial_visible {
        presenter.arm_idle_memory_trim();
    }

    let native_host = NativeShellHost::new(Arc::clone(&presenter), initial_visible);
    let settings_handles = SettingsRuntimeHandles::new(Arc::clone(&presenter));
    settings_handles.enable_auto_update_check();

    // Register PuHuiTi 3 into Windows' per-user OS font table BEFORE DirectWrite initializes
    // so DirectWrite maps the font file zero-copy from disk instead of heap-copying 14 MB.
    qollect_gpui::theme::pre_register_os_fonts();

    let initial_theme_mode = startup_cfg.theme_mode.clone();

    gpui_kit::application()
        .with_assets(qollect_gpui::QollectAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            qollect_gpui::theme::register_bundled_fonts(cx);
            qollect_gpui::theme::apply_theme_mode(&initial_theme_mode, None, cx);
            register_hud_keybindings(cx);

            let ui_prefs = presenter.load_ui_prefs();
            let initial_scale_pct = qollect_gpui::theme::apply_ui_scale(
                ui_prefs.ui_scale_pct.unwrap_or(qollect_presenter::DEFAULT_UI_SCALE_PCT),
                cx,
            );
            let initial_scale = qollect_gpui::theme::ui_scale_factor(initial_scale_pct);
            let (win_w, win_h) = resolve_hud_window_size_scaled(
                ui_prefs.normal_width,
                ui_prefs.normal_height,
                initial_scale,
            );
            let (win_w, win_h) = cx.primary_display().map_or((win_w, win_h), |disp| {
                let db = disp.visible_bounds();
                clamp_window_size_to_work_area(
                    win_w,
                    win_h,
                    f32::from(db.size.width),
                    f32::from(db.size.height),
                    270.0,
                    342.0,
                    24.0,
                )
            });
            let pad = if cfg!(target_os = "windows") { qollect_host::HUD_SHADOW_PAD_DIP } else { 0.0 };
            let bounds = Bounds::centered(None, size(px(win_w + pad * 2.0), px(win_h + pad * 2.0)), cx);

            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(270. + pad * 2.0), px(342. + pad * 2.0))),
                titlebar: None,
                window_background: WindowBackgroundAppearance::Transparent,
                kind: if cfg!(target_os = "windows") { WindowKind::PopUp } else { WindowKind::Normal },
                focus: initial_visible,
                show: initial_visible,
                is_movable: true,
                is_resizable: !cfg!(target_os = "windows"),
                is_minimizable: false,
                app_id: Some(qollect_gpui::APP_IDENTIFIER.to_string()),
                ..WindowOptions::default()
            };

            let presenter_for_win = Arc::clone(&presenter);
            let native_for_win = Arc::clone(&native_host);
            let host_dyn: Arc<dyn HudShellHost> = native_host.clone();
            let tray_for_win = tray_daemon.clone();
            let settings_for_win = settings_handles.clone();
            let hk_label_for_win = hotkey_label.clone();

            gpui_kit::open_window(options, cx, move |window, cx| {
                settings_for_win.bind_hud_window(window.window_handle());
                if initial_visible {
                    settings_for_win.trigger_deferred_update_check_once(cx);
                }
                let hud = cx.new(|cx| {
                    let mut view = QollectHudView::new(
                        presenter_for_win,
                        Arc::clone(&host_dyn),
                        window,
                        cx,
                    );
                    view.set_settings_handles(settings_for_win.clone());
                    view
                });
                attach_resident_daemon_coordinator(
                    window,
                    hud.clone(),
                    host_dyn,
                    Some(native_for_win),
                    hk_label_for_win,
                    tray_for_win,
                    Some(settings_for_win),
                    Rc::new(|_window, cx| cx.quit()),
                    cx,
                );
                hud
            })
            .detach_and_log_err(cx);
        });
}
