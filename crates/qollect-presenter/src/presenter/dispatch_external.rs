//! External / slow I/O presenter operations kept outside `self.state` mutex
//! (`load_full_item_content`, QR/E2EE share upload, OCR, RevealInFolder, OpenItemTarget).

use qollect_core::share::{
    lookup_cached_share, prepare_offline_qr, read_share_payload_for_item, upload_encrypted_share,
    validate_share_relay_url, LOCAL_QR_TEXT_LIMIT,
};

use crate::actions::{PresenterAction, ShellEffect};
use crate::error::{PresenterError, PresenterResult};
use crate::i18n::{self, Locale, errors::ErrorMessageKey};

use super::projection::extract_image_paths;
use super::{PreparedShareModal, QollectPresenter};

impl QollectPresenter {
    /// Resolve and validate the local path for `RevealItemInFolder` with strongly-typed errors.
    pub fn resolve_reveal_target_path(
        item_type: &str,
        image_paths: Option<&str>,
        content: Option<&str>,
        image_dir: &std::path::Path,
    ) -> PresenterResult<String> {
        match item_type {
            "image" => {
                let (orig, thumb) = extract_image_paths(image_paths, image_dir);
                orig.or(thumb).ok_or(PresenterError::Validation {
                    key: ErrorMessageKey::ImagePathMissing,
                    detail: None,
                })
            }
            "file" => content
                .and_then(|raw| raw.lines().map(str::trim).find(|l| !l.is_empty()))
                .map(ToString::to_string)
                .ok_or(PresenterError::Validation {
                    key: ErrorMessageKey::FilePathEmpty,
                    detail: None,
                }),
            _ => Err(PresenterError::Validation {
                key: ErrorMessageKey::RevealUnsupportedType,
                detail: None,
            }),
        }
    }

    /// Hydrate the complete, untruncated original text content of an item directly from SQLite.
    /// Prevents `EditContent` from ever overwriting full text with a truncated preview/snippet.
    pub async fn load_full_item_content(&self, item_id: &str) -> PresenterResult<String> {
        let item = self
            .manager
            .get_item_by_id(item_id)
            .await
            .map_err(|e| {
                PresenterError::validation_detail(ErrorMessageKey::ReadOriginalFailed, e)
            })?
            .ok_or_else(|| PresenterError::NotFound {
                item_id: item_id.to_string(),
            })?;
        Ok(item.content.unwrap_or_default())
    }

    /// Prepare offline QR for short text/link/code (`<= 450B`), or stage opt-in E2EE relay upload.
    pub async fn prepare_share_modal(
        &self,
        item_id: &str,
    ) -> PresenterResult<PreparedShareModal> {
        let full = self
            .manager
            .get_item_by_id(item_id)
            .await
            .map_err(PresenterError::storage)?
            .ok_or_else(|| {
                PresenterError::validation(ErrorMessageKey::ItemMissingOrDeleted, None)
            })?;
        let trimmed = full.content.as_deref().unwrap_or("").trim();
        if matches!(full.type_.as_str(), "text" | "link" | "code")
            && !trimmed.is_empty()
            && trimmed.len() <= LOCAL_QR_TEXT_LIMIT
        {
            let (qr_png_bytes, text) = prepare_offline_qr(&full.type_, full.content.as_deref())
                .map_err(|e| PresenterError::validation_detail(ErrorMessageKey::InvalidInput, e))?;
            return Ok(PreparedShareModal::LocalQr { qr_png_bytes, text });
        }

        let relay_cfg = self.manager.load_share_relay_config().await.unwrap_or_default();
        if !relay_cfg.is_configured() {
            return Err(PresenterError::validation(
                ErrorMessageKey::ShareRelayNotConfigured,
                None,
            ));
        }
        let base = validate_share_relay_url(relay_cfg.trimmed_endpoint())
            .map_err(|e| PresenterError::validation_detail(ErrorMessageKey::InvalidInput, e))?;
        let image_dir = self.manager.image_dir().to_path_buf();
        let item_for_io = full.clone();
        let payload = tokio::task::spawn_blocking(move || {
            read_share_payload_for_item(&item_for_io, &image_dir)
        })
        .await
        .map_err(PresenterError::internal)?
        .map_err(|e| PresenterError::validation_detail(ErrorMessageKey::InvalidInput, e))?;

        let cache_key = format!("{base}|{}:{}", full.id, full.updated_at);
        if let Some(hit) = lookup_cached_share(&cache_key) {
            return Ok(PreparedShareModal::CloudReady {
                qr_png_bytes: hit.qr_png_bytes,
                download_url: hit.download_url,
                ttl_seconds: hit.ttl_seconds,
                filename: payload.filename,
            });
        }

        Ok(PreparedShareModal::NeedsCloudConfirm {
            content_type: payload.content_type,
            filename: payload.filename,
            payload_bytes: payload.raw_bytes.len(),
            relay_endpoint: base,
        })
    }

