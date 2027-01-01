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

    #[tokio::test]
    async fn v14_partial_tags_index_covers_get_tag_facets_and_counts_accurately() {
        use crate::core::models::{ClipboardItem, WindowMetadata};

        let db_path = std::env::temp_dir().join(format!(
            "qollect_repo_v14_tags_{}.db",
            uuid::Uuid::new_v4()
        ));
        let repo = ClipboardRepository::new(db_path.clone()).await.unwrap();
        let meta = || WindowMetadata {
            source_app: "Notes".to_string(),
            window_title: "Doc".to_string(),
            source_url: None,
            is_self: false,
        };
        let cases: &[(&str, Option<&str>, bool)] = &[
            ("null tags", None, false),
            ("empty tags", Some(""), false),
            ("empty json array", Some("[]"), false),
            ("manual+ai", Some(r#"["work","AI:code","Source:Notes","Type:text"]"#), true),
            ("manual+dup ai", Some(r#"["WORK","AI:work","ai:summary"]"#), false),
        ];
        for (content, tags, fav) in cases {
            let mut item = ClipboardItem::new_text((*content).to_string(), meta());
            item.tags = tags.map(ToString::to_string);
            item.is_favorite = *fav;
            repo.insert(&item).await.unwrap();
        }

        let all_facets = repo.get_tag_facets(50, false).await.unwrap();
        assert_eq!(all_facets.len(), 3);
        let find = |name: &str| {
            all_facets
                .iter()
                .find(|f| f.tag.eq_ignore_ascii_case(name))
                .expect(name)
        };
        assert_eq!(find("work").count, 2);
        assert!(!find("work").is_ai_only);
        assert_eq!(find("code").count, 1);
        assert!(find("code").is_ai_only);
        assert_eq!(find("summary").count, 1);
        assert!(find("summary").is_ai_only);

        let fav_facets = repo.get_tag_facets(50, true).await.unwrap();
        assert_eq!(fav_facets.len(), 2);

        let explain_sql = r#"
            EXPLAIN QUERY PLAN
            SELECT
                norm_tag,
                COUNT(DISTINCT item_id) AS item_count,
                MIN(is_ai) AS is_ai_only
            FROM (
                SELECT
                    ci.id AS item_id,
                    ci.updated_at AS updated_at,
                    TRIM(
                        CASE
                            WHEN SUBSTR(UPPER(TRIM(CAST(j.value AS TEXT))), 1, 3) = 'AI:'
                                THEN SUBSTR(TRIM(CAST(j.value AS TEXT)), 4)
                            ELSE TRIM(CAST(j.value AS TEXT))
                        END
                    ) AS norm_tag,
                    CASE
                        WHEN SUBSTR(UPPER(TRIM(CAST(j.value AS TEXT))), 1, 3) = 'AI:' THEN 1
                        ELSE 0
                    END AS is_ai
                FROM clipboard_items AS ci
                JOIN json_each(ci.tags) AS j
                WHERE ci.is_deleted = 0
                  AND ci.tags IS NOT NULL
                  AND ci.tags != ''
                  AND ci.tags != '[]'
                  AND json_valid(ci.tags) = 1
                  AND (? = 0 OR ci.is_favorite = 1)
            )
            WHERE norm_tag != ''
              AND SUBSTR(UPPER(norm_tag), 1, 7) != 'SOURCE:'
              AND SUBSTR(UPPER(norm_tag), 1, 5) != 'TYPE:'
            GROUP BY LOWER(norm_tag)
            ORDER BY is_ai_only ASC, item_count DESC, MAX(updated_at) DESC, norm_tag COLLATE NOCASE ASC
            LIMIT 120
        "#;
        for only_fav in [0i64, 1i64] {
            let plan: Vec<(i64, i64, i64, String)> = sqlx::query_as(explain_sql)
                .bind(only_fav)
                .fetch_all(repo.pool())
                .await
                .unwrap();
            let details: Vec<&str> = plan.iter().map(|r| r.3.as_str()).collect();
            assert!(
                details
                    .iter()
                    .any(|d| d.contains("COVERING INDEX idx_items_tags_partial")),
                "expected COVERING INDEX idx_items_tags_partial for only_favorite={only_fav}, got: {details:?}"
            );
        }

        repo.close().await;
        let _ = std::fs::remove_file(&db_path);
        for suffix in ["-wal", "-shm"] {
            let mut p = db_path.as_os_str().to_os_string();
            p.push(suffix);
            let _ = std::fs::remove_file(PathBuf::from(p));
        }
    }

    #[tokio::test]
    async fn recent_mid_token_substring_is_not_shadowed_by_older_fts_prefix_or_note_hit() {
        let db_path = std::env::temp_dir().join(format!(
            "qollect_repo_mid_sub_{}.db",
            uuid::Uuid::new_v4()
        ));
        let repo = ClipboardRepository::new(db_path.clone()).await.unwrap();
        let now = chrono::Utc::now().timestamp();

        let mut old_prefix = ClipboardItem::new_text(
            "legacy code 39200 archive".to_string(),
            test_metadata("Notepad.exe"),
        );
        old_prefix.user_note = Some("服务器392".to_string());
        old_prefix.created_at = now - 3600;
        old_prefix.updated_at = now - 3600;
        repo.insert(&old_prefix).await.unwrap();

        let mut recent_phone = ClipboardItem::new_text(
            "收件人电话 13800139204 顺丰单号".to_string(),
            test_metadata("WeChat.exe"),
        );
        recent_phone.created_at = now;
        recent_phone.updated_at = now;
        repo.insert(&recent_phone).await.unwrap();

        let results = repo
            .search("392", &SearchFilters::default(), 50)
            .await
            .unwrap();
        assert!(
            results.iter().any(|it| it.id == recent_phone.id),
            "mid-number substring match in recent item must not be shadowed by older FTS/note hit: {:?}",
            results.iter().map(|i| &i.content).collect::<Vec<_>>()
        );

        let ids = repo
            .search_ids("392", &SearchFilters::default(), 50, None)
            .await
            .unwrap();
        assert!(
            ids.iter().any(|id| id == &recent_phone.id),
            "search_ids must also recall recent mid-number substring matches"
        );

        repo.close().await;
        let _ = std::fs::remove_file(&db_path);
        for suffix in ["-wal", "-shm"] {
            let mut p = db_path.as_os_str().to_os_string();
            p.push(suffix);
            let _ = std::fs::remove_file(PathBuf::from(p));
        }
    }

    #[tokio::test]
    async fn find_by_hash_prefers_favorite_newest_and_restore_deleted_absorbs_undo_window_twin() {
        let db_path = std::env::temp_dir().join(format!(
            "qollect_repo_undo_twin_{}.db",
            uuid::Uuid::new_v4()
        ));
        let repo = ClipboardRepository::new(db_path.clone()).await.unwrap();
        let now = chrono::Utc::now().timestamp();

        let mut fav_orig = ClipboardItem::new_text(
            "same duplicate content".to_string(),
            test_metadata("Chrome.exe"),
        );
        fav_orig.is_favorite = true;
        fav_orig.user_note = Some("珍贵备注".to_string());
        fav_orig.created_at = now - 200;
        fav_orig.updated_at = now - 200;
        let orig_id = fav_orig.id.clone();
        let hash = fav_orig.content_hash.clone();
        repo.insert(&fav_orig).await.unwrap();

        // Soft-delete the original, then copy the same text during the 4s undo window.
        assert!(repo.soft_delete(&orig_id).await.unwrap());
        let mut twin = ClipboardItem::new_text(
            "same duplicate content".to_string(),
            test_metadata("Notepad.exe"),
        );
        twin.created_at = now;
        twin.updated_at = now;
        let twin_id = twin.id.clone();
        repo.insert(&twin).await.unwrap();

        // Restoring original must absorb the temporary twin so zero duplicate hashes remain.
        assert!(repo.restore_deleted(&orig_id).await.unwrap());
        let recent = repo.get_recent(20).await.unwrap();
        let matching: Vec<_> = recent.iter().filter(|it| it.content_hash == hash).collect();
        assert_eq!(matching.len(), 1, "undo must not leave twin active rows with identical hash");
        assert_eq!(matching[0].id, orig_id);
        assert_eq!(matching[0].user_note.as_deref(), Some("珍贵备注"));
        assert!(repo.find_by_id(&twin_id).await.unwrap().is_none());

        // When multiple active rows share a hash (e.g. dedupe was toggled off earlier),
        // find_by_hash deterministically prefers favorite / newest row.
        let mut plain_newer = ClipboardItem::new_text(
            "same duplicate content".to_string(),
            test_metadata("Edge.exe"),
        );
        plain_newer.created_at = now + 50;
        plain_newer.updated_at = now + 50;
        repo.insert(&plain_newer).await.unwrap();
        let picked = repo.find_by_hash(&hash).await.unwrap().unwrap();
        assert_eq!(picked.id, orig_id, "favorite item should win find_by_hash tie-breaker");

        repo.close().await;
        let _ = std::fs::remove_file(&db_path);
        for suffix in ["-wal", "-shm"] {
            let mut p = db_path.as_os_str().to_os_string();
            p.push(suffix);
            let _ = std::fs::remove_file(PathBuf::from(p));
        }
    }

    #[tokio::test]
    async fn pinyin_fts_source_substring_and_regex_search_work_end_to_end() {
        let db_path = std::env::temp_dir().join(format!(
            "qollect_pinyin_regex_test_{}.db",
            uuid::Uuid::new_v4()
        ));
        let repo = ClipboardRepository::new(db_path.clone()).await.unwrap();

        let zh_item = ClipboardItem::new_text(
            "今天下午去找财务报销差旅费，招商银行卡号 62258801".to_string(),
            test_metadata("WeChatAppEx.exe"),
        );
        let code_item = ClipboardItem::new_text(
            "release tag gpui-v1.5.2 deployed successfully".to_string(),
            test_metadata("Code.exe"),
        );
        repo.insert(&zh_item).await.unwrap();
        repo.insert(&code_item).await.unwrap();

        // 1. Mid-sentence full-pinyin and initials FTS5 recall
        let full_py = repo
            .search("baoxiao", &SearchFilters::default(), 20)
            .await
            .unwrap();
        assert!(full_py.iter().any(|i| i.id == zh_item.id));

        let initials_py = repo
            .search("bx", &SearchFilters::default(), 20)
            .await
            .unwrap();
        assert!(initials_py.iter().any(|i| i.id == zh_item.id));

        // Polyphonic 2-char bigram (`银行` -> `yinhang` / `yh`)
        let bank_py = repo
            .search("yinhang", &SearchFilters::default(), 20)
            .await
            .unwrap();
        assert!(bank_py.iter().any(|i| i.id == zh_item.id));

        // 2. Partial case-insensitive source_app filtering (`app:wechat` matches `WeChatAppEx.exe`)
        let app_hits = repo
            .search(
                "",
                &SearchFilters {
                    source_filter: Some(vec!["wechat".to_string()]),
                    ..Default::default()
                },
                20,
            )
            .await
            .unwrap();
        assert_eq!(app_hits.len(), 1);
        assert_eq!(app_hits[0].id, zh_item.id);

        // 3. Regex search (`/pattern/` and `/pattern/i`) + invalid regex fails gracefully
        let regex_hits = repo
            .search(
                "",
                &SearchFilters {
                    regex_query: Some(r"/gpui-v\d+\.\d+\.\d+/".to_string()),
                    ..Default::default()
                },
                20,
            )
            .await
            .unwrap();
        assert_eq!(regex_hits.len(), 1);
        assert_eq!(regex_hits[0].id, code_item.id);

        let ci_regex_hits = repo
            .search(
                "",
                &SearchFilters {
                    regex_query: Some(r"/GPUI-V\d+/i".to_string()),
                    ..Default::default()
                },
                20,
            )
            .await
            .unwrap();
        assert_eq!(ci_regex_hits.len(), 1);
        assert_eq!(ci_regex_hits[0].id, code_item.id);

        let invalid_regex = repo
            .search(
                "",
                &SearchFilters {
                    regex_query: Some("/[unclosed/".to_string()),
                    ..Default::default()
                },
                20,
            )
            .await
            .unwrap();
        assert!(invalid_regex.is_empty());

        repo.close().await;
        let _ = std::fs::remove_file(&db_path);
        for suffix in ["-wal", "-shm"] {
            let mut p = db_path.as_os_str().to_os_string();
            p.push(suffix);
            let _ = std::fs::remove_file(PathBuf::from(p));
        }
    }

    #[tokio::test]
    async fn rich_formats_lifecycle_enforces_bounds_edit_purge_undo_and_cleanup() {
        use crate::core::models::{RichClipboardPayload, MAX_RICH_FORMAT_BYTES};

        let db_path = std::env::temp_dir()
            .join(format!("qollect_rich_repo_{}.db", uuid::Uuid::new_v4()));
        let repo = ClipboardRepository::new(db_path.clone()).await.unwrap();

        let mut item = ClipboardItem::new_text(
            "Quarterly Table\t100".to_string(),
            test_metadata("EXCEL.EXE"),
        );
        item.metadata = crate::core::item_metadata::metadata_with_rich_format(
            item.metadata.as_deref(),
            true,
        );
        repo.insert(&item).await.unwrap();

        let payload = RichClipboardPayload {
            html: Some(
                b"Version:0.9\r\nStartHTML:00000097\r\nEndHTML:00000180\r\n<table><tr><td>100</td></tr></table>"
                    .to_vec(),
            ),
            rtf: Some(b"{\\rtf1\\ansi Quarterly Table}".to_vec()),
        };
        assert!(repo.save_rich_format(&item.id, &payload).await.unwrap());
        assert_eq!(repo.get_rich_format(&item.id).await.unwrap(), Some(payload.clone()));
        assert_eq!(repo.count_rich_formats().await.unwrap(), 1);

        // Oversized payload is rejected silently without overwriting existing valid row.
        let oversized = RichClipboardPayload {
            html: Some(vec![b'a'; MAX_RICH_FORMAT_BYTES + 1]),
            rtf: None,
        };
        assert!(!repo.save_rich_format(&item.id, &oversized).await.unwrap());
        assert_eq!(repo.get_rich_format(&item.id).await.unwrap(), Some(payload.clone()));

        // Metadata/note update (content_updated = false) preserves rich format.
        let mut note_edit = repo.find_by_id(&item.id).await.unwrap().unwrap();
        note_edit.user_note = Some("Q1 report".to_string());
        note_edit.content_updated = false;
        repo.update(&note_edit).await.unwrap();
        assert_eq!(repo.get_rich_format(&item.id).await.unwrap(), Some(payload.clone()));

        // Soft-delete preserves rich format across Undo restore.
        assert!(repo.soft_delete(&item.id).await.unwrap());
        assert_eq!(repo.get_rich_format(&item.id).await.unwrap(), Some(payload.clone()));
        assert!(repo.restore_deleted(&item.id).await.unwrap());
        assert_eq!(repo.get_rich_format(&item.id).await.unwrap(), Some(payload.clone()));

        // Plain-text content edit (content_updated = true) MUST purge stale HTML/RTF & badge flag.
        let mut content_edit = repo.find_by_id(&item.id).await.unwrap().unwrap();
        content_edit.content = Some("Edited plain text".to_string());
        content_edit.content_updated = true;
        repo.update(&content_edit).await.unwrap();
        assert_eq!(repo.get_rich_format(&item.id).await.unwrap(), None);
        let reloaded = repo.find_by_id(&item.id).await.unwrap().unwrap();
        assert!(!crate::core::item_metadata::metadata_has_rich_format(
            reloaded.metadata.as_deref()
        ));

        // Hard delete & retention cleanup leave zero orphan rows.
        assert!(repo.save_rich_format(&item.id, &payload).await.unwrap());
        repo.delete(&item.id).await.unwrap();
        assert_eq!(repo.count_rich_formats().await.unwrap(), 0);

        let now_ts = chrono::Utc::now().timestamp();
        let mut expired = ClipboardItem::new_text("old rich item".to_string(), test_metadata("Word.exe"));
        expired.created_at = now_ts - 90 * 86400;
        expired.updated_at = now_ts - 90 * 86400;
        repo.insert(&expired).await.unwrap();
        assert!(repo.save_rich_format(&expired.id, &payload).await.unwrap());
        let cleaned = repo.cleanup_expired_items(50000, 7).await.unwrap();
        assert!(cleaned.iter().any(|t| t.id == expired.id));
        assert_eq!(repo.count_rich_formats().await.unwrap(), 0);

        repo.close().await;
        let _ = std::fs::remove_file(&db_path);
        for suffix in ["-wal", "-shm"] {
            let mut p = db_path.as_os_str().to_os_string();
            p.push(suffix);
            let _ = std::fs::remove_file(PathBuf::from(p));
        }
    }
