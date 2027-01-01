mod formats;
mod window_meta;

use crate::core::models::{ClipboardContent, WindowMetadata};
use crate::platform::clipboard_trait::*;
use async_trait::async_trait;
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::sync::LazyLock;
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Event-driven WM_CLIPBOARDUPDATE wakeup channel (bounded & non-blocking in WndProc).
static CLIPBOARD_EVENT_TX: LazyLock<Mutex<Option<mpsc::SyncSender<()>>>> =
    LazyLock::new(|| Mutex::new(None));
/// Win32 thread ID hosting the hidden clipboard listener window (for clean WM_QUIT shutdown).
static LISTENER_THREAD_ID: AtomicU32 = AtomicU32::new(0);
/// Shutdown signal so the clipboard listener worker thread exits promptly on app exit.
static LISTENER_STOPPED: AtomicBool = AtomicBool::new(false);
/// Low-frequency fallback check solely for rare remote-desktop clipboard-chain edge cases.
const CLIPBOARD_FALLBACK_POLL_MS: u64 = 3000;
const CLIPBOARD_READ_RETRIES: usize = 8;
pub(super) const CLIPBOARD_WRITE_RETRIES: usize = 8;
const CLIPBOARD_READ_RETRY_DELAY_MS: u64 = 25;
const INTERNAL_SEQUENCE_CAPTURE_RETRIES: usize = 20;
const INTERNAL_SEQUENCE_CAPTURE_DELAY_MS: u64 = 5;

