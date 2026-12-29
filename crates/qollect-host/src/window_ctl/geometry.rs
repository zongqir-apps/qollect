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

/// Choose an on-screen HUD popup coordinate near `(cursor_x, cursor_y)` using DPI-scaled gap
/// and caret avoidance box while minimizing monitor boundary clamping.
#[allow(clippy::too_many_arguments)]
pub fn choose_window_position_near_cursor_scaled(
    cursor_x: i32,
    cursor_y: i32,
    win_w: i32,
    win_h: i32,
    scr_x: i32,
    scr_y: i32,
    scr_w: i32,
    scr_h: i32,
    scale: f32,
) -> (i32, i32) {
    let safe_scale = scale.clamp(1.0, 4.0);
    let gap = (18.0 * safe_scale).round() as i32;
    let avoid_w = (300.0 * safe_scale).round() as i32;
    let avoid_h = (84.0 * safe_scale).round() as i32;
    let avoid_off_x = (150.0 * safe_scale).round() as i32;
    let avoid_off_y = (38.0 * safe_scale).round() as i32;
    let avoid_rect = (
        cursor_x - avoid_off_x,
        cursor_y - avoid_off_y,
        avoid_w,
        avoid_h,
    );

    let max_x = scr_x + (scr_w - win_w).max(0);
    let max_y = scr_y + (scr_h - win_h).max(0);

    let candidates = [
        (cursor_x + gap, cursor_y + gap),
        (cursor_x + gap, cursor_y - win_h - gap),
        (cursor_x - win_w - gap, cursor_y + gap),
        (cursor_x - win_w - gap, cursor_y - win_h - gap),
        (cursor_x + gap, cursor_y - (win_h / 2)),
        (cursor_x - win_w - gap, cursor_y - (win_h / 2)),
    ];

    let mut best = (scr_x, scr_y);
    let mut best_score = (i64::MAX, i64::MAX, i64::MAX);

    for (raw_x, raw_y) in candidates {
        let x = raw_x.clamp(scr_x, max_x);
        let y = raw_y.clamp(scr_y, max_y);

        let win_rect = (x, y, win_w, win_h);
        let overlap = overlap_area(win_rect, avoid_rect);
        let clamp_penalty = (x - raw_x).abs() as i64 + (y - raw_y).abs() as i64;
        let proximity = ((x - cursor_x).abs() + (y - cursor_y).abs()) as i64;

        let score = (overlap, clamp_penalty, proximity);
        if score < best_score {
            best = (x, y);
            best_score = score;
        }
    }

    best
}

/// Choose an on-screen HUD popup coordinate near `(cursor_x, cursor_y)` that avoids
/// occluding the active text caret rect while minimizing monitor boundary clamping.
#[allow(clippy::too_many_arguments)]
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
    choose_window_position_near_cursor_scaled(
        cursor_x, cursor_y, win_w, win_h, scr_x, scr_y, scr_w, scr_h, 1.0,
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
