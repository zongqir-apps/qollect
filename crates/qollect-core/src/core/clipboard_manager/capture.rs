use super::{ClipboardManager, ClipboardTransitionDecision, ClipboardTransitionState, CLIPBOARD_ROLLBACK_SUPPRESSION_WINDOW_MS};
use crate::ai::AIConfig;
use crate::collector;
use crate::core::content_policy;
use crate::core::models::{ClipboardContent, ClipboardItem, WindowMetadata};
use crate::events::{CoreEvent, SharedEventSink};
use crate::ocr::OcrService;
use crate::platform::clipboard_trait::{ClipboardCallback, ClipboardError, PlatformClipboard};
use crate::repository::clipboard_repo::ClipboardRepository;
use crate::repository::config_repo::ConfigRepository;
use parking_lot::Mutex;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::sync::Semaphore;

impl ClipboardManager {
    pub async fn start_monitoring(&self) -> Result<(), ClipboardError> {
        // Spawn one-time startup cleanup
        {
            let repo = self.repository.clone();
            let config_repo = self.config_repo.clone();
            let image_dir = self.image_dir.clone();
            let last_cleanup_at = self.last_cleanup_at.clone();
            let recent_soft_deletes = self.recent_soft_deletes.clone();
            let app_handle_cleanup = self.app_handle.clone();
            tokio::spawn(async move {
                Self::run_cleanup(
                    repo,
                    config_repo,
                    image_dir,
                    last_cleanup_at,
                    recent_soft_deletes,
                    app_handle_cleanup,
                )
                .await;
            });
        }

        // Keep the remote analysis upload window bounded to the most recent day.
        {
            let repo = self.repository.clone();
            let config_repo = self.config_repo.clone();
            let paused = self.paused.clone();
            let shutting_down = self.shutting_down.clone();
            let collector_sync_lock = self.collector_sync_lock.clone();
            tokio::spawn(async move {
                let mut consecutive_failures: u32 = 0;
                let mut backoff_until: Option<tokio::time::Instant> = None;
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
                    if paused.load(Ordering::Relaxed) {
                        continue;
                    }
                    let cfg_ready = match config_repo.load_collector_config().await {
                        Ok(Some(cfg)) if cfg.enabled && collector::is_ready(&cfg) => true,
                        _ => false,
                    };
                    if !cfg_ready {
                        consecutive_failures = 0;
                        backoff_until = None;
                        continue;
                    }
                    if backoff_until.is_some_and(|until| tokio::time::Instant::now() < until) {
                        continue;
                    }
                    let Ok(_sync_guard) = collector_sync_lock.try_lock() else {
                        continue;
                    };
                    match Self::sync_recent_collector_items_locked(repo.clone(), config_repo.clone()).await
                    {
                        Ok(result) => {
                            if result.failed > 0 && result.uploaded == 0 {
                                consecutive_failures = consecutive_failures.saturating_add(1);
                                let exp = (consecutive_failures.saturating_sub(1)).min(4);
                                let delay_secs = (300u64 << exp).min(3600);
                                backoff_until = Some(
                                    tokio::time::Instant::now()
                                        + std::time::Duration::from_secs(delay_secs),
                                );
                            } else if result.uploaded > 0 || result.failed == 0 {
                                consecutive_failures = 0;
                                backoff_until = None;
                            }
                        }
                        Err(error) => {
                            eprintln!("[Collector] background sync skipped: {}", error);
                            consecutive_failures = consecutive_failures.saturating_add(1);
                            let exp = (consecutive_failures.saturating_sub(1)).min(4);
                            let delay_secs = (300u64 << exp).min(3600);
                            backoff_until = Some(
                                tokio::time::Instant::now()
                                    + std::time::Duration::from_secs(delay_secs),
                            );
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
        let ocr_semaphore = self.ocr_semaphore.clone();
        let clipboard_event_lock = self.clipboard_event_lock.clone();
        let transition_state = self.transition_state.clone();
        let app_handle = self.app_handle.clone();
        let paused = self.paused.clone();
        let shutting_down = self.shutting_down.clone();
        let last_cleanup_at = self.last_cleanup_at.clone();
        let recent_soft_deletes = self.recent_soft_deletes.clone();
        let platform = self.platform.clone();

        let callback: ClipboardCallback = Box::new(move |content, metadata| {
            let repo = repo.clone();
            let config_repo = config_repo.clone();
            let image_dir = image_dir.clone();
            let ai_config = ai_config.clone();
            let ocr_config = ocr_config.clone();
            let ai_semaphore = ai_semaphore.clone();
            let ai_pending_tasks = ai_pending_tasks.clone();
            let ocr_semaphore = ocr_semaphore.clone();
            let clipboard_event_lock = clipboard_event_lock.clone();
            let transition_state = transition_state.clone();
            let app_handle = app_handle.clone();
            let paused = paused.clone();
            let shutting_down = shutting_down.clone();
            let last_cleanup_at = last_cleanup_at.clone();
            let recent_soft_deletes = recent_soft_deletes.clone();
            let platform = platform.clone();

            Box::pin(async move {
                if paused.load(Ordering::Relaxed)
                    || shutting_down.load(Ordering::SeqCst)
                {
                    return Ok(());
                }
                // Serialize clipboard events so rapid copies cannot race find_by_hash/insert,
                // invert transition_state, or interleave delete/insert_raw_formats.
                let _event_guard = clipboard_event_lock.lock().await;
                if paused.load(Ordering::Relaxed)
                    || shutting_down.load(Ordering::SeqCst)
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
                    ocr_semaphore,
                    transition_state,
                    app_handle,
                    platform,
                )
                .await
                {
                    eprintln!("Error handling clipboard change: {}", e);
                }
                drop(_event_guard);

                // Debounced cleanup after each clipboard change
                tokio::spawn(async move {
                    Self::run_cleanup(
                        repo,
                        config_repo,
                        image_dir,
                        last_cleanup_at,
                        recent_soft_deletes,
                        app_handle_cleanup,
                    )
                    .await;
                });

                Ok(())
            })
        });

        self.platform.register_listener(callback)?;

        Ok(())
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
        ocr_semaphore: Arc<Semaphore>,
        transition_state: Arc<Mutex<ClipboardTransitionState>>,
        app_handle: SharedEventSink,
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

        let mut item = match &content {
            ClipboardContent::Text(text) => {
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
                        let hash = if let Some(rgba) = img.as_rgba8() {
                            ClipboardItem::calculate_rgba_hash(
                                img.width(),
                                img.height(),
                                rgba.as_raw(),
                            )
                        } else {
                            let rgba = img.to_rgba8();
                            ClipboardItem::calculate_rgba_hash(
                                img.width(),
                                img.height(),
                                rgba.as_raw(),
                            )
                        };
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
                            let thumbnail = crate::core::thumbnail::generate_thumbnail(
                                &img,
                                crate::core::thumbnail::DEFAULT_THUMBNAIL_MAX_DIM,
                            );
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
                    content_hash: image_hash, // Use stable RGBA content hash for deduplication.
                    image_paths: Some(image_paths_json),
                    ocr_text: None,
                    code_language: None,
                    tags: None,
                    user_note: None,
                    metadata: serde_json::to_string(&metadata).ok(),
                    is_favorite: false,
                    is_deleted: false,
                    favorite_order: None,
                    created_at: now,
                    updated_at: now,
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
            if let ClipboardContent::Text(plain) = &content {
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
        } else {
            // Check if this new text supersedes an immediately preceding truncated fragment from remote desktop sync
            if let ClipboardContent::Text(plain) = &content {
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
        }

        let item_type = item.type_.clone();
        let item_content = item.content.clone();
        let item_image_paths = item.image_paths.clone();
        app_handle.emit(CoreEvent::ClipboardChanged);
        println!("[Clipboard] item saved");


        if inserted_new_item {
            Self::spawn_post_capture_enrichment(
                item_id,
                item_type,
                item_content,
                item_image_paths,
                repo,
                config_repo,
                ai_config,
                ocr_config,
                ai_semaphore,
                ai_pending_tasks,
                ocr_semaphore,
                app_handle,
            );
        }

        Ok(())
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

    pub(super) fn analyze_clipboard_transition_at(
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

}
