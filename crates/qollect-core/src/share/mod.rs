pub mod qr_generator;

pub use qr_generator::generate_qr_png_bytes;

pub const LOCAL_QR_TEXT_LIMIT: usize = 450;

#[derive(Debug, thiserror::Error)]
pub enum ShareError {
    #[error("QR generation failed: {0}")]
    QrGeneration(String),

    #[error("Invalid config: {0}")]
    InvalidConfig(String),
}

/// Prepare a purely offline QR PNG for short text, links, or code snippets.
pub fn prepare_offline_qr(
    content_type: &str,
    content: Option<&str>,
) -> Result<(Vec<u8>, String), ShareError> {
    if !matches!(content_type, "text" | "link" | "code") {
        return Err(ShareError::InvalidConfig(
            "离线二维码仅支持文本或链接".into(),
        ));
    }
    let text = content.unwrap_or("").trim();
    if text.is_empty() {
        return Err(ShareError::InvalidConfig("没有可生成二维码的内容".into()));
    }
    if text.len() > LOCAL_QR_TEXT_LIMIT {
        return Err(ShareError::InvalidConfig(format!(
            "文本超过 {LOCAL_QR_TEXT_LIMIT} 字节离线二维码上限（当前 {} 字节）",
            text.len()
        )));
    }
    let png_bytes = generate_qr_png_bytes(text)?;
    Ok((png_bytes, text.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_offline_qr_for_short_text_and_rejects_oversized_or_media() {
        let (png, text) = prepare_offline_qr("text", Some("hello qollect")).unwrap();
        assert_eq!(text, "hello qollect");
        assert!(png.starts_with(b"\x89PNG"));

        assert!(prepare_offline_qr("image", Some("ignored")).is_err());
        assert!(prepare_offline_qr("file", Some("/tmp/a.txt")).is_err());
        assert!(prepare_offline_qr("text", Some("   ")).is_err());

        let too_long = "a".repeat(LOCAL_QR_TEXT_LIMIT + 1);
        assert!(prepare_offline_qr("text", Some(&too_long)).is_err());
    }
}
