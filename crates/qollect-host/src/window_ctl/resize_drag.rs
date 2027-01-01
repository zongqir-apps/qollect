//! UI-thread Win32 8-direction interactive drag-resize state machine for the transparent
//! GPU-rounded `WindowKind::PopUp` HUD (zero `WS_THICKFRAME`, zero DWM frame mutation).

use std::cell::Cell;
use std::mem::size_of;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, SetCapture, VK_LBUTTON,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetWindowRect, LoadCursorW, SetCursor, SetWindowPos, HTTRANSPARENT,
    IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER,
};

use super::geometry::{
    compute_resized_outer_rect, hit_test_rounded_hud_frame, hud_shadow_pad_phys,
    outer_to_visual_origin, HudHitFrame, HudHitZone, HudResizeConstraints, HudResizeEdge,
    PhysRect, HUD_CORNER_RADIUS_DIP, HUD_MINI_CORNER_RADIUS_DIP, HUD_RESIZE_CORNER_SPAN_DIP,
    HUD_RESIZE_INNER_GRIP_DIP, HUD_RESIZE_OUTER_GRIP_DIP,
};
use super::runtime::HUD_RUNTIME;

#[derive(Debug, Clone, Copy)]
struct ActiveResizeDrag {
    edge: HudResizeEdge,
    start_cursor_x: i32,
    start_cursor_y: i32,
    start_rect: PhysRect,
    last_rect: PhysRect,
    constraints: HudResizeConstraints,
    scale: f32,
}

thread_local! {
    static ACTIVE_DRAG: Cell<Option<ActiveResizeDrag>> = const { Cell::new(None) };
}

fn edge_cursor_id(edge: HudResizeEdge) -> PCWSTR {
    match edge {
        HudResizeEdge::Left | HudResizeEdge::Right => IDC_SIZEWE,
        HudResizeEdge::Top | HudResizeEdge::Bottom => IDC_SIZENS,
        HudResizeEdge::TopLeft | HudResizeEdge::BottomRight => IDC_SIZENWSE,
        HudResizeEdge::TopRight | HudResizeEdge::BottomLeft => IDC_SIZENESW,
    }
}

unsafe fn apply_edge_cursor(edge: HudResizeEdge) {
    if let Ok(cursor) = LoadCursorW(None, edge_cursor_id(edge)) {
        let _ = SetCursor(Some(cursor));
    }
}

/// Handle `WM_NCHITTEST` on the transparent PopUp HUD:
/// - Outer shadow margin -> `Some(HTTRANSPARENT)` (click pass-through);
/// - 8-direction rounded border ring -> `Some(HTLEFT..HTBOTTOMRIGHT)`;
/// - Card interior -> `None` (delegate to GPUI for client / `HTCAPTION` titlebar drag).
pub(super) unsafe fn handle_nchittest(hwnd: HWND, lparam: LPARAM) -> Option<LRESULT> {
    let mut wr = RECT::default();
    if GetWindowRect(hwnd, &mut wr).is_err() {
        return None;
    }
    let sx = (lparam.0 & 0xFFFF) as i16 as i32;
    let sy = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
    let outer_w = (wr.right - wr.left).max(0);
    let outer_h = (wr.bottom - wr.top).max(0);
    let scale = (GetDpiForWindow(hwnd).max(96) as f32 / 96.0).clamp(1.0, 4.0);
    let pad = hud_shadow_pad_phys(scale);
    let logical_card_w = ((outer_w - pad.saturating_mul(2)).max(0) as f32) / scale;
    let r_dip = if logical_card_w < 380.0 {
        HUD_MINI_CORNER_RADIUS_DIP
    } else {
        HUD_CORNER_RADIUS_DIP
    };
    let frame = HudHitFrame {
        outer_w,
        outer_h,
        shadow_pad: pad,
        corner_r: (r_dip * scale).round() as i32,
        outer_grip: (HUD_RESIZE_OUTER_GRIP_DIP * scale).round() as i32,
        inner_grip: (HUD_RESIZE_INNER_GRIP_DIP * scale).round() as i32,
        corner_span: (HUD_RESIZE_CORNER_SPAN_DIP * scale).round() as i32,
    };
    match hit_test_rounded_hud_frame(sx - wr.left, sy - wr.top, frame) {
        HudHitZone::Transparent => Some(LRESULT(HTTRANSPARENT as isize)),
        HudHitZone::Resize(edge) => Some(LRESULT(edge.win32_ht_code() as isize)),
        HudHitZone::Client => None,
    }
}

/// Handle `WM_SETCURSOR` so all 8 resize edges always display native OS resize arrows
/// even though the `WindowKind::PopUp` HWND carries zero `WS_THICKFRAME`.
pub(super) unsafe fn handle_setcursor(lparam: LPARAM) -> Option<LRESULT> {
    if let Some(drag) = ACTIVE_DRAG.get() {
        apply_edge_cursor(drag.edge);
        return Some(LRESULT(1));
    }
    let hit_code = (lparam.0 & 0xFFFF) as u32;
    if let Some(edge) = HudResizeEdge::from_win32_ht_code(hit_code) {
        apply_edge_cursor(edge);
        return Some(LRESULT(1));
    }
    None
}

