//! Declarative bilingual tab panels for the independent `720x560` GPUI Settings Window.

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::button::{Button, ButtonRounded, ButtonVariants as _};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::separator::Separator;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, Size, h_flex,
    input::{Input, InputState},
    v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, Entity, ObjectFit, SharedString, TestSupportExt as _, Window, div, img, px};
use qollect_presenter::{AiProviderKind, i18n::settings as st_i18n, i18n_patterns, settings_text};

use super::SettingsWindowView;
use crate::theme::{
    MacHudPalette, RADIUS_LG, RADIUS_MD, RADIUS_PILL, RADIUS_SM, RADIUS_XS, TEXT_BODY,
    TEXT_CONTROL, TEXT_META, TEXT_MICRO, TEXT_SUBTITLE, TEXT_TITLE, action_button,
    current_ui_scale, scale_px, spx,
};

impl SettingsWindowView {
    pub(super) fn render_general_tab(&self, compact: bool, p: &MacHudPalette, cx: &mut Context<Self>) -> AnyElement {
        let s = settings_text(self.locale());
        v_flex().w_full().min_w_0().gap(spx(12.)).child(section_heading(s.gen_title, s.gen_desc, p))
            .child(card_shell(p, v_flex().w_full().gap(spx(12.))
                .child(choice_row("lang", s.gen_lang_title, s.gen_lang_desc, &[("zh-CN", i18n_patterns::LANG_OPT_ZH), ("en-US", i18n_patterns::LANG_OPT_EN)],
                    if self.general.language.starts_with("en") { "en-US" } else { "zh-CN" }, false, p, cx, |t, val, w, cx| {
                        let prev = t.general.clone(); t.general.language = val.to_string(); t.refresh_locale_placeholders(w, cx);
                        t.save_general_now(prev, settings_text(t.locale()).toast_lang_saved, w, cx); cx.notify();
                    }))
                .child(hairline(p))
                .child(choice_row("theme", s.gen_theme_title, s.gen_theme_desc, &[("system", s.theme_system), ("light", s.theme_light), ("dark", s.theme_dark)],
                    &self.general.theme_mode, false, p, cx, |t, val, w, cx| {
                        let prev = t.general.clone(); t.general.theme_mode = val.to_string(); crate::theme::apply_theme_mode(val, Some(w), cx);
                        t.save_general_now(prev, settings_text(t.locale()).toast_theme_saved, w, cx);
                    }))
                .child(hairline(p))
                .child(choice_row("scale", s.gen_scale_title, s.gen_scale_desc, &[("90", "90%"), ("100", "100%"), ("115", "115%"), ("125", "125%"), ("135", "135%")],
                    match self.ui_scale_pct { 90 => "90", 115 => "115", 125 => "125", 135 => "135", _ => "100" }, compact, p, cx, |t, val, w, cx| {
                        if let Ok(pct) = val.parse::<u8>() { t.apply_ui_scale_pct(pct, w, cx); }
                    }))
                .child(hairline(p))
                .child(toggle_row("st-autostart", s.gen_autostart_title, s.gen_autostart_desc, self.autostart_actual, p, cx, |t, w, cx| t.toggle_autostart(w, cx)))
                .child(hairline(p))
                .child(toggle_row_gated("st-autopaste", s.gen_autopaste_title, s.gen_autopaste_desc, self.general.auto_paste_on_double_click,
                    (!self.capabilities.supports_auto_paste).then_some(s.platform_os_unsupported), p, cx, |t, w, cx| {
                        let prev = t.general.clone(); t.general.auto_paste_on_double_click = !t.general.auto_paste_on_double_click;
                        t.save_general_now(prev, settings_text(t.locale()).toast_autopaste_saved, w, cx);
                    }))
                .child(hairline(p))
                .child(toggle_row("st-startup-fav", s.gen_startup_fav_title, s.gen_startup_fav_desc, self.general.startup_favorites_view_enabled, p, cx, |t, w, cx| {
                    let prev = t.general.clone(); t.general.startup_favorites_view_enabled = !t.general.startup_favorites_view_enabled;
                    t.save_general_now(prev, settings_text(t.locale()).toast_startup_fav_saved, w, cx);
                }))
                .child(hairline(p))
                .child(choice_row("pos", s.gen_pos_title, s.gen_pos_desc, &[("center", s.pos_center), ("cursor", s.pos_cursor), ("caret", s.pos_caret), ("last", s.pos_last)],
                    &self.general.hud_position_mode, compact, p, cx, |t, val, w, cx| {
                        let prev = t.general.clone(); t.general.hud_position_mode = val.to_string();
                        t.save_general_now(prev, settings_text(t.locale()).toast_pos_saved, w, cx);
                    }))
                .child(hairline(p))
                .child(choice_row("click", s.gen_click_title, s.gen_click_desc, &[("focus", s.click_focus), ("paste", s.click_paste)],
                    &self.general.single_click_action, false, p, cx, |t, val, w, cx| {
                        let prev = t.general.clone(); t.general.single_click_action = val.to_string();
                        t.save_general_now(prev, settings_text(t.locale()).toast_click_saved, w, cx);
                    }))
                .child(hairline(p))
                .child(choice_row("opacity", s.gen_opacity_title, s.gen_opacity_desc, &[("75", "75%"), ("85", "85%"), ("92", "92%"), ("98", "98%")],
                    match self.glass_opacity_pct { ..=79 => "75", 80..=88 => "85", 89..=95 => "92", _ => "98" }, compact, p, cx, |t, val, w, cx| {
                        if let Ok(pct) = val.parse::<u8>() { t.apply_glass_opacity_pct(pct, w, cx); }
                    }))))
            .into_any_element()
    }

