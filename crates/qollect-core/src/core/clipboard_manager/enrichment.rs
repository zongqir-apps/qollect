use super::{ClipboardManager, PendingAiTaskGuard, MAX_PENDING_AI_TASKS};
use crate::ai::{AIConfig, AIService};
use crate::core::item_metadata;
use crate::events::{CoreEvent, SharedEventSink};
use crate::ocr::OcrService;
use crate::repository::clipboard_repo::ClipboardRepository;
use crate::repository::config_repo::ConfigRepository;
use parking_lot::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::sync::Semaphore;

impl ClipboardManager {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn spawn_post_capture_enrichment(
        item_id: String,
        item_type: String,
        item_content: Option<String>,
        item_image_paths: Option<String>,
        repo_clone: Arc<ClipboardRepository>,
        config_repo_clone: Arc<ConfigRepository>,
        ai_config_clone: Arc<Mutex<AIConfig>>,
        ocr_config_clone: Arc<Mutex<Option<OcrService>>>,
        ai_semaphore_clone: Arc<Semaphore>,
        ai_pending_clone: Arc<AtomicUsize>,
        ocr_semaphore_clone: Arc<Semaphore>,
        app_handle_clone: SharedEventSink,
    ) {
            tokio::spawn(async move {
                if item_type == "image" {
                    if let Some(image_paths_str) = item_image_paths {
                        let ocr_service_opt = match crate::ocr::ensure_ocr_service_ready(
                            &ocr_config_clone,
                            &config_repo_clone,
                            &ai_config_clone,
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
                                println!("Auto OCR started: item_id={}", item_id);

                                let image_path = if let Ok(paths) =
                                    serde_json::from_str::<serde_json::Value>(&image_paths_str)
                                {
                                    paths["original"].as_str().unwrap_or("").to_string()
                                } else {
                                    image_paths_str.clone()
                                };

                                if !image_path.is_empty() {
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
                            if pre_enabled {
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
                                    "[AI] skipped OCR text tags: pre_enabled={}",
                                    pre_enabled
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
                    if pre_enabled {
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
                        let should_enrich = Self::should_trigger_ai_enrichment(content);
                        if !should_enrich {
                            println!(
                                "[AI] Skipped AI retrieval enrichment: content below information threshold or sensitive (len={})",
                                content.len()
                            );
                        } else {
                            match service.generate_tags(content, &language).await {
                                Ok((tags, code_language, title, queries)) => {
                                    let has_tags = !tags.is_empty();
                                    let has_code = code_language.is_some();
                                    let has_title = title.is_some();
                                    let has_queries = !queries.is_empty();

                                    if has_tags || has_code || has_title || has_queries {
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

                                            let _ = repo_lock.update(&item).await;
                                            app_handle_clone.emit(CoreEvent::ClipboardChanged);
                                            println!(
                                                "[AI] tags: {:?}, code_language: {:?}, title: {:?}, queries: {:?}",
                                                tags, code_language, title, queries
                                            );
                                        }
                                    }
                                }
                                Err(e) => {
                                    eprintln!("[AI] tag/retrieval generation failed: {}", e);
                                }
                            }
                        }
                        println!("[AI] lock released");
                    } else {
                        println!(
                            "[AI] skipped content tags: pre_enabled={}",
                            pre_enabled
                        );
                    }
                }
            });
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

        let cached_ocr = { self.ocr_config.lock().clone() };
        let service = match cached_ocr {
            Some(existing) => existing,
            None => {
                let ocr_cfg = self.load_ocr_config().await.unwrap_or_default();
                let ai_cfg = self.load_ai_config().await.unwrap_or_default();
                crate::ocr::OcrService::new_with_ai(ocr_cfg, Some(&ai_cfg))
                    .map_err(|e| format!("OCR 引擎初始化失败（请先在设置中配置 OCR）: {e}"))?
            }
        };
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


    /// Validate local OCR engine readiness (without requiring a sample image).
    pub fn test_ocr_config(config: &crate::ocr::OcrConfig) -> Result<String, String> {
        let _svc = crate::ocr::OcrService::new(config.clone())
            .map_err(|e| format!("OCR 配置校验失败: {e}"))?;
        Ok(format!("本地 OCR 引擎就绪 ({})", config.language))
    }

    /// Validate either offline native OCR or AI Vision OCR using the saved main AI credentials.
    pub async fn test_ocr_config_async(
        &self,
        config: &crate::ocr::OcrConfig,
    ) -> Result<String, String> {
        match config.engine {
            crate::ocr::OcrEngineMode::Native => Self::test_ocr_config(config),
            crate::ocr::OcrEngineMode::AiVision => {
                let ai_cfg = self.load_ai_config().await.unwrap_or_default();
                let svc = crate::ocr::OcrService::new_with_ai(config.clone(), Some(&ai_cfg))
                    .map_err(|e| format!("AI 视觉 OCR 配置失败: {e}"))?;
                svc.test_connection()
                    .await
                    .map_err(|e| format!("AI 视觉 OCR 测试失败: {e}"))?;
                Ok(format!("AI 视觉 OCR 连通性测试通过（{}）", svc.provider_name()))
            }
        }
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

    fn build_ai_assistant_prompts(
        content: &str,
        preset: &str,
        custom_prompt: Option<&str>,
    ) -> (String, String, u32, f32) {
        if preset == "translate" {
            let has_cjk = content.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c));
            let target = if has_cjk { "English" } else { "Simplified Chinese" };
            let system_prompt = format!(
                "You are a professional, accurate translation engine. Translate the provided text from the original language into {target}.\nStrict rules:\n- Output ONLY the direct translation, nothing else.\n- Do not include quotes, markdown wrappers, conversational prefixes, notes, or explanations.\n- Accurately preserve numbers, technical terms, code identifiers, formatting, and line breaks."
            );
            let bounded: String = content.chars().take(12_000).collect();
            let max_tokens = (bounded.chars().count().min(u32::MAX as usize) as u32)
                .saturating_mul(2)
                .clamp(128, 2048);
            return (system_prompt, bounded, max_tokens, 0.3);
        }
        let system_prompt = match preset {
            "extract" => "You are a sharp analytical assistant. Extract the core mechanism, key tension/contradiction, and one executable takeaway. Output concise plain text in the same language as the input, without Markdown boilerplate or fluff.",
            "summarize" => "Summarize the input into concise, decision-relevant bullet points in the same language. Remove repetition and preserve exact numbers/entities.",
            "rewrite" => "Polish and improve the clarity, flow, and tone of the text while strictly preserving all named entities, numbers, facts, and intent. Return only the rewritten text.",
            "reply" => "Draft a concise, natural, directly sendable reply to the input message in the same language. No placeholders, no preamble, no explanation.",
            _ => "Follow the user's instruction accurately and concisely based on the provided clipboard content. Return only the resulting output without filler.",
        }
        .to_string();
        let user_prompt = match custom_prompt.map(str::trim).filter(|s| !s.is_empty()) {
            Some(instr) => format!("Instruction:\n{instr}\n\nClipboard content:\n{content}"),
            None => content.to_string(),
        };
        (system_prompt, user_prompt, 1200, 0.35)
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
        let (system_prompt, user_prompt, max_tokens, temp) =
            Self::build_ai_assistant_prompts(trimmed, preset, custom_prompt);
        let err_prefix = if preset == "translate" { "AI 翻译失败" } else { "AI 处理失败" };
        service
            .generate_structured_text(&system_prompt, &user_prompt, max_tokens, temp)
            .await
            .map_err(|e| format!("{err_prefix}: {e}"))
    }

    /// Streaming variant of [`Self::run_ai_assistant_action`] supporting live token chunks and cancellation.
    pub async fn run_ai_assistant_action_stream<F>(
        &self,
        content: &str,
        preset: &str,
        custom_prompt: Option<&str>,
        cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
        on_delta: F,
    ) -> Result<String, String>
    where
        F: FnMut(&str) + Send,
    {
        let trimmed = content.trim();
        if trimmed.is_empty() {
            return Err("当前条目没有可供 AI 处理的文本".to_string());
        }
        let ai_cfg = self.load_ai_config().await.unwrap_or_default();
        if !ai_cfg.enabled || ai_cfg.get_current_api_key().trim().is_empty() {
            return Err("请先在设置 → 集成与识别中启用 AI 并填入 API Key".to_string());
        }
        let service = AIService::new(ai_cfg);
        let (system_prompt, user_prompt, max_tokens, temp) =
            Self::build_ai_assistant_prompts(trimmed, preset, custom_prompt);
        let err_prefix = if preset == "translate" { "AI 翻译失败" } else { "AI 处理失败" };
        service
            .generate_structured_text_stream(&system_prompt, &user_prompt, max_tokens, temp, cancel, on_delta)
            .await
            .map_err(|e| format!("{err_prefix}: {e}"))
    }

}
