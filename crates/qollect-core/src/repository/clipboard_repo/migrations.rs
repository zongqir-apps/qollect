use super::ClipboardRepository;
use std::path::PathBuf;

pub(super) fn backup_database_before_migration(
    db_path: &std::path::Path,
    from_version: i64,
    max_retained: usize,
) -> Result<Option<PathBuf>, String> {
    let meta = match std::fs::metadata(db_path) {
        Ok(m) if m.len() > 0 => m,
        _ => return Ok(None),
    };
    let _ = meta;

    let Some(parent) = db_path.parent() else {
        return Ok(None);
    };
    let Some(file_name) = db_path.file_name().and_then(|s| s.to_str()) else {
        return Ok(None);
    };

    let prefix = format!("{}.pre-v", file_name);
    let backup_path = parent.join(format!("{}{}.bak", prefix, from_version));
    std::fs::copy(db_path, &backup_path).map_err(|e| format!("copy failed: {}", e))?;

    // Prune older pre-migration backups, keeping the latest `max_retained` by version number.
    let mut backups: Vec<(i64, PathBuf)> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(parent) {
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if let Some(rest) = name.strip_prefix(&prefix).and_then(|s| s.strip_suffix(".bak")) {
                if let Ok(ver) = rest.parse::<i64>() {
                    backups.push((ver, path));
                }
            }
        }
    }
    backups.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, old_path) in backups.into_iter().skip(max_retained.max(1)) {
        let _ = std::fs::remove_file(old_path);
    }

    Ok(Some(backup_path))
}


impl ClipboardRepository {
    /// Current schema version. Bump this when adding new migrations.
    const CURRENT_SCHEMA_VERSION: i64 = 15;

    pub(super) async fn init_database(&self) -> Result<(), sqlx::Error> {
        // Schema version table (always created first)
        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS schema_version (
                version INTEGER NOT NULL,
                applied_at INTEGER NOT NULL
            )
            "#,
        )
        .execute(&self.pool)
        .await?;

        let db_version = self.get_schema_version().await?;
        println!(
            "[Schema] current version: {}, code version: {}",
            db_version,
            Self::CURRENT_SCHEMA_VERSION
        );

        if db_version > Self::CURRENT_SCHEMA_VERSION {
            let msg = format!(
                "Database schema version ({}) is newer than supported version ({}); refusing to open to prevent data corruption",
                db_version, Self::CURRENT_SCHEMA_VERSION
            );
            crate::crash_log::log_runtime("ERROR", "db_migration", &msg);
            return Err(sqlx::Error::Protocol(msg));
        }

        if db_version > 0 && db_version < Self::CURRENT_SCHEMA_VERSION {
            let _ = sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
                .persistent(false)
                .execute(&self.pool)
                .await;
            match backup_database_before_migration(&self.db_path, db_version, 2) {
                Ok(Some(backup_path)) => {
                    println!(
                        "[Schema] created pre-migration backup: {}",
                        backup_path.display()
                    );
                    crate::crash_log::log_runtime(
                        "INFO",
                        "db_migration",
                        &format!(
                            "backed up v{} DB before upgrading to v{}",
                            db_version,
                            Self::CURRENT_SCHEMA_VERSION
                        ),
                    );
                }
                Ok(None) => {}
                Err(err) => {
                    eprintln!("[Schema] pre-migration backup skipped: {}", err);
                    crate::crash_log::log_runtime(
                        "WARN",
                        "db_migration",
                        &format!("pre-migration backup failed: {}", err),
                    );
                }
            }
        }

