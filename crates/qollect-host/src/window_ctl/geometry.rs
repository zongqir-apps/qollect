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

/// Transparent logical margin around the floating GPU-rounded HUD card reserved for
/// soft outer drop shadows (matching `WindowKind::PopUp` + `DWMNCRP_DISABLED`).
pub const HUD_SHADOW_PAD_DIP: f32 = 16.0;
/// Logical corner radius (DIP) for Normal HUD GPU-antialiased rounded card.
pub const HUD_CORNER_RADIUS_DIP: f32 = 12.0;
/// Logical corner radius (DIP) for Mini compact HUD GPU-antialiased rounded card.
pub const HUD_MINI_CORNER_RADIUS_DIP: f32 = 10.0;
/// Outward resize hit-band thickness (DIP) extending from the visible card border into the
/// 16 DIP transparent shadow pad (leaving the outermost 10 DIP shadow `HTTRANSPARENT`).
pub const HUD_RESIZE_OUTER_GRIP_DIP: f32 = 6.0;
/// Inward resize hit-band thickness (DIP) inside the visible card border (stays clear of Mini
/// top-bar buttons at `x >= 6, y >= 2` and the scrollbar).
pub const HUD_RESIZE_INNER_GRIP_DIP: f32 = 2.0;
/// Edge span (DIP) from each card corner classified as a diagonal corner resize zone.
pub const HUD_RESIZE_CORNER_SPAN_DIP: f32 = 16.0;

/// 8-direction interactive resize edge on the floating rounded HUD card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudResizeEdge {
    Left,
    Right,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl HudResizeEdge {
    pub const fn resizes_left(self) -> bool {
        matches!(self, Self::Left | Self::TopLeft | Self::BottomLeft)
    }

    pub const fn resizes_right(self) -> bool {
        matches!(self, Self::Right | Self::TopRight | Self::BottomRight)
    }

    pub const fn resizes_top(self) -> bool {
        matches!(self, Self::Top | Self::TopLeft | Self::TopRight)
    }

    pub const fn resizes_bottom(self) -> bool {
        matches!(self, Self::Bottom | Self::BottomLeft | Self::BottomRight)
    }

    /// Standard Win32 `WM_NCHITTEST` `HT*` code (`HTLEFT = 10 ..= HTBOTTOMRIGHT = 17`).
    pub const fn win32_ht_code(self) -> u32 {
        match self {
            Self::Left => 10,
            Self::Right => 11,
            Self::Top => 12,
            Self::TopLeft => 13,
            Self::TopRight => 14,
            Self::Bottom => 15,
            Self::BottomLeft => 16,
            Self::BottomRight => 17,
        }
    }

    pub const fn from_win32_ht_code(code: u32) -> Option<Self> {
        match code {
            10 => Some(Self::Left),
            11 => Some(Self::Right),
            12 => Some(Self::Top),
            13 => Some(Self::TopLeft),
            14 => Some(Self::TopRight),
            15 => Some(Self::Bottom),
            16 => Some(Self::BottomLeft),
            17 => Some(Self::BottomRight),
            _ => None,
        }
    }
}

/// Classification of an HWND-local physical cursor point on the transparent PopUp HUD.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudHitZone {
    Transparent,
    Client,
    Resize(HudResizeEdge),
}

/// Geometry inputs for [`hit_test_rounded_hud_frame`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HudHitFrame {
    pub outer_w: i32,
    pub outer_h: i32,
    pub shadow_pad: i32,
    pub corner_r: i32,
    pub outer_grip: i32,
    pub inner_grip: i32,
    pub corner_span: i32,
}

/// Screen-space physical rectangle `(left, top, right, bottom)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// Physical size and monitor work-area bounds for [`compute_resized_outer_rect`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HudResizeConstraints {
    pub min_outer_w: i32,
    pub min_outer_h: i32,
    pub max_outer_w: i32,
    pub max_outer_h: i32,
    pub work_area: PhysRect,
    pub shadow_pad: i32,
}

