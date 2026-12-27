pub mod clipboard_trait;
pub mod cursor;

#[cfg(target_os = "windows")]
pub mod windows;

#[cfg(target_os = "linux")]
pub mod linux;

#[cfg(target_os = "macos")]
pub mod macos;

use clipboard_trait::{ClipboardError, PlatformClipboard};
use std::sync::Arc;

pub fn create_platform() -> Result<Arc<dyn PlatformClipboard>, ClipboardError> {
    #[cfg(target_os = "windows")]
    {
        use windows::windows::WindowsClipboard;
        Ok(Arc::new(WindowsClipboard::new()?))
    }

    #[cfg(target_os = "linux")]
    {
        use linux::LinuxClipboard;
        Ok(Arc::new(LinuxClipboard::new()?))
    }

    #[cfg(target_os = "macos")]
    {
        use macos::MacosClipboard;
        Ok(Arc::new(MacosClipboard::new()?))
    }
}

/// Cleanly stop the OS clipboard listener thread during application shutdown.
pub fn stop_platform_clipboard_listener() {
    #[cfg(target_os = "windows")]
    windows::windows::stop_windows_clipboard_listener();
    #[cfg(target_os = "linux")]
    linux::stop_linux_clipboard_listener();
    #[cfg(target_os = "macos")]
    macos::stop_macos_clipboard_listener();
}