pub fn stop_windows_clipboard_listener() {
    LISTENER_STOPPED.store(true, Ordering::SeqCst);
    *CLIPBOARD_EVENT_TX.lock() = None;
    let tid = LISTENER_THREAD_ID.swap(0, Ordering::SeqCst);
    if tid != 0 {
        unsafe {
            let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

unsafe extern "system" fn clipboard_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CLIPBOARDUPDATE {
        if let Some(tx) = CLIPBOARD_EVENT_TX.try_lock().and_then(|g| g.clone()) {
            let _ = tx.try_send(());
        }
        return LRESULT(0);
    }
    if msg == WM_POWERBROADCAST {
        let power_event = wparam.0 as u32;
        if power_event == PBT_APMRESUMEAUTOMATIC || power_event == PBT_APMRESUMESUSPEND {
            // Re-register clipboard format listener after sleep/hibernate/resume so Windows
            // resumes delivering WM_CLIPBOARDUPDATE reliably after overnight suspension.
            let _ = RemoveClipboardFormatListener(hwnd);
            let _ = AddClipboardFormatListener(hwnd);
            if let Some(tx) = CLIPBOARD_EVENT_TX.try_lock().and_then(|g| g.clone()) {
                let _ = tx.try_send(());
            }
            crate::crash_log::log_runtime(
                "INFO",
                "clipboard",
                "re-registered clipboard listener after power resume",
            );
        }
        return LRESULT(1);
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

// Wrapper to make HWND Send
#[derive(Clone, Copy)]
struct SendHwnd(HWND);
unsafe impl Send for SendHwnd {}
unsafe impl Sync for SendHwnd {}

impl SendHwnd {
    #[inline]
    fn as_hwnd(self) -> HWND {
        self.0
    }
}

/// RAII guard guaranteeing every successful `OpenClipboard` is paired with `CloseClipboard`,
/// eliminating system-wide clipboard deadlocks on any early error return.
pub(super) struct ClipboardGuard;

impl ClipboardGuard {
    pub(super) unsafe fn open(hwnd: Option<HWND>) -> Result<Self, ClipboardError> {
        let result = match hwnd {
            Some(h) => OpenClipboard(Some(h)),
            None => OpenClipboard(None),
        };
        result.map_err(|e| {
            ClipboardError::AccessError(format!("Failed to open clipboard: {}", e))
        })?;
        Ok(Self)
    }

    pub(super) unsafe fn open_with_retry(
        hwnd: Option<HWND>,
        attempts: usize,
    ) -> Result<Self, ClipboardError> {
        let mut last_err = ClipboardError::AccessError("Failed to open clipboard".to_string());
        for attempt in 0..attempts.max(1) {
            match Self::open(hwnd) {
                Ok(guard) => return Ok(guard),
                Err(err) => {
                    last_err = err;
                    if attempt + 1 < attempts {
                        std::thread::sleep(std::time::Duration::from_millis(
                            (10 * (attempt as u64 + 1)).min(40),
                        ));
                    }
                }
            }
        }
        Err(last_err)
    }
}

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

pub struct WindowsClipboard {
    hwnd: SendHwnd,
    last_sequence: Arc<Mutex<u32>>,
    skip_sequence: Arc<AtomicU32>,
    write_mutex: Arc<tokio::sync::Mutex<()>>,
}

unsafe impl Send for WindowsClipboard {}
unsafe impl Sync for WindowsClipboard {}

impl WindowsClipboard {
    pub fn new() -> Result<Self, ClipboardError> {
        let (tx, rx) = mpsc::channel();

        // Create a hidden top-level WS_OVERLAPPED tool window (NOT HWND_MESSAGE) so Windows
        // delivers both WM_CLIPBOARDUPDATE and broadcast WM_POWERBROADCAST sleep/wake events.
        std::thread::spawn(move || {
            unsafe {
                use windows::Win32::System::Threading::GetCurrentThreadId;
                let tid = GetCurrentThreadId();
                LISTENER_THREAD_ID.store(tid, Ordering::SeqCst);

                let class_name = w!("QollectClipboardListenerClass");
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(clipboard_wnd_proc),
                    lpszClassName: class_name,
                    ..Default::default()
                };
                let _ = RegisterClassW(&wc);

                let hwnd = CreateWindowExW(
                    WS_EX_TOOLWINDOW,
                    class_name,
                    w!("Qollect Clipboard Listener"),
                    WS_OVERLAPPED,
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    None,
                    None,
                );

                if let Ok(hwnd) = hwnd {
                    if !hwnd.is_invalid() {
                        // Send as usize to make it Send-safe
                        let _ = tx.send(Ok(hwnd.0 as usize));

                        // Keep thread alive with message loop (> 0 exits cleanly on WM_QUIT or error)
                        let mut msg = MSG::default();
                        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                            let _ = TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                        let _ = RemoveClipboardFormatListener(hwnd);
                        let _ = DestroyWindow(hwnd);
                    } else {
                        let _ = tx.send(Err("Invalid window handle".to_string()));
                    }
                } else {
                    let _ = tx.send(Err("Failed to create window".to_string()));
                }
                let _ = LISTENER_THREAD_ID.compare_exchange(
                    tid,
                    0,
                    Ordering::SeqCst,
                    Ordering::SeqCst,
                );
            }
        });

        let hwnd_ptr = rx
            .recv()
            .map_err(|e| {
                ClipboardError::PlatformError(format!("Failed to receive window handle: {}", e))
            })?
            .map_err(|e| ClipboardError::PlatformError(e))?;

        let hwnd = HWND(hwnd_ptr as *mut _);

        Ok(Self {
            hwnd: SendHwnd(hwnd),
            last_sequence: Arc::new(Mutex::new(0)),
            skip_sequence: Arc::new(AtomicU32::new(0)),
            write_mutex: Arc::new(tokio::sync::Mutex::new(())),
        })
    }

    fn get_clipboard_content_with_retry(
        max_retries: usize,
        base_retry_delay_ms: u64,
    ) -> Result<ClipboardContent, ClipboardError> {
        let retries = max_retries.max(1);
        let mut last_error: Option<ClipboardError> = None;

        for attempt in 0..retries {
            match Self::get_clipboard_content_sync() {
                Ok(content) => return Ok(content),
                Err(error) => {
                    last_error = Some(error);
                    if attempt + 1 < retries {
                        // Gentle linear backoff: e.g. 25, 35, 45, 55, 65...
                        let delay = base_retry_delay_ms + (attempt as u64 * 10);
                        std::thread::sleep(std::time::Duration::from_millis(delay));
                    }
                }
            }
        }

        Err(last_error.unwrap_or_else(|| {
            ClipboardError::AccessError("Failed to read clipboard content".to_string())
        }))
    }

    fn mark_internal_sequence_for_skip_sync(
        last_sequence: &Mutex<u32>,
        skip_sequence: &AtomicU32,
        sequence_before: u32,
    ) {
        let mut observed_sequence = 0u32;
        for _ in 0..INTERNAL_SEQUENCE_CAPTURE_RETRIES {
            let current = unsafe { GetClipboardSequenceNumber() };
            if current != 0 && current != sequence_before {
                observed_sequence = current;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(
                INTERNAL_SEQUENCE_CAPTURE_DELAY_MS,
            ));
        }

        if observed_sequence != 0 {
            *last_sequence.lock() = observed_sequence;
            skip_sequence.store(observed_sequence, Ordering::SeqCst);
            println!(
                "Marked internal clipboard sequence for skip: {}",
                observed_sequence
            );
        } else {
            skip_sequence.store(0, Ordering::SeqCst);
        }
    }
}

#[async_trait]
impl PlatformClipboard for WindowsClipboard {
    fn register_listener(&self, callback: ClipboardCallback) -> Result<(), ClipboardError> {
        LISTENER_STOPPED.store(false, Ordering::SeqCst);
        let (event_tx, event_rx) = mpsc::sync_channel::<()>(4);
        *CLIPBOARD_EVENT_TX.lock() = Some(event_tx);

        unsafe {
            AddClipboardFormatListener(self.hwnd.0).map_err(|e| {
                ClipboardError::PlatformError(format!(
                    "Failed to register clipboard listener: {}",
                    e
                ))
            })?;
            *self.last_sequence.lock() = GetClipboardSequenceNumber();
        }

        println!("[Clipboard] event-driven WM_CLIPBOARDUPDATE listener registered");

        let last_sequence = self.last_sequence.clone();
        let skip_sequence = self.skip_sequence.clone();

        // Event-driven clipboard worker woken immediately by WM_CLIPBOARDUPDATE,
        // with a low-frequency 3s fallback check for remote-desktop resilience.
        // Reuses the host's shared async runtime instead of spawning a redundant Tokio runtime.
        std::thread::spawn(move || {
            println!("Clipboard event listener started...");
            loop {
                if LISTENER_STOPPED.load(Ordering::SeqCst) {
                    break;
                }
                match event_rx.recv_timeout(std::time::Duration::from_millis(
                    CLIPBOARD_FALLBACK_POLL_MS,
                )) {
                    Ok(()) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
                if LISTENER_STOPPED.load(Ordering::SeqCst) {
                    break;
                }
                // Coalesce burst notifications into a single read pass
                while event_rx.try_recv().is_ok() {}

                unsafe {
                    let sequence = GetClipboardSequenceNumber();
                    let mut last = last_sequence.lock();

                    if *last == 0 {
                        *last = sequence;
                        continue;
                    }

                    if sequence == *last {
                        continue;
                    }

                    let pending_skip_sequence = skip_sequence.load(Ordering::SeqCst);
                    if pending_skip_sequence == u32::MAX {
                        // Internal write still in flight; advance sequence without clearing sentinel.
                        *last = sequence;
                        continue;
                    }
                    if pending_skip_sequence != 0 {
                        if sequence == pending_skip_sequence {
                            *last = sequence;
                            let _ = skip_sequence.compare_exchange(
                                pending_skip_sequence,
                                0,
                                Ordering::SeqCst,
                                Ordering::SeqCst,
                            );
                            println!(
                                "Skipping self-triggered clipboard change (sequence: {})",
                                sequence
                            );
                            continue;
                        } else {
                            let _ = skip_sequence.compare_exchange(
                                pending_skip_sequence,
                                0,
                                Ordering::SeqCst,
                                Ordering::SeqCst,
                            );
                        }
                    }
                    drop(last);

                    println!("Clipboard change detected (sequence: {})", sequence);

                    let advance_last_sequence = |seq: u32| {
                        let mut last = last_sequence.lock();
                        // Monotonic wrapping advance so a slow read retry never rolls back
                        // `last_sequence` behind a newer `set_content()` write.
                        if seq.wrapping_sub(*last) < 0x8000_0000 {
                            *last = seq;
                        }
                    };

                    // Synchronously honor password-manager ignore formats BEFORE reading
                    // clipboard content to eliminate the async TOCTOU window.
                    if should_ignore_sensitive_clipboard()
                        && Self::is_sensitive_ignore_format_present()
                    {
                        advance_last_sequence(sequence);
                        println!(
                            "[Clipboard] Skip capture synchronously: sensitive format present (sequence: {})",
                            sequence
                        );
                        continue;
                    }

                    // Capture window info immediately in polling thread.
                    let mut metadata = Self::get_active_window_info_static();

                    match Self::get_clipboard_content_with_retry(
                        CLIPBOARD_READ_RETRIES,
                        CLIPBOARD_READ_RETRY_DELAY_MS,
                    ) {
                        Ok(content) => {
                            if metadata.source_url.is_none() {
                                metadata.source_url = content
                                    .rich_payload()
                                    .and_then(|r| r.html.as_deref())
                                    .and_then(crate::platform::parse_cf_html_source_url)
                                    .or_else(Self::get_cf_html_source_url);
                            }
                            advance_last_sequence(sequence);

                            // Spawn async callback on shared Tokio runtime so listener thread is not blocked
                            let fut = callback(content, metadata);
                            crate::async_rt::spawn(async move {
                                if let Err(e) = fut.await {
                                    eprintln!("Callback error: {:?}", e);
                                    crate::crash_log::log_runtime(
                                        "ERROR",
                                        "clipboard",
                                        &format!("clipboard callback failed: {:?}", e),
                                    );
                                }
                            });
                        }
                        Err(ClipboardError::UnsupportedType) => {
                            advance_last_sequence(sequence);
                            println!(
                                "Ignoring unsupported clipboard content (sequence: {})",
                                sequence
                            );
                        }
                        Err(error) => {
                            advance_last_sequence(sequence);
                            eprintln!(
                                "Failed to get clipboard content (sequence={}): {}",
                                sequence, error
                            );
                            crate::crash_log::log_runtime(
                                "WARN",
                                "clipboard",
                                &format!("read failed (sequence={}): {}", sequence, error),
                            );
                        }
                    }
                }
            }
        });

        Ok(())
    }

    async fn get_content(&self) -> Result<ClipboardContent, ClipboardError> {
        tokio::task::spawn_blocking(Self::get_clipboard_content_sync)
            .await
            .map_err(|e| ClipboardError::PlatformError(format!("Clipboard read task failed: {}", e)))?
    }

    async fn set_content(&self, content: ClipboardContent) -> Result<(), ClipboardError> {
        // Serialize concurrent clipboard writes so skip_sequence sentinel cannot interleave.
        let _write_guard = self.write_mutex.lock().await;
        let last_sequence = self.last_sequence.clone();
        let skip_sequence = self.skip_sequence.clone();
        let owner_hwnd = self.hwnd;

        tokio::task::spawn_blocking(move || -> Result<(), ClipboardError> {
            struct SkipSequenceResetGuard {
                skip_sequence: Arc<AtomicU32>,
                disarmed: bool,
            }
            impl Drop for SkipSequenceResetGuard {
                fn drop(&mut self) {
                    if !self.disarmed {
                        self.skip_sequence.store(0, Ordering::SeqCst);
                    }
                }
            }

            // Pre-decode images and filter file lists BEFORE setting `skip_sequence = u32::MAX`
            // so slow PNG decoding (50-300ms) never suppresses concurrent external copies.
            enum PreparedWrite {
                PlainText(String),
                RichText {
                    plain: String,
                    html: Option<Vec<u8>>,
                    rtf: Option<Vec<u8>>,
                },
                Image {
                    png_bytes: Vec<u8>,
                    width: u32,
                    height: u32,
                    rgba: Vec<u8>,
                },
                Files(Vec<String>),
            }

            let prepared = match content {
                ClipboardContent::Text(plain) => PreparedWrite::PlainText(plain),
                ClipboardContent::RichText { plain, rich } => PreparedWrite::RichText {
                    plain,
                    html: rich.html,
                    rtf: rich.rtf,
                },
                ClipboardContent::Image(data) => {
                    let img = image::load_from_memory(&data)
                        .map_err(|e| ClipboardError::PlatformError(e.to_string()))?;
                    let rgba_img = img.to_rgba8();
                    let (width, height) = rgba_img.dimensions();
                    PreparedWrite::Image {
                        png_bytes: data,
                        width,
                        height,
                        rgba: rgba_img.into_raw(),
                    }
                }
                ClipboardContent::File(paths_str) => {
                    let paths: Vec<String> = paths_str
                        .lines()
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && !s.contains('\0'))
                        .map(|s| s.to_string())
                        .collect();
                    if paths.is_empty() {
                        return Err(ClipboardError::UnsupportedType);
                    }
                    PreparedWrite::Files(paths)
                }
            };

            let sequence_before = unsafe { GetClipboardSequenceNumber() };
            // Mark "pending internal write" first; RAII guard guarantees cleanup on error/panic.
            skip_sequence.store(u32::MAX, Ordering::SeqCst);
            let mut reset_guard = SkipSequenceResetGuard {
                skip_sequence: skip_sequence.clone(),
                disarmed: false,
            };

            match prepared {
                PreparedWrite::PlainText(plain) => {
                    Self::set_unicode_text(Some(owner_hwnd.as_hwnd()), &plain)?;
                }
                PreparedWrite::RichText { plain, html, rtf } => {
                    Self::set_rich_text(
                        Some(owner_hwnd.as_hwnd()),
                        &plain,
                        html.as_deref(),
                        rtf.as_deref(),
                    )?;
                }
                PreparedWrite::Image {
                    png_bytes,
                    width,
                    height,
                    rgba,
                } => {
                    Self::set_clipboard_image(
                        Some(owner_hwnd.as_hwnd()),
                        &png_bytes,
                        width,
                        height,
                        &rgba,
                    )?;
                }
                PreparedWrite::Files(paths) => {
                    Self::set_file_paths(Some(owner_hwnd.as_hwnd()), &paths)?;
                }
            }

            Self::mark_internal_sequence_for_skip_sync(
                &last_sequence,
                &skip_sequence,
                sequence_before,
            );
            reset_guard.disarmed = true;
            Ok(())
        })
        .await
        .map_err(|e| ClipboardError::PlatformError(format!("Clipboard write task failed: {}", e)))?
    }

    fn get_active_window_info(&self) -> Result<WindowMetadata, ClipboardError> {
        Ok(Self::get_active_window_info_static())
    }

    async fn clear(&self) -> Result<(), ClipboardError> {
        let _write_guard = self.write_mutex.lock().await;
        let last_sequence = self.last_sequence.clone();
        let skip_sequence = self.skip_sequence.clone();
        let hwnd = self.hwnd;

        tokio::task::spawn_blocking(move || -> Result<(), ClipboardError> {
            struct SkipSequenceResetGuard {
                skip_sequence: Arc<AtomicU32>,
                disarmed: bool,
            }
            impl Drop for SkipSequenceResetGuard {
                fn drop(&mut self) {
                    if !self.disarmed {
                        self.skip_sequence.store(0, Ordering::SeqCst);
                    }
                }
            }

            let sequence_before = unsafe { GetClipboardSequenceNumber() };
            skip_sequence.store(u32::MAX, Ordering::SeqCst);
            let mut reset_guard = SkipSequenceResetGuard {
                skip_sequence: skip_sequence.clone(),
                disarmed: false,
            };

            unsafe {
                let _clip_guard =
                    ClipboardGuard::open_with_retry(Some(hwnd.as_hwnd()), CLIPBOARD_WRITE_RETRIES)?;
                EmptyClipboard().map_err(|e| {
                    ClipboardError::AccessError(format!("Failed to empty clipboard: {}", e))
                })?;
            }

            Self::mark_internal_sequence_for_skip_sync(
                &last_sequence,
                &skip_sequence,
                sequence_before,
            );
            reset_guard.disarmed = true;
            Ok(())
        })
        .await
        .map_err(|e| ClipboardError::PlatformError(format!("Clipboard clear task failed: {}", e)))?
    }

    fn is_sensitive_content(&self) -> bool {
        Self::is_sensitive_ignore_format_present()
    }
}
