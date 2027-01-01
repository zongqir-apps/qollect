use super::{ClipboardGuard, WindowsClipboard};
use crate::core::models::ClipboardContent;
use crate::platform::clipboard_trait::ClipboardError;
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::*;

impl WindowsClipboard {
    /// Sniff if password managers (Bitwarden, 1Password, KeePassXC, Chrome/Edge Incognito)
    /// have tagged the clipboard with standard ignore formats.
    pub(super) fn is_sensitive_ignore_format_present() -> bool {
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
            if can_include_history != 0 && IsClipboardFormatAvailable(can_include_history).is_ok() {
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

    pub(super) fn get_clipboard_content_sync() -> Result<ClipboardContent, ClipboardError> {
        // Try to get file paths first (CF_HDROP format)
        match Self::get_file_paths() {
            Ok(files) if !files.is_empty() => {
                return Ok(ClipboardContent::File(files.join("\n")));
            }
            Ok(_) | Err(_) => {}
        }

        let has_explicit_png = Self::has_explicit_png_format_available();
        let has_dib_or_bitmap = Self::has_dib_or_bitmap_format_available();
        let has_rich_doc = Self::has_rich_document_format_available();
        let unicode_and_rich = Self::get_unicode_text_and_rich();
        let unicode_text_ref = unicode_and_rich.as_ref().map(|(t, _)| t.as_str());

        if crate::platform::should_prefer_image_over_text(
            has_explicit_png,
            has_dib_or_bitmap,
            has_rich_doc,
            unicode_text_ref,
        ) {
            if let Some(buffer) = Self::read_clipboard_image_native_fallback() {
                return Ok(ClipboardContent::Image(buffer));
            }
        }

        if let Some((text, rich_opt)) = unicode_and_rich {
            if let Some(rich) = rich_opt {
                return Ok(ClipboardContent::RichText { plain: text, rich });
            }
            return Ok(ClipboardContent::Text(text));
        }

        if has_explicit_png || has_dib_or_bitmap {
            if let Some(buffer) = Self::read_clipboard_image_native_fallback() {
                return Ok(ClipboardContent::Image(buffer));
            }
        }

        Err(ClipboardError::UnsupportedType)
    }

    fn has_registered_format_available(names: &[&str]) -> bool {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;

        unsafe {
            for fmt_name in names {
                let wide: Vec<u16> = OsStr::new(fmt_name).encode_wide().chain(Some(0)).collect();
                let fmt = RegisterClipboardFormatW(windows::core::PCWSTR(wide.as_ptr()));
                if fmt != 0 && IsClipboardFormatAvailable(fmt).is_ok() {
                    return true;
                }
            }
        }
        false
    }

    fn has_explicit_png_format_available() -> bool {
        Self::has_registered_format_available(&["PNG", "image/png"])
    }

    fn has_dib_or_bitmap_format_available() -> bool {
        const CF_BITMAP: u32 = 2;
        const CF_DIB: u32 = 8;
        const CF_DIBV5: u32 = 17;

        unsafe {
            IsClipboardFormatAvailable(CF_DIBV5).is_ok()
                || IsClipboardFormatAvailable(CF_DIB).is_ok()
                || IsClipboardFormatAvailable(CF_BITMAP).is_ok()
        }
    }

    fn has_rich_document_format_available() -> bool {
        Self::has_registered_format_available(&[
            "HTML Format",
            "Rich Text Format",
            "XML Spreadsheet",
            "Biff12",
            "Biff8",
            "Csv",
        ])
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
                                    png_bytes = Some(
                                        std::slice::from_raw_parts(ptr as *const u8, size).to_vec(),
                                    );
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
                                dib_bytes = Some(
                                    std::slice::from_raw_parts(ptr as *const u8, size).to_vec(),
                                );
                                let _ = GlobalUnlock(hglobal);
                            }
                        }
                    }
                }
            }

            // Release clipboard lock before running CPU-intensive image decoding.
            drop(clip_guard);

            // If PNG data was retrieved, verify PNG signature without redundant full decode
            // (downstream capture decodes once for RGBA hashing & thumbnail generation).
            if let Some(png_data) = png_bytes {
                const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
                if png_data.len() > PNG_MAGIC.len() && png_data.starts_with(PNG_MAGIC) {
                    return Some(png_data);
                }
            }

            // If DIB data was retrieved, decode directly without BMP file header
            if let Some(raw_data) = dib_bytes {
                let cursor = std::io::Cursor::new(raw_data);
                if let Ok(decoder) = image::codecs::bmp::BmpDecoder::new_without_file_header(cursor)
                {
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

    fn html_clipboard_format_id() -> u32 {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use std::sync::OnceLock;

        static FMT_HTML: OnceLock<u32> = OnceLock::new();
        *FMT_HTML.get_or_init(|| {
            let wide: Vec<u16> = OsStr::new("HTML Format")
                .encode_wide()
                .chain(Some(0))
                .collect();
            unsafe { RegisterClipboardFormatW(windows::core::PCWSTR(wide.as_ptr())) }
        })
    }

    fn rtf_clipboard_format_id() -> u32 {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use std::sync::OnceLock;

        static FMT_RTF: OnceLock<u32> = OnceLock::new();
        *FMT_RTF.get_or_init(|| {
            let wide: Vec<u16> = OsStr::new("Rich Text Format")
                .encode_wide()
                .chain(Some(0))
                .collect();
            unsafe { RegisterClipboardFormatW(windows::core::PCWSTR(wide.as_ptr())) }
        })
    }

    /// Lightweight `SourceURL:` sniff from Windows `CF_HTML` (`HTML Format`) header (zero UIA).
    /// Reads at most 4096 leading bytes while holding the clipboard lock briefly.
    pub(super) fn get_cf_html_source_url() -> Option<String> {
        use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

        let html_fmt = Self::html_clipboard_format_id();
        if html_fmt == 0 {
            return None;
        }
        unsafe {
            if IsClipboardFormatAvailable(html_fmt).is_err() {
                return None;
            }
            let _clip_guard = ClipboardGuard::open(None).ok()?;
            let handle = GetClipboardData(html_fmt).ok()?;
            if handle.is_invalid() {
                return None;
            }
            let hglobal = HGLOBAL(handle.0);
            let total_size = GlobalSize(hglobal);
            if total_size == 0 {
                return None;
            }
            let ptr = GlobalLock(hglobal);
            if ptr.is_null() {
                return None;
            }
            let read_len = total_size.min(4096);
            let bytes = std::slice::from_raw_parts(ptr as *const u8, read_len);
            let parsed = crate::platform::parse_cf_html_source_url(bytes);
            let _ = GlobalUnlock(hglobal);
            parsed
        }
    }

    /// Read a registered format while the caller already holds `ClipboardGuard`, rejecting
    /// oversized allocations before `GlobalLock` to keep multi-megabyte Office blobs zero-copy.
    unsafe fn read_bounded_format_locked(fmt: u32, max_bytes: usize) -> Option<Vec<u8>> {
        use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

        if fmt == 0 || IsClipboardFormatAvailable(fmt).is_err() {
            return None;
        }
        let handle = GetClipboardData(fmt).ok()?;
        if handle.is_invalid() {
            return None;
        }
        let hglobal = HGLOBAL(handle.0);
        let total_size = GlobalSize(hglobal);
        // Allow small trailing heap alignment/NUL slack before exact NUL-trimmed limit validation.
        if total_size == 0 || total_size > max_bytes.saturating_add(4096) {
            return None;
        }
        let ptr = GlobalLock(hglobal);
        if ptr.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(ptr as *const u8, total_size).to_vec();
        let _ = GlobalUnlock(hglobal);
        Some(bytes)
    }

    /// Single-lock read of `CF_UNICODETEXT` alongside optional bounded `CF_HTML` and `RTF`.
    fn get_unicode_text_and_rich() -> Option<(String, Option<crate::core::models::RichClipboardPayload>)>
    {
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

            let (raw_html, raw_rtf) = if !text.trim().is_empty() {
                let max_bytes = crate::core::models::MAX_RICH_FORMAT_BYTES;
                let html = Self::read_bounded_format_locked(
                    Self::html_clipboard_format_id(),
                    max_bytes,
                );
                let rtf = Self::read_bounded_format_locked(
                    Self::rtf_clipboard_format_id(),
                    max_bytes,
                );
                (html, rtf)
            } else {
                (None, None)
            };

            drop(_clip_guard);

            let rich = crate::platform::build_bounded_rich_payload(
                raw_html.as_deref(),
                raw_rtf.as_deref(),
            );
            Some((text, rich))
        }
    }

    pub(super) fn set_unicode_text(
        owner: Option<HWND>,
        plain: &str,
    ) -> Result<(), ClipboardError> {
        Self::set_rich_text(owner, plain, None, None)
    }

    /// Atomically write `CF_UNICODETEXT` and optional NUL-terminated `CF_HTML` / `RTF` formats
    /// in a single `OpenClipboard` + `EmptyClipboard` transaction.
    pub(super) fn set_rich_text(
        owner: Option<HWND>,
        plain: &str,
        html: Option<&[u8]>,
        rtf: Option<&[u8]>,
    ) -> Result<(), ClipboardError> {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows::Win32::System::Memory::*;

        const CF_UNICODETEXT: u32 = 13;
        let wide: Vec<u16> = OsStr::new(plain).encode_wide().chain(Some(0)).collect();
        let byte_len = wide.len() * std::mem::size_of::<u16>();

        let put_nul_terminated = |fmt: u32, data: &[u8]| -> Result<(), ClipboardError> {
            unsafe {
                let alloc_len = data.len().saturating_add(1);
                let hmem = GlobalAlloc(GMEM_MOVEABLE, alloc_len).map_err(|e| {
                    ClipboardError::AccessError(format!("GlobalAlloc failed: {}", e))
                })?;
                let ptr = GlobalLock(hmem);
                if ptr.is_null() {
                    let _ = GlobalFree(Some(hmem));
                    return Err(ClipboardError::AccessError("GlobalLock failed".to_string()));
                }
                std::ptr::copy_nonoverlapping(data.as_ptr(), ptr as *mut u8, data.len());
                *(ptr as *mut u8).add(data.len()) = 0;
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
            let _clip_guard =
                ClipboardGuard::open_with_retry(owner, super::CLIPBOARD_WRITE_RETRIES)?;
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

            if let Some(html_bytes) = html.filter(|b| !b.is_empty()) {
                let html_fmt = Self::html_clipboard_format_id();
                if html_fmt != 0 {
                    let _ = put_nul_terminated(html_fmt, html_bytes);
                }
            }
            if let Some(rtf_bytes) = rtf.filter(|b| !b.is_empty()) {
                let rtf_fmt = Self::rtf_clipboard_format_id();
                if rtf_fmt != 0 {
                    let _ = put_nul_terminated(rtf_fmt, rtf_bytes);
                }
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

    pub(super) fn set_clipboard_image(
        owner: Option<HWND>,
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
            let _clip_guard =
                ClipboardGuard::open_with_retry(owner, super::CLIPBOARD_WRITE_RETRIES)?;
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
            let file_count =
                windows::Win32::UI::Shell::DragQueryFileW(hdrop_handle, 0xFFFFFFFF, None);

            let mut files = Vec::new();
            for i in 0..file_count {
                let needed = windows::Win32::UI::Shell::DragQueryFileW(hdrop_handle, i, None);
                if needed == 0 {
                    continue;
                }
                let mut buffer = vec![0u16; needed as usize + 1];
                let len =
                    windows::Win32::UI::Shell::DragQueryFileW(hdrop_handle, i, Some(&mut buffer));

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

    pub(super) fn set_file_paths(
        owner: Option<HWND>,
        paths: &[String],
    ) -> Result<(), ClipboardError> {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows::Win32::System::Memory::*;

        unsafe {
            let _clip_guard =
                ClipboardGuard::open_with_retry(owner, super::CLIPBOARD_WRITE_RETRIES)?;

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
}
