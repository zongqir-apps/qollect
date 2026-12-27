pub use qollect_core::platform::*;

pub mod drag_out;

#[cfg(target_os = "windows")]
pub mod windows_drag_out;

#[cfg(target_os = "linux")]
pub mod linux_drag_out;

#[cfg(target_os = "macos")]
pub mod macos_drag_out;
