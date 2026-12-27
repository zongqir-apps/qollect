pub use qollect_core::{
    ai, async_rt, collector, config, copy_on_select, core, email, events, http_client, locale,
    mcp, ocr, repository, share, startup_metrics,
};

pub mod app_bootstrap;
pub mod chat_context_capture;
pub mod commands;
pub mod crash_log;
pub mod platform;
pub mod shortcuts;
pub mod tauri_event_sink;
pub mod tray;
pub mod window_lifecycle;

pub use app_bootstrap::run;

#[cfg(test)]
mod tests;
