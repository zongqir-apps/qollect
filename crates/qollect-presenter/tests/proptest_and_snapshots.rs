use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use parking_lot::Mutex;
use proptest::prelude::*;
use qollect_core::ai::AIConfig;
use qollect_core::core::clipboard_manager::ClipboardManager;
use qollect_core::core::models::{ClipboardContent, ClipboardItem, WindowMetadata};
use qollect_core::platform::clipboard_trait::{
    ClipboardCallback, ClipboardError, PlatformClipboard,
};
use qollect_core::repository::clipboard_repo::ClipboardRepository;
use qollect_core::repository::config_repo::ConfigRepository;
use qollect_presenter::actions::PresenterAction;
use qollect_presenter::format::{
    build_card_snippet, extract_quick_entities, format_card_time, parse_color_swatch,
    parse_file_summary, parse_link_summary, truncate_chars_safe,
};
use qollect_presenter::model::{extract_trailing_tag_prefix, parse_inline_tag_query};
use qollect_presenter::presenter::{PresenterEventBridge, QollectPresenter};
use qollect_presenter::transforms::{
    ALL_TRANSFORM_RULES, TransformContext, apply_transform, resolve_matching_transforms,
};

fn arb_utf8_input() -> impl Strategy<Value = String> {
    prop::collection::vec(
        prop_oneof![
            4 => prop::char::range(' ', '~'),
            3 => prop::char::range('\u{4E00}', '\u{9FFF}'),
            2 => prop::sample::select(vec![
                '🚀', '🎨', '#', '%', '{', '}', '[', ']', ',', ':', ';', '@', '\n', '\r', '\t',
                '，', '。', '：', '＝', '"', '\'', '\\', '/', '-', '_', '=',
            ]),
            1 => prop::char::any(),
        ],
        0..160,
    )
    .prop_map(|chars| chars.into_iter().collect())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn transforms_are_utf8_safe_and_priority_sorted(
        input in arb_utf8_input(),
        lang in prop::sample::select(vec!["zh-CN", "en-US", ""]),
    ) {
        let ctx = TransformContext::new(lang, None, 1_749_988_800);
        let options = resolve_matching_transforms(&input, &ctx);

        for pair in options.windows(2) {
            prop_assert!(pair[0].id.priority() <= pair[1].id.priority());
        }
        for &rule in ALL_TRANSFORM_RULES {
            let _ = apply_transform(rule, &input, &ctx);
        }
    }

    #[test]
    fn format_and_tag_helpers_handle_arbitrary_utf8_without_panic(
        input in arb_utf8_input(),
        max_chars in 0usize..256,
        ts in -10_000_000_000i64..=10_000_000_000i64,
        now in -10_000_000_000i64..=10_000_000_000i64,
        lang in prop::sample::select(vec!["zh-CN", "en-US"]),
    ) {
        let (sliced, truncated) = truncate_chars_safe(&input, max_chars);
        prop_assert!(sliced.chars().count() <= max_chars);
        prop_assert!(sliced.len() <= input.len());
        prop_assert_eq!(truncated, input.chars().count() > max_chars);

        let _ = build_card_snippet(&input, max_chars);

        if let Some(swatch) = parse_color_swatch(&input) {
            prop_assert!(swatch.a > 0);
            prop_assert!(swatch.hex.starts_with('#'));
        }

        let entities = extract_quick_entities(&input);
        prop_assert!(entities.len() <= 6);

        let _ = parse_link_summary(&input);
        let _ = parse_file_summary(&input);
        let _ = parse_inline_tag_query(&input);
        let _ = extract_trailing_tag_prefix(&input);
        let _ = format_card_time(ts, now, lang);
    }
}

struct NoopClipboard;

#[async_trait]
impl PlatformClipboard for NoopClipboard {
    fn register_listener(&self, _callback: ClipboardCallback) -> Result<(), ClipboardError> {
        Ok(())
    }

    async fn get_content(&self) -> Result<ClipboardContent, ClipboardError> {
        Ok(ClipboardContent::Text(String::new()))
    }

    async fn set_content(&self, _content: ClipboardContent) -> Result<(), ClipboardError> {
        Ok(())
    }

    fn get_active_window_info(&self) -> Result<WindowMetadata, ClipboardError> {
        Ok(WindowMetadata {
            source_app: "snapshot-test".to_string(),
            window_title: "Snapshot Harness".to_string(),
            source_url: None,
            is_self: false,
        })
    }

    async fn clear(&self) -> Result<(), ClipboardError> {
        Ok(())
    }
}

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fixture_meta(app: &str) -> WindowMetadata {
    WindowMetadata {
        source_app: app.to_string(),
        window_title: format!("{app} Window"),
        source_url: None,
        is_self: false,
    }
}

