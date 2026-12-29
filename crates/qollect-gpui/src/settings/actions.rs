//! Action handlers (async saves, connectivity tests, hotkey rebind, backup, updates)
//! extracted from `settings/mod.rs` to keep every file well under the LOC budget.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui_kit::{Context, SharedString, Window};
use parking_lot::Mutex;
use qollect_host::{DEFAULT_TOGGLE_SHORTCUT, resolve_startup_hotkey, set_win32_autostart};
use qollect_presenter::{
    AiSaveRequest, CollectorSaveRequest, MASKED_EMAIL_PASSWORD, UpdateCheckResult,
    UpdateDownloadProgress, i18n::settings as st_i18n, settings_text,
};

use super::{AUTOSTART_REG_NAME, SettingsWindowView};

impl SettingsWindowView {
    pub(super) fn show_toast(&mut self, msg: impl Into<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.push_toast(msg.into(), false, window, cx);
    }

    pub(super) fn show_error_toast(&mut self, msg: impl Into<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.push_toast(msg.into(), true, window, cx);
    }

    fn push_toast(&mut self, msg: String, is_error: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.toast_seq = self.toast_seq.wrapping_add(1);
        let seq = self.toast_seq;
        self.toast = Some((SharedString::from(msg), is_error));
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(2800)).await;
            let _ = this.update(cx, |view, cx| {
                if view.toast_seq == seq {
                    view.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn reset_default_hotkey(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.recording_shortcut = false;
        self.shortcut_input.update(cx, |i, cx| i.set_value(DEFAULT_TOGGLE_SHORTCUT.to_string(), window, cx));
        self.apply_hotkey(window, cx);
    }

    pub(super) fn toggle_shortcut_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.recording_shortcut = !self.recording_shortcut;
        if self.recording_shortcut {
            if let Some(ref daemon) = self.handles.tray_daemon {
                let _ = daemon.rebind_hotkey_sync(None);
            }
            self.focus_handle.focus(window, cx);
            self.show_toast(settings_text(self.locale()).toast_hk_recording, window, cx);
        } else {
            self.restore_current_hotkey();
        }
        cx.notify();
    }

    pub(super) fn restore_current_hotkey(&self) {
        if let Some(ref daemon) = self.handles.tray_daemon {
            let parsed = resolve_startup_hotkey(
                self.general.toggle_window_shortcut_enabled,
                &self.general.toggle_window_shortcut,
            );
            let _ = daemon.rebind_hotkey_sync(parsed);
        }
    }

    pub(super) fn save_general_now(&mut self, toast_msg: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let cfg = self.general.clone();
        let settings = self.handles.settings().clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = settings.save_general_async(cfg).await;
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok(saved) => {
                    view.general = saved;
                    view.show_toast(toast_msg, window, cx);
                }
                Err(e) => {
                    let loc = view.locale();
                    view.show_toast(st_i18n::save_failed(loc, &e.localized(loc)), window, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn toggle_autostart(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = !self.autostart_actual;
        match set_win32_autostart(AUTOSTART_REG_NAME, next, "--minimized") {
            Ok(()) => {
                self.autostart_actual = next;
                self.general.autostart_enabled = next;
                let s = settings_text(self.locale());
                self.save_general_now(if next { s.toast_autostart_on } else { s.toast_autostart_off }, window, cx);
            }
            Err(err) => self.show_toast(err, window, cx),
        }
    }

    pub(super) fn cancel_shortcut_recording(&mut self) {
        if self.recording_shortcut {
            self.recording_shortcut = false;
            self.restore_current_hotkey();
        }
    }

    pub(super) fn apply_hotkey(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let loc = self.locale();
        let s = settings_text(loc);
        let was_recording = self.recording_shortcut;
        self.recording_shortcut = false;
        let raw = self.shortcut_input.read(cx).value().trim().to_ascii_lowercase();
        if raw.is_empty() {
            if was_recording {
                self.restore_current_hotkey();
            }
            self.show_error_toast(s.toast_hk_empty, window, cx);
            return;
        }
        let parsed = resolve_startup_hotkey(self.general.toggle_window_shortcut_enabled, &raw);
        if self.general.toggle_window_shortcut_enabled && parsed.is_none() {
            if was_recording {
                self.restore_current_hotkey();
            }
            self.show_error_toast(st_i18n::unsupported_hotkey(loc, &raw), window, cx);
            return;
        }
        if let Some(daemon) = self.handles.tray_daemon.clone() {
            let fallback = resolve_startup_hotkey(
                self.general.toggle_window_shortcut_enabled,
                &self.general.toggle_window_shortcut,
            );
            cx.spawn_in(window, async move |this, cx| {
                let res = cx
                    .background_executor()
                    .spawn(async move {
                        let r = daemon.rebind_hotkey_sync(parsed);
                        if r.is_err() {
                            let _ = daemon.rebind_hotkey_sync(fallback);
                        }
                        r
                    })
                    .await;
                let _ = this.update_in(cx, |view, window, cx| match res {
                    Ok(()) => {
                        view.general.toggle_window_shortcut = raw;
                        view.save_general_now(settings_text(view.locale()).toast_hk_saved, window, cx);
                    }
                    Err(err) => {
                        view.shortcut_input.update(cx, |i, cx| {
                            i.set_value(view.general.toggle_window_shortcut.clone(), window, cx);
                        });
                        view.show_error_toast(err, window, cx);
                    }
                });
            })
            .detach();
            return;
        }
        self.general.toggle_window_shortcut = raw;
        self.save_general_now(s.toast_hk_saved, window, cx);
    }

    pub(super) fn save_or_test_email(&mut self, test_only: bool, window: &mut Window, cx: &mut Context<Self>) {
        let mut cfg = self.email.clone();
        cfg.smtp_host = self.email_host.read(cx).value().trim().to_string();
        cfg.smtp_port = self.email_port.read(cx).value().trim().parse::<u16>().unwrap_or(465);
        cfg.from_address = self.email_from.read(cx).value().trim().to_string();
        cfg.username = self.email_user.read(cx).value().trim().to_string();
        let raw_pass = self.email_pass.read(cx).value().to_string();
        cfg.password = if raw_pass.trim().is_empty() { MASKED_EMAIL_PASSWORD.to_string() } else { raw_pass };
        cfg.default_recipients = self.email_recips.read(cx).value().split([',', ';', '\u{ff0c}', '\u{ff1b}']).map(str::trim).filter(|s| !s.is_empty()).map(ToString::to_string).collect();
        let settings = self.handles.settings().clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = settings.save_or_test_email_async(cfg, test_only).await;
            let _ = this.update_in(cx, |v, w, cx| match res {
                Ok((saved, msg)) => {
                    if !test_only {
                        let s = settings_text(v.locale());
                        let ph = if !saved.password.is_empty() { s.ph_stored_secret } else { s.ph_email_pass };
                        v.email = saved;
                        v.email_pass.update(cx, |i, cx| { i.set_value("", w, cx); i.set_placeholder(ph, w, cx); });
                    }
                    v.show_toast(msg, w, cx);
                }
                Err(e) => {
                    let loc = v.locale();
                    v.show_error_toast(st_i18n::email_action_failed(loc, &e.localized(loc)), w, cx);
                }
            });
        }).detach();
    }

    pub(super) fn save_or_test_ai(&mut self, test_only: bool, window: &mut Window, cx: &mut Context<Self>) {
        let req = AiSaveRequest {
            enabled: self.ai.enabled,
            provider: self.ai.provider,
            custom_base_url: self.ai_custom_url.read(cx).value().trim().to_string(),
            api_key_input: self.ai_key.read(cx).value().to_string(),
            model_input: self.ai_model.read(cx).value().to_string(),
        };
        let settings = self.handles.settings().clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = settings.save_or_test_ai_async(req, test_only).await;
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok((saved, msg)) => {
                    if !test_only {
                        let s = settings_text(view.locale());
                        let ph = if saved.has_api_key { s.ph_stored_secret } else { "API Key" };
                        view.ai = saved;
                        view.ai_key.update(cx, |i, cx| {
                            i.set_value(String::new(), window, cx);
                            i.set_placeholder(ph, window, cx);
                        });
                    }
                    view.show_toast(msg, window, cx);
                }
                Err(e) => {
                    let loc = view.locale();
                    view.show_error_toast(st_i18n::ai_action_failed(loc, &e.localized(loc)), window, cx);
                }
            });
        }).detach();
    }

    pub(super) fn save_or_test_ocr(&mut self, test_only: bool, window: &mut Window, cx: &mut Context<Self>) {
        let mut cfg = self.ocr.clone();
        cfg.ai_vision_model = self.ocr_vision_model.read(cx).value().trim().to_string();
        let settings = self.handles.settings().clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = settings.save_or_test_ocr_async(cfg, test_only).await;
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok((saved, msg)) => {
                    if !test_only {
                        view.ocr = saved;
                    }
                    view.show_toast(msg, window, cx);
                }
                Err(e) => {
                    let loc = view.locale();
                    view.show_error_toast(st_i18n::ocr_action_failed(loc, &e.localized(loc)), window, cx);
                }
            });
        }).detach();
    }

    pub(super) fn save_or_test_collector(&mut self, test_only: bool, window: &mut Window, cx: &mut Context<Self>) {
        let req = CollectorSaveRequest {
            enabled: self.collector.enabled,
            endpoint_input: self.collector_endpoint.read(cx).value().to_string(),
            token_input: self.collector_token.read(cx).value().to_string(),
        };
        let settings = self.handles.settings().clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = settings.save_or_test_collector_async(req, test_only).await;
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok((saved, msg)) => {
                    if !test_only {
                        let s = settings_text(view.locale());
                        let ph = if saved.has_token { s.ph_stored_secret } else { "Bearer Token" };
                        view.collector = saved;
                        view.collector_token.update(cx, |i, cx| {
                            i.set_value(String::new(), window, cx);
                            i.set_placeholder(ph, window, cx);
                        });
                    }
                    view.show_toast(msg, window, cx);
                }
                Err(e) => {
                    let loc = view.locale();
                    view.show_error_toast(st_i18n::collector_action_failed(loc, &e.localized(loc)), window, cx);
                }
            });
        }).detach();
    }

    pub(super) fn sync_collector_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = self.handles.settings().clone();
        self.show_toast(settings_text(self.locale()).toast_col_syncing, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let res = settings.sync_collector_now_async().await;
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok(r) => view.show_toast(
                    st_i18n::sync_summary(view.locale(), r.uploaded.max(0) as usize, r.today_uploaded.max(0) as usize, r.pending.max(0) as usize),
                    window,
                    cx,
                ),
                Err(e) => {
                    let loc = view.locale();
                    view.show_error_toast(st_i18n::sync_failed(loc, &e.localized(loc)), window, cx);
                }
            });
        }).detach();
    }

    pub(super) fn save_cleanup_policy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let items_raw = self.cleanup_max_items_input.read(cx).value().to_string();
        let days_raw = self.cleanup_max_days_input.read(cx).value().to_string();
        let base = self.general.clone();
        let settings = self.handles.settings().clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = settings
                .validate_and_save_cleanup_policy_async(base, items_raw, days_raw)
                .await;
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok(saved) => {
                    view.general = saved;
                    view.show_toast(settings_text(view.locale()).toast_cleanup_saved, window, cx);
                }
                Err(e) => {
                    let loc = view.locale();
                    view.show_error_toast(e.localized(loc), window, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn compact_db(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = self.handles.settings().clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = settings.compact_database_async().await;
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok(storage) => {
                    view.storage = storage;
                    view.show_toast(settings_text(view.locale()).toast_compact_done, window, cx);
                }
                Err(e) => {
                    let loc = view.locale();
                    view.show_error_toast(st_i18n::compact_failed(loc, &e.localized(loc)), window, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn open_data_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = self.handles.settings().clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { settings.open_data_folder_sync() })
                .await;
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok(()) => view.show_toast(settings_text(view.locale()).toast_dir_opened, window, cx),
                Err(e) => {
                    let loc = view.locale();
                    view.show_error_toast(st_i18n::open_dir_failed(loc, &e.localized(loc)), window, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn check_for_updates_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.update_checking || self.update_downloading {
            return;
        }
        self.update_checking = true;
        self.update_error = None;
        self.update_status = Some(settings_text(self.locale()).status_checking_update.into());
        cx.notify();
        let current_ver = env!("QOLLECT_APP_VERSION").to_string();
        let handles = self.handles.clone();
        let settings = self.handles.settings().clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = settings.check_for_update_async(current_ver).await;
            let _ = this.update_in(cx, |v, _, cx| {
                let loc = v.locale();
                v.update_checking = false;
                match res {
                    Ok(UpdateCheckResult::Available(manifest)) => {
                        v.update_status = Some(st_i18n::update_available(loc, &manifest.version));
                        handles.set_available_update(Some(manifest));
                    }
                    Ok(UpdateCheckResult::UpToDate { current }) => {
                        v.update_status = Some(st_i18n::up_to_date(loc, &current));
                        handles.set_available_update(None);
                    }
                    Err(err) => {
                        v.update_status = None;
                        v.update_error = Some(err.localized(loc));
                    }
                }
                cx.notify();
            });
        }).detach();
    }

    pub(super) fn download_and_install_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.update_downloading {
            return;
        }
        let Some(manifest) = self.handles.available_update() else {
            return;
        };
        self.update_downloading = true;
        self.update_error = None;
        self.update_progress = Some((0, None));
        self.update_status = Some(settings_text(self.locale()).status_downloading_update.into());
        cx.notify();
        let shared_prog = Arc::new(Mutex::new((0u64, None::<u64>)));
        let prog_reader = Arc::clone(&shared_prog);
        let prog_writer = Arc::clone(&shared_prog);
        let done_flag = Arc::new(AtomicBool::new(false));
        let done_poll = Arc::clone(&done_flag);
        cx.spawn_in(window, async move |this, cx| {
            while !done_poll.load(Ordering::Relaxed) {
                cx.background_executor().timer(Duration::from_millis(120)).await;
                let snap = *prog_reader.lock();
                if this.update(cx, |v, cx| {
                    v.update_progress = Some(snap);
                    cx.notify();
                }).is_err() { break; }
            }
        }).detach();
        let settings = self.handles.settings().clone();
        let tray = self.handles.tray_daemon.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = settings
                .download_and_verify_update_async(
                    manifest,
                    move |p: UpdateDownloadProgress| {
                        *prog_writer.lock() = (p.downloaded_bytes, p.total_bytes);
                    },
                )
                .await;
            done_flag.store(true, Ordering::Relaxed);
            let _ = this.update_in(cx, |v, w, cx| {
                let loc = v.locale();
                let s = settings_text(loc);
                v.update_downloading = false;
                match res {
                    Ok(exe_path) => {
                        v.update_status = Some(s.status_installing_update.into());
                        match qollect_host::launch_silent_windows_installer(&exe_path) {
                            Ok(()) => {
                                if let Some(ref d) = tray { d.request_graceful_quit(); }
                            }
                            Err(err) => v.update_error = Some(err),
                        }
                    }
                    Err(err) => {
                        v.update_error = Some(err.localized(loc));
                        v.update_status = None;
                        v.show_error_toast(s.toast_update_dl_failed, w, cx);
                    }
                }
                cx.notify();
            });
        }).detach();
    }

    pub(super) fn arm_or_confirm_clear_all_data(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.clear_all_armed {
            self.clear_all_armed = true;
            self.clear_all_seq = self.clear_all_seq.wrapping_add(1);
            let seq = self.clear_all_seq;
            self.show_error_toast(settings_text(self.locale()).toast_clear_arm, window, cx);
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(4)).await;
                let _ = this.update(cx, |v, cx| {
                    if v.clear_all_seq == seq {
                        v.clear_all_armed = false;
                        cx.notify();
                    }
                });
            })
            .detach();
            cx.notify();
            return;
        }
        self.clear_all_armed = false;
        let settings = self.handles.settings().clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = settings.clear_all_data_async().await;
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok(storage) => {
                    view.storage = storage;
                    view.show_toast(settings_text(view.locale()).toast_clear_done, window, cx);
                }
                Err(e) => {
                    let loc = view.locale();
                    view.show_error_toast(st_i18n::clear_failed(loc, &e.localized(loc)), window, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn export_json_backup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_new_path(std::path::Path::new(&self.storage.data_dir_display), Some("qollect-backup.json"));
        let settings = self.handles.settings().clone();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(dest_path))) = rx.await else {
                return;
            };
            let res = settings.export_json_backup_async(dest_path).await;
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok(stats) => {
                    let msg = st_i18n::exported_items(view.locale(), stats.exported_count, stats.skipped_binary_count);
                    view.show_toast(msg, window, cx);
                }
                Err(e) => {
                    let loc = view.locale();
                    view.show_error_toast(st_i18n::export_failed(loc, &e.localized(loc)), window, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn import_json_backup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(settings_text(self.locale()).prompt_select_backup.into()),
        });
        let settings = self.handles.settings().clone();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(src_path) = paths.into_iter().next() else {
                return;
            };
            let res = settings.import_json_backup_async(src_path).await;
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok(stats) => {
                    view.storage = stats.storage;
                    view.show_toast(
                        st_i18n::imported_summary(view.locale(), stats.imported_count, stats.merged_count, stats.skipped_count),
                        window,
                        cx,
                    );
                }
                Err(e) => {
                    let loc = view.locale();
                    view.show_error_toast(st_i18n::import_failed(loc, &e.localized(loc)), window, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn cycle_ai_provider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next_provider = self.ai.provider.next();
        self.ai.provider = next_provider;
        let (next_model, has_key) = self
            .ai
            .profile_for(next_provider)
            .map(|p| (p.model.clone(), p.has_api_key))
            .unwrap_or_else(|| (next_provider.default_model(), false));
        self.ai.model = next_model.clone();
        self.ai.has_api_key = has_key;
        let s = settings_text(self.locale());
        self.ai_model.update(cx, |i, cx| i.set_value(next_model, window, cx));
        self.ai_key.update(cx, |i, cx| {
            i.set_value(String::new(), window, cx);
            i.set_placeholder(if has_key { s.ph_stored_secret } else { "API Key" }, window, cx);
        });
        cx.notify();
    }

    pub(super) fn close_and_return_to_hud(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_shortcut_recording();
        self.handles.clear_window_slot(self.window_handle);
        let handles = self.handles.clone();
        window.remove_window();
        cx.defer(move |cx| {
            handles.activate_hud_window(cx);
        });
    }
}
