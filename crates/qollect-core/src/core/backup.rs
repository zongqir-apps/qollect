//! Portable JSON backup/restore for text-based clipboard records (`text`, `link`, `code`).
//! Excludes binary images and local file blobs to keep archives compact and portable.

use std::collections::HashSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::core::models::{ClipboardItem, WindowMetadata};
use crate::repository::clipboard_repo::ClipboardRepository;

pub const BACKUP_SCHEMA_VERSION: u32 = 1;
pub const MAX_BACKUP_FILE_BYTES: u64 = 50 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupEnvelope {
    pub schema_version: u32,
    pub exported_at: i64,
    pub app_version: String,
    pub items: Vec<BackupRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupRecord {
    pub item_type: String,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code_language: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_note: Option<String>,
    #[serde(default)]
    pub is_favorite: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<serde_json::Value>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackupExportStats {
    pub exported_count: usize,
    pub skipped_binary_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackupImportStats {
    pub imported_count: usize,
    pub merged_count: usize,
    pub skipped_count: usize,
}

fn parse_tags_vec(raw: Option<&str>) -> Vec<String> {
    raw.and_then(|s| serde_json::from_str::<Vec<String>>(s).ok())
        .map(|v| {
            v.into_iter()
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// Export all active text/link/code items (with tags, notes, favorite flag, metadata) atomically as JSON.
pub async fn export_json_backup(
    repo: &ClipboardRepository,
    dest_path: &Path,
) -> Result<BackupExportStats, String> {
    let items = repo
        .list_exportable_text_items()
        .await
        .map_err(|e| format!("读取可导出记录失败: {e}"))?;
    let skipped_binary_count = repo
        .count_non_text_active_items()
        .await
        .map_err(|e| format!("统计非文本记录失败: {e}"))? as usize;

    let mut records = Vec::with_capacity(items.len());
    for item in items {
        let Some(content) = item.content else {
            continue;
        };
        if content.is_empty() {
            continue;
        }
        let metadata = item
            .metadata
            .as_deref()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok());
        records.push(BackupRecord {
            item_type: item.type_,
            content,
            code_language: item.code_language,
            tags: parse_tags_vec(item.tags.as_deref()),
            user_note: item.user_note,
            is_favorite: item.is_favorite,
            metadata,
            created_at: item.created_at,
            updated_at: item.updated_at,
        });
    }

    let exported_count = records.len();
    let envelope = BackupEnvelope {
        schema_version: BACKUP_SCHEMA_VERSION,
        exported_at: chrono::Utc::now().timestamp(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        items: records,
    };

    let bytes = serde_json::to_vec_pretty(&envelope)
        .map_err(|e| format!("序列化备份 JSON 失败: {e}"))?;

    let target = dest_path.to_path_buf();
    tokio::task::spawn_blocking(move || -> Result<(), String> {
        if let Some(parent) = target.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("创建导出目录失败: {e}"))?;
            }
        }
        let tmp_name = format!(
            ".{}.{}.tmp",
            target
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("qollect-backup.json"),
            std::process::id()
        );
        let tmp_path = target
            .parent()
            .map(|p| p.join(&tmp_name))
            .unwrap_or_else(|| Path::new(&tmp_name).to_path_buf());
        std::fs::write(&tmp_path, &bytes).map_err(|e| format!("写入备份文件失败: {e}"))?;
        if std::fs::rename(&tmp_path, &target).is_err() {
            let _ = std::fs::remove_file(&target);
            std::fs::rename(&tmp_path, &target).map_err(|e| {
                let _ = std::fs::remove_file(&tmp_path);
                format!("保存备份文件失败: {e}")
            })?;
        }
        Ok(())
    })
    .await
    .map_err(|e| format!("导出任务异常: {e}"))??;

    Ok(BackupExportStats {
        exported_count,
        skipped_binary_count,
    })
}

/// Import a JSON backup non-destructively (deduped by `content_hash`, merging missing tags/note/favorite).
pub async fn import_json_backup(
    repo: &ClipboardRepository,
    src_path: &Path,
) -> Result<BackupImportStats, String> {
    let path = src_path.to_path_buf();
    let raw = tokio::task::spawn_blocking(move || -> Result<Vec<u8>, String> {
        let meta =
            std::fs::metadata(&path).map_err(|e| format!("无法读取备份文件信息: {e}"))?;
        if meta.len() > MAX_BACKUP_FILE_BYTES {
            return Err("备份文件超过 50 MB 上限，已拒绝导入".to_string());
        }
        std::fs::read(&path).map_err(|e| format!("读取备份文件失败: {e}"))
    })
    .await
    .map_err(|e| format!("读取任务异常: {e}"))??;

    let envelope: BackupEnvelope = serde_json::from_slice(&raw)
        .map_err(|e| format!("备份 JSON 格式无效: {e}"))?;
    if envelope.schema_version > BACKUP_SCHEMA_VERSION {
        return Err(format!(
            "不支持的备份格式版本 v{}（当前最高支持 v{BACKUP_SCHEMA_VERSION}）",
            envelope.schema_version
        ));
    }

    let mut imported_count = 0usize;
    let mut merged_count = 0usize;
    let mut skipped_count = 0usize;

    for rec in envelope.items {
        if !matches!(rec.item_type.as_str(), "text" | "link" | "code") || rec.content.is_empty() {
            skipped_count += 1;
            continue;
        }
        let hash = ClipboardItem::calculate_text_hash(&rec.content);
        if let Some(mut existing) = repo
            .find_by_hash(&hash)
            .await
            .map_err(|e| format!("查重失败: {e}"))?
        {
            let mut changed = false;
            if !rec.tags.is_empty() {
                let mut merged_tags = parse_tags_vec(existing.tags.as_deref());
                let mut seen: HashSet<String> = merged_tags
                    .iter()
                    .map(|t| t.to_ascii_lowercase())
                    .collect();
                for tag in rec.tags {
                    let t = tag.trim();
                    if !t.is_empty() && seen.insert(t.to_ascii_lowercase()) {
                        merged_tags.push(t.to_string());
                        changed = true;
                    }
                }
                if changed {
                    existing.tags = serde_json::to_string(&merged_tags).ok();
                }
            }
            let note_missing = existing
                .user_note
                .as_deref()
                .map(str::trim)
                .is_none_or(str::is_empty);
            if note_missing {
                if let Some(incoming_note) = rec
                    .user_note
                    .map(|n| n.trim().to_string())
                    .filter(|n| !n.is_empty())
                {
                    existing.user_note = Some(incoming_note);
                    changed = true;
                }
            }
            let fav_upgrade = rec.is_favorite && !existing.is_favorite;
            if changed {
                existing.content_updated = false;
                repo.update(&existing)
                    .await
                    .map_err(|e| format!("合并更新条目失败: {e}"))?;
            }
            if fav_upgrade {
                repo.set_favorite(&existing.id, true)
                    .await
                    .map_err(|e| format!("合并收藏状态失败: {e}"))?;
                changed = true;
            }
            if changed {
                merged_count += 1;
            } else {
                skipped_count += 1;
            }
            continue;
        }

        let meta = WindowMetadata {
            source_app: "Backup".to_string(),
            window_title: String::new(),
            source_url: None,
            is_self: false,
        };
        let mut item = ClipboardItem::new_text(rec.content, meta);
        item.type_ = rec.item_type;
        item.code_language = rec.code_language;
        item.tags = if rec.tags.is_empty() {
            None
        } else {
            serde_json::to_string(&rec.tags).ok()
        };
        item.user_note = rec
            .user_note
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty());
        if let Some(meta_val) = rec.metadata {
            item.metadata = serde_json::to_string(&meta_val).ok();
        }
        item.is_favorite = rec.is_favorite;
        item.created_at = rec.created_at;
        item.updated_at = rec.updated_at;
        repo.insert(&item)
            .await
            .map_err(|e| format!("导入条目失败: {e}"))?;
        if rec.is_favorite {
            let _ = repo.set_favorite(&item.id, true).await;
        }
        imported_count += 1;
    }

    Ok(BackupImportStats {
        imported_count,
        merged_count,
        skipped_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn json_backup_roundtrip_preserves_metadata_skips_images_and_merges_idempotently() {
        let dir = std::env::temp_dir().join(format!("qollect-backup-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let backup_path = dir.join("backup.json");

        let src_repo = ClipboardRepository::new(dir.join("src.db")).await.expect("src db");
        let meta = WindowMetadata {
            source_app: "Chrome".to_string(),
            window_title: "Docs".to_string(),
            source_url: Some("https://example.com/article".to_string()),
            is_self: false,
        };
        let mut text_item = ClipboardItem::new_text("hello backup".to_string(), meta.clone());
        text_item.tags = Some(r#"["work","AI:note"]"#.to_string());
        text_item.user_note = Some("important note".to_string());
        text_item.is_favorite = true;
        text_item.created_at = 1_700_000_001;
        text_item.updated_at = 1_700_000_002;
        src_repo.insert(&text_item).await.expect("insert text");

        let img_item = ClipboardItem::new_image("a.png".into(), "a_thumb.png".into(), meta);
        src_repo.insert(&img_item).await.expect("insert img");

        let exp = export_json_backup(&src_repo, &backup_path).await.expect("export");
        assert_eq!(exp.exported_count, 1);
        assert_eq!(exp.skipped_binary_count, 1);

        let dst_repo = ClipboardRepository::new(dir.join("dst.db")).await.expect("dst db");
        let imp1 = import_json_backup(&dst_repo, &backup_path).await.expect("import 1");
        assert_eq!(
            imp1,
            BackupImportStats {
                imported_count: 1,
                merged_count: 0,
                skipped_count: 0,
            }
        );

        let restored = dst_repo
            .find_by_hash(&text_item.content_hash)
            .await
            .expect("find")
            .expect("restored item");
        assert_eq!(restored.user_note.as_deref(), Some("important note"));
        assert!(restored.is_favorite);
        assert!(restored.metadata.as_deref().unwrap_or("").contains("https://example.com/article"));

        // Re-importing the exact same backup is idempotent.
        let imp2 = import_json_backup(&dst_repo, &backup_path).await.expect("import 2");
        assert_eq!(
            imp2,
            BackupImportStats {
                imported_count: 0,
                merged_count: 0,
                skipped_count: 1,
            }
        );

        // Mutate destination item (drop note & fav & one tag) and confirm merge restores them.
        let mut stripped = restored.clone();
        stripped.tags = Some(r#"["work"]"#.to_string());
        stripped.user_note = None;
        dst_repo.update(&stripped).await.expect("update stripped");
        dst_repo.set_favorite(&stripped.id, false).await.expect("unfav");

        let imp3 = import_json_backup(&dst_repo, &backup_path).await.expect("import 3");
        assert_eq!(
            imp3,
            BackupImportStats {
                imported_count: 0,
                merged_count: 1,
                skipped_count: 0,
            }
        );
        let merged = dst_repo.find_by_id(&stripped.id).await.unwrap().unwrap();
        assert!(merged.is_favorite);
        assert_eq!(merged.user_note.as_deref(), Some("important note"));
        assert!(merged.tags.as_deref().unwrap_or("").contains("AI:note"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