/// Begin an 8-direction drag-resize when left button presses on a resize border (`WM_NCLBUTTONDOWN`).
pub(super) unsafe fn handle_nclbuttondown(hwnd: HWND, wparam: WPARAM) -> Option<LRESULT> {
    let edge = HudResizeEdge::from_win32_ht_code(wparam.0 as u32)?;
    let mut wr = RECT::default();
    let mut pt = POINT::default();
    if GetWindowRect(hwnd, &mut wr).is_err() || GetCursorPos(&mut pt).is_err() {
        return Some(LRESULT(0));
    }
    let scale = (GetDpiForWindow(hwnd).max(96) as f32 / 96.0).clamp(1.0, 4.0);
    let pad = hud_shadow_pad_phys(scale);
    let pad2 = pad.saturating_mul(2);
    let logical_bounds = HUD_RUNTIME.placement.lock().resize_bounds;

    let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
    let mut mi = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let work_area = if !monitor.is_invalid() && GetMonitorInfoW(monitor, &mut mi).as_bool() {
        PhysRect {
            left: mi.rcWork.left,
            top: mi.rcWork.top,
            right: mi.rcWork.right,
            bottom: mi.rcWork.bottom,
        }
    } else {
        PhysRect {
            left: i32::MIN / 4,
            top: i32::MIN / 4,
            right: i32::MAX / 4,
            bottom: i32::MAX / 4,
        }
    };

    let min_outer_w = ((logical_bounds.min_w as f32) * scale).ceil() as i32 + pad2;
    let min_outer_h = ((logical_bounds.min_h as f32) * scale).ceil() as i32 + pad2;
    let max_outer_w = (((logical_bounds.max_w as f32) * scale).floor() as i32 + pad2).max(min_outer_w);
    let max_outer_h = (((logical_bounds.max_h as f32) * scale).floor() as i32 + pad2).max(min_outer_h);

    let start_rect = PhysRect {
        left: wr.left,
        top: wr.top,
        right: wr.right,
        bottom: wr.bottom,
    };
    ACTIVE_DRAG.set(Some(ActiveResizeDrag {
        edge,
        start_cursor_x: pt.x,
        start_cursor_y: pt.y,
        start_rect,
        last_rect: start_rect,
        constraints: HudResizeConstraints {
            min_outer_w,
            min_outer_h,
            max_outer_w,
            max_outer_h,
            work_area,
            shadow_pad: pad,
        },
        scale,
    }));
    HUD_RUNTIME.lifecycle.lock().set_in_size_move(true);
    let _ = SetCapture(hwnd);
    apply_edge_cursor(edge);
    Some(LRESULT(0))
}

/// Swallow double-clicks on resize edges so they never fall through to OS maximize/default behavior.
pub(super) fn handle_nclbuttondblclk(wparam: WPARAM) -> Option<LRESULT> {
    HudResizeEdge::from_win32_ht_code(wparam.0 as u32).map(|_| LRESULT(0))
}

/// Drive live `SetWindowPos` updates during an active border drag (`WM_MOUSEMOVE`).
pub(super) unsafe fn handle_mousemove(hwnd: HWND) -> Option<LRESULT> {
    let mut drag = ACTIVE_DRAG.get()?;
    if (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) == 0 {
        finish_drag(hwnd, true);
        return Some(LRESULT(0));
    }
    apply_edge_cursor(drag.edge);
    let mut pt = POINT::default();
    if GetCursorPos(&mut pt).is_err() {
        return Some(LRESULT(0));
    }
    let next = compute_resized_outer_rect(
        drag.start_rect,
        drag.edge,
        pt.x.saturating_sub(drag.start_cursor_x),
        pt.y.saturating_sub(drag.start_cursor_y),
        drag.constraints,
    );
    if next != drag.last_rect {
        let origin_unchanged = next.left == drag.last_rect.left && next.top == drag.last_rect.top;
        drag.last_rect = next;
        ACTIVE_DRAG.set(Some(drag));
        let mut flags = SWP_NOZORDER | SWP_NOACTIVATE;
        if origin_unchanged {
            flags |= SWP_NOMOVE;
        }
        let _ = SetWindowPos(
            hwnd,
            None,
            next.left,
            next.top,
            (next.right - next.left).max(1),
            (next.bottom - next.top).max(1),
            flags,
        );
    }
    Some(LRESULT(0))
}

/// Finish an active resize drag on `WM_LBUTTONUP`.
pub(super) unsafe fn handle_lbuttonup(hwnd: HWND) -> Option<LRESULT> {
    ACTIVE_DRAG.get()?;
    finish_drag(hwnd, true);
    Some(LRESULT(0))
}

/// Abort/finalize an active resize drag on `WM_CAPTURECHANGED`, `WM_CANCELMODE`, deactivation,
/// hide, or destroy so mouse capture and `in_size_move` never leak.
pub(super) unsafe fn finish_drag(hwnd: HWND, release_capture: bool) {
    let Some(drag) = ACTIVE_DRAG.take() else {
        return;
    };
    if release_capture {
        let _ = ReleaseCapture();
    }
    let mut wr = RECT::default();
    let final_geom = if GetWindowRect(hwnd, &mut wr).is_ok() {
        let pad = drag.constraints.shadow_pad;
        let pad2 = pad.saturating_mul(2);
        let (vis_x, vis_y) = outer_to_visual_origin(wr.left, wr.top, pad);
        let vis_w_phys = (wr.right - wr.left).saturating_sub(pad2).max(1);
        let vis_h_phys = (wr.bottom - wr.top).saturating_sub(pad2).max(1);
        let vis_w_logical = ((vis_w_phys as f32) / drag.scale).round() as i32;
        let vis_h_logical = ((vis_h_phys as f32) / drag.scale).round() as i32;
        Some((vis_x, vis_y, vis_w_logical, vis_h_logical))
    } else {
        None
    };

    {
        let mut st = HUD_RUNTIME.lifecycle.lock();
        st.set_in_size_move(false);
        if let Some((_, _, lw, lh)) = final_geom {
            st.set_target_logical_size(lw, lh);
        }
    }
    if let Some((vis_x, vis_y, _, _)) = final_geom {
        super::record_last_hud_position(vis_x, vis_y);
    }
}