    pub(super) fn render_capture_tab(&self, p: &MacHudPalette, cx: &mut Context<Self>) -> AnyElement {
        let s = settings_text(self.locale());
        v_flex().w_full().min_w_0().gap(spx(12.)).child(section_heading(s.cap_title, s.cap_desc, p))
            .child(card_shell(p, v_flex().w_full().gap(spx(10.))
                .child(toggle_row("st-noise", s.cap_noise_title, s.cap_noise_desc, self.general.filter_noise_digits_enabled, p, cx, |t, w, cx| {
                    let prev = t.general.clone(); t.general.filter_noise_digits_enabled = !t.general.filter_noise_digits_enabled;
                    t.save_general_now(prev, settings_text(t.locale()).toast_noise_saved, w, cx);
                }))
                .child(hairline(p))
                .child(toggle_row("st-dedupe", s.cap_dedupe_title, s.cap_dedupe_desc, self.general.collapse_duplicate_items_enabled, p, cx, |t, w, cx| {
                    let prev = t.general.clone(); t.general.collapse_duplicate_items_enabled = !t.general.collapse_duplicate_items_enabled;
                    t.save_general_now(prev, settings_text(t.locale()).toast_dedupe_saved, w, cx);
                }))
                .child(hairline(p))
                .child(toggle_row_gated("st-sensitive", s.cap_sensitive_title, s.cap_sensitive_desc, self.general.ignore_sensitive_clipboard_enabled,
                    (!self.capabilities.supports_sensitive_filter).then_some(s.platform_os_unsupported), p, cx, |t, w, cx| {
                        let prev = t.general.clone(); t.general.ignore_sensitive_clipboard_enabled = !t.general.ignore_sensitive_clipboard_enabled;
                        t.save_general_now(prev, settings_text(t.locale()).toast_sensitive_saved, w, cx);
                    }))
                .child(hairline(p))
                .child(v_flex().w_full().min_w_0().gap(spx(6.))
                    .child(v_flex().w_full().gap(spx(2.))
                        .child(div().text_size(spx(TEXT_SUBTITLE)).text_color(p.text_primary).child(s.cap_excl_title))
                        .child(div().text_size(spx(TEXT_MICRO)).text_color(p.text_tertiary).child(s.cap_excl_desc)))
                    .child(h_flex().w_full().min_w_0().items_center().gap(spx(6.))
                        .child(div().flex_1().min_w_0().overflow_hidden().h(spx(30.)).px(spx(8.)).rounded(spx(RADIUS_MD)).bg(p.field_surface_bg()).border_1().border_color(p.input_border).flex().items_center()
                            .child(Input::new(&self.excluded_apps_input).id("st-excl-apps").appearance(false).bordered(false).small().w_full()))
                        .child(action_pill("st-excl-save", s.cap_excl_save, true, cx, |t, w, cx| t.save_excluded_apps(w, cx)))))))
            .into_any_element()
    }

    pub(super) fn render_shortcuts_tab(&self, p: &MacHudPalette, cx: &mut Context<Self>) -> AnyElement {
        let loc = self.locale(); let s = settings_text(loc); let cheatsheet = st_i18n::shortcuts_cheatsheet_rows(loc);
        v_flex().w_full().min_w_0().gap(spx(12.)).child(section_heading(s.hk_title, s.hk_desc, p))
            .child(card_shell(p, v_flex().w_full().gap(spx(10.))
                .child(toggle_row("st-hk-en", s.hk_enable_title, s.hk_enable_desc, self.general.toggle_window_shortcut_enabled, p, cx, |t, w, cx| {
                    let prev = t.general.toggle_window_shortcut_enabled; t.general.toggle_window_shortcut_enabled = !prev;
                    t.apply_hotkey_with_rollback(Some(prev), w, cx);
                }))
                .child(hairline(p))
                .child(h_flex().w_full().min_w_0().items_end().gap(spx(6.))
                    .child(div().flex_1().min_w_0().child(labeled_input(s.hk_input_label, &self.shortcut_input, "st-hk-input", p)))
                    .child(action_pill("st-hk-rec", if self.recording_shortcut { s.hk_btn_recording } else { s.hk_btn_record }, self.recording_shortcut, cx, |t, w, cx| t.toggle_shortcut_recording(w, cx)))
                    .child(action_pill("st-hk-reset", s.hk_btn_reset, false, cx, |t, w, cx| t.reset_default_hotkey(w, cx)))
                    .child(action_pill("st-hk-apply", s.hk_btn_apply, true, cx, |t, w, cx| t.apply_hotkey(w, cx))))))
            .child(card_shell(p, v_flex().w_full().gap(spx(6.))
                .child(div().text_size(spx(TEXT_CONTROL)).font_medium().text_color(p.text_primary).child(s.hk_cheatsheet_title))
                .children(cheatsheet.into_iter().map(|(k, desc)| {
                    h_flex().w_full().justify_between().items_center().py(spx(3.))
                        .child(div().text_size(spx(TEXT_META)).text_color(p.text_secondary).child(desc))
                        .child(Kbd::label(k).px(spx(7.)).py(spx(2.)).rounded(spx(RADIUS_XS)).bg(p.chip_bg).text_size(spx(TEXT_MICRO)).text_color(p.text_primary))
                }))))
            .into_any_element()
    }

