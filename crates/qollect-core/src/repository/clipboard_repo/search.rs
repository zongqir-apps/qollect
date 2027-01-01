use super::{ClipboardRepository, search_projection_columns};
use crate::core::models::{ClipboardItem, SearchFilters};
use crate::repository::filter_sql;
use sqlx::{QueryBuilder, Sqlite};
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};

const RECENT_SUBSTRING_WINDOW: i32 = 500;
const REGEX_SCAN_WINDOW: i32 = 2_000;
const REGEX_SIZE_LIMIT_BYTES: usize = 1 << 20;

fn compile_search_regex(raw: &str) -> Option<regex::Regex> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (pattern, case_insensitive) = if let Some(inner) = trimmed
        .strip_prefix('/')
        .and_then(|s| s.strip_suffix("/i"))
    {
        (inner, true)
    } else if let Some(inner) = trimmed
        .strip_prefix('/')
        .and_then(|s| s.strip_suffix('/'))
    {
        (inner, false)
    } else {
        (trimmed, false)
    };
    if pattern.is_empty() {
        return None;
    }
    regex::RegexBuilder::new(pattern)
        .case_insensitive(case_insensitive)
        .size_limit(REGEX_SIZE_LIMIT_BYTES)
        .dfa_size_limit(REGEX_SIZE_LIMIT_BYTES)
        .build()
        .ok()
}

fn fields_match_regex(
    re: &regex::Regex,
    content: Option<&str>,
    ocr_text: Option<&str>,
    user_note: Option<&str>,
    metadata: Option<&str>,
    tags: Option<&str>,
) -> bool {
    content.is_some_and(|s| re.is_match(s))
        || ocr_text.is_some_and(|s| re.is_match(s))
        || user_note.is_some_and(|s| re.is_match(s))
        || metadata.is_some_and(|s| re.is_match(s))
        || tags.is_some_and(|s| re.is_match(s))
}

fn is_search_cancelled(cancel_token: Option<(&AtomicU64, u64)>) -> bool {
    cancel_token.is_some_and(|(counter, expected)| counter.load(Ordering::Relaxed) != expected)
}

/// Queries that frequently miss FTS5 prefix indexing when matching mid-token substrings
/// (e.g., phone/order digits like `"392"` inside `"13800139204"`, literals with symbols like `"v1.4.9"` / `"foo-bar"`).
fn should_supplement_recent_substring_like(query: &str, fts_hit_count: usize, merged_len: usize, limit: i32) -> bool {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return false;
    }
    if fts_hit_count == 0 || merged_len < (limit as usize) {
        return true;
    }
    trimmed.chars().any(|c| c.is_ascii_digit() || (!c.is_alphanumeric() && !c.is_whitespace()))
}


