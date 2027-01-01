use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use parking_lot::Mutex;
use qollect_core::ai::AIConfig;
use qollect_core::core::clipboard_manager::ClipboardManager;
use qollect_core::core::models::{ClipboardContent, ClipboardItem, WindowMetadata};
use qollect_core::platform::clipboard_trait::{
    ClipboardCallback, ClipboardError, PlatformClipboard,
};
use qollect_core::repository::clipboard_repo::ClipboardRepository;
use qollect_core::repository::config_repo::ConfigRepository;

use crate::actions::{PresenterAction, ShellEffect};
use crate::format::{
    classify_timeline_bucket, extract_quick_entities, format_card_time, parse_color_swatch,
    parse_file_summary, parse_link_summary, truncate_chars_safe, truncate_for_preview_render,
    QuickEntityKind, TimelineBucket, RENDER_TRUNCATE_BYTE_THRESHOLD,
};
use crate::model::{ContentTypeFilter, PasteQueueMode, SurfaceMode};
use crate::presenter::{PresenterEventBridge, QollectPresenter};
use crate::transforms::TransformRuleId;

#[derive(Default)]
struct RecordingPlatformClipboard {
    written_texts: Mutex<Vec<String>>,
    fail_next_set_content: Mutex<Option<String>>,
}

impl RecordingPlatformClipboard {
    fn take_written(&self) -> Vec<String> {
        std::mem::take(&mut *self.written_texts.lock())
    }

    fn fail_next_set_with(&self, msg: impl Into<String>) {
        *self.fail_next_set_content.lock() = Some(msg.into());
    }
}

#[async_trait]
impl PlatformClipboard for RecordingPlatformClipboard {
    fn register_listener(&self, _callback: ClipboardCallback) -> Result<(), ClipboardError> {
        Ok(())
    }

    async fn get_content(&self) -> Result<ClipboardContent, ClipboardError> {
        Ok(ClipboardContent::Text(String::new()))
    }

    async fn set_content(&self, content: ClipboardContent) -> Result<(), ClipboardError> {
        if let Some(msg) = self.fail_next_set_content.lock().take() {
            return Err(ClipboardError::AccessError(msg));
        }
        self.written_texts.lock().push(content.to_string());
        Ok(())
    }

    fn get_active_window_info(&self) -> Result<WindowMetadata, ClipboardError> {
        Ok(WindowMetadata {
            source_app: "presenter-test".to_string(),
            window_title: "Headless Test Harness".to_string(),
            source_url: None,
            is_self: false,
        })
    }

    async fn clear(&self) -> Result<(), ClipboardError> {
        self.written_texts.lock().clear();
        Ok(())
    }
}

struct TestHarness {
    temp_dir: PathBuf,
    clipboard: Arc<RecordingPlatformClipboard>,
    manager: Arc<ClipboardManager>,
    presenter: Arc<QollectPresenter>,
    event_sink: Arc<dyn qollect_core::events::CoreEventSink>,
}

impl Drop for TestHarness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.temp_dir);
    }
}

async fn setup_harness_at_clock(fixed_now: i64) -> TestHarness {
    let temp_dir = std::env::temp_dir().join(format!(
        "qollect-presenter-test-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&temp_dir).expect("create temp test dir");
    let db_path = temp_dir.join("presenter_test.db");

    let repo = ClipboardRepository::new(db_path)
        .await
        .expect("init clipboard repository");
    let config_repo = Arc::new(ConfigRepository::new(repo.pool().clone()));
    config_repo.init_table().await.expect("init config table");

    let clipboard = Arc::new(RecordingPlatformClipboard::default());
    let bridge = PresenterEventBridge::new();
    let event_sink = bridge.as_event_sink();

    let manager = Arc::new(ClipboardManager::new(
        clipboard.clone(),
        repo,
        config_repo,
        temp_dir.clone(),
        Arc::new(Mutex::new(AIConfig::default())),
        Arc::new(Mutex::new(None)),
        event_sink.clone(),
    ));

    let presenter = QollectPresenter::with_clock(manager.clone(), Arc::new(move || fixed_now));
    bridge.bind(&presenter);

    TestHarness {
        temp_dir,
        clipboard,
        manager,
        presenter,
        event_sink,
    }
}

fn test_meta(app: &str) -> WindowMetadata {
    WindowMetadata {
        source_app: app.to_string(),
        window_title: format!("{app} Window"),
        source_url: None,
        is_self: false,
    }
}

async fn insert_timed_text(
    manager: &ClipboardManager,
    text: &str,
    ts: i64,
    is_favorite: bool,
    tags: &[&str],
) -> String {
    let mut item = ClipboardItem::new_text(text.to_string(), test_meta("VSCode"));
    item.created_at = ts;
    item.updated_at = ts;
    item.is_favorite = is_favorite;
    if !tags.is_empty() {
        item.tags = Some(serde_json::to_string(tags).expect("serialize tags"));
    }
    let id = item.id.clone();
    manager.insert_item(&item).await.expect("insert_item");
    id
}

/// Architectural firewall: `qollect-presenter` must NEVER pull in GUI/windowing crates
/// AND must NEVER bypass `qollect-core` via direct `sqlx`, `reqwest`, or `jieba-rs` dependencies.
#[test]
fn enforces_presenter_dependency_firewall() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let cargo_toml = std::fs::read_to_string(manifest_dir.join("Cargo.toml"))
        .expect("read qollect-presenter Cargo.toml");

    let forbidden = [
        // Zero GUI / WebView / windowing frameworks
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
        // Zero storage/network bypasses (strictly talk through qollect-core)
        "sqlx",
        "reqwest",
        "jieba-rs",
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
                    "Architectural violation: qollect-presenter Cargo.toml must not depend on '{dep_name}'"
                );
            }
        }
    }

    let src_dir = manifest_dir.join("src");
    let mut files = Vec::new();
    collect_rs_files(&src_dir, &mut files);
    for path in files {
        let rel = path
            .strip_prefix(&src_dir)
            .expect("strip prefix")
            .to_string_lossy()
            .replace('\\', "/");
        if rel == "tests.rs" || rel.ends_with("/tests.rs") {
            if rel.ends_with("/tests.rs") {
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
            }
            continue;
        }
        let content = std::fs::read_to_string(&path).expect("read presenter rs file");
        let mut prod_lines = 0usize;
        let mut in_test_tail = false;
        let mut test_brace_depth: usize = 0;
        let mut expecting_test_item = false;
        for (line_no, line) in content.lines().enumerate() {
            let trimmed = line.trim();
            if !in_test_tail {
                if trimmed == "#[cfg(test)]" {
                    assert!(
                        line.starts_with("#[cfg(test)]"),
                        "Inline indented #[cfg(test)] at {}:{} hides production code from LOC firewall; move #[cfg(test)] blocks to EOF",
                        path.display(),
                        line_no + 1
                    );
                    in_test_tail = true;
                    expecting_test_item = true;
                    continue;
                }
                prod_lines += 1;
            } else if trimmed.is_empty() || trimmed.starts_with("//") {
                continue;
            } else if test_brace_depth == 0 {
                if trimmed == "#[cfg(test)]" {
                    expecting_test_item = true;
                    continue;
                }
                if expecting_test_item && trimmed.starts_with("#[") {
                    continue;
                }
                assert!(
                    expecting_test_item,
                    "Production code after #[cfg(test)] at {}:{} bypasses LOC firewall; move #[cfg(test)] blocks to EOF",
                    path.display(),
                    line_no + 1
                );
                let opens = line.chars().filter(|&c| c == '{').count();
                let closes = line.chars().filter(|&c| c == '}').count();
                if opens > closes {
                    test_brace_depth = opens - closes;
                    expecting_test_item = false;
                } else if trimmed.ends_with(';') || (opens > 0 && opens == closes) {
                    expecting_test_item = false;
                }
            } else {
                let opens = line.chars().filter(|&c| c == '{').count();
                let closes = line.chars().filter(|&c| c == '}').count();
                test_brace_depth = test_brace_depth.saturating_add(opens).saturating_sub(closes);
            }
        }
        assert!(
            prod_lines < 1_000,
            "Single-file LOC limit exceeded in {}: {prod_lines} >= 1000",
            path.display()
        );
    }
}

#[test]
fn parses_color_swatches_across_hex_rgb_hsl_and_triplets() {
    let hex3 = parse_color_swatch(" #0f8 ").expect("parse #0f8");
    assert_eq!((hex3.r, hex3.g, hex3.b, hex3.a), (0, 255, 136, 255));
    assert_eq!(hex3.hex, "#00FF88");
    assert_eq!(hex3.rgb, "rgb(0, 255, 136)");

    let hex6 = parse_color_swatch("\"#34C759\"").expect("parse quoted hex6");
    assert_eq!((hex6.r, hex6.g, hex6.b, hex6.a), (52, 199, 89, 255));
    assert_eq!(hex6.hex, "#34C759");

    let hex8 = parse_color_swatch("#34C75980").expect("parse hex8 alpha");
    assert_eq!(hex8.a, 128);
    assert!(hex8.rgba_or_rgb_starts_with("rgba(52, 199, 89,"));

    let rgb = parse_color_swatch("rgb(18, 52, 86)").expect("parse rgb()");
    assert_eq!(rgb.hex, "#123456");

    let hsl = parse_color_swatch("hsl(120, 100%, 50%)").expect("parse hsl()");
    assert_eq!((hsl.r, hsl.g, hsl.b), (0, 255, 0));
    assert_eq!(hsl.hex, "#00FF00");

    let triplet = parse_color_swatch("255, 128, 0").expect("parse raw triplet");
    assert_eq!(triplet.hex, "#FF8000");

    // Reject transparent, multiline, short CJK multibyte boundaries, and non-color strings
    assert!(parse_color_swatch("#00000000").is_none());
    assert!(parse_color_swatch("rgba(10, 20, 30, 0)").is_none());
    assert!(parse_color_swatch("#123456\n#654321").is_none());
    assert!(parse_color_swatch("【钉钉】登录验证码 839204，5分钟内有效").is_none());
    assert!(parse_color_swatch("not a color").is_none());
}

trait ColorAssertExt {
    fn rgba_or_rgb_starts_with(&self, prefix: &str) -> bool;
}
impl ColorAssertExt for crate::format::ColorSwatch {
    fn rgba_or_rgb_starts_with(&self, prefix: &str) -> bool {
        self.rgb.starts_with(prefix)
    }
}

#[test]
fn extracts_quick_entities_otp_meeting_url_and_email() {
    let sms = "【阿里云】您的登录验证码为 839204，请在 5 分钟内完成验证（2026年）。详情 https://www.aliyun.com/login 联系 ops@example.com";
    let entities = extract_quick_entities(sms);

    assert!(entities.iter().any(|e| {
        e.kind == QuickEntityKind::VerificationCode && e.value == "839204"
    }));
    assert!(entities.iter().any(|e| {
        e.kind == QuickEntityKind::Url
            && e.label == "aliyun.com"
            && e.value == "https://www.aliyun.com/login"
    }));
    assert!(entities
        .iter()
        .any(|e| e.kind == QuickEntityKind::Email && e.value == "ops@example.com"));

    let meeting = "张三邀请你参加腾讯会议\n会议主题：Qollect GPUI 架构评审\n会议号：881 234 5678\n点击入会：https://meeting.tencent.com/dm/abc";
    let m_entities = extract_quick_entities(meeting);
    assert!(m_entities.iter().any(|e| {
        e.kind == QuickEntityKind::MeetingId
            && e.label == "881 234 5678"
            && e.value == "8812345678"
    }));
}

#[test]
fn formats_utf8_truncation_time_and_file_link_summaries_safely() {
    let cjk = "架构下沉🚀零WebView依赖";
    let (sliced, cut) = truncate_chars_safe(cjk, 5);
    assert!(cut);
    assert_eq!(sliced, "架构下沉🚀");

    let huge = "中".repeat(RENDER_TRUNCATE_BYTE_THRESHOLD);
    assert!(huge.len() > RENDER_TRUNCATE_BYTE_THRESHOLD);
    let (preview_body, render_cut) = truncate_for_preview_render(&huge);
    assert!(render_cut);
    assert_eq!(preview_body.chars().count(), 2_000);

    let base_now = 1_775_000_000;
    assert_eq!(format_card_time(base_now - 15, base_now, "zh-CN"), "刚刚");
    assert_eq!(format_card_time(base_now - 15, base_now, "en-US"), "Just now");
    assert_eq!(
        format_card_time(base_now - 300, base_now, "zh-CN"),
        "5分钟前"
    );
    assert_eq!(
        format_card_time(base_now - 300, base_now, "en-US"),
        "5m ago"
    );
    assert!(format_card_time(base_now - 7_200, base_now, "zh-CN").contains('/'));

    assert_eq!(
        classify_timeline_bucket(base_now - 120, base_now),
        TimelineBucket::Today
    );
    assert_eq!(
        classify_timeline_bucket(base_now - 86_400, base_now),
        TimelineBucket::Yesterday
    );
    assert_eq!(
        classify_timeline_bucket(base_now - 3 * 86_400, base_now),
        TimelineBucket::Last7Days
    );
    assert_eq!(
        classify_timeline_bucket(base_now - 14 * 86_400, base_now),
        TimelineBucket::Older
    );

    let link = parse_link_summary("www.github.com/longbridge/gpui-component").unwrap();
    assert_eq!(link.domain, "github.com");
    assert_eq!(link.path, "/longbridge/gpui-component");

    let files = parse_file_summary("C:\\Users\\alice\\Desktop\\report.pdf\nD:\\data\\raw.csv").unwrap();
    assert_eq!(files.primary_name, "report.pdf");
    assert_eq!(files.total_count, 2);
}

