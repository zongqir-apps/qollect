//! Pure-Rust zero-dependency 4-state tray icon rasterizer (`16/24/32` px 32-bit BGRA DIB).
//! Produces crisp single-color adaptive icons for Windows 10/11 light and dark taskbars.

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
        Rgba(ch(self.0, dst.0), ch(self.1, dst.1), ch(self.2, dst.2), (out_a * 255.0).round() as u8)
    }
}

fn sdf_round_box(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - (hx - r);
    let qy = (py - cy).abs() - (hy - r);
    let out_d = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let in_d = qx.max(qy).min(0.0);
    out_d + in_d - r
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

    let (base_hex, accent_hex, cutout_hex) = match theme {
        TrayIconTheme::DarkTaskbar => (0xF3F4F6, 0x409CFF, 0x202020),
        TrayIconTheme::LightTaskbar => (0x1F2328, 0x007AFF, 0xF3F3F3),
    };
    let amber_hex = 0xF59E0B;

    let (body_color, body_fill) = match state {
        TrayIconVisualState::Idle | TrayIconVisualState::UpdateAvailable => {
            (Rgba::from_hex(base_hex, 1.0), None)
        }
        TrayIconVisualState::JustCopied => (
            Rgba::from_hex(accent_hex, 1.0),
            Some(Rgba::from_hex(accent_hex, 0.24)),
        ),
        TrayIconVisualState::Paused => (Rgba::from_hex(base_hex, 0.45), None),
    };
    let stroke = (1.35 * scale).max(1.2);
    let cutout_ring = Rgba::from_hex(cutout_hex, 1.0);

    // 1) Clipboard body + top clip tab + inner bars
    for y in 0..s {
        for x in 0..s {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;

            let d_body = sdf_round_box(fx, fy, 8.0 * scale, 8.9 * scale, 5.1 * scale, 5.6 * scale, 1.7 * scale);
            if let Some(fill) = body_fill {
                put_blend(&mut pixels, s, x, y, fill, coverage(d_body));
            }
            let ring_cov = coverage(d_body.abs() - stroke * 0.5);
            put_blend(&mut pixels, s, x, y, body_color, ring_cov);

            // Top clip pill
            let d_clip = sdf_round_box(fx, fy, 8.0 * scale, 3.0 * scale, 2.6 * scale, 1.15 * scale, 0.8 * scale);
            put_blend(&mut pixels, s, x, y, body_color, coverage(d_clip));

            if state == TrayIconVisualState::Paused {
                // Vertical pause double bars
                let d_p1 = sdf_round_box(fx, fy, 6.6 * scale, 9.2 * scale, 0.8 * scale, 2.2 * scale, 0.4 * scale);
                let d_p2 = sdf_round_box(fx, fy, 9.4 * scale, 9.2 * scale, 0.8 * scale, 2.2 * scale, 0.4 * scale);
                put_blend(&mut pixels, s, x, y, body_color, coverage(d_p1).max(coverage(d_p2)));
            } else {
                // Two horizontal clipboard lines
                let d_l1 = sdf_round_box(fx, fy, 8.0 * scale, 7.6 * scale, 2.7 * scale, 0.65 * scale, 0.45 * scale);
                let d_l2 = sdf_round_box(fx, fy, 7.3 * scale, 10.6 * scale, 2.0 * scale, 0.65 * scale, 0.45 * scale);
                put_blend(&mut pixels, s, x, y, body_color, coverage(d_l1).max(coverage(d_l2)));
            }

            // 2) Corner status badge with cutout ring
            let dot_spec = match state {
                TrayIconVisualState::Paused => Some((12.3 * scale, 12.3 * scale, 2.85 * scale, Rgba::from_hex(amber_hex, 1.0))),
                TrayIconVisualState::UpdateAvailable => Some((12.7 * scale, 3.3 * scale, 2.35 * scale, Rgba::from_hex(accent_hex, 1.0))),
                _ => None,
            };
            if let Some((dx, dy, dr, dot_color)) = dot_spec {
                let d = ((fx - dx).powi(2) + (fy - dy).powi(2)).sqrt() - dr;
                let cut_cov = coverage(d - 0.9 * scale);
                put_blend(&mut pixels, s, x, y, cutout_ring, cut_cov);
                put_blend(&mut pixels, s, x, y, dot_color, coverage(d));
            }
        }
    }

    // 3) Pack BITMAPINFOHEADER (40B) + bottom-up BGRA XOR + 4-byte-aligned 1bpp AND mask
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
