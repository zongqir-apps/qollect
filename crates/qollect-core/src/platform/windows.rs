#[cfg(target_os = "windows")]
pub mod windows {
    use crate::core::models::{ClipboardContent, WindowMetadata};
    use crate::platform::clipboard_trait::*;
    use async_trait::async_trait;
    use parking_lot::Mutex;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::mpsc;
    use std::sync::Arc;
    use std::sync::LazyLock;
    use windows::core::w;
    use windows::Win32::Foundation::*;
    use windows::Win32::System::DataExchange::*;
    use windows::Win32::UI::WindowsAndMessaging::*;

    /// 友好应用名缓存：key = exe 路径, value = 友好名称
    static APP_NAME_CACHE: LazyLock<Mutex<HashMap<String, String>>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));
    /// Event-driven WM_CLIPBOARDUPDATE wakeup channel (bounded & non-blocking in WndProc).
    static CLIPBOARD_EVENT_TX: LazyLock<Mutex<Option<mpsc::SyncSender<()>>>> =
        LazyLock::new(|| Mutex::new(None));
    /// Win32 thread ID hosting the hidden clipboard listener window (for clean WM_QUIT shutdown).
    static LISTENER_THREAD_ID: AtomicU32 = AtomicU32::new(0);
    /// Shutdown signal so the clipboard listener worker thread exits promptly on app exit.
    static LISTENER_STOPPED: AtomicBool = AtomicBool::new(false);
    const MAX_APP_NAME_CACHE_ENTRIES: usize = 512;
    /// Low-frequency fallback check solely for rare remote-desktop clipboard-chain edge cases.
    const CLIPBOARD_FALLBACK_POLL_MS: u64 = 3000;
    const CLIPBOARD_READ_RETRIES: usize = 8;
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
    struct ClipboardGuard;

    impl ClipboardGuard {
        unsafe fn open(hwnd: Option<HWND>) -> Result<Self, ClipboardError> {
            let result = match hwnd {
                Some(h) => OpenClipboard(Some(h)),
                None => OpenClipboard(None),
            };
            result.map_err(|e| {
                ClipboardError::AccessError(format!("Failed to open clipboard: {}", e))
            })?;
            Ok(Self)
        }

        unsafe fn open_with_retry(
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
                                10 * (attempt as u64 + 1),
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
            // Reuses Tauri's global async runtime instead of spawning a redundant Tokio runtime.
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

                        // Capture window info immediately in polling thread
                        let metadata = Self::get_active_window_info_static();

                        match Self::get_clipboard_content_with_retry(
                            CLIPBOARD_READ_RETRIES,
                            CLIPBOARD_READ_RETRY_DELAY_MS,
                        ) {
                            Ok(content) => {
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
                        Self::set_unicode_text(&plain)?;
                    }
                    PreparedWrite::Image {
                        png_bytes,
                        width,
                        height,
                        rgba,
                    } => {
                        Self::set_clipboard_image(&png_bytes, width, height, &rgba)?;
                    }
                    PreparedWrite::Files(paths) => {
                        Self::set_file_paths(&paths)?;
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
                    let _clip_guard = ClipboardGuard::open_with_retry(Some(hwnd.as_hwnd()), 5)?;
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

    impl WindowsClipboard {
        /// Sniff if password managers (Bitwarden, 1Password, KeePassXC, Chrome/Edge Incognito)
        /// have tagged the clipboard with standard ignore formats.
        fn is_sensitive_ignore_format_present() -> bool {
            use std::ffi::OsStr;
            use std::os::windows::ffi::OsStrExt;
            use std::sync::OnceLock;
            use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

            fn cached_format(slot: &'static OnceLock<u32>, name: &str) -> u32 {
                *slot.get_or_init(|| {
                    let wide: Vec<u16> = OsStr::new(name).encode_wide().chain(Some(0)).collect();
                    unsafe { RegisterClipboardFormatW(windows::core::PCWSTR(wide.as_ptr())) }
                })
            }

            static FMT_VIEWER_IGNORE: OnceLock<u32> = OnceLock::new();
            static FMT_EXCLUDE_MONITOR: OnceLock<u32> = OnceLock::new();
            static FMT_CAN_INCLUDE_HISTORY: OnceLock<u32> = OnceLock::new();

            let viewer_ignore = cached_format(&FMT_VIEWER_IGNORE, "Clipboard Viewer Ignore");
            let exclude_monitor = cached_format(
                &FMT_EXCLUDE_MONITOR,
                "ExcludeClipboardContentFromMonitorProcessing",
            );
            let can_include_history =
                cached_format(&FMT_CAN_INCLUDE_HISTORY, "CanIncludeInClipboardHistory");

            unsafe {
                if (viewer_ignore != 0 && IsClipboardFormatAvailable(viewer_ignore).is_ok())
                    || (exclude_monitor != 0 && IsClipboardFormatAvailable(exclude_monitor).is_ok())
                {
                    return true;
                }

                // Microsoft Cloud Clipboard / modern password managers set
                // `CanIncludeInClipboardHistory` with a DWORD value of 0 to suppress capture.
                if can_include_history != 0
                    && IsClipboardFormatAvailable(can_include_history).is_ok()
                {
                    for attempt in 0..3 {
                        if let Ok(_clip_guard) = ClipboardGuard::open(None) {
                            if let Ok(handle) = GetClipboardData(can_include_history) {
                                if !handle.is_invalid() {
                                    let hglobal = HGLOBAL(handle.0);
                                    let ptr = GlobalLock(hglobal);
                                    if !ptr.is_null() {
                                        let size = GlobalSize(hglobal);
                                        let excluded = if size >= 4 {
                                            let bytes = std::slice::from_raw_parts(ptr as *const u8, 4);
                                            u32::from_le_bytes([
                                                bytes[0], bytes[1], bytes[2], bytes[3],
                                            ]) == 0
                                        } else {
                                            false
                                        };
                                        let _ = GlobalUnlock(hglobal);
                                        return excluded;
                                    }
                                }
                            }
                            return false;
                        }
                        if attempt < 2 {
                            std::thread::sleep(std::time::Duration::from_millis(5));
                        }
                    }
                }
            }

            false
        }
        fn get_clipboard_content_sync() -> Result<ClipboardContent, ClipboardError> {
            // Try to get file paths first (CF_HDROP format)
            match Self::get_file_paths() {
                Ok(files) if !files.is_empty() => {
                    return Ok(ClipboardContent::File(files.join("\n")));
                }
                Ok(_) | Err(_) => {}
            }

            // Image-First: prefer native PNG / CF_DIB over accompanying text/URL
            if Self::has_image_format_available() {
                if let Some(buffer) = Self::read_clipboard_image_native_fallback() {
                    return Ok(ClipboardContent::Image(buffer));
                }
            }

            if let Some(text) = Self::get_unicode_text() {
                return Ok(ClipboardContent::Text(text));
            }

            if let Some(buffer) = Self::read_clipboard_image_native_fallback() {
                return Ok(ClipboardContent::Image(buffer));
            }

            Err(ClipboardError::UnsupportedType)
        }

        /// Sniff if standard or custom image formats are currently available on the clipboard
        /// without acquiring exclusive lock.
        fn has_image_format_available() -> bool {
            use std::ffi::OsStr;
            use std::os::windows::ffi::OsStrExt;

            const CF_BITMAP: u32 = 2;
            const CF_DIB: u32 = 8;
            const CF_DIBV5: u32 = 17;

            unsafe {
                if IsClipboardFormatAvailable(CF_DIBV5).is_ok()
                    || IsClipboardFormatAvailable(CF_DIB).is_ok()
                    || IsClipboardFormatAvailable(CF_BITMAP).is_ok()
                {
                    return true;
                }

                for fmt_name in ["PNG", "image/png"] {
                    let wide: Vec<u16> = OsStr::new(fmt_name).encode_wide().chain(Some(0)).collect();
                    let fmt = RegisterClipboardFormatW(windows::core::PCWSTR(wide.as_ptr()));
                    if fmt != 0 && IsClipboardFormatAvailable(fmt).is_ok() {
                        return true;
                    }
                }
            }

            false
        }

        /// Native fallback to read CF_DIB (8) or registered PNG formats when arboard fails.
        /// Decodes naked DIB directly into PNG via image::codecs::bmp::BmpDecoder::new_without_file_header.
        fn read_clipboard_image_native_fallback() -> Option<Vec<u8>> {
            use std::ffi::OsStr;
            use std::os::windows::ffi::OsStrExt;
            use windows::Win32::System::Memory::*;

            const CF_DIB: u32 = 8;
            const MAX_NATIVE_IMAGE_BYTES: usize = 50 * 1024 * 1024;
            unsafe {
                let Ok(clip_guard) = ClipboardGuard::open(None) else {
                    return None;
                };

                // 1) Try custom PNG formats first (often provides pristine alpha channel)
                let mut png_bytes = None;
                for fmt_name in ["PNG", "image/png"] {
                    let wide: Vec<u16> = OsStr::new(fmt_name).encode_wide().chain(Some(0)).collect();
                    let fmt = RegisterClipboardFormatW(windows::core::PCWSTR(wide.as_ptr()));
                    if fmt != 0 {
                        if let Ok(handle) = GetClipboardData(fmt) {
                            if !handle.is_invalid() {
                                let hglobal = HGLOBAL(handle.0);
                                let size = GlobalSize(hglobal);
                                if size > 0 && size <= MAX_NATIVE_IMAGE_BYTES {
                                    let ptr = GlobalLock(hglobal);
                                    if !ptr.is_null() {
                                        png_bytes = Some(std::slice::from_raw_parts(ptr as *const u8, size).to_vec());
                                        let _ = GlobalUnlock(hglobal);
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }

                // 2) If no PNG bytes, try CF_DIB (8)
                let mut dib_bytes = None;
                if png_bytes.is_none() {
                    if let Ok(handle) = GetClipboardData(CF_DIB) {
                        if !handle.is_invalid() {
                            let hglobal = HGLOBAL(handle.0);
                            let size = GlobalSize(hglobal);
                            if size > 0 && size <= MAX_NATIVE_IMAGE_BYTES {
                                let ptr = GlobalLock(hglobal);
                                if !ptr.is_null() {
                                    dib_bytes = Some(std::slice::from_raw_parts(ptr as *const u8, size).to_vec());
                                    let _ = GlobalUnlock(hglobal);
                                }
                            }
                        }
                    }
                }

                // Release clipboard lock before running CPU-intensive image decoding.
                drop(clip_guard);

                // If PNG data was retrieved, validate and return
                if let Some(png_data) = png_bytes {
                    if image::load_from_memory(&png_data).is_ok() {
                        return Some(png_data);
                    }
                }

                // If DIB data was retrieved, decode directly without BMP file header
                if let Some(raw_data) = dib_bytes {
                    let cursor = std::io::Cursor::new(raw_data);
                    if let Ok(decoder) = image::codecs::bmp::BmpDecoder::new_without_file_header(cursor) {
                        if let Ok(dynamic_image) = image::DynamicImage::from_decoder(decoder) {
                            let rgba = dynamic_image.to_rgba8();
                            let mut buffer = Vec::new();
                            use image::codecs::png::PngEncoder;
                            let encoder = PngEncoder::new(&mut buffer);
                            if rgba.write_with_encoder(encoder).is_ok() {
                                return Some(buffer);
                            }
                        }
                    }
                }

                None
            }
        }

        fn get_unicode_text() -> Option<String> {
            use windows::Win32::System::Memory::*;

            const CF_UNICODETEXT: u32 = 13;
            unsafe {
                let _clip_guard = ClipboardGuard::open_with_retry(None, 3).ok()?;
                let handle = GetClipboardData(CF_UNICODETEXT).ok()?;
                if handle.is_invalid() {
                    return None;
                }
                let hglobal = HGLOBAL(handle.0);
                let byte_len = GlobalSize(hglobal);
                if byte_len < 2 {
                    return None;
                }
                let ptr = GlobalLock(hglobal);
                if ptr.is_null() {
                    return None;
                }
                let max_u16 = byte_len / 2;
                let slice = std::slice::from_raw_parts(ptr as *const u16, max_u16);
                let nul_pos = slice.iter().position(|&c| c == 0).unwrap_or(max_u16);
                let text = String::from_utf16_lossy(&slice[..nul_pos]);
                let _ = GlobalUnlock(hglobal);
                Some(text)
            }
        }

        fn set_unicode_text(plain: &str) -> Result<(), ClipboardError> {
            use std::ffi::OsStr;
            use std::os::windows::ffi::OsStrExt;
            use windows::Win32::System::Memory::*;

            const CF_UNICODETEXT: u32 = 13;
            let wide: Vec<u16> = OsStr::new(plain).encode_wide().chain(Some(0)).collect();
            let byte_len = wide.len() * std::mem::size_of::<u16>();

            unsafe {
                let _clip_guard = ClipboardGuard::open_with_retry(None, 5)?;
                EmptyClipboard().map_err(|e| {
                    ClipboardError::AccessError(format!("Failed to empty clipboard: {}", e))
                })?;
                let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len).map_err(|e| {
                    ClipboardError::AccessError(format!("GlobalAlloc failed: {}", e))
                })?;
                let ptr = GlobalLock(hmem);
                if ptr.is_null() {
                    let _ = GlobalFree(Some(hmem));
                    return Err(ClipboardError::AccessError("GlobalLock failed".to_string()));
                }
                std::ptr::copy_nonoverlapping(wide.as_ptr() as *const u8, ptr as *mut u8, byte_len);
                let _ = GlobalUnlock(hmem);
                let handle = HANDLE(hmem.0 as isize as *mut _);
                if let Err(e) = SetClipboardData(CF_UNICODETEXT, Some(handle)) {
                    let _ = GlobalFree(Some(hmem));
                    return Err(ClipboardError::AccessError(format!(
                        "SetClipboardData(CF_UNICODETEXT) failed: {}",
                        e
                    )));
                }
            }
            Ok(())
        }

        fn build_dib_from_rgba(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
            let row_bytes = (width as usize).checked_mul(4)?;
            let pixel_bytes = row_bytes.checked_mul(height as usize)?;
            if rgba.len() < pixel_bytes || width == 0 || height == 0 {
                return None;
            }
            let mut dib = Vec::with_capacity(40 + pixel_bytes);
            dib.extend_from_slice(&40u32.to_le_bytes()); // biSize
            dib.extend_from_slice(&(width as i32).to_le_bytes()); // biWidth
            dib.extend_from_slice(&(height as i32).to_le_bytes()); // biHeight (bottom-up)
            dib.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
            dib.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
            dib.extend_from_slice(&0u32.to_le_bytes()); // biCompression = BI_RGB
            dib.extend_from_slice(&(pixel_bytes as u32).to_le_bytes()); // biSizeImage
            dib.extend_from_slice(&0i32.to_le_bytes()); // biXPelsPerMeter
            dib.extend_from_slice(&0i32.to_le_bytes()); // biYPelsPerMeter
            dib.extend_from_slice(&0u32.to_le_bytes()); // biClrUsed
            dib.extend_from_slice(&0u32.to_le_bytes()); // biClrImportant

            for y in (0..height as usize).rev() {
                let row = &rgba[y * row_bytes..(y + 1) * row_bytes];
                for px in row.chunks_exact(4) {
                    dib.push(px[2]); // B
                    dib.push(px[1]); // G
                    dib.push(px[0]); // R
                    dib.push(px[3]); // A
                }
            }
            Some(dib)
        }

        fn set_clipboard_image(
            png_bytes: &[u8],
            width: u32,
            height: u32,
            rgba: &[u8],
        ) -> Result<(), ClipboardError> {
            use std::ffi::OsStr;
            use std::os::windows::ffi::OsStrExt;
            use windows::Win32::System::Memory::*;

            const CF_DIB: u32 = 8;
            let dib = Self::build_dib_from_rgba(width, height, rgba)
                .ok_or_else(|| ClipboardError::PlatformError("Invalid image dimensions".to_string()))?;

            let put_bytes = |fmt: u32, data: &[u8]| -> Result<(), ClipboardError> {
                unsafe {
                    let hmem = GlobalAlloc(GMEM_MOVEABLE, data.len()).map_err(|e| {
                        ClipboardError::AccessError(format!("GlobalAlloc failed: {}", e))
                    })?;
                    let ptr = GlobalLock(hmem);
                    if ptr.is_null() {
                        let _ = GlobalFree(Some(hmem));
                        return Err(ClipboardError::AccessError("GlobalLock failed".to_string()));
                    }
                    std::ptr::copy_nonoverlapping(data.as_ptr(), ptr as *mut u8, data.len());
                    let _ = GlobalUnlock(hmem);
                    let handle = HANDLE(hmem.0 as isize as *mut _);
                    if let Err(e) = SetClipboardData(fmt, Some(handle)) {
                        let _ = GlobalFree(Some(hmem));
                        return Err(ClipboardError::AccessError(format!(
                            "SetClipboardData({}) failed: {}",
                            fmt, e
                        )));
                    }
                }
                Ok(())
            };

            unsafe {
                let _clip_guard = ClipboardGuard::open_with_retry(None, 5)?;
                EmptyClipboard().map_err(|e| {
                    ClipboardError::AccessError(format!("Failed to empty clipboard: {}", e))
                })?;
                put_bytes(CF_DIB, &dib)?;
                if !png_bytes.is_empty() {
                    let png_name: Vec<u16> = OsStr::new("PNG").encode_wide().chain(Some(0)).collect();
                    let png_fmt = RegisterClipboardFormatW(windows::core::PCWSTR(png_name.as_ptr()));
                    if png_fmt != 0 {
                        let _ = put_bytes(png_fmt, png_bytes);
                    }
                }
            }
            Ok(())
        }

        fn get_file_paths() -> Result<Vec<String>, ClipboardError> {
            use std::ffi::OsString;
            use std::os::windows::ffi::OsStringExt;

            unsafe {
                let _clip_guard = ClipboardGuard::open(None)?;

                // CF_HDROP format (15)
                let Ok(hdrop) = GetClipboardData(15) else {
                    return Err(ClipboardError::UnsupportedType);
                };
                if hdrop.is_invalid() {
                    return Err(ClipboardError::UnsupportedType);
                }

                // Pass the raw CF_HDROP HGLOBAL handle directly to DragQueryFileW (which performs
                // its own GlobalLock/GlobalUnlock internally; passing a locked pointer confuses handles).
                let hdrop_handle = windows::Win32::UI::Shell::HDROP(hdrop.0);

                // Get file count
                let file_count = windows::Win32::UI::Shell::DragQueryFileW(
                    hdrop_handle,
                    0xFFFFFFFF,
                    None,
                );

                let mut files = Vec::new();
                for i in 0..file_count {
                    let needed = windows::Win32::UI::Shell::DragQueryFileW(
                        hdrop_handle,
                        i,
                        None,
                    );
                    if needed == 0 {
                        continue;
                    }
                    let mut buffer = vec![0u16; needed as usize + 1];
                    let len = windows::Win32::UI::Shell::DragQueryFileW(
                        hdrop_handle,
                        i,
                        Some(&mut buffer),
                    );

                    if len > 0 {
                        let path = OsString::from_wide(&buffer[..len as usize])
                            .to_string_lossy()
                            .to_string();
                        files.push(path);
                    }
                }

                Ok(files)
            }
        }

        fn set_file_paths(paths: &[String]) -> Result<(), ClipboardError> {
            use std::ffi::OsStr;
            use std::os::windows::ffi::OsStrExt;
            use windows::Win32::System::Memory::*;

            unsafe {
                let _clip_guard = ClipboardGuard::open_with_retry(None, 5)?;

                EmptyClipboard().map_err(|e| {
                    ClipboardError::AccessError(format!("Failed to empty clipboard: {}", e))
                })?;

                // Calculate size needed for DROPFILES structure + file paths
                let mut total_size = std::mem::size_of::<windows::Win32::UI::Shell::DROPFILES>();
                for path in paths {
                    let wide: Vec<u16> = OsStr::new(path).encode_wide().chain(Some(0)).collect();
                    total_size += wide.len() * 2;
                }
                total_size += 2; // Final null terminator

                let hmem = GlobalAlloc(GMEM_MOVEABLE, total_size).map_err(|e| {
                    ClipboardError::AccessError(format!("Failed to allocate memory: {}", e))
                })?;

                let ptr = GlobalLock(hmem);
                if ptr.is_null() {
                    let _ = GlobalFree(Some(hmem));
                    return Err(ClipboardError::AccessError(
                        "Failed to lock memory".to_string(),
                    ));
                }

                // Write DROPFILES structure
                let dropfiles = ptr as *mut windows::Win32::UI::Shell::DROPFILES;
                (*dropfiles).pFiles =
                    std::mem::size_of::<windows::Win32::UI::Shell::DROPFILES>() as u32;
                (*dropfiles).pt.x = 0;
                (*dropfiles).pt.y = 0;
                (*dropfiles).fNC = false.into();
                (*dropfiles).fWide = true.into();

                // Write file paths
                let mut offset = std::mem::size_of::<windows::Win32::UI::Shell::DROPFILES>();
                for path in paths {
                    let wide: Vec<u16> = OsStr::new(path).encode_wide().chain(Some(0)).collect();
                    let dest = (ptr as usize + offset) as *mut u16;
                    std::ptr::copy_nonoverlapping(wide.as_ptr(), dest, wide.len());
                    offset += wide.len() * 2;
                }

                // Final null terminator
                let final_null = (ptr as usize + offset) as *mut u16;
                *final_null = 0;

                let _ = GlobalUnlock(hmem);

                // Set clipboard data (CF_HDROP = 15)
                let handle = HANDLE(hmem.0 as isize as *mut _);
                if let Err(e) = SetClipboardData(15, Some(handle)) {
                    let _ = GlobalFree(Some(hmem));
                    return Err(ClipboardError::AccessError(format!(
                        "Failed to set clipboard data: {}",
                        e
                    )));
                }

                Ok(())
            }
        }

        fn get_process_name(process_id: u32) -> Result<String, ClipboardError> {
            use windows::core::PWSTR;
            use windows::Win32::System::Threading::*;

            unsafe {
                // Request minimum required privilege (PROCESS_QUERY_LIMITED_INFORMATION) instead of
                // PROCESS_VM_READ to avoid EDR/antivirus credential-theft false positives and work on elevated apps.
                let handle = OpenProcess(
                    PROCESS_QUERY_LIMITED_INFORMATION,
                    false,
                    process_id,
                )
                .map_err(|e| ClipboardError::PlatformError(e.to_string()))?;

                let mut cap = 512usize;
                let result_path = loop {
                    let mut name = vec![0u16; cap];
                    let mut size = name.len() as u32;
                    let pwstr = PWSTR(name.as_mut_ptr());

                    match QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, pwstr, &mut size) {
                        Ok(_) => break Ok(String::from_utf16_lossy(&name[..size as usize])),
                        Err(err)
                            if err.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult()
                                && cap < 32_768 =>
                        {
                            cap *= 2;
                        }
                        Err(_) => break Ok("Unknown".to_string()),
                    }
                };
                let _ = CloseHandle(handle);
                result_path
            }
        }

        /// 获取前台窗口信息（静态方法，可在轮询线程中调用）
        fn get_active_window_info_static() -> WindowMetadata {
            unsafe {
                let hwnd = GetForegroundWindow();
                if hwnd.is_invalid() {
                    return WindowMetadata {
                        source_app: "Unknown".to_string(),
                        window_title: "".to_string(),
                        source_url: None,
                        is_self: false,
                    };
                }

                let mut title = vec![0u16; 256];
                let len = GetWindowTextW(hwnd, &mut title);
                let window_title = String::from_utf16_lossy(&title[..len as usize]);

                let mut process_id = 0;
                GetWindowThreadProcessId(hwnd, Some(&mut process_id));

                // Check if this is our own process
                let current_pid = std::process::id();
                let is_self = process_id == current_pid;

                let exe_path =
                    Self::get_process_name(process_id).unwrap_or_else(|_| "Unknown".to_string());

                let source_app = Self::get_friendly_app_name(&exe_path, &window_title);

                WindowMetadata {
                    source_app,
                    window_title,
                    source_url: None,
                    is_self,
                }
            }
        }

        /// 获取友好应用名（带缓存）
        /// 优先级：ProductName (exe版本信息) → 窗口标题提取 → 进程文件名
        fn get_friendly_app_name(exe_path: &str, window_title: &str) -> String {
            if exe_path == "Unknown" || exe_path.is_empty() {
                return "Unknown".to_string();
            }

            // check cache
            {
                let cache = APP_NAME_CACHE.lock();
                if let Some(name) = cache.get(exe_path) {
                    return name.clone();
                }
            }

            let cache_insert = |key: String, val: String| {
                let mut cache = APP_NAME_CACHE.lock();
                if cache.len() >= MAX_APP_NAME_CACHE_ENTRIES {
                    cache.clear();
                }
                cache.insert(key, val);
            };

            // priority 1: ProductName from exe version info
            if let Some(product_name) = Self::get_product_name_from_exe(exe_path) {
                if !product_name.is_empty() {
                    cache_insert(exe_path.to_string(), product_name.clone());
                    return product_name;
                }
            }

            // priority 2: extract app name from window title (after last " - ") WITHOUT caching,
            // so a transient title like "Doc - 微信" on a generic exe never poisons APP_NAME_CACHE.
            if let Some(pos) = window_title.rfind(" - ") {
                let candidate = window_title[pos + 3..].trim();
                if !candidate.is_empty() && candidate.len() < 50 {
                    return candidate.to_string();
                }
            }

            // priority 3: fallback to process filename
            let file_name = std::path::Path::new(exe_path)
                .file_stem()
                .and_then(|n| n.to_str())
                .unwrap_or("Unknown")
                .to_string();

            cache_insert(exe_path.to_string(), file_name.clone());
            file_name
        }

        /// 从 exe 文件的版本信息中读取 ProductName
        fn get_product_name_from_exe(exe_path: &str) -> Option<String> {
            use windows::core::PCWSTR;
            use windows::Win32::Storage::FileSystem::*;

            unsafe {
                let wide_path: Vec<u16> =
                    exe_path.encode_utf16().chain(std::iter::once(0)).collect();
                let path_pcwstr = PCWSTR(wide_path.as_ptr());

                // 获取版本信息大小
                let size = GetFileVersionInfoSizeW(path_pcwstr, None);
                if size == 0 {
                    return None;
                }

                // 分配缓冲区并获取版本信息
                let mut buffer = vec![0u8; size as usize];
                if GetFileVersionInfoW(path_pcwstr, Some(0), size, buffer.as_mut_ptr() as *mut _).is_err()
                {
                    return None;
                }

                // 尝试多个代码页
                let code_pages = [
                    "040904b0", // US English, Unicode
                    "040904E4", // US English, Multilingual
                    "080404b0", // Chinese Simplified, Unicode
                ];

                for code_page in &code_pages {
                    let query = format!("\\StringFileInfo\\{}\\ProductName\0", code_page);
                    let wide_query: Vec<u16> = query.encode_utf16().collect();
                    let query_pcwstr = PCWSTR(wide_query.as_ptr());

                    let mut value_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
                    let mut value_len: u32 = 0;

                    if VerQueryValueW(
                        buffer.as_ptr() as *const _,
                        query_pcwstr,
                        &mut value_ptr,
                        &mut value_len,
                    )
                    .as_bool()
                        && value_len > 0
                        && !value_ptr.is_null()
                    {
                        let slice =
                            std::slice::from_raw_parts(value_ptr as *const u16, value_len as usize);
                        // 去掉末尾的 null
                        let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
                        let name = String::from_utf16_lossy(&slice[..end]).trim().to_string();
                        if !name.is_empty() {
                            return Some(name);
                        }
                    }
                }

                None
            }
        }
    }
}
