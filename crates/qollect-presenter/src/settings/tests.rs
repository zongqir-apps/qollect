use super::*;
use std::path::PathBuf;
use std::sync::Arc;

use qollect_core::ai::AIConfig;
use qollect_core::email::EmailRelayConfig;
use qollect_core::ocr::OcrEngineMode;
use crate::presenter::QollectPresenter;
use async_trait::async_trait;
use parking_lot::Mutex;
use qollect_core::core::models::{ClipboardContent, WindowMetadata};
use qollect_core::platform::clipboard_trait::{
    ClipboardCallback, ClipboardError, PlatformClipboard,
};
use qollect_core::repository::clipboard_repo::ClipboardRepository;
use qollect_core::repository::config_repo::ConfigRepository;
use std::sync::OnceLock;

struct DummyClipboard;

#[async_trait]
impl PlatformClipboard for DummyClipboard {
    fn register_listener(&self, _callback: ClipboardCallback) -> Result<(), ClipboardError> {
        Ok(())
    }
    async fn get_content(&self) -> Result<ClipboardContent, ClipboardError> {
        Ok(ClipboardContent::Text(String::new()))
    }
    async fn set_content(&self, _content: ClipboardContent) -> Result<(), ClipboardError> {
        Ok(())
    }
    fn get_active_window_info(&self) -> Result<WindowMetadata, ClipboardError> {
        Ok(WindowMetadata {
            source_app: "settings-test".to_string(),
            window_title: "Test".to_string(),
            source_url: None,
            is_self: false,
        })
    }
    async fn clear(&self) -> Result<(), ClipboardError> {
        Ok(())
    }
}

fn ensure_rt() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    let rt = RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("build settings test tokio runtime")
    });
    qollect_core::async_rt::init_runtime_handle(rt.handle().clone());
    rt
}

