//! Self-hosted E2EE 10-minute share relay settings DTOs & `SettingsPresenter` actions.
//! Separated from `settings.rs` to keep every file well under the 1,000-line ceiling.

use std::sync::Arc;

use qollect_core::share::{ShareRelayConfig, MASKED_SHARE_TOKEN};

use crate::error::{PresenterError, PresenterResult};
use crate::i18n::errors::ErrorMessageKey;
use crate::i18n::Locale;
use crate::settings::SettingsPresenter;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShareRelaySettingsDto {
    pub enabled: bool,
    pub endpoint: String,
    pub has_token: bool,
}

impl ShareRelaySettingsDto {
    pub(crate) fn from_core(c: &ShareRelayConfig) -> Self {
        Self {
            enabled: c.enabled,
            endpoint: c.endpoint.clone(),
            has_token: !c.upload_token.trim().is_empty(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareRelaySaveRequest {
    pub enabled: bool,
    pub endpoint_input: String,
    pub token_input: String,
    pub clear_token: bool,
}

impl SettingsPresenter {
    pub async fn save_or_test_share_relay_async(
        &self,
        req: ShareRelaySaveRequest,
        test_only: bool,
    ) -> PresenterResult<(ShareRelaySettingsDto, String)> {
        let locale = Locale::from_tag(&self.presenter.snapshot().language);
        let mgr = Arc::clone(self.presenter.manager());
        qollect_core::async_rt::run_on_tokio(async move {
            let mut cfg = mgr.load_share_relay_config().await.unwrap_or_default();
            let stored_token = cfg.upload_token.clone();
            cfg.enabled = req.enabled;
            cfg.endpoint = req.endpoint_input.trim().trim_end_matches('/').to_string();
            if req.clear_token {
                cfg.upload_token.clear();
            } else {
                let raw = req.token_input.trim();
                if !raw.is_empty() && raw != MASKED_SHARE_TOKEN {
                    cfg.upload_token = raw.to_string();
                } else {
                    cfg.upload_token = stored_token;
                }
            }

            let s = crate::i18n::settings::settings_text(locale);
            if test_only || cfg.enabled {
                if cfg.endpoint.is_empty() {
                    return Err(PresenterError::validation_detail(
                        ErrorMessageKey::InvalidInput,
                        s.sr_url_required,
                    ));
                }
                let normalized = qollect_core::share::validate_share_relay_url(&cfg.endpoint)
                    .map_err(|e| PresenterError::validation_detail(ErrorMessageKey::InvalidInput, e))?;
                cfg.endpoint = normalized;
            } else if !cfg.endpoint.is_empty() {
                let normalized = qollect_core::share::validate_share_relay_url(&cfg.endpoint)
                    .map_err(|e| PresenterError::validation_detail(ErrorMessageKey::InvalidInput, e))?;
                cfg.endpoint = normalized;
            }

            if test_only {
                let ok_base = qollect_core::share::test_share_relay_health(
                    cfg.trimmed_endpoint(),
                    cfg.trimmed_token(),
                )
                .await
                .map_err(PresenterError::network)?;
                Ok((
                    ShareRelaySettingsDto::from_core(&cfg),
                    format!("{} ({ok_base})", s.sr_test_ok),
                ))
            } else {
                mgr.save_share_relay_config(&cfg)
                    .await
                    .map_err(PresenterError::storage)?;
                Ok((
                    ShareRelaySettingsDto::from_core(&cfg),
                    s.sr_saved_ok.to_string(),
                ))
            }
        })
        .await
        .map_err(PresenterError::internal)?
    }
}
