use crate::ai::{AIConfig, AIService};
use crate::collector;
pub use crate::core::chunk_protocol::{
    ChunkCompletePayload, ChunkProgressPayload, ChunkTimeoutPayload,
};
use crate::core::chunk_protocol::{parse_qollect_chunk_frame, ChunkSession};
use crate::core::circuit_breaker::CircuitBreaker;
use crate::core::code_language;
use crate::core::content_policy;
use crate::core::item_metadata;
use crate::core::link_preview;
use crate::core::models::{ClipboardContent, ClipboardItem, WindowMetadata, Workbench};
use crate::ocr::OcrService;
use crate::platform::clipboard_trait::{ClipboardCallback, ClipboardError, PlatformClipboard};
use crate::repository::clipboard_repo::ClipboardRepository;
use crate::repository::config_repo::ConfigRepository;
use parking_lot::Mutex;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use crate::events::{CoreEvent, SharedEventSink};
use tokio::sync::Semaphore;

const CLIPBOARD_ROLLBACK_SUPPRESSION_WINDOW_MS: u128 = 900;
const MAX_PENDING_AI_TASKS: usize = 16;
const MAX_BACKUP_IMPORT_BYTES: u64 = 64 * 1024 * 1024;
const IMAGE_PATH_KEYS: [&str; 4] = ["original", "thumbnail", "raw", "thumb"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupImportReport {
    pub imported: usize,
    pub skipped: usize,
    pub failed: usize,
    pub filename: String,
}

struct PendingAiTaskGuard(Arc<AtomicUsize>);
impl Drop for PendingAiTaskGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

#[derive(Default)]
struct ClipboardTransitionState {
    previous_hash: Option<String>,
    last_hash: Option<String>,
    last_seen_at_ms: u128,
}

struct ClipboardTransitionDecision {
    suppress_rollback_duplicate: bool,
}

pub struct ClipboardManager {
    platform: Arc<dyn PlatformClipboard>,
    repository: Arc<ClipboardRepository>,
    config_repo: Arc<ConfigRepository>,
    app_dir: PathBuf,
    image_dir: PathBuf,
    ai_config: Arc<Mutex<AIConfig>>,
    ocr_config: Arc<Mutex<Option<OcrService>>>,
    ai_semaphore: Arc<Semaphore>, // AI request serialization control
    ai_pending_tasks: Arc<AtomicUsize>, // Bound queued background AI tasks
    link_preview_semaphore: Arc<Semaphore>, // Bound concurrent background link-preview fetches
    ocr_semaphore: Arc<Semaphore>, // Bound concurrent background auto-OCR tasks
    clipboard_event_lock: Arc<tokio::sync::Mutex<()>>, // Serialize handle_clipboard_change FIFO
    collector_sync_lock: Arc<tokio::sync::Mutex<()>>, // Single-flight collector batch sync
    transition_state: Arc<Mutex<ClipboardTransitionState>>,
    app_handle: SharedEventSink,
    app_lock: Arc<crate::core::app_lock::AppLockState>,
    pub paused: Arc<AtomicBool>,
    auto_translate_suppressed: Arc<AtomicBool>,
    shutting_down: Arc<AtomicBool>,
    last_cleanup_at: Arc<AtomicI64>,
    ui_search_generation: Arc<AtomicU64>,
    collection_search_generation: Arc<AtomicU64>,
    chunk_buffer: Arc<Mutex<std::collections::HashMap<String, ChunkSession>>>,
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
        app_lock: Arc<crate::core::app_lock::AppLockState>,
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
            link_preview_semaphore: Arc::new(Semaphore::new(2)),
            ocr_semaphore: Arc::new(Semaphore::new(2)),
            clipboard_event_lock: Arc::new(tokio::sync::Mutex::new(())),
            collector_sync_lock: Arc::new(tokio::sync::Mutex::new(())),
            transition_state: Arc::new(Mutex::new(ClipboardTransitionState::default())),
            app_handle,
            app_lock,
            paused: Arc::new(AtomicBool::new(false)),
            auto_translate_suppressed: Arc::new(AtomicBool::new(false)),
            shutting_down: Arc::new(AtomicBool::new(false)),
            last_cleanup_at: Arc::new(AtomicI64::new(0)),
            ui_search_generation: Arc::new(AtomicU64::new(0)),
            collection_search_generation: Arc::new(AtomicU64::new(0)),
            chunk_buffer: Arc::new(Mutex::new(std::collections::HashMap::new())),
        }
    }

    pub fn pause(&self) {
        self.paused.store(true, Ordering::Relaxed);
    }

    pub fn set_auto_translate_suppressed(&self, suppressed: bool) {
        self.auto_translate_suppressed
            .store(suppressed, Ordering::Relaxed);
    }

    pub fn resume(&self) {
        self.paused.store(false, Ordering::Relaxed);
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    pub fn is_locked(&self) -> bool {
        self.app_lock.is_locked()
    }

    pub fn is_shutting_down(&self) -> bool {
        self.shutting_down.load(Ordering::SeqCst)
    }

    /// True whenever background capture / sync must be suppressed (paused, locked, or shutting down).
    pub fn is_capture_suppressed(&self) -> bool {
        self.is_paused() || self.is_locked() || self.is_shutting_down()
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
        crate::core::tokenizer::release_memory();
    }

    pub async fn get_database_health_stats(
        &self,
        run_quick_check: bool,
    ) -> Result<crate::repository::clipboard_repo::DatabaseHealthStats, sqlx::Error> {
        let repo = &self.repository;
        repo.get_health_stats(run_quick_check).await
    }

    /// Store a settled focused-input snapshot without modifying the system clipboard.
    pub async fn record_input_snapshot(
        &self,
        content: String,
        metadata: WindowMetadata,
    ) -> Result<String, sqlx::Error> {
        if self.is_capture_suppressed() {
            return Ok(String::new());
        }
        let general_config = self.load_general_config().await.unwrap_or_default();
        if general_config.filter_noise_digits_enabled
            && crate::core::content_policy::is_disposable_micro_noise(&content)
        {
            return Ok(String::new());
        }

        let item = ClipboardItem::new_text(content, metadata);
        let item_id = if general_config.collapse_duplicate_items_enabled {
            self.insert_item_dedup_touch(&item).await?
        } else {
            // Even when global duplicate folding is disabled, avoid spamming identical
            // back-to-back input snapshots from repeated focus/placeholder cycles.
            if let Ok(recent) = self.repository.get_recent(1).await {
                if let Some(latest) = recent.first() {
                    if latest.content_hash == item.content_hash {
                        let _ = self.repository.touch(&latest.id).await;
                        self.app_handle.emit(CoreEvent::ClipboardChanged);
                        return Ok(latest.id.clone());
                    }
                }
            }
            let id = item.id.clone();
            self.insert_item(&item).await?;
            id
        };
        self.app_handle.emit(CoreEvent::ClipboardChanged);
        Ok(item_id)
    }

    /// Replace an accumulating IME snapshot without creating another history item.
    pub async fn update_input_snapshot(
        &self,
        item_id: &str,
        content: String,
        metadata: WindowMetadata,
    ) -> Result<(), sqlx::Error> {
        if self.is_capture_suppressed() || item_id.trim().is_empty() {
            return Ok(());
        }
        let content_hash = ClipboardItem::calculate_text_hash(&content);
        let metadata = serde_json::to_string(&metadata).unwrap_or_default();
        let repo = &self.repository;
        repo.update_input_snapshot(
            item_id,
            &content,
            &content_hash,
            &metadata,
            chrono::Utc::now().timestamp(),
        )
        .await?;
        self.app_handle.emit(CoreEvent::ClipboardChanged);
        Ok(())
    }

    pub async fn start_monitoring(&self) -> Result<(), ClipboardError> {
        // Spawn one-time startup cleanup
        {
            let repo = self.repository.clone();
            let config_repo = self.config_repo.clone();
            let image_dir = self.image_dir.clone();
            let last_cleanup_at = self.last_cleanup_at.clone();
            let app_handle_cleanup = self.app_handle.clone();
            tokio::spawn(async move {
                Self::run_cleanup(repo, config_repo, image_dir, last_cleanup_at, app_handle_cleanup).await;
            });
        }

        // Keep the remote analysis upload window bounded to the most recent day.
        {
            let repo = self.repository.clone();
            let config_repo = self.config_repo.clone();
            let paused = self.paused.clone();
            let app_lock = self.app_lock.clone();
            let shutting_down = self.shutting_down.clone();
            let collector_sync_lock = self.collector_sync_lock.clone();
            tokio::spawn(async move {
                let collector_breaker = CircuitBreaker::new("collector_sync", 3, 300, 3600);
                let interval_duration = std::time::Duration::from_secs(300);
                let mut interval = tokio::time::interval_at(
                    tokio::time::Instant::now() + interval_duration,
                    interval_duration,
                );
                loop {
                    interval.tick().await;
                    if shutting_down.load(Ordering::SeqCst) {
                        break;
                    }
                    // Never transmit clipboard history while locked or paused.
                    if paused.load(Ordering::Relaxed) || app_lock.is_locked() {
                        continue;
                    }
                    let cfg_ready = match config_repo.load_collector_config().await {
                        Ok(Some(cfg)) if cfg.enabled && collector::is_ready(&cfg) => true,
                        _ => false,
                    };
                    if !cfg_ready {
                        collector_breaker.reset();
                        continue;
                    }
                    let Ok(_sync_guard) = collector_sync_lock.try_lock() else {
                        continue;
                    };
                    if !collector_breaker.allow_attempt() {
                        continue;
                    }
                    match Self::sync_recent_collector_items_locked(repo.clone(), config_repo.clone()).await
                    {
                        Ok(result) => {
                            if result.failed > 0 && result.uploaded == 0 {
                                let reason = result
                                    .failure_reasons
                                    .first()
                                    .map(|r| r.message.as_str())
                                    .unwrap_or("all collector uploads failed");
                                collector_breaker.record_failure(reason);
                            } else if result.uploaded > 0 || result.failed == 0 {
                                collector_breaker.record_success();
                            }
                        }
                        Err(error) => {
                            eprintln!("[Collector] background sync skipped: {}", error);
                            collector_breaker.record_failure(&error);
                        }
                    }
                }
            });
        }

        let repo = self.repository.clone();
        let config_repo = self.config_repo.clone();
        let image_dir = self.image_dir.clone();
        let ai_config = self.ai_config.clone();
        let ocr_config = self.ocr_config.clone();
        let ai_semaphore = self.ai_semaphore.clone();
        let ai_pending_tasks = self.ai_pending_tasks.clone();
        let link_preview_semaphore = self.link_preview_semaphore.clone();
        let ocr_semaphore = self.ocr_semaphore.clone();
        let clipboard_event_lock = self.clipboard_event_lock.clone();
        let transition_state = self.transition_state.clone();
        let app_handle = self.app_handle.clone();
        let app_lock = self.app_lock.clone();
        let paused = self.paused.clone();
        let auto_translate_suppressed = self.auto_translate_suppressed.clone();
        let shutting_down = self.shutting_down.clone();
        let last_cleanup_at = self.last_cleanup_at.clone();
        let chunk_buffer = self.chunk_buffer.clone();
        let platform = self.platform.clone();

        let callback: ClipboardCallback = Box::new(move |content, metadata| {
            let repo = repo.clone();
            let config_repo = config_repo.clone();
            let image_dir = image_dir.clone();
            let ai_config = ai_config.clone();
            let ocr_config = ocr_config.clone();
            let ai_semaphore = ai_semaphore.clone();
            let ai_pending_tasks = ai_pending_tasks.clone();
            let link_preview_semaphore = link_preview_semaphore.clone();
            let ocr_semaphore = ocr_semaphore.clone();
            let clipboard_event_lock = clipboard_event_lock.clone();
            let transition_state = transition_state.clone();
            let app_handle = app_handle.clone();
            let app_lock = app_lock.clone();
            let paused = paused.clone();
            let auto_translate_suppressed = auto_translate_suppressed.clone();
            let shutting_down = shutting_down.clone();
            let last_cleanup_at = last_cleanup_at.clone();
            let chunk_buffer = chunk_buffer.clone();
            let platform = platform.clone();

            Box::pin(async move {
                if paused.load(Ordering::Relaxed)
                    || shutting_down.load(Ordering::SeqCst)
                    || app_lock.is_locked()
                {
                    return Ok(());
                }
                // Serialize clipboard events so rapid copies cannot race find_by_hash/insert,
                // invert transition_state, or interleave delete/insert_raw_formats.
                let _event_guard = clipboard_event_lock.lock().await;
                if paused.load(Ordering::Relaxed)
                    || shutting_down.load(Ordering::SeqCst)
                    || app_lock.is_locked()
                {
                    return Ok(());
                }
                let app_handle_cleanup = app_handle.clone();
                if let Err(e) = Self::handle_clipboard_change(
                    content,
                    repo.clone(),
                    config_repo.clone(),
                    metadata,
                    image_dir.clone(),
                    ai_config,
                    ocr_config,
                    ai_semaphore,
                    ai_pending_tasks,
                    link_preview_semaphore,
                    ocr_semaphore,
                    transition_state,
                    app_handle,
                    app_lock,
                    auto_translate_suppressed,
                    chunk_buffer,
                    platform,
                )
                .await
                {
                    eprintln!("Error handling clipboard change: {}", e);
                }
                drop(_event_guard);

                // Debounced cleanup after each clipboard change
                tokio::spawn(async move {
                    Self::run_cleanup(repo, config_repo, image_dir, last_cleanup_at, app_handle_cleanup).await;
                });

                Ok(())
            })
        });

        self.platform.register_listener(callback)?;

        Ok(())
    }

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

    async fn sync_recent_collector_items_locked(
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

    pub fn is_disposable_micro_noise(text: &str) -> bool {
        content_policy::is_disposable_micro_noise(text)
    }

    pub fn is_cleaner_text_variant(old_text: &str, new_text: &str) -> bool {
        content_policy::is_cleaner_text_variant(old_text, new_text)
    }

    pub fn should_apply_ai_title(content: &str) -> bool {
        content_policy::should_apply_ai_title(content)
    }

    pub fn is_sensitive_credential_candidate(content: &str) -> bool {
        content_policy::is_sensitive_credential_candidate(content)
    }

    pub fn should_trigger_ai_enrichment(content: &str) -> bool {
        content_policy::should_trigger_ai_enrichment(content)
    }

    async fn handle_clipboard_change(
        content: ClipboardContent,
        repo: Arc<ClipboardRepository>,
        config_repo: Arc<ConfigRepository>,
        metadata: WindowMetadata,
        image_dir: PathBuf,
        ai_config: Arc<Mutex<AIConfig>>,
        ocr_config: Arc<Mutex<Option<OcrService>>>,
        ai_semaphore: Arc<Semaphore>,
        ai_pending_tasks: Arc<AtomicUsize>,
        link_preview_semaphore: Arc<Semaphore>,
        ocr_semaphore: Arc<Semaphore>,
        transition_state: Arc<Mutex<ClipboardTransitionState>>,
        app_handle: SharedEventSink,
        app_lock: Arc<crate::core::app_lock::AppLockState>,
        auto_translate_suppressed: Arc<AtomicBool>,
        chunk_buffer: Arc<Mutex<std::collections::HashMap<String, ChunkSession>>>,
        _platform: Arc<dyn PlatformClipboard>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        println!("Handling clipboard change...");

        // Extract source_app early, before metadata is moved into item constructors
        let source_app = metadata.source_app.clone();
        let general_config = config_repo
            .load_general_config()
            .await
            .ok()
            .flatten()
            .unwrap_or_default();

        if !general_config.copy_qollect_source_items && Self::is_qollect_managed_source(&source_app)
        {
            println!(
                "[Clipboard] Skip capture for internal source: source_app='{}'",
                source_app
            );
            return Ok(());
        }

        if general_config.ignore_sensitive_clipboard_enabled && _platform.is_sensitive_content() {
            println!(
                "[Clipboard] Skip capture: sensitive content format detected (password manager)"
            );
            return Ok(());
        }

        let effective_content = match &content {
            ClipboardContent::Text { plain: text, raw_formats: _ } => {
                if let Some((session_id, index, total, payload)) = parse_qollect_chunk_frame(text) {
                    println!(
                        "[ChunkProtocol] Received chunk {}/{} for session '{}' ({} chars)",
                        index, total, session_id, payload.len()
                    );
                    let chunk_action = {
                        let mut buffer = chunk_buffer.lock();
                        buffer.retain(|_, s| {
                            s.last_updated.elapsed() < std::time::Duration::from_secs(60)
                        });

                        let is_new_session = !buffer.contains_key(&session_id);
                        if is_new_session
                            && buffer.len()
                                >= crate::core::chunk_protocol::MAX_ACTIVE_CHUNK_SESSIONS
                        {
                            eprintln!(
                                "[ChunkProtocol] Rejecting session '{}': max concurrent sessions ({}) reached",
                                session_id,
                                crate::core::chunk_protocol::MAX_ACTIVE_CHUNK_SESSIONS
                            );
                            None
                        } else {
                            let session =
                                buffer
                                    .entry(session_id.clone())
                                    .or_insert_with(|| ChunkSession {
                                        total,
                                        chunks: std::collections::HashMap::new(),
                                        total_bytes: 0,
                                        last_updated: std::time::Instant::now(),
                                    });

                            if session.total != total {
                                eprintln!(
                                    "[ChunkProtocol] Rejecting chunk {}/{} for session '{}': mismatched total (expected {})",
                                    index, total, session_id, session.total
                                );
                                None
                            } else {
                                let prev_len =
                                    session.chunks.get(&index).map(|s| s.len()).unwrap_or(0);
                                let next_total_bytes = session
                                    .total_bytes
                                    .saturating_sub(prev_len)
                                    .saturating_add(payload.len());
                                if next_total_bytes
                                    > crate::core::chunk_protocol::MAX_CHUNK_SESSION_BYTES
                                {
                                    eprintln!(
                                        "[ChunkProtocol] Rejecting session '{}': exceeded max buffer size ({} bytes)",
                                        session_id,
                                        crate::core::chunk_protocol::MAX_CHUNK_SESSION_BYTES
                                    );
                                    buffer.remove(&session_id);
                                    None
                                } else {
                                    session.total_bytes = next_total_bytes;
                                    session.chunks.insert(index, payload);
                                    session.last_updated = std::time::Instant::now();
                                    let received_count = session.chunks.len();

                                    let completed = if received_count == total {
                                        let mut assembled =
                                            String::with_capacity(session.total_bytes);
                                        let mut all_present = true;
                                        for i in 1..=total {
                                            if let Some(part) = session.chunks.get(&i) {
                                                assembled.push_str(part);
                                            } else {
                                                all_present = false;
                                                break;
                                            }
                                        }
                                        buffer.remove(&session_id);
                                        if all_present {
                                            Some(assembled)
                                        } else {
                                            None
                                        }
                                    } else {
                                        None
                                    };
                                    Some((is_new_session, completed))
                                }
                            }
                        }
                    }; // Mutex guard dropped BEFORE spawning watchdog or emitting Tauri events!

                    let Some((is_new_session, assembled_opt)) = chunk_action else {
                        return Ok(());
                    };

                    if is_new_session && assembled_opt.is_none() {
                        // Watchdog: alert user if session stays idle for CHUNK_IDLE_TIMEOUT_SECS
                        let buffer_clone = chunk_buffer.clone();
                        let session_id_clone = session_id.clone();
                        let app_handle_clone = app_handle.clone();
                        tokio::spawn(async move {
                            let timeout = std::time::Duration::from_secs(
                                crate::core::chunk_protocol::CHUNK_IDLE_TIMEOUT_SECS,
                            );
                            loop {
                                let remaining = {
                                    let mut buf = buffer_clone.lock();
                                    match buf.get(&session_id_clone) {
                                        None => break,
                                        Some(session) => {
                                            let elapsed = session.last_updated.elapsed();
                                            if elapsed >= timeout {
                                                let stale = buf.remove(&session_id_clone);
                                                drop(buf);
                                                if let Some(stale) = stale {
                                                    let received = stale.chunks.len();
                                                    if received < stale.total {
                                                        println!(
                                                            "[ChunkProtocol] Session '{}' timed out (received {}/{} chunks)",
                                                            session_id_clone, received, stale.total
                                                        );
                                                        app_handle_clone.emit(
                                                            CoreEvent::ChunkTimeout(
                                                                ChunkTimeoutPayload {
                                                                    session_id: session_id_clone,
                                                                    received,
                                                                    total: stale.total,
                                                                },
                                                            ),
                                                        );
                                                    }
                                                }
                                                break;
                                            }
                                            timeout.saturating_sub(elapsed)
                                        }
                                    }
                                };
                                tokio::time::sleep(remaining).await;
                            }
                        });
                    }

                    app_handle.emit(CoreEvent::ChunkProgress(ChunkProgressPayload {
                        session_id: session_id.clone(),
                        index,
                        total,
                    }));

                    if let Some(assembled) = assembled_opt {
                        let char_count = assembled.chars().count();
                        println!(
                            "[ChunkProtocol] Successfully reassembled session '{}' into {} chars",
                            session_id, char_count
                        );
                        app_handle.emit(CoreEvent::ChunkComplete(ChunkCompletePayload {
                            total,
                            char_count,
                        }));
                        // Intentionally do NOT set system clipboard here to prevent
                        // remote desktop bidirectional clipboard sync from bouncing back to the host!
                        // Drop final-chunk HTML/RTF raw formats so rich-text editors never paste
                        // only the last chunk's framed wrapper markup.
                        ClipboardContent::Text {
                            plain: assembled,
                            raw_formats: None,
                        }
                    } else {
                        // Still waiting for remaining chunks, do not record intermediate fragment
                        return Ok(());
                    }
                } else {
                    content.clone()
                }
            }
            _ => content.clone(),
        };

        let content = effective_content;

        let mut item = match &content {
            ClipboardContent::Text { plain: text, .. } => {
                // Handle whitespace-only text carefully.
                if text.trim().is_empty() {
                    // Count newline characters.
                    let newline_count = text.matches('\n').count();

                    // Skip short blank snippets that are likely accidental copies.
                    if newline_count < 3 {
                        println!(
                            "Clipboard text is empty or too short (newlines: {}), skipping",
                            newline_count
                        );
                        return Ok(());
                    }

                    // Keep multi-line blanks because they may preserve formatting intent.
                    println!(
                        "Clipboard text is blank but has {} newlines, keeping",
                        newline_count
                    );
                }

                if general_config.filter_noise_digits_enabled && Self::is_disposable_micro_noise(text) {
                    println!(
                        "[Clipboard] Skip capture for disposable micro noise/digits (len={} chars)",
                        text.trim().chars().count()
                    );
                    return Ok(());
                }

                println!("Creating clipboard item for text: {} chars", text.len());
                ClipboardItem::new_text(text.clone(), metadata)
            }
            ClipboardContent::Image(data) => {
                println!("Image clipboard content detected, checking dedupe...");

                // Decode & hash ONCE off the async worker so large screenshots never stall Tokio
                // and never decode PNG twice.
                let data_for_decode = data.clone();
                let (image_hash, decoded_opt) = tokio::task::spawn_blocking(move || {
                    if let Ok(img) =
                        crate::core::thumbnail::decode_image_bounded_default(&data_for_decode)
                    {
                        let rgba = img.to_rgba8();
                        let hash = ClipboardItem::calculate_rgba_hash(
                            img.width(),
                            img.height(),
                            rgba.as_raw(),
                        );
                        (hash, Some(img))
                    } else {
                        let hash = blake3::hash(&data_for_decode).to_hex().to_string();
                        (hash, None)
                    }
                })
                .await
                .map_err(|e| format!("Image decode task failed: {}", e))?;

                // Early check: if duplicate collapse is enabled and an item with this hash exists,
                // run rollback-suppression analysis first, then touch without writing duplicate files.
                if general_config.collapse_duplicate_items_enabled {
                    let repo_lock = &repo;
                    if let Ok(Some(existing)) = repo_lock.find_by_hash(&image_hash).await {
                        let transition = Self::analyze_clipboard_transition(
                            &transition_state,
                            &image_hash,
                        );
                        if transition.suppress_rollback_duplicate {
                            println!(
                                "[ImageDedupe] Suppressed short rollback duplicate for image: {}",
                                existing.id
                            );
                            return Ok(());
                        }
                        println!(
                            "[ImageDedupe] Duplicate image detected (hash={}), moving to top: {}",
                            &image_hash, existing.id
                        );
                        let _ = repo_lock.touch(&existing.id).await;
                        app_handle.emit(CoreEvent::ClipboardChanged);
                        return Ok(());
                    }
                }

                // Write original + thumbnail off the async worker with collision-free UUID suffix.
                let data_for_write = data.clone();
                let image_dir_for_write = image_dir.clone();
                let (filename, image_paths_json) = tokio::task::spawn_blocking(
                    move || -> Result<(String, String), String> {
                        let timestamp = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map_err(|e| format!("SystemTime error: {}", e))?
                            .as_millis();
                        let unique_suffix = &uuid::Uuid::new_v4().simple().to_string()[..8];
                        let filename = format!("{}_{}.png", timestamp, unique_suffix);
                        let thumb_filename = format!("{}_{}_thumb.png", timestamp, unique_suffix);

                        let image_path = image_dir_for_write.join(&filename);
                        let thumb_path = image_dir_for_write.join(&thumb_filename);

                        std::fs::write(&image_path, &data_for_write)
                            .map_err(|e| format!("Failed to save image: {}", e))?;
                        println!("Image saved to: {:?}", image_path);

                        if let Some(img) = decoded_opt {
                            let thumbnail = crate::core::thumbnail::generate_thumbnail(&img, 300);
                            if let Err(e) = thumbnail.save(&thumb_path) {
                                let _ = std::fs::copy(&image_path, &thumb_path).map_err(|ce| {
                                    let _ = std::fs::remove_file(&image_path);
                                    format!("Failed to save thumbnail ({}): {}", e, ce)
                                })?;
                            }
                        } else if let Err(e) = std::fs::copy(&image_path, &thumb_path) {
                            let _ = std::fs::remove_file(&image_path);
                            return Err(format!("Failed to copy fallback thumbnail: {}", e));
                        }

                        let image_paths_json = serde_json::json!({
                            "original": image_path.to_string_lossy().to_string(),
                            "thumbnail": thumb_path.to_string_lossy().to_string()
                        })
                        .to_string();
                        Ok((filename, image_paths_json))
                    },
                )
                .await
                .map_err(|e| format!("Image write task failed: {}", e))??;

                let now = chrono::Utc::now().timestamp();
                ClipboardItem {
                    id: uuid::Uuid::new_v4().to_string(),
                    type_: "image".to_string(),
                    content: Some(format!("[Image: {}]", filename)),
                    original_content: None,
                    content_hash: image_hash, // Use stable RGBA content hash for deduplication.
                    image_paths: Some(image_paths_json),
                    ocr_text: None,
                    code_language: None,
                    embedding: None,
                    tags: None,
                    user_note: None,
                    metadata: serde_json::to_string(&metadata).ok(),
                    is_pinned: false,
                    is_favorite: false,
                    is_deleted: false,
                    pinned_at: None,
                    pin_order: None,
                    favorite_order: None,
                    workbench_id: None,
                    created_at: now,
                    updated_at: now,
                    has_raw_formats: false,
                    content_truncated: false,
                    ocr_truncated: false,
                    content_updated: false,
                }
            }
            ClipboardContent::File(paths_str) => {
                println!("File clipboard content detected");

                let paths_for_promote = paths_str.clone();
                let metadata_for_promote = metadata.clone();
                let image_dir_for_promote = image_dir.clone();
                let promoted_opt = tokio::task::spawn_blocking(move || {
                    Self::promote_single_image_file_to_item(
                        &paths_for_promote,
                        &metadata_for_promote,
                        &image_dir_for_promote,
                    )
                    .map_err(|e| e.to_string())
                })
                .await
                .map_err(|e| format!("Image file promotion task failed: {}", e))??;

                if let Some(image_item) = promoted_opt {
                    println!("Promoted single image file payload to image item");
                    image_item
                } else {
                    let paths: Vec<&str> = paths_str
                        .lines()
                        .map(str::trim)
                        .filter(|p| !p.is_empty())
                        .collect();
                    let file_count = paths.len();

                    // Create a summary of files
                    let file_names: Vec<String> = paths
                        .iter()
                        .map(|p| {
                            std::path::Path::new(p)
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or(p)
                                .to_string()
                        })
                        .collect();

                    let summary = if file_count == 1 && !file_names.is_empty() {
                        format!("File: {}", file_names[0])
                    } else {
                        format!("{} files: {}", file_count, file_names.join(", "))
                    };

                    println!("Files: {}", summary);

                    let mut item = ClipboardItem::new_text(summary, metadata);
                    item.type_ = "file".to_string();
                    item.content = Some(paths_str.to_string());
                    // Use full path payload hash to avoid false collisions on same filename.
                    item.content_hash = blake3::hash(paths_str.as_bytes()).to_hex().to_string();
                    item
                }
            }
        };

        Self::populate_local_code_language(&mut item);

        let content_hash = item.content_hash.clone();
        let mut item_id = item.id.clone();
        let mut inserted_new_item = false;

        let transition = Self::analyze_clipboard_transition(
            &transition_state,
            &content_hash,
        );

        let repo_lock = &repo;
        let existing_opt = if general_config.collapse_duplicate_items_enabled {
            repo_lock.find_by_hash(&content_hash).await?
        } else {
            None
        };

        if let Some(existing) = existing_opt {
            // Clean up any newly written image files (e.g. promoted image file or race duplicate)
            // so dedupe hits never leak orphan PNGs in images/.
            if item.type_ == "image" {
                Self::cleanup_image_files(&image_dir, &item.type_, item.image_paths.as_deref());
            }
            if transition.suppress_rollback_duplicate {
                println!(
                    "[ClipboardRollback] Suppressed short rollback duplicate for existing item: {}",
                    existing.id
                );
                return Ok(());
            }
            println!("Duplicate detected, moving to top: {}", existing.id);

            let mut content_cleaned = false;
            if let ClipboardContent::Text { plain, .. } = &content {
                if let Some(old_content) = &existing.content {
                    if Self::is_cleaner_text_variant(old_content, plain) {
                        if let Err(e) = repo_lock
                            .update_duplicate_text_content(&existing.id, plain)
                            .await
                        {
                            eprintln!("Failed to sanitize duplicate text content: {}", e);
                        } else {
                            println!(
                                "[Clipboard] Sanitized duplicate item {} with cleaner text",
                                existing.id
                            );
                            content_cleaned = true;
                        }
                    }
                }
            }

            if !content_cleaned {
                repo_lock.touch(&existing.id).await?;
            }
            item_id = existing.id;

            // Keep raw formats aligned with the latest clipboard payload for this hash.
            if let ClipboardContent::Text { raw_formats, .. } = &content {
                match raw_formats {
                    Some(formats) if !formats.is_empty() => {
                        if let Err(e) = repo_lock.delete_raw_formats(&item_id).await {
                            eprintln!("Failed to clear stale raw formats: {}", e);
                        } else if let Err(e) = repo_lock.insert_raw_formats(&item_id, formats).await
                        {
                            eprintln!("Failed to refresh raw formats: {}", e);
                        } else {
                            println!(
                                "Refreshed {} raw format(s) for duplicate item {}",
                                formats.len(),
                                item_id
                            );
                        }
                    }
                    _ => {
                        if let Err(e) = repo_lock.delete_raw_formats(&item_id).await {
                            eprintln!(
                                "Failed to clear raw formats for plain-text duplicate: {}",
                                e
                            );
                        } else {
                            println!(
                                "Cleared raw formats for plain-text duplicate item {}",
                                item_id
                            );
                        }
                    }
                }
            }
        } else {
            // Check if this new text supersedes an immediately preceding truncated fragment from remote desktop sync
            if let ClipboardContent::Text { plain, .. } = &content {
                if plain.len() >= 1000 {
                    if let Err(e) = repo_lock.cleanup_truncated_prefix(plain, 120).await {
                        eprintln!("[ChunkProtocol] Failed to clean up truncated prefix: {}", e);
                    }
                }
            }

            println!("Inserting new clipboard item: {}", item.id);
            if let Err(err) = repo_lock.insert(&item).await {
                if item.type_ == "image" {
                    Self::cleanup_image_files(&image_dir, &item.type_, item.image_paths.as_deref());
                }
                return Err(err.into());
            }
            inserted_new_item = true;

            // Save raw clipboard formats (HTML, RTF) if present
            if let ClipboardContent::Text {
                raw_formats: Some(formats),
                ..
            } = &content
            {
                if !formats.is_empty() {
                    if let Err(e) = repo_lock.insert_raw_formats(&item.id, formats).await {
                        eprintln!("Failed to save raw formats: {}", e);
                    } else {
                        println!("Saved {} raw format(s) for item {}", formats.len(), item.id);
                    }
                }
            }
        }

        let item_type = item.type_.clone();
        let item_content = item.content.clone();
        let item_image_paths = item.image_paths.clone();
        let item_metadata = item.metadata.clone();
        app_handle.emit(CoreEvent::ClipboardChanged);
        println!("[Clipboard] item saved");

        // Process AI tags and OCR asynchronously for new items only.
        let repo_clone = repo.clone();
        let config_repo_clone = config_repo.clone();
        let ai_config_clone = ai_config.clone();
        let ocr_config_clone = ocr_config.clone();
        let ai_semaphore_clone = ai_semaphore.clone();
        let ai_pending_clone = ai_pending_tasks.clone();
        let link_preview_semaphore_clone = link_preview_semaphore.clone();
        let ocr_semaphore_clone = ocr_semaphore.clone();
        let app_handle_clone = app_handle.clone();
        let app_lock_clone = app_lock.clone();
        let auto_translate_suppressed_clone = auto_translate_suppressed.clone();

        if inserted_new_item {
            tokio::spawn(async move {
                if app_lock_clone.is_locked() {
                    return;
                }
                if item_type == "link" {
                    if let Some(url) = item_content.as_deref() {
                        if !app_lock_clone.is_locked() {
                            Self::try_enrich_link_preview(
                                repo_clone.clone(),
                                app_handle_clone.clone(),
                                link_preview_semaphore_clone.clone(),
                                item_id.clone(),
                                item_metadata.as_deref(),
                                url,
                            )
                            .await;
                        }
                    }
                }

                if item_type == "image" {
                    if app_lock_clone.is_locked() {
                        return;
                    }
                    if let Some(image_paths_str) = item_image_paths {
                        let ocr_service_opt = match crate::ocr::ensure_ocr_service_ready(
                            &ocr_config_clone,
                            &config_repo_clone,
                            true,
                        )
                        .await
                        {
                            Ok(opt) => opt,
                            Err(err) => {
                                eprintln!("[AutoOCR] lazy initialization failed: {}", err);
                                None
                            }
                        };
                        let mut ocr_text = String::new();

                        if let Some(service) = ocr_service_opt {
                            let config = service.get_config();
                            if config.enabled && config.auto_ocr {
                                let Ok(_ocr_permit) = ocr_semaphore_clone.acquire().await else {
                                    return;
                                };
                                if app_lock_clone.is_locked() {
                                    return;
                                }
                                println!("Auto OCR started: item_id={}", item_id);

                                let image_path = if let Ok(paths) =
                                    serde_json::from_str::<serde_json::Value>(&image_paths_str)
                                {
                                    paths["original"].as_str().unwrap_or("").to_string()
                                } else {
                                    image_paths_str.clone()
                                };

                                if !image_path.is_empty() && !app_lock_clone.is_locked() {
                                    match service.recognize(&image_path).await {
                                        Ok(result) if !result.text.trim().is_empty() => {
                                            ocr_text = result.text.clone();
                                            let repo_lock = &repo_clone;
                                            if repo_lock
                                                .update_ocr_text(&item_id, &result.text)
                                                .await
                                                .is_ok()
                                            {
                                                app_handle_clone.emit(CoreEvent::ClipboardChanged);
                                            }
                                            println!(
                                                "Auto OCR text captured: {} chars",
                                                result.text.len()
                                            );
                                        }
                                        Ok(_) => println!("Auto OCR returned empty text"),
                                        Err(e) => eprintln!("Auto OCR failed: {}", e),
                                    }
                                }
                            }
                        }

                        if !ocr_text.is_empty()
                            && !Self::is_sensitive_credential_candidate(&ocr_text)
                        {
                            let pre_enabled = {
                                let cfg = ai_config_clone.lock();
                                cfg.enabled && !cfg.get_current_api_key().is_empty()
                            };
                            if pre_enabled && !app_lock_clone.is_locked() {
                                let prev = ai_pending_clone.fetch_add(1, Ordering::AcqRel);
                                let _pending_guard = PendingAiTaskGuard(ai_pending_clone.clone());
                                if prev >= MAX_PENDING_AI_TASKS {
                                    println!("[AI] queue full ({}), skipping OCR enrichment for {}", prev, item_id);
                                    return;
                                }
                                let Ok(_permit) = ai_semaphore_clone.acquire().await else {
                                    return;
                                };
                                // Re-read authoritative config AFTER acquiring semaphore so disabling AI,
                                // rotating keys, or resetting data stops queued outbound calls.
                                let ai_config = ai_config_clone.lock().clone();
                                if !ai_config.enabled
                                    || ai_config.get_current_api_key().is_empty()
                                    || app_lock_clone.is_locked()
                                    || repo_clone.find_by_id(&item_id).await.ok().flatten().is_none()
                                {
                                    return;
                                }
                                println!(
                                    "[AI] lock acquired for OCR text tags: item_id={}",
                                    item_id
                                );

                                let language = config_repo_clone
                                    .load_general_config()
                                    .await
                                    .ok()
                                    .flatten()
                                    .map(|c| c.language)
                                    .unwrap_or_else(|| "zh-CN".to_string());

                                let service = AIService::new(ai_config);
                                match service.generate_tags(&ocr_text, &language).await {
                                    Ok((tags, _code_lang, title, queries)) => {
                                        let has_tags = !tags.is_empty();
                                        let has_title = title.is_some();
                                        let has_queries = !queries.is_empty();

                                        if has_tags || has_title || has_queries {
                                            let repo_lock = &repo_clone;
                                            if let Ok(Some(mut item)) =
                                                repo_lock.find_by_id(&item_id).await
                                            {
                                                if has_tags {
                                                    let ai_tags: Vec<String> =
                                                        tags.iter().map(|t| format!("AI:{}", t)).collect();
                                                    let existing_tags: Vec<String> = item
                                                        .tags
                                                        .as_ref()
                                                        .and_then(|t| serde_json::from_str(t).ok())
                                                        .unwrap_or_default();

                                                    let mut all_tags = existing_tags;
                                                    all_tags.extend(ai_tags);

                                                    item.tags =
                                                        serde_json::to_string(&all_tags).ok();
                                                }

                                                if let Some(ai_title) = title.as_deref() {
                                                    if let Some(next_metadata) = Self::merge_ai_naming_metadata(
                                                        item.metadata.as_deref(),
                                                        ai_title,
                                                    ) {
                                                        item.metadata = Some(next_metadata);
                                                    }
                                                }

                                                if has_title || has_queries {
                                                    if let Some(next_metadata) = Self::merge_ai_retrieval_metadata(
                                                        item.metadata.as_deref(),
                                                        title.as_deref(),
                                                        &queries,
                                                    ) {
                                                        item.metadata = Some(next_metadata);
                                                    }
                                                }

                                                let _ = repo_lock.update(&item).await;
                                                app_handle_clone.emit(CoreEvent::ClipboardChanged);
                                                println!("[AI] enrichment added from OCR text: tags={:?}, title={:?}, queries={:?}", tags, title, queries);
                                            }
                                        } else {
                                            println!("[AI] empty enrichment result from OCR text");
                                        }
                                    }
                                    Err(e) => {
                                        eprintln!("[AI] tag generation from OCR failed: {}", e)
                                    }
                                }
                                println!("[AI] lock released");
                            } else {
                                println!(
                                    "[AI] skipped OCR text tags: pre_enabled={}, locked={}",
                                    pre_enabled,
                                    app_lock_clone.is_locked()
                                );
                            }
                        } else {
                            println!("Image has no OCR text, skipping AI tags");
                        }
                    }
                } else if let Some(content) = item_content.as_ref() {
                    let pre_enabled = {
                        let cfg = ai_config_clone.lock();
                        cfg.enabled && !cfg.get_current_api_key().is_empty()
                    };
                    if pre_enabled && !app_lock_clone.is_locked() {
                        let prev = ai_pending_clone.fetch_add(1, Ordering::AcqRel);
                        let _pending_guard = PendingAiTaskGuard(ai_pending_clone.clone());
                        if prev >= MAX_PENDING_AI_TASKS {
                            println!("[AI] queue full ({}), skipping text enrichment for {}", prev, item_id);
                            return;
                        }
                        let Ok(_permit) = ai_semaphore_clone.acquire().await else {
                            return;
                        };
                        let ai_config = ai_config_clone.lock().clone();
                        if !ai_config.enabled
                            || ai_config.get_current_api_key().is_empty()
                            || app_lock_clone.is_locked()
                            || repo_clone.find_by_id(&item_id).await.ok().flatten().is_none()
                        {
                            return;
                        }
                        println!(
                            "[AI] lock acquired for content tags: item_id={}, type={}",
                            item_id, item_type
                        );

                        let language = config_repo_clone
                            .load_general_config()
                            .await
                            .ok()
                            .flatten()
                            .map(|c| c.language)
                            .unwrap_or_else(|| "zh-CN".to_string());

                        let service = AIService::new(ai_config.clone());
                        let should_translate = item_type == "text"
                            && ai_config.auto_translate_enabled
                            && !auto_translate_suppressed_clone.load(Ordering::Relaxed)
                            && crate::core::translation_guard::should_auto_translate(
                                content,
                                &ai_config.auto_translate_source_lang,
                                &ai_config.auto_translate_target_lang,
                            );

                        let mut translated_text: Option<String> = None;
                        if should_translate {
                            match service
                                .translate_text(
                                    content,
                                    &ai_config.auto_translate_source_lang,
                                    &ai_config.auto_translate_target_lang,
                                )
                                .await
                            {
                                Ok(res) if !res.trim().is_empty() => {
                                    println!("[AI] auto-translation succeeded, len={}", res.len());
                                    translated_text = Some(res);
                                }
                                Ok(_) => {}
                                Err(e) => eprintln!("[AI] auto-translation failed: {}", e),
                            }
                        }

                        let should_enrich = Self::should_trigger_ai_enrichment(content);
                        if !should_enrich {
                            println!(
                                "[AI] Skipped AI retrieval enrichment: content below information threshold or sensitive (len={})",
                                content.len()
                            );
                            if let Some(trans) = translated_text.as_deref() {
                                let repo_lock = &repo_clone;
                                if let Ok(Some(mut item)) = repo_lock.find_by_id(&item_id).await {
                                    if let Some(next_metadata) = Self::merge_translation_metadata(
                                        item.metadata.as_deref(),
                                        &ai_config.auto_translate_source_lang,
                                        &ai_config.auto_translate_target_lang,
                                        trans,
                                        &ai_config.get_current_model(),
                                    ) {
                                        item.metadata = Some(next_metadata);
                                        let _ = repo_lock.update(&item).await;
                                        app_handle_clone.emit(CoreEvent::ClipboardChanged);
                                    }
                                }
                            }
                        } else {
                            match service.generate_tags(content, &language).await {
                                Ok((tags, code_language, title, queries)) => {
                                    let has_tags = !tags.is_empty();
                                    let has_code = code_language.is_some();
                                    let has_title = title.is_some();
                                    let has_queries = !queries.is_empty();
                                    let has_trans = translated_text.is_some();

                                    if has_tags || has_code || has_title || has_queries || has_trans {
                                        let repo_lock = &repo_clone;
                                        if let Ok(Some(mut item)) = repo_lock.find_by_id(&item_id).await {
                                            if has_tags {
                                                let ai_tags: Vec<String> =
                                                    tags.iter().map(|t| format!("AI:{}", t)).collect();
                                                let existing_tags: Vec<String> = item
                                                    .tags
                                                    .as_ref()
                                                    .and_then(|t| serde_json::from_str(t).ok())
                                                    .unwrap_or_default();
                                                let mut all_tags = existing_tags;
                                                all_tags.extend(ai_tags);
                                                item.tags = serde_json::to_string(&all_tags).ok();
                                            }

                                            if let Some(ai_language) = code_language.clone() {
                                                item.code_language = Some(ai_language);
                                            }

                                            if let Some(ai_title) = title.as_deref() {
                                                if let Some(next_metadata) = Self::merge_ai_naming_metadata(
                                                    item.metadata.as_deref(),
                                                    ai_title,
                                                ) {
                                                    item.metadata = Some(next_metadata);
                                                }
                                            }

                                            if has_title || has_queries {
                                                if let Some(next_metadata) = Self::merge_ai_retrieval_metadata(
                                                    item.metadata.as_deref(),
                                                    title.as_deref(),
                                                    &queries,
                                                ) {
                                                    item.metadata = Some(next_metadata);
                                                }
                                            }

                                            if let Some(trans) = translated_text.as_deref() {
                                                if let Some(next_metadata) = Self::merge_translation_metadata(
                                                    item.metadata.as_deref(),
                                                    &ai_config.auto_translate_source_lang,
                                                    &ai_config.auto_translate_target_lang,
                                                    trans,
                                                    &ai_config.get_current_model(),
                                                ) {
                                                    item.metadata = Some(next_metadata);
                                                }
                                            }

                                            let _ = repo_lock.update(&item).await;
                                            app_handle_clone.emit(CoreEvent::ClipboardChanged);
                                            println!(
                                                "[AI] tags: {:?}, code_language: {:?}, title: {:?}, queries: {:?}, translated: {}",
                                                tags, code_language, title, queries, translated_text.is_some()
                                            );
                                        }
                                    }
                                }
                                Err(e) => {
                                    eprintln!("[AI] tag/retrieval generation failed: {}", e);
                                    if let Some(trans) = translated_text.as_deref() {
                                        let repo_lock = &repo_clone;
                                        if let Ok(Some(mut item)) = repo_lock.find_by_id(&item_id).await {
                                            if let Some(next_metadata) = Self::merge_translation_metadata(
                                                item.metadata.as_deref(),
                                                &ai_config.auto_translate_source_lang,
                                                &ai_config.auto_translate_target_lang,
                                                trans,
                                                &ai_config.get_current_model(),
                                            ) {
                                                item.metadata = Some(next_metadata);
                                                let _ = repo_lock.update(&item).await;
                                                app_handle_clone.emit(CoreEvent::ClipboardChanged);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        println!("[AI] lock released");
                    } else {
                        println!(
                            "[AI] skipped content tags: pre_enabled={}, locked={}",
                            pre_enabled,
                            app_lock_clone.is_locked()
                        );
                    }
                }
            });
        }

        Ok(())
    }

    async fn try_enrich_link_preview(
        repo: Arc<ClipboardRepository>,
        app_handle: SharedEventSink,
        link_preview_semaphore: Arc<Semaphore>,
        item_id: String,
        metadata_json: Option<&str>,
        url: &str,
    ) {
        if let Some(existing_title) =
            metadata_json.and_then(Self::extract_link_preview_title_from_metadata)
        {
            if !existing_title.is_empty() {
                return;
            }
        }

        let Ok(_permit) = link_preview_semaphore.acquire().await else {
            return;
        };

        let title = match Self::fetch_link_title(url).await {
            Some(value) => value,
            None => return,
        };

        // Re-read the latest item metadata under the repository lock so concurrent writes
        // (AI titles, translations, user edits, share cache) are never overwritten.
        let repo_lock = &repo;
        let Ok(Some(latest_item)) = repo_lock.find_by_id(&item_id).await else {
            return;
        };
        if let Some(existing_title) = latest_item
            .metadata
            .as_deref()
            .and_then(Self::extract_link_preview_title_from_metadata)
        {
            if !existing_title.is_empty() {
                return;
            }
        }

        let new_metadata =
            match Self::merge_link_preview_metadata(latest_item.metadata.as_deref(), &title, url) {
                Some(value) => value,
                None => return,
            };

        if let Err(error) = repo_lock
            .update_metadata_only(&item_id, &new_metadata)
            .await
        {
            eprintln!(
                "[LinkPreview] failed to persist title for {}: {}",
                item_id, error
            );
            return;
        }

        app_handle.emit(CoreEvent::ClipboardChanged);
    }

    fn extract_link_preview_title_from_metadata(metadata_json: &str) -> Option<String> {
        link_preview::extract_link_preview_title_from_metadata(metadata_json)
    }

    fn merge_link_preview_metadata(
        metadata_json: Option<&str>,
        title: &str,
        url: &str,
    ) -> Option<String> {
        link_preview::merge_link_preview_metadata(metadata_json, title, url)
    }

    fn merge_ai_naming_metadata(metadata_json: Option<&str>, title: &str) -> Option<String> {
        item_metadata::merge_ai_naming_metadata(metadata_json, title)
    }

    fn merge_ai_retrieval_metadata(
        metadata_json: Option<&str>,
        summary: Option<&str>,
        queries: &[String],
    ) -> Option<String> {
        item_metadata::merge_ai_retrieval_metadata(metadata_json, summary, queries)
    }

    pub fn merge_translation_metadata(
        metadata_json: Option<&str>,
        source_lang: &str,
        target_lang: &str,
        translated_text: &str,
        model: &str,
    ) -> Option<String> {
        item_metadata::merge_translation_metadata(
            metadata_json,
            source_lang,
            target_lang,
            translated_text,
            model,
        )
    }

    async fn fetch_link_title(url: &str) -> Option<String> {
        link_preview::fetch_link_title(url).await
    }

    fn analyze_clipboard_transition(
        state: &Arc<Mutex<ClipboardTransitionState>>,
        content_hash: &str,
    ) -> ClipboardTransitionDecision {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        Self::analyze_clipboard_transition_at(state, content_hash, now_ms)
    }

    fn analyze_clipboard_transition_at(
        state: &Arc<Mutex<ClipboardTransitionState>>,
        content_hash: &str,
        now_ms: u128,
    ) -> ClipboardTransitionDecision {
        let mut state = state.lock();
        let previous_hash_matches = state.previous_hash.as_deref() == Some(content_hash);
        let delta_ms = now_ms.saturating_sub(state.last_seen_at_ms);
        let changed_from_last = state
            .last_hash
            .as_deref()
            .map(|last| last != content_hash)
            .unwrap_or(false);
        let suppress_rollback_duplicate = previous_hash_matches
            && changed_from_last
            && delta_ms <= CLIPBOARD_ROLLBACK_SUPPRESSION_WINDOW_MS;

        state.previous_hash = state.last_hash.clone();
        state.last_hash = Some(content_hash.to_string());
        state.last_seen_at_ms = now_ms;

        ClipboardTransitionDecision {
            suppress_rollback_duplicate,
        }
    }

    /// Run auto-cleanup if enabled. Returns number of deleted items.
    pub async fn run_cleanup(
        repo: Arc<ClipboardRepository>,
        config_repo: Arc<ConfigRepository>,
        image_dir: PathBuf,
        last_cleanup_at: Arc<AtomicI64>,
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

    pub async fn get_workbenches(&self) -> Result<Vec<Workbench>, String> {
        let repo = &self.repository;
        repo.list_workbenches().await.map_err(|e| e.to_string())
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
        only_pinned: bool,
    ) -> Result<Vec<String>, sqlx::Error> {
        let repo = &self.repository;
        repo.get_user_tags(query, limit, only_favorite, only_pinned)
            .await
    }

    pub async fn get_tag_facets(
        &self,
        limit: i32,
        only_favorite: bool,
        only_pinned: bool,
    ) -> Result<Vec<crate::core::models::TagFacet>, sqlx::Error> {
        self.repository
            .get_tag_facets(limit, only_favorite, only_pinned)
            .await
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
            // Check if user edited the text (stale raw formats should not be restored).
            // Note: get_recent_light returns original_content as empty string,
            // so we must treat empty/None original_content as "unknown" (not edited).
            let edited = match (&item.content, &item.original_content) {
                (Some(c), Some(o)) if !o.is_empty() => c != o,
                _ => false,
            };

            let raw_formats = if edited {
                None
            } else {
                // Try to load raw formats from DB
                let repo = &self.repository;
                match repo.get_raw_formats(&item.id).await {
                    Ok(formats) if !formats.is_empty() => Some(formats),
                    _ => None,
                }
            };

            ClipboardContent::Text {
                plain: text.clone(),
                raw_formats,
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
        let content = ClipboardContent::Text {
            plain: text.to_string(),
            raw_formats: None,
        };
        self.platform.set_content(content).await
    }

    pub async fn update_item(&self, item: &ClipboardItem) -> Result<(), sqlx::Error> {
        let repo = &self.repository;
        // Defense-in-depth: never let a truncated light DTO overwrite full DB content/original_content.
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
            let _ = repo.delete_raw_formats(id).await;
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
        self.schedule_link_preview_enrichment(&prepared_item);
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
        self.schedule_link_preview_enrichment(&prepared_item);
        Ok(prepared_item.id.clone())
    }

    fn schedule_link_preview_enrichment(&self, item: &ClipboardItem) {
        if item.type_ != "link" {
            return;
        }

        let Some(url) = item.content.clone() else {
            return;
        };

        let repo = self.repository.clone();
        let app_handle = self.app_handle.clone();
        let link_preview_semaphore = self.link_preview_semaphore.clone();
        let item_id = item.id.clone();
        let metadata = item.metadata.clone();

        tokio::spawn(async move {
            Self::try_enrich_link_preview(
                repo,
                app_handle,
                link_preview_semaphore,
                item_id,
                metadata.as_deref(),
                &url,
            )
            .await;
        });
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
        self.config_repo.save_email_relay_config(config).await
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
        Ok(())
    }

    pub async fn load_ocr_config(&self) -> Result<crate::ocr::OcrConfig, sqlx::Error> {
        Ok(self.config_repo.load_ocr_config().await?.unwrap_or_default())
    }

    pub async fn save_ocr_config(&self, config: &crate::ocr::OcrConfig) -> Result<(), sqlx::Error> {
        self.config_repo.save_ocr_config(config).await?;
        let next_service = if config.enabled {
            crate::ocr::OcrService::new(config.clone()).ok()
        } else {
            None
        };
        *self.ocr_config.lock() = next_service;
        Ok(())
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

    pub async fn load_share_config(&self) -> Result<crate::share::ShareConfig, sqlx::Error> {
        Ok(self
            .config_repo
            .load_share_config()
            .await?
            .unwrap_or_default())
    }

    pub async fn save_share_config(
        &self,
        config: &crate::share::ShareConfig,
    ) -> Result<(), sqlx::Error> {
        self.config_repo.save_share_config(config).await
    }

    pub fn data_dir(&self) -> &std::path::Path {
        &self.app_dir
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

    /// Resolve and canonicalize an image path strictly within `self.image_dir`
    /// (blocking UNC shares, path traversal, and symlinks escaping the managed image folder).
    fn resolve_managed_image_path(&self, raw_path: &str) -> Result<PathBuf, String> {
        let trimmed = raw_path.trim();
        if trimmed.is_empty() {
            return Err("原图路径为空".to_string());
        }
        let candidate = if Path::new(trimmed).is_absolute() {
            PathBuf::from(trimmed)
        } else {
            self.image_dir.join(trimmed)
        };
        let canonical =
            crate::core::safe_open::canonicalize_non_unc_path(&candidate.to_string_lossy())
                .map_err(|_| "原图文件不存在或路径受限".to_string())?;
        if !crate::core::safe_open::is_path_within_dir(&canonical, &self.image_dir) {
            return Err("图片路径超出受管图片目录，已安全拒绝".to_string());
        }
        if !canonical.is_file() {
            return Err("原图文件已被移动或不是有效文件".to_string());
        }
        Ok(canonical)
    }

    /// Manually run OCR against an image clipboard item, persist `ocr_text`, and notify subscribers.
    pub async fn recognize_image_and_update(&self, item_id: &str) -> Result<String, String> {
        let item = self
            .get_item_by_id(item_id)
            .await
            .map_err(|e| format!("读取图片记录失败: {e}"))?
            .ok_or_else(|| "找不到该图片记录".to_string())?;
        if item.type_ != "image" {
            return Err("仅图片条目支持文字识别".to_string());
        }
        let img_json = item
            .image_paths
            .as_deref()
            .ok_or_else(|| "图片路径信息缺失".to_string())?;
        let rel = if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(img_json) {
            parsed
                .get("original")
                .or_else(|| parsed.get("raw"))
                .or_else(|| parsed.get("thumbnail"))
                .or_else(|| parsed.get("thumb"))
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .ok_or_else(|| "原图文件不存在".to_string())?
        } else {
            img_json.trim().to_string()
        };
        let full_path = self.resolve_managed_image_path(&rel)?;

        let ocr_cfg = self.load_ocr_config().await.unwrap_or_default();
        let service = crate::ocr::OcrService::new(ocr_cfg)
            .map_err(|e| format!("OCR 引擎初始化失败（请先在设置中配置 OCR）: {e}"))?;
        let res = service
            .recognize(&full_path.to_string_lossy())
            .await
            .map_err(|e| format!("文字识别失败: {e}"))?;
        let text = res.text.trim().to_string();
        if text.is_empty() {
            return Err("未在图片中识别出文字内容".to_string());
        }
        self.update_ocr_text(item_id, &text)
            .await
            .map_err(|e| format!("保存识别结果失败: {e}"))?;
        self.app_handle.emit(CoreEvent::ClipboardChanged);
        Ok(text)
    }

    /// Save a timestamped copy of a clipboard image into the user's Downloads directory and return its path.
    pub fn save_image_copy_to_downloads(&self, image_path: &str) -> Result<PathBuf, String> {
        let src = self.resolve_managed_image_path(image_path)?;
        let ext = src
            .extension()
            .and_then(|e| e.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("png");
        let base_dir = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
            .map(|h| {
                let dl = h.join("Downloads");
                if dl.is_dir() { dl } else { h }
            })
            .unwrap_or_else(|| self.app_dir.clone());
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
        let dst = base_dir.join(format!("qollect-image-{stamp}.{ext}"));
        std::fs::copy(&src, &dst).map_err(|e| format!("另存图片失败: {e}"))?;
        Ok(dst)
    }

    /// Validate OCR configuration & provider readiness (without requiring a sample image).
    pub fn test_ocr_config(config: &crate::ocr::OcrConfig) -> Result<String, String> {
        let _svc = crate::ocr::OcrService::new(config.clone())
            .map_err(|e| format!("OCR 配置校验失败: {e}"))?;
        Ok(format!("OCR 引擎就绪 ({})", config.current_provider.name()))
    }

    /// Manually trigger AI semantic tag + title generation for an item and persist to SQLite.
    pub async fn generate_ai_tags_for_item(&self, item_id: &str) -> Result<Vec<String>, String> {
        let mut item = self
            .get_item_by_id(item_id)
            .await
            .map_err(|e| format!("读取条目失败: {e}"))?
            .ok_or_else(|| "找不到该条目".to_string())?;
        let source_text = if item.type_ == "image" {
            item.ocr_text.clone().unwrap_or_default()
        } else {
            item.content.clone().unwrap_or_default()
        };
        if source_text.trim().is_empty() {
            return Err("当前条目没有可供 AI 分析的文本内容".to_string());
        }
        let ai_cfg = self.load_ai_config().await.unwrap_or_default();
        if !ai_cfg.enabled || ai_cfg.get_current_api_key().trim().is_empty() {
            return Err("请先在设置 → 集成与识别中启用 AI 并填入 API Key".to_string());
        }
        let lang = self
            .load_general_config()
            .await
            .map(|c| c.language)
            .unwrap_or_else(|_| "zh-CN".to_string());
        let service = AIService::new(ai_cfg);
        let (tags, code_lang, title, queries) = service
            .generate_tags(&source_text, &lang)
            .await
            .map_err(|e| format!("AI 打标失败: {e}"))?;

        let mut existing: Vec<String> = item
            .tags
            .as_ref()
            .and_then(|t| serde_json::from_str(t).ok())
            .unwrap_or_default();
        for t in &tags {
            let formatted = format!("AI:{t}");
            if !existing.iter().any(|e| e.eq_ignore_ascii_case(&formatted)) {
                existing.push(formatted);
            }
        }
        if !existing.is_empty() {
            item.tags = serde_json::to_string(&existing).ok();
        }
        if item.code_language.is_none() {
            item.code_language = code_lang;
        }
        if let Some(ai_title) = title.as_deref() {
            if let Some(next_meta) = Self::merge_ai_naming_metadata(item.metadata.as_deref(), ai_title) {
                item.metadata = Some(next_meta);
            }
        }
        if title.is_some() || !queries.is_empty() {
            if let Some(next_meta) = Self::merge_ai_retrieval_metadata(
                item.metadata.as_deref(),
                title.as_deref(),
                &queries,
            ) {
                item.metadata = Some(next_meta);
            }
        }
        self.repository
            .update(&item)
            .await
            .map_err(|e| format!("写入 AI 标签失败: {e}"))?;
        self.app_handle.emit(CoreEvent::ClipboardChanged);
        Ok(tags)
    }

    /// Execute a signature Qollect AI Assistant preset (`extract`/`summarize`/`rewrite`/`translate`/`reply`)
    /// or custom user instruction against clipboard content.
    pub async fn run_ai_assistant_action(
        &self,
        content: &str,
        preset: &str,
        custom_prompt: Option<&str>,
    ) -> Result<String, String> {
        let trimmed = content.trim();
        if trimmed.is_empty() {
            return Err("当前条目没有可供 AI 处理的文本".to_string());
        }
        let ai_cfg = self.load_ai_config().await.unwrap_or_default();
        if !ai_cfg.enabled || ai_cfg.get_current_api_key().trim().is_empty() {
            return Err("请先在设置 → 集成与识别中启用 AI 并填入 API Key".to_string());
        }
        let service = AIService::new(ai_cfg);
        if preset == "translate" {
            let has_cjk = trimmed.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c));
            let target = if has_cjk { "en-US" } else { "zh-CN" };
            return service
                .translate_text(trimmed, "auto", target)
                .await
                .map_err(|e| format!("AI 翻译失败: {e}"));
        }
        let system_prompt = match preset {
            "extract" => "You are a sharp analytical assistant. Extract the core mechanism, key tension/contradiction, and one executable takeaway. Output concise plain text in the same language as the input, without Markdown boilerplate or fluff.",
            "summarize" => "Summarize the input into concise, decision-relevant bullet points in the same language. Remove repetition and preserve exact numbers/entities.",
            "rewrite" => "Polish and improve the clarity, flow, and tone of the text while strictly preserving all named entities, numbers, facts, and intent. Return only the rewritten text.",
            "reply" => "Draft a concise, natural, directly sendable reply to the input message in the same language. No placeholders, no preamble, no explanation.",
            _ => "Follow the user's instruction accurately and concisely based on the provided clipboard content. Return only the resulting output without filler.",
        };
        let user_prompt = match custom_prompt.map(str::trim).filter(|s| !s.is_empty()) {
            Some(instr) => format!("Instruction:\n{instr}\n\nClipboard content:\n{trimmed}"),
            None => trimmed.to_string(),
        };
        service
            .generate_structured_text(system_prompt, &user_prompt, 1200, 0.35)
            .await
            .map_err(|e| format!("AI 处理失败: {e}"))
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

    /// Get recent items.
    pub async fn get_recent_items(&self, limit: usize) -> Result<Vec<ClipboardItem>, sqlx::Error> {
        let repo = &self.repository;
        repo.get_recent(limit as i32).await
    }

    /// Get one item by ID.
    pub async fn get_item_by_id(&self, id: &str) -> Result<Option<ClipboardItem>, sqlx::Error> {
        let repo = &self.repository;
        repo.find_by_id(id).await
    }

    /// Add a text item (used by MCP; always attributed to MCP and notifies the UI).
    pub async fn add_text_item(
        &self,
        content: &str,
        notes: Option<&str>,
    ) -> Result<ClipboardItem, Box<dyn std::error::Error>> {
        let hash = ClipboardItem::calculate_text_hash(content);

        let metadata = crate::core::models::WindowMetadata {
            source_app: "MCP".to_string(),
            window_title: String::new(),
            source_url: None,
            is_self: false,
        };

        let mut item = ClipboardItem::new_text(content.to_string(), metadata);
        item.content_hash = hash;
        Self::populate_local_code_language(&mut item);

        if let Some(note) = notes {
            item.user_note = Some(note.to_string());
        }

        let repo = &self.repository;
        repo.insert(&item).await?;
        self.app_handle.emit(CoreEvent::ClipboardChanged);

        Ok(item)
    }

    /// Get aggregate statistics in a single table scan.
    pub async fn get_statistics(&self) -> Result<serde_json::Value, sqlx::Error> {
        let (total, text_count, link_count, image_count, file_count, pinned_count, favorite_count): (
            i64,
            i64,
            i64,
            i64,
            i64,
            i64,
            i64,
        ) = sqlx::query_as(
            r#"
            SELECT
                COUNT(*) AS total,
                COALESCE(SUM(CASE WHEN type = 'text' THEN 1 ELSE 0 END), 0) AS text_count,
                COALESCE(SUM(CASE WHEN type = 'link' THEN 1 ELSE 0 END), 0) AS link_count,
                COALESCE(SUM(CASE WHEN type = 'image' THEN 1 ELSE 0 END), 0) AS image_count,
                COALESCE(SUM(CASE WHEN type = 'file' THEN 1 ELSE 0 END), 0) AS file_count,
                COALESCE(SUM(CASE WHEN is_pinned = 1 THEN 1 ELSE 0 END), 0) AS pinned_count,
                COALESCE(SUM(CASE WHEN is_favorite = 1 THEN 1 ELSE 0 END), 0) AS favorite_count
            FROM clipboard_items
            WHERE is_deleted = 0
            "#,
        )
        .fetch_one(self.repository.pool())
        .await?;

        Ok(serde_json::json!({
            "total": total,
            "by_type": {
                "text": text_count,
                "link": link_count,
                "image": image_count,
                "file": file_count
            },
            "pinned": pinned_count,
            "favorite": favorite_count
        }))
    }

    /// Get all non-deleted items (for export).
    pub async fn get_all_items(&self) -> Result<Vec<ClipboardItem>, sqlx::Error> {
        let repo = &self.repository;
        let items = sqlx::query_as::<_, ClipboardItem>(
            "SELECT * FROM clipboard_items WHERE is_deleted = 0 ORDER BY created_at ASC",
        )
        .fetch_all(repo.pool())
        .await?;
        Ok(items)
    }

    /// Insert by content hash if not exists (used by import).
    /// If a ghost image row (`image_paths IS NULL`) already holds the hash, backfill its images.
    pub async fn insert_item_if_not_exists(
        &self,
        item: &ClipboardItem,
    ) -> Result<bool, sqlx::Error> {
        let mut prepared_item = item.clone();
        Self::populate_local_code_language(&mut prepared_item);
        let repo = &self.repository;
        if let Some(existing) = repo.find_by_hash(&prepared_item.content_hash).await? {
            if existing.type_ == "image" && existing.image_paths.is_none() {
                if let Some(ref incoming_paths) = prepared_item.image_paths {
                    if repo
                        .backfill_image_paths_if_missing(&existing.id, incoming_paths)
                        .await?
                    {
                        return Ok(true);
                    }
                }
            }
            return Ok(false);
        }
        repo.insert(&prepared_item).await?;
        Ok(true)
    }

    pub async fn import_workbench(&self, wb: &Workbench) -> Result<String, sqlx::Error> {
        self.repository.upsert_imported_workbench(wb).await
    }

    pub async fn ensure_default_workbench_id(&self) -> Result<String, sqlx::Error> {
        self.repository.ensure_default_workbench().await
    }

    fn populate_local_code_language(item: &mut ClipboardItem) {
        code_language::populate_local_code_language(item);
    }

    /// Delete image files (original + thumbnail + legacy raw/thumb) strictly confined inside `image_dir`.
    fn cleanup_image_files(image_dir: &Path, item_type: &str, image_paths: Option<&str>) {
        if item_type != "image" {
            return;
        }
        let remove_if_contained = |candidate: &str| {
            let trimmed = candidate.trim();
            if trimmed.is_empty() {
                return;
            }
            let raw_path = Path::new(trimmed);
            let resolved = if raw_path.is_absolute() {
                raw_path.to_path_buf()
            } else {
                image_dir.join(raw_path)
            };
            if !crate::core::safe_open::is_path_within_dir(&resolved, image_dir) {
                return;
            }
            if let Err(e) = std::fs::remove_file(&resolved) {
                if e.kind() != std::io::ErrorKind::NotFound {
                    eprintln!("[Delete] failed to delete {}: {}", trimmed, e);
                }
            }
        };
        if let Some(paths_str) = image_paths {
            if let Ok(paths) = serde_json::from_str::<serde_json::Value>(paths_str) {
                for key in &IMAGE_PATH_KEYS {
                    if let Some(p) = paths[key].as_str() {
                        remove_if_contained(p);
                    }
                }
            } else {
                // Legacy single-path format
                remove_if_contained(paths_str);
                let thumb = paths_str.replace(".png", "_thumb.png");
                remove_if_contained(&thumb);
            }
        }
    }

    fn promote_single_image_file_to_item(
        paths_str: &str,
        metadata: &WindowMetadata,
        image_dir: &Path,
    ) -> Result<Option<ClipboardItem>, Box<dyn std::error::Error>> {
        let Some(path_str) = Self::single_file_path(paths_str) else {
            return Ok(None);
        };

        let Ok(canonical_source) = crate::core::safe_open::canonicalize_non_unc_path(path_str)
        else {
            return Ok(None);
        };
        let source_path = canonical_source.as_path();
        let Ok(meta) = std::fs::metadata(source_path) else {
            return Ok(None);
        };
        if !meta.is_file() || meta.len() > 50 * 1024 * 1024 {
            return Ok(None);
        }

        let extension = source_path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();

        if !Self::is_promotable_image_extension(&extension) {
            return Ok(None);
        }

        let Some((_source_bytes, decoded)) =
            Self::read_and_decode_image_with_retry(source_path, 8, 25)
        else {
            eprintln!(
                "Skipped single image file promotion: decode failed after retries for '{}'",
                path_str
            );
            return Ok(None);
        };

        let rgba = decoded.to_rgba8();
        let content_hash =
            ClipboardItem::calculate_rgba_hash(decoded.width(), decoded.height(), rgba.as_raw());
        let mut normalized_png = Vec::new();
        {
            use image::codecs::png::PngEncoder;
            use image::ImageEncoder;
            let encoder = PngEncoder::new(&mut normalized_png);
            encoder
                .write_image(
                    rgba.as_raw(),
                    decoded.width(),
                    decoded.height(),
                    image::ColorType::Rgba8.into(),
                )
                .map_err(|e| format!("Failed to encode promoted image as png: {}", e))?;
        }

        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_millis();
        let unique_suffix = &uuid::Uuid::new_v4().simple().to_string()[..8];
        let filename = format!("{}_{}.png", timestamp, unique_suffix);
        let thumb_filename = format!("{}_{}_thumb.png", timestamp, unique_suffix);
        let image_path = image_dir.join(&filename);
        let thumb_path = image_dir.join(&thumb_filename);

        std::fs::write(&image_path, &normalized_png)?;

        let thumbnail = crate::core::thumbnail::generate_thumbnail(&decoded, 300);
        if let Err(error) = thumbnail.save(&thumb_path) {
            eprintln!(
                "Failed to save promoted image thumbnail for '{}': {}. Fallback to source copy.",
                path_str, error
            );
            if let Err(copy_err) = std::fs::copy(&image_path, &thumb_path) {
                let _ = std::fs::remove_file(&image_path);
                return Err(copy_err.into());
            }
        }

        let image_paths_json = serde_json::json!({
            "original": image_path.to_string_lossy().to_string(),
            "thumbnail": thumb_path.to_string_lossy().to_string()
        })
        .to_string();

        let now = chrono::Utc::now().timestamp();
        let item = ClipboardItem {
            id: uuid::Uuid::new_v4().to_string(),
            type_: "image".to_string(),
            content: Some(format!("[Image: {}]", filename)),
            original_content: None,
            content_hash,
            image_paths: Some(image_paths_json),
            ocr_text: None,
            code_language: None,
            embedding: None,
            tags: None,
            user_note: None,
            metadata: serde_json::to_string(metadata).ok(),
            is_pinned: false,
            is_favorite: false,
            is_deleted: false,
            pinned_at: None,
            pin_order: None,
            favorite_order: None,
            workbench_id: None,
            created_at: now,
            updated_at: now,
            has_raw_formats: false,
            content_truncated: false,
            ocr_truncated: false,
            content_updated: false,
        };

        Ok(Some(item))
    }

    fn single_file_path(paths_str: &str) -> Option<&str> {
        let mut iter = paths_str.lines().map(str::trim).filter(|p| !p.is_empty());
        let path = iter.next()?;
        if iter.next().is_some() {
            return None;
        }
        Some(path)
    }

    fn is_qollect_managed_source(source_app: &str) -> bool {
        let normalized = source_app.trim().to_ascii_lowercase();
        let normalized = normalized.strip_suffix(".exe").unwrap_or(&normalized);
        if normalized.is_empty() || normalized == "unknown" {
            return false;
        }
        let compact: String = normalized
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();

        normalized.contains("qollect")
            || normalized.contains("quick input")
            || normalized.contains("quick-input")
            || normalized.contains("quick note")
            || normalized.contains("quick-note")
            || normalized.contains("快速输入")
            || normalized.contains("快速笔记")
            || normalized.contains("快速备注")
            || compact.contains("quickinput")
            || compact.contains("quicknote")
    }

    fn read_and_decode_image_with_retry(
        path: &Path,
        retries: usize,
        delay_ms: u64,
    ) -> Option<(Vec<u8>, image::DynamicImage)> {
        let total = retries.max(1);
        for attempt in 0..total {
            let within_limit = std::fs::metadata(path)
                .map(|m| m.is_file() && m.len() <= crate::core::thumbnail::MAX_SAFE_IMAGE_BYTES as u64)
                .unwrap_or(false);
            if within_limit {
                if let Ok(bytes) = std::fs::read(path) {
                    if !bytes.is_empty() {
                        if let Ok(image) = crate::core::thumbnail::decode_image_bounded_default(&bytes) {
                            return Some((bytes, image));
                        }
                    }
                }
            }

            if attempt + 1 < total {
                std::thread::sleep(std::time::Duration::from_millis(delay_ms));
            }
        }
        None
    }

    fn is_promotable_image_extension(extension: &str) -> bool {
        matches!(
            extension,
            "bmp" | "png" | "jpg" | "jpeg" | "webp" | "gif" | "tif" | "tiff"
        )
    }

    pub fn image_dir(&self) -> &std::path::Path {
        &self.image_dir
    }

    /// Get raw clipboard formats for an item (for export).
    pub async fn get_raw_formats(
        &self,
        item_id: &str,
    ) -> Result<Vec<(String, Vec<u8>)>, sqlx::Error> {
        let repo = &self.repository;
        repo.get_raw_formats(item_id).await
    }

    pub async fn get_all_raw_formats_map(
        &self,
    ) -> Result<std::collections::HashMap<String, Vec<(String, Vec<u8>)>>, sqlx::Error> {
        self.repository.get_all_raw_formats_map().await
    }

    /// Insert raw clipboard formats for an item (for import).
    pub async fn insert_raw_formats(
        &self,
        item_id: &str,
        formats: &[(String, Vec<u8>)],
    ) -> Result<(), sqlx::Error> {
        let repo = &self.repository;
        repo.insert_raw_formats(item_id, formats).await
    }

    fn is_safe_backup_image_filename(raw: &str) -> bool {
        let trimmed = raw.trim();
        !trimmed.is_empty()
            && trimmed != "."
            && trimmed != ".."
            && !trimmed.contains('/')
            && !trimmed.contains('\\')
            && !trimmed.contains("..")
            && !trimmed.contains(':')
            && !trimmed.chars().any(|c| c.is_control())
    }

    fn relativize_image_path_for_export(
        raw: &str,
        image_dir: &Path,
        canonical_image_dir: Option<&Path>,
    ) -> String {
        let trimmed = raw.trim();
        if Self::is_safe_backup_image_filename(trimmed) {
            return trimmed.to_string();
        }
        let path = Path::new(trimmed);
        if let Some(canon_base) = canonical_image_dir {
            let candidate = if path.is_absolute() {
                path.to_path_buf()
            } else {
                image_dir.join(path)
            };
            if let Ok(canon_file) = std::fs::canonicalize(&candidate) {
                if let Ok(rel) = canon_file.strip_prefix(canon_base) {
                    if let Some(rel_str) = rel.to_str() {
                        if Self::is_safe_backup_image_filename(rel_str) {
                            return rel_str.to_string();
                        }
                    }
                }
            }
        }
        if let Ok(rel) = path.strip_prefix(image_dir) {
            if let Some(rel_str) = rel.to_str() {
                if Self::is_safe_backup_image_filename(rel_str) {
                    return rel_str.to_string();
                }
            }
        }
        trimmed.to_string()
    }

    fn sanitize_item_for_backup_export(
        item: &mut ClipboardItem,
        image_dir: &Path,
        canonical_image_dir: Option<&Path>,
    ) {
        item.metadata = crate::core::models::scrub_sensitive_metadata(item.metadata.as_deref());
        if let Some(paths_str) = item.image_paths.as_deref() {
            if let Ok(mut parsed) = serde_json::from_str::<serde_json::Value>(paths_str) {
                if let Some(obj) = parsed.as_object_mut() {
                    let mut changed = false;
                    for key in IMAGE_PATH_KEYS {
                        if let Some(slot) = obj.get_mut(key) {
                            let next_opt = slot.as_str().and_then(|val| {
                                let next = Self::relativize_image_path_for_export(
                                    val,
                                    image_dir,
                                    canonical_image_dir,
                                );
                                (next != val).then_some(next)
                            });
                            if let Some(next) = next_opt {
                                *slot = serde_json::Value::String(next);
                                changed = true;
                            }
                        }
                    }
                    if changed {
                        item.image_paths = serde_json::to_string(&parsed).ok();
                    }
                }
            } else {
                let next = Self::relativize_image_path_for_export(
                    paths_str,
                    image_dir,
                    canonical_image_dir,
                );
                if next != paths_str {
                    item.image_paths = Some(next);
                }
            }
        }
    }

    fn sanitize_imported_backup_item(
        raw: &ClipboardItem,
        image_dir: &Path,
    ) -> Option<ClipboardItem> {
        let mut item = raw.clone();
        let now = chrono::Utc::now().timestamp();
        item.id = uuid::Uuid::new_v4().to_string();
        item.is_deleted = false;
        item.pin_order = None;
        item.favorite_order = None;
        item.has_raw_formats = false;
        item.content_truncated = false;
        item.ocr_truncated = false;
        item.content_updated = false;
        item.metadata = crate::core::models::scrub_sensitive_metadata(item.metadata.as_deref());
        if item.created_at <= 0 {
            item.created_at = now;
        }
        if item.updated_at <= 0 {
            item.updated_at = item.created_at;
        }

        if item.type_ == "image" {
            let paths_str = item.image_paths.as_deref()?.trim();
            if paths_str.is_empty() {
                return None;
            }
            let mut verified_file: Option<PathBuf> = None;
            let sanitized_paths = if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(paths_str)
            {
                let obj = parsed.as_object()?;
                let mut clean_map = serde_json::Map::new();
                for key in IMAGE_PATH_KEYS {
                    if let Some(val) = obj.get(key).and_then(|v| v.as_str()) {
                        let fname = val.trim();
                        if !Self::is_safe_backup_image_filename(fname) {
                            continue;
                        }
                        let candidate = image_dir.join(fname);
                        if crate::core::safe_open::is_path_within_dir(&candidate, image_dir)
                            && candidate.is_file()
                        {
                            if verified_file.is_none() {
                                verified_file = Some(candidate);
                            }
                            clean_map.insert(
                                key.to_string(),
                                serde_json::Value::String(fname.to_string()),
                            );
                        }
                    }
                }
                if clean_map.is_empty() {
                    return None;
                }
                serde_json::to_string(&serde_json::Value::Object(clean_map)).ok()?
            } else {
                if !Self::is_safe_backup_image_filename(paths_str) {
                    return None;
                }
                let candidate = image_dir.join(paths_str);
                if !crate::core::safe_open::is_path_within_dir(&candidate, image_dir)
                    || !candidate.is_file()
                {
                    return None;
                }
                verified_file = Some(candidate);
                paths_str.to_string()
            };

            let disk_file = verified_file?;
            item.image_paths = Some(sanitized_paths);

            let hash_valid = item.content_hash.len() == 64
                && item.content_hash.bytes().all(|b| b.is_ascii_hexdigit());
            if !hash_valid {
                let bytes = std::fs::read(&disk_file).ok()?;
                item.content_hash = ClipboardItem::calculate_image_hash(&bytes);
            }
        } else {
            item.image_paths = None;
            if item.type_ == "file" {
                let content = item.content.as_deref()?;
                if content.trim().is_empty() {
                    return None;
                }
                item.content_hash = blake3::hash(content.as_bytes()).to_hex().to_string();
            } else if let Some(content) = item.content.as_deref() {
                item.content_hash = ClipboardItem::calculate_text_hash(content);
            } else if item.content_hash.trim().is_empty() {
                return None;
            }
        }

        Self::populate_local_code_language(&mut item);
        Some(item)
    }

    /// Export all active items to `<data_dir>/backups/qollect-backup-YYYYMMDD-HHMMSS.json`.
    /// Scrubs sensitive metadata (`share_cache`), relativizes managed `image_paths`, and writes atomically.
    pub async fn export_backup_to_default_dir(&self) -> Result<(usize, PathBuf), String> {
        let mut items = self.get_all_items().await.map_err(|e| e.to_string())?;
        let count = items.len();
        let backup_dir = self.app_dir.join("backups");
        let image_dir = self.image_dir.clone();
        let path = tokio::task::spawn_blocking(move || {
            std::fs::create_dir_all(&backup_dir).map_err(|e| format!("创建备份目录失败: {e}"))?;
            let canonical_image_dir = std::fs::canonicalize(&image_dir).ok();
            for item in &mut items {
                Self::sanitize_item_for_backup_export(
                    item,
                    &image_dir,
                    canonical_image_dir.as_deref(),
                );
            }

            let ts = chrono::Local::now().format("%Y%m%d-%H%M%S");
            let path = backup_dir.join(format!("qollect-backup-{ts}.json"));
            let tmp_path = backup_dir.join(format!(
                ".qollect-backup-{ts}-{}.tmp",
                &uuid::Uuid::new_v4().simple().to_string()[..8]
            ));
            let json =
                serde_json::to_string_pretty(&items).map_err(|e| format!("序列化失败: {e}"))?;
            std::fs::write(&tmp_path, json).map_err(|e| {
                let _ = std::fs::remove_file(&tmp_path);
                format!("写入临时备份失败: {e}")
            })?;
            if let Err(err) = std::fs::rename(&tmp_path, &path) {
                #[cfg(target_os = "windows")]
                {
                    if path.exists() {
                        let _ = std::fs::remove_file(&path);
                        if std::fs::rename(&tmp_path, &path).is_ok() {
                            return Ok::<_, String>(path);
                        }
                    }
                }
                let _ = std::fs::remove_file(&tmp_path);
                return Err(format!("原子落盘备份失败: {err}"));
            }
            Ok::<_, String>(path)
        })
        .await
        .map_err(|e| format!("导出任务失败: {e}"))??;
        Ok((count, path))
    }

    /// Deduplicate-import items from the latest `.json` file inside `<data_dir>/backups/`,
    /// returning detailed `(imported, skipped, failed, filename)` counts without swallowing DB errors.
    pub async fn import_latest_backup_report(&self) -> Result<BackupImportReport, String> {
        let backup_dir = self.app_dir.join("backups");
        let image_dir = self.image_dir.clone();
        let (filename, sanitized_items, pre_skipped) = tokio::task::spawn_blocking(move || {
            use std::io::Read as _;

            let mut files: Vec<(Option<std::time::SystemTime>, String, PathBuf)> =
                std::fs::read_dir(&backup_dir)
                    .map_err(|_| {
                        "未找到 backups 目录，请先导出备份或把备份 JSON 放进数据目录/backups"
                            .to_string()
                    })?
                    .filter_map(|e| e.ok())
                    .filter_map(|e| {
                        let p = e.path();
                        if !p.is_file() {
                            return None;
                        }
                        let is_json = p
                            .extension()
                            .and_then(|s| s.to_str())
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"));
                        if !is_json {
                            return None;
                        }
                        let modified = e.metadata().ok().and_then(|m| m.modified().ok());
                        let name = p
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or_default()
                            .to_string();
                        Some((modified, name, p))
                    })
                    .collect();
            files.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
            let (_, fname, latest) = files
                .pop()
                .ok_or_else(|| "backups 目录中暂无 .json 备份文件".to_string())?;

            let meta =
                std::fs::metadata(&latest).map_err(|e| format!("读取备份文件信息失败: {e}"))?;
            if meta.len() > MAX_BACKUP_IMPORT_BYTES {
                return Err("备份文件超过 64MB 安全上限，已拒绝导入".to_string());
            }
            let file =
                std::fs::File::open(&latest).map_err(|e| format!("打开备份文件失败: {e}"))?;
            let mut raw_bytes = Vec::new();
            file.take(MAX_BACKUP_IMPORT_BYTES + 1)
                .read_to_end(&mut raw_bytes)
                .map_err(|e| format!("读取备份失败: {e}"))?;
            if raw_bytes.len() as u64 > MAX_BACKUP_IMPORT_BYTES {
                return Err("备份文件超过 64MB 安全上限，已拒绝导入".to_string());
            }

            let raw_items: Vec<ClipboardItem> = serde_json::from_slice(&raw_bytes)
                .map_err(|e| format!("备份 JSON 格式无效: {e}"))?;

            let mut sanitized = Vec::with_capacity(raw_items.len());
            let mut pre_skipped = 0usize;
            let mut batch_hashes = std::collections::HashSet::new();
            for raw in &raw_items {
                match Self::sanitize_imported_backup_item(raw, &image_dir) {
                    Some(clean) if batch_hashes.insert(clean.content_hash.clone()) => {
                        sanitized.push(clean);
                    }
                    _ => {
                        pre_skipped += 1;
                    }
                }
            }

            Ok::<_, String>((fname, sanitized, pre_skipped))
        })
        .await
        .map_err(|e| format!("导入任务失败: {e}"))??;

        let mut imported = 0usize;
        let mut skipped = pre_skipped;
        let mut failed = 0usize;
        for item in &sanitized_items {
            match self.insert_item_if_not_exists(item).await {
                Ok(true) => imported += 1,
                Ok(false) => skipped += 1,
                Err(err) => {
                    failed += 1;
                    eprintln!("[BackupImport] failed to insert item {}: {}", item.id, err);
                }
            }
        }

        Ok(BackupImportReport {
            imported,
            skipped,
            failed,
            filename,
        })
    }

    /// Deduplicate-import items from the latest `.json` file inside `<data_dir>/backups/`.
    pub async fn import_latest_backup_from_default_dir(&self) -> Result<(usize, String), String> {
        let report = self.import_latest_backup_report().await?;
        if report.failed > 0 && report.imported == 0 {
            return Err(format!(
                "从 {} 导入失败（{} 条写入出错，{} 条跳过）",
                report.filename, report.failed, report.skipped
            ));
        }
        Ok((report.imported, report.filename))
    }

    /// Clear all clipboard data (all history/FTS/tags/raw formats/collector/sync tables,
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

        sqlx::query("DELETE FROM clipboard_raw_formats")
            .execute(&mut *tx)
            .await
            .map_err(|e| format!("Failed to delete raw formats: {}", e))?;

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

        // Purge transient in-memory chunk reassembly buffers and transition state.
        self.chunk_buffer.lock().clear();
        *self.transition_state.lock() = ClipboardTransitionState::default();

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

#[cfg(test)]
mod tests {
    use super::*;

    fn make_state() -> Arc<Mutex<ClipboardTransitionState>> {
        Arc::new(Mutex::new(ClipboardTransitionState::default()))
    }

    #[test]
    fn suppresses_short_rollback_duplicate_for_a_b_a_pattern() {
        let state = make_state();

        let first = ClipboardManager::analyze_clipboard_transition_at(&state, "hash-a", 10_000);
        assert!(!first.suppress_rollback_duplicate);

        let second = ClipboardManager::analyze_clipboard_transition_at(&state, "hash-b", 10_120);
        assert!(!second.suppress_rollback_duplicate);

        let third = ClipboardManager::analyze_clipboard_transition_at(&state, "hash-a", 10_260);
        assert!(third.suppress_rollback_duplicate);
    }

    #[test]
    fn does_not_suppress_late_return_to_previous_hash() {
        let state = make_state();

        ClipboardManager::analyze_clipboard_transition_at(&state, "hash-a", 30_000);
        ClipboardManager::analyze_clipboard_transition_at(&state, "hash-b", 30_120);

        let third = ClipboardManager::analyze_clipboard_transition_at(&state, "hash-a", 31_500);
        assert!(!third.suppress_rollback_duplicate);
    }

    #[test]
    fn test_identifies_routine_micro_text_as_noise() {
        // 1~2 chars of routine numbers, letters, Chinese words, and punctuation
        assert!(ClipboardManager::is_disposable_micro_noise("1"));
        assert!(ClipboardManager::is_disposable_micro_noise("42"));
        assert!(ClipboardManager::is_disposable_micro_noise("a"));
        assert!(ClipboardManager::is_disposable_micro_noise("ok"));
        assert!(ClipboardManager::is_disposable_micro_noise("id"));
        assert!(ClipboardManager::is_disposable_micro_noise("好"));
        assert!(ClipboardManager::is_disposable_micro_noise("收到"));
        assert!(ClipboardManager::is_disposable_micro_noise("，"));
        assert!(ClipboardManager::is_disposable_micro_noise("。"));
        assert!(ClipboardManager::is_disposable_micro_noise("  42  "));
    }

    #[test]
    fn test_preserves_special_symbols_and_emoji() {
        // Special symbols, math, arrows, currencies, and emojis should NEVER be filtered
        assert!(!ClipboardManager::is_disposable_micro_noise("✓"));
        assert!(!ClipboardManager::is_disposable_micro_noise("→"));
        assert!(!ClipboardManager::is_disposable_micro_noise("★"));
        assert!(!ClipboardManager::is_disposable_micro_noise("℃"));
        assert!(!ClipboardManager::is_disposable_micro_noise("🔥"));
        assert!(!ClipboardManager::is_disposable_micro_noise("¥"));
        assert!(!ClipboardManager::is_disposable_micro_noise("￥"));
        assert!(!ClipboardManager::is_disposable_micro_noise("€"));
        assert!(!ClipboardManager::is_disposable_micro_noise("π"));
    }

    #[test]
    fn test_identifies_isolated_verification_and_port_digits_as_noise() {
        // 3~6 pure isolated digits without context (verification codes, OTP, ports)
        assert!(ClipboardManager::is_disposable_micro_noise("123"));
        assert!(ClipboardManager::is_disposable_micro_noise("4829"));
        assert!(ClipboardManager::is_disposable_micro_noise("8080"));
        assert!(ClipboardManager::is_disposable_micro_noise("849201"));
        assert!(ClipboardManager::is_disposable_micro_noise(" 999999 "));
    }

    #[test]
    fn test_preserves_meaningful_longer_digits_and_contextual_text() {
        // Critical assets and contextual strings must be preserved
        assert!(!ClipboardManager::is_disposable_micro_noise("13800138000")); // Mobile phone
        assert!(!ClipboardManager::is_disposable_micro_noise("123456789012")); // Express tracking
        assert!(!ClipboardManager::is_disposable_micro_noise("12345678")); // 8 digits
        assert!(!ClipboardManager::is_disposable_micro_noise("价格 100")); // Contextual
        assert!(!ClipboardManager::is_disposable_micro_noise("端口 8080")); // Contextual
        assert!(!ClipboardManager::is_disposable_micro_noise("v1.2")); // Version
        assert!(!ClipboardManager::is_disposable_micro_noise("#8080")); // Hash / color
        assert!(!ClipboardManager::is_disposable_micro_noise("你好世界")); // Normal text
    }

    #[test]
    fn test_is_cleaner_text_variant() {
        // Dirty text with accidental outer spaces should be upgraded to clean text
        assert!(ClipboardManager::is_cleaner_text_variant("  hello  ", "hello"));
        assert!(ClipboardManager::is_cleaner_text_variant("\nhello\n", "hello"));
        assert!(ClipboardManager::is_cleaner_text_variant("  hello", "hello"));
        assert!(ClipboardManager::is_cleaner_text_variant("hello  ", "hello"));
        assert!(ClipboardManager::is_cleaner_text_variant("   hello   ", " hello "));

        // Identical text is not a cleaner variant
        assert!(!ClipboardManager::is_cleaner_text_variant("hello", "hello"));
        assert!(!ClipboardManager::is_cleaner_text_variant("  hello  ", "  hello  "));

        // Different core text is NOT a cleaner variant
        assert!(!ClipboardManager::is_cleaner_text_variant("hello", "world"));
        assert!(!ClipboardManager::is_cleaner_text_variant("  hello  ", "world"));

        // More dirty text should NOT replace clean text
        assert!(!ClipboardManager::is_cleaner_text_variant("hello", "  hello  "));
    }

    #[test]
    fn test_should_apply_ai_title() {
        // 1. Natural Chinese memos: >= 10 CJK chars allowed, < 10 chars rejected
        assert!(ClipboardManager::should_apply_ai_title("明天下午三点和张三开会确认合同"));
        assert!(ClipboardManager::should_apply_ai_title("这是一个非常重要的系统架构备忘录"));
        assert!(!ClipboardManager::should_apply_ai_title("好的收到"));
        assert!(!ClipboardManager::should_apply_ai_title("你好世界"));

        // 2. Code snippets: Multi-line (>= 3 lines) or structural defs allowed
        let multi_line_code = "let a = 1;\nlet b = 2;\nprintln!(\"{}\", a + b);";
        assert!(ClipboardManager::should_apply_ai_title(multi_line_code));

        let func_def = "def calculate_tax(amount): return amount * 0.2";
        assert!(ClipboardManager::should_apply_ai_title(func_def));

        let sql_query = "SELECT u.id, u.name FROM users u WHERE u.active = 1";
        assert!(ClipboardManager::should_apply_ai_title(sql_query));

        // Trivial single-line code statements: rejected to prevent noisy titles
        assert!(!ClipboardManager::should_apply_ai_title("const [x, setX] = useState(0);"));
        assert!(!ClipboardManager::should_apply_ai_title("import React from 'react';"));
        assert!(!ClipboardManager::should_apply_ai_title("console.log(data);"));

        // 3. URLs and file paths: rejected (have canonical metadata)
        assert!(!ClipboardManager::should_apply_ai_title("https://github.com/zongqir/qollector"));
        assert!(!ClipboardManager::should_apply_ai_title("/usr/local/bin/python3"));

        // 4. Pure numbers or non-letter noise: rejected
        assert!(!ClipboardManager::should_apply_ai_title("123456789012345678901234567890"));
    }

    #[test]
    fn test_should_trigger_ai_enrichment_and_sensitive_guard() {
        // Sensitive credentials must be blocked from AI enrichment
        assert!(ClipboardManager::is_sensitive_credential_candidate("-----BEGIN RSA PRIVATE KEY-----\nMIIEow..."));
        assert!(ClipboardManager::is_sensitive_credential_candidate("eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9..."));
        assert!(ClipboardManager::is_sensitive_credential_candidate("AKIAIOSFODNN7EXAMPLE"));
        assert!(ClipboardManager::is_sensitive_credential_candidate("ghp_1234567890abcdefghijklmnopqrstuvwxyz"));
        assert!(ClipboardManager::is_sensitive_credential_candidate("Bearer secret-token-xyz"));

        // Sensitive credentials reject trigger
        assert!(!ClipboardManager::should_trigger_ai_enrichment("-----BEGIN RSA PRIVATE KEY-----\nMIIEow..."));
        assert!(!ClipboardManager::should_trigger_ai_enrichment("Bearer secret-token-xyz-12345678901234567890"));

        // Meaningful content triggers enrichment
        assert!(ClipboardManager::should_trigger_ai_enrichment("明天下午三点和张三开会确认合同"));
        let func_def = "def calculate_tax(amount): return amount * 0.2";
        assert!(ClipboardManager::should_trigger_ai_enrichment(func_def));

        // Short / noise content rejects trigger
        assert!(!ClipboardManager::should_trigger_ai_enrichment("好的"));
        assert!(!ClipboardManager::should_trigger_ai_enrichment("8080"));
    }

    struct DummyClipboard;

    #[async_trait::async_trait]
    impl PlatformClipboard for DummyClipboard {
        fn register_listener(&self, _callback: ClipboardCallback) -> Result<(), ClipboardError> {
            Ok(())
        }
        async fn get_content(&self) -> Result<ClipboardContent, ClipboardError> {
            Err(ClipboardError::UnsupportedType)
        }
        async fn set_content(&self, _content: ClipboardContent) -> Result<(), ClipboardError> {
            Ok(())
        }
        fn get_active_window_info(&self) -> Result<WindowMetadata, ClipboardError> {
            Ok(WindowMetadata {
                source_app: "Test".to_string(),
                window_title: "Test".to_string(),
                source_url: None,
                is_self: false,
            })
        }
        async fn clear(&self) -> Result<(), ClipboardError> {
            Ok(())
        }
    }

    async fn build_test_manager(root: &Path) -> ClipboardManager {
        std::fs::create_dir_all(root).unwrap();
        let db_path = root.join("qollect.db");
        let repo = ClipboardRepository::new(db_path).await.unwrap();
        let config_repo = Arc::new(ConfigRepository::new(repo.pool().clone()));
        ClipboardManager::new(
            Arc::new(DummyClipboard),
            repo,
            config_repo,
            root.to_path_buf(),
            Arc::new(Mutex::new(AIConfig::default())),
            Arc::new(Mutex::new(None)),
            crate::events::noop_event_sink(),
            Arc::new(crate::core::app_lock::AppLockState::new(false)),
        )
    }

    #[test]
    fn cleanup_image_files_handles_relative_legacy_and_blocks_traversal() {
        let root = std::env::temp_dir().join(format!("qollect_img_clean_{}", uuid::Uuid::new_v4()));
        let image_dir = root.join("images");
        std::fs::create_dir_all(&image_dir).unwrap();

        let f_orig = image_dir.join("orig.png");
        let f_thumb = image_dir.join("thumb.png");
        let f_raw = image_dir.join("raw.png");
        let f_legacy_thumb = image_dir.join("legacy_thumb.png");
        let outside = root.join("outside.png");
        for f in [&f_orig, &f_thumb, &f_raw, &f_legacy_thumb, &outside] {
            std::fs::write(f, b"png").unwrap();
        }

        let json = serde_json::json!({
            "original": "orig.png",
            "thumbnail": f_thumb.to_string_lossy().to_string(),
            "raw": "raw.png",
            "thumb": "legacy_thumb.png",
        })
        .to_string();
        ClipboardManager::cleanup_image_files(&image_dir, "image", Some(&json));
        assert!(!f_orig.exists());
        assert!(!f_thumb.exists());
        assert!(!f_raw.exists());
        assert!(!f_legacy_thumb.exists());

        let traversal = serde_json::json!({
            "original": "../outside.png",
            "raw": outside.to_string_lossy().to_string(),
        })
        .to_string();
        ClipboardManager::cleanup_image_files(&image_dir, "image", Some(&traversal));
        assert!(outside.exists(), "files outside image_dir must never be deleted");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn backup_export_scrubs_secrets_relativizes_images_and_import_blocks_ghosts_and_traversal() {
        let root = std::env::temp_dir().join(format!("qollect_backup_sec_{}", uuid::Uuid::new_v4()));
        let manager = build_test_manager(&root).await;

        let real_img = manager.image_dir().join("valid_img.png");
        std::fs::write(&real_img, b"fake-png-bytes").unwrap();
        let outside_img = root.join("outside_secret.png");
        std::fs::write(&outside_img, b"secret").unwrap();

        // Out-of-bounds image copy must be rejected
        assert!(manager
            .save_image_copy_to_downloads(&outside_img.to_string_lossy())
            .is_err());
        assert!(manager
            .save_image_copy_to_downloads("../outside_secret.png")
            .is_err());

        let meta = WindowMetadata {
            source_app: "VSCode".to_string(),
            window_title: "main.rs".to_string(),
            source_url: None,
            is_self: false,
        };
        let mut text_item = ClipboardItem::new_text("hello backup world".to_string(), meta.clone());
        text_item.metadata = Some(
            serde_json::json!({
                "source_app": "VSCode",
                "share_cache": { "url": "https://relay.example.com/s/1#secret-key" }
            })
            .to_string(),
        );
        manager.insert_item(&text_item).await.unwrap();

        let mut img_item = ClipboardItem::new_image(
            real_img.to_string_lossy().to_string(),
            real_img.to_string_lossy().to_string(),
            meta.clone(),
        );
        img_item.image_paths = Some(
            serde_json::json!({
                "original": real_img.to_string_lossy().to_string(),
                "thumbnail": real_img.to_string_lossy().to_string(),
            })
            .to_string(),
        );
        manager.insert_item(&img_item).await.unwrap();

        let (exported_count, backup_path) = manager.export_backup_to_default_dir().await.unwrap();
        assert_eq!(exported_count, 2);
        assert!(backup_path.is_file());

        let exported_raw = std::fs::read_to_string(&backup_path).unwrap();
        assert!(
            !exported_raw.contains("share_cache"),
            "export must scrub share_cache secret"
        );
        let exported_items: Vec<ClipboardItem> = serde_json::from_str(&exported_raw).unwrap();
        let exported_img = exported_items.iter().find(|i| i.type_ == "image").unwrap();
        let exported_paths: serde_json::Value =
            serde_json::from_str(exported_img.image_paths.as_deref().unwrap()).unwrap();
        assert_eq!(exported_paths["original"], "valid_img.png");
        assert_eq!(exported_paths["thumbnail"], "valid_img.png");

        // Build a crafted import backup with:
        // 1) Edited text reusing an existing DB item `id` (different content -> new UUID must allow import)
        // 2) Ghost image whose file does not exist in image_dir (must be skipped)
        // 3) Traversal image pointing outside image_dir (must be skipped)
        // 4) Deleted + ordered text item (flags must be sanitized on import)
        let mut edited_same_id = text_item.clone();
        edited_same_id.content = Some("edited backup text with same old id".to_string());
        edited_same_id.is_deleted = true;
        edited_same_id.pin_order = Some(9);
        edited_same_id.favorite_order = Some(5);

        let mut ghost_image = img_item.clone();
        ghost_image.id = uuid::Uuid::new_v4().to_string();
        ghost_image.content_hash = "a".repeat(64);
        ghost_image.image_paths = Some(serde_json::json!({ "original": "missing_ghost.png" }).to_string());

        let mut traversal_image = img_item.clone();
        traversal_image.id = uuid::Uuid::new_v4().to_string();
        traversal_image.content_hash = "b".repeat(64);
        traversal_image.image_paths =
            Some(serde_json::json!({ "original": "../outside_secret.png" }).to_string());

        // Write a newer backup file so mtime selection picks it cleanly across NTFS/APFS/ext4
        std::thread::sleep(std::time::Duration::from_millis(60));
        let crafted_path = root.join("backups").join("aaa-newer-crafted.json");
        std::fs::write(
            &crafted_path,
            serde_json::to_string(&vec![edited_same_id, ghost_image, traversal_image]).unwrap(),
        )
        .unwrap();

        let report = manager.import_latest_backup_report().await.unwrap();
        assert_eq!(report.filename, "aaa-newer-crafted.json");
        assert_eq!(report.imported, 1);
        assert_eq!(report.skipped, 2);
        assert_eq!(report.failed, 0);

        let edited_hash = ClipboardItem::calculate_text_hash("edited backup text with same old id");
        let imported_item = manager
            .find_by_hash(&edited_hash)
            .await
            .unwrap()
            .expect("edited item imported with fresh UUID");
        assert_ne!(imported_item.id, text_item.id);
        assert!(!imported_item.is_deleted);
        assert_eq!(imported_item.pin_order, None);
        assert_eq!(imported_item.favorite_order, None);
        assert!(manager.find_by_hash(&"a".repeat(64)).await.unwrap().is_none());
        assert!(manager.find_by_hash(&"b".repeat(64)).await.unwrap().is_none());

        manager.prepare_shutdown().await;
        let _ = std::fs::remove_dir_all(&root);
    }
}
