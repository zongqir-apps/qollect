use super::ClipboardRepository;
use crate::core::models::ClipboardItem;

impl ClipboardRepository {
    pub async fn get_recent_unuploaded_collector_items(
        &self,
        since: i64,
        limit: i32,
    ) -> Result<Vec<ClipboardItem>, sqlx::Error> {
        let items = sqlx::query_as::<_, ClipboardItem>(
            r#"
            SELECT ci.*
            FROM clipboard_items ci
            LEFT JOIN collector_uploads cu ON cu.item_id = ci.id
            WHERE ci.is_deleted = 0
              AND ci.created_at >= ?
              AND ci.type IN ('text', 'link')
              AND cu.item_id IS NULL
            ORDER BY ci.created_at ASC
            LIMIT ?
            "#,
        )
        .bind(since)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        Ok(items)
    }

    pub async fn count_recent_unuploaded_collector_items(
        &self,
        since: i64,
    ) -> Result<i64, sqlx::Error> {
        sqlx::query_scalar(
            r#"
            SELECT COUNT(*)
            FROM clipboard_items ci
            LEFT JOIN collector_uploads cu ON cu.item_id = ci.id
            WHERE ci.is_deleted = 0
              AND ci.created_at >= ?
              AND ci.type IN ('text', 'link')
              AND cu.item_id IS NULL
            "#,
        )
        .bind(since)
        .fetch_one(&self.pool)
        .await
    }

    pub async fn count_collector_uploads_since(&self, since: i64) -> Result<i64, sqlx::Error> {
        sqlx::query_scalar("SELECT COUNT(*) FROM collector_uploads WHERE uploaded_at >= ?")
            .bind(since)
            .fetch_one(&self.pool)
            .await
    }

    pub async fn mark_collector_uploaded(&self, item_id: &str) -> Result<(), sqlx::Error> {
        let now = chrono::Utc::now().timestamp();
        sqlx::query(
            r#"
            INSERT INTO collector_uploads (item_id, uploaded_at)
            VALUES (?, ?)
            ON CONFLICT(item_id) DO UPDATE SET uploaded_at = excluded.uploaded_at
            "#,
        )
        .bind(item_id)
        .bind(now)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn prune_collector_uploads(&self, before: i64) -> Result<(), sqlx::Error> {
        sqlx::query("DELETE FROM collector_uploads WHERE uploaded_at < ?")
            .bind(before)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}