    pub(super) fn render_integrations_tab(&self, p: &MacHudPalette, cx: &mut Context<Self>) -> AnyElement {
        let loc = self.locale(); let s = settings_text(loc);
        let (ai_provider_label, is_custom_ai) = (self.ai.provider.label_for(loc), self.ai.provider.is_custom());
        v_flex().w_full().min_w_0().gap(spx(12.)).child(section_heading(s.int_title, s.int_desc, p))
            // 0. Intranet SMTP Email Relay [CORE MANDATORY FEATURE — DO NOT REMOVE]
            .child(card_shell(p, v_flex().w_full().min_w_0().gap(spx(8.))
                .child(toggle_row("st-em-en", s.em_title, s.em_desc, self.email.enabled, p, cx, |t, w, cx| {
                    let prev = t.email.enabled; t.email.enabled = !prev;
                    if !t.email.enabled { t.save_or_test_email(false, Some(prev), w, cx); } else { cx.notify(); }
                }))
                .when(self.email.enabled, |col| {
                    col.child(h_flex().w_full().min_w_0().gap(spx(8.)).child(div().flex_1().min_w_0().child(labeled_input(s.em_host, &self.email_host, "st-em-host", p))).child(div().id("st-em-port-wrap").test_support().flex_shrink_0().w(spx(90.)).child(labeled_input(s.em_port, &self.email_port, "st-em-port", p))))
                        .child(h_flex().w_full().min_w_0().gap(spx(8.)).child(div().flex_1().min_w_0().child(labeled_input(s.em_from, &self.email_from, "st-em-from", p))).child(div().flex_1().min_w_0().child(labeled_input(s.em_user, &self.email_user, "st-em-user", p))))
                        .child(h_flex().w_full().min_w_0().gap(spx(8.)).child(div().flex_1().min_w_0().child(labeled_secret_input(s.em_pass, &self.email_pass, "st-em-pass", p))).child(div().flex_1().min_w_0().child(labeled_input(s.em_recips, &self.email_recips, "st-em-recips", p))))
                        .child(toggle_row("st-em-insecure", s.em_insecure_title, s.em_insecure_desc, self.email.allow_insecure_certs, p, cx, |t, _, cx| { t.email.allow_insecure_certs = !t.email.allow_insecure_certs; cx.notify(); }))
                        .child(h_flex().w_full().min_w_0().justify_between().items_center().gap(spx(6.))
                            .child(action_pill("st-em-enc", match self.email.encryption.as_str() { "starttls" => s.em_enc_starttls, "none" => s.em_enc_none, _ => s.em_enc_tls }, false, cx, |t, w, cx| {
                                let cur_port = t.email_port.read(cx).value().to_string();
                                let (next_enc, next_port) = qollect_presenter::cycle_smtp_encryption(&t.email.encryption, &cur_port);
                                t.email.encryption = next_enc.to_string();
                                if let Some(port) = next_port { t.email_port.update(cx, |i, cx| i.set_value(port, w, cx)); }
                                cx.notify();
                            }))
                            .child(h_flex().flex_shrink_0().gap(spx(6.))
                                .child(action_pill_loading("st-em-test", s.btn_test_conn, false, self.busy_ops.contains("email_test"), cx, |t, w, cx| t.save_or_test_email(true, None, w, cx)))
                                .child(div().id("st-em-save-wrap").test_support().child(action_pill_loading("st-em-save", s.em_btn_save, true, self.busy_ops.contains("email_save"), cx, |t, w, cx| t.save_or_test_email(false, None, w, cx))))))
                })))
            // 1. AI Config
            .child(card_shell(p, v_flex().w_full().min_w_0().gap(spx(8.))
                .child(toggle_row("st-ai-en", s.ai_title, s.ai_desc, self.ai.enabled, p, cx, |t, w, cx| {
                    let prev = t.ai.enabled; t.ai.enabled = !prev;
                    if !t.ai.enabled { t.save_or_test_ai(false, Some(prev), w, cx); } else { cx.notify(); }
                }))
                .when(self.ai.enabled, |col| {
                    col.child(h_flex().w_full().min_w_0().flex_wrap().items_center().gap(spx(4.)).children(AiProviderKind::ALL.into_iter().enumerate().map(|(ix, kind)| {
                        let active = self.ai.provider == kind;
                        div().id(("st-ai-prov", ix)).px(spx(8.)).py(spx(3.)).rounded(spx(RADIUS_PILL)).cursor_pointer().text_size(spx(TEXT_META))
                            .bg(if active { p.accent_soft_bg } else { p.chip_bg }).border_1().border_color(if active { p.accent_focus_border() } else { p.hairline })
                            .text_color(if active { p.accent } else { p.text_secondary }).hover(|s| s.text_color(if active { p.accent } else { p.text_primary }))
                            .on_click(cx.listener(move |t, _, w, cx| t.select_ai_provider(kind, w, cx))).child(kind.label_for(loc))
                    })))
                        .child(div().w_full().min_w_0().truncate().text_size(spx(TEXT_MICRO)).text_color(p.text_tertiary).child(st_i18n::current_provider_label(loc, ai_provider_label)))
                        .when(!is_custom_ai, |c| c.child(div().w_full().min_w_0().truncate().text_size(spx(TEXT_MICRO)).text_color(p.text_tertiary).child(st_i18n::ai_effective_url(loc, self.ai.provider.default_base_url()))))
                        .when(is_custom_ai, |c| c.child(labeled_input(s.ai_custom_url_label, &self.ai_custom_url, "st-ai-url", p)))
                        .child(h_flex().w_full().min_w_0().gap(spx(8.)).child(div().flex_1().min_w_0().child(labeled_secret_input("API Key", &self.ai_key, "st-ai-key", p))).child(div().flex_1().min_w_0().child(labeled_input(s.ai_model_label, &self.ai_model, "st-ai-model", p))))
                        .child(h_flex().w_full().justify_end().gap(spx(6.))
                            .child(action_pill_loading("st-ai-test", s.btn_test_conn, false, self.busy_ops.contains("ai_test"), cx, |t, w, cx| t.save_or_test_ai(true, None, w, cx)))
                            .child(action_pill_loading("st-ai-save", s.ai_btn_save, true, self.busy_ops.contains("ai_save"), cx, |t, w, cx| t.save_or_test_ai(false, None, w, cx))))
                })))
            // 2. OCR Config (with standalone AI Vision URL / Key / Model)
            .child(card_shell(p, v_flex().w_full().min_w_0().gap(spx(8.))
                .child(toggle_row("st-ocr-en", s.ocr_title, s.ocr_desc, self.ocr.enabled, p, cx, |t, w, cx| {
                    let prev = t.ocr.enabled; t.ocr.enabled = !prev;
                    if !t.ocr.enabled { t.save_or_test_ocr(false, false, Some(prev), w, cx); } else { cx.notify(); }
                }))
                .when(self.ocr.enabled, |col| {
                    let native_supported = self.capabilities.supports_native_ocr;
                    let ocr_desc = if native_supported { s.ocr_engine_desc.to_string() } else { format!("{} ({})", s.ocr_engine_desc, s.platform_os_unsupported) };
                    col.child(choice_row_owned("ocr", s.ocr_engine_label, ocr_desc, &[("native", s.ocr_engine_native), ("ai_vision", s.ocr_engine_ai)], self.ocr.engine.as_str(), false, p, cx, move |t, val, w, cx| {
                            if val == "native" && !native_supported { t.show_error_toast(settings_text(t.locale()).platform_os_unsupported, w, cx); return; }
                            t.ocr.engine = qollect_presenter::OcrEngineKind::from_str_lossy(val); cx.notify();
                        }))
                        .when(self.ocr.engine == qollect_presenter::OcrEngineKind::AiVision, |c| {
                            c.child(labeled_input(s.ocr_vision_url_label, &self.ocr_vision_url, "st-ocr-vision-url", p))
                                .child(h_flex().w_full().min_w_0().gap(spx(8.))
                                    .child(div().flex_1().min_w_0().child(labeled_secret_input(s.ocr_vision_key_label, &self.ocr_vision_key, "st-ocr-vision-key", p)))
                                    .child(div().flex_1().min_w_0().child(labeled_input(s.ocr_vision_model_label, &self.ocr_vision_model, "st-ocr-vision-model", p))))
                        })
                        .child(toggle_row("st-ocr-auto", s.ocr_auto_title, s.ocr_auto_desc, self.ocr.auto_ocr, p, cx, |t, _, cx| { t.ocr.auto_ocr = !t.ocr.auto_ocr; cx.notify(); }))
                        .child(h_flex().w_full().justify_end().gap(spx(6.))
                            .when(self.ocr.engine == qollect_presenter::OcrEngineKind::AiVision && self.ocr.has_vision_api_key, |r| r.child(action_pill("st-ocr-clr", s.ocr_btn_clear_key, false, cx, |t, w, cx| t.save_or_test_ocr(false, true, None, w, cx))))
                            .child(action_pill_loading("st-ocr-test", s.ocr_btn_test, false, self.busy_ops.contains("ocr_test"), cx, |t, w, cx| t.save_or_test_ocr(true, false, None, w, cx)))
                            .child(div().id("st-ocr-save-wrap").test_support().child(action_pill_loading("st-ocr-save", s.ocr_btn_save, true, self.busy_ops.contains("ocr_save"), cx, |t, w, cx| t.save_or_test_ocr(false, false, None, w, cx)))))
                    }),
            ))
            // 3. Collector Config
            .child(card_shell(p, v_flex().w_full().min_w_0().gap(spx(8.))
                .child(toggle_row("st-col-en", s.col_title, s.col_desc, self.collector.enabled, p, cx, |t, w, cx| {
                    let prev = t.collector.enabled; t.collector.enabled = !prev;
                    if !t.collector.enabled { t.save_or_test_collector(false, Some(prev), w, cx); } else { cx.notify(); }
                }))
                .when(self.collector.enabled, |col| {
                    col.child(labeled_input(s.col_url_label, &self.collector_endpoint, "st-col-url", p))
                        .child(labeled_secret_input(s.col_token_label, &self.collector_token, "st-col-tok", p))
                        .child(h_flex().w_full().justify_end().gap(spx(6.))
                            .child(action_pill_loading("st-col-test", s.btn_test_conn, false, self.busy_ops.contains("collector_test"), cx, |t, w, cx| t.save_or_test_collector(true, None, w, cx)))
                            .child(action_pill_loading("st-col-sync", s.col_btn_sync, false, self.busy_ops.contains("collector_sync"), cx, |t, w, cx| t.sync_collector_now(w, cx)))
                            .child(action_pill_loading("st-col-save", s.col_btn_save, true, self.busy_ops.contains("collector_save"), cx, |t, w, cx| t.save_or_test_collector(false, None, w, cx))))
                })))
            // 4. Optional Self-Hosted E2EE Share Relay (default empty & disabled)
            .child(card_shell(p, v_flex().w_full().min_w_0().gap(spx(8.))
                .child(toggle_row("st-sr-en", s.sr_title, s.sr_desc, self.share_relay.enabled, p, cx, |t, w, cx| {
                    let prev = t.share_relay.enabled; t.share_relay.enabled = !prev;
                    if !t.share_relay.enabled { t.save_or_test_share_relay(false, false, Some(prev), w, cx); } else { cx.notify(); }
                }))
                .when(self.share_relay.enabled, |col| {
                    col.child(labeled_input(s.sr_url_label, &self.share_endpoint, "st-sr-url", p))
                        .child(labeled_secret_input(s.sr_token_label, &self.share_token, "st-sr-tok", p))
                        .child(h_flex().w_full().justify_end().gap(spx(6.))
                            .when(self.share_relay.has_token, |r| r.child(action_pill("st-sr-clr", s.sr_btn_clear_token, false, cx, |t, w, cx| t.save_or_test_share_relay(false, true, None, w, cx))))
                            .child(action_pill_loading("st-sr-test", s.btn_test_conn, false, self.busy_ops.contains("share_test"), cx, |t, w, cx| t.save_or_test_share_relay(true, false, None, w, cx)))
                            .child(div().id("st-sr-save-wrap").test_support().child(action_pill_loading("st-sr-save", s.sr_btn_save, true, self.busy_ops.contains("share_save"), cx, |t, w, cx| t.save_or_test_share_relay(false, false, None, w, cx)))))
                })))
            .into_any_element()
    }