struct Rig {
    dir: PathBuf,
    presenter: Arc<QollectPresenter>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn build_rig() -> Rig {
    let rt = ensure_rt();
    let dir = std::env::temp_dir().join(format!("qollect-settings-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let db_path = dir.join("settings.db");
    let presenter = rt.block_on(async {
        let repo = ClipboardRepository::new(db_path).await.unwrap();
        let config_repo = Arc::new(ConfigRepository::new(repo.pool().clone()));
        config_repo.init_table().await.unwrap();
        let bridge = crate::presenter::PresenterEventBridge::new();
        let mgr = Arc::new(qollect_core::core::clipboard_manager::ClipboardManager::new(
            Arc::new(DummyClipboard),
            repo,
            config_repo,
            dir.clone(),
            Arc::new(Mutex::new(AIConfig::default())),
            Arc::new(Mutex::new(None)),
            bridge.as_event_sink(),
        ));
        let p = QollectPresenter::new(mgr);
        bridge.bind(&p);
        p
    });
    Rig { dir, presenter }
}

#[test]
fn cleanup_policy_validation_enforces_bounds_and_persists_valid_values() {
    let rig = build_rig();
    let rt = ensure_rt();
    let settings = rig.presenter.settings();
    let base = settings.load_snapshot_sync().general;

    rt.block_on(async {
        assert!(settings.validate_and_save_cleanup_policy_async(base.clone(), "0".into(), "30".into()).await.is_err());
        assert!(settings.validate_and_save_cleanup_policy_async(base.clone(), "abc".into(), "30".into()).await.is_err());
        assert!(settings.validate_and_save_cleanup_policy_async(base.clone(), "500".into(), "0".into()).await.is_err());
        assert!(settings.validate_and_save_cleanup_policy_async(base.clone(), "500".into(), "9999".into()).await.is_err());

        let saved = settings
            .validate_and_save_cleanup_policy_async(base, "1200".into(), "45".into())
            .await
            .expect("valid cleanup policy");
        assert_eq!(saved.cleanup_max_items, 1200);
        assert_eq!(saved.cleanup_max_age_days, 45);
    });
    let reloaded = settings.load_snapshot_sync().general;
    assert_eq!(reloaded.cleanup_max_items, 1200);
    assert_eq!(reloaded.cleanup_max_age_days, 45);
}

#[test]
fn ai_secret_mask_preservation_and_multi_provider_isolation() {
    let rig = build_rig();
    let rt = ensure_rt();
    let settings = rig.presenter.settings();

    rt.block_on(async {
        let (sf, _) = settings
            .save_or_test_ai_async(
                AiSaveRequest {
                    enabled: true,
                    provider: AiProviderKind::SiliconFlow,
                    custom_base_url: String::new(),
                    api_key_input: "sk-sf-secret".to_string(),
                    model_input: String::new(),
                },
                false,
            )
            .await
            .unwrap();
        assert!(sf.has_api_key);
        assert_eq!(sf.model, AiProviderKind::SiliconFlow.default_model());

        let (oa, _) = settings
            .save_or_test_ai_async(
                AiSaveRequest {
                    enabled: true,
                    provider: AiProviderKind::OpenAI,
                    custom_base_url: String::new(),
                    api_key_input: "sk-openai-secret".to_string(),
                    model_input: "gpt-4o-mini".to_string(),
                },
                false,
            )
            .await
            .unwrap();
        assert!(oa.has_api_key);
        assert!(oa.profile_for(AiProviderKind::SiliconFlow).unwrap().has_api_key);

        // Blank or sentinel mask preserves existing target provider key without clobbering others.
        let (sf_keep, _) = settings
            .save_or_test_ai_async(
                AiSaveRequest {
                    enabled: true,
                    provider: AiProviderKind::SiliconFlow,
                    custom_base_url: String::new(),
                    api_key_input: SECRET_MASK_SENTINEL.to_string(),
                    model_input: "Qwen/Qwen2.5-14B-Instruct".to_string(),
                },
                false,
            )
            .await
            .unwrap();
        assert!(sf_keep.has_api_key);
        assert_eq!(sf_keep.model, "Qwen/Qwen2.5-14B-Instruct");
        let stored = rig.presenter.manager().load_ai_config().await.unwrap();
        assert_eq!(stored.get_current_api_key(), "sk-sf-secret");
        assert!(
            sf_keep
                .profile_for(AiProviderKind::OpenAI)
                .unwrap()
                .has_api_key
        );
    });
}

#[test]
fn collector_enforces_https_and_preserves_masked_token() {
    let rig = build_rig();
    let rt = ensure_rt();
    let settings = rig.presenter.settings();

    rt.block_on(async {
        let err = settings
            .save_or_test_collector_async(
                CollectorSaveRequest {
                    enabled: true,
                    endpoint_input: "http://remote.example.com/v1/clipboard-events".to_string(),
                    token_input: "tok-123".to_string(),
                },
                false,
            )
            .await
            .unwrap_err();
        assert!(err.localized(crate::i18n::Locale::EnUs).contains("HTTPS"));

        let (saved, _) = settings
            .save_or_test_collector_async(
                CollectorSaveRequest {
                    enabled: true,
                    endpoint_input: "https://collector.example.com/ingest".to_string(),
                    token_input: "tok-secret".to_string(),
                },
                false,
            )
            .await
            .unwrap();
        assert!(saved.has_token);

        let (kept, _) = settings
            .save_or_test_collector_async(
                CollectorSaveRequest {
                    enabled: true,
                    endpoint_input: "https://collector.example.com/ingest/".to_string(),
                    token_input: String::new(),
                },
                false,
            )
            .await
            .unwrap();
        assert!(kept.has_token);
        let stored = rig.presenter.manager().load_collector_config().await.unwrap();
        assert_eq!(stored.token, "tok-secret");
        assert_eq!(stored.endpoint, "https://collector.example.com/ingest");
    });
}

#[test]
fn general_settings_save_updates_sensitive_flag_and_refreshes_presenter() {
    let rig = build_rig();
    let rt = ensure_rt();
    let settings = rig.presenter.settings();
    let mut dto = settings.load_snapshot_sync().general;
    dto.language = "en-US".to_string();
    dto.ignore_sensitive_clipboard_enabled = false;
    dto.theme_mode = "invalid-mode".to_string();

    let saved = rt.block_on(settings.save_general_async(dto)).unwrap();
    assert_eq!(saved.theme_mode, "system");
    assert!(!saved.ignore_sensitive_clipboard_enabled);
    assert_eq!(rig.presenter.snapshot().language, "en-US");
}

#[test]
fn clear_all_data_scrubs_ui_state_plaintext_and_preserves_layout_prefs() {
    let rig = build_rig();
    let rt = ensure_rt();
    let settings = rig.presenter.settings();
    rig.presenter.update_ui_prefs_async(|prefs| {
        prefs.normal_width = Some(320.0);
        prefs.normal_height = Some(420.0);
        prefs.glass_opacity = Some(0.82);
        prefs.recent_searches = vec!["secret keyword".to_string()];
        prefs.collection_recent_searches = vec!["fav secret".to_string()];
        prefs.quick_note_draft = "unsaved draft".to_string();
    });

    rt.block_on(async {
        settings.clear_all_data_async().await.expect("clear all data");
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    });

    let after = rig.presenter.load_ui_prefs();
    assert_eq!(after.normal_width, Some(320.0));
    assert_eq!(after.normal_height, Some(420.0));
    assert_eq!(after.glass_opacity, Some(0.82));
    assert!(after.recent_searches.is_empty());
    assert!(after.collection_recent_searches.is_empty());
    assert!(after.quick_note_draft.is_empty());

    let persisted: crate::model::UiLayoutPrefs = rt.block_on(async {
        let raw = rig
            .presenter
            .manager()
            .config_repo()
            .load_raw_config_value(crate::model::UI_PREFS_CONFIG_KEY)
            .await
            .unwrap()
            .expect("ui_prefs persisted in SQLite app_config");
        serde_json::from_str(&raw).unwrap()
    });
    assert_eq!(persisted, after);
}

#[test]
fn json_backup_export_and_import_via_settings_presenter() {
    let rig = build_rig();
    let rt = ensure_rt();
    let settings = rig.presenter.settings();
    let backup_file = rig.dir.join("export.json");

    rt.block_on(async {
        let meta = qollect_core::core::models::WindowMetadata {
            source_app: "Editor".to_string(),
            window_title: "note.md".to_string(),
            source_url: Some("https://example.org/docs".to_string()),
            is_self: false,
        };
        let mut item =
            qollect_core::core::models::ClipboardItem::new_text("backup payload".into(), meta);
        item.is_favorite = true;
        rig.presenter.manager().insert_item(&item).await.unwrap();

        let exp = settings
            .export_json_backup_async(backup_file.clone())
            .await
            .unwrap();
        assert_eq!(exp.exported_count, 1);

        settings.clear_all_data_async().await.unwrap();
        assert_eq!(rig.presenter.snapshot().cards.len(), 0);

        let imp = settings.import_json_backup_async(backup_file).await.unwrap();
        assert_eq!(imp.imported_count, 1);
        assert_eq!(imp.storage.active_count, 1);
        assert_eq!(rig.presenter.snapshot().cards.len(), 1);
        assert!(rig.presenter.snapshot().cards[0].is_collection_favorite);
    });
}

#[test]
fn ocr_ai_vision_config_persists_and_refreshes_when_ai_config_updates() {
    let rig = build_rig();
    let rt = ensure_rt();
    let settings = rig.presenter.settings();

    rt.block_on(async {
        // Save AI credentials first so AiVision OCR can reuse them.
        let _ = settings
            .save_or_test_ai_async(
                AiSaveRequest {
                    enabled: true,
                    provider: AiProviderKind::OpenAI,
                    custom_base_url: String::new(),
                    api_key_input: "sk-initial".to_string(),
                    model_input: "gpt-4o-mini".to_string(),
                },
                false,
            )
            .await
            .unwrap();

        let (saved_ocr, _) = settings
            .save_or_test_ocr_async(
                OcrSaveRequest {
                    enabled: true,
                    engine: OcrEngineKind::AiVision,
                    ai_vision_base_url: "https://api.siliconflow.cn/v1/".to_string(),
                    ai_vision_api_key_input: "sk-ocr-secret".to_string(),
                    clear_vision_api_key: false,
                    ai_vision_model: "gpt-4o".to_string(),
                    auto_ocr: true,
                    language: "chi_sim+eng".to_string(),
                },
                false,
            )
            .await
            .unwrap();
        assert_eq!(saved_ocr.engine, OcrEngineKind::AiVision);
        assert_eq!(saved_ocr.ai_vision_base_url, "https://api.siliconflow.cn/v1");
        assert!(saved_ocr.has_vision_api_key);
        assert_eq!(saved_ocr.ai_vision_model, "gpt-4o");

        // Blank / masked API key preserves stored secret
        let (kept_ocr, _) = settings
            .save_or_test_ocr_async(
                OcrSaveRequest {
                    enabled: true,
                    engine: OcrEngineKind::AiVision,
                    ai_vision_base_url: "https://api.siliconflow.cn/v1".to_string(),
                    ai_vision_api_key_input: SECRET_MASK_SENTINEL.to_string(),
                    clear_vision_api_key: false,
                    ai_vision_model: "Qwen/Qwen3-VL-32B-Instruct".to_string(),
                    auto_ocr: true,
                    language: "chi_sim+eng".to_string(),
                },
                false,
            )
            .await
            .unwrap();
        assert!(kept_ocr.has_vision_api_key);
    });

    let reloaded = settings.load_snapshot_sync().ocr;
    assert_eq!(reloaded.engine, OcrEngineKind::AiVision);
    assert_eq!(reloaded.ai_vision_base_url, "https://api.siliconflow.cn/v1");
    assert!(reloaded.has_vision_api_key);
    assert_eq!(reloaded.ai_vision_model, "Qwen/Qwen3-VL-32B-Instruct");

    rt.block_on(async {
        // Updating AI config rebuilds the cached AI Vision OCR service cleanly.
        let _ = settings
            .save_or_test_ai_async(
                AiSaveRequest {
                    enabled: true,
                    provider: AiProviderKind::OpenAI,
                    custom_base_url: String::new(),
                    api_key_input: "sk-rotated".to_string(),
                    model_input: "gpt-4o-mini".to_string(),
                },
                false,
            )
            .await
            .unwrap();
        let stored_ai = rig.presenter.manager().load_ai_config().await.unwrap();
        assert_eq!(stored_ai.get_current_api_key(), "sk-rotated");
        let stored_ocr = rig.presenter.manager().load_ocr_config().await.unwrap();
        assert_eq!(stored_ocr.engine, OcrEngineMode::AiVision);
    });
}

#[test]
fn email_relay_settings_mask_password_preserve_secret_and_validate_encryption() {
    let rig = build_rig();
    let rt = ensure_rt();
    let settings = rig.presenter.settings();

    rt.block_on(async {
        let mut cfg = EmailRelayConfig::default();
        cfg.enabled = true;
        cfg.smtp_host = "smtp.intranet.local".to_string();
        cfg.smtp_port = 465;
        cfg.encryption = "tls".to_string();
        cfg.allow_insecure_certs = true;
        cfg.from_address = "me@intranet.local".to_string();
        cfg.password = "smtp-secret-123".to_string();
        cfg.default_recipients = vec!["self@intranet.local".to_string()];

        let (masked, _) = settings.save_or_test_email_async(cfg, false).await.unwrap();
        assert_eq!(
            masked.password,
            qollect_core::email::MASKED_EMAIL_PASSWORD
        );

        // Re-saving with masked password keeps the stored secret intact.
        let mut updated = masked;
        updated.smtp_port = 587;
        updated.encryption = "starttls".to_string();
        let (masked2, _) = settings
            .save_or_test_email_async(updated, false)
            .await
            .unwrap();
        assert_eq!(
            masked2.password,
            qollect_core::email::MASKED_EMAIL_PASSWORD
        );

        let stored = rig
            .presenter
            .manager()
            .load_email_relay_config()
            .await
            .unwrap();
        assert_eq!(stored.password, "smtp-secret-123");
        assert_eq!(stored.smtp_port, 587);
        assert!(stored.allow_insecure_certs);

        // Invalid encryption mode rejected.
        let mut bad = stored;
        bad.encryption = "bogus".to_string();
        assert!(settings.save_or_test_email_async(bad, false).await.is_err());
    });
}

#[test]
fn system_port_orchestrates_autostart_and_hotkey_rollback_and_smtp_helpers() {
    struct MockPort {
        autostart: Mutex<bool>,
        fail_autostart: Mutex<bool>,
        rebound: Mutex<Vec<(bool, String)>>,
        fail_next_rebind: Mutex<bool>,
    }

    impl crate::ports::SystemIntegrationPort for MockPort {
        fn has_native_autostart(&self) -> bool {
            true
        }
        fn is_autostart_enabled(&self) -> bool {
            *self.autostart.lock()
        }
        fn set_autostart(&self, enabled: bool) -> Result<(), String> {
            if *self.fail_autostart.lock() {
                return Err("registry denied".to_string());
            }
            *self.autostart.lock() = enabled;
            Ok(())
        }
        fn parse_and_validate_hotkey(&self, raw: &str) -> Result<String, String> {
            let norm = raw.trim().to_ascii_lowercase();
            if norm == "bad" {
                Err("invalid".to_string())
            } else {
                Ok(norm)
            }
        }
        fn rebind_global_hotkey(&self, enabled: bool, shortcut: &str) -> Result<(), String> {
            let mut fail = self.fail_next_rebind.lock();
            if *fail {
                *fail = false;
                return Err("already registered".to_string());
            }
            self.rebound.lock().push((enabled, shortcut.to_string()));
            Ok(())
        }
    }

    let rig = build_rig();
    let rt = ensure_rt();
    let port = Arc::new(MockPort {
        autostart: Mutex::new(false),
        fail_autostart: Mutex::new(true),
        rebound: Mutex::new(Vec::new()),
        fail_next_rebind: Mutex::new(false),
    });
    rig.presenter.set_system_port(port.clone());
    let settings = rig.presenter.settings();
    let base = settings.load_snapshot_sync().general;

    // Autostart failure leaves DB untouched.
    let res = rt.block_on(settings.toggle_autostart_async(base.clone(), true));
    assert!(res.is_err());
    assert!(!settings.load_snapshot_sync().autostart_actual);

    *port.fail_autostart.lock() = false;
    let saved = rt
        .block_on(settings.toggle_autostart_async(base.clone(), true))
        .unwrap();
    assert!(saved.autostart_enabled);
    assert!(settings.load_snapshot_sync().autostart_actual);

    // Empty / invalid hotkey rejected.
    assert!(
        rt.block_on(settings.apply_hotkey_async(saved.clone(), true, "   ".into()))
            .is_err()
    );
    assert!(
        rt.block_on(settings.apply_hotkey_async(saved.clone(), true, "bad".into()))
            .is_err()
    );

    // Failed OS rebind rolls back to previous hotkey.
    *port.fail_next_rebind.lock() = true;
    assert!(
        rt.block_on(settings.apply_hotkey_async(saved.clone(), true, "ctrl+shift+v".into()))
            .is_err()
    );
    let last = port.rebound.lock().last().cloned();
    assert_eq!(
        last,
        Some((saved.toggle_window_shortcut_enabled, saved.toggle_window_shortcut.clone()))
    );

    // Valid rebind persists normalized hotkey.
    let hk_saved = rt
        .block_on(settings.apply_hotkey_async(saved, true, "CTRL+ALT+Q".into()))
        .unwrap();
    assert_eq!(hk_saved.toggle_window_shortcut, "ctrl+alt+q");

    // Pure SMTP helpers.
    assert_eq!(
        crate::ports::cycle_smtp_encryption("tls", "465"),
        ("starttls", Some("587"))
    );
    assert_eq!(
        crate::ports::cycle_smtp_encryption("starttls", "587"),
        ("none", Some("25"))
    );
    assert_eq!(
        crate::ports::cycle_smtp_encryption("none", "2525"),
        ("tls", None)
    );
    let mut base_em = EmailRelayConfig::default();
    base_em.password = "keep-me".to_string();
    let merged = crate::ports::build_merged_email_relay_config(
        &base_em,
        true,
        false,
        " smtp.local ",
        "587",
        "starttls",
        " user ",
        "",
        " a@b.c ",
        "x@y.z；m@n.o",
        false,
    );
    assert_eq!(merged.password, "keep-me");
    assert_eq!(merged.smtp_host, "smtp.local");
    assert_eq!(merged.smtp_port, 587);
    assert_eq!(merged.default_recipients, vec!["x@y.z", "m@n.o"]);
}

#[test]
fn load_snapshot_async_and_nondisplay_general_save_skips_stream_reload() {
    let rig = build_rig();
    let rt = ensure_rt();
    let settings = rig.presenter.settings();

    let mut base = rt.block_on(settings.load_snapshot_async()).general;
    base.language = "zh-CN".to_string();
    base.filter_noise_digits_enabled = true;
    rt.block_on(settings.save_general_async(base.clone())).unwrap();

    let async_snap = rt.block_on(settings.load_snapshot_async());
    assert_eq!(async_snap.general.language, "zh-CN");
    assert!(async_snap.general.filter_noise_digits_enabled);

    let rev_before = rig.presenter.snapshot().revision;
    let mut toggle_only = async_snap.general;
    toggle_only.filter_noise_digits_enabled = false;
    rt.block_on(settings.save_general_async(toggle_only.clone())).unwrap();
    assert_eq!(
        rig.presenter.snapshot().revision,
        rev_before,
        "non-display toggle must not reload stream or bump presenter revision"
    );

    let mut lang_change = toggle_only;
    lang_change.language = "en-US".to_string();
    rt.block_on(settings.save_general_async(lang_change)).unwrap();
    assert!(rig.presenter.snapshot().revision > rev_before);
    assert_eq!(rig.presenter.snapshot().language, "en-US");
}

#[test]
fn ui_scale_pct_normalizes_steps_persists_and_survives_clear_all_data() {
    use crate::{DEFAULT_UI_SCALE_PCT, UI_SCALE_PRESETS, normalize_ui_scale_pct, step_ui_scale_pct};

    assert_eq!(UI_SCALE_PRESETS, [90, 100, 115, 125, 135]);
    assert_eq!(normalize_ui_scale_pct(0), 90);
    assert_eq!(normalize_ui_scale_pct(90), 90);
    assert_eq!(normalize_ui_scale_pct(95), 100);
    assert_eq!(normalize_ui_scale_pct(108), 115);
    assert_eq!(normalize_ui_scale_pct(120), 125);
    assert_eq!(normalize_ui_scale_pct(130), 135);
    assert_eq!(normalize_ui_scale_pct(250), 135);

    assert_eq!(step_ui_scale_pct(90, -1), 90);
    assert_eq!(step_ui_scale_pct(90, 1), 100);
    assert_eq!(step_ui_scale_pct(100, 1), 115);
    assert_eq!(step_ui_scale_pct(115, 1), 125);
    assert_eq!(step_ui_scale_pct(125, 1), 135);
    assert_eq!(step_ui_scale_pct(135, 1), 135);
    assert_eq!(step_ui_scale_pct(135, -1), 125);

    let rig = build_rig();
    let rt = ensure_rt();
    let settings = rig.presenter.settings();

    assert_eq!(rig.presenter.snapshot().ui_scale_pct, DEFAULT_UI_SCALE_PCT);
    let saved = rt.block_on(settings.set_ui_scale_pct_async(122));
    assert_eq!(saved, 125);
    assert_eq!(rig.presenter.snapshot().ui_scale_pct, 125);
    assert_eq!(rig.presenter.load_ui_prefs().ui_scale_pct, Some(125));
    assert_eq!(rt.block_on(settings.load_snapshot_async()).ui_scale_pct, 125);

    rt.block_on(settings.clear_all_data_async()).unwrap();
    assert_eq!(
        rig.presenter.load_ui_prefs().ui_scale_pct,
        Some(125),
        "clearing clipboard data must preserve persisted UI scale preference"
    );
}
