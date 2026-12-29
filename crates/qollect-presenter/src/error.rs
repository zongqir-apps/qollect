use std::fmt;

use crate::i18n::Locale;
use crate::i18n::errors::{ErrorMessageKey, format_error};

pub type PresenterResult<T> = Result<T, PresenterError>;

/// Strongly-typed backend error for `qollect-presenter`.
/// Keeps error semantics decoupled from hardcoded UI display strings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PresenterError {
    NotFound {
        item_id: String,
    },
    Validation {
        key: ErrorMessageKey,
        detail: Option<String>,
    },
    Storage {
        detail: String,
    },
    Network {
        detail: String,
    },
    Clipboard {
        detail: String,
    },
    Cancelled,
    PermissionDenied {
        detail: String,
    },
    Internal {
        detail: String,
    },
}

impl PresenterError {
    pub fn storage(detail: impl fmt::Display) -> Self {
        Self::Storage {
            detail: detail.to_string(),
        }
    }

    pub fn network(detail: impl fmt::Display) -> Self {
        Self::Network {
            detail: detail.to_string(),
        }
    }

    pub fn clipboard(detail: impl fmt::Display) -> Self {
        Self::Clipboard {
            detail: detail.to_string(),
        }
    }

    pub fn internal(detail: impl fmt::Display) -> Self {
        Self::Internal {
            detail: detail.to_string(),
        }
    }

    pub fn validation(key: ErrorMessageKey, detail: Option<String>) -> Self {
        Self::Validation { key, detail }
    }

    pub fn validation_detail(key: ErrorMessageKey, detail: impl fmt::Display) -> Self {
        Self::Validation {
            key,
            detail: Some(detail.to_string()),
        }
    }

    pub fn is_share_relay_not_configured(&self) -> bool {
        matches!(
            self,
            Self::Validation {
                key: ErrorMessageKey::ShareRelayNotConfigured,
                ..
            }
        )
    }

    pub fn localized(&self, locale: Locale) -> String {
        match self {
            Self::NotFound { item_id } => {
                format_error(locale, ErrorMessageKey::ItemNotFound, Some(item_id))
            }
            Self::Validation { key, detail } => format_error(locale, *key, detail.as_deref()),
            Self::Storage { detail } => {
                format_error(locale, ErrorMessageKey::Storage, Some(detail))
            }
            Self::Network { detail } => {
                format_error(locale, ErrorMessageKey::Network, Some(detail))
            }
            Self::Clipboard { detail } => {
                format_error(locale, ErrorMessageKey::Clipboard, Some(detail))
            }
            Self::Cancelled => format_error(locale, ErrorMessageKey::Cancelled, None),
            Self::PermissionDenied { detail } => {
                format_error(locale, ErrorMessageKey::PermissionDenied, Some(detail))
            }
            Self::Internal { detail } => {
                format_error(locale, ErrorMessageKey::Internal, Some(detail))
            }
        }
    }
}

impl fmt::Display for PresenterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.localized(Locale::EnUs))
    }
}

impl std::error::Error for PresenterError {}

impl From<PresenterError> for String {
    fn from(err: PresenterError) -> Self {
        err.localized(Locale::ZhCn)
    }
}
