use super::WindowsClipboard;
use crate::core::models::WindowMetadata;
use crate::platform::BoundedStringCache;
use crate::platform::clipboard_trait::ClipboardError;
use parking_lot::Mutex;
use std::sync::LazyLock;
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// 友好应用名缓存：key = exe 路径, value = 友好名称（有界 FIFO 淘汰，避免满额全清抖动）
static APP_NAME_CACHE: LazyLock<Mutex<BoundedStringCache>> =
    LazyLock::new(|| Mutex::new(BoundedStringCache::new(MAX_APP_NAME_CACHE_ENTRIES)));
const MAX_APP_NAME_CACHE_ENTRIES: usize = 512;

impl WindowsClipboard {
    fn get_process_name(process_id: u32) -> Result<String, ClipboardError> {
        use windows::core::PWSTR;
        use windows::Win32::System::Threading::*;

        unsafe {
            // Request minimum required privilege (PROCESS_QUERY_LIMITED_INFORMATION) instead of
            // PROCESS_VM_READ to avoid EDR/antivirus credential-theft false positives and work on elevated apps.
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process_id)
                .map_err(|e| ClipboardError::PlatformError(e.to_string()))?;

            let mut cap = 512usize;
            let result_path = loop {
                let mut name = vec![0u16; cap];
                let mut size = name.len() as u32;
                let pwstr = PWSTR(name.as_mut_ptr());

                match QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, pwstr, &mut size) {
                    Ok(_) => break Ok(String::from_utf16_lossy(&name[..size as usize])),
                    Err(err)
                        if err.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult() && cap < 32_768 =>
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
    pub(super) fn get_active_window_info_static() -> WindowMetadata {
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
            APP_NAME_CACHE.lock().insert(key, val);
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
            let wide_path: Vec<u16> = exe_path.encode_utf16().chain(std::iter::once(0)).collect();
            let path_pcwstr = PCWSTR(wide_path.as_ptr());

            // 获取版本信息大小
            let size = GetFileVersionInfoSizeW(path_pcwstr, None);
            if size == 0 {
                return None;
            }

            // 分配缓冲区并获取版本信息
            let mut buffer = vec![0u8; size as usize];
            if GetFileVersionInfoW(path_pcwstr, Some(0), size, buffer.as_mut_ptr() as *mut _)
                .is_err()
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