/// Classify an HWND-local physical point `(rx, ry)` using an exact rounded-rectangle signed
/// distance field (SDF) around the visible card `[pad, outer_w - pad) x [pad, outer_h - pad)`:
/// - `sd > outer_grip` -> `Transparent` (`HTTRANSPARENT` pass-through to windows behind);
/// - `-inner_grip <= sd <= outer_grip` -> `Resize(edge)` (8-direction ring hugging the rounded arc);
/// - `sd < -inner_grip` -> `Client` (forwarded to GPUI for normal interaction / titlebar drag).
pub fn hit_test_rounded_hud_frame(rx: i32, ry: i32, frame: HudHitFrame) -> HudHitZone {
    let pad = frame.shadow_pad.max(0);
    let left = pad;
    let top = pad;
    let right = frame.outer_w.saturating_sub(pad);
    let bottom = frame.outer_h.saturating_sub(pad);
    let card_w = right - left;
    let card_h = bottom - top;
    if card_w <= 0 || card_h <= 0 {
        return HudHitZone::Client;
    }

    let half_w = card_w as f32 * 0.5;
    let half_h = card_h as f32 * 0.5;
    let cx = (left + right) as f32 * 0.5;
    let cy = (top + bottom) as f32 * 0.5;
    let r = (frame.corner_r.max(0) as f32).min(half_w.min(half_h));

    let px = (rx as f32 + 0.5 - cx).abs();
    let py = (ry as f32 + 0.5 - cy).abs();
    let qx = px - (half_w - r);
    let qy = py - (half_h - r);
    let sd = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r;

    let eff_outer = frame.outer_grip.clamp(0, pad) as f32;
    let eff_inner = frame.inner_grip.clamp(0, (card_w.min(card_h)) / 4) as f32;
    if sd > eff_outer {
        return HudHitZone::Transparent;
    }
    if sd < -eff_inner {
        return HudHitZone::Client;
    }

    let span = frame
        .corner_span
        .max(frame.inner_grip.max(1))
        .min((card_w.min(card_h)) / 3);
    let near_left = rx < left + span;
    let near_right = rx >= right - span;
    let near_top = ry < top + span;
    let near_bottom = ry >= bottom - span;

    let edge = match (near_left, near_right, near_top, near_bottom) {
        (true, _, true, _) => HudResizeEdge::TopLeft,
        (_, true, true, _) => HudResizeEdge::TopRight,
        (true, _, _, true) => HudResizeEdge::BottomLeft,
        (_, true, _, true) => HudResizeEdge::BottomRight,
        (true, _, _, _) => HudResizeEdge::Left,
        (_, true, _, _) => HudResizeEdge::Right,
        (_, _, true, _) => HudResizeEdge::Top,
        (_, _, _, true) => HudResizeEdge::Bottom,
        _ => return HudHitZone::Client,
    };
    HudHitZone::Resize(edge)
}

/// Compute the next physical outer HWND rectangle during an 8-direction interactive resize drag.
/// Strictly anchors the opposite edge, enforces `[min_outer, max_outer]`, and keeps the visible
/// card clamped inside the drag-start monitor's `work_area` (preventing mid-drag cross-DPI jumps).
pub fn compute_resized_outer_rect(
    start: PhysRect,
    edge: HudResizeEdge,
    dx: i32,
    dy: i32,
    constraints: HudResizeConstraints,
) -> PhysRect {
    let pad = constraints.shadow_pad.max(0);
    let min_w = constraints.min_outer_w.max(1);
    let max_w = constraints.max_outer_w.max(min_w);
    let min_h = constraints.min_outer_h.max(1);
    let max_h = constraints.max_outer_h.max(min_h);

    let outer_min_left = constraints.work_area.left.saturating_sub(pad);
    let outer_max_right = constraints.work_area.right.saturating_add(pad);
    let outer_min_top = constraints.work_area.top.saturating_sub(pad);
    let outer_max_bottom = constraints.work_area.bottom.saturating_add(pad);

    let mut left = start.left;
    let mut right = start.right;
    let mut top = start.top;
    let mut bottom = start.bottom;

    if edge.resizes_left() {
        let lo = start.right.saturating_sub(max_w);
        let hi = start.right.saturating_sub(min_w);
        let clamped = start.left.saturating_add(dx).clamp(lo, hi);
        let work_lo = outer_min_left.min(start.left).min(hi);
        left = clamped.max(work_lo);
    } else if edge.resizes_right() {
        let lo = start.left.saturating_add(min_w);
        let hi = start.left.saturating_add(max_w);
        let clamped = start.right.saturating_add(dx).clamp(lo, hi);
        let work_hi = outer_max_right.max(start.right).max(lo);
        right = clamped.min(work_hi);
    }

    if edge.resizes_top() {
        let lo = start.bottom.saturating_sub(max_h);
        let hi = start.bottom.saturating_sub(min_h);
        let clamped = start.top.saturating_add(dy).clamp(lo, hi);
        let work_lo = outer_min_top.min(start.top).min(hi);
        top = clamped.max(work_lo);
    } else if edge.resizes_bottom() {
        let lo = start.top.saturating_add(min_h);
        let hi = start.top.saturating_add(max_h);
        let clamped = start.bottom.saturating_add(dy).clamp(lo, hi);
        let work_hi = outer_max_bottom.max(start.bottom).max(lo);
        bottom = clamped.min(work_hi);
    }

    PhysRect {
        left,
        top,
        right,
        bottom,
    }
}