    pub(super) fn render_data_tab(&self, p: &MacHudPalette, cx: &mut Context<Self>) -> AnyElement {
        let loc = self.locale();
        let s = settings_text(loc);
        let mb = self.storage.db_bytes as f64 / (1024.0 * 1024.0);
        let dir_str = self.storage.data_dir_display.as_str();
        let clear_btn = {
            let r = scale_px(RADIUS_MD, current_ui_scale());
            let b = Button::new("st-clear-all").label(if self.clear_all_armed { s.btn_clear_armed } else { s.btn_clear_all })
                .xsmall().rounded(ButtonRounded::Size(px(r))).h(spx(28.)).px(spx(12.)).font_medium().cursor_pointer().danger();
            (if self.clear_all_armed { b } else { b.outline() }).on_click(cx.listener(|t, _, w, cx| t.arm_or_confirm_clear_all_data(w, cx)))
        };
        v_flex().w_full().min_w_0().gap(spx(12.)).child(section_heading(s.data_title, s.data_desc, p))
            .child(card_shell(p, v_flex().w_full().min_w_0().gap(spx(10.))
                .child(h_flex().w_full().min_w_0().gap(spx(12.))
                    .child(stat_tile(s.stat_active_items, st_i18n::active_count_badge(loc, self.storage.active_count.max(0) as usize), cx.theme().mono_font_family.clone(), p))
                    .child(stat_tile(s.stat_db_size, format!("{mb:.1} MB"), cx.theme().mono_font_family.clone(), p)))
                .child(h_flex().w_full().min_w_0().justify_between().items_center().gap(spx(8.))
                    .child(div().flex_1().min_w_0().truncate().text_size(spx(TEXT_MICRO)).text_color(p.text_tertiary).child(st_i18n::data_dir_label(loc, dir_str)))
                    .child(div().flex_shrink_0().child(action_pill("st-open-dir", s.btn_open_dir, false, cx, |t, w, cx| t.open_data_folder(w, cx)))))
                .child(hairline(p))
                .child(h_flex().w_full().min_w_0().justify_between().items_center().gap(spx(8.))
                    .child(v_flex().flex_1().min_w_0().gap(spx(2.)).child(div().text_size(spx(TEXT_SUBTITLE)).text_color(p.text_primary).child(s.backup_title)).child(div().text_size(spx(TEXT_MICRO)).text_color(p.text_tertiary).child(s.backup_desc)))
                    .child(h_flex().gap(spx(6.)).flex_shrink_0()
                        .child(action_pill("st-export-json", s.btn_export_json, false, cx, |t, w, cx| t.export_json_backup(w, cx)))
                        .child(action_pill("st-import-json", s.btn_import_json, false, cx, |t, w, cx| t.import_json_backup(w, cx)))))
                .child(hairline(p))
                .child(h_flex().w_full().min_w_0().justify_between().items_center().gap(spx(8.))
                    .child(v_flex().flex_1().min_w_0().gap(spx(2.)).child(div().text_size(spx(TEXT_SUBTITLE)).text_color(p.text_primary).child(s.compact_title)).child(div().text_size(spx(TEXT_MICRO)).text_color(p.text_tertiary).child(s.compact_desc)))
                    .child(div().flex_shrink_0().child(action_pill_loading("st-compact-db", s.btn_compact_now, false, self.busy_ops.contains("compact_db"), cx, |t, w, cx| t.compact_db(w, cx)))))
                .child(hairline(p))
                .child(h_flex().w_full().min_w_0().justify_between().items_center().gap(spx(8.))
                    .child(v_flex().flex_1().min_w_0().gap(spx(2.)).child(div().text_size(spx(TEXT_SUBTITLE)).text_color(p.danger_fg).child(s.clear_title)).child(div().text_size(spx(TEXT_MICRO)).text_color(p.text_tertiary).child(s.clear_desc)))
                    .child(div().flex_shrink_0().child(clear_btn)))))
            .child(card_shell(p, v_flex().w_full().min_w_0().gap(spx(10.))
                .child(toggle_row("st-clean-en", s.cleanup_title, s.cleanup_desc, self.general.auto_cleanup_enabled, p, cx, |t, w, cx| t.toggle_cleanup_enabled(w, cx)))
                .child(h_flex().w_full().min_w_0().gap(spx(8.))
                    .child(div().flex_1().min_w_0().child(labeled_input(s.cleanup_max_items, &self.cleanup_max_items_input, "st-clean-max", p)))
                    .child(div().flex_1().min_w_0().child(labeled_input(s.cleanup_max_days, &self.cleanup_max_days_input, "st-clean-days", p))))
                .child(h_flex().w_full().justify_end().child(action_pill("st-clean-save", s.btn_save_cleanup, true, cx, |t, w, cx| t.save_cleanup_policy(w, cx))))))
            .into_any_element()
    }