#[tokio::test]
async fn isolates_history_and_collection_filters_and_pin_vs_favorite_semantics() {
    let fixed_now = 1_775_040_000;
    let harness = setup_harness_at_clock(fixed_now).await;

    let id_plain = insert_timed_text(
        &harness.manager,
        "history alpha rust",
        fixed_now - 300,
        false,
        &["dev"],
    )
    .await;
    let id_fav = insert_timed_text(
        &harness.manager,
        "collection beta secret",
        fixed_now - 200,
        true,
        &["ops"],
    )
    .await;
    let id_pin_only = insert_timed_text(
        &harness.manager,
        "workbench gamma snippet",
        fixed_now - 100,
        false,
        &["dev"],
    )
    .await;

    harness
        .presenter
        .dispatch(PresenterAction::Initialize)
        .await
        .unwrap();
    harness
        .presenter
        .dispatch(PresenterAction::SetPanelVisible(true))
        .await
        .unwrap();
    let snap = harness.presenter.snapshot();
    assert_eq!(snap.surface_mode, SurfaceMode::History);
    assert_eq!(snap.cards.len(), 3);
    // Verify semantic surface: pin_only item is NOT treated as collection favorite
    assert!(!snap.cards[0].is_collection_favorite);
    assert_eq!(snap.cards[0].id.as_ref(), id_pin_only.as_str());

    // Apply tag filter `dev` in History mode -> matches 2 items
    harness
        .presenter
        .dispatch(PresenterAction::ToggleTagFilter("dev".to_string()))
        .await
        .unwrap();
    let hist_filtered = harness.presenter.snapshot();
    assert_eq!(hist_filtered.cards.len(), 2);
    assert_eq!(hist_filtered.active_filter.selected_tags, vec!["dev"]);

    // Switch to Collection via Tab -> must NOT inherit History's `dev` tag filter!
    let effects = harness
        .presenter
        .dispatch(PresenterAction::ToggleSurfaceMode)
        .await
        .unwrap();
    assert!(!effects.contains(&ShellEffect::FocusSearchInput));
    let explicit_focus = harness
        .presenter
        .dispatch(PresenterAction::FocusSearchInput)
        .await
        .unwrap();
    assert!(explicit_focus.contains(&ShellEffect::FocusSearchInput));
    let coll_snap = harness.presenter.snapshot();
    assert_eq!(coll_snap.surface_mode, SurfaceMode::Collection);
    assert!(coll_snap.active_filter.selected_tags.is_empty());
    assert_eq!(coll_snap.cards.len(), 1);
    assert_eq!(coll_snap.cards[0].id.as_ref(), id_fav.as_str());
    assert!(coll_snap.cards[0].is_collection_favorite);

    // Switch back to History -> `dev` tag filter is still intact!
    harness
        .presenter
        .dispatch(PresenterAction::ToggleSurfaceMode)
        .await
        .unwrap();
    let back_hist = harness.presenter.snapshot();
    assert_eq!(back_hist.surface_mode, SurfaceMode::History);
    assert_eq!(back_hist.active_filter.selected_tags, vec!["dev"]);
    assert_eq!(back_hist.cards.len(), 2);

    // Clear History filter, then toggle Collection Favorite on `id_plain`
    harness
        .presenter
        .dispatch(PresenterAction::ClearActiveFilters)
        .await
        .unwrap();
    harness
        .presenter
        .dispatch(PresenterAction::ToggleCollectionFavorite {
            item_id: Some(id_plain.clone()),
        })
        .await
        .unwrap();

    let updated = harness.presenter.snapshot();
    let card_plain = updated.cards.iter().find(|c| c.id.as_ref() == id_plain.as_str()).unwrap();
    assert!(card_plain.is_collection_favorite);

    let card_fav = updated.cards.iter().find(|c| c.id.as_ref() == id_fav.as_str()).unwrap();
    assert!(card_fav.is_collection_favorite);
}

#[tokio::test]
async fn keyboard_navigation_timeline_jumps_and_three_stage_escape() {
    // Choose exact mid-day UTC timestamp so day buckets are unambiguous
    let fixed_now = 20_500 * 86_400 + 43_200;
    let harness = setup_harness_at_clock(fixed_now).await;

    let _older_id = insert_timed_text(
        &harness.manager,
        "older archive entry",
        fixed_now - 10 * 86_400,
        false,
        &[],
    )
    .await;
    let last7_id = insert_timed_text(
        &harness.manager,
        "last week note",
        fixed_now - 3 * 86_400,
        false,
        &[],
    )
    .await;
    let yesterday_id = insert_timed_text(
        &harness.manager,
        "yesterday commit sha",
        fixed_now - 86_400,
        false,
        &[],
    )
    .await;
    let today_id = insert_timed_text(
        &harness.manager,
        "#34C759",
        fixed_now - 60,
        true,
        &[],
    )
    .await;

    harness
        .presenter
        .dispatch(PresenterAction::SetPanelVisible(true))
        .await
        .unwrap();

    let snap = harness.presenter.snapshot();
    assert!(snap.is_panel_visible);
    assert_eq!(snap.focused_index, Some(0));
    assert_eq!(snap.cards[0].id.as_ref(), today_id.as_str());
    // Verify color swatch automatically projected onto both card & detail preview
    assert_eq!(
        snap.cards[0].color_swatch.as_ref().unwrap().hex,
        "#34C759"
    );
    assert_eq!(
        snap.preview.as_ref().unwrap().color_swatch.as_ref().unwrap().hex,
        "#34C759"
    );

    // Move focus down and up with boundary clamping (nearest scroll avoids viewport jump)
    let eff_down = harness
        .presenter
        .dispatch(PresenterAction::MoveFocusDown)
        .await
        .unwrap();
    assert_eq!(eff_down, vec![ShellEffect::EnsureCardVisible(1)]);
    assert_eq!(harness.presenter.snapshot().cards[1].id.as_ref(), yesterday_id.as_str());

    // Jump directly to Last7Days via Alt+3 timeline bucket
    let eff_jump = harness
        .presenter
        .dispatch(PresenterAction::JumpToTimelineBucket(
            TimelineBucket::Last7Days,
        ))
        .await
        .unwrap();
    assert_eq!(eff_jump, vec![ShellEffect::ScrollToCardIndex(2)]);
    assert_eq!(harness.presenter.snapshot().focused_index, Some(2));
    assert_eq!(
        harness.presenter.snapshot().preview.as_ref().unwrap().id,
        last7_id
    );

    // Test 3-stage Escape:
    // Setup selection + search filter simultaneously
    harness
        .presenter
        .dispatch(PresenterAction::SearchImmediate("commit".to_string()))
        .await
        .unwrap();
    assert_eq!(harness.presenter.snapshot().cards.len(), 1);
    harness
        .presenter
        .dispatch(PresenterAction::SelectAllVisible)
        .await
        .unwrap();
    assert_eq!(harness.presenter.snapshot().selected_ids.len(), 1);

    // Escape Stage 1: clears selection, keeps filter & window open
    let esc1 = harness
        .presenter
        .dispatch(PresenterAction::HandleEscape)
        .await
        .unwrap();
    assert!(esc1.is_empty());
    assert!(harness.presenter.snapshot().selected_ids.is_empty());
    assert_eq!(
        harness.presenter.snapshot().active_filter.committed_query,
        "commit"
    );
    assert!(harness.presenter.snapshot().is_panel_visible);

    // Escape Stage 2: clears active search filter, reloads all 4 items, keeps window open
    let esc2 = harness
        .presenter
        .dispatch(PresenterAction::HandleEscape)
        .await
        .unwrap();
    assert!(esc2.is_empty());
    assert!(harness
        .presenter
        .snapshot()
        .active_filter
        .committed_query
        .is_empty());
    assert_eq!(harness.presenter.snapshot().cards.len(), 4);
    assert!(harness.presenter.snapshot().is_panel_visible);

    // Escape Stage 3 (even inside Collection mode with no user filters!): hides window
    harness
        .presenter
        .dispatch(PresenterAction::SetSurfaceMode(SurfaceMode::Collection))
        .await
        .unwrap();
    let esc3 = harness
        .presenter
        .dispatch(PresenterAction::HandleEscape)
        .await
        .unwrap();
    assert_eq!(esc3, vec![ShellEffect::HideWindow]);
    assert!(!harness.presenter.snapshot().is_panel_visible);
}

#[tokio::test]
async fn debounced_search_ignores_stale_sequence_numbers() {
    let fixed_now = 1_775_050_000;
    let harness = setup_harness_at_clock(fixed_now).await;

    insert_timed_text(
        &harness.manager,
        "tokio async runtime",
        fixed_now - 20,
        false,
        &[],
    )
    .await;
    insert_timed_text(
        &harness.manager,
        "gpui render pipeline",
        fixed_now - 10,
        false,
        &[],
    )
    .await;

    harness
        .presenter
        .dispatch(PresenterAction::Initialize)
        .await
        .unwrap();
    harness
        .presenter
        .dispatch(PresenterAction::SetPanelVisible(true))
        .await
        .unwrap();

    let eff1 = harness
        .presenter
        .dispatch(PresenterAction::UpdateSearchInput("tokio".to_string()))
        .await
        .unwrap();
    let seq1 = match eff1.as_slice() {
        [ShellEffect::ScheduleSearchCommit { seq, .. }] => *seq,
        other => panic!("unexpected effects: {other:?}"),
    };

    let eff2 = harness
        .presenter
        .dispatch(PresenterAction::UpdateSearchInput("gpui".to_string()))
        .await
        .unwrap();
    let seq2 = match eff2.as_slice() {
        [ShellEffect::ScheduleSearchCommit { seq, .. }] => *seq,
        other => panic!("unexpected effects: {other:?}"),
    };
    assert!(seq2 > seq1);

    // Live input_query updates immediately before commit
    assert_eq!(
        harness.presenter.snapshot().active_filter.input_query,
        "gpui"
    );
    assert_eq!(harness.presenter.snapshot().cards.len(), 2);

    // Stale timer firing for `seq1` must be ignored completely
    harness
        .presenter
        .dispatch(PresenterAction::CommitDebouncedSearch { seq: seq1 })
        .await
        .unwrap();
    assert_eq!(harness.presenter.snapshot().cards.len(), 2);

    // Latest timer firing for `seq2` commits and filters down to `"gpui"`
    harness
        .presenter
        .dispatch(PresenterAction::CommitDebouncedSearch { seq: seq2 })
        .await
        .unwrap();
    let snap = harness.presenter.snapshot();
    assert_eq!(snap.cards.len(), 1);
    assert!(snap.cards[0].snippet.contains("gpui"));
    assert_eq!(snap.active_filter.recent_searches, vec!["gpui"]);
}

