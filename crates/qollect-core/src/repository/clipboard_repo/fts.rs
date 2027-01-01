use super::{search_projection_columns, ClipboardRepository};
use crate::core::models::{ClipboardItem, SearchFilters};
use crate::core::tokenizer;
use crate::repository::filter_sql;
use sqlx::{QueryBuilder, Sqlite};
use std::collections::HashSet;

impl ClipboardRepository {
    async fn user_tag_exists_in_active_items(&self, tag: &str) -> Result<bool, sqlx::Error> {
        let exists: i64 = sqlx::query_scalar(
            r#"
            SELECT EXISTS (
                SELECT 1
                FROM clipboard_items AS ci
                WHERE ci.is_deleted = 0
                  AND ci.tags IS NOT NULL
                  AND json_valid(ci.tags) = 1
                  AND EXISTS (
                      SELECT 1
                      FROM json_each(ci.tags) AS j
                      WHERE TRIM(CAST(j.value AS TEXT)) = ?
                  )
                LIMIT 1
            )
            "#,
        )
        .bind(tag)
        .fetch_one(&self.pool)
        .await?;

        Ok(exists > 0)
    }

    /// Fast path for inserts where all listed tags are known to exist on the newly inserted active item,
    /// avoiding N full-table `json_each(tags)` scans per clipboard capture.
    pub(super) async fn record_user_tags_present(
        &self,
        tags: &HashSet<String>,
    ) -> Result<(), sqlx::Error> {
        if tags.is_empty() {
            return Ok(());
        }
        let now = chrono::Utc::now().timestamp();
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        for tag in tags {
            sqlx::query("INSERT OR REPLACE INTO user_tag_index (tag, updated_at) VALUES (?, ?)")
                .bind(tag)
                .bind(now)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub(super) async fn sync_user_tag_index_for_tags(
        &self,
        tags: &HashSet<String>,
    ) -> Result<(), sqlx::Error> {
        if tags.is_empty() {
            return Ok(());
        }

        let now = chrono::Utc::now().timestamp();
        for tag in tags {
            if self.user_tag_exists_in_active_items(tag).await? {
                sqlx::query(
                    "INSERT OR REPLACE INTO user_tag_index (tag, updated_at) VALUES (?, ?)",
                )
                .bind(tag)
                .bind(now)
                .execute(&self.pool)
                .await?;
            } else {
                sqlx::query("DELETE FROM user_tag_index WHERE tag = ?")
                    .bind(tag)
                    .execute(&self.pool)
                    .await?;
            }
        }

        Ok(())
    }


    /// v6: adds `clipboard_fts_map(item_id -> fts_rowid)` for O(log N) VACUUM-safe FTS deletes/updates.
    /// FTS index version — bump this when tokenizer logic or FTS schema changes to trigger rebuild.
    /// v7: adds CJK adjacent bigram tokens and ASCII camelCase/snake_case subword tokens.
    /// v8: replaces `jieba-rs` with zero-dependency CJK bigram/unigram + ASCII camelCase/snake_case tokenizer.
    /// v9: adds static CJK full-pinyin, initials prefix windows, and polyphonic bigram tokens.
    pub(super) const FTS_VERSION: i64 = 9;

    pub(super) async fn delete_fts_entry_in_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        item_id: &str,
    ) -> Result<(), sqlx::Error> {
        let mapped_rowid: Option<i64> =
            sqlx::query_scalar("SELECT fts_rowid FROM clipboard_fts_map WHERE item_id = ?")
                .bind(item_id)
                .fetch_optional(&mut **tx)
                .await?;

        if let Some(fts_rowid) = mapped_rowid {
            sqlx::query("DELETE FROM clipboard_fts WHERE rowid = ?")
                .bind(fts_rowid)
                .execute(&mut **tx)
                .await?;
            sqlx::query("DELETE FROM clipboard_fts_map WHERE item_id = ?")
                .bind(item_id)
                .execute(&mut **tx)
                .await?;
        }
        Ok(())
    }


    pub(super) fn build_fts_tokens(
        content: Option<&str>,
        ocr_text: Option<&str>,
        user_note: Option<&str>,
        metadata: Option<&str>,
        tags: Option<&str>,
    ) -> (String, String, String, String, String, String) {
        let content_tokens = tokenizer::tokenize(content.unwrap_or(""));
        let ocr_tokens = tokenizer::tokenize(ocr_text.unwrap_or(""));
        let note_tokens = tokenizer::tokenize(user_note.unwrap_or(""));

        let mut title_parts: Vec<String> = Vec::new();
        let mut query_tokens = String::new();

        if let Some(metadata_str) = metadata {
            if let Ok(meta_val) = serde_json::from_str::<serde_json::Value>(metadata_str) {
                if let Some(app) = meta_val.get("source_app").and_then(|v| v.as_str()) {
                    title_parts.push(app.to_string());
                }
                if let Some(win_title) = meta_val.get("window_title").and_then(|v| v.as_str()) {
                    title_parts.push(win_title.to_string());
                }
                if let Some(naming_title) = meta_val
                    .get("naming")
                    .and_then(|n| n.get("title"))
                    .and_then(|v| v.as_str())
                {
                    title_parts.push(naming_title.to_string());
                }
                if let Some(link_title) = meta_val
                    .get("link_preview")
                    .and_then(|lp| lp.get("title"))
                    .and_then(|v| v.as_str())
                {
                    title_parts.push(link_title.to_string());
                }
                if let Some(retrieval) = meta_val.get("ai_retrieval") {
                    if let Some(summary) = retrieval.get("summary").and_then(|v| v.as_str()) {
                        title_parts.push(summary.to_string());
                    }
                    if let Some(queries) = retrieval.get("queries").and_then(|v| v.as_array()) {
                        let query_strings: Vec<&str> =
                            queries.iter().filter_map(|q| q.as_str()).collect();
                        if !query_strings.is_empty() {
                            query_tokens = tokenizer::tokenize(&query_strings.join(" "));
                        }
                    }
                }
                if let Some(translated_text) = meta_val
                    .get("translation")
                    .and_then(|tr| tr.get("text"))
                    .and_then(|v| v.as_str())
                {
                    let trimmed = translated_text.trim();
                    if !trimmed.is_empty() {
                        title_parts.push(trimmed.to_string());
                    }
                }
            }
        }

        let mut tag_parts: Vec<String> = Vec::new();
        if let Some(tags_json) = tags {
            if let Ok(parsed_tags) = serde_json::from_str::<Vec<String>>(tags_json) {
                for raw_tag in parsed_tags {
                    let trimmed = raw_tag.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    tag_parts.push(trimmed.to_string());
                    if let Some(stripped) = trimmed
                        .strip_prefix("AI:")
                        .or_else(|| trimmed.strip_prefix("ai:"))
                    {
                        let clean = stripped.trim();
                        if !clean.is_empty() {
                            tag_parts.push(clean.to_string());
                        }
                    }
                }
            }
        }

        let combined_titles = title_parts.join(" ");
        let title_tokens = tokenizer::tokenize(&combined_titles);
        let tag_tokens = if tag_parts.is_empty() {
            String::new()
        } else {
            tokenizer::tokenize(&tag_parts.join(" "))
        };
        (
            content_tokens,
            ocr_tokens,
            note_tokens,
            title_tokens,
            query_tokens,
            tag_tokens,
        )
    }

    pub(super) async fn insert_fts(&self, item: &ClipboardItem) {
        // Always replace atomically via delete+insert inside BEGIN IMMEDIATE so concurrent
        // insert/update tasks can never leave duplicate item_id rows in clipboard_fts.
        self.update_fts(item).await;
    }

    pub(super) async fn update_fts(&self, item: &ClipboardItem) {
        let content_owned = item.content.clone();
        let ocr_owned = item.ocr_text.clone();
        let note_owned = item.user_note.clone();
        let metadata_owned = item.metadata.clone();
        let tags_owned = item.tags.clone();

        let Ok((content_tokens, ocr_tokens, note_tokens, title_tokens, query_tokens, tag_tokens)) =
            tokio::task::spawn_blocking(move || {
                Self::build_fts_tokens(
                    content_owned.as_deref(),
                    ocr_owned.as_deref(),
                    note_owned.as_deref(),
                    metadata_owned.as_deref(),
                    tags_owned.as_deref(),
                )
            })
            .await
        else {
            eprintln!("[FTS] tokenize blocking task panicked for {}", item.id);
            return;
        };

        if let Ok(mut tx) = self.pool.begin_with("BEGIN IMMEDIATE").await {
            let del_res = Self::delete_fts_entry_in_tx(&mut tx, &item.id).await;
            let ins_res = sqlx::query(
                "INSERT INTO clipboard_fts (item_id, content_tokens, ocr_tokens, note_tokens, title_tokens, ai_query_tokens, tag_tokens) VALUES (?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(&item.id)
            .bind(&content_tokens)
            .bind(&ocr_tokens)
            .bind(&note_tokens)
            .bind(&title_tokens)
            .bind(&query_tokens)
            .bind(&tag_tokens)
            .execute(&mut *tx)
            .await;

            match (del_res, ins_res) {
                (Ok(()), Ok(result)) => {
                    let map_res = sqlx::query(
                        "INSERT OR REPLACE INTO clipboard_fts_map (item_id, fts_rowid) VALUES (?, ?)",
                    )
                    .bind(&item.id)
                    .bind(result.last_insert_rowid())
                    .execute(&mut *tx)
                    .await;
                    if map_res.is_ok() {
                        if let Err(e) = tx.commit().await {
                            eprintln!("[FTS] transactional commit failed for {}: {}", item.id, e);
                        }
                    } else {
                        eprintln!("[FTS] failed to persist clipboard_fts_map for {}", item.id);
                    }
                }
                _ => {
                    eprintln!("[FTS] transactional update failed for {}", item.id);
                }
            }
        }
    }

    pub(super) async fn search_fts_ids(
        &self,
        query: &str,
        filters: &SearchFilters,
        limit: i32,
    ) -> Result<(Vec<String>, bool), sqlx::Error> {
        let query_owned = query.to_string();
        let match_expr = tokio::task::spawn_blocking(move || {
            tokenizer::tokenize_for_query(&query_owned)
        })
        .await
        .unwrap_or_default();
        if match_expr.is_empty() {
            return Ok((vec![], false));
        }

        let mut qb = QueryBuilder::<Sqlite>::new(
            "SELECT DISTINCT ci.id FROM clipboard_fts fts INNER JOIN clipboard_items ci ON ci.id = fts.item_id WHERE clipboard_fts MATCH ",
        );
        qb.push_bind(match_expr);
        qb.push(" AND ci.is_deleted = 0");
        filter_sql::push_common_search_filters(&mut qb, filters, &filter_sql::ALIASED_CI_COLUMNS);
        qb.push(" ORDER BY ci.is_favorite DESC, ci.updated_at DESC, ci.id DESC LIMIT ");
        qb.push_bind(limit);

        let rows: Vec<(String,)> = qb.build_query_as().fetch_all(&self.pool).await?;
        Ok((rows.into_iter().map(|(id,)| id).collect(), true))
    }

    pub(super) async fn search_fts(
        &self,
        query: &str,
        filters: &SearchFilters,
        limit: i32,
    ) -> Result<(Vec<ClipboardItem>, bool), sqlx::Error> {
        let query_owned = query.to_string();
        let match_expr = tokio::task::spawn_blocking(move || {
            tokenizer::tokenize_for_query(&query_owned)
        })
        .await
        .unwrap_or_default();
        if match_expr.is_empty() {
            return Ok((vec![], false));
        }

        // Two-phase CTE: Phase 1 resolves and sorts top-N IDs via the covering index
        // `idx_items_search_rank` without touching overflow pages; Phase 2 projects
        // truncated preview columns + raw-format existence only for the winning <= limit rows.
        let mut qb = QueryBuilder::<Sqlite>::new(
            "WITH top_ids AS (SELECT DISTINCT ci.id, ci.is_favorite, ci.updated_at FROM clipboard_fts fts INNER JOIN clipboard_items ci ON ci.id = fts.item_id WHERE clipboard_fts MATCH ",
        );
        qb.push_bind(match_expr);
        qb.push(" AND ci.is_deleted = 0");
        filter_sql::push_common_search_filters(&mut qb, filters, &filter_sql::ALIASED_CI_COLUMNS);
        qb.push(" ORDER BY ci.is_favorite DESC, ci.updated_at DESC, ci.id DESC LIMIT ");
        qb.push_bind(limit);
        qb.push(") SELECT ");
        qb.push(search_projection_columns("ci"));
        qb.push(" FROM top_ids t INNER JOIN clipboard_items ci ON ci.id = t.id ORDER BY t.is_favorite DESC, t.updated_at DESC, t.id DESC");

        let items = qb
            .build_query_as::<ClipboardItem>()
            .fetch_all(&self.pool)
            .await?;

        Ok((items, true))
    }

    // ========== Auto Cleanup ==========

}