        if db_version < 1 {
            self.migrate_v0_to_v1().await?;
            self.set_schema_version(1).await?;
            println!("[Schema] migrated to version 1");
        }
        if db_version < 2 {
            self.migrate_v1_to_v2().await?;
            self.set_schema_version(2).await?;
            println!("[Schema] migrated to version 2");
        }
        if db_version < 3 {
            self.migrate_v2_to_v3().await?;
            self.set_schema_version(3).await?;
            println!("[Schema] migrated to version 3");
        }
        if db_version < 4 {
            self.migrate_v3_to_v4().await?;
            self.set_schema_version(4).await?;
            println!("[Schema] migrated to version 4");
        }
        if db_version < 5 {
            self.migrate_v4_to_v5().await?;
            self.set_schema_version(5).await?;
            println!("[Schema] migrated to version 5");
        }
        if db_version < 6 {
            self.migrate_v5_to_v6().await?;
            self.set_schema_version(6).await?;
            println!("[Schema] migrated to version 6");
        }
        if db_version < 7 {
            self.migrate_v6_to_v7().await?;
            self.set_schema_version(7).await?;
            println!("[Schema] migrated to version 7");
        }
        if db_version < 8 {
            self.migrate_v7_to_v8().await?;
            self.set_schema_version(8).await?;
            println!("[Schema] migrated to version 8");
        }
        if db_version < 9 {
            self.migrate_v8_to_v9().await?;
            self.set_schema_version(9).await?;
            println!("[Schema] migrated to version 9: promoted all pinned items to favorite");
        }
        if db_version < 10 {
            self.migrate_v9_to_v10().await?;
            self.set_schema_version(10).await?;
            println!("[Schema] migrated to version 10: normalized abnormal timestamps");
        }
        if db_version < 11 {
            self.migrate_v10_to_v11().await?;
            self.set_schema_version(11).await?;
            println!("[Schema] migrated to version 11: added cleanup and type/updated composite indexes");
        }
        if db_version < 12 {
            self.migrate_v11_to_v12().await?;
            self.set_schema_version(12).await?;
            println!("[Schema] migrated to version 12: added covering search rank and partial user_note indexes");
        }
        if db_version < 13 {
            self.migrate_v12_to_v13().await?;
            self.set_schema_version(13).await?;
            println!("[Schema] migrated to version 13: added cleanup/collector composite indexes and clipboard_fts_map");
        }
        if db_version < 14 {
            self.migrate_v13_to_v14().await?;
            self.set_schema_version(14).await?;
            println!("[Schema] migrated to version 14: added partial covering index for non-empty tags");
        }
        if db_version < 15 {
            self.migrate_v14_to_v15().await?;
            self.set_schema_version(15).await?;
            println!("[Schema] migrated to version 15: added bounded clipboard_rich_formats table and dropped legacy clipboard_raw_formats");
        }

        // Always check FTS version and build/upgrade index when needed
        self.migrate_fts_data().await?;

