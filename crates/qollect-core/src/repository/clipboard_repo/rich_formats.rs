use super::ClipboardRepository;
use crate::core::models::{
    RichClipboardPayload, MAX_RICH_FORMAT_BYTES, MAX_RICH_FORMAT_TOTAL_BYTES,
};

impl ClipboardRepository {
    /// Persist bounded `CF_HTML` / `RTF` bytes for an item.
    /// Silently ignores empty or oversized payloads so callers cannot bloat SQLite.
    pub async fn save_rich_format(
        &self,
        item_id: &str,
        payload: &RichClipboardPayload,
    ) -> Result<bool, sqlx::Error> {
        let html = payload
            .html
            .as_deref()
            .filter(|b| !b.is_empty() && b.len() <= MAX_RICH_FORMAT_BYTES);
        let rtf = payload
            .rtf
            .as_deref()
            .filter(|b| !b.is_empty() && b.len() <= MAX_RICH_FORMAT_BYTES);

        let total_bytes = html.map_or(0, |b| b.len()) + rtf.map_or(0, |b| b.len());
        if total_bytes == 0 || total_bytes > MAX_RICH_FORMAT_TOTAL_BYTES {
            return Ok(false);
        }

        let now = chrono::Utc::now().timestamp();
        sqlx::query(
            r#"
            INSERT OR REPLACE INTO clipboard_rich_formats (
                item_id, html_bytes, rtf_bytes, byte_size, updated_at
            ) VALUES (?, ?, ?, ?, ?)
            "#,
        )
        .bind(item_id)
        .bind(html)
        .bind(rtf)
        .bind(total_bytes as i64)
        .bind(now)
        .execute(&self.pool)
        .await?;

        Ok(true)
    }

    /// Fetch persisted `CF_HTML` / `RTF` bytes on demand (invoked only during non-plain-text paste).
    pub async fn get_rich_format(
        &self,
        item_id: &str,
    ) -> Result<Option<RichClipboardPayload>, sqlx::Error> {
        let row: Option<(Option<Vec<u8>>, Option<Vec<u8>>)> = sqlx::query_as(
            "SELECT html_bytes, rtf_bytes FROM clipboard_rich_formats WHERE item_id = ?",
        )
        .bind(item_id)
        .fetch_optional(&self.pool)
        .await?;

        let Some((html, rtf)) = row else {
            return Ok(None);
        };

        let payload = RichClipboardPayload {
            html: html.filter(|b| !b.is_empty()),
            rtf: rtf.filter(|b| !b.is_empty()),
        };
        if payload.is_empty() {
            Ok(None)
        } else {
            Ok(Some(payload))
        }
    }

    pub async fn delete_rich_format(&self, item_id: &str) -> Result<(), sqlx::Error> {
        sqlx::query("DELETE FROM clipboard_rich_formats WHERE item_id = ?")
            .bind(item_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub(super) async fn delete_rich_format_in_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        item_id: &str,
    ) -> Result<(), sqlx::Error> {
        sqlx::query("DELETE FROM clipboard_rich_formats WHERE item_id = ?")
            .bind(item_id)
            .execute(&mut **tx)
            .await?;
        Ok(())
    }

    #[cfg(test)]
    pub async fn count_rich_formats(&self) -> Result<i64, sqlx::Error> {
        sqlx::query_scalar("SELECT COUNT(*) FROM clipboard_rich_formats")
            .fetch_one(&self.pool)
            .await
    }
}