    /// Encrypt locally with AES-256-GCM and upload to the user-configured HTTPS share relay.
    pub async fn upload_share_item(&self, item_id: &str) -> PresenterResult<PreparedShareModal> {
        let full = self
            .manager
            .get_item_by_id(item_id)
            .await
            .map_err(PresenterError::storage)?
            .ok_or_else(|| {
                PresenterError::validation(ErrorMessageKey::ItemMissingOrDeleted, None)
            })?;
        let relay_cfg = self.manager.load_share_relay_config().await.unwrap_or_default();
        if !relay_cfg.is_configured() {
            return Err(PresenterError::validation(
                ErrorMessageKey::ShareRelayNotConfigured,
                None,
            ));
        }
        let image_dir = self.manager.image_dir().to_path_buf();
        let item_for_io = full.clone();
        let payload = tokio::task::spawn_blocking(move || {
            read_share_payload_for_item(&item_for_io, &image_dir)
        })
        .await
        .map_err(PresenterError::internal)?
        .map_err(|e| PresenterError::validation_detail(ErrorMessageKey::InvalidInput, e))?;

        let cache_key = format!("{}:{}", full.id, full.updated_at);
        let uploaded = upload_encrypted_share(
            relay_cfg.trimmed_endpoint(),
            relay_cfg.trimmed_token(),
            Some(&cache_key),
            &payload.raw_bytes,
            &payload.content_type,
            payload.filename.clone(),
        )
        .await
        .map_err(PresenterError::network)?;

        Ok(PreparedShareModal::CloudReady {
            qr_png_bytes: uploaded.qr_png_bytes,
            download_url: uploaded.download_url,
            ttl_seconds: uploaded.ttl_seconds,
            filename: payload.filename,
        })
    }

