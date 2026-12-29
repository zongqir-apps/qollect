use crate::share::ShareError;
use image::{GrayImage, Luma};
use qrcode::{EcLevel, QrCode};

const QR_ERROR_CORRECTION_LEVEL: EcLevel = EcLevel::L;

fn build_qr_code(content: &str) -> Result<QrCode, ShareError> {
    QrCode::with_error_correction_level(content.as_bytes(), QR_ERROR_CORRECTION_LEVEL)
        .map_err(|e| ShareError::QrGeneration(e.to_string()))
}

/// Generate a crisp PNG-encoded QR code as raw bytes for native GPUI rendering.
pub fn generate_qr_png_bytes(content: &str) -> Result<Vec<u8>, ShareError> {
    let code = build_qr_code(content)?;
    let img: GrayImage = code
        .render::<Luma<u8>>()
        .quiet_zone(true)
        .module_dimensions(8, 8)
        .build();

    let mut png_bytes: Vec<u8> = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(&mut png_bytes);
    image::ImageEncoder::write_image(
        encoder,
        img.as_raw(),
        img.width(),
        img.height(),
        image::ExtendedColorType::L8,
    )
    .map_err(|e| ShareError::QrGeneration(e.to_string()))?;

    Ok(png_bytes)
}

#[cfg(test)]
mod tests {
    use super::generate_qr_png_bytes;

    #[test]
    fn generates_qr_png_for_ascii_and_utf8_text() {
        let ascii = generate_qr_png_bytes("quick-share-text").expect("ascii qr");
        assert!(ascii.starts_with(b"\x89PNG"));

        let utf8 = generate_qr_png_bytes("\u{4e2d}\u{6587}\u{6d4b}\u{8bd5}\u{1f680}")
            .expect("utf8 qr");
        assert!(utf8.starts_with(b"\x89PNG"));
    }
}
