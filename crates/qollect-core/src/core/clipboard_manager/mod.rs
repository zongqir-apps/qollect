mod capture;
mod enrichment;
mod maintenance;
mod media;
#[cfg(test)]
mod tests;

use crate::ai::AIConfig;
use crate::core::code_language;
use crate::core::models::{ClipboardContent, ClipboardItem, WindowMetadata};
use crate::events::{CoreEvent, SharedEventSink};
use crate::ocr::OcrService;
use crate::platform::clipboard_trait::{ClipboardError, PlatformClipboard};
use crate::repository::clipboard_repo::ClipboardRepository;
use crate::repository::config_repo::ConfigRepository;
use parking_lot::Mutex;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::sync::Semaphore;

pub(super) const CLIPBOARD_ROLLBACK_SUPPRESSION_WINDOW_MS: u128 = 900;
pub(super) const MAX_PENDING_AI_TASKS: usize = 16;
pub(super) const IMAGE_PATH_KEYS: [&str; 4] = ["original", "thumbnail", "raw", "thumb"];

pub(super) struct PendingAiTaskGuard(Arc<AtomicUsize>);
impl Drop for PendingAiTaskGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

#[derive(Default)]
pub(super) struct ClipboardTransitionState {
    pub(super) previous_hash: Option<String>,
    pub(super) last_hash: Option<String>,
    pub(super) last_seen_at_ms: u128,
}

pub(super) struct ClipboardTransitionDecision {
    pub(super) suppress_rollback_duplicate: bool,
}

pub struct ClipboardManager {
    pub(super) platform: Arc<dyn PlatformClipboard>,
    pub(super) repository: Arc<ClipboardRepository>,
    pub(super) config_repo: Arc<ConfigRepository>,
    pub(super) app_dir: PathBuf,
    pub(super) image_dir: PathBuf,
    pub(super) ai_config: Arc<Mutex<AIConfig>>,
    pub(super) ocr_config: Arc<Mutex<Option<OcrService>>>,
    pub(super) ai_semaphore: Arc<Semaphore>, // AI request serialization control
    pub(super) ai_pending_tasks: Arc<AtomicUsize>, // Bound queued background AI tasks
    pub(super) ocr_semaphore: Arc<Semaphore>, // Bound concurrent background auto-OCR tasks
    pub(super) clipboard_event_lock: Arc<tokio::sync::Mutex<()>>, // Serialize handle_clipboard_change FIFO
    pub(super) collector_sync_lock: Arc<tokio::sync::Mutex<()>>, // Single-flight collector batch sync
    pub(super) transition_state: Arc<Mutex<ClipboardTransitionState>>,
    pub(super) app_handle: SharedEventSink,
    pub paused: Arc<AtomicBool>,
    pub(super) shutting_down: Arc<AtomicBool>,
    pub(super) last_cleanup_at: Arc<AtomicI64>,
    pub(super) recent_soft_deletes: Arc<Mutex<Vec<(String, std::time::Instant)>>>,
    pub(super) ui_search_generation: Arc<AtomicU64>,
    pub(super) collection_search_generation: Arc<AtomicU64>,
}


