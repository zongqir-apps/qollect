//! Self-hosted E2EE 10-minute share relay configuration.
//! Defaults to disabled with an empty endpoint and empty token so open-source builds
//! never send user payloads to a hardcoded personal domain.

use serde::{Deserialize, Serialize};

pub const MASKED_SHARE_TOKEN: &str = "********";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ShareRelayConfig {
    pub enabled: bool,
    pub endpoint: String,
    pub upload_token: String,
}

impl ShareRelayConfig {
    pub fn trimmed_endpoint(&self) -> &str {
        self.endpoint.trim().trim_end_matches('/')
    }

    pub fn trimmed_token(&self) -> Option<&str> {
        let t = self.upload_token.trim();
        (!t.is_empty()).then_some(t)
    }

    pub fn is_configured(&self) -> bool {
        self.enabled && !self.trimmed_endpoint().is_empty()
    }

    /// Mask the stored Bearer token before crossing into UI layers.
    pub fn masked_for_client(&self) -> Self {
        Self {
            enabled: self.enabled,
            endpoint: self.endpoint.clone(),
            upload_token: if self.upload_token.trim().is_empty() {
                String::new()
            } else {
                MASKED_SHARE_TOKEN.to_string()
            },
        }
    }

    pub fn resolve_token_with_stored(&mut self, stored_token: &str) {
        let incoming = self.upload_token.trim();
        if incoming.is_empty() || incoming == MASKED_SHARE_TOKEN {
            self.upload_token = stored_token.trim().to_string();
        } else {
            self.upload_token = incoming.to_string();
        }
    }
}
