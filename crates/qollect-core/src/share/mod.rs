pub mod config;
pub mod qr_generator;
pub mod relay;
pub mod service;

#[allow(unused_imports)]
pub use config::{S3Config, ShareConfig, ShareProvider};
#[allow(unused_imports)]
pub use qr_generator::{generate_qr_base64, generate_qr_png_bytes};
#[allow(unused_imports)]
pub use relay::{
    lookup_cached_share, test_share_relay_health, upload_encrypted_share, validate_share_relay_url,
    UploadedShareResult, DEFAULT_RELAY_URL,
};
#[allow(unused_imports)]
pub use service::{ShareMethod, ShareResult};

#[derive(Debug, thiserror::Error)]
pub enum ShareError {
    #[error("QR generation failed: {0}")]
    QrGeneration(String),

    #[error("Upload failed: {0}")]
    Upload(String),

    #[error("S3 error: {0}")]
    S3(String),

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Invalid config: {0}")]
    InvalidConfig(String),
}