    pub(super) fn render_about_tab(&self, p: &MacHudPalette, cx: &mut Context<Self>) -> AnyElement {
        let loc = self.locale();
        let s = settings_text(loc);
        let cur = env!("QOLLECT_APP_VERSION");
        let avail = self.handles.available_update();
        let dl = self.handles.update_download_state();
        let prog = dl.progress;
        let shown_status = dl.status.or_else(|| self.update_status.clone());
        let shown_error = dl.error.or_else(|| self.update_error.clone());
        let pct = prog.and_then(|(d, tot)| tot.filter(|&t| t > 0).map(|t| ((d as f64 / t as f64) * 100.0).clamp(0.0, 100.0)));
        v_flex().w_full().min_w_0().gap(spx(12.)).child(section_heading(s.about_title, s.about_desc, p))
            .child(card_shell(p, v_flex().w_full().min_w_0().gap(spx(10.))
                .child(h_flex().w_full().min_w_0().justify_between().items_center().gap(spx(10.))
                    .child(h_flex().flex_1().min_w_0().items_center().gap(spx(10.))
                        .child(div().id("st-about-brand-icon").test_support().flex_shrink_0().w(spx(40.)).h(spx(40.)).rounded(spx(RADIUS_LG)).overflow_hidden().child(img(crate::assets::brand_icon_image()).size_full().object_fit(ObjectFit::Contain)))
                        .child(v_flex().flex_1().min_w_0().gap(spx(2.)).child(div().text_size(spx(TEXT_BODY)).font_medium().text_color(p.text_primary).child(format!("Qollect v{cur}"))).child(div().text_size(spx(TEXT_MICRO)).text_color(p.text_tertiary).child(s.about_tagline))))
                    .child(action_button("st-upd-check", if self.update_checking { s.btn_checking_update } else { s.btn_check_update }, avail.is_none()).loading(self.update_checking).on_click(cx.listener(|t, _, w, cx| t.check_for_updates_now(w, cx)))))
                .when_some(shown_status, |c, st| c.child(div().text_size(spx(TEXT_META)).text_color(p.accent).child(st)))
                .when_some(shown_error, |c, e| c.child(div().text_size(spx(TEXT_META)).text_color(p.danger_fg).child(e)))
                .when_some(avail, |c, m| {
                    c.child(hairline(p)).child(div().text_size(spx(TEXT_SUBTITLE)).font_medium().text_color(p.text_primary).child(st_i18n::update_available_heading(loc, &m.version)))
                        .when(!m.notes.trim().is_empty(), |col| col.child(div().text_size(spx(TEXT_META)).text_color(p.text_secondary).child(m.notes.clone())))
                        .when_some(prog, |col, (d, tot)| {
                            let mb = d as f64 / (1024.0 * 1024.0);
                            let info = match (tot, pct) { (Some(t), Some(pc)) => format!("{mb:.1} / {:.1} MB ({pc:.0}%)", t as f64 / (1024.0 * 1024.0)), _ => format!("{mb:.1} MB") };
                            col.child(v_flex().w_full().gap(spx(4.))
                                .child(Progress::new("st-upd-progress").with_size(Size::Small).color(p.accent).loading(pct.is_none()).value(pct.unwrap_or(0.0) as f32).accessibility_label(s.aria_update_progress))
                                .child(div().text_size(spx(TEXT_MICRO)).text_color(p.text_tertiary).child(info)))
                        })
                        .child(h_flex().w_full().justify_end().child(action_button("st-upd-install", if dl.downloading { s.btn_downloading_update } else { s.btn_install_update }, true).loading(dl.downloading).on_click(cx.listener(|t, _, w, cx| t.download_and_install_update(w, cx)))))
                })))
            .into_any_element()
    }
}

