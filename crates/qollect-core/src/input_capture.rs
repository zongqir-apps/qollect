//! Headless Windows UI Automation focused-input capture ("补录未进入剪贴板的输入").
//! Extracted from `src-tauri` into `qollect-core` so any native shell (`qollect-gpui`, etc.)
//! runs the exact same fail-closed password-guarded input recorder with zero Tauri coupling.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::core::clipboard_manager::ClipboardManager;
use crate::core::models::WindowMetadata;

const MAX_CAPTURE_CHARS: i32 = 10_000;
const CAPTURE_POLL_INTERVAL: Duration = Duration::from_millis(750);
const CAPTURE_SETTLE_DELAY: Duration = Duration::from_millis(900);

pub struct InputCaptureState {
    enabled: AtomicBool,
}

impl InputCaptureState {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled: AtomicBool::new(enabled),
        }
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }
}

#[derive(Debug, Clone)]
struct FocusedTextSnapshot {
    element_id: String,
    text: String,
}

#[derive(Clone)]
struct PendingCapture {
    element_id: String,
    text: String,
    metadata: WindowMetadata,
    changed_at: Instant,
    dirty: bool,
    saved_item_id: Option<String>,
}

#[cfg(target_os = "windows")]
struct UiaComGuard {
    should_uninit: bool,
}

#[cfg(target_os = "windows")]
impl UiaComGuard {
    fn init_multithreaded() -> Result<Self, String> {
        use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr.is_ok() {
            Ok(Self {
                should_uninit: true,
            })
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self {
                should_uninit: false,
            })
        } else {
            Err(format!("CoInitializeEx failed: {hr:?}"))
        }
    }
}

#[cfg(target_os = "windows")]
impl Drop for UiaComGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe {
                windows::Win32::System::Com::CoUninitialize();
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn read_focused_text_snapshot_sync() -> Result<Option<FocusedTextSnapshot>, String> {
    use uiautomation::patterns::{UITextPattern, UIValuePattern};
    use uiautomation::UIAutomation;

    let _com_guard = UiaComGuard::init_multithreaded()?;

    let automation =
        UIAutomation::new_direct().map_err(|e| format!("UIAutomation::new_direct failed: {e}"))?;
    let Ok(element) = automation.get_focused_element() else {
        return Ok(None);
    };
    // Fail closed when UIA cannot confirm whether the control is a password field.
    if element.is_password().unwrap_or(true) {
        return Ok(None);
    }

    let Ok(text) = element
        .get_pattern::<UIValuePattern>()
        .and_then(|pattern| pattern.get_value())
        .or_else(|_| {
            element
                .get_pattern::<UITextPattern>()
                .and_then(|pattern| pattern.get_document_range())
                .and_then(|range| range.get_text(MAX_CAPTURE_CHARS + 1))
        })
    else {
        return Ok(None);
    };
    let text: String = text.chars().take(MAX_CAPTURE_CHARS as usize).collect();

    if crate::core::content_policy::is_sensitive_credential_candidate(&text) {
        return Ok(None);
    }

    let Ok(runtime_id) = element.get_runtime_id() else {
        return Ok(None);
    };
    Ok(Some(FocusedTextSnapshot {
        element_id: runtime_id
            .iter()
            .map(i32::to_string)
            .collect::<Vec<_>>()
            .join("."),
        text,
    }))
}

#[cfg(not(target_os = "windows"))]
fn read_focused_text_snapshot_sync() -> Result<Option<FocusedTextSnapshot>, String> {
    Ok(None)
}

async fn flush_pending_capture(
    manager: &ClipboardManager,
    pending: &mut PendingCapture,
    store_breaker: &crate::core::circuit_breaker::CircuitBreaker,
) {
    if !pending.dirty || pending.text.trim().is_empty() || !store_breaker.allow_attempt() {
        return;
    }

    let text = pending.text.clone();
    let result = match &pending.saved_item_id {
        Some(item_id) => manager
            .update_input_snapshot(item_id, text.clone(), pending.metadata.clone())
            .await
            .map(|_| item_id.clone()),
        _ => {
            manager
                .record_input_snapshot(text.clone(), pending.metadata.clone())
                .await
        }
    };

    match result {
        Ok(item_id) => {
            if !item_id.is_empty() {
                store_breaker.record_success();
                pending.saved_item_id = Some(item_id);
            } else {
                store_breaker.cancel_probe();
            }
            pending.dirty = false;
        }
        Err(error) => {
            eprintln!("[Input Capture] failed to store focused text: {error}");
            store_breaker.record_failure(&error.to_string());
        }
    }
}

/// Starts the lightweight focused-input monitor once for the application lifetime.
/// Idles without invoking UI Automation while disabled.
pub fn start_input_capture_monitor(manager: Arc<ClipboardManager>, state: Arc<InputCaptureState>) {
    crate::async_rt::spawn(async move {
        let uia_breaker =
            crate::core::circuit_breaker::CircuitBreaker::new("input_capture_uia", 8, 30, 600);
        let store_breaker =
            crate::core::circuit_breaker::CircuitBreaker::new("input_capture_store", 5, 30, 300);
        let mut pending: Option<PendingCapture> = None;

        loop {
            tokio::time::sleep(CAPTURE_POLL_INTERVAL).await;

            if manager.is_shutting_down() {
                break;
            }

            if !state.is_enabled() || manager.is_capture_suppressed() {
                pending = None;
                uia_breaker.reset();
                store_breaker.reset();
                continue;
            }

            if !uia_breaker.allow_attempt() {
                continue;
            }

            let snapshot =
                match tokio::task::spawn_blocking(read_focused_text_snapshot_sync).await {
                    Ok(Ok(snap)) => {
                        uia_breaker.record_success();
                        snap
                    }
                    Ok(Err(err)) => {
                        uia_breaker.record_failure(&err);
                        continue;
                    }
                    Err(join_err) => {
                        uia_breaker
                            .record_failure(&format!("UIA worker join error: {join_err}"));
                        continue;
                    }
                };
            let now = Instant::now();

            let Some(snapshot) = snapshot else {
                if let Some(mut previous) = pending.take() {
                    flush_pending_capture(&manager, &mut previous, &store_breaker).await;
                }
                continue;
            };

            let metadata = match manager.get_active_window_info() {
                Ok(metadata) if !metadata.is_self => metadata,
                _ => {
                    if let Some(mut previous) = pending.take() {
                        flush_pending_capture(&manager, &mut previous, &store_breaker).await;
                    }
                    continue;
                }
            };

            match pending.as_mut() {
                Some(previous) if previous.element_id == snapshot.element_id => {
                    if previous.text != snapshot.text {
                        if snapshot.text.trim().is_empty() {
                            flush_pending_capture(&manager, previous, &store_breaker).await;
                            previous.saved_item_id = None;
                        }
                        previous.text = snapshot.text;
                        previous.metadata = metadata;
                        previous.changed_at = now;
                        previous.dirty = !previous.text.trim().is_empty();
                    } else if previous.dirty
                        && now.duration_since(previous.changed_at) >= CAPTURE_SETTLE_DELAY
                    {
                        flush_pending_capture(&manager, previous, &store_breaker).await;
                    }
                }
                _ => {
                    if let Some(mut previous) = pending.take() {
                        flush_pending_capture(&manager, &mut previous, &store_breaker).await;
                    }
                    pending = Some(PendingCapture {
                        element_id: snapshot.element_id,
                        text: snapshot.text,
                        metadata,
                        changed_at: now,
                        dirty: false,
                        saved_item_id: None,
                    });
                }
            }
        }
    });
}
