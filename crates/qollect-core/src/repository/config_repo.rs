use crate::ai::AIConfig;
use crate::config::secure_store::{seal_json, unseal_json};
use crate::config::CollectorConfig;
use crate::config::GeneralConfig;
use crate::email::EmailRelayConfig;
use crate::ocr::OcrConfig;
use crate::share::ShareRelayConfig;
use serde::Serialize;
use sqlx::SqlitePool;

/// 配置仓库，负责持久化应用配置
pub struct ConfigRepository {
    pool: SqlitePool,
    general_config_lock: tokio::sync::Mutex<()>,
    collector_config_lock: tokio::sync::Mutex<()>,
}

fn decode_storage_error(message: String) -> sqlx::Error {
    sqlx::Error::Decode(Box::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        message,
    )))
}

fn encode_storage_error(message: String) -> sqlx::Error {
    sqlx::Error::Encode(Box::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        message,
    )))
}

fn decode_config_value_with_status(
    value: &str,
    sensitive: bool,
) -> Result<(String, bool), sqlx::Error> {
    if !sensitive {
        return Ok((value.to_string(), false));
    }
    match unseal_json(value).map_err(decode_storage_error)? {
        Some(plain) => Ok((plain, false)),
        None => Ok((value.to_string(), true)),
    }
}

fn decode_config_value(value: &str, sensitive: bool) -> Result<String, sqlx::Error> {
    decode_config_value_with_status(value, sensitive).map(|(plain, _)| plain)
}

fn encode_config_value<T: Serialize>(config: &T, sensitive: bool) -> Result<String, sqlx::Error> {
    let plain = serde_json::to_string(config).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
    if !sensitive {
        return Ok(plain);
    }
    seal_json(&plain).map_err(encode_storage_error)
}