impl ClipboardRepository {
    pub async fn get_user_tags(
        &self,
        query: Option<&str>,
        limit: i32,
        only_favorite: bool,
    ) -> Result<Vec<String>, sqlx::Error> {
        let normalized_limit = limit.clamp(1, 200);
        let normalized_query = query.unwrap_or("").trim().to_ascii_lowercase();

        if !only_favorite {
            if normalized_query.is_empty() {
                let tags = sqlx::query_scalar::<_, String>(
                    "SELECT tag FROM user_tag_index
                     ORDER BY updated_at DESC, tag COLLATE NOCASE ASC
                     LIMIT ?",
                )
                .bind(normalized_limit)
                .fetch_all(&self.pool)
                .await?;
                return Ok(tags);
            }

            let like_pattern = filter_sql::like_contains_pattern(&normalized_query);
            let tags = sqlx::query_scalar::<_, String>(
                "SELECT tag FROM user_tag_index
                 WHERE LOWER(tag) LIKE ? ESCAPE '\\'
                 ORDER BY updated_at DESC, tag COLLATE NOCASE ASC
                 LIMIT ?",
            )
            .bind(like_pattern)
            .bind(normalized_limit)
            .fetch_all(&self.pool)
            .await?;
            return Ok(tags);
        }

        let like_pattern = filter_sql::like_contains_pattern(&normalized_query);
        let empty_query = normalized_query.is_empty();
        let tags = sqlx::query_scalar::<_, String>(
            r#"
            SELECT tag
            FROM (
                SELECT
                    TRIM(CAST(j.value AS TEXT)) AS tag,
                    MAX(ci.updated_at) AS latest_updated_at
                FROM clipboard_items AS ci
                JOIN json_each(ci.tags) AS j
                WHERE ci.is_deleted = 0
                  AND ci.tags IS NOT NULL
                  AND ci.tags != ''
                  AND ci.tags != '[]'
                  AND json_valid(ci.tags) = 1
                  AND TRIM(CAST(j.value AS TEXT)) != ''
                  AND SUBSTR(UPPER(TRIM(CAST(j.value AS TEXT))), 1, 3) != 'AI:'
                  AND ci.is_favorite = 1
                  AND (? = 1 OR LOWER(CAST(j.value AS TEXT)) LIKE ? ESCAPE '\')
                GROUP BY TRIM(CAST(j.value AS TEXT))
            ) AS t
            ORDER BY latest_updated_at DESC, tag COLLATE NOCASE ASC
            LIMIT ?
            "#,
        )
        .bind(empty_query)
        .bind(&like_pattern)
        .bind(normalized_limit)
        .fetch_all(&self.pool)
        .await?;

        Ok(tags)
    }

    pub async fn get_tag_facets(
        &self,
        limit: i32,
        only_favorite: bool,
    ) -> Result<Vec<crate::core::models::TagFacet>, sqlx::Error> {
        let normalized_limit = limit.clamp(1, 200);
        let rows: Vec<(String, i64, i64)> = sqlx::query_as(
            r#"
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
            LIMIT ?
            "#,
        )
        .bind(only_favorite)
        .bind(normalized_limit)
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|(tag, count, is_ai)| crate::core::models::TagFacet {
                tag,
                count,
                is_ai_only: is_ai != 0,
            })
            .collect())
    }

    fn rank_search_results(items: &mut [ClipboardItem], query: &str) {
        let lower_query = query.trim().to_lowercase();
        items.sort_by_cached_key(|item| {
            let note_score: u8 = if let Some(ref note) = item.user_note {
                let lower_note = note.trim().to_lowercase();
                if !lower_query.is_empty() && lower_note == lower_query {
                    3 // Exact alias/note match
                } else if !lower_query.is_empty() && lower_note.starts_with(&lower_query) {
                    2 // Prefix alias/note match
                } else if !lower_query.is_empty() && lower_note.contains(&lower_query) {
                    1 // Contains in note
                } else {
                    0
                }
            } else {
                0
            };
            let fav_score: u8 = if item.is_favorite { 1 } else { 0 };
            std::cmp::Reverse((note_score, fav_score, item.updated_at))
        });
    }

    pub async fn search(
        &self,
        query: &str,
        filters: &SearchFilters,
        limit: i32,
    ) -> Result<Vec<ClipboardItem>, sqlx::Error> {
        self.search_with_generation(query, filters, limit, None)
            .await
    }

    pub async fn search_with_generation(
        &self,
        query: &str,
        filters: &SearchFilters,
        limit: i32,
        cancel_token: Option<(&AtomicU64, u64)>,
    ) -> Result<Vec<ClipboardItem>, sqlx::Error> {
        if limit <= 0 || is_search_cancelled(cancel_token) {
            return Ok(vec![]);
        }
        let limit = limit.clamp(1, 5000);

        if let Some(raw_regex) = filters
            .regex_query
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return self
                .search_with_regex(query, filters, raw_regex, limit, cancel_token)
                .await;
        }

        // When there's a query, combine fast partial-index note recall + unified FTS5
        // (which now indexes content, ocr, note, title, AI queries, translations, AND tags).
        let mut merged_items: Vec<ClipboardItem> = Vec::new();
        let mut seen_ids: HashSet<String> = HashSet::new();
        let mut run_like_fallback = query.is_empty();

        if !query.is_empty() {
            // 1. Note / alias recall via partial covering index (scans only non-empty user_note rows)
            if let Ok(note_results) = self.search_notes_like(query, filters, limit).await {
                for item in note_results {
                    if seen_ids.insert(item.id.clone()) {
                        merged_items.push(item);
                    }
                }
            }

            if is_search_cancelled(cancel_token) {
                return Ok(vec![]);
            }

            // 2. Unified two-phase FTS5 search (covers content, OCR, notes, titles, AI intents, and tags)
            let mut fts_failed = false;
            let mut fts_skipped_no_tokens = false;
            let mut fts_hit_count = 0usize;
            match self.search_fts(query, filters, limit).await {
                Ok((results, had_tokens)) => {
                    fts_skipped_no_tokens = !had_tokens;
                    fts_hit_count = results.len();
                    for item in results {
                        if seen_ids.insert(item.id.clone()) {
                            merged_items.push(item);
                        }
                    }
                }
                Err(e) => {
                    fts_failed = true;
                    eprintln!("[FTS] search failed, falling back to LIKE: {}", e);
                }
            }

            if is_search_cancelled(cancel_token) {
                return Ok(vec![]);
            }

            // When FTS succeeded and produced results, still supplement a bounded recent-window
            // LIKE pass for mid-token digits/symbols or incomplete pages so a stale prefix/note hit
            // never hides a brand-new mid-string match (e.g. `"392"` inside `"13800139204"`).
            if !fts_failed && !fts_skipped_no_tokens && !merged_items.is_empty() {
                if should_supplement_recent_substring_like(query, fts_hit_count, merged_items.len(), limit) {
                    if let Ok(recent_like) = self
                        .search_recent_window_like(query, filters, limit, RECENT_SUBSTRING_WINDOW)
                        .await
                    {
                        for item in recent_like {
                            if seen_ids.insert(item.id.clone()) {
                                merged_items.push(item);
                            }
                        }
                    }
                }
                Self::rank_search_results(&mut merged_items, query);
                merged_items.truncate(limit as usize);
                return Ok(merged_items);
            }
            run_like_fallback = true;
        }

        if !run_like_fallback || is_search_cancelled(cancel_token) {
            return Ok(merged_items);
        }

        // Fallback (structured-only filter, FTS error/empty-token, OR >=2-char mid-word substring miss): two-phase CTE.
        let mut qb = QueryBuilder::<Sqlite>::new(
            "WITH top_ids AS (SELECT id, is_favorite, updated_at FROM clipboard_items WHERE is_deleted = 0",
        );

        filter_sql::push_common_search_filters(&mut qb, filters, &filter_sql::DIRECT_COLUMNS);

        if !query.is_empty() {
            let pattern = filter_sql::like_contains_pattern(query);
            let lower_pattern = filter_sql::like_contains_pattern(&query.to_ascii_lowercase());
            qb.push(" AND (content LIKE ");
            qb.push_bind(pattern.clone());
            qb.push(" ESCAPE '\\' OR ocr_text LIKE ");
            qb.push_bind(pattern.clone());
            qb.push(" ESCAPE '\\' OR user_note LIKE ");
            qb.push_bind(pattern.clone());
            qb.push(" ESCAPE '\\' OR metadata LIKE ");
            qb.push_bind(pattern);
            qb.push(" ESCAPE '\\' OR (tags IS NOT NULL AND tags != '[]' AND LOWER(tags) LIKE ");
            qb.push_bind(lower_pattern);
            qb.push(" ESCAPE '\\'))");
        }

        if !query.is_empty() {
            qb.push(" ORDER BY is_favorite DESC, updated_at DESC, id DESC LIMIT ");
        } else {
            qb.push(" ORDER BY updated_at DESC, id DESC LIMIT ");
        }
        qb.push_bind(limit);
        qb.push(") SELECT ");
        qb.push(search_projection_columns("ci"));
        qb.push(" FROM top_ids t INNER JOIN clipboard_items ci ON ci.id = t.id ORDER BY ");
        if !query.is_empty() {
            qb.push("t.is_favorite DESC, t.updated_at DESC, t.id DESC");
        } else {
            qb.push("t.updated_at DESC, t.id DESC");
        }

        let like_items = qb
            .build_query_as::<ClipboardItem>()
            .fetch_all(&self.pool)
            .await?;

        for item in like_items {
            if seen_ids.insert(item.id.clone()) {
                merged_items.push(item);
            }
        }

        if !query.is_empty() {
            Self::rank_search_results(&mut merged_items, query);
            merged_items.truncate(limit as usize);
        }

        Ok(merged_items)
    }

    /// Lightweight ID-only search used by CollectionBoard to avoid serializing megabytes
    /// of clipboard bodies/OCR over IPC when the caller already holds the favorite items.
    pub async fn search_ids(
        &self,
        query: &str,
        filters: &SearchFilters,
        limit: i32,
        cancel_token: Option<(&AtomicU64, u64)>,
    ) -> Result<Vec<String>, sqlx::Error> {
        if limit <= 0 || is_search_cancelled(cancel_token) {
            return Ok(vec![]);
        }
        let limit = limit.clamp(1, 6000);

        if let Some(raw_regex) = filters
            .regex_query
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return self
                .search_ids_with_regex(query, filters, raw_regex, limit, cancel_token)
                .await;
        }

        let mut merged_ids: Vec<String> = Vec::new();
        let mut seen_ids: HashSet<String> = HashSet::new();
        let mut run_like_fallback = query.is_empty();

        if !query.is_empty() {
            if let Ok(note_ids) = self.search_note_ids_like(query, filters, limit).await {
                for id in note_ids {
                    if seen_ids.insert(id.clone()) {
                        merged_ids.push(id);
                    }
                }
            }

            if is_search_cancelled(cancel_token) {
                return Ok(vec![]);
            }

            let mut fts_failed = false;
            let mut fts_skipped_no_tokens = false;
            let mut fts_hit_count = 0usize;
            match self.search_fts_ids(query, filters, limit).await {
                Ok((fts_ids, had_tokens)) => {
                    fts_skipped_no_tokens = !had_tokens;
                    fts_hit_count = fts_ids.len();
                    for id in fts_ids {
                        if seen_ids.insert(id.clone()) {
                            merged_ids.push(id);
                        }
                    }
                }
                Err(e) => {
                    fts_failed = true;
                    eprintln!("[FTS] search_ids failed, falling back to LIKE: {}", e);
                }
            }

            if is_search_cancelled(cancel_token) {
                return Ok(vec![]);
            }

            if !fts_failed && !fts_skipped_no_tokens && !merged_ids.is_empty() {
                if should_supplement_recent_substring_like(query, fts_hit_count, merged_ids.len(), limit) {
                    if let Ok(recent_ids) = self
                        .search_recent_window_ids_like(query, filters, limit, RECENT_SUBSTRING_WINDOW)
                        .await
                    {
                        for id in recent_ids {
                            if seen_ids.insert(id.clone()) {
                                merged_ids.push(id);
                            }
                        }
                    }
                }
                merged_ids.truncate(limit as usize);
                return Ok(merged_ids);
            }
            run_like_fallback = true;
        }

        if !run_like_fallback || is_search_cancelled(cancel_token) {
            return Ok(merged_ids);
        }

        let mut qb = QueryBuilder::<Sqlite>::new(
            "SELECT id FROM clipboard_items WHERE is_deleted = 0",
        );
        filter_sql::push_common_search_filters(&mut qb, filters, &filter_sql::DIRECT_COLUMNS);

        if !query.is_empty() {
            let pattern = filter_sql::like_contains_pattern(query);
            let lower_pattern = filter_sql::like_contains_pattern(&query.to_ascii_lowercase());
            qb.push(" AND (content LIKE ");
            qb.push_bind(pattern.clone());
            qb.push(" ESCAPE '\\' OR ocr_text LIKE ");
            qb.push_bind(pattern.clone());
            qb.push(" ESCAPE '\\' OR user_note LIKE ");
            qb.push_bind(pattern.clone());
            qb.push(" ESCAPE '\\' OR metadata LIKE ");
            qb.push_bind(pattern);
            qb.push(" ESCAPE '\\' OR (tags IS NOT NULL AND tags != '[]' AND LOWER(tags) LIKE ");
            qb.push_bind(lower_pattern);
            qb.push(" ESCAPE '\\')) ORDER BY is_favorite DESC, updated_at DESC, id DESC LIMIT ");
        } else {
            qb.push(" ORDER BY updated_at DESC, id DESC LIMIT ");
        }
        qb.push_bind(limit);

        let rows: Vec<(String,)> = qb.build_query_as().fetch_all(&self.pool).await?;
        for (id,) in rows {
            if seen_ids.insert(id.clone()) {
                merged_ids.push(id);
            }
        }
        merged_ids.truncate(limit as usize);
        Ok(merged_ids)
    }

    async fn search_note_ids_like(
        &self,
        query: &str,
        filters: &SearchFilters,
        limit: i32,
    ) -> Result<Vec<String>, sqlx::Error> {
        if query.is_empty() || limit <= 0 {
            return Ok(vec![]);
        }

        let pattern = filter_sql::like_contains_pattern(&query.to_ascii_lowercase());
        let mut qb = QueryBuilder::<Sqlite>::new(
            "SELECT id FROM clipboard_items WHERE is_deleted = 0 AND user_note IS NOT NULL AND user_note != ''",
        );
        filter_sql::push_common_search_filters(&mut qb, filters, &filter_sql::DIRECT_COLUMNS);
        qb.push(" AND LOWER(user_note) LIKE ");
        qb.push_bind(pattern);
        qb.push(" ESCAPE '\\' ORDER BY is_favorite DESC, updated_at DESC, id DESC LIMIT ");
        qb.push_bind(limit);

        let rows: Vec<(String,)> = qb.build_query_as().fetch_all(&self.pool).await?;
        Ok(rows.into_iter().map(|(id,)| id).collect())
    }

    async fn search_recent_window_like(
        &self,
        query: &str,
        filters: &SearchFilters,
        limit: i32,
        window: i32,
    ) -> Result<Vec<ClipboardItem>, sqlx::Error> {
        if query.is_empty() || limit <= 0 || window <= 0 {
            return Ok(vec![]);
        }
        let pattern = filter_sql::like_contains_pattern(query);
        let lower_pattern = filter_sql::like_contains_pattern(&query.to_ascii_lowercase());
        let mut qb = QueryBuilder::<Sqlite>::new(
            "WITH recent_pool AS (SELECT id, is_favorite, updated_at, content, ocr_text, user_note, metadata, tags FROM clipboard_items WHERE is_deleted = 0",
        );
        filter_sql::push_common_search_filters(&mut qb, filters, &filter_sql::DIRECT_COLUMNS);
        qb.push(" ORDER BY updated_at DESC, id DESC LIMIT ");
        qb.push_bind(window);
        qb.push("), matched_ids AS (SELECT id, is_favorite, updated_at FROM recent_pool WHERE content LIKE ");
        qb.push_bind(pattern.clone());
        qb.push(" ESCAPE '\\' OR ocr_text LIKE ");
        qb.push_bind(pattern.clone());
        qb.push(" ESCAPE '\\' OR user_note LIKE ");
        qb.push_bind(pattern.clone());
        qb.push(" ESCAPE '\\' OR metadata LIKE ");
        qb.push_bind(pattern);
        qb.push(" ESCAPE '\\' OR (tags IS NOT NULL AND tags != '[]' AND LOWER(tags) LIKE ");
        qb.push_bind(lower_pattern);
        qb.push(" ESCAPE '\\') ORDER BY is_favorite DESC, updated_at DESC, id DESC LIMIT ");
        qb.push_bind(limit);
        qb.push(") SELECT ");
        qb.push(search_projection_columns("ci"));
        qb.push(" FROM matched_ids m INNER JOIN clipboard_items ci ON ci.id = m.id ORDER BY m.is_favorite DESC, m.updated_at DESC, m.id DESC");
        qb.build_query_as::<ClipboardItem>()
            .fetch_all(&self.pool)
            .await
    }

    async fn search_recent_window_ids_like(
        &self,
        query: &str,
        filters: &SearchFilters,
        limit: i32,
        window: i32,
    ) -> Result<Vec<String>, sqlx::Error> {
        if query.is_empty() || limit <= 0 || window <= 0 {
            return Ok(vec![]);
        }
        let pattern = filter_sql::like_contains_pattern(query);
        let lower_pattern = filter_sql::like_contains_pattern(&query.to_ascii_lowercase());
        let mut qb = QueryBuilder::<Sqlite>::new(
            "WITH recent_pool AS (SELECT id, is_favorite, updated_at, content, ocr_text, user_note, metadata, tags FROM clipboard_items WHERE is_deleted = 0",
        );
        filter_sql::push_common_search_filters(&mut qb, filters, &filter_sql::DIRECT_COLUMNS);
        qb.push(" ORDER BY updated_at DESC, id DESC LIMIT ");
        qb.push_bind(window);
        qb.push(") SELECT id FROM recent_pool WHERE content LIKE ");
        qb.push_bind(pattern.clone());
        qb.push(" ESCAPE '\\' OR ocr_text LIKE ");
        qb.push_bind(pattern.clone());
        qb.push(" ESCAPE '\\' OR user_note LIKE ");
        qb.push_bind(pattern.clone());
        qb.push(" ESCAPE '\\' OR metadata LIKE ");
        qb.push_bind(pattern);
        qb.push(" ESCAPE '\\' OR (tags IS NOT NULL AND tags != '[]' AND LOWER(tags) LIKE ");
        qb.push_bind(lower_pattern);
        qb.push(" ESCAPE '\\') ORDER BY is_favorite DESC, updated_at DESC, id DESC LIMIT ");
        qb.push_bind(limit);
        let rows: Vec<(String,)> = qb.build_query_as().fetch_all(&self.pool).await?;
        Ok(rows.into_iter().map(|(id,)| id).collect())
    }

    async fn search_notes_like(
        &self,
        query: &str,
        filters: &SearchFilters,
        limit: i32,
    ) -> Result<Vec<ClipboardItem>, sqlx::Error> {
        if query.is_empty() || limit <= 0 {
            return Ok(vec![]);
        }

        let pattern = filter_sql::like_contains_pattern(&query.to_ascii_lowercase());
        // Phase 1 uses the partial covering index idx_items_user_note_partial without touching
        // main-table overflow pages; Phase 2 projects preview columns only for matched rows.
        let mut qb = QueryBuilder::<Sqlite>::new(
            "WITH top_ids AS (SELECT id, is_favorite, updated_at FROM clipboard_items WHERE is_deleted = 0 AND user_note IS NOT NULL AND user_note != ''",
        );
        filter_sql::push_common_search_filters(&mut qb, filters, &filter_sql::DIRECT_COLUMNS);
        qb.push(" AND LOWER(user_note) LIKE ");
        qb.push_bind(pattern);
        qb.push(" ESCAPE '\\' ORDER BY is_favorite DESC, updated_at DESC, id DESC LIMIT ");
        qb.push_bind(limit);
        qb.push(") SELECT ");
        qb.push(search_projection_columns("ci"));
        qb.push(" FROM top_ids t INNER JOIN clipboard_items ci ON ci.id = t.id ORDER BY t.is_favorite DESC, t.updated_at DESC, t.id DESC");

        let items = qb
            .build_query_as::<ClipboardItem>()
            .fetch_all(&self.pool)
            .await?;

        Ok(items)
    }

    async fn search_ids_with_regex(
        &self,
        query: &str,
        filters: &SearchFilters,
        raw_regex: &str,
        limit: i32,
        cancel_token: Option<(&AtomicU64, u64)>,
    ) -> Result<Vec<String>, sqlx::Error> {
        let Some(re) = compile_search_regex(raw_regex) else {
            return Ok(vec![]);
        };
        if is_search_cancelled(cancel_token) {
            return Ok(vec![]);
        }

        type RegexRow = (
            String,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
        );

        let rows: Vec<RegexRow> = if !query.trim().is_empty() {
            let mut non_regex = filters.clone();
            non_regex.regex_query = None;
            let candidate_ids = Box::pin(self.search_ids(
                query,
                &non_regex,
                REGEX_SCAN_WINDOW,
                cancel_token,
            ))
            .await?;
            if candidate_ids.is_empty() || is_search_cancelled(cancel_token) {
                return Ok(vec![]);
            }
            let mut qb = QueryBuilder::<Sqlite>::new(
                "SELECT id, content, ocr_text, user_note, metadata, tags FROM clipboard_items WHERE is_deleted = 0 AND id IN (",
            );
            let mut sep = qb.separated(", ");
            for id in &candidate_ids {
                sep.push_bind(id.clone());
            }
            qb.push(") ORDER BY is_favorite DESC, updated_at DESC, id DESC");
            qb.build_query_as().fetch_all(&self.pool).await?
        } else {
            let mut qb = QueryBuilder::<Sqlite>::new(
                "SELECT id, content, ocr_text, user_note, metadata, tags FROM clipboard_items WHERE is_deleted = 0",
            );
            filter_sql::push_common_search_filters(&mut qb, filters, &filter_sql::DIRECT_COLUMNS);
            qb.push(" ORDER BY is_favorite DESC, updated_at DESC, id DESC LIMIT ");
            qb.push_bind(REGEX_SCAN_WINDOW);
            qb.build_query_as().fetch_all(&self.pool).await?
        };

        if is_search_cancelled(cancel_token) {
            return Ok(vec![]);
        }

        let cap = limit as usize;
        let matched_ids = tokio::task::spawn_blocking(move || {
            let mut out = Vec::with_capacity(cap.min(64));
            for (id, content, ocr_text, user_note, metadata, tags) in rows {
                if fields_match_regex(
                    &re,
                    content.as_deref(),
                    ocr_text.as_deref(),
                    user_note.as_deref(),
                    metadata.as_deref(),
                    tags.as_deref(),
                ) {
                    out.push(id);
                    if out.len() >= cap {
                        break;
                    }
                }
            }
            out
        })
        .await
        .unwrap_or_default();

        Ok(matched_ids)
    }

    async fn search_with_regex(
        &self,
        query: &str,
        filters: &SearchFilters,
        raw_regex: &str,
        limit: i32,
        cancel_token: Option<(&AtomicU64, u64)>,
    ) -> Result<Vec<ClipboardItem>, sqlx::Error> {
        let matched_ids = self
            .search_ids_with_regex(query, filters, raw_regex, limit, cancel_token)
            .await?;
        if matched_ids.is_empty() || is_search_cancelled(cancel_token) {
            return Ok(vec![]);
        }

        let mut qb = QueryBuilder::<Sqlite>::new("SELECT ");
        qb.push(search_projection_columns("ci"));
        qb.push(" FROM clipboard_items ci WHERE ci.is_deleted = 0 AND ci.id IN (");
        let mut sep = qb.separated(", ");
        for id in &matched_ids {
            sep.push_bind(id.clone());
        }
        qb.push(") ORDER BY ci.is_favorite DESC, ci.updated_at DESC, ci.id DESC");
        let mut items = qb
            .build_query_as::<ClipboardItem>()
            .fetch_all(&self.pool)
            .await?;

        if !query.trim().is_empty() {
            Self::rank_search_results(&mut items, query);
        }
        items.truncate(limit as usize);
        Ok(items)
    }

}