fn section_heading(title: &'static str, subtitle: &'static str, p: &MacHudPalette) -> impl IntoElement {
    v_flex().w_full().gap(spx(2.)).child(div().text_size(spx(TEXT_TITLE)).font_medium().text_color(p.text_primary).child(title)).child(div().text_size(spx(TEXT_META)).text_color(p.text_tertiary).child(subtitle))
}
fn card_shell(p: &MacHudPalette, content: impl IntoElement) -> impl IntoElement {
    div().w_full().min_w_0().overflow_hidden().p(spx(14.)).rounded(spx(RADIUS_LG)).bg(p.drawer_bg).border_1().border_color(p.hairline).shadow(p.collection_card_shadows()).child(content)
}
fn hairline(p: &MacHudPalette) -> impl IntoElement { Separator::horizontal().w_full().h(px(1.)).color(p.hairline) }
fn stat_tile(label: &'static str, value: String, mono_font: SharedString, p: &MacHudPalette) -> impl IntoElement {
    v_flex().flex_1().min_w_0().p(spx(10.)).rounded(spx(RADIUS_MD)).bg(p.surface_inset_bg()).gap(spx(2.)).child(div().text_size(spx(TEXT_MICRO)).text_color(p.text_tertiary).child(label)).child(div().font_family(mono_font).text_size(spx(TEXT_TITLE)).font_medium().text_color(p.text_primary).child(value))
}