/// Physical shadow margin (pixels) scaled by the active monitor DPI factor.
pub fn hud_shadow_pad_phys(scale: f32) -> i32 {
    (HUD_SHADOW_PAD_DIP * scale.clamp(1.0, 4.0)).round() as i32
}

/// Expand a visual card rectangle `(vis_x, vis_y, vis_w, vis_h)` into the outer transparent
/// `HWND` frame `(outer_x, outer_y, outer_w, outer_h)` by adding `shadow_pad` on all 4 sides.
pub fn visual_to_outer_frame(
    vis_x: i32,
    vis_y: i32,
    vis_w: i32,
    vis_h: i32,
    shadow_pad: i32,
) -> (i32, i32, i32, i32) {
    let pad = shadow_pad.max(0);
    (
        vis_x.saturating_sub(pad),
        vis_y.saturating_sub(pad),
        vis_w.max(1).saturating_add(pad.saturating_mul(2)),
        vis_h.max(1).saturating_add(pad.saturating_mul(2)),
    )
}

/// Convert an outer transparent `HWND` origin `(outer_x, outer_y)` back to the inner visual
/// card origin `(vis_x, vis_y)` for persisted `Remember Last Position` placement.
pub fn outer_to_visual_origin(outer_x: i32, outer_y: i32, shadow_pad: i32) -> (i32, i32) {
    let pad = shadow_pad.max(0);
    (outer_x.saturating_add(pad), outer_y.saturating_add(pad))
}

/// Pure integer hit-test checking whether an HWND-local physical point `(rx, ry)` lies inside
/// the visible GPU-rounded HUD card (excluding the transparent outer `shadow_pad` margin and
/// the 4 circular corner cutouts of radius `corner_r`). Points outside return `false` so
/// `WM_NCHITTEST` replies `HTTRANSPARENT` and passes clicks straight through to windows behind.
pub fn is_point_inside_rounded_card(
    rx: i32,
    ry: i32,
    outer_w: i32,
    outer_h: i32,
    shadow_pad: i32,
    corner_r: i32,
) -> bool {
    let pad = shadow_pad.max(0);
    let left = pad;
    let top = pad;
    let right = outer_w.saturating_sub(pad);
    let bottom = outer_h.saturating_sub(pad);
    if right <= left || bottom <= top {
        return true;
    }
    if rx < left || rx >= right || ry < top || ry >= bottom {
        return false;
    }
    let r = corner_r.clamp(0, ((right - left).min(bottom - top)) / 2);
    if r == 0 {
        return true;
    }
    let cx = if rx < left + r {
        left + r
    } else if rx >= right - r {
        right - r - 1
    } else {
        return true;
    };
    let cy = if ry < top + r {
        top + r
    } else if ry >= bottom - r {
        bottom - r - 1
    } else {
        return true;
    };
    let dx = i64::from(rx - cx);
    let dy = i64::from(ry - cy);
    let rr = i64::from(r);
    dx * dx + dy * dy <= rr * rr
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
    Caret,
    Last,
}

