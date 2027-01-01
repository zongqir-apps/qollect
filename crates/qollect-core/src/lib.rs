pub mod ai;
pub mod async_rt;
pub mod collector;
pub mod config;
pub mod core;
pub mod crash_log;
pub mod email; // [CORE MANDATORY FEATURE — DO NOT REMOVE] Intranet SMTP email relay.
pub mod events;
pub mod http_client;
pub mod locale;
pub mod ocr;
pub mod platform;
pub mod repository;
pub mod share;
pub mod updater;

#[cfg(test)]
mod boundary_tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use async_trait::async_trait;
    use parking_lot::Mutex;

    use crate::ai::AIConfig;
    use crate::core::clipboard_manager::ClipboardManager;
    use crate::core::models::{ClipboardContent, ClipboardItem, WindowMetadata};
    use crate::events::{CoreEvent, CoreEventSink, RecordingEventSink};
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
            Ok(ClipboardContent::Text("dummy".to_string()))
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
    /// WebView, windowing frameworks, or previously removed bloated dependencies.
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
            "zstd",
            "uiautomation",
            "x11rb",
            "aes-gcm",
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
                        "Architectural violation: qollect-core Cargo.toml must never depend on '{dep_name}'"
                    );
                }
            }
        }

        fn check_loc_under_limit(dir: &std::path::Path) {
            for entry in std::fs::read_dir(dir).expect("read qollect-core src dir") {
                let path = entry.expect("dir entry").path();
                if path.is_dir() {
                    check_loc_under_limit(&path);
                } else if path.extension().and_then(|s| s.to_str()) == Some("rs") {
                    if path.file_name().and_then(|s| s.to_str()) == Some("tests.rs") {
                        let sibling_mod = path.with_file_name("mod.rs");
                        if sibling_mod.is_file() {
                            let mod_raw = std::fs::read_to_string(&sibling_mod)
                                .expect("read sibling mod.rs");
                            let mod_prod = mod_raw.split("#[cfg(test)]").next().unwrap_or(&mod_raw);
                            assert!(
                                !mod_prod.contains("mod tests"),
                                "Architectural violation: {} must only declare `mod tests` behind #[cfg(test)]",
                                sibling_mod.display()
                            );
                        }
                        continue;
                    }
                    let content = std::fs::read_to_string(&path).expect("read core rs file");
                    let prod = content.split("#[cfg(test)]").next().unwrap_or(&content);
                    let loc = prod.lines().count();
                    assert!(
                        loc < 1_000,
                        "Single-file LOC limit exceeded in {}: {loc} >= 1000",
                        path.display()
                    );
                }
            }
        }
        check_loc_under_limit(&manifest_dir.join("src"));
    }

    /// Anti-removal guardrail: intranet SMTP email relay is a mandatory core user feature
    /// and must never be removed during refactoring or slimming.
    #[test]
    fn enforces_mandatory_email_relay_feature_present() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let cargo_toml = std::fs::read_to_string(manifest_dir.join("Cargo.toml"))
            .expect("read qollect-core Cargo.toml");
        assert!(
            cargo_toml.lines().any(|l| l.trim_start().starts_with("lettre =")),
            "Mandatory core feature missing: lettre dependency must stay in qollect-core Cargo.toml"
        );
        for rel in [
            "src/email/mod.rs",
            "src/email/config.rs",
            "src/email/template.rs",
            "src/email/service.rs",
        ] {
            assert!(
                manifest_dir.join(rel).is_file(),
                "Mandatory core email module missing: {rel}"
            );
        }
    }

    /// Ratchet & safety firewall: production code in `qollect-core` stays free of
    /// `.unwrap()`, `.expect()`, `panic!()`, `todo!()`, `unimplemented!()`, `dbg!()`,
    /// only permits the bounded `too_many_arguments` clippy allowance baseline,
    /// verifies embedded prompts parse cleanly, and blocks unredacted secret logging.
    #[test]
    fn enforces_core_panic_free_clippy_ratchet_and_secret_log_firewall() {
        const MAX_TOO_MANY_ARGS_ALLOWS: usize = 1;

        assert!(
            !crate::ai::get_system_prompt("zh-CN").is_empty(),
            "embedded zh-CN system prompt must parse to non-empty text"
        );
        assert!(
            !crate::ai::get_system_prompt("en-US").is_empty(),
            "embedded en-US system prompt must parse to non-empty text"
        );

        fn walk_prod_rs(dir: &std::path::Path, out: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).expect("read src dir") {
                let path = entry.expect("dir entry").path();
                if path.is_dir() {
                    if path.file_name().and_then(|s| s.to_str()) == Some("tests") {
                        continue;
                    }
                    walk_prod_rs(&path, out);
                } else if path.extension().and_then(|s| s.to_str()) == Some("rs") {
                    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
                    if name == "tests.rs" || name.ends_with("_tests.rs") {
                        continue;
                    }
                    out.push(path);
                }
            }
        }

        fn strip_prod_body(raw: &str) -> String {
            raw.lines()
                .take_while(|line| line.trim() != "#[cfg(test)]")
                .collect::<Vec<_>>()
                .join("\n")
        }

        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let mut core_files = Vec::new();
        walk_prod_rs(&manifest_dir.join("src"), &mut core_files);

        let mut clippy_allows = 0usize;
        let banned_calls = [
            ".unwrap()",
            ".expect(",
            "panic!(",
            "todo!(",
            "unimplemented!(",
            "dbg!(",
        ];

        for path in &core_files {
            let raw = std::fs::read_to_string(path).expect("read core source");
            let prod = strip_prod_body(&raw);
            for (idx, line) in prod.lines().enumerate() {
                let trimmed = line.trim_start();
                if trimmed.starts_with("//") {
                    continue;
                }
                for needle in &banned_calls {
                    assert!(
                        !trimmed.contains(needle),
                        "Panic-safety violation ('{needle}') in {}:{}",
                        path.display(),
                        idx + 1
                    );
                }
                if trimmed.contains("#[allow(clippy::") {
                    assert!(
                        trimmed.contains("#[allow(clippy::too_many_arguments)]"),
                        "Disallowed clippy suppression in {}:{}: {trimmed}",
                        path.display(),
                        idx + 1
                    );
                    clippy_allows += 1;
                }
            }
        }
        assert!(
            clippy_allows <= MAX_TOO_MANY_ARGS_ALLOWS,
            "qollect-core clippy allow ratchet exceeded: {clippy_allows} > {MAX_TOO_MANY_ARGS_ALLOWS}"
        );

        let repo_root = manifest_dir
            .parent()
            .and_then(|p| p.parent())
            .expect("resolve workspace root");
        let sensitive_tokens = [
            ".password",
            ".smtp_password",
            ".api_key",
            ".auth_token",
            ".bearer_token",
            ".secret_key",
            "raw_password",
        ];
        let print_macros = ["println!(", "eprintln!(", "print!(", "eprint!("];

        for crate_name in ["qollect-core", "qollect-presenter", "qollect-gpui"] {
            let mut files = Vec::new();
            walk_prod_rs(&repo_root.join("crates").join(crate_name).join("src"), &mut files);
            for path in files {
                let raw = std::fs::read_to_string(&path).expect("read crate source");
                let prod = strip_prod_body(&raw);
                let bytes = prod.as_bytes();
                for mac in &print_macros {
                    let mut search_from = 0usize;
                    while let Some(rel_pos) = prod[search_from..].find(mac) {
                        let start = search_from + rel_pos + mac.len();
                        let mut depth = 1usize;
                        let mut i = start;
                        while i < bytes.len() && depth > 0 {
                            match bytes[i] {
                                b'(' => depth += 1,
                                b')' => depth -= 1,
                                _ => {}
                            }
                            i += 1;
                        }
                        let call_body = &prod[start..i.saturating_sub(1)];
                        for secret in &sensitive_tokens {
                            assert!(
                                !call_body.contains(secret),
                                "Sensitive credential field '{secret}' referenced in {mac} inside {}",
                                path.display()
                            );
                        }
                        search_from = i;
                    }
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
        );

        let meta = WindowMetadata {
            source_app: "cargo-test".to_string(),
            window_title: "Headless Core Verification".to_string(),
            source_url: None,
            is_self: false,
        };

        let item = ClipboardItem::new_text(
            "Rust GPUI headless qollect-core architecture verification".to_string(),
            meta,
        );
        let item_id = item.id.clone();
        manager.insert_item(&item).await.expect("insert_item");
        sink.emit(CoreEvent::ClipboardChanged);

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
