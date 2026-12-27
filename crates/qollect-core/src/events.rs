use parking_lot::Mutex;
use std::sync::Arc;

use crate::core::chunk_protocol::{ChunkCompletePayload, ChunkProgressPayload, ChunkTimeoutPayload};

/// Framework-agnostic core domain events emitted to whichever UI shell (GPUI, Tauri, or headless test)
/// is currently attached.
#[derive(Debug, Clone)]
pub enum CoreEvent {
    ClipboardChanged,
    ChunkProgress(ChunkProgressPayload),
    ChunkComplete(ChunkCompletePayload),
    ChunkTimeout(ChunkTimeoutPayload),
}

pub trait CoreEventSink: Send + Sync + 'static {
    fn emit(&self, event: CoreEvent);
}

#[derive(Debug, Default, Clone, Copy)]
pub struct NoopEventSink;

impl CoreEventSink for NoopEventSink {
    fn emit(&self, _event: CoreEvent) {}
}

/// Thread-safe event recorder for headless unit and integration tests.
#[derive(Debug, Default)]
pub struct RecordingEventSink {
    events: Mutex<Vec<CoreEvent>>,
}

impl RecordingEventSink {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn take_all(&self) -> Vec<CoreEvent> {
        std::mem::take(&mut *self.events.lock())
    }

    pub fn len(&self) -> usize {
        self.events.lock().len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.lock().is_empty()
    }
}

impl CoreEventSink for RecordingEventSink {
    fn emit(&self, event: CoreEvent) {
        self.events.lock().push(event);
    }
}

pub type SharedEventSink = Arc<dyn CoreEventSink>;

pub fn noop_event_sink() -> SharedEventSink {
    Arc::new(NoopEventSink)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recording_sink_captures_emitted_core_events() {
        let sink = RecordingEventSink::new();
        let dyn_sink: SharedEventSink = sink.clone();
        dyn_sink.emit(CoreEvent::ClipboardChanged);
        assert_eq!(sink.len(), 1);
        let captured = sink.take_all();
        assert!(matches!(captured.as_slice(), [CoreEvent::ClipboardChanged]));
        assert!(sink.is_empty());
    }
}