    /// Handle slow/blocking external I/O actions outside `self.state` mutex.
    /// Returns `Ok(Some(effects))` if handled, or `Ok(None)` if the action belongs to state dispatch.
    pub(super) async fn try_dispatch_external_io(
        &self,
        action: &PresenterAction,
    ) -> PresenterResult<Option<Vec<ShellEffect>>> {
        match action {
            PresenterAction::RecognizeItemOcr { item_id } => {
                let text = self
                    .manager
                    .recognize_image_and_update(item_id)
                    .await
                    .map_err(PresenterError::internal)?;
                let chars = text.chars().count();
                let mut state = self.state.lock().await;
                let locale = Locale::from_tag(&state.language);
                state.last_error = None;
                state.cached_full_focused = None;
                state.mark_tag_facets_dirty();
                self.reload_stream_into_state(&mut state, true).await?;
                let effects = vec![ShellEffect::ToastFeedback {
                    message: i18n::toasts::ocr_indexed(locale, chars),
                }];
                self.publish_snapshot(&mut state).await;
                Ok(Some(effects))
            }
            PresenterAction::ShareItem { item_id } => {
                let locale = self.current_locale().await;
                let prepared = self.prepare_share_modal(item_id).await?;
                let copy_val = match prepared {
                    PreparedShareModal::LocalQr { text, .. } => text,
                    PreparedShareModal::CloudReady { download_url, .. } => download_url,
                    PreparedShareModal::NeedsCloudConfirm { .. } => {
                        return Err(PresenterError::validation(
                            ErrorMessageKey::InvalidInput,
                            Some("Confirm cloud share upload in the share modal".into()),
                        ));
                    }
                };
                let message = match self.manager.copy_plain_text(&copy_val).await {
                    Ok(()) => i18n::toasts::share_qr_copied(locale),
                    Err(err) => i18n::toasts::share_qr_copy_failed(locale, &err.to_string()),
                };
                Ok(Some(vec![ShellEffect::ToastFeedback { message }]))
            }
            PresenterAction::RevealItemInFolder { item_id } => {
                let locale = self.current_locale().await;
                let full = self
                    .manager
                    .get_item_by_id(item_id)
                    .await
                    .map_err(PresenterError::storage)?
                    .ok_or_else(|| PresenterError::NotFound {
                        item_id: item_id.clone(),
                    })?;
                let image_dir = self.manager.image_dir().to_path_buf();
                let target_path = Self::resolve_reveal_target_path(
                    full.type_.as_str(),
                    full.image_paths.as_deref(),
                    full.content.as_deref(),
                    &image_dir,
                )?;
                let is_image = full.type_ == "image";
                let reveal_result = tokio::task::spawn_blocking(move || {
                    let canonical =
                        qollect_core::core::safe_open::canonicalize_non_unc_path(&target_path)?;
                    if is_image
                        && !qollect_core::core::safe_open::is_path_within_dir(
                            &canonical, &image_dir,
                        )
                    {
                        return Err(i18n::errors::format_error(
                            locale,
                            ErrorMessageKey::ImageOutsideManagedDir,
                            None,
                        ));
                    }
                    qollect_core::core::safe_open::reveal_path_in_explorer(&canonical)
                })
                .await
                .map_err(|e| {
                    PresenterError::validation_detail(ErrorMessageKey::RevealTaskFailed, e)
                })?;
                let mut effects = Vec::new();
                if let Err(err) = reveal_result {
                    effects.push(ShellEffect::ToastFeedback { message: err });
                }
                Ok(Some(effects))
            }
            PresenterAction::OpenItemTarget { item_id } => {
                let full = self
                    .manager
                    .get_item_by_id(item_id)
                    .await
                    .map_err(PresenterError::storage)?
                    .ok_or_else(|| PresenterError::NotFound {
                        item_id: item_id.clone(),
                    })?;
                let open_res = match full.type_.as_str() {
                    "link" => {
                        let raw = full.content.unwrap_or_default();
                        let trimmed = raw.trim();
                        let url = if trimmed.contains("://") {
                            trimmed.to_string()
                        } else {
                            format!("https://{trimmed}")
                        };
                        tokio::task::spawn_blocking(move || {
                            qollect_core::core::safe_open::open_http_url(&url)
                        })
                        .await
                        .map_err(PresenterError::internal)?
                    }
                    "file" => {
                        let first = full
                            .content
                            .as_deref()
                            .and_then(|raw| raw.lines().map(str::trim).find(|l| !l.is_empty()))
                            .unwrap_or_default()
                            .to_string();
                        tokio::task::spawn_blocking(move || {
                            qollect_core::core::safe_open::open_local_file_safely(&first)
                        })
                        .await
                        .map_err(PresenterError::internal)?
                    }
                    _ => Ok(()),
                };
                let mut effects = Vec::new();
                if let Err(err) = open_res {
                    effects.push(ShellEffect::ToastFeedback { message: err });
                }
                Ok(Some(effects))
            }
            _ => Ok(None),
        }
    }
}
