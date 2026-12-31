use std::path::PathBuf;

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) fn overlap_area(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> i64 {
    let ax2 = a.0 + a.2;
    let ay2 = a.1 + a.3;
    let bx2 = b.0 + b.2;
    let by2 = b.1 + b.3;

    let x_overlap = (ax2.min(bx2) - a.0.max(b.0)).max(0) as i64;
    let y_overlap = (ay2.min(by2) - a.1.max(b.1)).max(0) as i64;
    x_overlap * y_overlap
}

/// Normalize an instance key (trim whitespace and trailing path separators, ASCII-lowercase)
/// and compute a deterministic 64-bit FNV-1a hash shared by the single-instance mutex and
/// tray daemon wake window title.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn normalized_instance_hash(instance_key: &str) -> u64 {
    let normalized = instance_key
        .trim()
        .trim_end_matches(['/', '\\'])
        .to_ascii_lowercase();
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in normalized.bytes() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn single_instance_mutex_name(instance_key: &str) -> String {
    format!("Local\\QollectGpui_{:016x}", normalized_instance_hash(instance_key))
}

/// Compute DPI-scaled physical popup dimensions clamped within the target monitor's work area.
pub fn compute_clamped_physical_popup_size(
    logical_w: i32,
    logical_h: i32,
    scale: f32,
    work_w: i32,
    work_h: i32,
) -> (i32, i32) {
    let safe_scale = scale.clamp(1.0, 4.0);
    let raw_w = ((logical_w.max(240) as f32) * safe_scale).round() as i32;
    let raw_h = ((logical_h.max(240) as f32) * safe_scale).round() as i32;
    let clamped_w = if work_w > 0 { raw_w.min(work_w) } else { raw_w };
    let clamped_h = if work_h > 0 { raw_h.min(work_h) } else { raw_h };
    (clamped_w.max(1), clamped_h.max(1))
}

/// HUD wake placement policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HudPositionMode {
    #[default]
    Center,
    Cursor,
    Last,
}

impl HudPositionMode {
    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "cursor" => Self::Cursor,
            "last" => Self::Last,
            _ => Self::Center,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Center => "center",
            Self::Cursor => "cursor",
            Self::Last => "last",
        }
    }
}

/// Place the HUD horizontally centered and slightly above vertical center (32% of free height)
/// within the target monitor's work area `(scr_x, scr_y, scr_w, scr_h)`, always clamped on-screen.
pub fn choose_window_position_centered_upper(
    win_w: i32,
    win_h: i32,
    scr_x: i32,
    scr_y: i32,
    scr_w: i32,
    scr_h: i32,
) -> (i32, i32) {
    let free_w = (scr_w - win_w).max(0);
    let free_h = (scr_h - win_h).max(0);
    let x = scr_x.saturating_add(free_w / 2);
    let y = scr_y.saturating_add(((free_h as i64) * 32 / 100) as i32);
    let max_x = scr_x.saturating_add(free_w);
    let max_y = scr_y.saturating_add(free_h);
    (x.clamp(scr_x, max_x), y.clamp(scr_y, max_y))
}

/// Place the HUD near `(cursor_x, cursor_y)` with a small visual offset, always clamped
/// cleanly inside `(scr_x, scr_y, scr_w, scr_h)`.
pub fn choose_window_position_near_cursor(
    cursor_x: i32,
    cursor_y: i32,
    win_w: i32,
    win_h: i32,
    scr_x: i32,
    scr_y: i32,
    scr_w: i32,
    scr_h: i32,
) -> (i32, i32) {
    let free_w = (scr_w - win_w).max(0);
    let free_h = (scr_h - win_h).max(0);
    let desired_x = cursor_x.saturating_sub(win_w / 2);
    let desired_y = cursor_y.saturating_sub(42);
    (
        desired_x.clamp(scr_x, scr_x.saturating_add(free_w)),
        desired_y.clamp(scr_y, scr_y.saturating_add(free_h)),
    )
}

/// Clamp a remembered window origin `(pos_x, pos_y)` inside the monitor work area.
pub fn choose_window_position_clamped(
    pos_x: i32,
    pos_y: i32,
    win_w: i32,
    win_h: i32,
    scr_x: i32,
    scr_y: i32,
    scr_w: i32,
    scr_h: i32,
) -> (i32, i32) {
    let free_w = (scr_w - win_w).max(0);
    let free_h = (scr_h - win_h).max(0);
    (
        pos_x.clamp(scr_x, scr_x.saturating_add(free_w)),
        pos_y.clamp(scr_y, scr_y.saturating_add(free_h)),
    )
}

pub fn should_start_minimized_from_args<I, S>(args: I) -> bool
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    args.into_iter().any(|arg| {
        matches!(
            arg.as_ref().trim(),
            "--minimized" | "--silent" | "--background" | "--tray"
        )
    })
}

/// Resolve Qollect's data directory:
/// 1) `QOLLECT_DATA_DIR` environment override (for isolated side-by-side runs);
/// 2) OS-standard application data path matching existing Qollect installations.
pub fn resolve_default_app_data_dir(app_identifier: &str) -> PathBuf {
    if let Ok(custom) = std::env::var("QOLLECT_DATA_DIR") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            if !appdata.trim().is_empty() {
                return PathBuf::from(appdata).join(app_identifier);
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME") {
            if !home.trim().is_empty() {
                return PathBuf::from(home)
                    .join("Library")
                    .join("Application Support")
                    .join(app_identifier);
            }
        }
    }

    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg).join(app_identifier);
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join(app_identifier);
        }
    }

    std::env::temp_dir().join(app_identifier)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hud_position_mode_and_cursor_last_placement_clamp_inside_work_area() {
        assert_eq!(HudPositionMode::from_str_lossy("cursor"), HudPositionMode::Cursor);
        assert_eq!(HudPositionMode::from_str_lossy("last"), HudPositionMode::Last);
        assert_eq!(HudPositionMode::from_str_lossy("other"), HudPositionMode::Center);

        // Near cursor near bottom-right corner clamps cleanly inside 1920x1040 work area.
        assert_eq!(
            choose_window_position_near_cursor(1900, 1020, 420, 540, 0, 0, 1920, 1040),
            (1500, 500)
        );
        // Near cursor in middle centers horizontally around cursor and offsets 42px above.
        assert_eq!(
            choose_window_position_near_cursor(1000, 300, 420, 540, 0, 0, 1920, 1040),
            (790, 258)
        );
        // Remembered position clamps off-screen coordinates back into monitor bounds.
        assert_eq!(
            choose_window_position_clamped(-200, 2000, 420, 540, 0, 0, 1920, 1040),
            (0, 500)
        );
    }
}