impl ConfigRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self {
            pool,
            general_config_lock: tokio::sync::Mutex::new(()),
            collector_config_lock: tokio::sync::Mutex::new(()),
        }
    }

    pub async fn lock_general_config(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.general_config_lock.lock().await
    }

    /// 初始化配置表
    pub async fn init_table(&self) -> Result<(), sqlx::Error> {
        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS app_config (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            )
            "#,
        )
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    /// Load a raw JSON/text value stored under `key` in `app_config` (no encryption envelope).
    pub async fn load_raw_config_value(&self, key: &str) -> Result<Option<String>, sqlx::Error> {
        let row: Option<(String,)> =
            sqlx::query_as("SELECT value FROM app_config WHERE key = ?")
                .bind(key)
                .fetch_optional(&self.pool)
                .await?;
        Ok(row.map(|(v,)| v))
    }

    /// Save a raw JSON/text value under `key` in `app_config` (no encryption envelope).
    pub async fn save_raw_config_value(&self, key: &str, value: &str) -> Result<(), sqlx::Error> {
        let now = chrono::Utc::now().timestamp();
        sqlx::query(
            r#"
            INSERT INTO app_config (key, value, updated_at)
            VALUES (?, ?, ?)
            ON CONFLICT(key) DO UPDATE SET value = ?, updated_at = ?
            "#,
        )
        .bind(key)
        .bind(value)
        .bind(now)
        .bind(value)
        .bind(now)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// 保存 AI 配置
    pub async fn save_ai_config(&self, config: &AIConfig) -> Result<(), sqlx::Error> {
        let value = encode_config_value(config, true)?;
        let now = chrono::Utc::now().timestamp();

        sqlx::query(
            r#"
            INSERT INTO app_config (key, value, updated_at)
            VALUES ('ai_config', ?, ?)
            ON CONFLICT(key) DO UPDATE SET value = ?, updated_at = ?
            "#,
        )
        .bind(&value)
        .bind(now)
        .bind(&value)
        .bind(now)
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    /// 加载 AI 配置（遇到已退役的 `qollect-sealed-v1` 伪加密信封时优雅降级返回 `Ok(None)`）
    pub async fn load_ai_config(&self) -> Result<Option<AIConfig>, sqlx::Error> {
        let row: Option<(String,)> =
            sqlx::query_as("SELECT value FROM app_config WHERE key = 'ai_config'")
                .fetch_optional(&self.pool)
                .await?;

        if let Some((value,)) = row {
            let (decoded_value, was_plaintext) = match decode_config_value_with_status(&value, true) {
                Ok(pair) => pair,
                Err(err) => {
                    eprintln!(
                        "[ConfigRepo] Unable to unseal legacy ai_config ({}), falling back to default",
                        err
                    );
                    return Ok(None);
                }
            };
            if let Ok(config) = serde_json::from_str::<AIConfig>(&decoded_value) {
                if was_plaintext {
                    let _ = self.save_ai_config(&config).await;
                }
                return Ok(Some(config));
            }
            match AIConfig::from_legacy(&decoded_value) {
                Ok(config) => {
                    let _ = self.save_ai_config(&config).await;
                    Ok(Some(config))
                }
                Err(e) => {
                    eprintln!("解析 AI 配置失败: {}", e);
                    Ok(None)
                }
            }
        } else {
            Ok(None)
        }
    }

    /// 保存 OCR 配置（含可选独立 AI 视觉 API Key，使用系统安全凭据封装）
    pub async fn save_ocr_config(&self, config: &OcrConfig) -> Result<(), sqlx::Error> {
        let value = encode_config_value(config, true)?;
        let now = chrono::Utc::now().timestamp();

        sqlx::query(
            r#"
            INSERT INTO app_config (key, value, updated_at)
            VALUES ('ocr_config', ?, ?)
            ON CONFLICT(key) DO UPDATE SET value = ?, updated_at = ?
            "#,
        )
        .bind(&value)
        .bind(now)
        .bind(&value)
        .bind(now)
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    /// 加载 OCR 配置（兼容历史明文或加密信封，遇到明文自动静默重封装）
    pub async fn load_ocr_config(&self) -> Result<Option<OcrConfig>, sqlx::Error> {
        let row: Option<(String,)> =
            sqlx::query_as("SELECT value FROM app_config WHERE key = 'ocr_config'")
                .fetch_optional(&self.pool)
                .await?;

        if let Some((value,)) = row {
            let (decoded_value, was_plaintext) = match decode_config_value_with_status(&value, true) {
                Ok(pair) => pair,
                Err(err) => {
                    eprintln!(
                        "[ConfigRepo] Unable to unseal legacy ocr_config ({}), falling back to default native OCR",
                        err
                    );
                    return Ok(None);
                }
            };
            match serde_json::from_str::<OcrConfig>(&decoded_value) {
                Ok(config) => {
                    if was_plaintext {
                        let _ = self.save_ocr_config(&config).await;
                    }
                    Ok(Some(config))
                }
                Err(e) => {
                    eprintln!("解析 OCR 配置失败: {}", e);
                    Ok(None)
                }
            }
        } else {
            Ok(None)
        }
    }

    /// 保存通用配置
    pub async fn save_general_config(&self, config: &GeneralConfig) -> Result<(), sqlx::Error> {
        let value = encode_config_value(config, false)?;
        let now = chrono::Utc::now().timestamp();

        sqlx::query(
            r#"
            INSERT INTO app_config (key, value, updated_at)
            VALUES ('general_config', ?, ?)
            ON CONFLICT(key) DO UPDATE SET value = ?, updated_at = ?
            "#,
        )
        .bind(&value)
        .bind(now)
        .bind(&value)
        .bind(now)
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    /// Load general config
    pub async fn load_general_config(&self) -> Result<Option<GeneralConfig>, sqlx::Error> {
        let row: Option<(String,)> =
            sqlx::query_as("SELECT value FROM app_config WHERE key = 'general_config'")
                .fetch_optional(&self.pool)
                .await?;

        if let Some((value,)) = row {
            let decoded_value = decode_config_value(&value, false)?;
            let mut config: GeneralConfig = serde_json::from_str(&decoded_value)
                .map_err(|e| sqlx::Error::Decode(Box::new(e)))?;
            config.validate();
            Ok(Some(config))
        } else {
            Ok(None)
        }
    }

    async fn save_collector_config_unlocked(
        &self,
        config: &CollectorConfig,
    ) -> Result<(), sqlx::Error> {
        let value = encode_config_value(config, true)?;
        let now = chrono::Utc::now().timestamp();

        sqlx::query(
            r#"
            INSERT INTO app_config (key, value, updated_at)
            VALUES ('collector_config', ?, ?)
            ON CONFLICT(key) DO UPDATE SET value = ?, updated_at = ?
            "#,
        )
        .bind(&value)
        .bind(now)
        .bind(&value)
        .bind(now)
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    /// Save intranet SMTP email relay config (encrypted via OS DPAPI on Windows).
    pub async fn save_email_relay_config(
        &self,
        config: &EmailRelayConfig,
    ) -> Result<(), sqlx::Error> {
        let value = encode_config_value(config, true)?;
        let now = chrono::Utc::now().timestamp();

        sqlx::query(
            r#"
            INSERT INTO app_config (key, value, updated_at)
            VALUES ('email_relay_config', ?, ?)
            ON CONFLICT(key) DO UPDATE SET value = ?, updated_at = ?
            "#,
        )
        .bind(&value)
        .bind(now)
        .bind(&value)
        .bind(now)
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    /// Load intranet SMTP email relay config (gracefully degrades if legacy envelope cannot unseal).
    pub async fn load_email_relay_config(&self) -> Result<Option<EmailRelayConfig>, sqlx::Error> {
        let row: Option<(String,)> =
            sqlx::query_as("SELECT value FROM app_config WHERE key = 'email_relay_config'")
                .fetch_optional(&self.pool)
                .await?;

        if let Some((value,)) = row {
            let (decoded_value, was_plaintext) = match decode_config_value_with_status(&value, true)
            {
                Ok(pair) => pair,
                Err(err) => {
                    eprintln!(
                        "[ConfigRepo] Unable to unseal legacy email_relay_config ({}), falling back to default",
                        err
                    );
                    return Ok(None);
                }
            };
            let config: EmailRelayConfig = match serde_json::from_str(&decoded_value) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("解析邮件中继配置失败: {e}");
                    return Ok(None);
                }
            };
            if was_plaintext {
                let _ = self.save_email_relay_config(&config).await;
            }
            Ok(Some(config))
        } else {
            Ok(None)
        }
    }

    pub async fn save_collector_config(&self, config: &CollectorConfig) -> Result<(), sqlx::Error> {
        let _guard = self.collector_config_lock.lock().await;
        self.save_collector_config_unlocked(config).await
    }

    /// Atomically update only `last_sync_at` without overwriting concurrent edits.
    pub async fn update_collector_last_sync_at(&self, timestamp: i64) -> Result<(), sqlx::Error> {
        let _guard = self.collector_config_lock.lock().await;
        if let Some(mut cfg) = self.load_collector_config_unlocked().await? {
            cfg.last_sync_at = Some(timestamp);
            self.save_collector_config_unlocked(&cfg).await?;
        }
        Ok(())
    }

    async fn load_collector_config_unlocked(&self) -> Result<Option<CollectorConfig>, sqlx::Error> {
        let row: Option<(String,)> =
            sqlx::query_as("SELECT value FROM app_config WHERE key = 'collector_config'")
                .fetch_optional(&self.pool)
                .await?;

        if let Some((value,)) = row {
            let (decoded_value, was_plaintext) = match decode_config_value_with_status(&value, true) {
                Ok(pair) => pair,
                Err(err) => {
                    eprintln!(
                        "[ConfigRepo] Unable to unseal legacy collector_config ({}), falling back to default",
                        err
                    );
                    return Ok(None);
                }
            };
            let mut config: CollectorConfig = serde_json::from_str(&decoded_value)
                .map_err(|e| sqlx::Error::Decode(Box::new(e)))?;
            config.validate();
            if was_plaintext {
                let _ = self.save_collector_config_unlocked(&config).await;
            }
            Ok(Some(config))
        } else {
            Ok(None)
        }
    }

    pub async fn load_share_relay_config(&self) -> Result<Option<ShareRelayConfig>, sqlx::Error> {
        let row: Option<(String,)> =
            sqlx::query_as("SELECT value FROM app_config WHERE key = 'share_config'")
                .fetch_optional(&self.pool)
                .await?;
        if let Some((value,)) = row {
            let (decoded, was_plain) = match decode_config_value_with_status(&value, true) {
                Ok(pair) => pair,
                Err(err) => {
                    eprintln!("[ConfigRepo] Unable to unseal share_config ({err}), falling back to default");
                    return Ok(None);
                }
            };
            let cfg: ShareRelayConfig = match serde_json::from_str(&decoded) {
                Ok(c) => c,
                Err(err) => {
                    eprintln!("[ConfigRepo] Invalid share_config JSON ({err}), falling back to default");
                    return Ok(None);
                }
            };
            if was_plain {
                let _ = self.save_share_relay_config(&cfg).await;
            }
            Ok(Some(cfg))
        } else {
            Ok(None)
        }
    }

    pub async fn save_share_relay_config(&self, config: &ShareRelayConfig) -> Result<(), sqlx::Error> {
        let value = encode_config_value(config, true)?;
        let now = chrono::Utc::now().timestamp();
        sqlx::query(
            r#"
            INSERT INTO app_config (key, value, updated_at)
            VALUES ('share_config', ?, ?)
            ON CONFLICT(key) DO UPDATE SET value = ?, updated_at = ?
            "#,
        )
        .bind(&value)
        .bind(now)
        .bind(&value)
        .bind(now)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn load_collector_config(&self) -> Result<Option<CollectorConfig>, sqlx::Error> {
        let _guard = self.collector_config_lock.lock().await;
        self.load_collector_config_unlocked().await
    }

    /// Transactionally purge all stored sensitive integration configs (and any legacy rows)
    /// then checkpoint & VACUUM SQLite.
    pub async fn clear_sensitive_configs(&self) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        sqlx::query(
            "DELETE FROM app_config WHERE key IN (
                'ai_config',
                'ocr_config',
                'email_relay_config',
                'share_config',
                'collector_config',
                'mcp_config'
            )",
        )
        .execute(&mut *tx)
        .await?;

        let _ = sqlx::query("DELETE FROM workbenches")
            .execute(&mut *tx)
            .await;

        tx.commit().await?;

        let _ = sqlx::query("VACUUM").execute(&self.pool).await;
        let _ = sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
            .execute(&self.pool)
            .await;
        Ok(())
    }
}
