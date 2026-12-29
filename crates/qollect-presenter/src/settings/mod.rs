//! Pure UI-facing Settings DTOs and `SettingsPresenter` controller.
//! Centralizes config validation, secret masking, multi-provider credential isolation,
//! Collector/AI/OCR testing, DB maintenance, and updater orchestration inside `qollect-presenter`.

mod dto;
mod service;

pub use dto::*;
pub use service::SettingsPresenter;

#[cfg(test)]
mod tests;