#[tokio::test]
async fn fifo_lifo_paste_queues_merged_paste_and_quick_entity_paste() {
    let fixed_now = 1_775_060_000;
    let harness = setup_harness_at_clock(fixed_now).await;

    let id1 = insert_timed_text(&harness.manager, "STEP_ONE", fixed_now - 30, false, &[]).await;
    let id2 = insert_timed_text(&harness.manager, "STEP_TWO", fixed_now - 20, false, &[]).await;
    let id3 = insert_timed_text(&harness.manager, "STEP_THREE", fixed_now - 10, false, &[]).await;

    harness
        .presenter
        .dispatch(PresenterAction::SetPanelVisible(true))
        .await
        .unwrap();

    // Select in explicit user click order: id1 -> id2 -> id3
    for id in [&id1, &id2, &id3] {
        harness
            .presenter
            .dispatch(PresenterAction::ToggleSelectItem(id.clone()))
            .await
            .unwrap();
    }
    harness
        .presenter
        .dispatch(PresenterAction::SetPasteQueueMode(PasteQueueMode::Fifo))
        .await
        .unwrap();

    // Verify 1-based FIFO queue badges on cards
    let snap_fifo = harness.presenter.snapshot();
    assert_eq!(
        snap_fifo.cards.iter().find(|c| c.id.as_ref() == id1.as_str()).unwrap().queue_badge,
        Some(1)
    );
    assert_eq!(
        snap_fifo.cards.iter().find(|c| c.id.as_ref() == id3.as_str()).unwrap().queue_badge,
        Some(3)
    );

    // Drain FIFO queue across 3 ConfirmPaste calls
    let loc = crate::i18n::Locale::from_tag(&harness.presenter.snapshot().language);
    let p1 = harness
        .presenter
        .dispatch(PresenterAction::ConfirmPaste {
            plain_text_only: false,
        })
        .await
        .unwrap();
    assert_eq!(
        p1,
        vec![
            ShellEffect::ToastFeedback {
                message: crate::i18n::toasts::queue_item_remaining(loc, 2),
            },
            ShellEffect::TriggerForegroundAutoPaste,
        ]
    );
    assert!(harness.presenter.snapshot().is_panel_visible);

    let p2 = harness
        .presenter
        .dispatch(PresenterAction::ConfirmPaste {
            plain_text_only: false,
        })
        .await
        .unwrap();
    assert_eq!(
        p2,
        vec![
            ShellEffect::ToastFeedback {
                message: crate::i18n::toasts::queue_item_remaining(loc, 1),
            },
            ShellEffect::TriggerForegroundAutoPaste,
        ]
    );

    let p3 = harness
        .presenter
        .dispatch(PresenterAction::ConfirmPaste {
            plain_text_only: false,
        })
        .await
        .unwrap();
    // Final item hides window automatically before triggering foreground auto-paste
    assert_eq!(
        p3,
        vec![
            ShellEffect::HideWindow,
            ShellEffect::TriggerForegroundAutoPaste
        ]
    );
    assert_eq!(
        harness.clipboard.take_written(),
        vec!["STEP_ONE", "STEP_TWO", "STEP_THREE"]
    );

    // Now verify LIFO queue order + Merged batch paste
    for id in [&id1, &id2] {
        harness
            .presenter
            .dispatch(PresenterAction::ToggleSelectItem(id.clone()))
            .await
            .unwrap();
    }
    harness
        .presenter
        .dispatch(PresenterAction::SetPasteQueueMode(PasteQueueMode::Lifo))
        .await
        .unwrap();
    assert_eq!(
        harness
            .presenter
            .snapshot()
            .cards
            .iter()
            .find(|c| c.id.as_ref() == id2.as_str())
            .unwrap()
            .queue_badge,
        Some(1)
    );

    harness
        .presenter
        .dispatch(PresenterAction::ConfirmPaste {
            plain_text_only: true,
        })
        .await
        .unwrap();
    assert_eq!(harness.clipboard.take_written(), vec!["STEP_TWO"]);

    // Re-select id1 + id3 and merge-paste with custom separator
    harness
        .presenter
        .dispatch(PresenterAction::ClearSelection)
        .await
        .unwrap();
    harness
        .presenter
        .dispatch(PresenterAction::ToggleSelectItem(id1.clone()))
        .await
        .unwrap();
    harness
        .presenter
        .dispatch(PresenterAction::ToggleSelectItem(id3.clone()))
        .await
        .unwrap();
    harness
        .presenter
        .dispatch(PresenterAction::ConfirmMergeSelectedPaste {
            separator: Some(" | ".to_string()),
        })
        .await
        .unwrap();
    assert_eq!(
        harness.clipboard.take_written(),
        vec!["STEP_ONE | STEP_THREE"]
    );

    // Quick entity click (e.g. OTP 1-click): auto_paste=true hides HUD and auto-pastes; auto_paste=false copies only.
    let otp_copy_eff = harness
        .presenter
        .dispatch(PresenterAction::PasteQuickEntity {
            value: "839204".to_string(),
            auto_paste: false,
        })
        .await
        .unwrap();
    assert!(!otp_copy_eff.contains(&ShellEffect::HideWindow));
    assert!(matches!(
        otp_copy_eff.as_slice(),
        [ShellEffect::ToastFeedback { .. }]
    ));
    assert_eq!(harness.clipboard.take_written(), vec!["839204"]);

    let otp_paste_eff = harness
        .presenter
        .dispatch(PresenterAction::PasteQuickEntity {
            value: "839204".to_string(),
            auto_paste: true,
        })
        .await
        .unwrap();
    assert!(otp_paste_eff.contains(&ShellEffect::HideWindow));
    assert!(otp_paste_eff.contains(&ShellEffect::TriggerForegroundAutoPaste));
    assert_eq!(harness.clipboard.take_written(), vec!["839204"]);

    // Ensure generic tech text mentioning "code" + "1000" is NEVER misclassified as an OTP
    let tech_entities = extract_quick_entities(
        "直接报准确数值和行为：1. 单批上限是 1000，status_code=200，路径 /srv/app/workspace",
    );
    assert!(
        !tech_entities
            .iter()
            .any(|e| e.kind == QuickEntityKind::VerificationCode),
        "unexpected OTP false positive: {tech_entities:?}"
    );
}

#[tokio::test]
async fn notes_tags_type_filters_pagination_and_live_core_event_refresh() {
    let fixed_now = 1_775_070_000;
    let harness = setup_harness_at_clock(fixed_now).await;
    let mut rx = harness.presenter.subscribe();

    harness
        .presenter
        .dispatch(PresenterAction::Initialize)
        .await
        .unwrap();
    harness
        .presenter
        .dispatch(PresenterAction::SetPanelVisible(true))
        .await
        .unwrap();
    assert_eq!(harness.presenter.snapshot().cards.len(), 0);

    // Insert an item and emit CoreEvent::ClipboardChanged -> `PresenterEventBridge` must
    // automatically push a refreshed `Arc<ViewSnapshot>` over the watch channel!
    let live_item = ClipboardItem::new_text(
        "fn main() {\n    println!(\"hello gpui\");\n}".to_string(),
        test_meta("RustRover"),
    );
    let live_id = live_item.id.clone();
    harness
        .manager
        .insert_item(&live_item)
        .await
        .expect("insert_item");
    harness
        .event_sink
        .emit(qollect_core::events::CoreEvent::ClipboardChanged);

    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if rx.borrow().cards.iter().any(|c| c.id.as_ref() == live_id.as_str()) {
                break;
            }
            rx.changed().await.expect("watch channel open");
        }
    })
    .await
    .expect("presenter auto-refreshed from CoreEvent::ClipboardChanged");

    // Verify note & tag mutations + quick overlay requests
    let note_overlay = harness
        .presenter
        .dispatch(PresenterAction::RequestQuickNote)
        .await
        .unwrap();
    assert_eq!(
        note_overlay,
        vec![ShellEffect::OpenQuickNoteOverlay {
            item_id: live_id.clone()
        }]
    );

    harness
        .presenter
        .dispatch(PresenterAction::UpdateItemNote {
            item_id: live_id.clone(),
            note: Some("  GPUI 入口样板  ".to_string()),
        })
        .await
        .unwrap();
    harness
        .presenter
        .dispatch(PresenterAction::SetItemTags {
            item_id: live_id.clone(),
            tags: vec!["rust".to_string(), " gpui ".to_string(), "rust".to_string()],
        })
        .await
        .unwrap();

    let snap = harness.presenter.snapshot();
    assert_eq!(
        snap.cards[0].user_note.as_deref(),
        Some("GPUI 入口样板")
    );
    assert_eq!(snap.cards[0].tags, vec!["rust", "gpui"]);
    assert!(snap.available_tags.contains(&"rust".to_string()));
    assert!(snap.available_tags.contains(&"gpui".to_string()));

    // Insert a link item and filter by `ContentTypeFilter::Link`
    insert_timed_text(
        &harness.manager,
        "https://docs.rs/gpui",
        fixed_now,
        false,
        &[],
    )
    .await;
    harness
        .presenter
        .dispatch(PresenterAction::RefreshFromCore)
        .await
        .unwrap();
    assert_eq!(harness.presenter.snapshot().cards.len(), 2);

    harness
        .presenter
        .dispatch(PresenterAction::SetTypeFilter(ContentTypeFilter::Link))
        .await
        .unwrap();
    assert_eq!(harness.presenter.snapshot().cards.len(), 1);
    assert_eq!(harness.presenter.snapshot().cards[0].item_type, "link");

    // Delete focused link item -> list empties under Link filter, then clear filter shows original code item
    harness
        .presenter
        .dispatch(PresenterAction::DeleteFocusedOrSelected)
        .await
        .unwrap();
    assert!(harness.presenter.snapshot().cards.is_empty());

    harness
        .presenter
        .dispatch(PresenterAction::ClearActiveFilters)
        .await
        .unwrap();
    assert_eq!(harness.presenter.snapshot().cards.len(), 1);
    assert_eq!(harness.presenter.snapshot().cards[0].id.as_ref(), live_id.as_str());
}

#[tokio::test]
async fn hydrates_truncated_large_item_in_preview_and_supports_load_more_pagination() {
    let fixed_now = 1_775_080_000;
    let harness = setup_harness_at_clock(fixed_now).await;

    // Insert 64 normal items + 1 large 20KB item (total 65 > DEFAULT_PAGE_SIZE 60)
    for idx in 0..64 {
        insert_timed_text(
            &harness.manager,
            &format!("paged-entry-{idx:03}"),
            fixed_now - 200 + idx,
            false,
            &[],
        )
        .await;
    }

    let full_20kb = format!("HEADER_START_{}_TAIL_END", "x".repeat(20_000));
    let large_id = insert_timed_text(
        &harness.manager,
        &full_20kb,
        fixed_now,
        false,
        &[],
    )
    .await;

    harness
        .presenter
        .dispatch(PresenterAction::Initialize)
        .await
        .unwrap();
    harness
        .presenter
        .dispatch(PresenterAction::SetPanelVisible(true))
        .await
        .unwrap();
    harness
        .presenter
        .dispatch(PresenterAction::SetPreviewOpen(true))
        .await
        .unwrap();

    let page1 = harness.presenter.snapshot();
    assert_eq!(page1.cards.len(), 60);
    assert!(page1.has_more);
    assert_eq!(page1.cards[0].id.as_ref(), large_id.as_str());
    // `get_recent_light` truncates card projection, while focused `PreviewViewModel` hydrates full 20KB text!
    let preview = page1.preview.as_ref().expect("Normal mode hydrates preview");
    assert_eq!(preview.id, large_id);
    assert!(!preview.is_render_truncated);
    assert!(preview.body_text.ends_with("_TAIL_END"));
    assert_eq!(preview.body_text.len(), full_20kb.len());

    // Expand pagination window via LoadMore -> all 65 items loaded, `has_more` flips false
    harness
        .presenter
        .dispatch(PresenterAction::LoadMore)
        .await
        .unwrap();
    let page2 = harness.presenter.snapshot();
    assert_eq!(page2.cards.len(), 65);
    assert!(!page2.has_more);
}

#[tokio::test]
async fn preview_projects_matching_transforms_supports_preview_toggle_and_one_click_paste() {
    let fixed_now = 1_750_000_000i64;
    let harness = setup_harness_at_clock(fixed_now).await;

    let raw_json = r#"{"msg":"\u4f60\u597d","count":2}"#;
    let json_id = insert_timed_text(&harness.manager, raw_json, fixed_now, false, &[]).await;
    let _plain_id = insert_timed_text(
        &harness.manager,
        "普通纯文本无须转换",
        fixed_now - 10,
        false,
        &[],
    )
    .await;

    harness
        .presenter
        .dispatch(PresenterAction::Initialize)
        .await
        .unwrap();
    harness
        .presenter
        .dispatch(PresenterAction::SetPanelVisible(true))
        .await
        .unwrap();

    let snap = harness.presenter.snapshot();
    let preview = snap.preview.as_ref().expect("preview hydrated");
    assert_eq!(preview.id, json_id);
    assert!(preview
        .available_transforms
        .iter()
        .any(|t| t.id == TransformRuleId::JsonPretty));
    assert!(preview.active_transform_id.is_none());
    assert!(preview.transformed_preview_text.is_none());

    // Toggle transformed preview on for JsonPretty
    harness
        .presenter
        .dispatch(PresenterAction::TogglePreviewTransform {
            rule_id: Some(TransformRuleId::JsonPretty),
        })
        .await
        .unwrap();
    let snap_prev = harness.presenter.snapshot();
    let p_prev = snap_prev.preview.as_ref().unwrap();
    assert_eq!(p_prev.active_transform_id, Some(TransformRuleId::JsonPretty));
    assert!(p_prev
        .transformed_preview_text
        .as_deref()
        .unwrap_or_default()
        .contains('\n'));

    // Copy-only transform keeps panel visible and emits toast
    let copy_effects = harness
        .presenter
        .dispatch(PresenterAction::ApplyTransformAndPaste {
            item_id: Some(json_id.clone()),
            rule_id: TransformRuleId::JsonPretty,
            paste_immediately: false,
        })
        .await
        .unwrap();
    assert!(harness.presenter.snapshot().is_panel_visible);
    assert!(!copy_effects.contains(&ShellEffect::HideWindow));
    assert!(harness.clipboard.take_written()[0].contains("\n  \"count\": 2"));

    // Moving focus to the second item clears transformed preview automatically
    harness
        .presenter
        .dispatch(PresenterAction::MoveFocusDown)
        .await
        .unwrap();
    let snap_plain = harness.presenter.snapshot();
    let p_plain = snap_plain.preview.as_ref().unwrap();
    assert!(p_plain.available_transforms.is_empty());
    assert!(p_plain.active_transform_id.is_none());

    // 1-click transform & paste on json_id writes formatted JSON, hides panel, and triggers auto-paste
    let paste_effects = harness
        .presenter
        .dispatch(PresenterAction::ApplyTransformAndPaste {
            item_id: Some(json_id),
            rule_id: TransformRuleId::JsonPretty,
            paste_immediately: true,
        })
        .await
        .unwrap();
    assert!(!harness.presenter.snapshot().is_panel_visible);
    assert!(paste_effects.contains(&ShellEffect::HideWindow));
    assert!(paste_effects.contains(&ShellEffect::TriggerForegroundAutoPaste));
    let pasted = harness.clipboard.take_written();
    assert_eq!(pasted.len(), 1);
    assert!(pasted[0].contains("\n  \"count\": 2"));
}

