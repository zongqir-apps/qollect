use super::{ClipboardManager, ClipboardTransitionState};
use crate::collector;
use crate::events::{CoreEvent, SharedEventSink};
use crate::repository::clipboard_repo::ClipboardRepository;
use crate::repository::config_repo::ConfigRepository;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

impl ClipboardManager {
    pub async fn get_collector_upload_status(&self) -> Result<collector::CollectorUploadStatus, String> {
        Self::collector_upload_status(self.repository.clone(), self.config_repo.clone()).await
    }

    pub async fn sync_collector_items(&self) -> Result<collector::CollectorSyncResult, String> {
        let _sync_guard = self.collector_sync_lock.lock().await;
        Self::sync_recent_collector_items_locked(self.repository.clone(), self.config_repo.clone())
            .await
    }

    async fn collector_upload_status(
        repo: Arc<ClipboardRepository>,
        config_repo: Arc<ConfigRepository>,
    ) -> Result<collector::CollectorUploadStatus, String> {
        let recent_since = chrono::Utc::now().timestamp().saturating_sub(24 * 60 * 60);
        let today_uploaded = repo
            .count_collector_uploads_since(collector::local_day_start())
            .await
            .map_err(|error| error.to_string())?;
        let pending = repo
            .count_recent_unuploaded_collector_items(recent_since)
            .await
            .map_err(|error| error.to_string())?;

        let last_sync_at = config_repo
            .load_collector_config()
            .await
            .ok()
            .flatten()
            .and_then(|config| config.last_sync_at);

        Ok(collector::CollectorUploadStatus {
            today_uploaded,
            pending,
            last_sync_at,
        })
    }

    pub(super) async fn sync_recent_collector_items_locked(
        repo: Arc<ClipboardRepository>,
        config_repo: Arc<ConfigRepository>,
    ) -> Result<collector::CollectorSyncResult, String> {
        let config = match config_repo.load_collector_config().await {
            Ok(Some(config)) if config.enabled => config,
            Ok(_) => return Err("请先启用自托管分析收集".to_string()),
            Err(error) => return Err(error.to_string()),
        };
        if !collector::is_ready(&config) {
            return Err("请填写服务器地址和访问密码".to_string());
        }
        let now = chrono::Utc::now().timestamp();
        if let Err(error) = config_repo.update_collector_last_sync_at(now).await {
            eprintln!("[Collector] failed to record sync time: {}", error);
        }
        let since = now.saturating_sub(24 * 60 * 60);
        let items = match repo
            .get_recent_unuploaded_collector_items(since, 100)
            .await
        {
            Ok(items) => items,
            Err(error) => return Err(error.to_string()),
        };

        let mut uploaded = 0;
        let mut failed = 0;
        let mut consecutive_transient_failures = 0usize;
        let mut failure_counts: BTreeMap<String, i64> = BTreeMap::new();

        for item in items {
            let item_id = item.id.clone();
            match collector::upload_item(&config, Arc::new(item)).await {
                Ok(collector::CollectorUploadOutcome::Uploaded) => {
                    consecutive_transient_failures = 0;
                    if let Err(error) = repo.mark_collector_uploaded(&item_id).await {
                        eprintln!("[Collector] failed to mark {} uploaded: {}", item_id, error);
                        failed += 1;
                        *failure_counts
                            .entry(format!("本地上传状态写入失败: {error}"))
                            .or_insert(0) += 1;
                    } else {
                        uploaded += 1;
                    }
                }
                Ok(collector::CollectorUploadOutcome::Skipped) => {
                    let _ = repo.mark_collector_uploaded(&item_id).await;
                }
                Err(error) => {
                    let is_permanent_client_reject = error.contains("HTTP 400")
                        || error.contains("HTTP 413")
                        || error.contains("HTTP 415");
                    if is_permanent_client_reject {
                        eprintln!(
                            "[Collector] permanently skipping unuploadable item {}: {}",
                            item_id, error
                        );
                        let _ = repo.mark_collector_uploaded(&item_id).await;
                        continue;
                    }
                    eprintln!("[Collector] upload {} failed: {}", item_id, error);
                    failed += 1;
                    consecutive_transient_failures += 1;
                    let should_abort_batch = error.contains("HTTP 429")
                        || error.contains("HTTP 401")
                        || error.contains("HTTP 403")
                        || consecutive_transient_failures >= 3;
                    *failure_counts.entry(error).or_insert(0) += 1;
                    if should_abort_batch {
                        break;
                    }
                }
            }
        }

        let _ = repo
            .prune_collector_uploads(since.saturating_sub(24 * 60 * 60))
            .await;

        let status = Self::collector_upload_status(repo, config_repo).await?;
        let mut failure_reasons: Vec<collector::CollectorFailureReason> = failure_counts
            .into_iter()
            .map(|(message, count)| collector::CollectorFailureReason { message, count })
            .collect();
        failure_reasons.sort_by(|left, right| {
            right
                .count
                .cmp(&left.count)
                .then_with(|| left.message.cmp(&right.message))
        });
        failure_reasons.truncate(3);

        Ok(collector::CollectorSyncResult {
            uploaded,
            failed,
            today_uploaded: status.today_uploaded,
            pending: status.pending,
            last_sync_at: status.last_sync_at,
            failure_reasons,
        })
    }


