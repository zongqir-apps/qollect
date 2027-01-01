mod cleanup;
mod collector_sync;
mod fts;
mod migrations;
mod rich_formats;
mod search;
#[cfg(test)]
mod tests;

use crate::core::models::ClipboardItem;
use sqlx::{
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
    SqlitePool,
};
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

/// Lightweight struct returned by cleanup queries.
pub struct CleanupTarget {
    pub id: String,
    pub type_: String,
    pub image_paths: Option<String>,
}

pub struct ClipboardRepository {
    pub(super) pool: SqlitePool,
    pub(super) db_path: PathBuf,
    quick_check_cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    quick_check_notify: std::sync::Arc<tokio::sync::Notify>,
}

impl Drop for ClipboardRepository {
    fn drop(&mut self) {
        self.cancel_deferred_quick_check();
    }
}

const LIGHT_CONTENT_PREVIEW_CHARS: i32 = 4000;
const LIGHT_OCR_PREVIEW_CHARS: i32 = 3000;
const SEARCH_CONTENT_PREVIEW_CHARS: i32 = 2000;
const SEARCH_OCR_PREVIEW_CHARS: i32 = 1200;


pub(super) fn light_projection_columns() -> String {
    format!(
        "id, type,
         CASE
             WHEN content IS NOT NULL AND LENGTH(content) > {content_limit}
                 THEN SUBSTR(content, 1, {content_limit})
             ELSE content
         END as content,
         content_hash,
         image_paths,
         CASE
             WHEN ocr_text IS NOT NULL AND LENGTH(ocr_text) > {ocr_limit}
                 THEN SUBSTR(ocr_text, 1, {ocr_limit})
             ELSE ocr_text
         END as ocr_text,
         code_language, tags, user_note,
         metadata, is_favorite, is_deleted,
         favorite_order, created_at, updated_at,
         CASE
             WHEN content IS NOT NULL AND LENGTH(content) > {content_limit}
                 THEN 1 ELSE 0
         END as content_truncated,
         CASE
             WHEN ocr_text IS NOT NULL AND LENGTH(ocr_text) > {ocr_limit}
                 THEN 1 ELSE 0
         END as ocr_truncated",
        content_limit = LIGHT_CONTENT_PREVIEW_CHARS,
        ocr_limit = LIGHT_OCR_PREVIEW_CHARS,
    )
}

pub(super) fn search_projection_columns(alias: &str) -> String {
    format!(
        "{a}.id, {a}.type,
         CASE
             WHEN {a}.content IS NOT NULL AND LENGTH({a}.content) > {content_limit}
                 THEN SUBSTR({a}.content, 1, {content_limit})
             ELSE {a}.content
         END as content,
         {a}.content_hash,
         {a}.image_paths,
         CASE
             WHEN {a}.ocr_text IS NOT NULL AND LENGTH({a}.ocr_text) > {ocr_limit}
                 THEN SUBSTR({a}.ocr_text, 1, {ocr_limit})
             ELSE {a}.ocr_text
         END as ocr_text,
         {a}.code_language, {a}.tags, {a}.user_note,
         {a}.metadata, {a}.is_favorite, {a}.is_deleted,
         {a}.favorite_order, {a}.created_at, {a}.updated_at,
         CASE
             WHEN {a}.content IS NOT NULL AND LENGTH({a}.content) > {content_limit}
                 THEN 1 ELSE 0
         END as content_truncated,
         CASE
             WHEN {a}.ocr_text IS NOT NULL AND LENGTH({a}.ocr_text) > {ocr_limit}
                 THEN 1 ELSE 0
         END as ocr_truncated",
        a = alias,
        content_limit = SEARCH_CONTENT_PREVIEW_CHARS,
        ocr_limit = SEARCH_OCR_PREVIEW_CHARS,
    )
}

pub(super) fn normalize_user_tag(raw: &str) -> Option<String> {
    let normalized = raw.trim();
    if normalized.is_empty()
        || (normalized.len() >= 3 && normalized.as_bytes()[..3].eq_ignore_ascii_case(b"AI:"))
    {
        return None;
    }
    Some(normalized.to_string())
}