#[tokio::test]
async fn hydrates_untruncated_content_prepares_qr_share_and_respects_auto_paste_toggle() {
    let fixed_now = 1_775_095_000;
    let harness = setup_harness_at_clock(fixed_now).await;

    let short_id = insert_timed_text(
        &harness.manager,
        "https://qollect.app/quick",
        fixed_now - 20,
        false,
        &[],
    )
    .await;
    let long_body = "长正文保护测试-".repeat(4_000);
    assert!(long_body.len() > RENDER_TRUNCATE_BYTE_THRESHOLD);
    let long_id = insert_timed_text(
        &harness.manager,
        &long_body,
        fixed_now - 10,
        false,
        &[],
    )
    .await;

    harness
        .presenter
        .dispatch(PresenterAction::Initialize)
        .await
        .unwrap();
    harness
        .presenter
        .dispatch(PresenterAction::SetPanelVisible(true))
        .await
        .unwrap();

    // Full content hydration must NEVER return the 2000-char truncated preview body
    let hydrated = harness
        .presenter
        .load_full_item_content(&long_id)
        .await
        .expect("hydrate full content");
    assert_eq!(hydrated, long_body);

    // Short text -> instant offline QR PNG
    let prepared = harness
        .presenter
        .prepare_share_modal(&short_id)
        .await
        .expect("prepare local qr");
    match prepared {
        crate::PreparedShareModal::LocalQr { qr_png_bytes, text } => {
            assert_eq!(text, "https://qollect.app/quick");
            assert!(qr_png_bytes.starts_with(&[0x89, b'P', b'N', b'G']));
        }
        other => panic!("expected LocalQr, got {other:?}"),
    }

    // Long text (>450B) with default empty relay -> ShareRelayNotConfigured
    let unconfigured = harness.presenter.prepare_share_modal(&long_id).await.unwrap_err();
    assert!(
        unconfigured.is_share_relay_not_configured(),
        "expected ShareRelayNotConfigured, got {unconfigured:?}"
    );

    // Configuring a self-hosted HTTPS relay stages NeedsCloudConfirm without uploading
    let relay_cfg = qollect_core::share::ShareRelayConfig {
        enabled: true,
        endpoint: "https://share.example.com".to_string(),
        upload_token: "secret-tok".to_string(),
    };
    harness.manager.save_share_relay_config(&relay_cfg).await.unwrap();
    let staged = harness
        .presenter
        .prepare_share_modal(&long_id)
        .await
        .expect("stage cloud confirm");
    match staged {
        crate::PreparedShareModal::NeedsCloudConfirm {
            content_type,
            payload_bytes,
            relay_endpoint,
            ..
        } => {
            assert_eq!(content_type, "text");
            assert_eq!(payload_bytes, long_body.len());
            assert_eq!(relay_endpoint, "https://share.example.com");
        }
        other => panic!("expected NeedsCloudConfirm, got {other:?}"),
    }

    // Disable auto_paste_on_double_click in general_config -> QuickPasteById copies & hides WITHOUT TriggerForegroundAutoPaste
    let mut cfg = qollect_core::config::GeneralConfig::default();
    cfg.auto_paste_on_double_click = false;
    cfg.language = "en-US".to_string();
    harness.manager.save_general_config(&cfg).await.unwrap();
    harness
        .presenter
        .dispatch(PresenterAction::RefreshFromCore)
        .await
        .unwrap();
    assert_eq!(harness.presenter.snapshot().language, "en-US");

    let eff_no_paste = harness
        .presenter
        .dispatch(PresenterAction::QuickPasteById {
            item_id: short_id.clone(),
            plain_text_only: false,
        })
        .await
        .unwrap();
    assert!(eff_no_paste.contains(&ShellEffect::HideWindow));
    assert!(!eff_no_paste.contains(&ShellEffect::TriggerForegroundAutoPaste));

    // Re-enable auto_paste_on_double_click -> QuickPasteById emits TriggerForegroundAutoPaste again
    cfg.auto_paste_on_double_click = true;
    harness.manager.save_general_config(&cfg).await.unwrap();
    harness
        .presenter
        .dispatch(PresenterAction::RefreshFromCore)
        .await
        .unwrap();
    let eff_with_paste = harness
        .presenter
        .dispatch(PresenterAction::QuickPasteById {
            item_id: short_id,
            plain_text_only: false,
        })
        .await
        .unwrap();
    assert!(eff_with_paste.contains(&ShellEffect::TriggerForegroundAutoPaste));
}

#[tokio::test]
async fn supports_and_or_tag_facets_inline_hash_query_and_non_closing_transform_preview() {
    let (tags, text) = crate::parse_inline_tag_query("#工作 #AI:架构 #34C759 复盘");
    assert_eq!(tags, vec!["工作", "AI:架构"]);
    assert_eq!(text, "#34C759 复盘");
    assert_eq!(crate::extract_trailing_tag_prefix("复盘 #工"), Some("工"));
    assert_eq!(crate::extract_trailing_tag_prefix("#34C759"), None);

    let fixed_now = 1_775_100_000;
    let harness = setup_harness_at_clock(fixed_now).await;

    insert_timed_text(&harness.manager, "Rust 架构评审方案", fixed_now - 30, false, &["工作", "AI:架构"]).await;
    insert_timed_text(&harness.manager, "纯工作日报模板", fixed_now - 20, false, &["工作"]).await;
    insert_timed_text(&harness.manager, "1775100000", fixed_now - 10, false, &[]).await;

    harness.presenter.dispatch(PresenterAction::Initialize).await.unwrap();
    harness.presenter.dispatch(PresenterAction::SetPanelVisible(true)).await.unwrap();
    let snap = harness.presenter.snapshot();
    assert!(snap.tag_facets.iter().any(|f| f.tag == "工作" && f.count == 2 && !f.is_ai_only));
    assert!(snap.tag_facets.iter().any(|f| f.tag == "架构" && f.count == 1 && f.is_ai_only));

    // Clicking PreviewAndCopyTransform on timestamp copies & previews in-place WITHOUT HideWindow!
    let eff = harness.presenter.dispatch(PresenterAction::PreviewAndCopyTransform {
        rule_id: TransformRuleId::TimestampConvert,
    }).await.unwrap();
    assert!(!eff.contains(&ShellEffect::HideWindow));
    assert!(harness.presenter.snapshot().preview.as_ref().unwrap().transformed_preview_text.is_some());
    assert_eq!(harness.clipboard.take_written().len(), 1);

    // Second click restores original text
    harness.presenter.dispatch(PresenterAction::PreviewAndCopyTransform {
        rule_id: TransformRuleId::TimestampConvert,
    }).await.unwrap();
    assert!(harness.presenter.snapshot().preview.as_ref().unwrap().transformed_preview_text.is_none());

    // Inline `#工作 评审` composite query
    harness.presenter.dispatch(PresenterAction::SearchImmediate("#工作 评审".into())).await.unwrap();
    assert_eq!(harness.presenter.snapshot().cards.len(), 1);
    assert!(harness.presenter.snapshot().cards[0].snippet.contains("架构评审"));

    // Clear and test AND (default) vs OR multi-tag filter (including stripped AI:架构)
    harness.presenter.dispatch(PresenterAction::ClearActiveFilters).await.unwrap();
    harness.presenter.dispatch(PresenterAction::ToggleTagFilter("工作".into())).await.unwrap();
    assert_eq!(harness.presenter.snapshot().cards.len(), 2);
    harness.presenter.dispatch(PresenterAction::ToggleTagFilter("AI:架构".into())).await.unwrap();
    assert!(harness.presenter.snapshot().active_filter.tag_match_all);
    assert_eq!(harness.presenter.snapshot().cards.len(), 1);

    harness.presenter.dispatch(PresenterAction::ToggleTagMatchMode).await.unwrap();
    assert!(!harness.presenter.snapshot().active_filter.tag_match_all);
    assert_eq!(harness.presenter.snapshot().cards.len(), 2);

    // ApplyInlineTagSuggestion strips trailing `#工` and promotes tag into selected_tags
    harness.presenter.dispatch(PresenterAction::ClearActiveFilters).await.unwrap();
    harness.presenter.dispatch(PresenterAction::UpdateSearchInput("评审 #工".into())).await.unwrap();
    harness.presenter.dispatch(PresenterAction::ApplyInlineTagSuggestion { tag: "工作".into() }).await.unwrap();
    let after = harness.presenter.snapshot();
    assert_eq!(after.active_filter.input_query, "评审");
    assert_eq!(after.active_filter.selected_tags, vec!["工作"]);
    assert_eq!(after.cards.len(), 1);
}

#[tokio::test]
async fn batch_add_tags_preserves_existing_and_ai_tags_and_collection_unfav_stays_in_session() {
    let fixed_now = 1_775_090_000;
    let harness = setup_harness_at_clock(fixed_now).await;

    let id_a = insert_timed_text(&harness.manager, "条目 A", fixed_now - 20, true, &["工作"]).await;
    let id_b = insert_timed_text(&harness.manager, "条目 B", fixed_now - 10, true, &["生活", "AI:账单"]).await;

    harness.presenter.dispatch(PresenterAction::Initialize).await.unwrap();
    harness.presenter.dispatch(PresenterAction::BatchAddItemTags {
        item_ids: vec![id_a.clone(), id_b.clone()],
        tags: vec!["重要".into()],
    }).await.unwrap();

    let item_a = harness.manager.get_item_by_id(&id_a).await.unwrap().unwrap();
    let item_b = harness.manager.get_item_by_id(&id_b).await.unwrap().unwrap();
    let tags_a: Vec<String> = serde_json::from_str(item_a.tags.as_deref().unwrap()).unwrap();
    let tags_b: Vec<String> = serde_json::from_str(item_b.tags.as_deref().unwrap()).unwrap();
    assert_eq!(tags_a, vec!["工作", "重要"]);
    assert_eq!(tags_b, vec!["生活", "AI:账单", "重要"]);

    // Recent search collapses incremental typing prefix ("支付" -> "支付宝")
    let mut f = crate::StreamFilterState::default();
    f.record_recent_search("支付");
    f.record_recent_search("支付宝");
    assert_eq!(f.recent_searches, vec!["支付宝"]);

    // Collection unfavorite keeps item in place during session for one-click undo
    harness.presenter.dispatch(PresenterAction::SetSurfaceMode(SurfaceMode::Collection)).await.unwrap();
    assert_eq!(harness.presenter.snapshot().cards.len(), 2);
    harness.presenter.dispatch(PresenterAction::ToggleCollectionFavorite { item_id: Some(id_b.clone()) }).await.unwrap();
    let coll_snap = harness.presenter.snapshot();
    assert_eq!(coll_snap.cards.len(), 2);
    assert!(!coll_snap.cards.iter().find(|c| c.id.as_ref() == id_b.as_str()).unwrap().is_collection_favorite);

    // Switching away and back clears session-unfavorited items
    harness.presenter.dispatch(PresenterAction::SetSurfaceMode(SurfaceMode::History)).await.unwrap();
    harness.presenter.dispatch(PresenterAction::SetSurfaceMode(SurfaceMode::Collection)).await.unwrap();
    assert_eq!(harness.presenter.snapshot().cards.len(), 1);
}

#[tokio::test]
async fn merge_selected_uses_image_ocr_instead_of_filename_placeholder() {
    let fixed_now = 1_775_095_000;
    let harness = setup_harness_at_clock(fixed_now).await;

    let meta = WindowMetadata {
        source_app: "PixPin".into(),
        window_title: String::new(),
        source_url: None,
        is_self: false,
    };
    let mut img_item = ClipboardItem::new_text("[Image: snap_001.png]".into(), meta);
    img_item.type_ = "image".into();
    img_item.ocr_text = Some("发票总额 1280 元".into());
    img_item.created_at = fixed_now - 20;
    img_item.updated_at = fixed_now - 20;
    let img_id = img_item.id.clone();
    harness.manager.insert_item(&img_item).await.unwrap();
    let txt_id = insert_timed_text(&harness.manager, "备注：已报销", fixed_now - 10, false, &[]).await;

    harness.presenter.dispatch(PresenterAction::Initialize).await.unwrap();
    harness.presenter.dispatch(PresenterAction::ToggleSelectItem(img_id)).await.unwrap();
    harness.presenter.dispatch(PresenterAction::ToggleSelectItem(txt_id)).await.unwrap();
    harness.presenter.dispatch(PresenterAction::CopyMergedSelected { separator: Some("\n".into()) }).await.unwrap();

    let written = harness.clipboard.take_written();
    assert_eq!(written.len(), 1);
    assert!(written[0].contains("发票总额 1280 元"));
    assert!(!written[0].contains("[Image:"));
}