fn labeled_input(label: &'static str, state: &Entity<InputState>, id: &'static str, p: &MacHudPalette) -> impl IntoElement {
    v_flex().w_full().min_w_0().gap(spx(4.))
        .child(div().min_w_0().truncate().text_size(spx(TEXT_META)).text_color(p.text_secondary).child(label))
        .child(
            div().w_full().min_w_0().overflow_hidden().h(spx(30.)).px(spx(8.)).rounded(spx(RADIUS_MD)).bg(p.field_surface_bg()).border_1().border_color(p.input_border).flex().items_center()
                .child(Input::new(state).id(id).appearance(false).bordered(false).small().w_full()),
        )
}

fn labeled_secret_input(label: &'static str, state: &Entity<InputState>, id: &'static str, p: &MacHudPalette) -> impl IntoElement {
    v_flex().w_full().min_w_0().gap(spx(4.))
        .child(div().min_w_0().truncate().text_size(spx(TEXT_META)).text_color(p.text_secondary).child(label))
        .child(
            div().w_full().min_w_0().overflow_hidden().h(spx(30.)).px(spx(8.)).rounded(spx(RADIUS_MD)).bg(p.field_surface_bg()).border_1().border_color(p.input_border).flex().items_center()
                .child(Input::new(state).id(id).mask_toggle().appearance(false).bordered(false).small().w_full()),
        )
}

fn toggle_row<F>(
    id: &'static str,
    title: &'static str,
    desc: &'static str,
    checked: bool,
    p: &MacHudPalette,
    cx: &mut Context<SettingsWindowView>,
    on_toggle: F,
) -> impl IntoElement
where
    F: Fn(&mut SettingsWindowView, &mut Window, &mut Context<SettingsWindowView>) + 'static,
{
    toggle_row_gated(id, title, desc, checked, None, p, cx, on_toggle)
}

