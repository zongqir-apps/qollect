use std::sync::Arc;

pub use qollect_core::chat_context_capture::*;
use qollect_core::core::clipboard_manager::ClipboardManager;

#[tauri::command]
pub async fn probe_and_send_chat_context(
    manager: tauri::State<'_, Arc<ClipboardManager>>,
    state: tauri::State<'_, Arc<ChatContextCaptureState>>,
    delay_ms: Option<u64>,
) -> Result<ChatContextProbeResult, String> {
    qollect_core::chat_context_capture::probe_chat_context(&manager, &state, delay_ms).await
}