pub(super) fn parse_user_tags(tags_json: Option<&str>) -> HashSet<String> {
    let Some(json) = tags_json else {
        return HashSet::new();
    };

    let parsed: Vec<String> = serde_json::from_str(json).unwrap_or_default();
    parsed
        .into_iter()
        .filter_map(|tag| normalize_user_tag(&tag))
        .collect()
}

impl ClipboardRepository {
    /// 获取数据库连接池的引用
    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }
}

impl ClipboardRepository {
    pub async fn new(db_path: PathBuf) -> Result<Self, sqlx::Error> {
        // Apply per-connection PRAGMAs via SqliteConnectOptions so EVERY connection in the pool
        // enforces busy_timeout, foreign_keys, WAL, and bounded page cache memory.
        let options = SqliteConnectOptions::new()
            .filename(&db_path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .busy_timeout(Duration::from_secs(5))
            .synchronous(SqliteSynchronous::Normal)
            .foreign_keys(true)
            .pragma("cache_size", "-1500")
            .pragma("temp_store", "MEMORY")
            .pragma("mmap_size", "0");

        let pool = SqlitePoolOptions::new()
            .min_connections(1)
            .max_connections(2)
            .idle_timeout(Some(Duration::from_secs(30)))
            .connect_with(options)
            .await?;

        let repo = Self {
            pool,
            db_path,
            quick_check_cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            quick_check_notify: std::sync::Arc::new(tokio::sync::Notify::new()),
        };
        repo.init_database().await?;
        Ok(repo)
    }

    /// Cancel any pending deferred startup `PRAGMA quick_check(1)` task.
    pub fn cancel_deferred_quick_check(&self) {
        self.quick_check_cancel
            .store(true, std::sync::atomic::Ordering::Release);
        self.quick_check_notify.notify_waiters();
    }

    /// Spawn a deferred startup `PRAGMA quick_check(1)` off the cold-start frame path.
    pub fn spawn_deferred_quick_check(self: &std::sync::Arc<Self>) {
        let _ = self.spawn_deferred_quick_check_with_delay(Duration::from_secs(2));
    }

    /// Spawn a cancelable deferred `PRAGMA quick_check(1)` returning `true` if the check ran
    /// or `false` if it was cancelled or the repository was dropped before firing.
    pub fn spawn_deferred_quick_check_with_delay(
        self: &std::sync::Arc<Self>,
        delay: Duration,
    ) -> tokio::task::JoinHandle<bool> {
        let weak = std::sync::Arc::downgrade(self);
        let cancel = std::sync::Arc::clone(&self.quick_check_cancel);
        let notify = std::sync::Arc::clone(&self.quick_check_notify);
        tokio::spawn(async move {
            let notified = notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if cancel.load(std::sync::atomic::Ordering::Acquire) {
                return false;
            }
            tokio::select! {
                _ = tokio::time::sleep(delay) => {}
                _ = &mut notified => return false,
            }
            if cancel.load(std::sync::atomic::Ordering::Acquire) {
                return false;
            }
            let Some(repo) = weak.upgrade() else {
                return false;
            };
            match repo.run_quick_check().await {
                Ok((true, _)) => {}
                Ok((false, msg)) => {
                    eprintln!("[DB] startup PRAGMA quick_check warning: {}", msg);
                    crate::crash_log::record_lifecycle_event("STARTUP_DB_INTEGRITY_WARN", &msg);
                    crate::crash_log::log_runtime("ERROR", "db_integrity", &msg);
                }
                Err(err) => {
                    let msg = format!("PRAGMA quick_check failed: {}", err);
                    eprintln!("[DB] {}", msg);
                    crate::crash_log::log_runtime("WARN", "db_integrity", &msg);
                }
            }
            true
        })
    }

    /// Run a lightweight SQLite integrity check (`PRAGMA quick_check(1)`).
    pub async fn run_quick_check(&self) -> Result<(bool, String), sqlx::Error> {
        let rows: Vec<(String,)> = sqlx::query_as("PRAGMA quick_check(1)")
            .persistent(false)
            .fetch_all(&self.pool)
            .await?;
        if rows.len() == 1 && rows[0].0.eq_ignore_ascii_case("ok") {
            Ok((true, "ok".to_string()))
        } else {
            let summary = rows
                .into_iter()
                .map(|(msg,)| msg)
                .collect::<Vec<_>>()
                .join("; ");
            Ok((
                false,
                if summary.is_empty() {
                    "empty quick_check result".to_string()
                } else {
                    summary
                },
            ))
        }
    }

    /// Release unused SQLite page-cache & WAL buffer memory across every idle pooled connection.
    pub async fn shrink_memory(&self) {
        let _ = sqlx::query("PRAGMA wal_checkpoint(PASSIVE)")
            .persistent(false)
            .execute(&self.pool)
            .await;
        let max_conns = (self.pool.size() as usize).max(1);
        let mut held = Vec::with_capacity(max_conns);
        for _ in 0..max_conns {
            let Ok(mut conn) = self.pool.try_acquire().ok_or(()) else {
                break;
            };
            let _ = sqlx::query("PRAGMA shrink_memory")
                .persistent(false)
                .execute(&mut *conn)
                .await;
            held.push(conn);
        }
        if held.is_empty() {
            let _ = sqlx::query("PRAGMA shrink_memory")
                .persistent(false)
                .execute(&self.pool)
                .await;
        }
        drop(held);
    }

    /// Checkpoint WAL and close all SQLite pool connections cleanly before shutdown header obfuscation.
    pub async fn close(&self) {
        for attempt in 0..3 {
            match sqlx::query_as::<_, (i64, i64, i64)>("PRAGMA wal_checkpoint(TRUNCATE)")
                .persistent(false)
                .fetch_one(&self.pool)
                .await
            {
                Ok((0, _, _)) => break,
                Ok((busy, log, checkpointed)) => {
                    eprintln!(
                        "[DB] WAL checkpoint attempt {} reported busy={} (log={}, checkpointed={})",
                        attempt + 1,
                        busy,
                        log,
                        checkpointed
                    );
                    tokio::time::sleep(std::time::Duration::from_millis(40)).await;
                }
                Err(e) => {
                    eprintln!("[DB] WAL checkpoint on shutdown failed: {}", e);
                    break;
                }
            }
        }
        self.pool.close().await;
    }

    pub async fn insert(&self, item: &ClipboardItem) -> Result<(), sqlx::Error> {
        sqlx::query(
            r#"
            INSERT INTO clipboard_items (
                id, type, content, content_hash,
                image_paths, ocr_text, code_language, tags, user_note,
                metadata, is_favorite, is_deleted,
                favorite_order, created_at, updated_at
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            "#,
        )
        .bind(&item.id)
        .bind(&item.type_)
        .bind(&item.content)
        .bind(&item.content_hash)
        .bind(&item.image_paths)
        .bind(&item.ocr_text)
        .bind(&item.code_language)
        .bind(&item.tags)
        .bind(&item.user_note)
        .bind(&item.metadata)
        .bind(item.is_favorite)
        .bind(item.is_deleted)
        .bind(item.favorite_order)
        .bind(item.created_at)
        .bind(item.updated_at)
        .execute(&self.pool)
        .await?;

        self.insert_fts(item).await;
        let affected_user_tags = parse_user_tags(item.tags.as_deref());
        self.record_user_tags_present(&affected_user_tags).await?;

        Ok(())
    }

    pub async fn find_by_hash(&self, hash: &str) -> Result<Option<ClipboardItem>, sqlx::Error> {
        let item = sqlx::query_as::<_, ClipboardItem>(
            "SELECT * FROM clipboard_items WHERE content_hash = ? AND is_deleted = 0
             ORDER BY is_favorite DESC, updated_at DESC, id DESC LIMIT 1",
        )
        .bind(hash)
        .fetch_optional(&self.pool)
        .await?;

        Ok(item)
    }

    pub async fn get_recent(&self, limit: i32) -> Result<Vec<ClipboardItem>, sqlx::Error> {
        let safe_limit = limit.clamp(1, 5000);
        let items = sqlx::query_as::<_, ClipboardItem>(
            "SELECT * FROM clipboard_items WHERE is_deleted = 0 ORDER BY updated_at DESC, id DESC LIMIT ?",
        )
        .bind(safe_limit)
        .fetch_all(&self.pool)
        .await?;

        Ok(items)
    }


    /// 轻量查询：截断超长正文，按需回填完整内容
    pub async fn get_recent_light(&self, limit: i32) -> Result<Vec<ClipboardItem>, sqlx::Error> {
        let safe_limit = limit.clamp(1, 5000);
        let sql = format!(
            "SELECT {columns}
             FROM clipboard_items WHERE is_deleted = 0
             ORDER BY updated_at DESC, id DESC LIMIT ?",
            columns = light_projection_columns(),
        );
        let items = sqlx::query_as::<_, ClipboardItem>(&sql)
            .bind(safe_limit)
            .fetch_all(&self.pool)
            .await?;

        Ok(items)
    }

    /// paged query (for loadMore)
    pub async fn get_recent_paged(
        &self,
        limit: i32,
        offset: i32,
    ) -> Result<Vec<ClipboardItem>, sqlx::Error> {
        let safe_limit = limit.clamp(1, 5000);
        let safe_offset = offset.max(0);
        let sql = format!(
            "SELECT {columns}
             FROM clipboard_items WHERE is_deleted = 0
             ORDER BY updated_at DESC, id DESC LIMIT ? OFFSET ?",
            columns = light_projection_columns(),
        );
        let items = sqlx::query_as::<_, ClipboardItem>(&sql)
            .bind(safe_limit)
            .bind(safe_offset)
            .fetch_all(&self.pool)
            .await?;

        Ok(items)
    }


    pub async fn update(&self, item: &ClipboardItem) -> Result<(), sqlx::Error> {
        let previous_tags: Option<String> =
            sqlx::query_scalar("SELECT tags FROM clipboard_items WHERE id = ?")
                .bind(&item.id)
                .fetch_optional(&self.pool)
                .await?
                .flatten();

        let should_update_content = item.content_updated;
        let recomputed_hash = if should_update_content && item.type_ != "image" {
            item.content
                .as_deref()
                .map(ClipboardItem::calculate_text_hash)
        } else {
            None
        };
        // Editing plain text invalidates any persisted HTML/RTF payload so stale formatting
        // can never be pasted over the user's edited text.
        let effective_metadata = if should_update_content {
            crate::core::item_metadata::metadata_with_rich_format(item.metadata.as_deref(), false)
        } else {
            item.metadata.clone()
        };
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        sqlx::query(
            r#"
            UPDATE clipboard_items SET
                content = CASE WHEN ? THEN ? ELSE content END,
                content_hash = COALESCE(?, content_hash),
                tags = ?, user_note = ?, code_language = ?, metadata = ?,
                is_favorite = ?, updated_at = ?
            WHERE id = ? AND is_deleted = 0
            "#,
        )
        .bind(should_update_content)
        .bind(&item.content)
        .bind(&recomputed_hash)
        .bind(&item.tags)
        .bind(&item.user_note)
        .bind(&item.code_language)
        .bind(&effective_metadata)
        .bind(item.is_favorite)
        .bind(item.updated_at)
        .bind(&item.id)
        .execute(&mut *tx)
        .await?;

        if should_update_content {
            Self::delete_rich_format_in_tx(&mut tx, &item.id).await?;
        }

        tx.commit().await?;

        let mut affected_user_tags = parse_user_tags(previous_tags.as_deref());
        affected_user_tags.extend(parse_user_tags(item.tags.as_deref()));
        self.sync_user_tag_index_for_tags(&affected_user_tags)
            .await?;

        if let Ok(Some(latest)) = self.find_by_id(&item.id).await {
            self.update_fts(&latest).await;
        }

        Ok(())
    }

    pub async fn update_duplicate_text_content(
        &self,
        item_id: &str,
        clean_content: &str,
    ) -> Result<(), sqlx::Error> {
        let now = chrono::Utc::now().timestamp();
        let clean_hash = ClipboardItem::calculate_text_hash(clean_content);
        sqlx::query(
            r#"
            UPDATE clipboard_items SET
                content = ?, content_hash = ?, updated_at = ?
            WHERE id = ?
            "#,
        )
        .bind(clean_content)
        .bind(&clean_hash)
        .bind(now)
        .bind(item_id)
        .execute(&self.pool)
        .await?;

        if let Ok(Some(item)) = self.find_by_id(item_id).await {
            self.update_fts(&item).await;
        }
        // Keep usage-driven favorite_order auto-promotion consistent with `touch()`.
        self.touch(item_id).await?;

        Ok(())
    }

    pub async fn delete(&self, id: &str) -> Result<(), sqlx::Error> {
        let existing_tags: Option<String> =
            sqlx::query_scalar("SELECT tags FROM clipboard_items WHERE id = ? AND is_deleted = 0")
                .bind(id)
                .fetch_optional(&self.pool)
                .await?
                .flatten();

        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        Self::delete_fts_entry_in_tx(&mut tx, id).await?;
        Self::delete_rich_format_in_tx(&mut tx, id).await?;
        sqlx::query("DELETE FROM collector_uploads WHERE item_id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM clipboard_items WHERE id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;

        let affected_user_tags = parse_user_tags(existing_tags.as_deref());
        self.sync_user_tag_index_for_tags(&affected_user_tags)
            .await?;

        Ok(())
    }

    /// Soft-delete an active item (hiding from queries/FTS/tag facets without deleting image blobs)
    /// so the UI can offer a 4-second Undo Toast before background cleanup reclaims it.
    pub async fn soft_delete(&self, id: &str) -> Result<bool, sqlx::Error> {
        let existing_tags: Option<String> =
            sqlx::query_scalar("SELECT tags FROM clipboard_items WHERE id = ? AND is_deleted = 0")
                .bind(id)
                .fetch_optional(&self.pool)
                .await?
                .flatten();

        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let res = sqlx::query(
            "UPDATE clipboard_items SET is_deleted = 1 WHERE id = ? AND is_deleted = 0",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
        if res.rows_affected() == 0 {
            tx.rollback().await?;
            return Ok(false);
        }
        Self::delete_fts_entry_in_tx(&mut tx, id).await?;
        tx.commit().await?;

        let affected_user_tags = parse_user_tags(existing_tags.as_deref());
        self.sync_user_tag_index_for_tags(&affected_user_tags)
            .await?;
        Ok(true)
    }

    /// Restore a previously soft-deleted item, rebuilding its FTS row and user tag counts.
    /// Absorbs any duplicate active row with the same `content_hash` created during the undo window.
    pub async fn restore_deleted(&self, id: &str) -> Result<bool, sqlx::Error> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let target_hash: Option<String> = sqlx::query_scalar(
            "SELECT content_hash FROM clipboard_items WHERE id = ? AND is_deleted = 1",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(content_hash) = target_hash else {
            tx.rollback().await?;
            return Ok(false);
        };
        let dup_rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT id, updated_at FROM clipboard_items WHERE content_hash = ? AND is_deleted = 0 AND id != ?",
        )
        .bind(&content_hash)
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
        let mut newest_ts: Option<i64> = None;
        for (dup_id, dup_ts) in dup_rows {
            newest_ts = Some(newest_ts.map_or(dup_ts, |cur| cur.max(dup_ts)));
            Self::delete_fts_entry_in_tx(&mut tx, &dup_id).await?;
            Self::delete_rich_format_in_tx(&mut tx, &dup_id).await?;
            let _ = sqlx::query("DELETE FROM collector_uploads WHERE item_id = ?").bind(&dup_id).execute(&mut *tx).await;
            let _ = sqlx::query("DELETE FROM clipboard_items WHERE id = ?").bind(&dup_id).execute(&mut *tx).await;
        }
        let res = sqlx::query(
            "UPDATE clipboard_items SET is_deleted = 0, updated_at = MAX(updated_at, COALESCE(?, updated_at))
             WHERE id = ? AND is_deleted = 1",
        )
        .bind(newest_ts)
        .bind(id)
        .execute(&mut *tx)
        .await?;
        if res.rows_affected() == 0 {
            tx.rollback().await?;
            return Ok(false);
        }
        tx.commit().await?;

        if let Ok(Some(item)) = self.find_by_id(id).await {
            self.update_fts(&item).await;
            let tags = parse_user_tags(item.tags.as_deref());
            self.sync_user_tag_index_for_tags(&tags).await?;
        }
        Ok(true)
    }

    /// Permanently remove soft-deleted rows (skipping IDs still inside the Undo grace window)
    /// and return image targets for off-thread file cleanup.
    pub async fn purge_soft_deleted(
        &self,
        exclude_ids: &HashSet<String>,
    ) -> Result<Vec<CleanupTarget>, sqlx::Error> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let rows: Vec<(String, String, Option<String>)> =
            sqlx::query_as("SELECT id, type, image_paths FROM clipboard_items WHERE is_deleted = 1")
                .fetch_all(&mut *tx)
                .await?;
        let mut targets = Vec::new();
        for (id, type_, image_paths) in rows {
            if exclude_ids.contains(&id) {
                continue;
            }
            Self::delete_fts_entry_in_tx(&mut tx, &id).await?;
            Self::delete_rich_format_in_tx(&mut tx, &id).await?;
            sqlx::query("DELETE FROM collector_uploads WHERE item_id = ?")
                .bind(&id)
                .execute(&mut *tx)
                .await?;
            sqlx::query("DELETE FROM clipboard_items WHERE id = ? AND is_deleted = 1")
                .bind(&id)
                .execute(&mut *tx)
                .await?;
            targets.push(CleanupTarget {
                id,
                type_,
                image_paths,
            });
        }
        tx.commit().await?;
        Ok(targets)
    }

    /// Return all active text/link/code items with full content for JSON backup export.
    pub async fn list_exportable_text_items(&self) -> Result<Vec<ClipboardItem>, sqlx::Error> {
        sqlx::query_as::<_, ClipboardItem>(
            "SELECT * FROM clipboard_items
             WHERE is_deleted = 0 AND type IN ('text', 'link', 'code')
             ORDER BY created_at DESC, id DESC",
        )
        .fetch_all(&self.pool)
        .await
    }

    /// Count active non-text items (images/files) skipped by portable JSON backups.
    pub async fn count_non_text_active_items(&self) -> Result<i64, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM clipboard_items
             WHERE is_deleted = 0 AND type NOT IN ('text', 'link', 'code')",
        )
        .fetch_one(&self.pool)
        .await
    }