    /// Run soft-delete reclamation and (when enabled) auto-cleanup. Returns number of deleted items.
    pub async fn run_cleanup(
        repo: Arc<ClipboardRepository>,
        config_repo: Arc<ConfigRepository>,
        image_dir: PathBuf,
        last_cleanup_at: Arc<AtomicI64>,
        recent_soft_deletes: Arc<parking_lot::Mutex<Vec<(String, std::time::Instant)>>>,
        app_handle: SharedEventSink,
    ) -> usize {
        let now = chrono::Utc::now().timestamp();
        let last = last_cleanup_at.load(Ordering::Acquire);
        if now - last < 60 {
            return 0;
        }
        if last_cleanup_at
            .compare_exchange(last, now, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return 0;
        }

        // Reclaim soft-deleted rows past the 60s Undo grace window regardless of auto-cleanup setting.
        let exclude_ids: std::collections::HashSet<String> = {
            let now_inst = std::time::Instant::now();
            let mut recent = recent_soft_deletes.lock();
            recent.retain(|(_, ts)| now_inst.duration_since(*ts) < std::time::Duration::from_secs(60));
            recent.iter().map(|(id, _)| id.clone()).collect()
        };
        if let Ok(purged) = repo.purge_soft_deleted(&exclude_ids).await {
            if !purged.is_empty() {
                let dir_clone = image_dir.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    for target in &purged {
                        Self::cleanup_image_files(&dir_clone, &target.type_, target.image_paths.as_deref());
                    }
                })
                .await;
            }
        }

        let config = config_repo
            .load_general_config()
            .await
            .ok()
            .flatten()
            .unwrap_or_default();

        if !config.auto_cleanup_enabled {
            return 0;
        }

        let repo_lock = &repo;
        let targets = match repo_lock
            .cleanup_expired_items(config.cleanup_max_items, config.cleanup_max_age_days)
            .await
        {
            Ok(t) => t,
            Err(e) => {
                eprintln!("[Cleanup] query failed: {}", e);
                return 0;
            }
        };

        let count = targets.len();
        if count == 0 {
            return 0;
        }

        // Delete image files off the Tokio async worker threads.
        let _ = tokio::task::spawn_blocking(move || {
            for target in &targets {
                Self::cleanup_image_files(&image_dir, &target.type_, target.image_paths.as_deref());
                // file type: never touch disk files
            }
        })
        .await;

        println!("[Cleanup] deleted {} expired items", count);
        app_handle.emit(CoreEvent::ClipboardChanged);
        count
    }


    pub async fn get_storage_summary(&self) -> (i64, u64) {
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM clipboard_items WHERE is_deleted = 0",
        )
        .fetch_one(self.repository.pool())
        .await
        .unwrap_or(0);
        let db_path = self.app_dir.join("qollect.db");
        let wal_path = self.app_dir.join("qollect.db-wal");
        let bytes = std::fs::metadata(&db_path).map(|m| m.len()).unwrap_or(0)
            + std::fs::metadata(&wal_path).map(|m| m.len()).unwrap_or(0);
        (count, bytes)
    }

    pub async fn compact_database(&self) -> Result<(), String> {
        let exclude_ids: std::collections::HashSet<String> = {
            let now_inst = std::time::Instant::now();
            let mut recent = self.recent_soft_deletes.lock();
            recent.retain(|(_, ts)| now_inst.duration_since(*ts) < std::time::Duration::from_secs(60));
            recent.iter().map(|(id, _)| id.clone()).collect()
        };
        if let Ok(purged) = self.repository.purge_soft_deleted(&exclude_ids).await {
            if !purged.is_empty() {
                let dir_clone = self.image_dir.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    for target in &purged {
                        Self::cleanup_image_files(&dir_clone, &target.type_, target.image_paths.as_deref());
                    }
                })
                .await;
            }
        }
        sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
            .execute(self.repository.pool())
            .await
            .map_err(|e| e.to_string())?;
        sqlx::query("VACUUM")
            .execute(self.repository.pool())
            .await
            .map_err(|e| e.to_string())?;
        self.repository.shrink_memory().await;
        Ok(())
    }


    /// Clear all clipboard data (history/FTS/tags/collector/sync tables,
    /// SQLite freelist/WAL pages via VACUUM, saved images, and pre-migration `.bak` snapshots).
    pub async fn clear_all_data(&self) -> Result<(), String> {
        let repo = &self.repository;
        let pool = repo.pool().clone();

        let mut tx = pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(|e| format!("Failed to start clear transaction: {}", e))?;

        sqlx::query("DELETE FROM clipboard_items")
            .execute(&mut *tx)
            .await
            .map_err(|e| format!("Failed to delete items: {}", e))?;

        sqlx::query("DELETE FROM clipboard_fts")
            .execute(&mut *tx)
            .await
            .map_err(|e| format!("Failed to delete FTS index: {}", e))?;

        let _ = sqlx::query("DELETE FROM clipboard_fts_map")
            .execute(&mut *tx)
            .await;

        sqlx::query("DELETE FROM user_tag_index")
            .execute(&mut *tx)
            .await
            .map_err(|e| format!("Failed to clear user tags: {}", e))?;

        sqlx::query("DELETE FROM clipboard_rich_formats")
            .execute(&mut *tx)
            .await
            .map_err(|e| format!("Failed to delete rich formats: {}", e))?;

        sqlx::query("DELETE FROM collector_uploads")
            .execute(&mut *tx)
            .await
            .map_err(|e| format!("Failed to delete collector uploads: {}", e))?;

        sqlx::query("DELETE FROM sync_latest_slot")
            .execute(&mut *tx)
            .await
            .map_err(|e| format!("Failed to delete sync latest slot: {}", e))?;

        sqlx::query("DELETE FROM sync_paired_devices")
            .execute(&mut *tx)
            .await
            .map_err(|e| format!("Failed to delete paired sync devices: {}", e))?;

        tx.commit()
            .await
            .map_err(|e| format!("Failed to commit clear transaction: {}", e))?;

        // Purge transient in-memory transition state and cached E2EE share keys.
        *self.transition_state.lock() = ClipboardTransitionState::default();
        crate::share::relay::clear_share_cache();

        // Run VACUUM first so rebuilt pages are written, then checkpoint/truncate the WAL
        // so cleared plaintext cannot linger in qollect.db on disk.
        let _ = sqlx::query("VACUUM").execute(&pool).await;
        let _ = sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
            .execute(&pool)
            .await;

        // Delete all saved image files and pre-migration DB backups off the async worker.
        // Use best-effort per-file deletion after DB commit so a single Windows locked thumbnail
        // never aborts forgot-password `reset_all_data` before clearing the lock password hash.
        let image_dir = self.image_dir.clone();
        tokio::task::spawn_blocking(move || {
            if image_dir.exists() {
                if let Ok(entries) = std::fs::read_dir(&image_dir) {
                    for entry in entries.flatten() {
                        let path = entry.path();
                        let res = if path.is_dir() {
                            std::fs::remove_dir_all(&path)
                        } else {
                            std::fs::remove_file(&path)
                        };
                        if let Err(e) = res {
                            eprintln!(
                                "[ClearAll] skipped locked image file {:?}: {}",
                                path, e
                            );
                        }
                    }
                }
            } else {
                let _ = std::fs::create_dir_all(&image_dir);
            }
            if let Some(app_dir) = image_dir.parent() {
                if let Ok(entries) = std::fs::read_dir(app_dir) {
                    for entry in entries.flatten() {
                        let name = entry.file_name().to_string_lossy().to_string();
                        if name.starts_with("qollect.db.pre-v") && name.ends_with(".bak") {
                            let _ = std::fs::remove_file(entry.path());
                        }
                    }
                }
            }
            // Also purge temporary drag-out text/link files that could hold clipboard plaintext.
            let sys_temp = std::env::temp_dir();
            for temp_dir_name in ["qollect_drag_text", "qollect_drag_links"] {
                let temp_path = sys_temp.join(temp_dir_name);
                if temp_path.exists() {
                    let _ = std::fs::remove_dir_all(&temp_path);
                }
            }
        })
        .await
        .map_err(|e| format!("Failed to run file cleanup task: {}", e))?;

        Ok(())
    }

    /// Clear recent unprotected history items within the last `days`.
    /// Protected items (favorites/pinned) are preserved.
    pub async fn clear_recent_unprotected_days(&self, days: u32) -> Result<usize, String> {
        let normalized_days = days.max(1);
        let cutoff = chrono::Utc::now().timestamp() - (normalized_days as i64) * 86400;

        let repo = &self.repository;
        let targets = repo
            .cleanup_recent_items_since(cutoff)
            .await
            .map_err(|e| format!("Failed to clear recent items: {}", e))?;

        for target in &targets {
            Self::cleanup_image_files(&self.image_dir, &target.type_, target.image_paths.as_deref());
        }

        Ok(targets.len())
    }
}