#[tokio::test]
async fn ocr_dispatch_does_not_block_navigation_or_search_updates() {
    use qollect_core::ocr::{provider::OcrProvider, OcrConfig, OcrError, OcrResult, OcrService};

    struct BlockingOcr {
        started: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
        release: tokio::sync::Mutex<Option<tokio::sync::oneshot::Receiver<()>>>,
    }

    #[async_trait]
    impl OcrProvider for BlockingOcr {
        async fn recognize(&self, _image_path: &str) -> Result<OcrResult, OcrError> {
            if let Some(tx) = self.started.lock().take() {
                let _ = tx.send(());
            }
            if let Some(rx) = self.release.lock().await.take() {
                let _ = rx.await;
            }
            Ok(OcrResult::new("阻塞后完成识别文本".into(), "mock".into()))
        }

        async fn recognize_bytes(&self, _image_data: &[u8]) -> Result<OcrResult, OcrError> {
            self.recognize("").await
        }

        fn provider_name(&self) -> &str {
            "blocking-mock"
        }

        async fn is_available(&self) -> bool {
            true
        }
    }

    let fixed_now = 1_775_099_000;
    let harness = setup_harness_at_clock(fixed_now).await;
    let (started_tx, started_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel();
    harness.manager.update_ocr_service(Some(OcrService::with_provider(
        OcrConfig::default(),
        Arc::new(BlockingOcr {
            started: Mutex::new(Some(started_tx)),
            release: tokio::sync::Mutex::new(Some(release_rx)),
        }),
    )));

    let img_path = harness.manager.image_dir().join("blocking_ocr.png");
    std::fs::write(&img_path, b"\x89PNG\r\n\x1a\n").unwrap();
    let meta = WindowMetadata {
        source_app: "Snipaste".into(),
        window_title: String::new(),
        source_url: None,
        is_self: false,
    };
    let mut img_item = ClipboardItem::new_image(
        img_path.to_string_lossy().to_string(),
        img_path.to_string_lossy().to_string(),
        meta,
    );
    img_item.created_at = fixed_now;
    img_item.updated_at = fixed_now;
    let img_id = img_item.id.clone();
    harness.manager.insert_item(&img_item).await.unwrap();
    insert_timed_text(&harness.manager, "second item", fixed_now - 10, false, &[]).await;

    harness.presenter.dispatch(PresenterAction::Initialize).await.unwrap();
    harness.presenter.dispatch(PresenterAction::SetPanelVisible(true)).await.unwrap();

    let presenter_ocr = Arc::clone(&harness.presenter);
    let ocr_id = img_id.clone();
    let ocr_task = tokio::spawn(async move {
        presenter_ocr
            .dispatch(PresenterAction::RecognizeItemOcr { item_id: ocr_id })
            .await
    });

    tokio::time::timeout(Duration::from_secs(2), started_rx)
        .await
        .expect("OCR started")
        .unwrap();

    tokio::time::timeout(
        Duration::from_millis(500),
        harness.presenter.dispatch(PresenterAction::MoveFocusDown),
    )
    .await
    .expect("MoveFocusDown must not block behind OCR")
    .unwrap();
    tokio::time::timeout(
        Duration::from_millis(500),
        harness
            .presenter
            .dispatch(PresenterAction::UpdateSearchInput("abc".into())),
    )
    .await
    .expect("UpdateSearchInput must not block behind OCR")
    .unwrap();

    let _ = release_tx.send(());
    let effects = ocr_task.await.unwrap().expect("OCR task succeeds");
    let expected_toast = crate::i18n::toasts::ocr_indexed(
        crate::Locale::from_tag(&harness.presenter.snapshot().language),
        "阻塞后完成识别文本".chars().count(),
    );
    assert!(
        effects.iter().any(|e| matches!(e, ShellEffect::ToastFeedback { message } if message == &expected_toast)),
        "expected OCR toast `{expected_toast}`, got: {effects:?}"
    );
    let stored = harness.manager.get_item_by_id(&img_id).await.unwrap().unwrap();
    assert_eq!(stored.ocr_text.as_deref(), Some("阻塞后完成识别文本"));
}

#[tokio::test]
async fn hiding_panel_truncates_raw_items_and_clears_preview_then_restores_on_show() {
    let fixed_now = 1_775_100_000;
    let harness = setup_harness_at_clock(fixed_now).await;
    for i in 0..80 {
        insert_timed_text(
            &harness.manager,
            &format!("history item #{i:03}"),
            fixed_now - i,
            false,
            &[],
        )
        .await;
    }

    harness.presenter.dispatch(PresenterAction::Initialize).await.unwrap();
    harness.presenter.dispatch(PresenterAction::SetPanelVisible(true)).await.unwrap();
    harness.presenter.dispatch(PresenterAction::LoadMore).await.unwrap();
    assert_eq!(harness.presenter.snapshot().cards.len(), 80);
    assert!(harness.presenter.snapshot().preview.is_some());

    harness.presenter.dispatch(PresenterAction::SetPanelVisible(false)).await.unwrap();
    let hidden = harness.presenter.snapshot();
    assert_eq!(hidden.cards.len(), crate::presenter::HIDDEN_RETAINED_ITEMS);
    assert!(hidden.preview.is_none());

    harness.presenter.dispatch(PresenterAction::SetPanelVisible(true)).await.unwrap();
    let restored = harness.presenter.snapshot();
    assert_eq!(restored.cards.len(), 60);
    assert!(restored.preview.is_some());
}

#[tokio::test]
async fn schedule_idle_memory_trim_uses_cumulative_offsets_and_respects_cancel() {
    let harness = setup_harness_at_clock(1_775_100_000).await;
    let stages_seen = Arc::new(Mutex::new(Vec::<usize>::new()));
    let stages_cb = Arc::clone(&stages_seen);
    harness.presenter.schedule_idle_memory_trim(
        vec![
            Duration::from_millis(10),
            Duration::from_millis(25),
            Duration::from_millis(45),
        ],
        Arc::new(|| true),
        Arc::new(move |idx| stages_cb.lock().push(idx)),
    );
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    loop {
        if stages_seen.lock().as_slice() == [0, 1, 2] {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "expected stages [0, 1, 2], got {:?}",
            *stages_seen.lock()
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    let cancelled_seen = Arc::new(Mutex::new(Vec::<usize>::new()));
    let cancelled_cb = Arc::clone(&cancelled_seen);
    let still_idle = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let idle_flag = Arc::clone(&still_idle);
    let cb_flag = Arc::clone(&still_idle);
    harness.presenter.schedule_idle_memory_trim(
        vec![Duration::from_millis(10), Duration::from_millis(40)],
        Arc::new(move || idle_flag.load(std::sync::atomic::Ordering::SeqCst)),
        Arc::new(move |idx| {
            cancelled_cb.lock().push(idx);
            cb_flag.store(false, std::sync::atomic::Ordering::SeqCst);
        }),
    );
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert_eq!(*cancelled_seen.lock(), vec![0]);
}

#[tokio::test]
async fn soft_delete_and_unfavorite_emit_undo_toast_and_restore_cleanly() {
    use crate::actions::UndoAction;

    let harness = setup_harness_at_clock(1_775_100_000).await;
    let meta = qollect_core::core::models::WindowMetadata {
        source_app: "Notes".to_string(),
        window_title: "Draft".to_string(),
        source_url: None,
        is_self: false,
    };
    let mut item =
        qollect_core::core::models::ClipboardItem::new_text("undoable entry".to_string(), meta);
    item.created_at = 1_775_100_000;
    item.updated_at = 1_775_100_000;
    item.is_favorite = true;
    let item_id = item.id.clone();
    harness.manager.insert_item(&item).await.unwrap();

    harness.presenter.dispatch(PresenterAction::Initialize).await.unwrap();
    harness.presenter.dispatch(PresenterAction::SetPanelVisible(true)).await.unwrap();
    assert_eq!(harness.presenter.snapshot().cards.len(), 1);

    // Unfavorite emits RestoreFavorite undo toast and restores on undo.
    let unfav_fx = harness
        .presenter
        .dispatch(PresenterAction::ToggleCollectionFavorite {
            item_id: Some(item_id.clone()),
        })
        .await
        .unwrap();
    assert!(unfav_fx.iter().any(|fx| matches!(
        fx,
        ShellEffect::UndoToast { undo: UndoAction::RestoreFavorite(ids), .. } if ids == &vec![item_id.clone()]
    )));
    assert!(!harness.presenter.snapshot().cards[0].is_collection_favorite);

    harness
        .presenter
        .dispatch(PresenterAction::BatchSetFavorite {
            item_ids: vec![item_id.clone()],
            favorite: true,
        })
        .await
        .unwrap();
    assert!(harness.presenter.snapshot().cards[0].is_collection_favorite);

    // Soft-delete hides from stream & FTS, emits RestoreDeleted undo toast, and restores cleanly.
    let del_fx = harness
        .presenter
        .dispatch(PresenterAction::DeleteItem {
            item_id: item_id.clone(),
        })
        .await
        .unwrap();
    assert!(del_fx.iter().any(|fx| matches!(
        fx,
        ShellEffect::UndoToast { undo: UndoAction::RestoreDeleted(ids), .. } if ids == &vec![item_id.clone()]
    )));
    assert_eq!(harness.presenter.snapshot().cards.len(), 0);

    harness
        .presenter
        .dispatch(PresenterAction::RestoreDeletedItems {
            item_ids: vec![item_id.clone()],
        })
        .await
        .unwrap();
    let snap = harness.presenter.snapshot();
    assert_eq!(snap.cards.len(), 1);
    assert_eq!(snap.cards[0].id.as_ref(), item_id.as_str());
    assert_eq!(snap.focused_index, Some(0));

    // Restored item is searchable via FTS again.
    harness
        .presenter
        .dispatch(PresenterAction::SearchImmediate("undoable".to_string()))
        .await
        .unwrap();
    assert_eq!(harness.presenter.snapshot().cards.len(), 1);
}

#[tokio::test]
async fn share_item_reports_clipboard_write_failure_instead_of_claiming_copy_succeeded() {
    let fixed_now = 1_775_100_000;
    let harness = setup_harness_at_clock(fixed_now).await;
    let id = insert_timed_text(
        &harness.manager,
        "https://qollect.app/share-fail",
        fixed_now,
        false,
        &[],
    )
    .await;

    harness.clipboard.fail_next_set_with("clipboard busy");
    let effects = harness
        .presenter
        .dispatch(PresenterAction::ShareItem { item_id: id })
        .await
        .expect("ShareItem should still report generated QR even if copy fails");

    let msg = effects
        .iter()
        .find_map(|fx| match fx {
            ShellEffect::ToastFeedback { message } => Some(message.as_str()),
            _ => None,
        })
        .expect("expected ToastFeedback");
    let loc = crate::Locale::from_tag(&harness.presenter.snapshot().language);
    let copied_ok = crate::i18n::toasts::share_qr_copied(loc);
    let failed_prefix = crate::i18n::toasts::share_qr_copy_failed(loc, "");
    assert!(
        msg.starts_with(&failed_prefix) && msg.contains("clipboard busy"),
        "expected failure toast starting with `{failed_prefix}`, got: {msg}"
    );
    assert_ne!(
        msg, copied_ok,
        "must not claim clipboard copy succeeded: {msg}"
    );
}

#[tokio::test]
async fn projects_200_realistic_items_within_budget_and_truncates_hidden_raw_items() {
    let fixed_now = 1_775_120_000;
    let harness = setup_harness_at_clock(fixed_now).await;
    let meta = test_meta("VSCode");

    for idx in 0..200i64 {
        let mut item = match idx % 4 {
            0 => ClipboardItem::new_text(
                format!("【通知】项目部署第 {idx} 轮完成，验证码 {:06}，详情 ops@example.com", 100000 + idx),
                meta.clone(),
            ),
            1 => ClipboardItem::new_text(
                format!("https://docs.example.com/guide/section-{idx}?ref=clipboard"),
                meta.clone(),
            ),
            2 => {
                let mut code = ClipboardItem::new_text(
                    format!("fn compute_{idx}(x: i32) -> i32 {{\n    x.saturating_mul(2) + {idx}\n}}"),
                    meta.clone(),
                );
                code.code_language = Some("rust".to_string());
                code
            }
            _ => {
                let mut img = ClipboardItem::new_image(
                    format!("raw_{idx}.png"),
                    format!("thumb_{idx}.png"),
                    meta.clone(),
                );
                img.ocr_text = Some(format!("截图 OCR 文本编号 {idx} 会议号 881 234 5678"));
                img
            }
        };
        item.created_at = fixed_now - idx * 30;
        item.updated_at = item.created_at;
        item.tags = Some(serde_json::json!([format!("tag-{}", idx % 5), "AI:归档"]).to_string());
        if idx % 10 == 0 {
            item.is_favorite = true;
            item.user_note = Some(format!("重点备注 {idx}"));
        }
        harness.manager.insert_item(&item).await.unwrap();
    }

    harness.presenter.dispatch(PresenterAction::Initialize).await.unwrap();
    harness.presenter.dispatch(PresenterAction::SetPanelVisible(true)).await.unwrap();
    for _ in 0..10 {
        if !harness.presenter.snapshot().has_more {
            break;
        }
        harness.presenter.dispatch(PresenterAction::LoadMore).await.unwrap();
    }
    assert_eq!(harness.presenter.snapshot().cards.len(), 200);

    let started = std::time::Instant::now();
    harness.presenter.dispatch(PresenterAction::RefreshFromCore).await.unwrap();
    let elapsed = started.elapsed();
    assert_eq!(harness.presenter.snapshot().cards.len(), 200);
    assert!(
        elapsed < Duration::from_millis(500),
        "200-item reload+projection exceeded 500ms budget: {elapsed:?}"
    );

    harness.presenter.dispatch(PresenterAction::SetPanelVisible(false)).await.unwrap();
    let retained_raw = harness.presenter.raw_item_count().await;
    assert!(
        retained_raw <= crate::presenter::HIDDEN_RETAINED_ITEMS,
        "hidden raw_items must stay <= 16, got {retained_raw}"
    );
    assert!(harness.presenter.snapshot().cards.len() <= crate::presenter::HIDDEN_RETAINED_ITEMS);
}

fn collect_rs_files(dir: &std::path::Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read dir") {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().and_then(|s| s.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

fn has_prod_cjk_line(path: &std::path::Path) -> bool {
    let raw = std::fs::read_to_string(path).expect("read rust source");
    let non_test = raw.split("#[cfg(test)]").next().unwrap_or(&raw);
    non_test.lines().any(|line| {
        let trimmed = line.trim_start();
        !trimmed.starts_with("//") && trimmed.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
    })
}

#[test]
fn enforces_presenter_i18n_and_cjk_ratchet_firewall() {
    let src_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect_rs_files(&src_dir, &mut files);

    let zero_cjk_required = [
        "transforms.rs",
        "error.rs",
        "presenter/mod.rs",
        "presenter/dispatch_items.rs",
        "presenter/dispatch_paste.rs",
    ];
    for rel in &zero_cjk_required {
        let full = src_dir.join(rel);
        assert!(
            !has_prod_cjk_line(&full),
            "Migrated presenter file must have zero hardcoded production CJK: {}",
            full.display()
        );
    }

    let mut remaining_cjk_files = Vec::new();
    for path in files {
        let rel = path
            .strip_prefix(&src_dir)
            .expect("strip prefix")
            .to_string_lossy()
            .replace('\\', "/");
        if rel.starts_with("i18n/") || rel == "tests.rs" || rel.ends_with("/tests.rs") {
            continue;
        }
        if has_prod_cjk_line(&path) {
            remaining_cjk_files.push(rel);
        }
    }
    assert!(
        remaining_cjk_files.is_empty(),
        "Presenter CJK ratchet requires 0 hardcoded CJK files outside i18n/ & tests.rs, found {}: {:?}",
        remaining_cjk_files.len(),
        remaining_cjk_files
    );
}

#[test]
fn enforces_presenter_panic_free_and_clippy_allow_ratchet_firewall() {
    const MAX_TOO_MANY_ARGS_ALLOWS: usize = 2;

    let src_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect_rs_files(&src_dir, &mut files);

    let banned_calls = [
        ".unwrap()",
        ".expect(",
        "panic!(",
        "todo!(",
        "unimplemented!(",
        "dbg!(",
    ];
    let mut clippy_allows = 0usize;

    for path in files {
        let rel = path
            .strip_prefix(&src_dir)
            .expect("strip prefix")
            .to_string_lossy()
            .replace('\\', "/");
        if rel == "tests.rs" || rel.ends_with("/tests.rs") || rel.ends_with("_tests.rs") {
            continue;
        }
        let raw = std::fs::read_to_string(&path).expect("read presenter source");
        for (idx, line) in raw.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed == "#[cfg(test)]" {
                break;
            }
            if trimmed.starts_with("//") {
                continue;
            }
            for needle in &banned_calls {
                assert!(
                    !trimmed.contains(needle),
                    "Presenter panic-safety violation ('{needle}') in {}:{}",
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
        "qollect-presenter clippy allow ratchet exceeded: {clippy_allows} > {MAX_TOO_MANY_ARGS_ALLOWS}"
    );
}

#[test]
fn split_search_highlight_spans_handles_case_cjk_emoji_and_skips_filter_tokens() {
    use crate::format::split_search_highlight_spans;

    assert_eq!(split_search_highlight_spans("Hello Rust world", ""), vec![("Hello Rust world", false)]);
    assert_eq!(
        split_search_highlight_spans("Hello Rust world", "#工作 rust"),
        vec![("Hello ", false), ("Rust", true), (" world", false)]
    );
    assert_eq!(
        split_search_highlight_spans("中文搜索😀测试词", "搜索 测试"),
        vec![("中文", false), ("搜索", true), ("😀", false), ("测试", true), ("词", false)]
    );
    assert_eq!(
        split_search_highlight_spans("Alpha source:Chrome", "source:Chrome type:text"),
        vec![("Alpha source:Chrome", false)]
    );
    assert_eq!(
        split_search_highlight_spans("Alpha 来源:微信", "来源:微信 类型:文本"),
        vec![("Alpha 来源:微信", false)]
    );
    assert_eq!(
        split_search_highlight_spans("aaa", "aa"),
        vec![("aa", true), ("a", false)]
    );
    assert_eq!(
        split_search_highlight_spans("no hit here", "missing"),
        vec![("no hit here", false)]
    );
}

#[tokio::test]
async fn presenter_error_and_english_locale_dispatch_paths() {
    use crate::error::PresenterError;
    use crate::i18n::Locale;
    use crate::i18n::errors::ErrorMessageKey;

    let img_dir = std::env::temp_dir().join("qollect-reveal-test-dir");
    assert_eq!(
        QollectPresenter::resolve_reveal_target_path("image", None, None, &img_dir),
        Err(PresenterError::Validation {
            key: ErrorMessageKey::ImagePathMissing,
            detail: None,
        })
    );
    assert_eq!(
        QollectPresenter::resolve_reveal_target_path("file", None, Some("   \n "), &img_dir),
        Err(PresenterError::Validation {
            key: ErrorMessageKey::FilePathEmpty,
            detail: None,
        })
    );
    assert_eq!(
        QollectPresenter::resolve_reveal_target_path("text", None, Some("hello"), &img_dir),
        Err(PresenterError::Validation {
            key: ErrorMessageKey::RevealUnsupportedType,
            detail: None,
        })
    );

    let err = PresenterError::NotFound {
        item_id: "abc".to_string(),
    };
    let zh = err.localized(Locale::ZhCn);
    let en = err.localized(Locale::EnUs);
    assert_ne!(zh, en);
    assert!(!en.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)));
    assert!(en.contains("abc") && zh.contains("abc"));

    let harness = setup_harness_at_clock(1_775_120_000).await;
    harness.presenter.state.lock().await.language = "en-US".to_string();
    let id = insert_timed_text(
        &harness.manager,
        "hello english world",
        1_775_119_990,
        false,
        &[],
    )
    .await;
    harness
        .presenter
        .dispatch(PresenterAction::Initialize)
        .await
        .unwrap();

    let share_fx = harness
        .presenter
        .dispatch(PresenterAction::ShareItem {
            item_id: id.clone(),
        })
        .await
        .unwrap();
    let share_msg = share_fx
        .iter()
        .find_map(|fx| match fx {
            ShellEffect::ToastFeedback { message } => Some(message.as_str()),
            _ => None,
        })
        .expect("share toast");
    assert!(
        !share_msg.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
        "expected English share toast, got: {share_msg}"
    );

    let del_fx = harness
        .presenter
        .dispatch(PresenterAction::DeleteItem { item_id: id })
        .await
        .unwrap();
    let del_msg = del_fx
        .iter()
        .find_map(|fx| match fx {
            ShellEffect::UndoToast { message, .. } => Some(message.as_str()),
            _ => None,
        })
        .expect("delete undo toast");
    assert_eq!(del_msg, "Deleted");

    let label = TransformRuleId::JsonPretty.label("en-US");
    assert_eq!(label, "Format JSON");
}

#[tokio::test]
async fn search_and_confirm_paste_matches_or_stays_open_when_empty() {
    let fixed_now = 1_775_130_000;
    let harness = setup_harness_at_clock(fixed_now).await;
    insert_timed_text(&harness.manager, "alpha token 111", fixed_now - 10, false, &[]).await;
    insert_timed_text(&harness.manager, "beta nginx conf", fixed_now - 20, false, &[]).await;

    harness.presenter.dispatch(PresenterAction::Initialize).await.unwrap();
    harness.presenter.dispatch(PresenterAction::SetPanelVisible(true)).await.unwrap();

    // No match: keeps window visible and never writes stale card.
    let fx_empty = harness
        .presenter
        .dispatch(PresenterAction::SearchAndConfirmPaste {
            query: "nonexistent-zzz".to_string(),
            plain_text_only: false,
        })
        .await
        .unwrap();
    assert!(!fx_empty.iter().any(|e| matches!(e, ShellEffect::HideWindow)));
    assert!(harness.clipboard.take_written().is_empty());
    assert!(harness.presenter.snapshot().is_panel_visible);

    // Match: commits filter, pastes top matched item, and hides HUD.
    let fx_hit = harness
        .presenter
        .dispatch(PresenterAction::SearchAndConfirmPaste {
            query: "nginx".to_string(),
            plain_text_only: true,
        })
        .await
        .unwrap();
    assert!(fx_hit.iter().any(|e| matches!(e, ShellEffect::HideWindow)));
    assert_eq!(harness.clipboard.take_written(), vec!["beta nginx conf"]);
    assert!(!harness.presenter.snapshot().is_panel_visible);
}

#[tokio::test]
async fn quick_paste_visible_index_and_clean_wakeup_preserve_state() {
    let fixed_now = 1_775_140_000;
    let harness = setup_harness_at_clock(fixed_now).await;
    insert_timed_text(&harness.manager, "first item", fixed_now - 10, false, &[]).await;
    insert_timed_text(&harness.manager, "second item", fixed_now - 20, false, &[]).await;

    harness.presenter.dispatch(PresenterAction::Initialize).await.unwrap();
    harness.presenter.dispatch(PresenterAction::SetPanelVisible(true)).await.unwrap();
    assert_eq!(harness.presenter.snapshot().cards.len(), 2);

    // Hide & show with <= 16 items and zero background mutations skips reload and preserves cards.
    harness.presenter.dispatch(PresenterAction::SetPanelVisible(false)).await.unwrap();
    assert!(!harness.presenter.snapshot().is_panel_visible);
    harness.presenter.dispatch(PresenterAction::SetPanelVisible(true)).await.unwrap();
    assert_eq!(harness.presenter.snapshot().cards.len(), 2);

    let fx = harness
        .presenter
        .dispatch(PresenterAction::QuickPasteVisibleIndex {
            index: 1,
            plain_text_only: false,
        })
        .await
        .unwrap();
    assert!(fx.iter().any(|e| matches!(e, ShellEffect::HideWindow)));
    assert_eq!(harness.clipboard.take_written(), vec!["second item"]);
}

#[tokio::test]
async fn preview_skips_duplicate_quick_entities_for_links_and_bare_values() {
    let fixed_now = 1_775_150_000;
    let harness = setup_harness_at_clock(fixed_now).await;
    let meta = WindowMetadata {
        source_app: "Browser".to_string(),
        window_title: "Release".to_string(),
        source_url: None,
        is_self: false,
    };

    let mut plain_link = ClipboardItem::new_text(
        "https://github.com/zongqir-apps/qollect/releases/tag/gpui-v1.4.2".to_string(),
        meta.clone(),
    );
    plain_link.type_ = "link".to_string();
    plain_link.created_at = fixed_now - 10;
    plain_link.updated_at = fixed_now - 10;
    harness.manager.insert_item(&plain_link).await.unwrap();

    let mut encoded_link = ClipboardItem::new_text(
        "https://example.com/search?q=%E6%B5%8B%E8%AF%95".to_string(),
        meta.clone(),
    );
    encoded_link.type_ = "link".to_string();
    encoded_link.created_at = fixed_now - 20;
    encoded_link.updated_at = fixed_now - 20;
    harness.manager.insert_item(&encoded_link).await.unwrap();

    let mut bare_email = ClipboardItem::new_text("ops@example.com".to_string(), meta.clone());
    bare_email.created_at = fixed_now - 30;
    bare_email.updated_at = fixed_now - 30;
    harness.manager.insert_item(&bare_email).await.unwrap();

    let mut mixed_text = ClipboardItem::new_text(
        "【系统】验证码 839204，详情见 https://example.com/info".to_string(),
        meta.clone(),
    );
    mixed_text.created_at = fixed_now - 40;
    mixed_text.updated_at = fixed_now - 40;
    harness.manager.insert_item(&mixed_text).await.unwrap();

    let mut img_item = ClipboardItem::new_text(String::new(), meta);
    img_item.type_ = "image".to_string();
    img_item.ocr_text = Some("登录验证码 718293".to_string());
    img_item.created_at = fixed_now - 50;
    img_item.updated_at = fixed_now - 50;
    harness.manager.insert_item(&img_item).await.unwrap();

    harness.presenter.dispatch(PresenterAction::Initialize).await.unwrap();
    harness.presenter.dispatch(PresenterAction::SetPanelVisible(true)).await.unwrap();

    // Index 0: pure link -> no duplicate quick_entities pill.
    let p0 = harness.presenter.snapshot().preview.clone().expect("plain link preview");
    assert!(p0.quick_entities.is_empty(), "plain link should not emit quick_entities: {:?}", p0.quick_entities);

    // Index 1: percent-encoded link -> no duplicate quick_entities pill, UrlDecode transform retained.
    harness.presenter.dispatch(PresenterAction::FocusIndex(1)).await.unwrap();
    let p1 = harness.presenter.snapshot().preview.clone().expect("encoded link preview");
    assert!(p1.quick_entities.is_empty(), "encoded link should not emit quick_entities: {:?}", p1.quick_entities);
    assert!(
        p1.available_transforms.iter().any(|t| t.id == TransformRuleId::UrlDecode),
        "encoded link should keep UrlDecode transform: {:?}",
        p1.available_transforms
    );

    // Index 2: bare single-entity text -> no duplicate quick_entities pill.
    harness.presenter.dispatch(PresenterAction::FocusIndex(2)).await.unwrap();
    let p2 = harness.presenter.snapshot().preview.clone().expect("bare email preview");
    assert!(p2.quick_entities.is_empty(), "bare email text should not emit duplicate quick_entity: {:?}", p2.quick_entities);

    // Index 3: mixed text -> both OTP and URL remain actionable quick_entities.
    harness.presenter.dispatch(PresenterAction::FocusIndex(3)).await.unwrap();
    let p3 = harness.presenter.snapshot().preview.clone().expect("mixed text preview");
    assert!(
        p3.quick_entities.iter().any(|e| e.kind == QuickEntityKind::VerificationCode && e.value == "839204"),
        "mixed text should keep OTP entity: {:?}",
        p3.quick_entities
    );
    assert!(
        p3.quick_entities.iter().any(|e| e.kind == QuickEntityKind::Url && e.value == "https://example.com/info"),
        "mixed text should keep URL entity: {:?}",
        p3.quick_entities
    );

    // Index 4: image with OCR OTP -> OTP pill remains available.
    harness.presenter.dispatch(PresenterAction::FocusIndex(4)).await.unwrap();
    let p4 = harness.presenter.snapshot().preview.clone().expect("image preview");
    assert!(
        p4.quick_entities.iter().any(|e| e.kind == QuickEntityKind::VerificationCode && e.value == "718293"),
        "image OCR should keep OTP entity: {:?}",
        p4.quick_entities
    );
}

#[tokio::test]
async fn preview_stats_and_titlebar_status_format_bilingually() {
    use crate::i18n::{Locale, hud};

    let fixed_now = 1_775_160_000;
    let harness = setup_harness_at_clock(fixed_now).await;
    let meta = WindowMetadata {
        source_app: "Notes".to_string(),
        window_title: "Memo".to_string(),
        source_url: None,
        is_self: false,
    };
    let mut multi = ClipboardItem::new_text("line 1\nline 2\nline 3".to_string(), meta.clone());
    multi.created_at = fixed_now - 10;
    multi.updated_at = fixed_now - 10;
    harness.manager.insert_item(&multi).await.unwrap();

    let mut img_item = ClipboardItem::new_text(String::new(), meta);
    img_item.type_ = "image".to_string();
    img_item.ocr_text = Some("ocr text".to_string());
    img_item.created_at = fixed_now - 20;
    img_item.updated_at = fixed_now - 20;
    harness.manager.insert_item(&img_item).await.unwrap();

    harness.presenter.dispatch(PresenterAction::Initialize).await.unwrap();
    harness.presenter.dispatch(PresenterAction::SetPanelVisible(true)).await.unwrap();

    let p0 = harness.presenter.snapshot().preview.clone().expect("multi-line preview");
    assert_eq!(p0.char_count, "line 1\nline 2\nline 3".chars().count());
    assert_eq!(p0.line_count, 3);

    harness.presenter.dispatch(PresenterAction::FocusIndex(1)).await.unwrap();
    let p1 = harness.presenter.snapshot().preview.clone().expect("image preview");
    assert_eq!((p1.char_count, p1.line_count), (0, 0));

    assert_eq!(hud::preview_content_stats(Locale::ZhCn, 20, 3), "20 字 · 3 行");
    assert_eq!(hud::preview_content_stats(Locale::EnUs, 12, 1), "12 chars · 1 line");
    assert_eq!(hud::preview_content_stats(Locale::EnUs, 20, 3), "20 chars · 3 lines");
}

#[tokio::test]
async fn idle_trim_delays_use_tight_tiered_schedule_and_tag_facets_cache_tracks_dirty_state() {
    use crate::ports::{
        DEEP_IDLE_MEMORY_TRIM_DELAY, IDLE_MEMORY_TRIM_DELAY, WORKING_SET_EMPTY_IDLE_DELAY,
    };

    assert_eq!(IDLE_MEMORY_TRIM_DELAY, Duration::from_secs(15));
    assert_eq!(DEEP_IDLE_MEMORY_TRIM_DELAY, Duration::from_secs(60));
    assert_eq!(WORKING_SET_EMPTY_IDLE_DELAY, Duration::from_secs(3600));

    let fixed_now = 1_775_170_000;
    let harness = setup_harness_at_clock(fixed_now).await;
    for i in 0..25 {
        let tags = if i == 0 { &["init"][..] } else { &[][..] };
        insert_timed_text(&harness.manager, &format!("item-{i:02}"), fixed_now - i, false, tags)
            .await;
    }

    harness.presenter.dispatch(PresenterAction::Initialize).await.unwrap();
    harness.presenter.dispatch(PresenterAction::SetPanelVisible(true)).await.unwrap();
    assert_eq!(harness.presenter.snapshot().tag_facets.len(), 1);
    assert!(!harness.presenter.state.lock().await.tag_facets_dirty);

    // Search, type filter, LoadMore, and clean hide/show roundtrip keep tag_facets cache clean.
    harness.presenter.dispatch(PresenterAction::SearchImmediate("item-0".into())).await.unwrap();
    harness.presenter.dispatch(PresenterAction::SetTypeFilter(ContentTypeFilter::Text)).await.unwrap();
    harness.presenter.dispatch(PresenterAction::ClearActiveFilters).await.unwrap();
    harness.presenter.dispatch(PresenterAction::SetPanelVisible(false)).await.unwrap();
    assert!(!harness.presenter.state.lock().await.tag_facets_dirty);
    harness.presenter.dispatch(PresenterAction::SetPanelVisible(true)).await.unwrap();
    assert!(!harness.presenter.state.lock().await.tag_facets_dirty);

    // Insert a tagged item directly in DB and signal RefreshFromCore while hidden:
    // - retains <= HIDDEN_RETAINED_ITEMS
    // - updates today_count and latest_capture_seq
    // - defers tag_facets refresh until SetPanelVisible(true)
    let real_now = chrono::Utc::now().timestamp();
    let before_seq = harness.presenter.snapshot().latest_capture_seq;
    let before_today = harness.presenter.snapshot().today_count;
    harness.presenter.dispatch(PresenterAction::SetPanelVisible(false)).await.unwrap();
    insert_timed_text(&harness.manager, "fresh-tagged", real_now, false, &["urgent"]).await;
    harness.presenter.dispatch(PresenterAction::RefreshFromCore).await.unwrap();

    let hidden_snap = harness.presenter.snapshot();
    assert!(hidden_snap.cards.len() <= crate::presenter::HIDDEN_RETAINED_ITEMS);
    assert_eq!(hidden_snap.today_count, before_today + 1);
    assert!(hidden_snap.latest_capture_seq > before_seq);
    assert!(harness.presenter.state.lock().await.tag_facets_dirty);
    assert!(
        !hidden_snap.tag_facets.iter().any(|f| f.tag == "urgent"),
        "hidden RefreshFromCore should defer get_tag_facets until wake"
    );

    // Waking restores full list and refreshes tag_facets.
    harness.presenter.dispatch(PresenterAction::SetPanelVisible(true)).await.unwrap();
    let woken = harness.presenter.snapshot();
    assert_eq!(woken.cards.len(), 26);
    assert!(woken.tag_facets.iter().any(|f| f.tag == "urgent"));
    assert!(!harness.presenter.state.lock().await.tag_facets_dirty);

    // Direct tag mutation invalidates and refreshes facets immediately when visible.
    let top_id = woken.cards[0].id.to_string();
    harness
        .presenter
        .dispatch(PresenterAction::SetItemTags {
            item_id: top_id,
            tags: vec!["urgent".into(), "followup".into()],
        })
        .await
        .unwrap();
    let updated = harness.presenter.snapshot();
    assert!(updated.tag_facets.iter().any(|f| f.tag == "followup"));
    assert!(!harness.presenter.state.lock().await.tag_facets_dirty);

    // Switching surface refreshes facets for Collection surface.
    harness.presenter.dispatch(PresenterAction::SetSurfaceMode(SurfaceMode::Collection)).await.unwrap();
    assert_eq!(
        harness.presenter.state.lock().await.tag_facets_surface,
        Some(SurfaceMode::Collection)
    );
    assert!(harness.presenter.snapshot().tag_facets.is_empty());
}

#[tokio::test]
async fn focus_navigation_skips_full_hydration_when_preview_closed_and_hydrates_on_open() {
    let fixed_now = 1_775_170_000;
    let harness = setup_harness_at_clock(fixed_now).await;
    let long_body = "LONG_BODY_PREFIX_".to_string() + &"x".repeat(4_000) + "_UNIQUE_TAIL_MARKER";
    insert_timed_text(&harness.manager, "short top item", fixed_now, false, &[]).await;
    insert_timed_text(&harness.manager, &long_body, fixed_now - 10, false, &[]).await;

    harness.presenter.dispatch(PresenterAction::Initialize).await.unwrap();
    harness.presenter.dispatch(PresenterAction::SetPanelVisible(true)).await.unwrap();

    // Closing preview drawer does not bump revision or trigger DB read on MoveFocusDown.
    let rev_before_close = harness.presenter.snapshot().revision;
    harness.presenter.dispatch(PresenterAction::SetPreviewOpen(false)).await.unwrap();
    assert_eq!(harness.presenter.snapshot().revision, rev_before_close);

    harness.presenter.dispatch(PresenterAction::MoveFocusDown).await.unwrap();
    let light_snap = harness.presenter.snapshot();
    assert_eq!(light_snap.focused_index, Some(1));
    assert!(!light_snap.cards[0].is_focused);
    assert!(light_snap.cards[1].is_focused);
    let light_preview = light_snap.preview.as_ref().expect("light preview exists");
    assert!(
        !light_preview.body_text.contains("_UNIQUE_TAIL_MARKER"),
        "closed preview must skip full DB hydration during arrow navigation"
    );

    // Opening preview drawer immediately hydrates the full untruncated item body.
    harness.presenter.dispatch(PresenterAction::SetPreviewOpen(true)).await.unwrap();
    let full_snap = harness.presenter.snapshot();
    let full_preview = full_snap.preview.as_ref().expect("full preview exists");
    assert!(
        full_preview.body_text.contains("_UNIQUE_TAIL_MARKER"),
        "opening preview must hydrate full body on demand"
    );
}

#[tokio::test]
async fn initialize_for_startup_minimized_skips_tag_facets_and_hydrates_on_first_reveal() {
    let now_ts = chrono::Utc::now().timestamp();
    let harness_min = setup_harness_at_clock(now_ts).await;
    for idx in 0..25 {
        insert_timed_text(
            &harness_min.manager,
            &format!("startup item {idx}"),
            now_ts - idx,
            false,
            &["work"],
        )
        .await;
    }
    let cfg = qollect_core::config::GeneralConfig::default();
    harness_min
        .presenter
        .initialize_for_startup(false, &cfg)
        .await
        .unwrap();
    let min_snap = harness_min.presenter.snapshot();
    assert_eq!(min_snap.revision, 1);
    assert_eq!(min_snap.cards.len(), 16);
    assert!(min_snap.tag_facets.is_empty());
    assert!(min_snap.preview.is_none());
    assert_eq!(min_snap.today_count, 25);

    harness_min
        .presenter
        .dispatch(PresenterAction::SetPanelVisible(true))
        .await
        .unwrap();
    let woken = harness_min.presenter.snapshot();
    assert_eq!(woken.cards.len(), 25);
    assert!(!woken.tag_facets.is_empty());
    assert!(woken.preview.is_some());

    let harness_vis = setup_harness_at_clock(now_ts).await;
    for idx in 0..25 {
        insert_timed_text(
            &harness_vis.manager,
            &format!("visible item {idx}"),
            now_ts - idx,
            false,
            &["work"],
        )
        .await;
    }
    harness_vis
        .presenter
        .initialize_for_startup(true, &cfg)
        .await
        .unwrap();
    let vis_snap = harness_vis.presenter.snapshot();
    assert_eq!(vis_snap.revision, 1);
    assert_eq!(vis_snap.cards.len(), 25);
    assert!(vis_snap.preview.is_some());
    assert!(!vis_snap.tag_facets.is_empty());
}

#[tokio::test]
async fn hiding_panel_clears_selection_when_queue_off_and_preserves_when_queue_active() {
    let fixed_now = 1_775_190_000;
    let harness = setup_harness_at_clock(fixed_now).await;
    insert_timed_text(&harness.manager, "item a", fixed_now, false, &[]).await;
    insert_timed_text(&harness.manager, "item b", fixed_now - 10, false, &[]).await;

    harness.presenter.dispatch(PresenterAction::Initialize).await.unwrap();
    harness.presenter.dispatch(PresenterAction::SetPanelVisible(true)).await.unwrap();
    let id_a = harness.presenter.snapshot().cards[0].id.to_string();

    // Queue Off: accidental multi-select clears on hide.
    harness.presenter.dispatch(PresenterAction::ToggleSelectItem(id_a.clone())).await.unwrap();
    assert_eq!(harness.presenter.snapshot().selected_ids, vec![id_a.clone()]);
    harness.presenter.dispatch(PresenterAction::SetPanelVisible(false)).await.unwrap();
    assert!(harness.presenter.snapshot().selected_ids.is_empty());

    // Queue Fifo: active sequential paste queue survives hide/re-open.
    harness.presenter.dispatch(PresenterAction::SetPanelVisible(true)).await.unwrap();
    harness.presenter.dispatch(PresenterAction::SetPasteQueueMode(PasteQueueMode::Fifo)).await.unwrap();
    harness.presenter.dispatch(PresenterAction::ToggleSelectItem(id_a.clone())).await.unwrap();
    harness.presenter.dispatch(PresenterAction::SetPanelVisible(false)).await.unwrap();
    assert_eq!(harness.presenter.snapshot().selected_ids, vec![id_a]);
}

#[tokio::test]
async fn arrow_navigation_emits_ensure_visible_and_zero_hit_search_skips_recent_history() {
    let fixed_now = 1_775_200_000;
    let harness = setup_harness_at_clock(fixed_now).await;
    insert_timed_text(&harness.manager, "alpha record", fixed_now, false, &[]).await;
    insert_timed_text(&harness.manager, "beta record", fixed_now - 86_400, false, &[]).await;

    harness.presenter.dispatch(PresenterAction::Initialize).await.unwrap();
    harness.presenter.dispatch(PresenterAction::SetPanelVisible(true)).await.unwrap();

    let fx_down = harness.presenter.dispatch(PresenterAction::MoveFocusDown).await.unwrap();
    assert!(fx_down.contains(&ShellEffect::EnsureCardVisible(1)));
    assert!(!fx_down.contains(&ShellEffect::ScrollToCardIndex(1)));

    let fx_up = harness.presenter.dispatch(PresenterAction::MoveFocusUp).await.unwrap();
    assert!(fx_up.contains(&ShellEffect::EnsureCardVisible(0)));

    let fx_jump = harness
        .presenter
        .dispatch(PresenterAction::JumpToTimelineBucket(TimelineBucket::Yesterday))
        .await
        .unwrap();
    assert!(fx_jump.contains(&ShellEffect::ScrollToCardIndex(1)));

    // Zero-hit typos must not pollute recent_searches.
    harness
        .presenter
        .dispatch(PresenterAction::SearchImmediate("nonexistent_typo_xyz".into()))
        .await
        .unwrap();
    assert!(harness.presenter.snapshot().active_filter.recent_searches.is_empty());

    // Matching query records cleanly.
    harness
        .presenter
        .dispatch(PresenterAction::SearchImmediate("alpha".into()))
        .await
        .unwrap();
    assert_eq!(
        harness.presenter.snapshot().active_filter.recent_searches,
        vec!["alpha"]
    );
}

#[tokio::test]
async fn copy_item_only_plain_text_does_not_overwrite_clipboard_with_empty_string_for_unocrd_image() {
    let fixed_now = 1_775_205_000;
    let harness = setup_harness_at_clock(fixed_now).await;

    let img_path = harness.manager.image_dir().join("sample_no_ocr.png");
    std::fs::create_dir_all(img_path.parent().unwrap()).unwrap();
    std::fs::write(&img_path, b"fake-png-bytes").unwrap();

    let mut img_item = ClipboardItem::new_text(
        String::new(),
        WindowMetadata {
            source_app: "SnippingTool".into(),
            window_title: String::new(),
            source_url: None,
            is_self: false,
        },
    );
    img_item.type_ = "image".into();
    img_item.image_paths = Some(serde_json::json!({ "original": img_path.to_string_lossy() }).to_string());
    img_item.created_at = fixed_now;
    img_item.updated_at = fixed_now;
    let img_id = img_item.id.clone();
    harness.manager.insert_item(&img_item).await.unwrap();

    harness.presenter.dispatch(PresenterAction::Initialize).await.unwrap();
    let fx = harness
        .presenter
        .dispatch(PresenterAction::CopyItemOnly {
            item_id: img_id,
            plain_text_only: true,
        })
        .await
        .unwrap();
    let toast = fx.iter().find_map(|e| match e {
        ShellEffect::ToastFeedback { message } => Some(message.as_str()),
        _ => None,
    });
    assert!(
        toast.is_some_and(|m| !m.contains("纯文本") && !m.contains("plain text")),
        "un-OCR'd image should fall back to standard image copy instead of empty plain text: {toast:?}"
    );
}

#[tokio::test]
async fn cross_search_selection_survives_queue_resets_on_drain_and_shift_range_narrows_cleanly() {
    let fixed_now = 1_775_210_000;
    let harness = setup_harness_at_clock(fixed_now).await;
    let id1 = insert_timed_text(&harness.manager, "contract alpha", fixed_now, false, &[]).await;
    let id2 = insert_timed_text(&harness.manager, "middle beta", fixed_now - 10, false, &[]).await;
    let id3 = insert_timed_text(&harness.manager, "account gamma", fixed_now - 20, false, &[]).await;

    harness.presenter.dispatch(PresenterAction::Initialize).await.unwrap();
    harness.presenter.dispatch(PresenterAction::SetPanelVisible(true)).await.unwrap();

    // Cross-search multi-select: select id1 under "contract", then search "account" and add id3.
    harness.presenter.dispatch(PresenterAction::SearchImmediate("contract".into())).await.unwrap();
    harness.presenter.dispatch(PresenterAction::ToggleSelectItem(id1.clone())).await.unwrap();
    harness.presenter.dispatch(PresenterAction::SearchImmediate("account".into())).await.unwrap();
    assert_eq!(harness.presenter.snapshot().selected_ids, vec![id1.clone()]);
    harness.presenter.dispatch(PresenterAction::ToggleSelectItem(id3.clone())).await.unwrap();
    assert_eq!(harness.presenter.snapshot().selected_ids, vec![id1.clone(), id3.clone()]);

    // Unified default merge separator is "\n".
    harness.presenter.dispatch(PresenterAction::CopyMergedSelected { separator: None }).await.unwrap();
    let written = harness.clipboard.take_written();
    assert_eq!(
        written.last().map(String::as_str),
        Some("contract alpha\naccount gamma")
    );

    // Queue drain resets queue_mode back to Off so future multi-select never gets stuck pinned.
    harness.presenter.dispatch(PresenterAction::SetPasteQueueMode(PasteQueueMode::Fifo)).await.unwrap();
    harness.presenter.dispatch(PresenterAction::ConfirmPaste { plain_text_only: false }).await.unwrap();
    assert_eq!(harness.presenter.snapshot().queue_mode, PasteQueueMode::Fifo);
    assert_eq!(harness.presenter.snapshot().selected_ids, vec![id3.clone()]);
    harness.presenter.dispatch(PresenterAction::ConfirmPaste { plain_text_only: false }).await.unwrap();
    assert!(harness.presenter.snapshot().selected_ids.is_empty());
    assert_eq!(harness.presenter.snapshot().queue_mode, PasteQueueMode::Off);

    // Shift+Click range from fixed anchor can both expand (0..=2) and narrow back (0..=1).
    harness.presenter.dispatch(PresenterAction::SetPanelVisible(true)).await.unwrap();
    harness.presenter.dispatch(PresenterAction::ClearActiveFilters).await.unwrap();
    harness.presenter.dispatch(PresenterAction::ToggleSelectItem(id1.clone())).await.unwrap();
    assert_eq!(harness.presenter.snapshot().focused_index, Some(0));
    harness.presenter.dispatch(PresenterAction::SelectRangeTo { item_id: id3.clone() }).await.unwrap();
    assert_eq!(harness.presenter.snapshot().selected_ids, vec![id1.clone(), id2.clone(), id3.clone()]);
    harness.presenter.dispatch(PresenterAction::SelectRangeTo { item_id: id2.clone() }).await.unwrap();
    assert_eq!(harness.presenter.snapshot().selected_ids, vec![id1.clone(), id2.clone()]);
}

#[test]
fn extract_quick_entities_prioritizes_otp_and_meeting_before_url() {
    let msg = "访问 https://login.example.com/auth 或联系 help@example.com ，本次验证码 482913 ，会议号 987-654-321";
    let entities = crate::format::extract_quick_entities(msg);
    assert_eq!(entities.first().map(|e| e.kind), Some(QuickEntityKind::VerificationCode));
    assert_eq!(entities.first().map(|e| e.value.as_str()), Some("482913"));
    assert_eq!(entities.get(1).map(|e| e.kind), Some(QuickEntityKind::MeetingId));
    assert!(entities.iter().any(|e| e.kind == QuickEntityKind::Url));
    assert!(entities.iter().any(|e| e.kind == QuickEntityKind::Email));
}

#[test]
fn extract_quick_entities_handles_unspaced_cjk_mixed_email_and_url() {
    let msg = "联系help@example.com，详情https://login.example.com/guide。本次验证码482913！";
    let entities = crate::format::extract_quick_entities(msg);
    assert_eq!(entities.first().map(|e| e.kind), Some(QuickEntityKind::VerificationCode));
    assert_eq!(entities.first().map(|e| e.value.as_str()), Some("482913"));
    assert!(entities.iter().any(|e| e.kind == QuickEntityKind::Email && e.value == "help@example.com"));
    assert!(entities.iter().any(|e| e.kind == QuickEntityKind::Url && e.value == "https://login.example.com/guide"));
}

#[tokio::test]
async fn refresh_preserves_focus_while_preview_open_and_clear_ephemeral_bumps_seq() {
    let fixed_now = 1_775_220_000;
    let harness = setup_harness_at_clock(fixed_now).await;
    let id1 = insert_timed_text(&harness.manager, "older record", fixed_now - 20, false, &[]).await;
    harness.presenter.dispatch(PresenterAction::Initialize).await.unwrap();
    harness.presenter.dispatch(PresenterAction::SetPanelVisible(true)).await.unwrap();
    harness.presenter.dispatch(PresenterAction::SetPreviewOpen(true)).await.unwrap();
    assert_eq!(harness.presenter.snapshot().focused_index, Some(0));

    // New item arrives while user is inspecting id1 in the preview drawer: focus stays on id1.
    insert_timed_text(&harness.manager, "brand new record", fixed_now, false, &[]).await;
    harness.presenter.dispatch(PresenterAction::RefreshFromCore).await.unwrap();
    let snap = harness.presenter.snapshot();
    assert_eq!(
        snap.focused_index.and_then(|i| snap.cards.get(i)).map(|c| c.id.as_ref()),
        Some(id1.as_str())
    );

    // clear_ephemeral_ui_state resets filters/queue and bumps data_cleared_seq for UI cache wipe.
    let seq_before = snap.data_cleared_seq;
    harness.presenter.dispatch(PresenterAction::SetPasteQueueMode(PasteQueueMode::Fifo)).await.unwrap();
    harness.presenter.dispatch(PresenterAction::SearchImmediate("record".into())).await.unwrap();
    harness.presenter.clear_ephemeral_ui_state().await;
    harness.presenter.dispatch(PresenterAction::RefreshFromCore).await.unwrap();
    let after = harness.presenter.snapshot();
    assert!(after.data_cleared_seq > seq_before);
    assert_eq!(after.queue_mode, PasteQueueMode::Off);
    assert!(after.active_filter.input_query.is_empty());
}

#[tokio::test]
async fn keyboard_paging_range_select_source_filter_pin_fav_and_timeline_toast() {
    let fixed_now = 1_775_230_000;
    let harness = setup_harness_at_clock(fixed_now).await;
    let mut ids = Vec::new();
    for i in 0..10 {
        let mut item = ClipboardItem::new_text(
            format!("item-{i}"),
            WindowMetadata {
                source_app: if i % 2 == 0 { "VSCode".into() } else { "Chrome".into() },
                window_title: String::new(),
                source_url: None,
                is_self: false,
            },
        );
        item.created_at = fixed_now - (10 - i) as i64 * 10;
        item.updated_at = item.created_at;
        item.is_favorite = i < 3;
        harness.manager.insert_item(&item).await.unwrap();
        if i < 3 {
            harness.manager.set_favorite(&item.id, true).await.unwrap();
        }
        ids.push(item.id);
    }

    harness.presenter.dispatch(PresenterAction::Initialize).await.unwrap();
    harness.presenter.dispatch(PresenterAction::SetPanelVisible(true)).await.unwrap();

    // PageDown / PageUp / First / Last
    harness.presenter.dispatch(PresenterAction::MoveFocusPageDown).await.unwrap();
    assert_eq!(harness.presenter.snapshot().focused_index, Some(8));
    harness.presenter.dispatch(PresenterAction::MoveFocusLast).await.unwrap();
    assert_eq!(harness.presenter.snapshot().focused_index, Some(9));
    harness.presenter.dispatch(PresenterAction::MoveFocusFirst).await.unwrap();
    assert_eq!(harness.presenter.snapshot().focused_index, Some(0));

    // Shift+Down range selection
    harness.presenter.dispatch(PresenterAction::ExtendSelectionDown).await.unwrap();
    harness.presenter.dispatch(PresenterAction::ExtendSelectionDown).await.unwrap();
    assert_eq!(harness.presenter.snapshot().selected_ids.len(), 3);
    harness.presenter.dispatch(PresenterAction::ExtendSelectionUp).await.unwrap();
    assert_eq!(harness.presenter.snapshot().selected_ids.len(), 2);

    // Source app filter
    harness.presenter.dispatch(PresenterAction::SetSourceFilter(Some("VSCode".into()))).await.unwrap();
    let src_snap = harness.presenter.snapshot();
    assert_eq!(src_snap.active_filter.source_app.as_deref(), Some("VSCode"));
    assert_eq!(src_snap.cards.len(), 5);
    assert!(src_snap.cards.iter().all(|c| c.source_app == "VSCode"));
    harness.presenter.dispatch(PresenterAction::SetSourceFilter(None)).await.unwrap();

    // Empty timeline bucket shows toast instead of silent no-op
    let eff = harness.presenter.dispatch(PresenterAction::JumpToTimelineBucket(TimelineBucket::Yesterday)).await.unwrap();
    assert!(eff.iter().any(|e| matches!(e, ShellEffect::ToastFeedback { .. })));

    // Pin favorite to top in Collection
    harness.presenter.dispatch(PresenterAction::SetSurfaceMode(SurfaceMode::Collection)).await.unwrap();
    let target_pin = ids[0].clone();
    harness.presenter.dispatch(PresenterAction::PinFavoriteToTop { item_id: target_pin.clone() }).await.unwrap();
    let coll_snap = harness.presenter.snapshot();
    assert_eq!(coll_snap.cards.first().map(|c| c.id.as_ref()), Some(target_pin.as_str()));
}

#[tokio::test]
async fn set_system_port_replays_cold_start_hud_position_mode_and_last_coords() {
    use parking_lot::Mutex as SyncMutex;

    struct RecordingPositionPort {
        modes: SyncMutex<Vec<String>>,
        coords: SyncMutex<Option<(i32, i32)>>,
    }

    impl crate::SystemIntegrationPort for RecordingPositionPort {
        fn set_hud_position_mode(&self, mode: &str) {
            self.modes.lock().push(mode.to_string());
        }
        fn record_last_hud_position(&self, x: i32, y: i32) {
            *self.coords.lock() = Some((x, y));
        }
        fn last_hud_position(&self) -> Option<(i32, i32)> {
            *self.coords.lock()
        }
    }

    let harness = setup_harness_at_clock(1_775_240_000).await;
    // Persist saved last HUD position in UI prefs before startup
    let saved_prefs = crate::UiLayoutPrefs {
        last_hud_x: Some(640),
        last_hud_y: Some(220),
        ..crate::UiLayoutPrefs::default()
    };
    harness
        .manager
        .config_repo()
        .save_raw_config_value(
            crate::UI_PREFS_CONFIG_KEY,
            &serde_json::to_string(&saved_prefs).unwrap(),
        )
        .await
        .unwrap();

    // Simulate AppRuntime::start calling initialize_for_startup BEFORE main.rs injects NativeSystemIntegrationPort
    let mut cfg = qollect_core::config::GeneralConfig::default();
    cfg.hud_position_mode = "last".to_string();
    harness
        .presenter
        .initialize_for_startup(false, &cfg)
        .await
        .unwrap();

    // Inject the real platform port after startup initialization
    let port = Arc::new(RecordingPositionPort {
        modes: SyncMutex::new(Vec::new()),
        coords: SyncMutex::new(None),
    });
    harness.presenter.set_system_port(port.clone());

    assert_eq!(port.modes.lock().as_slice(), &["last".to_string()]);
    assert_eq!(*port.coords.lock(), Some((640, 220)));
}