    /// Count active items created at or after `since_ts` (for tray tooltip daily count).
    pub async fn count_items_since(&self, since_ts: i64) -> Result<i64, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM clipboard_items
             WHERE is_deleted = 0 AND created_at >= ?",
        )
        .bind(since_ts)
        .fetch_one(&self.pool)
        .await
    }

    /// Automatically clean up truncated fragment item in recent history if an assembled/full text supersedes it.
    pub async fn cleanup_truncated_prefix(
        &self,
        assembled_text: &str,
        window_seconds: i64,
    ) -> Result<Option<String>, sqlx::Error> {
        let min_created_at = chrono::Utc::now().timestamp() - window_seconds;
        let candidates = sqlx::query_as::<_, ClipboardItem>(
            r#"
            SELECT * FROM clipboard_items 
            WHERE is_deleted = 0 
              AND is_favorite = 0 
              AND type = 'text'
              AND created_at >= ?
            ORDER BY created_at DESC, updated_at DESC 
            LIMIT 3
            "#,
        )
        .bind(min_created_at)
        .fetch_all(&self.pool)
        .await?;

        for candidate in candidates {
            if let Some(content) = &candidate.content {
                if content.len() >= 1000
                    && content.len() < assembled_text.len()
                    && assembled_text.starts_with(content)
                {
                    println!(
                        "[ChunkProtocol] Found matching truncated fragment item '{}' (len: {}), cleaning up in favor of assembled text (len: {})",
                        candidate.id,
                        content.len(),
                        assembled_text.len()
                    );
                    self.delete(&candidate.id).await?;
                    return Ok(Some(candidate.id));
                }
            }
        }

        Ok(None)
    }

    pub async fn update_ocr_text(&self, id: &str, ocr_text: &str) -> Result<(), sqlx::Error> {
        sqlx::query(
            r#"
            UPDATE clipboard_items SET
                ocr_text = ?, updated_at = ?
            WHERE id = ?
            "#,
        )
        .bind(ocr_text)
        .bind(chrono::Utc::now().timestamp())
        .bind(id)
        .execute(&self.pool)
        .await?;

        // Re-index FTS for this item
        if let Ok(Some(item)) = self.find_by_id(id).await {
            self.update_fts(&item).await;
        }

        Ok(())
    }

    pub async fn repair_image_paths(&self, id: &str, image_paths: &str) -> Result<(), sqlx::Error> {
        sqlx::query("UPDATE clipboard_items SET image_paths = ? WHERE id = ? AND is_deleted = 0")
            .bind(image_paths)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn update_metadata_only(&self, id: &str, metadata: &str) -> Result<(), sqlx::Error> {
        sqlx::query(
            r#"
            UPDATE clipboard_items SET
                metadata = ?
            WHERE id = ?
            "#,
        )
        .bind(metadata)
        .bind(id)
        .execute(&self.pool)
        .await?;

        // Re-index FTS so AI titles, summaries, retrieval queries, and link preview titles
        // become immediately searchable without waiting for an app restart.
        if let Ok(Some(item)) = self.find_by_id(id).await {
            self.update_fts(&item).await;
        }

        Ok(())
    }

    pub async fn update_code_language(
        &self,
        id: &str,
        code_language: &str,
    ) -> Result<(), sqlx::Error> {
        // Update ONLY code_language without touching updated_at/tags/notes/favorite/pin
        // so background syntax detection never reorders history or clobbers user edits.
        sqlx::query(
            r#"
            UPDATE clipboard_items SET
                code_language = ?
            WHERE id = ? AND is_deleted = 0
            "#,
        )
        .bind(code_language)
        .bind(id)
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    pub async fn touch(&self, id: &str) -> Result<(), sqlx::Error> {
        let now = chrono::Utc::now().timestamp();
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;

        let item: Option<(bool, Option<i64>)> = sqlx::query_as(
            "SELECT is_favorite, favorite_order FROM clipboard_items WHERE id = ? AND is_deleted = 0",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;

        if let Some((true, current_order)) = item {
            match current_order {
                Some(order) if order > 1 => {
                    sqlx::query(
                        "UPDATE clipboard_items
                         SET favorite_order = favorite_order + 1
                         WHERE is_deleted = 0 AND is_favorite = 1 AND favorite_order > 0 AND favorite_order < ? AND id != ?",
                    )
                    .bind(order)
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;

                    sqlx::query(
                        "UPDATE clipboard_items
                         SET favorite_order = 1, updated_at = ?
                         WHERE id = ?",
                    )
                    .bind(now)
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                }
                Some(1) => {
                    sqlx::query("UPDATE clipboard_items SET updated_at = ? WHERE id = ?")
                        .bind(now)
                        .bind(id)
                        .execute(&mut *tx)
                        .await?;
                }
                None | Some(_) => {
                    sqlx::query(
                        "UPDATE clipboard_items
                         SET favorite_order = CASE
                           WHEN favorite_order IS NULL OR favorite_order <= 0 THEN 2
                           ELSE favorite_order + 1
                         END
                         WHERE is_deleted = 0 AND is_favorite = 1 AND id != ?",
                    )
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;

                    sqlx::query(
                        "UPDATE clipboard_items
                         SET favorite_order = 1, updated_at = ?
                         WHERE id = ?",
                    )
                    .bind(now)
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                }
            }
        } else {
            sqlx::query("UPDATE clipboard_items SET updated_at = ? WHERE id = ?")
                .bind(now)
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }

        tx.commit().await?;
        Ok(())
    }

    pub async fn find_by_id(&self, id: &str) -> Result<Option<ClipboardItem>, sqlx::Error> {
        let item = sqlx::query_as::<_, ClipboardItem>(
            "SELECT * FROM clipboard_items WHERE id = ? AND is_deleted = 0 LIMIT 1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;

        Ok(item)
    }

    /// Return favorite items in persisted collection order using bounded light projection.
    /// Full payloads (`content` / `ocr_text`) are hydrated on demand via `get_item_by_id`.
    pub async fn get_collection_favorite_items(&self) -> Result<Vec<ClipboardItem>, sqlx::Error> {
        let sql = format!(
            "SELECT {columns}
             FROM clipboard_items
             WHERE is_deleted = 0 AND is_favorite = 1
             ORDER BY
               CASE WHEN favorite_order IS NULL OR favorite_order <= 0 THEN 1 ELSE 0 END ASC,
               favorite_order ASC,
               updated_at DESC,
               created_at DESC,
               id DESC",
            columns = light_projection_columns(),
        );
        let items = sqlx::query_as::<_, ClipboardItem>(&sql)
            .fetch_all(&self.pool)
            .await?;

        Ok(items)
    }

    pub async fn set_favorite(&self, id: &str, favorite: bool) -> Result<(), sqlx::Error> {
        if favorite {
            let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
            sqlx::query(
                "UPDATE clipboard_items
                 SET favorite_order = CASE
                   WHEN favorite_order IS NULL OR favorite_order <= 0 THEN 2
                   ELSE favorite_order + 1
                 END
                 WHERE is_deleted = 0 AND is_favorite = 1 AND id != ?",
            )
            .bind(id)
            .execute(&mut *tx)
            .await?;
            // Preserve `updated_at` so favoriting an item never jumps it to the top of History;
            // Collection ordering uses `favorite_order ASC` independently.
            sqlx::query(
                "UPDATE clipboard_items
                 SET is_favorite = 1,
                     favorite_order = 1
                 WHERE id = ?",
            )
            .bind(id)
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            return Ok(());
        }

        sqlx::query(
            "UPDATE clipboard_items
             SET is_favorite = 0, favorite_order = NULL
             WHERE id = ?",
        )
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn reorder_collection_favorite_items(
        &self,
        ordered_ids: &[String],
    ) -> Result<(), sqlx::Error> {
        let existing_ids = self
            .get_collection_favorite_items()
            .await?
            .into_iter()
            .map(|item| item.id)
            .collect::<Vec<String>>();

        if existing_ids.is_empty() {
            return Ok(());
        }

        let existing_set = existing_ids.iter().cloned().collect::<HashSet<String>>();

        let mut normalized = Vec::with_capacity(existing_ids.len());
        let mut seen = HashSet::new();

        for id in ordered_ids {
            if !existing_set.contains(id) {
                continue;
            }
            if seen.insert(id.clone()) {
                normalized.push(id.clone());
            }
        }

        for id in existing_ids {
            if seen.insert(id.clone()) {
                normalized.push(id);
            }
        }

        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        for (idx, id) in normalized.iter().enumerate() {
            sqlx::query("UPDATE clipboard_items SET favorite_order = ? WHERE id = ?")
                .bind((idx as i64) + 1)
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;

        Ok(())
    }

    // ========== FTS5 Full-Text Search ==========

}