impl ClipboardManager {
    pub fn new(
        platform: Arc<dyn PlatformClipboard>,
        repository: ClipboardRepository,
        config_repo: Arc<ConfigRepository>,
        app_dir: PathBuf,
        ai_config: Arc<Mutex<AIConfig>>,
        ocr_config: Arc<Mutex<Option<OcrService>>>,
        app_handle: SharedEventSink,
    ) -> Self {
        let image_dir = app_dir.join("images");
        if let Err(err) = std::fs::create_dir_all(&image_dir) {
            eprintln!("[ClipboardManager] Failed to create images directory: {}", err);
            crate::crash_log::log_runtime(
                "ERROR",
                "clipboard",
                &format!("failed to create images directory: {}", err),
            );
        }

        Self {
            platform,
            repository: Arc::new(repository),
            config_repo,
            app_dir,
            image_dir,
            ai_config,
            ocr_config,
            ai_semaphore: Arc::new(Semaphore::new(1)), // Allow only one AI request at a time.
            ai_pending_tasks: Arc::new(AtomicUsize::new(0)),
            ocr_semaphore: Arc::new(Semaphore::new(2)),
            clipboard_event_lock: Arc::new(tokio::sync::Mutex::new(())),
            collector_sync_lock: Arc::new(tokio::sync::Mutex::new(())),
            transition_state: Arc::new(Mutex::new(ClipboardTransitionState::default())),
            app_handle,
            paused: Arc::new(AtomicBool::new(false)),
            shutting_down: Arc::new(AtomicBool::new(false)),
            last_cleanup_at: Arc::new(AtomicI64::new(0)),
            recent_soft_deletes: Arc::new(Mutex::new(Vec::new())),
            ui_search_generation: Arc::new(AtomicU64::new(0)),
            collection_search_generation: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn pause(&self) {
        self.paused.store(true, Ordering::Relaxed);
    }

    pub fn resume(&self) {
        self.paused.store(false, Ordering::Relaxed);
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    pub fn is_shutting_down(&self) -> bool {
        self.shutting_down.load(Ordering::SeqCst)
    }

    /// True whenever background capture / sync must be suppressed (paused or shutting down).
    pub fn is_capture_suppressed(&self) -> bool {
        self.is_paused() || self.is_shutting_down()
    }

    pub fn get_active_window_info(&self) -> Result<WindowMetadata, ClipboardError> {
        self.platform.get_active_window_info()
    }

    pub fn config_repo(&self) -> &Arc<ConfigRepository> {
        &self.config_repo
    }

    /// Pause capture, signal background loops to stop, checkpoint WAL, and close SQLite connections.
    pub async fn prepare_shutdown(&self) {
        self.shutting_down.store(true, Ordering::SeqCst);
        self.pause();
        let repo = &self.repository;
        repo.close().await;
    }

    /// Release unused SQLite page-cache memory during idle/background sleep.
    pub async fn shrink_database_memory(&self) {
        self.repository.shrink_memory().await;
    }

    /// Run startup SQLite integrity check (`PRAGMA quick_check(1)`) asynchronously off cold-start frame.
    pub fn spawn_startup_integrity_check(&self) {
        self.repository.spawn_deferred_quick_check();
    }


    pub async fn get_recent(&self, limit: i32) -> Result<Vec<ClipboardItem>, sqlx::Error> {
        let repo = &self.repository;
        repo.get_recent(limit).await
    }

    pub async fn get_recent_light(&self, limit: i32) -> Result<Vec<ClipboardItem>, sqlx::Error> {
        let repo = &self.repository;
        repo.get_recent_light(limit).await
    }

    pub async fn get_recent_paged(
        &self,
        limit: i32,
        offset: i32,
    ) -> Result<Vec<ClipboardItem>, sqlx::Error> {
        let repo = &self.repository;
        repo.get_recent_paged(limit, offset).await
    }

    pub async fn get_collection_favorite_items(&self) -> Result<Vec<ClipboardItem>, sqlx::Error> {
        let repo = &self.repository;
        repo.get_collection_favorite_items().await
    }

    pub async fn reorder_collection_favorite_items(
        &self,
        ordered_ids: &[String],
    ) -> Result<(), sqlx::Error> {
        let repo = &self.repository;
        repo.reorder_collection_favorite_items(ordered_ids).await
    }

    pub async fn get_user_tags(
        &self,
        query: Option<&str>,
        limit: i32,
        only_favorite: bool,
    ) -> Result<Vec<String>, sqlx::Error> {
        let repo = &self.repository;
        repo.get_user_tags(query, limit, only_favorite).await
    }

    pub async fn get_tag_facets(
        &self,
        limit: i32,
        only_favorite: bool,
    ) -> Result<Vec<crate::core::models::TagFacet>, sqlx::Error> {
        self.repository.get_tag_facets(limit, only_favorite).await
    }

    pub async fn copy_to_clipboard_ext(
        &self,
        item: &ClipboardItem,
        skip_touch: bool,
    ) -> Result<(), ClipboardError> {
        // Guard against light/truncated payloads sent over IPC by hydrating full content from DB.
        let hydrated_item = if item.content_truncated && item.type_ != "image" {
            self.repository
                .find_by_id(&item.id)
                .await
                .ok()
                .flatten()
                .unwrap_or_else(|| item.clone())
        } else {
            item.clone()
        };
        let item = &hydrated_item;

        let content = if item.type_ == "image" {
            // Load original image from file
            if let Some(image_paths_str) = &item.image_paths {
                // Try to parse as JSON first (new format)
                let image_path =
                    if let Ok(paths) = serde_json::from_str::<serde_json::Value>(image_paths_str) {
                        paths
                            .get("original")
                            .or_else(|| paths.get("raw"))
                            .and_then(|v| v.as_str())
                            .unwrap_or(image_paths_str)
                            .to_string()
                    } else {
                        // Fallback to old format (direct path string)
                        image_paths_str.clone()
                    };

                let image_dir = self.image_dir.clone();
                let canonical_img = tokio::task::spawn_blocking(move || {
                    let resolved_path = if std::path::Path::new(&image_path).is_absolute() {
                        image_path
                    } else {
                        image_dir.join(&image_path).to_string_lossy().to_string()
                    };
                    let canonical =
                        crate::core::safe_open::canonicalize_non_unc_path(&resolved_path)?;
                    if !crate::core::safe_open::is_path_within_dir(&canonical, &image_dir) {
                        return Err("Image path outside managed image directory".to_string());
                    }
                    Ok(canonical)
                })
                .await
                .map_err(|e| {
                    ClipboardError::PlatformError(format!("Image path check task failed: {}", e))
                })?
                .map_err(ClipboardError::PlatformError)?;

                let meta = tokio::fs::metadata(&canonical_img).await.map_err(|e| {
                    ClipboardError::PlatformError(format!("Failed to inspect image: {}", e))
                })?;
                if !meta.is_file() || meta.len() > 50 * 1024 * 1024 {
                    return Err(ClipboardError::PlatformError(
                        "Image file is invalid or exceeds 50MB limit".to_string(),
                    ));
                }
                let data = tokio::fs::read(&canonical_img).await.map_err(|e| {
                    ClipboardError::PlatformError(format!("Failed to read image: {}", e))
                })?;
                ClipboardContent::Image(data)
            } else {
                return Err(ClipboardError::UnsupportedType);
            }
        } else if item.type_ == "file" {
            // Restore file paths to clipboard
            if let Some(paths) = &item.content {
                ClipboardContent::File(paths.clone())
            } else {
                return Err(ClipboardError::UnsupportedType);
            }
        } else if let Some(text) = &item.content {
            let rich = self
                .repository
                .get_rich_format(&item.id)
                .await
                .ok()
                .flatten()
                .filter(|p| !p.is_empty());
            if let Some(rich) = rich {
                ClipboardContent::RichText {
                    plain: text.clone(),
                    rich,
                }
            } else {
                ClipboardContent::Text(text.clone())
            }
        } else {
            return Err(ClipboardError::UnsupportedType);
        };

        // Write to OS clipboard BEFORE touching updated_at so failed writes never mutate sort order.
        self.platform.set_content(content).await?;

        // Reusing an existing item counts as activity, so refresh updated_at asynchronously off
        // the critical copy->paste hot path (prevents SQLite write locks from delaying focus switch).
        if !skip_touch {
            let repo = Arc::clone(&self.repository);
            let item_id = item.id.clone();
            tokio::spawn(async move {
                let _ = repo.touch(&item_id).await;
            });
        }

        Ok(())
    }

    pub async fn copy_plain_text(&self, text: &str) -> Result<(), ClipboardError> {
        self.platform
            .set_content(ClipboardContent::Text(text.to_string()))
            .await
    }

    pub async fn update_item(&self, item: &ClipboardItem) -> Result<(), sqlx::Error> {
        let repo = &self.repository;
        // Defense-in-depth: never let a truncated light DTO overwrite full DB content.
        if item.content_updated && item.content_truncated {
            let mut safe_item = item.clone();
            safe_item.content_updated = false;
            return repo.update(&safe_item).await;
        }
        repo.update(item).await
    }

    pub async fn update_item_code_language(
        &self,
        id: &str,
        code_language: &str,
    ) -> Result<(), sqlx::Error> {
        let repo = &self.repository;
        repo.update_code_language(id, code_language).await
    }

    pub async fn soft_delete_item(&self, id: &str) -> Result<bool, sqlx::Error> {
        let deleted = self.repository.soft_delete(id).await?;
        if deleted {
            let now = std::time::Instant::now();
            let mut recent = self.recent_soft_deletes.lock();
            recent.retain(|(_, ts)| now.duration_since(*ts) < std::time::Duration::from_secs(60));
            recent.push((id.to_string(), now));
            drop(recent);
            self.app_handle.emit(CoreEvent::ClipboardChanged);
        }
        Ok(deleted)
    }

    pub async fn restore_deleted_item(&self, id: &str) -> Result<bool, sqlx::Error> {
        let restored = self.repository.restore_deleted(id).await?;
        if restored {
            self.recent_soft_deletes.lock().retain(|(rid, _)| rid != id);
            self.app_handle.emit(CoreEvent::ClipboardChanged);
        }
        Ok(restored)
    }

    pub async fn export_json_backup(
        &self,
        dest_path: &std::path::Path,
    ) -> Result<crate::core::backup::BackupExportStats, String> {
        crate::core::backup::export_json_backup(&self.repository, dest_path).await
    }

    pub async fn import_json_backup(
        &self,
        src_path: &std::path::Path,
    ) -> Result<crate::core::backup::BackupImportStats, String> {
        let stats = crate::core::backup::import_json_backup(&self.repository, src_path).await?;
        if stats.imported_count > 0 || stats.merged_count > 0 {
            self.app_handle.emit(CoreEvent::ClipboardChanged);
        }
        Ok(stats)
    }

    pub async fn count_today_items(&self) -> usize {
        let start = crate::collector::local_day_start();
        self.repository
            .count_items_since(start)
            .await
            .unwrap_or(0)
            .max(0) as usize
    }

    pub async fn delete_item(&self, id: &str) -> Result<(), sqlx::Error> {
        let image_info = {
            let repo = &self.repository;
            let info = repo
                .find_by_id(id)
                .await
                .ok()
                .flatten()
                .map(|item| (item.type_, item.image_paths));
            repo.delete(id).await?;
            info
        };
        // Delete image files off the async worker AFTER DB deletion succeeds.
        if let Some((item_type, image_paths)) = image_info {
            let image_dir = self.image_dir.clone();
            let _ = tokio::task::spawn_blocking(move || {
                Self::cleanup_image_files(&image_dir, &item_type, image_paths.as_deref());
            })
            .await;
        }
        self.app_handle.emit(CoreEvent::ClipboardChanged);
        Ok(())
    }

    pub async fn insert_item(&self, item: &ClipboardItem) -> Result<(), sqlx::Error> {
        let mut prepared_item = item.clone();
        Self::populate_local_code_language(&mut prepared_item);
        let repo = &self.repository;
        repo.insert(&prepared_item).await?;
        Ok(())
    }

    /// Insert with hash dedupe in one critical section to avoid races.
    /// Returns the effective item id (existing or newly inserted).
    pub async fn insert_item_dedup_touch(
        &self,
        item: &ClipboardItem,
    ) -> Result<String, sqlx::Error> {
        let mut prepared_item = item.clone();
        Self::populate_local_code_language(&mut prepared_item);
        let repo = &self.repository;

        if let Some(existing) = repo.find_by_hash(&prepared_item.content_hash).await? {
            let mut content_cleaned = false;
            if let (Some(new_text), Some(old_text)) = (&prepared_item.content, &existing.content) {
                if Self::is_cleaner_text_variant(old_text, new_text) {
                    if repo.update_duplicate_text_content(&existing.id, new_text).await.is_ok() {
                        content_cleaned = true;
                    }
                }
            }
            if !content_cleaned {
                let _ = repo.touch(&existing.id).await;
            }
            if prepared_item.is_favorite && !existing.is_favorite {
                let _ = repo.set_favorite(&existing.id, true).await;
            }
            return Ok(existing.id);
        }

        repo.insert(&prepared_item).await?;
        Ok(prepared_item.id.clone())
    }

    pub async fn find_by_hash(
        &self,
        content_hash: &str,
    ) -> Result<Option<ClipboardItem>, sqlx::Error> {
        let repo = &self.repository;
        repo.find_by_hash(content_hash).await
    }

    pub async fn touch(&self, id: &str) -> Result<(), sqlx::Error> {
        let repo = &self.repository;
        repo.touch(id).await
    }

    pub async fn update_ocr_text(&self, id: &str, ocr_text: &str) -> Result<(), sqlx::Error> {
        let repo = &self.repository;
        repo.update_ocr_text(id, ocr_text).await
    }

    pub async fn set_favorite(&self, id: &str, favorite: bool) -> Result<(), sqlx::Error> {
        self.repository.set_favorite(id, favorite).await
    }

    pub async fn update_item_metadata_only(
        &self,
        id: &str,
        metadata: &str,
    ) -> Result<(), sqlx::Error> {
        self.repository.update_metadata_only(id, metadata).await
    }

    pub async fn load_general_config(
        &self,
    ) -> Result<crate::config::GeneralConfig, sqlx::Error> {
        Ok(self
            .config_repo
            .load_general_config()
            .await?
            .unwrap_or_default())
    }

    pub async fn save_general_config(
        &self,
        config: &crate::config::GeneralConfig,
    ) -> Result<(), sqlx::Error> {
        self.config_repo.save_general_config(config).await
    }

    pub async fn load_ai_config(&self) -> Result<crate::ai::AIConfig, sqlx::Error> {
        Ok(self.config_repo.load_ai_config().await?.unwrap_or_default())
    }

    pub async fn save_ai_config(&self, config: &crate::ai::AIConfig) -> Result<(), sqlx::Error> {
        self.config_repo.save_ai_config(config).await?;
        *self.ai_config.lock() = config.clone();
        // Keep cached AI Vision OCR service in sync when credentials/endpoint/model change.
        let ocr_cfg = self.load_ocr_config().await.unwrap_or_default();
        if ocr_cfg.enabled && ocr_cfg.engine == crate::ocr::OcrEngineMode::AiVision {
            let next_service = crate::ocr::OcrService::new_with_ai(ocr_cfg, Some(config)).ok();
            *self.ocr_config.lock() = next_service;
        }
        Ok(())
    }

    pub async fn load_ocr_config(&self) -> Result<crate::ocr::OcrConfig, sqlx::Error> {
        Ok(self.config_repo.load_ocr_config().await?.unwrap_or_default())
    }

    pub async fn save_ocr_config(&self, config: &crate::ocr::OcrConfig) -> Result<(), sqlx::Error> {
        self.config_repo.save_ocr_config(config).await?;
        let next_service = if config.enabled {
            let ai_cfg = self.ai_config.lock().clone();
            crate::ocr::OcrService::new_with_ai(config.clone(), Some(&ai_cfg)).ok()
        } else {
            None
        };
        *self.ocr_config.lock() = next_service;
        Ok(())
    }

    pub async fn load_email_relay_config(
        &self,
    ) -> Result<crate::email::EmailRelayConfig, sqlx::Error> {
        Ok(self
            .config_repo
            .load_email_relay_config()
            .await?
            .unwrap_or_default())
    }

    pub async fn save_email_relay_config(
        &self,
        config: &crate::email::EmailRelayConfig,
    ) -> Result<(), sqlx::Error> {
        let mut to_save = config.clone();
        let stored = self.load_email_relay_config().await.unwrap_or_default();
        to_save.resolve_password_with_stored(&stored.password);
        self.config_repo.save_email_relay_config(&to_save).await
    }

    pub async fn load_collector_config(
        &self,
    ) -> Result<crate::config::CollectorConfig, sqlx::Error> {
        Ok(self
            .config_repo
            .load_collector_config()
            .await?
            .unwrap_or_default())
    }

    pub async fn save_collector_config(
        &self,
        config: &crate::config::CollectorConfig,
    ) -> Result<(), sqlx::Error> {
        self.config_repo.save_collector_config(config).await
    }

    pub async fn load_share_relay_config(
        &self,
    ) -> Result<crate::share::ShareRelayConfig, sqlx::Error> {
        Ok(self
            .config_repo
            .load_share_relay_config()
            .await?
            .unwrap_or_default())
    }

    pub async fn save_share_relay_config(
        &self,
        config: &crate::share::ShareRelayConfig,
    ) -> Result<(), sqlx::Error> {
        self.config_repo.save_share_relay_config(config).await
    }

    pub fn data_dir(&self) -> &std::path::Path {
        &self.app_dir
    }


    pub async fn toggle_favorite(&self, id: &str) -> Result<bool, sqlx::Error> {
        let repo = &self.repository;

        // Load the current item first.
        if let Some(item) = repo.find_by_id(id).await? {
            let next_favorite_state = !item.is_favorite;
            repo.set_favorite(id, next_favorite_state).await?;
            Ok(next_favorite_state)
        } else {
            Err(sqlx::Error::RowNotFound)
        }
    }

    pub fn update_ai_config(&self, config: AIConfig) {
        let mut ai_config = self.ai_config.lock();
        *ai_config = config;
    }

    pub fn update_ocr_service(&self, service: Option<OcrService>) {
        let mut ocr_service = self.ocr_config.lock();
        *ocr_service = service;
    }

    // ========== MCP Methods ==========

    /// Search clipboard items.
    pub async fn search_items(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<ClipboardItem>, sqlx::Error> {
        self.search_items_with_filters(query, crate::core::models::SearchFilters::default(), limit)
            .await
    }

    /// Search clipboard items with explicit filters (uncancelled, used by MCP / internal callers).
    pub async fn search_items_with_filters(
        &self,
        query: &str,
        filters: crate::core::models::SearchFilters,
        limit: usize,
    ) -> Result<Vec<ClipboardItem>, sqlx::Error> {
        let repo = &self.repository;
        repo.search(query, &filters, limit as i32).await
    }

    /// UI search with generation-based stale-request cancellation so rapid typing
    /// never saturates the SQLite pool with obsolete full-scan queries.
    pub async fn search_items_with_filters_ui(
        &self,
        query: &str,
        filters: crate::core::models::SearchFilters,
        limit: usize,
    ) -> Result<Vec<ClipboardItem>, sqlx::Error> {
        let gen_id = self.ui_search_generation.fetch_add(1, Ordering::Relaxed) + 1;
        let repo = &self.repository;
        repo.search_with_generation(
            query,
            &filters,
            limit as i32,
            Some((&self.ui_search_generation, gen_id)),
        )
        .await
    }

    /// Lightweight ID-only UI search (used by CollectionBoard to avoid serializing
    /// thousands of full item payloads over IPC).
    pub async fn search_item_ids_ui(
        &self,
        query: &str,
        filters: crate::core::models::SearchFilters,
        limit: usize,
    ) -> Result<Vec<String>, sqlx::Error> {
        let gen_id = self
            .collection_search_generation
            .fetch_add(1, Ordering::Relaxed)
            + 1;
        let repo = &self.repository;
        repo.search_ids(
            query,
            &filters,
            limit as i32,
            Some((&self.collection_search_generation, gen_id)),
        )
        .await
    }

    /// Get one item by ID.
    pub async fn get_item_by_id(&self, id: &str) -> Result<Option<ClipboardItem>, sqlx::Error> {
        let repo = &self.repository;
        repo.find_by_id(id).await
    }

    /// Fetch bounded `CF_HTML` bytes on demand (for rich-text paste or native drag-out).
    pub async fn get_rich_html_bytes(&self, id: &str) -> Option<Vec<u8>> {
        self.repository
            .get_rich_format(id)
            .await
            .ok()
            .flatten()
            .and_then(|p| p.html)
            .filter(|b| !b.is_empty())
    }

    /// Ingest local files/images dropped onto the Qollect window into clipboard history,
    /// reusing the canonical capture pipeline (image promotion, thumbnails, dedup, OCR/AI).
    /// Rejects UNC/network paths, private app data, and Qollect's own `image_dir` (no self-drop).
    pub async fn ingest_dropped_files(&self, paths: Vec<PathBuf>) -> Result<usize, String> {
        if paths.is_empty() || self.shutting_down.load(Ordering::SeqCst) {
            return Ok(0);
        }
        let image_dir = self.image_dir.clone();
        let valid_paths = tokio::task::spawn_blocking(move || {
            let mut seen = std::collections::HashSet::new();
            let mut out = Vec::new();
            for p in paths {
                let raw = p.to_string_lossy();
                let Ok(canonical) = crate::core::safe_open::canonicalize_non_unc_path(&raw) else {
                    continue;
                };
                if crate::core::safe_open::is_path_within_dir(&canonical, &image_dir)
                    || crate::core::safe_open::is_sensitive_app_data_path(&canonical)
                {
                    continue;
                }
                let cleaned = canonical.to_string_lossy().to_string();
                if seen.insert(cleaned.to_ascii_lowercase()) {
                    out.push(cleaned);
                }
            }
            out
        })
        .await
        .map_err(|e| format!("Drop path validation failed: {e}"))?;

        let count = valid_paths.len();
        if count == 0 {
            return Ok(0);
        }

        let _event_guard = self.clipboard_event_lock.lock().await;
        if self.shutting_down.load(Ordering::SeqCst) {
            return Ok(0);
        }
        let metadata = WindowMetadata {
            source_app: "Drag & Drop".to_string(),
            window_title: String::new(),
            source_url: None,
            is_self: false,
        };
        Self::handle_clipboard_change(
            ClipboardContent::File(valid_paths.join("\n")),
            self.repository.clone(),
            self.config_repo.clone(),
            metadata,
            self.image_dir.clone(),
            self.ai_config.clone(),
            self.ocr_config.clone(),
            self.ai_semaphore.clone(),
            self.ai_pending_tasks.clone(),
            self.ocr_semaphore.clone(),
            self.transition_state.clone(),
            self.app_handle.clone(),
            self.platform.clone(),
            true,
        )
        .await
        .map_err(|e| e.to_string())?;
        Ok(count)
    }

    pub(super) fn populate_local_code_language(item: &mut ClipboardItem) {
        code_language::populate_local_code_language(item);
    }

    /// Delete image files (original + thumbnail + legacy raw/thumb) strictly confined inside `image_dir`.

    pub fn image_dir(&self) -> &std::path::Path {
        &self.image_dir
    }

}
