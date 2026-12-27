pub use qollect_core::crash_log::*;

#[tauri::command]
pub fn get_crash_log(tail_lines: Option<usize>) -> Result<String, String> {
    qollect_core::crash_log::read_crash_log(tail_lines)
}

#[tauri::command]
pub fn clear_crash_log() -> Result<(), String> {
    qollect_core::crash_log::clear_crash_log_file()
}

#[tauri::command]
pub fn get_runtime_log(tail_lines: Option<usize>) -> Result<String, String> {
    qollect_core::crash_log::read_runtime_log(tail_lines)
}

#[tauri::command]
pub fn clear_runtime_log() -> Result<(), String> {
    qollect_core::crash_log::clear_runtime_log_file()
}

#[tauri::command]
pub fn report_frontend_error(
    source: String,
    message: String,
    stack: Option<String>,
) -> Result<(), String> {
    qollect_core::crash_log::report_frontend_crash(source, message, stack)
}