#[allow(clippy::too_many_arguments)]
fn toggle_row_gated<F>(
    id: &'static str,
    title: &'static str,
    desc: &'static str,
    checked: bool,
    unsupported_note: Option<&'static str>,
    p: &MacHudPalette,
    cx: &mut Context<SettingsWindowView>,
    on_toggle: F,
) -> impl IntoElement
where
    F: Fn(&mut SettingsWindowView, &mut Window, &mut Context<SettingsWindowView>) + 'static,
{
    let is_disabled = unsupported_note.is_some();
    let desc_text = match unsupported_note {
        Some(note) => format!("{desc} ({note})"),
        None => desc.to_string(),
    };
    h_flex().w_full().items_center().justify_between().gap(spx(12.))
        .when(is_disabled, |r| r.opacity(0.65))
        .child(
            v_flex().flex_1().min_w_0().gap(spx(2.))
                .child(div().text_size(spx(TEXT_SUBTITLE)).text_color(p.text_primary).child(title))
                .child(div().text_size(spx(TEXT_MICRO)).text_color(p.text_tertiary).child(desc_text)),
        )
        .child(
            Switch::new(id)
                .checked(checked)
                .disabled(is_disabled)
                .color(p.accent)
                .accessibility_label(title)
                .when(!is_disabled, |s| s.cursor_pointer())
                .on_change(cx.listener(move |this, _next: &bool, window, cx| {
                    if !is_disabled {
                        on_toggle(this, window, cx);
                    }
                })),
        )
}

#[allow(clippy::too_many_arguments)]
fn choice_row<F>(
    id_prefix: &'static str,
    title: &'static str,
    desc: &'static str,
    options: &[(&'static str, &'static str)],
    current: &str,
    stack: bool,
    p: &MacHudPalette,
    cx: &mut Context<SettingsWindowView>,
    on_pick: F,
) -> impl IntoElement
where
    F: Fn(&mut SettingsWindowView, &'static str, &mut Window, &mut Context<SettingsWindowView>) + Clone + 'static,
{
    choice_row_owned(id_prefix, title, desc.to_string(), options, current, stack, p, cx, on_pick)
}

#[allow(clippy::too_many_arguments)]
fn choice_row_owned<F>(
    id_prefix: &'static str,
    title: &'static str,
    desc: String,
    options: &[(&'static str, &'static str)],
    current: &str,
    stack: bool,
    p: &MacHudPalette,
    cx: &mut Context<SettingsWindowView>,
    on_pick: F,
) -> impl IntoElement
where
    F: Fn(&mut SettingsWindowView, &'static str, &mut Window, &mut Context<SettingsWindowView>) + Clone + 'static,
{
    let text_col = v_flex().when(!stack, |d| d.flex_1()).when(stack, |d| d.w_full()).min_w_0().gap(spx(2.))
        .child(div().text_size(spx(TEXT_SUBTITLE)).text_color(p.text_primary).child(title))
        .child(div().text_size(spx(TEXT_MICRO)).text_color(p.text_tertiary).child(desc));
    let seg = h_flex().p(spx(2.)).gap(spx(2.)).flex_shrink_0().rounded(spx(RADIUS_MD)).bg(p.chip_bg).children(options.iter().enumerate().map(|(ix, &(val, label))| {
        let active = current == val;
        let cb = on_pick.clone();
        div()
            .id(SharedString::from(format!("st-choice-{id_prefix}-{ix}"))).test_support().px(spx(if stack { 7. } else { 8. })).py(spx(3.5)).rounded(spx(RADIUS_SM)).cursor_pointer()
            .text_size(spx(TEXT_META))
            .when(active, |el| el.bg(p.segmented_active_bg()).font_medium().text_color(p.text_primary).shadow(p.segmented_active_shadows()))
            .when(!active, |el| el.bg(p.transparent_bg()).text_color(p.text_secondary).hover(|s| s.text_color(p.text_primary)))
            .on_click(cx.listener(move |this, _, window, cx| cb(this, val, window, cx)))
            .child(label)
    }));
    div().id(SharedString::from(format!("st-choice-row-{id_prefix}"))).test_support().w_full().flex()
        .when(stack, |d| d.flex_col().items_start().gap(spx(8.)))
        .when(!stack, |d| d.flex_row().items_center().justify_between().gap(spx(12.)))
        .child(text_col)
        .child(seg)
}

fn action_pill<F>(
    id: &'static str,
    label: &'static str,
    primary: bool,
    cx: &mut Context<SettingsWindowView>,
    on_click: F,
) -> impl IntoElement
where
    F: Fn(&mut SettingsWindowView, &mut Window, &mut Context<SettingsWindowView>) + 'static,
{
    action_pill_loading(id, label, primary, false, cx, on_click)
}

fn action_pill_loading<F>(
    id: &'static str,
    label: &'static str,
    primary: bool,
    loading: bool,
    cx: &mut Context<SettingsWindowView>,
    on_click: F,
) -> impl IntoElement
where
    F: Fn(&mut SettingsWindowView, &mut Window, &mut Context<SettingsWindowView>) + 'static,
{
    action_button(id, label, primary)
        .loading(loading)
        .on_click(cx.listener(move |this, _, window, cx| on_click(this, window, cx)))
}