impl HudPositionMode {
    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "cursor" => Self::Cursor,
            "caret" => Self::Caret,
            "last" => Self::Last,
            _ => Self::Center,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Center => "center",
            Self::Cursor => "cursor",
            Self::Caret => "caret",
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

/// Place the HUD near an active text caret `(caret_x, caret_top..caret_bottom)`:
/// prefers placing just below the caret line (`caret_bottom + 8`), flips above (`caret_top - win_h - 8`)
/// when bottom space is insufficient, and clamps cleanly inside `(scr_x, scr_y, scr_w, scr_h)`.
pub fn choose_window_position_near_caret(
    caret_x: i32,
    caret_top: i32,
    caret_bottom: i32,
    win_w: i32,
    win_h: i32,
    scr_x: i32,
    scr_y: i32,
    scr_w: i32,
    scr_h: i32,
) -> (i32, i32) {
    const CARET_GAP_PX: i32 = 8;
    let free_w = (scr_w - win_w).max(0);
    let free_h = (scr_h - win_h).max(0);
    let max_x = scr_x.saturating_add(free_w);
    let max_y = scr_y.saturating_add(free_h);

    let desired_x = caret_x.saturating_sub(24).clamp(scr_x, max_x);
    let below_y = caret_bottom.saturating_add(CARET_GAP_PX);
    let desired_y = if below_y.saturating_add(win_h) <= scr_y.saturating_add(scr_h) {
        below_y
    } else {
        let above_y = caret_top.saturating_sub(win_h).saturating_sub(CARET_GAP_PX);
        if above_y >= scr_y {
            above_y
        } else {
            below_y
        }
    };
    (desired_x, desired_y.clamp(scr_y, max_y))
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
        assert_eq!(HudPositionMode::from_str_lossy("caret"), HudPositionMode::Caret);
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
        // Caret near top opens cleanly below the caret line.
        assert_eq!(
            choose_window_position_near_caret(300, 100, 120, 420, 540, 0, 0, 1920, 1040),
            (276, 128)
        );
        // Caret near bottom flips cleanly above the caret line instead of covering it.
        assert_eq!(
            choose_window_position_near_caret(300, 900, 920, 420, 540, 0, 0, 1920, 1040),
            (276, 352)
        );
        // Remembered position clamps off-screen coordinates back into monitor bounds.
        assert_eq!(
            choose_window_position_clamped(-200, 2000, 420, 540, 0, 0, 1920, 1040),
            (0, 500)
        );
    }

    #[test]
    fn transparent_shadow_frame_math_and_rounded_hit_test_are_exact() {
        let pad = hud_shadow_pad_phys(1.5);
        assert_eq!(pad, 24);
        assert_eq!(
            visual_to_outer_frame(100, 200, 420, 540, 16),
            (84, 184, 452, 572)
        );
        assert_eq!(outer_to_visual_origin(84, 184, 16), (100, 200));

        // 452x572 outer window with 16px shadow pad -> visible card [16, 436) x [16, 556), r=12.
        assert!(!is_point_inside_rounded_card(5, 100, 452, 572, 16, 12)); // left shadow margin
        assert!(!is_point_inside_rounded_card(16, 16, 452, 572, 16, 12)); // top-left corner cutout
        assert!(!is_point_inside_rounded_card(435, 555, 452, 572, 16, 12)); // bottom-right cutout
        assert!(is_point_inside_rounded_card(28, 16, 452, 572, 16, 12)); // top straight edge
        assert!(is_point_inside_rounded_card(200, 300, 452, 572, 16, 12)); // interior
    }