#[tokio::test]
async fn snapshot_projected_card_view_models() {
    // 2025-06-15 12:00:00 UTC so +/-10m stays on the same calendar day across UTC-11..UTC+11.
    let fixed_now = 1_749_988_800i64;
    let temp_dir = std::env::temp_dir().join(format!(
        "qollect-presenter-snapshot-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&temp_dir).expect("create temp dir");
    let _guard = TempDirGuard(temp_dir.clone());

    let db_path = temp_dir.join("snapshot_test.db");
    let repo = ClipboardRepository::new(db_path)
        .await
        .expect("init clipboard repository");
    let config_repo = Arc::new(ConfigRepository::new(repo.pool().clone()));
    config_repo.init_table().await.expect("init config table");

    let bridge = PresenterEventBridge::new();
    let manager = Arc::new(ClipboardManager::new(
        Arc::new(NoopClipboard),
        repo,
        config_repo,
        temp_dir.clone(),
        Arc::new(Mutex::new(AIConfig::default())),
        Arc::new(Mutex::new(None)),
        bridge.as_event_sink(),
    ));
    let presenter = QollectPresenter::with_clock(manager.clone(), Arc::new(move || fixed_now));
    bridge.bind(&presenter);

    let mut text_item = ClipboardItem::new_text(
        "Verify OTP code 482913 via alice@example.com".to_string(),
        fixture_meta("Slack"),
    );
    text_item.id = "00000000-0000-0000-0000-000000000001".to_string();
    text_item.created_at = fixed_now - 600;
    text_item.updated_at = fixed_now - 600;
    text_item.tags = Some(r#"["demo","otp"]"#.to_string());
    text_item.user_note = Some("sample note".to_string());

    let mut link_item = ClipboardItem::new_text(
        "https://www.example.com/docs/getting-started".to_string(),
        fixture_meta("Chrome"),
    );
    link_item.id = "00000000-0000-0000-0000-000000000002".to_string();
    link_item.created_at = fixed_now - 120;
    link_item.updated_at = fixed_now - 120;
    link_item.is_favorite = true;
    link_item.tags = Some(r#"["docs"]"#.to_string());

    let mut code_item = ClipboardItem::new_text(
        "fn main() {\n    println!(\"hello\");\n}".to_string(),
        fixture_meta("VSCode"),
    );
    code_item.id = "00000000-0000-0000-0000-000000000003".to_string();
    code_item.created_at = fixed_now - 10;
    code_item.updated_at = fixed_now - 10;
    code_item.code_language = Some("rust".to_string());
    code_item.tags = Some(r#"["rust"]"#.to_string());

    manager.insert_item(&text_item).await.expect("insert text");
    manager.insert_item(&link_item).await.expect("insert link");
    manager.insert_item(&code_item).await.expect("insert code");

    presenter
        .dispatch(PresenterAction::RefreshFromCore)
        .await
        .expect("refresh snapshot");

    let snapshot = presenter.snapshot();
    assert_eq!(snapshot.cards.len(), 3);

    // Serialize through serde_json so CardViewModel.id stays compatible across String / Arc<str>.
    let mut cards_json = serde_json::to_value(&snapshot.cards).expect("serialize cards");
    for card in cards_json.as_array_mut().expect("cards array") {
        let label = card["time_label"].as_str().unwrap_or_default();
        assert!(!label.is_empty(), "time_label must not be empty");
        // Normalize OS-locale-dependent relative time ("刚刚" vs "Just now").
        card["time_label"] = serde_json::Value::String("[relative_time]".to_string());
    }

    insta::with_settings!({ sort_maps => true }, {
        insta::assert_json_snapshot!(cards_json, @r###"
    [
      {
        "ai_title": null,
        "card_background": null,
        "char_count": 36,
        "code_language": "rust",
        "color_swatch": null,
        "created_at": 1749988790,
        "file_summary": null,
        "id": "00000000-0000-0000-0000-000000000003",
        "image_ocr_preview": null,
        "is_collection_favorite": false,
        "is_focused": true,
        "is_selected": false,
        "item_type": "text",
        "line_count": 3,
        "link_summary": null,
        "queue_badge": null,
        "quick_entities": [],
        "raw_image_path": null,
        "snippet": "fn main() {\n    println!(\"hello\");\n}",
        "source_app": "VSCode",
        "tags": [
          "rust"
        ],
        "thumbnail_path": null,
        "time_label": "[relative_time]",
        "timeline_bucket": "Today",
        "timeline_tone": "JustNow",
        "updated_at": 1749988790,
        "user_note": null,
        "window_title": "VSCode Window"
      },
      {
        "ai_title": null,
        "card_background": null,
        "char_count": 44,
        "code_language": null,
        "color_swatch": null,
        "created_at": 1749988680,
        "file_summary": null,
        "id": "00000000-0000-0000-0000-000000000002",
        "image_ocr_preview": null,
        "is_collection_favorite": true,
        "is_focused": false,
        "is_selected": false,
        "item_type": "link",
        "line_count": 1,
        "link_summary": {
          "domain": "example.com",
          "path": "/docs/getting-started"
        },
        "queue_badge": null,
        "quick_entities": [],
        "raw_image_path": null,
        "snippet": "https://www.example.com/docs/getting-started",
        "source_app": "Chrome",
        "tags": [
          "docs"
        ],
        "thumbnail_path": null,
        "time_label": "[relative_time]",
        "timeline_bucket": "Today",
        "timeline_tone": "Minutes",
        "updated_at": 1749988680,
        "user_note": null,
        "window_title": "Chrome Window"
      },
      {
        "ai_title": null,
        "card_background": null,
        "char_count": 44,
        "code_language": null,
        "color_swatch": null,
        "created_at": 1749988200,
        "file_summary": null,
        "id": "00000000-0000-0000-0000-000000000001",
        "image_ocr_preview": null,
        "is_collection_favorite": false,
        "is_focused": false,
        "is_selected": false,
        "item_type": "text",
        "line_count": 1,
        "link_summary": null,
        "queue_badge": null,
        "quick_entities": [
          {
            "kind": "VerificationCode",
            "label": "482913",
            "value": "482913"
          },
          {
            "kind": "Email",
            "label": "alice@example.com",
            "value": "alice@example.com"
          }
        ],
        "raw_image_path": null,
        "snippet": "Verify OTP code 482913 via alice@example.com",
        "source_app": "Slack",
        "tags": [
          "demo",
          "otp"
        ],
        "thumbnail_path": null,
        "time_label": "[relative_time]",
        "timeline_bucket": "Today",
        "timeline_tone": "Minutes",
        "updated_at": 1749988200,
        "user_note": "sample note",
        "window_title": "Slack Window"
      }
    ]
    "###);
    });
}
