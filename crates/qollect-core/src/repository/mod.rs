pub mod clipboard_repo;
pub mod config_repo;
pub mod filter_sql;

use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::Duration;

const SQLITE_MAGIC: &[u8; 16] = b"SQLite format 3\0";
const LEGACY_QOLLECT_MAGIC: &[u8; 16] = b"QOLLECT_DB\0\0\0\0\0\0";
const HEADER_RECOVERY_MAX_ATTEMPTS: usize = 5;
const HEADER_RECOVERY_BASE_DELAY_MS: u64 = 60;

/// One-way recovery for legacy databases whose first 16 bytes were rewritten to `QOLLECT_DB\0...`
/// on shutdown by older builds. Standard SQLite files are left completely untouched.
pub fn restore_legacy_obfuscated_sqlite_header(db_path: &Path) -> Result<(), String> {
    if !db_path.exists() {
        return Ok(());
    }

    let mut last_err = String::new();
    for attempt in 1..=HEADER_RECOVERY_MAX_ATTEMPTS {
        let step_result: Result<(), std::io::Error> = (|| {
            let mut f = OpenOptions::new().read(true).write(true).open(db_path)?;
            let mut header = [0u8; 16];
            match f.read_exact(&mut header) {
                Ok(()) => {
                    if &header == LEGACY_QOLLECT_MAGIC {
                        f.seek(SeekFrom::Start(0))?;
                        f.write_all(SQLITE_MAGIC)?;
                        f.sync_data()?;
                    }
                    Ok(())
                }
                Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => Ok(()),
                Err(e) => Err(e),
            }
        })();

        match step_result {
            Ok(()) => return Ok(()),
            Err(e) => {
                last_err = e.to_string();
                if attempt < HEADER_RECOVERY_MAX_ATTEMPTS {
                    std::thread::sleep(Duration::from_millis(
                        HEADER_RECOVERY_BASE_DELAY_MS * attempt as u64,
                    ));
                }
            }
        }
    }

    Err(format!(
        "[DB:restore_legacy_header] failed after {} attempts on {:?}: {}",
        HEADER_RECOVERY_MAX_ATTEMPTS, db_path, last_err
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_legacy_qollect_header_once_and_is_idempotent() {
        let path =
            std::env::temp_dir().join(format!("qollect_legacy_hdr_{}.db", uuid::Uuid::new_v4()));
        let mut raw = Vec::from(&LEGACY_QOLLECT_MAGIC[..]);
        raw.extend_from_slice(b"sqlite-payload-bytes");
        std::fs::write(&path, &raw).unwrap();

        restore_legacy_obfuscated_sqlite_header(&path).unwrap();
        let restored = std::fs::read(&path).unwrap();
        assert_eq!(&restored[..16], SQLITE_MAGIC);
        assert_eq!(&restored[16..], b"sqlite-payload-bytes");

        restore_legacy_obfuscated_sqlite_header(&path).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), restored);

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn leaves_standard_sqlite_header_and_missing_or_short_files_untouched() {
        let missing =
            std::env::temp_dir().join(format!("qollect_missing_hdr_{}.db", uuid::Uuid::new_v4()));
        assert!(restore_legacy_obfuscated_sqlite_header(&missing).is_ok());

        let short =
            std::env::temp_dir().join(format!("qollect_short_hdr_{}.db", uuid::Uuid::new_v4()));
        std::fs::write(&short, b"short").unwrap();
        assert!(restore_legacy_obfuscated_sqlite_header(&short).is_ok());
        assert_eq!(std::fs::read(&short).unwrap(), b"short");
        let _ = std::fs::remove_file(&short);

        let standard =
            std::env::temp_dir().join(format!("qollect_std_hdr_{}.db", uuid::Uuid::new_v4()));
        let mut content = Vec::from(&SQLITE_MAGIC[..]);
        content.extend_from_slice(b"unchanged");
        std::fs::write(&standard, &content).unwrap();
        restore_legacy_obfuscated_sqlite_header(&standard).unwrap();
        assert_eq!(std::fs::read(&standard).unwrap(), content);
        let _ = std::fs::remove_file(&standard);
    }
}
