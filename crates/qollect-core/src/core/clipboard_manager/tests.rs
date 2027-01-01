    use super::*;
    use crate::platform::clipboard_trait::ClipboardCallback;
    use std::path::Path;

    fn make_state() -> Arc<Mutex<ClipboardTransitionState>> {
        Arc::new(Mutex::new(ClipboardTransitionState::default()))
    }

    #[test]
    fn suppresses_short_rollback_duplicate_for_a_b_a_pattern() {
        let state = make_state();

        let first = ClipboardManager::analyze_clipboard_transition_at(&state, "hash-a", 10_000);
        assert!(!first.suppress_rollback_duplicate);

        let second = ClipboardManager::analyze_clipboard_transition_at(&state, "hash-b", 10_120);
        assert!(!second.suppress_rollback_duplicate);

        let third = ClipboardManager::analyze_clipboard_transition_at(&state, "hash-a", 10_260);
        assert!(third.suppress_rollback_duplicate);
    }

    #[test]
    fn does_not_suppress_late_return_to_previous_hash() {
        let state = make_state();

        ClipboardManager::analyze_clipboard_transition_at(&state, "hash-a", 30_000);
        ClipboardManager::analyze_clipboard_transition_at(&state, "hash-b", 30_120);

        let third = ClipboardManager::analyze_clipboard_transition_at(&state, "hash-a", 31_500);
        assert!(!third.suppress_rollback_duplicate);
    }

    #[test]
    fn test_identifies_routine_micro_text_as_noise() {
        // 1~2 chars of routine numbers, letters, Chinese words, and punctuation
        assert!(ClipboardManager::is_disposable_micro_noise("1"));
        assert!(ClipboardManager::is_disposable_micro_noise("42"));
        assert!(ClipboardManager::is_disposable_micro_noise("a"));
        assert!(ClipboardManager::is_disposable_micro_noise("ok"));
        assert!(ClipboardManager::is_disposable_micro_noise("id"));
        assert!(ClipboardManager::is_disposable_micro_noise("好"));
        assert!(ClipboardManager::is_disposable_micro_noise("收到"));
        assert!(ClipboardManager::is_disposable_micro_noise("，"));
        assert!(ClipboardManager::is_disposable_micro_noise("。"));
        assert!(ClipboardManager::is_disposable_micro_noise("  42  "));
    }

    #[test]
    fn test_preserves_special_symbols_and_emoji() {
        // Special symbols, math, arrows, currencies, and emojis should NEVER be filtered
        assert!(!ClipboardManager::is_disposable_micro_noise("✓"));
        assert!(!ClipboardManager::is_disposable_micro_noise("→"));
        assert!(!ClipboardManager::is_disposable_micro_noise("★"));
        assert!(!ClipboardManager::is_disposable_micro_noise("℃"));
        assert!(!ClipboardManager::is_disposable_micro_noise("🔥"));
        assert!(!ClipboardManager::is_disposable_micro_noise("¥"));
        assert!(!ClipboardManager::is_disposable_micro_noise("￥"));
        assert!(!ClipboardManager::is_disposable_micro_noise("€"));
        assert!(!ClipboardManager::is_disposable_micro_noise("π"));
    }

    #[test]
    fn test_identifies_isolated_verification_and_port_digits_as_noise() {
        // 3~6 pure isolated digits without context (verification codes, OTP, ports)
        assert!(ClipboardManager::is_disposable_micro_noise("123"));
        assert!(ClipboardManager::is_disposable_micro_noise("4829"));
        assert!(ClipboardManager::is_disposable_micro_noise("8080"));
        assert!(ClipboardManager::is_disposable_micro_noise("849201"));
        assert!(ClipboardManager::is_disposable_micro_noise(" 999999 "));
    }

    #[test]
    fn test_preserves_meaningful_longer_digits_and_contextual_text() {
        // Critical assets and contextual strings must be preserved
        assert!(!ClipboardManager::is_disposable_micro_noise("13800138000")); // Mobile phone
        assert!(!ClipboardManager::is_disposable_micro_noise("123456789012")); // Express tracking
        assert!(!ClipboardManager::is_disposable_micro_noise("12345678")); // 8 digits
        assert!(!ClipboardManager::is_disposable_micro_noise("价格 100")); // Contextual
        assert!(!ClipboardManager::is_disposable_micro_noise("端口 8080")); // Contextual
        assert!(!ClipboardManager::is_disposable_micro_noise("v1.2")); // Version
        assert!(!ClipboardManager::is_disposable_micro_noise("#8080")); // Hash / color
        assert!(!ClipboardManager::is_disposable_micro_noise("你好世界")); // Normal text
    }

    #[test]
    fn test_is_cleaner_text_variant() {
        // Dirty text with accidental outer spaces should be upgraded to clean text
        assert!(ClipboardManager::is_cleaner_text_variant("  hello  ", "hello"));
        assert!(ClipboardManager::is_cleaner_text_variant("\nhello\n", "hello"));
        assert!(ClipboardManager::is_cleaner_text_variant("  hello", "hello"));
        assert!(ClipboardManager::is_cleaner_text_variant("hello  ", "hello"));
        assert!(ClipboardManager::is_cleaner_text_variant("   hello   ", " hello "));

        // Identical text is not a cleaner variant
        assert!(!ClipboardManager::is_cleaner_text_variant("hello", "hello"));
        assert!(!ClipboardManager::is_cleaner_text_variant("  hello  ", "  hello  "));

        // Different core text is NOT a cleaner variant
        assert!(!ClipboardManager::is_cleaner_text_variant("hello", "world"));
        assert!(!ClipboardManager::is_cleaner_text_variant("  hello  ", "world"));

        // More dirty text should NOT replace clean text
        assert!(!ClipboardManager::is_cleaner_text_variant("hello", "  hello  "));
    }

    #[test]
    fn test_should_apply_ai_title() {
        // 1. Natural Chinese memos: >= 10 CJK chars allowed, < 10 chars rejected
        assert!(ClipboardManager::should_apply_ai_title("明天下午三点和张三开会确认合同"));
        assert!(ClipboardManager::should_apply_ai_title("这是一个非常重要的系统架构备忘录"));
        assert!(!ClipboardManager::should_apply_ai_title("好的收到"));
        assert!(!ClipboardManager::should_apply_ai_title("你好世界"));

        // 2. Code snippets: Multi-line (>= 3 lines) or structural defs allowed
        let multi_line_code = "let a = 1;\nlet b = 2;\nprintln!(\"{}\", a + b);";
        assert!(ClipboardManager::should_apply_ai_title(multi_line_code));

        let func_def = "def calculate_tax(amount): return amount * 0.2";
        assert!(ClipboardManager::should_apply_ai_title(func_def));

        let sql_query = "SELECT u.id, u.name FROM users u WHERE u.active = 1";
        assert!(ClipboardManager::should_apply_ai_title(sql_query));

        // Trivial single-line code statements: rejected to prevent noisy titles
        assert!(!ClipboardManager::should_apply_ai_title("const [x, setX] = useState(0);"));
        assert!(!ClipboardManager::should_apply_ai_title("import React from 'react';"));
        assert!(!ClipboardManager::should_apply_ai_title("console.log(data);"));

        // 3. URLs and file paths: rejected (have canonical metadata)
        assert!(!ClipboardManager::should_apply_ai_title("https://github.com/zongqir/qollector"));
        assert!(!ClipboardManager::should_apply_ai_title("/usr/local/bin/python3"));

        // 4. Pure numbers or non-letter noise: rejected
        assert!(!ClipboardManager::should_apply_ai_title("123456789012345678901234567890"));
    }

    #[test]
    fn test_should_trigger_ai_enrichment_and_sensitive_guard() {
        // Sensitive credentials must be blocked from AI enrichment
        assert!(ClipboardManager::is_sensitive_credential_candidate("-----BEGIN RSA PRIVATE KEY-----\nMIIEow..."));
        assert!(ClipboardManager::is_sensitive_credential_candidate("eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9..."));
        assert!(ClipboardManager::is_sensitive_credential_candidate("AKIAIOSFODNN7EXAMPLE"));
        assert!(ClipboardManager::is_sensitive_credential_candidate("ghp_1234567890abcdefghijklmnopqrstuvwxyz"));
        assert!(ClipboardManager::is_sensitive_credential_candidate("Bearer secret-token-xyz"));

        // Sensitive credentials reject trigger
        assert!(!ClipboardManager::should_trigger_ai_enrichment("-----BEGIN RSA PRIVATE KEY-----\nMIIEow..."));
        assert!(!ClipboardManager::should_trigger_ai_enrichment("Bearer secret-token-xyz-12345678901234567890"));

        // Meaningful content triggers enrichment
        assert!(ClipboardManager::should_trigger_ai_enrichment("明天下午三点和张三开会确认合同"));
        let func_def = "def calculate_tax(amount): return amount * 0.2";
        assert!(ClipboardManager::should_trigger_ai_enrichment(func_def));

        // Short / noise content rejects trigger
        assert!(!ClipboardManager::should_trigger_ai_enrichment("好的"));
        assert!(!ClipboardManager::should_trigger_ai_enrichment("8080"));
    }

    struct DummyClipboard;

    #[async_trait::async_trait]
    impl PlatformClipboard for DummyClipboard {
        fn register_listener(&self, _callback: ClipboardCallback) -> Result<(), ClipboardError> {
            Ok(())
        }
        async fn get_content(&self) -> Result<ClipboardContent, ClipboardError> {
            Err(ClipboardError::UnsupportedType)
        }
        async fn set_content(&self, _content: ClipboardContent) -> Result<(), ClipboardError> {
            Ok(())
        }
        fn get_active_window_info(&self) -> Result<WindowMetadata, ClipboardError> {
            Ok(WindowMetadata {
                source_app: "Test".to_string(),
                window_title: "Test".to_string(),
                source_url: None,
                is_self: false,
            })
        }
        async fn clear(&self) -> Result<(), ClipboardError> {
            Ok(())
        }
    }

    async fn build_test_manager(root: &Path) -> ClipboardManager {
        std::fs::create_dir_all(root).unwrap();
        let db_path = root.join("qollect.db");
        let repo = ClipboardRepository::new(db_path).await.unwrap();
        let config_repo = Arc::new(ConfigRepository::new(repo.pool().clone()));
        ClipboardManager::new(
            Arc::new(DummyClipboard),
            repo,
            config_repo,
            root.to_path_buf(),
            Arc::new(Mutex::new(AIConfig::default())),
            Arc::new(Mutex::new(None)),
            crate::events::noop_event_sink(),
        )
    }

    #[test]
    fn cleanup_image_files_handles_relative_legacy_and_blocks_traversal() {
        let root = std::env::temp_dir().join(format!("qollect_img_clean_{}", uuid::Uuid::new_v4()));
        let image_dir = root.join("images");
        std::fs::create_dir_all(&image_dir).unwrap();

        let f_orig = image_dir.join("orig.png");
        let f_thumb = image_dir.join("thumb.png");
        let f_raw = image_dir.join("raw.png");
        let f_legacy_thumb = image_dir.join("legacy_thumb.png");
        let outside = root.join("outside.png");
        for f in [&f_orig, &f_thumb, &f_raw, &f_legacy_thumb, &outside] {
            std::fs::write(f, b"png").unwrap();
        }

        let json = serde_json::json!({
            "original": "orig.png",
            "thumbnail": f_thumb.to_string_lossy().to_string(),
            "raw": "raw.png",
            "thumb": "legacy_thumb.png",
        })
        .to_string();
        ClipboardManager::cleanup_image_files(&image_dir, "image", Some(&json));
        assert!(!f_orig.exists());
        assert!(!f_thumb.exists());
        assert!(!f_raw.exists());
        assert!(!f_legacy_thumb.exists());

        let traversal = serde_json::json!({
            "original": "../outside.png",
            "raw": outside.to_string_lossy().to_string(),
        })
        .to_string();
        ClipboardManager::cleanup_image_files(&image_dir, "image", Some(&traversal));
        assert!(outside.exists(), "files outside image_dir must never be deleted");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn save_image_copy_to_downloads_rejects_out_of_bounds_paths() {
        let root = std::env::temp_dir().join(format!("qollect_img_sec_{}", uuid::Uuid::new_v4()));
        let manager = build_test_manager(&root).await;

        let outside_img = root.join("outside_secret.png");
        std::fs::write(&outside_img, b"secret").unwrap();

        assert!(manager
            .save_image_copy_to_downloads(&outside_img.to_string_lossy())
            .is_err());
        assert!(manager
            .save_image_copy_to_downloads("../outside_secret.png")
            .is_err());

        manager.prepare_shutdown().await;
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn dedupe_metadata_merge_zero_width_cleanup_file_hash_and_rdp_guard() {
        let existing = serde_json::json!({
            "source_app": "Notepad.exe",
            "window_title": "draft.txt",
            "card_bg": "sky",
            "naming": { "title": "Custom AI Title" }
        })
        .to_string();
        let incoming = WindowMetadata {
            source_app: "Chrome.exe".into(),
            window_title: "API Docs".into(),
            source_url: Some("https://docs.example.com/ref".into()),
            is_self: false,
        };
        let merged = ClipboardManager::merge_duplicate_metadata(Some(&existing), &incoming)
            .expect("metadata should update on fresh source/url");
        let parsed: serde_json::Value = serde_json::from_str(&merged).unwrap();
        assert_eq!(parsed["source_app"], "Chrome.exe");
        assert_eq!(parsed["window_title"], "API Docs");
        assert_eq!(parsed["source_url"], "https://docs.example.com/ref");
        assert_eq!(parsed["card_bg"], "sky");
        assert_eq!(parsed["naming"]["title"], "Custom AI Title");

        // Zero-width and CRLF variants are recognized as dirtier than clean copies.
        assert!(ClipboardManager::is_cleaner_text_variant(
            "hello\u{200B}\u{FEFF}",
            "hello"
        ));
        assert!(ClipboardManager::is_cleaner_text_variant(
            "line1\r\nline2",
            "line1\nline2"
        ));
        assert!(!ClipboardManager::is_cleaner_text_variant(
            "hello",
            "hello\u{200B}"
        ));

        // Multi-file path hash is order- and case-insensitive.
        assert_eq!(
            ClipboardItem::calculate_file_paths_hash("C:\\Docs\\A.pdf\nC:\\Docs\\B.pdf"),
            ClipboardItem::calculate_file_paths_hash("c:/docs/b.pdf\nC:\\docs\\a.pdf\\")
        );

        // Remote desktop prefix cleanup guard excludes local desktop apps.
        assert!(crate::core::content_policy::is_remote_desktop_source("mstsc.exe"));
        assert!(crate::core::content_policy::is_remote_desktop_source("ToDesk.exe"));
        assert!(!crate::core::content_policy::is_remote_desktop_source("Code.exe"));
        assert!(!crate::core::content_policy::is_remote_desktop_source("Chrome.exe"));

        // Image file integrity check flags deleted original/thumbnail files.
        let root = std::env::temp_dir().join(format!("qollect_img_intact_{}", uuid::Uuid::new_v4()));
        let img_dir = root.join("images");
        std::fs::create_dir_all(&img_dir).unwrap();
        let orig = img_dir.join("a.png");
        let thumb = img_dir.join("a_thumb.png");
        std::fs::write(&orig, b"png").unwrap();
        std::fs::write(&thumb, b"png").unwrap();
        let paths_json = serde_json::json!({
            "original": orig.to_string_lossy().to_string(),
            "thumbnail": thumb.to_string_lossy().to_string(),
        })
        .to_string();
        assert!(ClipboardManager::are_image_files_intact(&img_dir, Some(&paths_json)));
        let _ = std::fs::remove_file(&orig);
        assert!(!ClipboardManager::are_image_files_intact(&img_dir, Some(&paths_json)));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn copy_to_clipboard_restores_rich_formats_and_plain_copy_or_edit_strips_them() {
        use crate::core::models::RichClipboardPayload;

        struct RecordingClipboard {
            writes: Arc<Mutex<Vec<ClipboardContent>>>,
        }
        #[async_trait::async_trait]
        impl PlatformClipboard for RecordingClipboard {
            fn register_listener(&self, _callback: ClipboardCallback) -> Result<(), ClipboardError> {
                Ok(())
            }
            async fn get_content(&self) -> Result<ClipboardContent, ClipboardError> {
                Ok(ClipboardContent::Text(String::new()))
            }
            async fn set_content(&self, content: ClipboardContent) -> Result<(), ClipboardError> {
                self.writes.lock().push(content);
                Ok(())
            }
            fn get_active_window_info(&self) -> Result<WindowMetadata, ClipboardError> {
                Ok(WindowMetadata {
                    source_app: "Test".to_string(),
                    window_title: "Test".to_string(),
                    source_url: None,
                    is_self: false,
                })
            }
            async fn clear(&self) -> Result<(), ClipboardError> {
                Ok(())
            }
        }

        let root = std::env::temp_dir().join(format!("qollect_rich_mgr_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let writes = Arc::new(Mutex::new(Vec::new()));
        let repo = ClipboardRepository::new(root.join("qollect.db")).await.unwrap();
        let config_repo = Arc::new(ConfigRepository::new(repo.pool().clone()));

        let mut item = ClipboardItem::new_text(
            "Bold Heading".to_string(),
            WindowMetadata {
                source_app: "WINWORD.EXE".to_string(),
                window_title: "Doc1".to_string(),
                source_url: None,
                is_self: false,
            },
        );
        item.metadata = crate::core::item_metadata::metadata_with_rich_format(
            item.metadata.as_deref(),
            true,
        );
        repo.insert(&item).await.unwrap();
        let rich = RichClipboardPayload {
            html: Some(
                b"Version:0.9\r\nStartHTML:00000097\r\nEndHTML:00000160\r\n<b>Bold Heading</b>"
                    .to_vec(),
            ),
            rtf: Some(b"{\\rtf1\\ansi \\b Bold Heading\\b0}".to_vec()),
        };
        assert!(repo.save_rich_format(&item.id, &rich).await.unwrap());

        let manager = ClipboardManager::new(
            Arc::new(RecordingClipboard {
                writes: Arc::clone(&writes),
            }),
            repo,
            config_repo,
            root.clone(),
            Arc::new(Mutex::new(AIConfig::default())),
            Arc::new(Mutex::new(None)),
            crate::events::noop_event_sink(),
        );

        // 1) Normal paste writes RichText with exact HTML & RTF bytes.
        manager.copy_to_clipboard_ext(&item, true).await.unwrap();
        {
            let recorded = writes.lock();
            assert_eq!(recorded.len(), 1);
            match &recorded[0] {
                ClipboardContent::RichText { plain, rich: out } => {
                    assert_eq!(plain, "Bold Heading");
                    assert_eq!(out, &rich);
                }
                other => panic!("expected RichText write, got {:?}", other),
            }
        }

        // 2) Shift+Enter plain-text copy writes pure Text.
        manager.copy_plain_text("Bold Heading").await.unwrap();
        {
            let recorded = writes.lock();
            assert!(matches!(&recorded[1], ClipboardContent::Text(t) if t == "Bold Heading"));
        }

        // 3) After editing plain text, normal paste MUST fall back to edited plain text only.
        let mut edited = item.clone();
        edited.content = Some("Plain Edited".to_string());
        edited.content_updated = true;
        manager.update_item(&edited).await.unwrap();
        let latest = manager.get_item_by_id(&item.id).await.unwrap().unwrap();
        manager.copy_to_clipboard_ext(&latest, true).await.unwrap();
        {
            let recorded = writes.lock();
            assert!(matches!(&recorded[2], ClipboardContent::Text(t) if t == "Plain Edited"));
        }

        manager.prepare_shutdown().await;
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn ingest_dropped_files_promotes_image_and_blocks_self_drop_and_unc() {
        struct NoopDropClipboard;
        #[async_trait::async_trait]
        impl PlatformClipboard for NoopDropClipboard {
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
                    source_app: "Test".to_string(),
                    window_title: "Test".to_string(),
                    source_url: None,
                    is_self: false,
                })
            }
            async fn clear(&self) -> Result<(), ClipboardError> {
                Ok(())
            }
        }

        let root = std::env::temp_dir().join(format!(
            "qollect_drop_in_test_{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let repo = ClipboardRepository::new(root.join("qollect.db"))
            .await
            .unwrap();
        let config_repo = Arc::new(ConfigRepository::new(repo.pool().clone()));
        let manager = ClipboardManager::new(
            Arc::new(NoopDropClipboard),
            repo,
            config_repo,
            root.clone(),
            Arc::new(Mutex::new(AIConfig::default())),
            Arc::new(Mutex::new(None)),
            crate::events::noop_event_sink(),
        );

        // External 2x2 PNG outside Qollect's image_dir -> promoted to native `image` item.
        let ext_dir = std::env::temp_dir().join(format!(
            "qollect_drop_ext_{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&ext_dir).unwrap();
        let ext_png = ext_dir.join("dropped.png");
        let img = image::RgbaImage::from_pixel(2, 2, image::Rgba([0x0F, 0x76, 0x6E, 0xFF]));
        img.save(&ext_png).unwrap();

        // File inside Qollect's own `image_dir` (self-drop) & remote UNC must be ignored.
        let self_png = manager.image_dir().join("managed.png");
        img.save(&self_png).unwrap();
        assert_eq!(
            manager
                .ingest_dropped_files(vec![
                    self_png,
                    PathBuf::from(r"\\attacker\share\evil.png"),
                ])
                .await
                .unwrap(),
            0
        );

        assert_eq!(
            manager.ingest_dropped_files(vec![ext_png.clone()]).await.unwrap(),
            1
        );
        let items = manager.get_recent(10).await.unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].type_, "image");

        manager.prepare_shutdown().await;
        let _ = std::fs::remove_dir_all(&ext_dir);
        let _ = std::fs::remove_dir_all(&root);
    }
