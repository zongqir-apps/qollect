use super::{parse_user_tags, CleanupTarget, ClipboardRepository};
use std::collections::HashSet;

impl ClipboardRepository {
    async fn hard_delete_cleanup_rows_in_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        rows: Vec<(String, String, Option<String>, Option<String>)>,
    ) -> Result<(Vec<CleanupTarget>, HashSet<String>), sqlx::Error> {
        if rows.is_empty() {
            return Ok((vec![], HashSet::new()));
        }

        let mut affected_user_tags = HashSet::new();
        let mut deleted_targets = Vec::with_capacity(rows.len());

        for (id, type_, image_paths, tags) in rows {
            // Re-verify protection predicates inside the IMMEDIATE write transaction so a
            // concurrent favorite cannot be hard-deleted by a stale candidate snapshot.
            let res = sqlx::query(
                "DELETE FROM clipboard_items WHERE id = ? AND is_deleted = 0 AND is_favorite = 0",
            )
            .bind(&id)
            .execute(&mut **tx)
            .await?;
            if res.rows_affected() == 0 {
                continue;
            }
            Self::delete_fts_entry_in_tx(tx, &id).await?;
            let _ = sqlx::query("DELETE FROM clipboard_raw_formats WHERE item_id = ?")
                .bind(&id)
                .execute(&mut **tx)
                .await;
            sqlx::query("DELETE FROM collector_uploads WHERE item_id = ?")
                .bind(&id)
                .execute(&mut **tx)
                .await?;
            affected_user_tags.extend(parse_user_tags(tags.as_deref()));
            deleted_targets.push(CleanupTarget {
                id,
                type_,
                image_paths,
            });
        }

        Ok((deleted_targets, affected_user_tags))
    }

    /// Find and hard-delete expired items. Returns targets for file cleanup.
    pub async fn cleanup_expired_items(
        &self,
        max_items: u32,
        max_age_days: u32,
    ) -> Result<Vec<CleanupTarget>, sqlx::Error> {
        let age_cutoff = chrono::Utc::now().timestamp() - (max_age_days as i64) * 86400;

        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;

        // Count non-protected items inside the write transaction to prevent TOCTOU races
        let (total_unprotected,): (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM clipboard_items WHERE is_deleted = 0 AND is_favorite = 0",
        )
        .fetch_one(&mut *tx)
        .await?;

        let excess = if total_unprotected > max_items as i64 {
            total_unprotected - max_items as i64
        } else {
            0
        };

        // Select candidates: aged out OR excess (oldest updated_at first so actively reused items stay safe)
        let rows: Vec<(String, String, Option<String>, Option<String>)> = sqlx::query_as(
            r#"SELECT id, type, image_paths, tags FROM clipboard_items
               WHERE is_deleted = 0 AND is_favorite = 0
               AND (updated_at < ? OR id IN (
                   SELECT id FROM clipboard_items
                   WHERE is_deleted = 0 AND is_favorite = 0
                   ORDER BY updated_at ASC, id ASC
                   LIMIT ?
               ))
               ORDER BY updated_at ASC, id ASC"#,
        )
        .bind(age_cutoff)
        .bind(excess)
        .fetch_all(&mut *tx)
        .await?;

        let (targets, affected_user_tags) =
            Self::hard_delete_cleanup_rows_in_tx(&mut tx, rows).await?;
        tx.commit().await?;

        if !affected_user_tags.is_empty() {
            self.sync_user_tag_index_for_tags(&affected_user_tags)
                .await?;
        }

        Ok(targets)
    }

    /// Hard-delete recent unprotected items updated after cutoff timestamp.
    pub async fn cleanup_recent_items_since(
        &self,
        cutoff_ts: i64,
    ) -> Result<Vec<CleanupTarget>, sqlx::Error> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;

        let rows: Vec<(String, String, Option<String>, Option<String>)> = sqlx::query_as(
            r#"SELECT id, type, image_paths, tags FROM clipboard_items
               WHERE is_deleted = 0 AND is_favorite = 0
               AND updated_at >= ?
               ORDER BY updated_at ASC, id ASC"#,
        )
        .bind(cutoff_ts)
        .fetch_all(&mut *tx)
        .await?;

        let (targets, affected_user_tags) =
            Self::hard_delete_cleanup_rows_in_tx(&mut tx, rows).await?;
        tx.commit().await?;

        if !affected_user_tags.is_empty() {
            self.sync_user_tag_index_for_tags(&affected_user_tags)
                .await?;
        }

        Ok(targets)
    }
}
