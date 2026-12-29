    use super::*;
    use crate::core::models::SearchFilters;
    use std::sync::atomic::AtomicU64;
    use crate::core::models::WindowMetadata;

    fn test_metadata(app: &str) -> WindowMetadata {
        WindowMetadata {
            source_app: app.to_string(),
            window_title: "Test Window".to_string(),
            source_url: None,
            is_self: false,
        }
    }

    #[tokio::test]
    async fn migrates_searches_isolates_favorite_vs_pinned_and_cleans_up_transactionally() {
        let db_path = std::env::temp_dir().join(format!(
            "qollect_repo_integration_{}.db",
            uuid::Uuid::new_v4()
        ));

        let repo = ClipboardRepository::new(db_path.clone())
            .await
            .expect("repository should initialize and migrate to v10");

        let mut old_plain = ClipboardItem::new_text(
            "过期普通文本 alpha".to_string(),
            test_metadata("Notepad.exe"),
        );
        old_plain.created_at = chrono::Utc::now().timestamp() - 10 * 86400;
        old_plain.updated_at = old_plain.created_at;

        let mut old_favorite = ClipboardItem::new_text(
            "重要收藏文本 剪贴板检索".to_string(),
            test_metadata("Chrome.exe"),
        );
        old_favorite.created_at = chrono::Utc::now().timestamp() - 30 * 86400;
        old_favorite.updated_at = old_favorite.created_at;
        old_favorite.is_favorite = true;

        repo.insert(&old_plain).await.unwrap();
        repo.insert(&old_favorite).await.unwrap();

        // Integrity check
        let (ok, msg) = repo.run_quick_check().await.unwrap();
        assert!(ok, "quick_check failed: {msg}");

        // Favorite filter during search
        let fav_results = repo
            .search(
                "剪贴板检索",
                &SearchFilters {
                    is_favorite: Some(true),
                    ..Default::default()
                },
                20,
            )
            .await
            .unwrap();
        assert_eq!(fav_results.len(), 1);
        assert_eq!(fav_results[0].id, old_favorite.id);

        // Cleanup deletes aged unprotected item but preserves favorite item
        let deleted = repo.cleanup_expired_items(100, 7).await.unwrap();
        assert_eq!(deleted.len(), 1);
        assert_eq!(deleted[0].id, old_plain.id);

        assert!(repo.find_by_id(&old_plain.id).await.unwrap().is_none());
        assert!(repo.find_by_id(&old_favorite.id).await.unwrap().is_some());

        // Wildcard & quote safety test: searching literal "100%" or "O'Brien" must not over-match or error
        let mut wildcard_item = ClipboardItem::new_text(
            "discount 100% off for O'Brien_test".to_string(),
            test_metadata("Chrome.exe"),
        );
        wildcard_item.tags = Some(serde_json::json!(["promo_100%"]).to_string());
        let distractor_item = ClipboardItem::new_text(
            "discount 1000 off for OBrienXtest".to_string(),
            test_metadata("Chrome.exe"),
        );
        repo.insert(&wildcard_item).await.unwrap();
        repo.insert(&distractor_item).await.unwrap();

        let tag_hits = repo
            .search(
                "",
                &SearchFilters {
                    tag_filter: Some(vec!["promo_100%".to_string()]),
                    ..Default::default()
                },
                20,
            )
            .await
            .unwrap();
        assert_eq!(tag_hits.len(), 1);
        assert_eq!(tag_hits[0].id, wildcard_item.id);

        // Regression test: update_duplicate_text_content must execute cleanly
        repo.update_duplicate_text_content(&wildcard_item.id, "cleaned duplicate content")
            .await
            .expect("update_duplicate_text_content should succeed");
        let after_dup = repo.find_by_id(&wildcard_item.id).await.unwrap().unwrap();
        assert_eq!(after_dup.content.as_deref(), Some("cleaned duplicate content"));

        // Regression test: update() with content_updated=true recomputes content_hash
        let mut edited = after_dup.clone();
        edited.content = Some("edited unique body".to_string());
        edited.content_updated = true;
        repo.update(&edited).await.unwrap();
        let edited_hash = ClipboardItem::calculate_text_hash("edited unique body");
        let found_by_new_hash = repo.find_by_hash(&edited_hash).await.unwrap();
        assert_eq!(
            found_by_new_hash.as_ref().map(|i| i.id.as_str()),
            Some(wildcard_item.id.as_str())
        );

        // Regression test: update_metadata_only re-indexes FTS for AI & link-preview titles
        let meta_with_title = serde_json::json!({
            "source_app": "Chrome.exe",
            "window_title": "Test",
            "naming": { "title": "QuantumBridgeSearchToken" },
            "link_preview": { "title": "WebPageTitleNeedle", "url": "https://example.com" },
        })
        .to_string();
        repo.update_metadata_only(&wildcard_item.id, &meta_with_title)
            .await
            .unwrap();
        let meta_hits = repo
            .search("QuantumBridgeSearchToken", &SearchFilters::default(), 10)
            .await
            .unwrap();
        assert_eq!(meta_hits.len(), 1);
        assert_eq!(meta_hits[0].id, wildcard_item.id);
        let link_hits = repo
            .search("WebPageTitleNeedle", &SearchFilters::default(), 10)
            .await
            .unwrap();
        assert_eq!(link_hits.len(), 1);
        assert_eq!(link_hits[0].id, wildcard_item.id);

        // Regression test: punctuation-bearing FTS queries (foo-bar, v0.7.15, C++) match cleanly
        let punct_item = ClipboardItem::new_text(
            "Release foo-bar v0.7.15 built with C++".to_string(),
            test_metadata("Code.exe"),
        );
        repo.insert(&punct_item).await.unwrap();
        assert!(repo
            .search("foo-bar", &SearchFilters::default(), 10)
            .await
            .unwrap()
            .iter()
            .any(|i| i.id == punct_item.id));
        assert!(repo
            .search("v0.7.15", &SearchFilters::default(), 10)
            .await
            .unwrap()
            .iter()
            .any(|i| i.id == punct_item.id));

        // Regression test: FTS v8 indexes tags (including stripped AI: tags), search_ids returns
        // lightweight IDs only, and superseded search_generation cancels cleanly.
        let mut tagged_item = ClipboardItem::new_text(
            "plain body without tag word".to_string(),
            test_metadata("Chrome.exe"),
        );
        tagged_item.tags = Some(serde_json::json!(["SprintAlpha", "AI:性能分析"]).to_string());
        tagged_item.is_favorite = true;
        repo.insert(&tagged_item).await.unwrap();

        let tag_keyword_hits = repo
            .search("SprintAlpha", &SearchFilters::default(), 10)
            .await
            .unwrap();
        assert!(tag_keyword_hits.iter().any(|i| i.id == tagged_item.id));

        let ai_tag_keyword_hits = repo
            .search("性能分析", &SearchFilters::default(), 10)
            .await
            .unwrap();
        assert!(ai_tag_keyword_hits.iter().any(|i| i.id == tagged_item.id));

        let fav_ids = repo
            .search_ids(
                "SprintAlpha",
                &SearchFilters {
                    is_favorite: Some(true),
                    ..Default::default()
                },
                50,
                None,
            )
            .await
            .unwrap();
        assert_eq!(fav_ids, vec![tagged_item.id.clone()]);

        let gen_counter = AtomicU64::new(5);
        let cancelled = repo
            .search_with_generation("SprintAlpha", &SearchFilters::default(), 10, Some((&gen_counter, 4)))
            .await
            .unwrap();
        assert!(cancelled.is_empty());

        // Regression test: FTS indexes metadata.translation.text so translated text is searchable.
        let mut translated_item = ClipboardItem::new_text(
            "Good morning everyone".to_string(),
            test_metadata("Slack.exe"),
        );
        translated_item.metadata = Some(
            serde_json::json!({
                "source_app": "Slack.exe",
                "translation": {
                    "text": "大家早上好测试词"
                }
            })
            .to_string(),
        );
        repo.insert(&translated_item).await.unwrap();
        let translation_hits = repo
            .search("大家早上好测试词", &SearchFilters::default(), 10)
            .await
            .unwrap();
        assert!(translation_hits.iter().any(|i| i.id == translated_item.id));

        // Regression test: cleanup_expired_items uses updated_at, so an old item re-copied
        // recently (old created_at, fresh updated_at) survives retention cleanup.
        let now_ts = chrono::Utc::now().timestamp();
        let mut recopied_item = ClipboardItem::new_text(
            "recopied survivor item".to_string(),
            test_metadata("Notes.exe"),
        );
        recopied_item.created_at = now_ts - 60 * 86400;
        recopied_item.updated_at = now_ts - 60;
        repo.insert(&recopied_item).await.unwrap();

        let mut stale_item = ClipboardItem::new_text(
            "truly stale item".to_string(),
            test_metadata("Notes.exe"),
        );
        stale_item.created_at = now_ts - 60 * 86400;
        stale_item.updated_at = now_ts - 60 * 86400;
        repo.insert(&stale_item).await.unwrap();

        let cleaned = repo.cleanup_expired_items(50000, 7).await.unwrap();
        assert!(cleaned.iter().any(|t| t.id == stale_item.id));
        assert!(!cleaned.iter().any(|t| t.id == recopied_item.id));
        assert!(repo.find_by_id(&recopied_item.id).await.unwrap().is_some());
        assert!(repo.find_by_id(&stale_item.id).await.unwrap().is_none());

        // Clean shutdown checkpoints WAL and closes pool
        repo.close().await;

        let _ = std::fs::remove_file(&db_path);
        let mut wal = db_path.as_os_str().to_os_string();
        wal.push("-wal");
        let _ = std::fs::remove_file(PathBuf::from(wal));
        let mut shm = db_path.as_os_str().to_os_string();
        shm.push("-shm");
        let _ = std::fs::remove_file(PathBuf::from(shm));
    }

    #[test]
    fn pre_migration_backup_retains_latest_two_snapshots() {
        let dir = std::env::temp_dir().join(format!(
            "qollect_backup_prune_{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("qollect.db");
        std::fs::write(&db_path, b"sqlite-dummy-payload-bytes").unwrap();

        super::migrations::backup_database_before_migration(&db_path, 7, 2).unwrap();
        super::migrations::backup_database_before_migration(&db_path, 8, 2).unwrap();
        super::migrations::backup_database_before_migration(&db_path, 9, 2).unwrap();

        assert!(!dir.join("qollect.db.pre-v7.bak").exists());
        assert!(dir.join("qollect.db.pre-v8.bak").exists());
        assert!(dir.join("qollect.db.pre-v9.bak").exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn search_supplements_fts_with_bounded_like_dedup_and_enforces_cross_dimension_and() {
        let db_path = std::env::temp_dir().join(format!(
            "qollect_repo_like_merge_{}.db",
            uuid::Uuid::new_v4()
        ));
        let repo = ClipboardRepository::new(db_path.clone()).await.unwrap();

        // Item 0: matches FTS directly on `"AuthToken"*` so `merged_items` is non-empty before LIKE fallback
        let fts_direct_item = ClipboardItem::new_text(
            "AuthToken direct match".to_string(),
            test_metadata("Code.exe"),
        );
        // Item 1: matches FTS on camelCase subtokens ("auth"/"token") and LIKE on "AuthToken"
        let camel_item = ClipboardItem::new_text(
            "fn getAuthToken() -> String".to_string(),
            test_metadata("Code.exe"),
        );
        // Item 2: OCR mid-word substring "xyzAuthToken999" that FTS whole-token won't match for "AuthToken"
        let mut ocr_sub_item = ClipboardItem::new_text(
            "[Image: shot.png]".to_string(),
            test_metadata("SnippingTool.exe"),
        );
        ocr_sub_item.type_ = "image".to_string();
        ocr_sub_item.ocr_text = Some("header xyzAuthToken999 footer".to_string());

        // Item 3: CJK multi-char word for bigram search
        let cjk_item = ClipboardItem::new_text(
            "人工智能驱动的剪贴板工具".to_string(),
            test_metadata("Chrome.exe"),
        );

        repo.insert(&fts_direct_item).await.unwrap();
        repo.insert(&camel_item).await.unwrap();
        repo.insert(&ocr_sub_item).await.unwrap();
        repo.insert(&cjk_item).await.unwrap();

        // CamelCase query `"AuthToken"` splits symmetrically to `"auth"* AND "token"*` and hits
        // `fts_direct_item` and `camel_item` via FTS5 directly without scanning the full table.
        let hits = repo
            .search("AuthToken", &SearchFilters::default(), 20)
            .await
            .unwrap();
        let hit_ids: Vec<&str> = hits.iter().map(|i| i.id.as_str()).collect();
        assert!(hit_ids.contains(&fts_direct_item.id.as_str()));
        assert!(hit_ids.contains(&camel_item.id.as_str()));
        let unique_ids: HashSet<&str> = hit_ids.iter().copied().collect();
        assert_eq!(unique_ids.len(), hit_ids.len(), "merged results must be deduplicated");

        // Mid-word OCR substring that produces 0 FTS hits still falls back to bounded LIKE.
        let mid_ocr_hits = repo
            .search("xyzAuthToken999", &SearchFilters::default(), 20)
            .await
            .unwrap();
        assert!(mid_ocr_hits.iter().any(|i| i.id == ocr_sub_item.id));
        let mid_num_hits = repo
            .search("Token99", &SearchFilters::default(), 20)
            .await
            .unwrap();
        assert!(mid_num_hits.iter().any(|i| i.id == ocr_sub_item.id));

        // Pure-punctuation query produces no FTS tokens and falls back cleanly without error.
        let _ = repo
            .search("--->", &SearchFilters::default(), 20)
            .await
            .unwrap();

        // CamelCase subword recall via FTS5
        let auth_hits = repo
            .search("auth", &SearchFilters::default(), 20)
            .await
            .unwrap();
        assert!(auth_hits.iter().any(|i| i.id == camel_item.id));

        // CJK bigram recall ("工智" inside "人工智能") and multi-char query ("人工智能")
        let bigram_hits = repo
            .search("工智", &SearchFilters::default(), 20)
            .await
            .unwrap();
        assert!(bigram_hits.iter().any(|i| i.id == cjk_item.id));
        let multi_cjk_hits = repo
            .search("人工智能", &SearchFilters::default(), 20)
            .await
            .unwrap();
        assert!(multi_cjk_hits.iter().any(|i| i.id == cjk_item.id));

        // Cross-dimension filter AND semantics: tag_filter AND source_filter AND type_tag_filter
        let mut match_all_dims = ClipboardItem::new_text(
            "https://example.com/docs".to_string(),
            test_metadata("Chrome.exe"),
        );
        match_all_dims.tags = Some(serde_json::json!(["docs"]).to_string());

        let mut wrong_source = ClipboardItem::new_text(
            "https://example.com/other".to_string(),
            test_metadata("Code.exe"),
        );
        wrong_source.tags = Some(serde_json::json!(["docs"]).to_string());

        repo.insert(&match_all_dims).await.unwrap();
        repo.insert(&wrong_source).await.unwrap();

        let dim_hits = repo
            .search(
                "",
                &SearchFilters {
                    tag_filter: Some(vec!["docs".to_string()]),
                    source_filter: Some(vec!["chrome".to_string()]),
                    type_tag_filter: Some(vec!["link".to_string()]),
                    ..Default::default()
                },
                20,
            )
            .await
            .unwrap();
        assert_eq!(dim_hits.len(), 1);
        assert_eq!(dim_hits[0].id, match_all_dims.id);

        repo.close().await;
        let _ = std::fs::remove_file(&db_path);
        let mut wal = db_path.as_os_str().to_os_string();
        wal.push("-wal");
        let _ = std::fs::remove_file(PathBuf::from(wal));
        let mut shm = db_path.as_os_str().to_os_string();
        shm.push("-shm");
        let _ = std::fs::remove_file(PathBuf::from(shm));
    }

    #[tokio::test]
    async fn shrink_memory_handles_multi_connection_pool_cleanly() {
        let db_path = std::env::temp_dir().join(format!(
            "qollect_repo_shrink_{}.db",
            uuid::Uuid::new_v4()
        ));
        let repo = ClipboardRepository::new(db_path.clone()).await.unwrap();
        let c1 = repo.pool().acquire().await.unwrap();
        let c2 = repo.pool().acquire().await.unwrap();
        drop(c1);
        drop(c2);
        assert!(repo.pool().size() >= 2);
        repo.shrink_memory().await;
        repo.close().await;
        let _ = std::fs::remove_file(&db_path);
        for suffix in ["-wal", "-shm"] {
            let mut p = db_path.as_os_str().to_os_string();
            p.push(suffix);
            let _ = std::fs::remove_file(PathBuf::from(p));
        }
    }

    #[tokio::test]
    async fn cancel_deferred_quick_check_resolves_immediately_without_waiting_delay() {
        let db_path = std::env::temp_dir().join(format!(
            "qollect_repo_cancel_qc_{}.db",
            uuid::Uuid::new_v4()
        ));
        let repo = std::sync::Arc::new(ClipboardRepository::new(db_path.clone()).await.unwrap());
        let start = std::time::Instant::now();
        let handle = repo.spawn_deferred_quick_check_with_delay(Duration::from_secs(30));
        repo.cancel_deferred_quick_check();
        let ran = tokio::time::timeout(Duration::from_secs(2), handle)
            .await
            .expect("quick_check task should cancel immediately")
            .expect("join handle should succeed");
        assert!(!ran, "cancelled quick_check must not execute");
        assert!(start.elapsed() < Duration::from_secs(2));
        repo.close().await;
        let _ = std::fs::remove_file(&db_path);
        for suffix in ["-wal", "-shm"] {
            let mut p = db_path.as_os_str().to_os_string();
            p.push(suffix);
            let _ = std::fs::remove_file(PathBuf::from(p));
        }
    }

    #[tokio::test]
    async fn refuses_to_open_database_with_newer_schema_version() {
        let db_path = std::env::temp_dir().join(format!(
            "qollect_repo_future_schema_{}.db",
            uuid::Uuid::new_v4()
        ));
        let options = SqliteConnectOptions::new()
            .filename(&db_path)
            .create_if_missing(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        sqlx::query(
            "CREATE TABLE schema_version (version INTEGER NOT NULL, applied_at INTEGER NOT NULL)",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO schema_version (version, applied_at) VALUES (999, 0)")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;

        let err = ClipboardRepository::new(db_path.clone())
            .await
            .err()
            .expect("newer schema_version must be rejected");
        assert!(
            err.to_string().contains("999"),
            "unexpected error message: {err}"
        );

        let _ = std::fs::remove_file(&db_path);
        for suffix in ["-wal", "-shm"] {
            let mut p = db_path.as_os_str().to_os_string();
            p.push(suffix);
            let _ = std::fs::remove_file(PathBuf::from(p));
        }
    }