    #[test]
    fn rounded_hud_sdf_hit_test_covers_all_eight_edges_transparent_margin_and_mini_buttons() {
        // 420x540 card + 16px shadow pad -> 452x572 outer, card [16, 436) x [16, 556), r=12.
        let frame = HudHitFrame {
            outer_w: 452,
            outer_h: 572,
            shadow_pad: 16,
            corner_r: 12,
            outer_grip: 6,
            inner_grip: 2,
            corner_span: 16,
        };
        // Outer shadow beyond 6px grip stays HTTRANSPARENT.
        assert_eq!(hit_test_rounded_hud_frame(4, 280, frame), HudHitZone::Transparent);
        assert_eq!(hit_test_rounded_hud_frame(448, 280, frame), HudHitZone::Transparent);
        assert_eq!(hit_test_rounded_hud_frame(220, 4, frame), HudHitZone::Transparent);
        assert_eq!(hit_test_rounded_hud_frame(220, 568, frame), HudHitZone::Transparent);
        // 4 straight edges (both just outside in shadow pad and right on border).
        assert_eq!(hit_test_rounded_hud_frame(12, 280, frame), HudHitZone::Resize(HudResizeEdge::Left));
        assert_eq!(hit_test_rounded_hud_frame(16, 280, frame), HudHitZone::Resize(HudResizeEdge::Left));
        assert_eq!(hit_test_rounded_hud_frame(438, 280, frame), HudHitZone::Resize(HudResizeEdge::Right));
        assert_eq!(hit_test_rounded_hud_frame(220, 12, frame), HudHitZone::Resize(HudResizeEdge::Top));
        assert_eq!(hit_test_rounded_hud_frame(220, 558, frame), HudHitZone::Resize(HudResizeEdge::Bottom));
        // 4 rounded corner arcs (points right on and slightly outside the curved corner).
        assert_eq!(hit_test_rounded_hud_frame(19, 19, frame), HudHitZone::Resize(HudResizeEdge::TopLeft));
        assert_eq!(hit_test_rounded_hud_frame(433, 19, frame), HudHitZone::Resize(HudResizeEdge::TopRight));
        assert_eq!(hit_test_rounded_hud_frame(19, 553, frame), HudHitZone::Resize(HudResizeEdge::BottomLeft));
        assert_eq!(hit_test_rounded_hud_frame(433, 553, frame), HudHitZone::Resize(HudResizeEdge::BottomRight));
        // Interior client area & titlebar center stay Client.
        assert_eq!(hit_test_rounded_hud_frame(220, 26, frame), HudHitZone::Client);
        assert_eq!(hit_test_rounded_hud_frame(220, 280, frame), HudHitZone::Client);
        // Mini-mode Settings button area (card-local x=10..28, y=4..24) stays pure Client.
        let mini_frame = HudHitFrame {
            outer_w: 332,
            outer_h: 422,
            shadow_pad: 16,
            corner_r: 10,
            outer_grip: 6,
            inner_grip: 2,
            corner_span: 16,
        };
        assert_eq!(hit_test_rounded_hud_frame(16 + 10, 16 + 4, mini_frame), HudHitZone::Client);
        assert_eq!(hit_test_rounded_hud_frame(16 + 17, 16 + 13, mini_frame), HudHitZone::Client);
        // Round-trip Win32 HT* code conversion.
        for edge in [
            HudResizeEdge::Left,
            HudResizeEdge::Right,
            HudResizeEdge::Top,
            HudResizeEdge::Bottom,
            HudResizeEdge::TopLeft,
            HudResizeEdge::TopRight,
            HudResizeEdge::BottomLeft,
            HudResizeEdge::BottomRight,
        ] {
            assert_eq!(HudResizeEdge::from_win32_ht_code(edge.win32_ht_code()), Some(edge));
        }
        assert_eq!(HudResizeEdge::from_win32_ht_code(1), None); // HTCLIENT
    }

    #[test]
    fn compute_resized_outer_rect_anchors_opposite_edge_and_clamps_size_and_work_area() {
        let start = PhysRect { left: 500, top: 200, right: 952, bottom: 772 }; // 452x572 (420x540 + 16 pad)
        let constraints = HudResizeConstraints {
            min_outer_w: 332, // 300 + 32
            min_outer_h: 422, // 390 + 32
            max_outer_w: 572, // 540 + 32
            max_outer_h: 712, // 680 + 32
            work_area: PhysRect { left: 0, top: 0, right: 1920, bottom: 1040 },
            shadow_pad: 16,
        };

        // Dragging Left shrinks/grows width while keeping `right` strictly anchored at 952.
        let left_shrink_past_min =
            compute_resized_outer_rect(start, HudResizeEdge::Left, 400, 0, constraints);
        assert_eq!(left_shrink_past_min, PhysRect { left: 620, top: 200, right: 952, bottom: 772 });

        let left_grow_past_max =
            compute_resized_outer_rect(start, HudResizeEdge::Left, -400, 0, constraints);
        assert_eq!(left_grow_past_max, PhysRect { left: 380, top: 200, right: 952, bottom: 772 });

        // Dragging TopLeft anchors bottom-right (952, 772).
        let tl = compute_resized_outer_rect(start, HudResizeEdge::TopLeft, -40, -30, constraints);
        assert_eq!(tl, PhysRect { left: 460, top: 170, right: 952, bottom: 772 });

        // Dragging BottomRight anchors top-left (500, 200) and clamps at max.
        let br = compute_resized_outer_rect(start, HudResizeEdge::BottomRight, 500, 500, constraints);
        assert_eq!(br, PhysRect { left: 500, top: 200, right: 1072, bottom: 912 });

        // Work-area clamp prevents visible card from crossing left monitor edge (x = 0 -> outer -16).
        let near_left = PhysRect { left: 20, top: 200, right: 472, bottom: 772 };
        let clamped_left =
            compute_resized_outer_rect(near_left, HudResizeEdge::Left, -100, 0, constraints);
        assert_eq!(clamped_left, PhysRect { left: -16, top: 200, right: 472, bottom: 772 });
    }
}