        Ok(())
    }

    /// V14 -> V15: Add dedicated bounded rich-format storage (`CF_HTML` / `RTF` only, <= 512 KiB each)
    /// and drop any leftover legacy `clipboard_raw_formats` table from pre-v1.0 databases.
    async fn migrate_v14_to_v15(&self) -> Result<(), sqlx::Error> {
        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS clipboard_rich_formats (
                item_id TEXT PRIMARY KEY,
                html_bytes BLOB,
                rtf_bytes BLOB,
                byte_size INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            )
            "#,
        )
        .execute(&self.pool)
        .await?;

        let _ = sqlx::query("DROP TABLE IF EXISTS clipboard_raw_formats")
            .execute(&self.pool)
            .await;

        Ok(())
    }

    /// V13 -> V14: Add partial covering index for non-empty JSON tags so `get_tag_facets`
    /// skips untagged rows and main-table overflow pages completely.
    async fn migrate_v13_to_v14(&self) -> Result<(), sqlx::Error> {
        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_items_tags_partial \
             ON clipboard_items(is_deleted, is_favorite, updated_at DESC, id, tags) \
             WHERE is_deleted = 0 AND tags IS NOT NULL AND tags != '' AND tags != '[]'",
        )
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    /// V12 -> V13: Add composite indexes aligned with updated_at cleanup queries and collector sync,
    /// plus O(log N) item_id -> fts_rowid map to eliminate FTS5 UNINDEXED full-table scans on deletes.
    async fn migrate_v12_to_v13(&self) -> Result<(), sqlx::Error> {
        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_items_cleanup_v2 ON clipboard_items(is_deleted, is_favorite, updated_at, id)",
        )
        .execute(&self.pool)
        .await?;

        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_items_collector_sync ON clipboard_items(is_deleted, created_at)",
        )
        .execute(&self.pool)
        .await?;

        sqlx::query(
            "CREATE TABLE IF NOT EXISTS clipboard_fts_map (item_id TEXT PRIMARY KEY, fts_rowid INTEGER NOT NULL)",
        )
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    /// V11 -> V12: Add covering index for FTS5 two-phase sorting (avoids main-table overflow page reads)
    /// and partial covering index for non-empty user_note recall (eliminates full-table LIKE scans).
    async fn migrate_v11_to_v12(&self) -> Result<(), sqlx::Error> {
        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_items_search_rank ON clipboard_items(id, is_deleted, is_favorite DESC, updated_at DESC)",
        )
        .execute(&self.pool)
        .await?;

        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_items_user_note_partial ON clipboard_items(is_deleted, is_favorite DESC, updated_at DESC, id, user_note) WHERE is_deleted = 0 AND user_note IS NOT NULL AND user_note != ''",
        )
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    /// V10 -> V11: Add composite indexes for auto-cleanup retention scans and type-filtered streams.
    async fn migrate_v10_to_v11(&self) -> Result<(), sqlx::Error> {
        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_items_cleanup ON clipboard_items(is_deleted, is_favorite, created_at)",
        )
        .execute(&self.pool)
        .await?;

        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_items_type_updated ON clipboard_items(is_deleted, type, updated_at DESC)",
        )
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    /// V9 -> V10: Normalize abnormal future updated_at / created_at timestamps and millisecond timestamps
    async fn migrate_v9_to_v10(&self) -> Result<(), sqlx::Error> {
        let now = chrono::Utc::now().timestamp();
        let _ = sqlx::query(
            "UPDATE clipboard_items
             SET updated_at = updated_at / 1000
             WHERE updated_at > 100000000000",
        )
        .execute(&self.pool)
        .await;

        let _ = sqlx::query(
            "UPDATE clipboard_items
             SET created_at = created_at / 1000
             WHERE created_at > 100000000000",
        )
        .execute(&self.pool)
        .await;

        let _ = sqlx::query(
            "UPDATE clipboard_items
             SET updated_at = ?
             WHERE updated_at > ?",
        )
        .bind(now)
        .bind(now + 300)
        .execute(&self.pool)
        .await;

        let _ = sqlx::query(
            "UPDATE clipboard_items
             SET created_at = ?
             WHERE created_at > ?",
        )
        .bind(now)
        .bind(now + 300)
        .execute(&self.pool)
        .await;

        Ok(())
    }

    /// V7 -> V8: Remote collector upload state.
    async fn migrate_v7_to_v8(&self) -> Result<(), sqlx::Error> {
        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS collector_uploads (
                item_id TEXT PRIMARY KEY,
                uploaded_at INTEGER NOT NULL
            )
            "#,
        )
        .execute(&self.pool)
        .await?;
        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_collector_uploads_uploaded_at ON collector_uploads(uploaded_at)",
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// V8 -> V9: Promote legacy workbench pinned items to favorite on old databases (no-op on fresh DBs).
    async fn migrate_v8_to_v9(&self) -> Result<(), sqlx::Error> {
        let _ = sqlx::query(
            "UPDATE clipboard_items
             SET is_favorite = 1
             WHERE is_pinned = 1 AND is_deleted = 0",
        )
        .execute(&self.pool)
        .await;
        Ok(())
    }

    async fn get_schema_version(&self) -> Result<i64, sqlx::Error> {
        let row: Option<(i64,)> =
            sqlx::query_as("SELECT version FROM schema_version ORDER BY version DESC LIMIT 1")
                .fetch_optional(&self.pool)
                .await?;
        Ok(row.map(|(v,)| v).unwrap_or(0))
    }

    async fn set_schema_version(&self, version: i64) -> Result<(), sqlx::Error> {
        let now = chrono::Utc::now().timestamp();
        sqlx::query("INSERT INTO schema_version (version, applied_at) VALUES (?, ?)")
            .bind(version)
            .bind(now)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// V0 -> V1: Initial core tables and indexes (legacy `clipboard_raw_formats` / `workbenches` omitted for fresh DBs).
    async fn migrate_v0_to_v1(&self) -> Result<(), sqlx::Error> {
        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS clipboard_items (
                id TEXT PRIMARY KEY,
                type TEXT NOT NULL,
                content TEXT,
                content_hash TEXT NOT NULL,
                image_paths TEXT,
                ocr_text TEXT,
                tags TEXT,
                user_note TEXT,
                metadata TEXT,
                is_favorite INTEGER NOT NULL DEFAULT 0,
                is_deleted INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            )
            "#,
        )
        .execute(&self.pool)
        .await?;

        sqlx::query("CREATE INDEX IF NOT EXISTS idx_content_hash ON clipboard_items(content_hash)")
            .execute(&self.pool)
            .await?;
        sqlx::query("CREATE INDEX IF NOT EXISTS idx_recent_query ON clipboard_items(is_deleted, updated_at DESC)")
            .execute(&self.pool)
            .await?;
        sqlx::query("CREATE INDEX IF NOT EXISTS idx_type ON clipboard_items(type)")
            .execute(&self.pool)
            .await?;

        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS sync_paired_devices (
                device_id TEXT PRIMARY KEY,
                device_name TEXT NOT NULL,
                pair_token TEXT NOT NULL,
                last_host TEXT,
                last_port INTEGER,
                created_at_ms INTEGER NOT NULL,
                last_seen_ms INTEGER NOT NULL
            )
            "#,
        )
        .execute(&self.pool)
        .await?;
        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_sync_paired_last_seen ON sync_paired_devices(last_seen_ms DESC)",
        )
        .execute(&self.pool)
        .await?;

        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS sync_latest_slot (
                slot_id TEXT PRIMARY KEY,
                payload_json TEXT NOT NULL,
                payload_type TEXT NOT NULL,
                source_device_id TEXT NOT NULL,
                source_seq INTEGER NOT NULL,
                logical_ts_ms INTEGER NOT NULL,
                content_hash TEXT NOT NULL,
                updated_at_ms INTEGER NOT NULL
            )
            "#,
        )
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    /// V1 -> V2: Add code_language column
    async fn migrate_v1_to_v2(&self) -> Result<(), sqlx::Error> {
        let _ = sqlx::query("ALTER TABLE clipboard_items ADD COLUMN code_language TEXT")
            .execute(&self.pool)
            .await;
        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_code_language ON clipboard_items(code_language)",
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// V2 -> V3: FTS5 virtual table + data migration
    async fn migrate_v2_to_v3(&self) -> Result<(), sqlx::Error> {
        sqlx::query(
            r#"
            CREATE VIRTUAL TABLE IF NOT EXISTS clipboard_fts USING fts5(
                item_id UNINDEXED,
                content_tokens,
                ocr_tokens,
                note_tokens,
                title_tokens,
                ai_query_tokens,
                tag_tokens,
                prefix='1 2 3'
            )
            "#,
        )
        .execute(&self.pool)
        .await?;
        self.migrate_fts_data().await?;
        Ok(())
    }

    /// V3 -> V4: Legacy workbench pin order migration (retired; schema version preserved for old DBs).
    async fn migrate_v3_to_v4(&self) -> Result<(), sqlx::Error> {
        Ok(())
    }

    /// V4 -> V5: Add dedicated collection favorite order column.
    async fn migrate_v4_to_v5(&self) -> Result<(), sqlx::Error> {
        let _ = sqlx::query("ALTER TABLE clipboard_items ADD COLUMN favorite_order INTEGER")
            .execute(&self.pool)
            .await;
        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_favorite_order ON clipboard_items(is_deleted, is_favorite, favorite_order)",
        )
        .execute(&self.pool)
        .await?;

        // Backfill existing favorites with deterministic order aligned to prior UI sort.
        let favorite_ids = sqlx::query_scalar::<_, String>(
            "SELECT id FROM clipboard_items
             WHERE is_deleted = 0 AND is_favorite = 1
             ORDER BY updated_at DESC, created_at DESC, id DESC",
        )
        .fetch_all(&self.pool)
        .await?;

        for (idx, id) in favorite_ids.iter().enumerate() {
            sqlx::query("UPDATE clipboard_items SET favorite_order = ? WHERE id = ?")
                .bind((idx as i64) + 1)
                .bind(id)
                .execute(&self.pool)
                .await?;
        }

        Ok(())
    }

    /// V5 -> V6: Add manual user tag index table for fast/complete tag dropdown.
    async fn migrate_v5_to_v6(&self) -> Result<(), sqlx::Error> {
        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS user_tag_index (
                tag TEXT PRIMARY KEY,
                updated_at INTEGER NOT NULL
            )
            "#,
        )
        .execute(&self.pool)
        .await?;

        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_user_tag_index_updated_at ON user_tag_index(updated_at DESC)",
        )
        .execute(&self.pool)
        .await?;

        self.rebuild_user_tag_index().await?;
        Ok(())
    }

    async fn rebuild_user_tag_index(&self) -> Result<(), sqlx::Error> {
        sqlx::query("DELETE FROM user_tag_index")
            .execute(&self.pool)
            .await?;

        let now = chrono::Utc::now().timestamp();
        sqlx::query(
            r#"
            INSERT OR REPLACE INTO user_tag_index (tag, updated_at)
            SELECT DISTINCT TRIM(CAST(j.value AS TEXT)) AS tag, ?
            FROM clipboard_items AS ci
            JOIN json_each(ci.tags) AS j
            WHERE ci.is_deleted = 0
              AND ci.tags IS NOT NULL
              AND json_valid(ci.tags) = 1
              AND TRIM(CAST(j.value AS TEXT)) != ''
              AND SUBSTR(UPPER(TRIM(CAST(j.value AS TEXT))), 1, 3) != 'AI:'
            "#,
        )
        .bind(now)
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    /// V6 -> V7: Legacy multi-workbench migration (table retired; schema version preserved for old DBs).
    async fn migrate_v6_to_v7(&self) -> Result<(), sqlx::Error> {
        Ok(())
    }


    async fn migrate_fts_data(&self) -> Result<(), sqlx::Error> {
        // Ensure mapping table exists even on freshly created DBs before FTS rebuild check.
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS clipboard_fts_map (item_id TEXT PRIMARY KEY, fts_rowid INTEGER NOT NULL)",
        )
        .execute(&self.pool)
        .await?;

        // Track FTS index version in app_config-style pragma
        let _ = sqlx::query(
            "CREATE TABLE IF NOT EXISTS _fts_meta (key TEXT PRIMARY KEY, value INTEGER)",
        )
        .execute(&self.pool)
        .await;

        let stored_version: Option<(i64,)> =
            sqlx::query_as("SELECT value FROM _fts_meta WHERE key = 'fts_version'")
                .fetch_optional(&self.pool)
                .await?;

        let need_rebuild = match stored_version {
            Some((v,)) if v >= Self::FTS_VERSION => false,
            _ => true,
        };

        if !need_rebuild {
            return Ok(());
        }

        // Drop and recreate table with latest column definition (includes tag_tokens + prefix index)
        sqlx::query("DROP TABLE IF EXISTS clipboard_fts")
            .execute(&self.pool)
            .await?;
        sqlx::query("DELETE FROM clipboard_fts_map")
            .execute(&self.pool)
            .await?;

        sqlx::query(
            r#"
            CREATE VIRTUAL TABLE IF NOT EXISTS clipboard_fts USING fts5(
                item_id UNINDEXED,
                content_tokens,
                ocr_tokens,
                note_tokens,
                title_tokens,
                ai_query_tokens,
                tag_tokens,
                prefix='1 2 3'
            )
            "#,
        )
        .execute(&self.pool)
        .await?;

        let item_count: (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM clipboard_items WHERE is_deleted = 0")
                .fetch_one(&self.pool)
                .await?;

        if item_count.0 > 0 {
            println!(
                "[FTS] Building index v{} for {} items...",
                Self::FTS_VERSION,
                item_count.0
            );

            const BATCH_SIZE: i64 = 500;
            let mut last_rowid: i64 = 0;
            let mut total_indexed: usize = 0;

            loop {
                let batch: Vec<(
                    i64,
                    String,
                    Option<String>,
                    Option<String>,
                    Option<String>,
                    Option<String>,
                    Option<String>,
                )> = sqlx::query_as(
                    "SELECT rowid, id, content, ocr_text, user_note, metadata, tags
                     FROM clipboard_items
                     WHERE rowid > ? AND is_deleted = 0
                     ORDER BY rowid ASC
                     LIMIT ?",
                )
                .bind(last_rowid)
                .bind(BATCH_SIZE)
                .fetch_all(&self.pool)
                .await?;

                if batch.is_empty() {
                    break;
                }

                last_rowid = batch.last().map(|row| row.0).unwrap_or(last_rowid);
                let batch_len = batch.len();

                let tokenized_rows = tokio::task::spawn_blocking(move || {
                    batch
                        .into_iter()
                        .map(|(_, id, content, ocr_text, user_note, metadata, tags)| {
                            let (
                                content_tokens,
                                ocr_tokens,
                                note_tokens,
                                title_tokens,
                                query_tokens,
                                tag_tokens,
                            ) = Self::build_fts_tokens(
                                content.as_deref(),
                                ocr_text.as_deref(),
                                user_note.as_deref(),
                                metadata.as_deref(),
                                tags.as_deref(),
                            );
                            (
                                id,
                                content_tokens,
                                ocr_tokens,
                                note_tokens,
                                title_tokens,
                                query_tokens,
                                tag_tokens,
                            )
                        })
                        .collect::<Vec<_>>()
                })
                .await
                .map_err(|e| {
                    sqlx::Error::Io(std::io::Error::new(
                        std::io::ErrorKind::Other,
                        format!("FTS tokenize batch task failed: {}", e),
                    ))
                })?;

                let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
                for (
                    id,
                    content_tokens,
                    ocr_tokens,
                    note_tokens,
                    title_tokens,
                    query_tokens,
                    tag_tokens,
                ) in &tokenized_rows
                {
                    let ins_res = sqlx::query(
                        "INSERT INTO clipboard_fts (item_id, content_tokens, ocr_tokens, note_tokens, title_tokens, ai_query_tokens, tag_tokens) VALUES (?, ?, ?, ?, ?, ?, ?)",
                    )
                    .bind(id)
                    .bind(content_tokens)
                    .bind(ocr_tokens)
                    .bind(note_tokens)
                    .bind(title_tokens)
                    .bind(query_tokens)
                    .bind(tag_tokens)
                    .execute(&mut *tx)
                    .await?;
                    sqlx::query(
                        "INSERT OR REPLACE INTO clipboard_fts_map (item_id, fts_rowid) VALUES (?, ?)",
                    )
                    .bind(id)
                    .bind(ins_res.last_insert_rowid())
                    .execute(&mut *tx)
                    .await?;
                }
                tx.commit().await?;
                total_indexed += batch_len;
            }

            println!("[FTS] Index build complete: {} items", total_indexed);
        }

        // Store version
        sqlx::query("INSERT OR REPLACE INTO _fts_meta (key, value) VALUES ('fts_version', ?)")
            .bind(Self::FTS_VERSION)
            .execute(&self.pool)
            .await?;

        Ok(())
    }

}
