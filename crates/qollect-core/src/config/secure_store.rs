#[cfg(target_os = "windows")]
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const LEGACY_KEY_FILE_NAME: &str = "config.master.key";
const LEGACY_ENVELOPE_MARKER: &str = "qollect-sealed-v1";
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
const DPAPI_ENVELOPE_MARKER: &str = "qollect-dpapi-v2";

static AUTHORITATIVE_APP_DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Initialize secure store with authoritative app data directory.
pub fn init_secure_store(app_dir: &Path) {
    let _ = AUTHORITATIVE_APP_DATA_DIR.set(app_dir.to_path_buf());
}

/// Return the authoritative application data directory.
pub fn authoritative_app_data_dir() -> PathBuf {
    if let Some(dir) = AUTHORITATIVE_APP_DATA_DIR.get() {
        return dir.clone();
    }
    legacy_app_data_dir()
}

/// Delete any leftover legacy `config.master.key` file during full data reset.
pub fn purge_master_key() -> Result<(), String> {
    let key_path = authoritative_app_data_dir().join(LEGACY_KEY_FILE_NAME);
    if key_path.exists() {
        fs::remove_file(&key_path).map_err(|e| format!("删除旧主密钥失败: {}", e))?;
    }
    let legacy_key_path = legacy_app_data_dir().join(LEGACY_KEY_FILE_NAME);
    if legacy_key_path != key_path && legacy_key_path.exists() {
        let _ = fs::remove_file(&legacy_key_path);
    }
    Ok(())
}

#[derive(Debug, Serialize, Deserialize)]
struct SealedEnvelope {
    marker: String,
    #[serde(default)]
    data: String,
}

fn legacy_app_data_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        let appdata = std::env::var("APPDATA").unwrap_or_else(|_| ".".to_string());
        PathBuf::from(appdata).join("com.qollect.clipboard")
    }
    #[cfg(target_os = "linux")]
    {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
        PathBuf::from(home).join(".local/share/com.qollect.clipboard")
    }
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
        PathBuf::from(home).join("Library/Application Support/com.qollect.clipboard")
    }
}

#[cfg(target_os = "windows")]
fn dpapi_protect(plaintext: &[u8]) -> Result<Vec<u8>, String> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(plaintext.len()).map_err(|_| "配置过长".to_string())?,
        pbData: plaintext.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(
            &in_blob,
            PCWSTR::null(),
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .map_err(|e| format!("DPAPI 加密失败: {e}"))?;
        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let encrypted = slice.to_vec();
        let _ = LocalFree(Some(HLOCAL(out_blob.pbData as *mut core::ffi::c_void)));
        Ok(encrypted)
    }
}

#[cfg(target_os = "windows")]
fn dpapi_unprotect(ciphertext: &[u8]) -> Result<Vec<u8>, String> {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(ciphertext.len()).map_err(|_| "密文过长".to_string())?,
        pbData: ciphertext.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(
            &in_blob,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .map_err(|e| format!("DPAPI 解密失败: {e}"))?;
        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let plain = slice.to_vec();
        let _ = LocalFree(Some(HLOCAL(out_blob.pbData as *mut core::ffi::c_void)));
        Ok(plain)
    }
}

/// Seal sensitive JSON using OS-native Windows DPAPI (`CryptProtectData`).
/// On non-Windows platforms (dev/test), stores plaintext honestly without fake local-key crypto.
pub fn seal_json(plain_json: &str) -> Result<String, String> {
    #[cfg(target_os = "windows")]
    {
        let encrypted = dpapi_protect(plain_json.as_bytes())?;
        let envelope = SealedEnvelope {
            marker: DPAPI_ENVELOPE_MARKER.to_string(),
            data: STANDARD.encode(encrypted),
        };
        serde_json::to_string(&envelope).map_err(|e| format!("序列化密封数据失败: {e}"))
    }
    #[cfg(not(target_os = "windows"))]
    {
        Ok(plain_json.to_string())
    }
}

/// Unseal stored configuration JSON.
/// Returns `Ok(None)` for plaintext JSON, `Ok(Some(plain))` for valid DPAPI envelopes,
/// and `Err(...)` for retired `qollect-sealed-v1` envelopes or unreadable DPAPI blobs.
pub fn unseal_json(stored: &str) -> Result<Option<String>, String> {
    let Ok(envelope) = serde_json::from_str::<SealedEnvelope>(stored) else {
        return Ok(None);
    };

    if envelope.marker == LEGACY_ENVELOPE_MARKER {
        return Err("legacy_sealed_v1_migrated".to_string());
    }

    if envelope.marker != DPAPI_ENVELOPE_MARKER {
        return Ok(None);
    }

    #[cfg(target_os = "windows")]
    {
        let bytes = STANDARD
            .decode(envelope.data.trim())
            .map_err(|e| format!("解析 DPAPI 数据失败: {e}"))?;
        let plain = dpapi_unprotect(&bytes)?;
        let text = String::from_utf8(plain).map_err(|e| format!("UTF-8 解码失败: {e}"))?;
        Ok(Some(text))
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("dpapi_envelope_unavailable_on_non_windows".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plaintext_returns_none_and_legacy_envelope_errors_gracefully() {
        assert_eq!(unseal_json(r#"{"enabled":true}"#).unwrap(), None);
        let legacy = r#"{"marker":"qollect-sealed-v1","nonce":"abc","ciphertext":"xyz"}"#;
        assert!(unseal_json(legacy).is_err());
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn non_windows_passthrough_is_transparent_and_dpapi_envelope_errors_gracefully() {
        let raw = r#"{"api_key":"demo"}"#;
        assert_eq!(seal_json(raw).unwrap(), raw);
        let dpapi = r#"{"marker":"qollect-dpapi-v2","data":"AAAA"}"#;
        assert!(unseal_json(dpapi).is_err());
    }
}
