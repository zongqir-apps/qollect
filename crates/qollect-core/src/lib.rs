pub mod ai;
pub mod async_rt;
pub mod chat_context_capture;
pub mod collector;
pub mod config;
pub mod copy_on_select;
pub mod core;
pub mod crash_log;
pub mod email;
pub mod events;
pub mod http_client;
pub mod input_capture;
pub mod locale;
pub mod mcp;
pub mod ocr;
pub mod platform;
pub mod repository;
pub mod share;
pub mod startup_metrics;

#[cfg(test)]
mod boundary_tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use async_trait::async_trait;
    use parking_lot::Mutex;

    use crate::ai::AIConfig;
    use crate::core::app_lock::AppLockState;
    use crate::core::clipboard_manager::ClipboardManager;
    use crate::core::models::{ClipboardContent, WindowMetadata};
    use crate::events::{CoreEvent, RecordingEventSink};
    use crate::platform::clipboard_trait::{
        ClipboardCallback, ClipboardError, PlatformClipboard,
    };
    use crate::repository::clipboard_repo::ClipboardRepository;
    use crate::repository::config_repo::ConfigRepository;

    struct DummyClipboard;

    #[async_trait]
    impl PlatformClipboard for DummyClipboard {
        fn register_listener(&self, _callback: ClipboardCallback) -> Result<(), ClipboardError> {
            Ok(())
        }

        async fn get_content(&self) -> Result<ClipboardContent, ClipboardError> {
            Ok(ClipboardContent::Text {
                plain: "dummy".to_string(),
                raw_formats: None,
            })
        }

        async fn set_content(&self, _content: ClipboardContent) -> Result<(), ClipboardError> {
            Ok(())
        }

        fn get_active_window_info(&self) -> Result<WindowMetadata, ClipboardError> {
            Ok(WindowMetadata {
                source_app: "headless-test".to_string(),
                window_title: "Unit Test".to_string(),
                source_url: None,
                is_self: false,
            })
        }

        async fn clear(&self) -> Result<(), ClipboardError> {
            Ok(())
        }
    }

    /// Compile/test-time architectural firewall: `qollect-core` must NEVER pull in GUI,
    /// WebView, or windowing frameworks (`tauri`, `webview2`, `gpui`, `winit`, `rfd`, `drag`, etc.).
    #[test]
    fn enforces_zero_gui_dependency_firewall() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let cargo_toml = std::fs::read_to_string(manifest_dir.join("Cargo.toml"))
            .expect("read qollect-core Cargo.toml");

        let forbidden = [
            "tauri",
            "webview2",
            "wry",
            "tao",
            "gpui",
            "gpui-kit",
            "gpui-component",
            "winit",
            "rfd",
            "drag",
            "egui",
            "eframe",
            "iced",
            "slint",
            "dioxus",
        ];

        for line in cargo_toml.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('[') {
                continue;
            }
            if let Some((dep_key, _)) = trimmed.split_once('=') {
                let dep_name = dep_key.trim();
                for banned in &forbidden {
                    assert!(
                        dep_name != *banned && !dep_name.starts_with(&format!("{banned}-")),
                        "Architectural violation: qollect-core Cargo.toml must never depend on GUI crate '{dep_name}'"
                    );
                }
            }
        }
    }

    /// End-to-end headless lifecycle test: proves `ClipboardManager` + SQLite FTS + `CoreEventSink`
    /// operate completely independently of any GUI window or Tauri runtime.
    #[tokio::test]
    async fn headless_clipboard_manager_roundtrip_and_events() {
        let temp_dir = std::env::temp_dir().join(format!(
            "qollect-core-headless-test-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&temp_dir).expect("create temp test dir");
        let db_path = temp_dir.join("qollect_test.db");

        let repo = ClipboardRepository::new(db_path)
            .await
            .expect("init clipboard repository");
        let config_repo = Arc::new(ConfigRepository::new(repo.pool().clone()));

        let sink = RecordingEventSink::new();
        let manager = ClipboardManager::new(
            Arc::new(DummyClipboard),
            repo,
            config_repo,
            temp_dir.clone(),
            Arc::new(Mutex::new(AIConfig::default())),
            Arc::new(Mutex::new(None)),
            sink.clone(),
            Arc::new(AppLockState::new(false)),
        );

        let meta = WindowMetadata {
            source_app: "cargo-test".to_string(),
            window_title: "Headless Core Verification".to_string(),
            source_url: None,
            is_self: false,
        };

        let item_id = manager
            .record_input_snapshot(
                "Rust GPUI headless qollect-core architecture verification".to_string(),
                meta,
            )
            .await
            .expect("record_input_snapshot");
        assert!(!item_id.is_empty());

        let recent = manager.get_recent(10).await.expect("get_recent");
        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0].id, item_id);

        let searched = manager
            .search_items("architecture", 10)
            .await
            .expect("search_items");
        assert_eq!(searched.len(), 1);
        assert_eq!(searched[0].id, item_id);

        manager.delete_item(&item_id).await.expect("delete_item");
        let after_delete = manager.get_recent(10).await.expect("get_recent after delete");
        assert!(after_delete.is_empty());

        let events = sink.take_all();
        let changed_count = events
            .iter()
            .filter(|ev| matches!(ev, CoreEvent::ClipboardChanged))
            .count();
        assert!(
            changed_count >= 2,
            "Expected >= 2 CoreEvent::ClipboardChanged emissions (insert + delete), got {changed_count}"
        );

        manager.prepare_shutdown().await;
        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
