//! Pure-Rust zero-dependency 4-state tray icon rasterizer (`16/24/32` px 32-bit BGRA DIB).
//! Mirrors the obsidian brand mark silhouette (chunky rounded card, wide overlapping electric-blue
//! clip tab with slot cutout, and primary/secondary bar hierarchy) on a transparent backdrop so it
//! adapts seamlessly to Windows 10/11 light and dark taskbars.

use super::TrayIconVisualState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayIconTheme {
    DarkTaskbar,
    LightTaskbar,
}

#[derive(Clone, Copy)]
struct Rgba(u8, u8, u8, u8);

impl Rgba {
    fn from_hex(hex: u32, alpha: f32) -> Self {
        let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
        Self(
            ((hex >> 16) & 0xFF) as u8,
            ((hex >> 8) & 0xFF) as u8,
            (hex & 0xFF) as u8,
            a,
        )
    }

    fn lerp_hex(top_hex: u32, bottom_hex: u32, t: f32, alpha: f32) -> Self {
        let f = t.clamp(0.0, 1.0);
        let ch = |shift: u32| -> u8 {
            let a = ((top_hex >> shift) & 0xFF) as f32;
            let b = ((bottom_hex >> shift) & 0xFF) as f32;
            (a + (b - a) * f).round().clamp(0.0, 255.0) as u8
        };
        let alpha_u8 = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
        Self(ch(16), ch(8), ch(0), alpha_u8)
    }

    fn blend_over(self, dst: Rgba) -> Rgba {
        let sa = self.3 as f32 / 255.0;
        let da = dst.3 as f32 / 255.0;
        let out_a = sa + da * (1.0 - sa);
        if out_a <= 1e-4 {
            return Rgba(0, 0, 0, 0);
        }
        let ch = |s: u8, d: u8| -> u8 {
            ((s as f32 * sa + d as f32 * da * (1.0 - sa)) / out_a)
                .round()
                .clamp(0.0, 255.0) as u8
        };
        Rgba(
            ch(self.0, dst.0),
            ch(self.1, dst.1),
            ch(self.2, dst.2),
            (out_a * 255.0).round() as u8,
        )
    }
}

fn sdf_round_box(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - (hx - r);
    let qy = (py - cy).abs() - (hy - r);
    let out_d = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let in_d = qx.max(qy).min(0.0);
    out_d + in_d - r
}

fn sdf_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let (pax, pay) = (px - ax, py - ay);
    let (bax, bay) = (bx - ax, by - ay);
    let denom = bax * bax + bay * bay;
    let h = if denom > 0.0 {
        ((pax * bax + pay * bay) / denom).clamp(0.0, 1.0)
    } else {
        0.0
    };
    ((pax - bax * h).powi(2) + (pay - bay * h).powi(2)).sqrt()
}

fn coverage(dist: f32) -> f32 {
    (0.5 - dist).clamp(0.0, 1.0)
}

fn put_blend(buf: &mut [Rgba], size: usize, x: usize, y: usize, color: Rgba, cov: f32) {
    if cov <= 0.001 || color.3 == 0 {
        return;
    }
    let src = Rgba(color.0, color.1, color.2, ((color.3 as f32) * cov).round() as u8);
    let idx = y * size + x;
    buf[idx] = src.blend_over(buf[idx]);
}

/// Knock out existing pixels to transparent alpha so gaps stay crisp on any Mica/blurred taskbar.
fn punch_alpha(buf: &mut [Rgba], size: usize, x: usize, y: usize, cov: f32) {
    if cov <= 0.001 {
        return;
    }
    let idx = y * size + x;
    let keep = (1.0 - cov).clamp(0.0, 1.0);
    buf[idx].3 = ((buf[idx].3 as f32) * keep).round() as u8;
}

