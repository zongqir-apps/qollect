//! Action handlers (async saves, connectivity tests, hotkey rebind, backup, updates)
//! extracted from `settings/mod.rs` to keep every file well under the LOC budget.

use std::time::Duration;

use gpui_kit::{Context, SharedString, Window};
use qollect_presenter::{
    AiProviderKind, AiSaveRequest, CollectorSaveRequest, GeneralSettingsDto, OcrSaveRequest,
    ShareRelaySaveRequest, UpdateCheckResult, build_merged_email_relay_config,
    i18n::settings as st_i18n, settings_text,
};

use super::SettingsWindowView;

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
        let def = self.handles.settings().default_toggle_shortcut();
        self.shortcut_input.update(cx, |i, cx| i.set_value(def.to_string(), window, cx));
        self.apply_hotkey(window, cx);
    }

    pub(super) fn toggle_shortcut_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.recording_shortcut = !self.recording_shortcut;
        if self.recording_shortcut {
            self.handles.settings().suspend_hotkey_for_recording();
            self.focus_handle.focus(window, cx);
            self.show_toast(settings_text(self.locale()).toast_hk_recording, window, cx);
        } else {
            self.restore_current_hotkey();
        }
        cx.notify();
    }

    pub(super) fn restore_current_hotkey(&self) {
        self.handles.settings().restore_hotkey(
            self.general.toggle_window_shortcut_enabled,
            &self.general.toggle_window_shortcut,
        );
    }

    pub(super) fn apply_glass_opacity_pct(&mut self, pct: u8, window: &mut Window, cx: &mut Context<Self>) {
        self.glass_opacity_pct = pct.clamp(40, 100);
        let settings = self.handles.settings().clone();
        cx.spawn_in(window, async move |this, cx| {
            settings.set_glass_opacity_pct_async(pct).await;
            let _ = this.update_in(cx, |v, w, cx| v.show_toast(settings_text(v.locale()).toast_opacity_saved, w, cx));
        }).detach();
        cx.notify();
    }

    pub(super) fn resize_window_for_scale(&self, pct: u8, window: &mut Window, cx: &gpui_kit::App) {
        let s = crate::theme::ui_scale_factor(pct);
        let (tw, th) = (
            crate::theme::scale_px(super::SETTINGS_WINDOW_WIDTH, s),
            crate::theme::scale_px(super::SETTINGS_WINDOW_HEIGHT, s),
        );
        let (rw, rh) = window.display(cx).map_or((tw.min(1200.0), th.min(900.0)), |d| {
            let db = d.visible_bounds();
            crate::host::clamp_window_size_to_work_area(tw, th, f32::from(db.size.width), f32::from(db.size.height), 450.0, 324.0, 48.0)
        });
        window.resize(gpui_kit::size(gpui_kit::px(rw), gpui_kit::px(rh)));
    }

    pub(super) fn sync_external_ui_scale(&mut self, pct: u8, window: &mut Window, cx: &mut Context<Self>) {
        let norm = qollect_presenter::normalize_ui_scale_pct(pct);
        if self.ui_scale_pct == norm { return; }
        crate::theme::apply_ui_scale(norm, cx);
        self.ui_scale_pct = norm;
        self.resize_window_for_scale(norm, window, cx);
        cx.notify();
    }

    pub(super) fn apply_ui_scale_pct(&mut self, pct: u8, window: &mut Window, cx: &mut Context<Self>) {
        let norm = qollect_presenter::normalize_ui_scale_pct(pct);
        if norm == self.ui_scale_pct {
            self.show_toast(qollect_presenter::i18n::hud::ui_scale_toast(self.locale(), norm), window, cx);
            return;
        }
        crate::theme::apply_ui_scale(norm, cx);
        self.ui_scale_pct = norm;
        self.resize_window_for_scale(norm, window, cx);
        let settings = self.handles.settings().clone();
        cx.spawn_in(window, async move |this, cx| {
            settings.set_ui_scale_pct_async(norm).await;
            let _ = this.update_in(cx, |v, w, cx| v.show_toast(settings_text(v.locale()).toast_scale_saved, w, cx));
        }).detach();
        cx.notify();
    }

    pub(super) fn save_excluded_apps(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prev = self.general.clone();
        let parsed = qollect_presenter::SettingsPresenter::parse_excluded_apps(&self.excluded_apps_input.read(cx).value());
        self.general.excluded_apps = parsed.clone();
        self.excluded_apps_input.update(cx, |i, cx| i.set_value(parsed.join(", "), window, cx));
        self.save_general_now(prev, settings_text(self.locale()).toast_excl_saved, window, cx);
    }

    pub(super) fn save_general_now(&mut self, prev: GeneralSettingsDto, toast_msg: &'static str, window: &mut Window, cx: &mut Context<Self>) {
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
                    view.general = prev;
                    let loc = view.locale();
                    view.show_error_toast(st_i18n::save_failed(loc, &e.localized(loc)), window, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn toggle_autostart(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = !self.autostart_actual;
        let base = self.general.clone();
        let settings = self.handles.settings().clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = settings.toggle_autostart_async(base, next).await;
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok(saved) => {
                    view.autostart_actual = next;
                    view.general = saved;
                    let s = settings_text(view.locale());
                    view.show_toast(if next { s.toast_autostart_on } else { s.toast_autostart_off }, window, cx);
                }
                Err(err) => view.show_error_toast(err.localized(view.locale()), window, cx),
            });
        })
        .detach();
    }

    pub(super) fn cancel_shortcut_recording(&mut self) {
        if self.recording_shortcut {
            self.recording_shortcut = false;
            self.restore_current_hotkey();
        }
    }

    pub(super) fn apply_hotkey(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.apply_hotkey_with_rollback(None, window, cx);
    }

    pub(super) fn apply_hotkey_with_rollback(&mut self, prev_enabled: Option<bool>, window: &mut Window, cx: &mut Context<Self>) {
        self.recording_shortcut = false;
        let raw = self.shortcut_input.read(cx).value().to_string();
        let base = self.general.clone();
        let enabled = self.general.toggle_window_shortcut_enabled;
        let prev_shortcut = self.general.toggle_window_shortcut.clone();
        let settings = self.handles.settings().clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = settings.apply_hotkey_async(base, enabled, raw).await;
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok(saved) => {
                    view.shortcut_input.update(cx, |i, cx| {
                        i.set_value(saved.toggle_window_shortcut.clone(), window, cx);
                    });
                    view.general = saved;
                    view.show_toast(settings_text(view.locale()).toast_hk_saved, window, cx);
                }
                Err(err) => {
                    if let Some(prev) = prev_enabled {
                        view.general.toggle_window_shortcut_enabled = prev;
                    }
                    view.shortcut_input.update(cx, |i, cx| {
                        i.set_value(prev_shortcut, window, cx);
                    });
                    view.show_error_toast(err.localized(view.locale()), window, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn save_or_test_email(&mut self, test_only: bool, revert: Option<bool>, w: &mut Window, cx: &mut Context<Self>) {
        let op_key = if test_only { "email_test" } else { "email_save" };
        if !self.busy_ops.insert(op_key) { if let Some(p) = revert { self.email.enabled = p; } return; }
        cx.notify();
        let cfg = build_merged_email_relay_config(
            &self.email, self.email.enabled, self.email.allow_insecure_certs,
            &self.email_host.read(cx).value(), &self.email_port.read(cx).value(), &self.email.encryption,
            &self.email_user.read(cx).value(), &self.email_pass.read(cx).value(),
            &self.email_from.read(cx).value(), &self.email_recips.read(cx).value(), true,
        );
        let settings = self.handles.settings().clone();
        self.run_integration_op(op_key, async move { settings.save_or_test_email_async(cfg, test_only).await }, w, cx,
            move |v, (saved, msg), w, cx| {
                if !test_only {
                    let s = settings_text(v.locale());
                    let ph = if !saved.password.is_empty() { s.ph_stored_secret } else { s.ph_email_pass };
                    v.email = saved; v.dirty_baseline = v.current_dirty_baseline();
                    v.email_pass.update(cx, |i, cx| { i.set_value("", w, cx); i.set_placeholder(ph, w, cx); });
                }
                v.show_toast(msg, w, cx);
            },
            move |v, e| { if let Some(p) = revert { v.email.enabled = p; } st_i18n::email_action_failed(v.locale(), &e.localized(v.locale())) },
        );
    }

    pub(super) fn save_or_test_ai(&mut self, test_only: bool, revert: Option<bool>, w: &mut Window, cx: &mut Context<Self>) {
        let op_key = if test_only { "ai_test" } else { "ai_save" };
        if !self.busy_ops.insert(op_key) { if let Some(p) = revert { self.ai.enabled = p; } return; }
        cx.notify();
        let req = AiSaveRequest {
            enabled: self.ai.enabled, provider: self.ai.provider,
            custom_base_url: self.ai_custom_url.read(cx).value().trim().to_string(),
            api_key_input: self.ai_key.read(cx).value().to_string(),
            model_input: self.ai_model.read(cx).value().to_string(),
        };
        let settings = self.handles.settings().clone();
        self.run_integration_op(op_key, async move { settings.save_or_test_ai_async(req, test_only).await }, w, cx,
            move |v, (saved, msg), w, cx| {
                if !test_only {
                    let ph = if saved.has_api_key { settings_text(v.locale()).ph_stored_secret } else { "API Key" };
                    v.ai_drafts.remove(&saved.provider); v.ai = saved; v.dirty_baseline = v.current_dirty_baseline();
                    v.ai_key.update(cx, |i, cx| { i.set_value("", w, cx); i.set_placeholder(ph, w, cx); });
                }
                v.show_toast(msg, w, cx);
            },
            move |v, e| { if let Some(p) = revert { v.ai.enabled = p; } st_i18n::ai_action_failed(v.locale(), &e.localized(v.locale())) },
        );
    }

    pub(super) fn save_or_test_ocr(&mut self, test_only: bool, clear_key: bool, revert: Option<bool>, w: &mut Window, cx: &mut Context<Self>) {
        let op_key = if test_only { "ocr_test" } else { "ocr_save" };
        if !self.busy_ops.insert(op_key) { if let Some(p) = revert { self.ocr.enabled = p; } return; }
        cx.notify();
        let req = OcrSaveRequest {
            enabled: self.ocr.enabled, engine: self.ocr.engine,
            ai_vision_base_url: self.ocr_vision_url.read(cx).value().trim().to_string(),
            ai_vision_api_key_input: self.ocr_vision_key.read(cx).value().to_string(),
            clear_vision_api_key: clear_key, ai_vision_model: self.ocr_vision_model.read(cx).value().trim().to_string(),
            auto_ocr: self.ocr.auto_ocr, language: self.ocr.language.clone(),
        };
        let settings = self.handles.settings().clone();
        self.run_integration_op(op_key, async move { settings.save_or_test_ocr_async(req, test_only).await }, w, cx,
            move |v, (saved, msg), w, cx| {
                if !test_only {
                    let s = settings_text(v.locale());
                    let ph = if saved.has_vision_api_key { s.ph_stored_secret } else { s.ph_ocr_vision_key };
                    v.ocr = saved; v.dirty_baseline = v.current_dirty_baseline();
                    v.ocr_vision_key.update(cx, |i, cx| { i.set_value("", w, cx); i.set_placeholder(ph, w, cx); });
                }
                v.show_toast(msg, w, cx);
            },
            move |v, e| { if let Some(p) = revert { v.ocr.enabled = p; } st_i18n::ocr_action_failed(v.locale(), &e.localized(v.locale())) },
        );
    }

    pub(super) fn save_or_test_collector(&mut self, test_only: bool, revert: Option<bool>, w: &mut Window, cx: &mut Context<Self>) {
        let op_key = if test_only { "collector_test" } else { "collector_save" };
        if !self.busy_ops.insert(op_key) { if let Some(p) = revert { self.collector.enabled = p; } return; }
        cx.notify();
        let req = CollectorSaveRequest {
            enabled: self.collector.enabled,
            endpoint_input: self.collector_endpoint.read(cx).value().to_string(),
            token_input: self.collector_token.read(cx).value().to_string(),
        };
        let settings = self.handles.settings().clone();
        self.run_integration_op(op_key, async move { settings.save_or_test_collector_async(req, test_only).await }, w, cx,
            move |v, (saved, msg), w, cx| {
                if !test_only {
                    let ph = if saved.has_token { settings_text(v.locale()).ph_stored_secret } else { "Bearer Token" };
                    v.collector = saved; v.dirty_baseline = v.current_dirty_baseline();
                    v.collector_token.update(cx, |i, cx| { i.set_value("", w, cx); i.set_placeholder(ph, w, cx); });
                }
                v.show_toast(msg, w, cx);
            },
            move |v, e| { if let Some(p) = revert { v.collector.enabled = p; } st_i18n::collector_action_failed(v.locale(), &e.localized(v.locale())) },
        );
    }

    pub(super) fn save_or_test_share_relay(&mut self, test_only: bool, clear_token: bool, revert: Option<bool>, w: &mut Window, cx: &mut Context<Self>) {
        let op_key = if test_only { "share_test" } else { "share_save" };
        if !self.busy_ops.insert(op_key) { if let Some(p) = revert { self.share_relay.enabled = p; } return; }
        cx.notify();
        let req = ShareRelaySaveRequest {
            enabled: self.share_relay.enabled,
            endpoint_input: self.share_endpoint.read(cx).value().to_string(),
            token_input: self.share_token.read(cx).value().to_string(),
            clear_token,
        };
        let settings = self.handles.settings().clone();
        self.run_integration_op(op_key, async move { settings.save_or_test_share_relay_async(req, test_only).await }, w, cx,
            move |v, (saved, msg), w, cx| {
                if !test_only {
                    let ph = if saved.has_token { settings_text(v.locale()).ph_stored_secret } else { "Bearer Token" };
                    v.share_relay = saved; v.dirty_baseline = v.current_dirty_baseline();
                    v.share_token.update(cx, |i, cx| { i.set_value("", w, cx); i.set_placeholder(ph, w, cx); });
                }
                v.show_toast(msg, w, cx);
            },
            move |v, e| { if let Some(p) = revert { v.share_relay.enabled = p; } st_i18n::share_relay_action_failed(v.locale(), &e.localized(v.locale())) },
        );
    }

    fn run_integration_op<T: 'static>(
        &mut self, op_key: &'static str,
        fut: impl std::future::Future<Output = qollect_presenter::PresenterResult<T>> + 'static,
        window: &mut Window, cx: &mut Context<Self>,
        on_ok: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        on_err: impl FnOnce(&mut Self, qollect_presenter::PresenterError) -> String + 'static,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let res = fut.await;
            let _ = this.update_in(cx, |v, w, cx| {
                v.busy_ops.remove(op_key);
                match res {
                    Ok(val) => on_ok(v, val, w, cx),
                    Err(e) => { let msg = on_err(v, e); v.show_error_toast(msg, w, cx); }
                }
            });
        }).detach();
    }

    pub(super) fn sync_collector_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.busy_ops.insert("collector_sync") {
            return;
        }
        let settings = self.handles.settings().clone();
        self.show_toast(settings_text(self.locale()).toast_col_syncing, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let res = settings.sync_collector_now_async().await;
            let _ = this.update_in(cx, |view, window, cx| {
                view.busy_ops.remove("collector_sync");
                match res {
                    Ok(r) => view.show_toast(
                        st_i18n::sync_summary(view.locale(), r.uploaded.max(0) as usize, r.today_uploaded.max(0) as usize, r.pending.max(0) as usize),
                        window,
                        cx,
                    ),
                    Err(e) => {
                        let loc = view.locale();
                        view.show_error_toast(st_i18n::sync_failed(loc, &e.localized(loc)), window, cx);
                    }
                }
            });
        }).detach();
    }

    pub(super) fn toggle_cleanup_enabled(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prev = self.general.clone();
        self.general.auto_cleanup_enabled = !self.general.auto_cleanup_enabled;
        let toast_msg = {
            let st = settings_text(self.locale());
            if self.general.auto_cleanup_enabled { st.toast_cleanup_on } else { st.toast_cleanup_off }
        };
        self.save_cleanup_policy_inner(Some(prev), toast_msg, window, cx);
    }

    pub(super) fn save_cleanup_policy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let msg = settings_text(self.locale()).toast_cleanup_saved;
        self.save_cleanup_policy_inner(None, msg, window, cx);
    }

    fn save_cleanup_policy_inner(&mut self, rollback_general: Option<GeneralSettingsDto>, ok_msg: &'static str, window: &mut Window, cx: &mut Context<Self>) {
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
                    view.show_toast(ok_msg, window, cx);
                }
                Err(e) => {
                    if let Some(prev) = rollback_general {
                        view.general = prev;
                    }
                    let loc = view.locale();
                    view.show_error_toast(e.localized(loc), window, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn compact_db(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.busy_ops.insert("compact_db") {
            return;
        }
        cx.notify();
        let settings = self.handles.settings().clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = settings.compact_database_async().await;
            let _ = this.update_in(cx, |view, window, cx| {
                view.busy_ops.remove("compact_db");
                match res {
                    Ok(storage) => {
                        view.storage = storage;
                        view.show_toast(settings_text(view.locale()).toast_compact_done, window, cx);
                    }
                    Err(e) => {
                        let loc = view.locale();
                        view.show_error_toast(st_i18n::compact_failed(loc, &e.localized(loc)), window, cx);
                    }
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
        if self.update_checking || self.handles.update_download_state().downloading {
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

    pub(super) fn download_and_install_update(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.handles.start_update_download(self.locale(), cx);
        cx.notify();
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

    pub(super) fn select_ai_provider(&mut self, next_provider: AiProviderKind, window: &mut Window, cx: &mut Context<Self>) {
        if next_provider == self.ai.provider {
            return;
        }
        let cur_key = self.ai_key.read(cx).value().to_string();
        let cur_model = self.ai_model.read(cx).value().to_string();
        self.ai_drafts.insert(self.ai.provider, (cur_key, cur_model));

        self.ai.provider = next_provider;
        let (profile_model, has_key) = self
            .ai
            .profile_for(next_provider)
            .map(|p| (p.model.clone(), p.has_api_key))
            .unwrap_or_else(|| (next_provider.default_model(), false));
        let (draft_key, draft_model) = self
            .ai_drafts
            .get(&next_provider)
            .cloned()
            .unwrap_or_else(|| (String::new(), profile_model));
        self.ai.model = draft_model.clone();
        self.ai.has_api_key = has_key;
        let s = settings_text(self.locale());
        self.ai_model.update(cx, |i, cx| i.set_value(draft_model, window, cx));
        self.ai_key.update(cx, |i, cx| {
            i.set_value(draft_key, window, cx);
            i.set_placeholder(if has_key { s.ph_stored_secret } else { "API Key" }, window, cx);
        });
        cx.notify();
    }

    pub(super) fn request_close_with_dirty_guard(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.is_dirty(cx) && !self.unsaved_close_armed {
            self.unsaved_close_armed = true;
            self.unsaved_close_seq = self.unsaved_close_seq.wrapping_add(1);
            let seq = self.unsaved_close_seq;
            self.show_error_toast(settings_text(self.locale()).toast_unsaved_close_confirm, window, cx);
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(3)).await;
                let _ = this.update(cx, |v, cx| {
                    if v.unsaved_close_seq == seq { v.unsaved_close_armed = false; cx.notify(); }
                });
            }).detach();
            return false;
        }
        self.unsaved_close_armed = false;
        true
    }

    pub(super) fn close_and_return_to_hud(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.request_close_with_dirty_guard(window, cx) { return; }
        self.cancel_shortcut_recording();
        self.handles.clear_window_slot(self.window_handle);
        self.handles.schedule_return_to_hud(cx);
        window.remove_window();
    }
}
