use qollect_core::events::{CoreEvent, CoreEventSink};
use tauri::{AppHandle, Emitter};

/// Tauri shell implementation of `CoreEventSink`, translating headless domain notifications
/// into Tauri WebView IPC events.
pub struct TauriEventSink(pub AppHandle);

impl CoreEventSink for TauriEventSink {
    fn emit(&self, event: CoreEvent) {
        match event {
            CoreEvent::ClipboardChanged => {
                let _ = self.0.emit("clipboard-changed", ());
            }
            CoreEvent::ChunkProgress(payload) => {
                let _ = self.0.emit("clipboard-chunk-progress", payload);
            }
            CoreEvent::ChunkComplete(payload) => {
                let _ = self.0.emit("clipboard-chunk-complete", payload);
            }
            CoreEvent::ChunkTimeout(payload) => {
                let _ = self.0.emit("clipboard-chunk-timeout", payload);
            }
        }
    }
}