/// Render a 32-bit BGRA icon resource (`BITMAPINFOHEADER` + XOR pixels + 1bpp AND mask)
/// accepted directly by Win32 `CreateIconFromResourceEx`.
pub fn render_tray_icon_dib(
    state: TrayIconVisualState,
    theme: TrayIconTheme,
    size: u32,
) -> Vec<u8> {
    let s = size.max(16) as usize;
    let scale = s as f32 / 16.0;
    let mut pixels = vec![Rgba(0, 0, 0, 0); s * s];

    let (
        card_hex,
        clip_top_hex,
        clip_bot_hex,
        bar1_hex,
        bar2_hex,
        paused_card_hex,
        paused_clip_hex,
        copied_card_top,
        copied_card_bot,
        update_dot_hex,
    ) = match theme {
        TrayIconTheme::DarkTaskbar => (
            0xF4F6F9, // Crisp light card echoing the brand logo's white sheet
            0x4AA3FF, // Vibrant electric-blue clip gradient
            0x147EFF,
            0x1A85FF, // Primary blue bar on light card
            0x9AA6B5, // Secondary cool slate bar
            0x8B949E, // Muted paused card
            0xB0B8C2, // Muted paused clip tab
            0x47A3FF, // JustCopied vivid blue pulse card
            0x0A78F5,
            0x10B981, // Distinct emerald update badge (never merges with blue clip)
        ),
        TrayIconTheme::LightTaskbar => (
            0x252A32, // Deep slate obsidian card echoing logo backdrop
            0x2F92FF, // Rich electric-blue clip gradient
            0x0068E6,
            0x4BA6FF, // Bright sky-blue primary bar for strong contrast on dark card
            0x95A3B5, // Cool silver-slate secondary bar
            0x5C6570, // Muted paused card (clearer contrast on light taskbar)
            0x454D57, // Muted paused clip tab
            0x2589FF, // JustCopied vivid blue pulse card
            0x0066E0,
            0x059669, // Crisp emerald update badge on light taskbar
        ),
    };
    let amber_hex = 0xF59E0B;
    let white = Rgba::from_hex(0xFFFFFF, 1.0);

    // Clip tab sits cleanly across the top edge of the chunky rounded card (matching brand logo).
    // Coordinates align cleanly to 16px integer edges so 100% DPI taskbars stay razor-sharp.
    let (card_cx, card_cy, card_hx, card_hy, card_r) = (8.0, 9.5, 5.0, 5.5, 1.8);
    let (clip_cx, clip_cy, clip_hx, clip_hy, clip_r) = (8.0, 3.0, 3.0, 2.0, 0.95);
    let (slot_cy, slot_hx, slot_hy, slot_r) = (2.5, 1.5, 0.48, 0.4);
    let clip_gap = 0.48 * scale;

    for y in 0..s {
        for x in 0..s {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;

            let d_card = sdf_round_box(
                fx,
                fy,
                card_cx * scale,
                card_cy * scale,
                card_hx * scale,
                card_hy * scale,
                card_r * scale,
            );
            let d_clip = sdf_round_box(
                fx,
                fy,
                clip_cx * scale,
                clip_cy * scale,
                clip_hx * scale,
                clip_hy * scale,
                clip_r * scale,
            );
            let d_slot = sdf_round_box(
                fx,
                fy,
                clip_cx * scale,
                slot_cy * scale,
                slot_hx * scale,
                slot_hy * scale,
                slot_r * scale,
            );

            // 1) Solid clipboard card body
            let card_color = match state {
                TrayIconVisualState::Idle | TrayIconVisualState::UpdateAvailable => {
                    Rgba::from_hex(card_hex, 1.0)
                }
                TrayIconVisualState::JustCopied => {
                    let t = (fy / scale - (card_cy - card_hy)) / (card_hy * 2.0);
                    Rgba::lerp_hex(copied_card_top, copied_card_bot, t, 1.0)
                }
                TrayIconVisualState::Paused => Rgba::from_hex(
                    paused_card_hex,
                    if theme == TrayIconTheme::LightTaskbar { 0.68 } else { 0.60 },
                ),
            };
            put_blend(&mut pixels, s, x, y, card_color, coverage(d_card));

            // 2) Inner glyphs: distinct per state for instant 16px recognition
            match state {
                TrayIconVisualState::Paused => {
                    // Two crisp vertical pause bars punched through the dimmed card
                    let d_p1 = sdf_round_box(
                        fx,
                        fy,
                        6.45 * scale,
                        9.6 * scale,
                        0.85 * scale,
                        2.35 * scale,
                        0.45 * scale,
                    );
                    let d_p2 = sdf_round_box(
                        fx,
                        fy,
                        9.55 * scale,
                        9.6 * scale,
                        0.85 * scale,
                        2.35 * scale,
                        0.45 * scale,
                    );
                    punch_alpha(&mut pixels, s, x, y, coverage(d_p1).max(coverage(d_p2)));
                }
                TrayIconVisualState::JustCopied => {
                    // Bold white checkmark centered inside the electric-blue card
                    let d_ck1 = sdf_segment(
                        fx,
                        fy,
                        5.25 * scale,
                        9.65 * scale,
                        7.15 * scale,
                        11.55 * scale,
                    );
                    let d_ck2 = sdf_segment(
                        fx,
                        fy,
                        7.15 * scale,
                        11.55 * scale,
                        10.95 * scale,
                        7.55 * scale,
                    );
                    let d_ck = d_ck1.min(d_ck2) - 0.85 * scale;
                    put_blend(&mut pixels, s, x, y, white, coverage(d_ck));
                }
                TrayIconVisualState::Idle | TrayIconVisualState::UpdateAvailable => {
                    // Primary longer blue bar + secondary shorter slate bar (integer-aligned at 16px)
                    let d_b1 = sdf_round_box(
                        fx,
                        fy,
                        8.0 * scale,
                        8.5 * scale,
                        3.0 * scale,
                        0.72 * scale,
                        0.55 * scale,
                    );
                    let d_b2 = sdf_round_box(
                        fx,
                        fy,
                        7.0 * scale,
                        11.5 * scale,
                        2.0 * scale,
                        0.72 * scale,
                        0.55 * scale,
                    );
                    put_blend(&mut pixels, s, x, y, Rgba::from_hex(bar1_hex, 1.0), coverage(d_b1));
                    put_blend(&mut pixels, s, x, y, Rgba::from_hex(bar2_hex, 1.0), coverage(d_b2));
                }
            }

            // 3) Punch transparent gap around the overlapping clip tab, then paint the tab + slot
            punch_alpha(&mut pixels, s, x, y, coverage(d_clip - clip_gap));
            let clip_t = (fy / scale - (clip_cy - clip_hy)) / (clip_hy * 2.0);
            let clip_color = match state {
                TrayIconVisualState::Idle | TrayIconVisualState::UpdateAvailable => {
                    Rgba::lerp_hex(clip_top_hex, clip_bot_hex, clip_t, 1.0)
                }
                TrayIconVisualState::JustCopied => {
                    Rgba::lerp_hex(copied_card_top, copied_card_bot, clip_t, 1.0)
                }
                TrayIconVisualState::Paused => Rgba::from_hex(paused_clip_hex, 0.72),
            };
            put_blend(&mut pixels, s, x, y, clip_color, coverage(d_clip));
            if state == TrayIconVisualState::Paused {
                punch_alpha(&mut pixels, s, x, y, coverage(d_slot));
            } else {
                put_blend(&mut pixels, s, x, y, white, coverage(d_slot));
            }

            // 4) Corner status badge with true transparent cutout ring
            let dot_spec = match state {
                TrayIconVisualState::Paused => {
                    Some((12.6 * scale, 12.6 * scale, 2.55 * scale, Rgba::from_hex(amber_hex, 1.0)))
                }
                TrayIconVisualState::UpdateAvailable => {
                    Some((12.8 * scale, 12.8 * scale, 2.2 * scale, Rgba::from_hex(update_dot_hex, 1.0)))
                }
                _ => None,
            };
            if let Some((dx, dy, dr, dot_color)) = dot_spec {
                let d = ((fx - dx).powi(2) + (fy - dy).powi(2)).sqrt() - dr;
                punch_alpha(&mut pixels, s, x, y, coverage(d - 0.85 * scale));
                put_blend(&mut pixels, s, x, y, dot_color, coverage(d));
            }
        }
    }

    // 5) Pack BITMAPINFOHEADER (40B) + bottom-up BGRA XOR + 4-byte-aligned 1bpp AND mask
    let xor_len = s * s * 4;
    let mask_row_bytes = ((s + 31) / 32) * 4;
    let and_len = mask_row_bytes * s;
    let mut dib = Vec::with_capacity(40 + xor_len + and_len);

    dib.extend_from_slice(&40u32.to_le_bytes()); // biSize
    dib.extend_from_slice(&(s as i32).to_le_bytes()); // biWidth
    dib.extend_from_slice(&((s * 2) as i32).to_le_bytes()); // biHeight (XOR + AND)
    dib.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
    dib.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
    dib.extend_from_slice(&0u32.to_le_bytes()); // biCompression (BI_RGB)
    dib.extend_from_slice(&(xor_len as u32).to_le_bytes()); // biSizeImage
    dib.extend_from_slice(&0i32.to_le_bytes());
    dib.extend_from_slice(&0i32.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());

    for y in (0..s).rev() {
        for x in 0..s {
            let p = pixels[y * s + x];
            dib.push(p.2); // B
            dib.push(p.1); // G
            dib.push(p.0); // R
            dib.push(p.3); // A
        }
    }
    dib.resize(40 + xor_len + and_len, 0u8);
    dib
}
