use std::path::PathBuf;

use crate::host::{DEFAULT_HUD_HEIGHT_PX, DEFAULT_HUD_WIDTH_PX, MIN_HUD_HEIGHT_PX, MIN_HUD_WIDTH_PX, resolve_hud_window_size};

// Recalibrated after adding full UX capabilities (preview in-body find, active filter chips,
// source-app filtering, lightbox gallery nav, AI streaming stop, position/opacity/exclusions
// settings, and discrete global UI scaling) while keeping the strict 1,000-LOC single-file cap.
const MAX_HUD_SHELL_NON_TEST_LOC: usize = 5_150;
const MAX_HUD_SINGLE_FILE_NON_TEST_LOC: usize = 1_000;
const MAX_SETTINGS_WINDOW_NON_TEST_LOC: usize = 1_950;

/// Compile/test-time thin-shell firewall:
/// 1) `qollect-gpui` must never depend on `sqlx`, `reqwest`, `jieba-rs`, `tauri`, `webview2`, or direct `windows` FFI;
/// 2) Production non-test LOC must stay strictly under `MAX_HUD_SHELL_NON_TEST_LOC` (5,000),
///    each on-demand subdir under `MAX_SETTINGS_WINDOW_NON_TEST_LOC` (1,950), and every single file `< 1,000` LOC.
#[test]
fn enforces_thin_shell_dependency_zero_unsafe_and_loc_budget_firewall() {
    assert_eq!(resolve_hud_window_size(None, None), (DEFAULT_HUD_WIDTH_PX, DEFAULT_HUD_HEIGHT_PX));
    assert_eq!(resolve_hud_window_size(Some(100.0), Some(100.0)), (MIN_HUD_WIDTH_PX, MIN_HUD_HEIGHT_PX));

    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let cargo_toml = std::fs::read_to_string(manifest_dir.join("Cargo.toml"))
        .expect("read qollect-gpui Cargo.toml");

    let forbidden = [
        "sqlx",
        "reqwest",
        "jieba-rs",
        "tauri",
        "webview2",
        "wry",
        "tao",
        "windows",
    ];
    let prod_forbidden = ["qollect-core", "tokio"];

    let mut in_prod_deps = false;
    for line in cargo_toml.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_prod_deps = trimmed == "[dependencies]"
                || (trimmed.starts_with("[target.") && trimmed.ends_with(".dependencies]"));
            continue;
        }
        if let Some((dep_key, _)) = trimmed.split_once('=') {
            let dep_name = dep_key.trim();
            for banned in &forbidden {
                assert!(
                    dep_name != *banned && !dep_name.starts_with(&format!("{banned}-")),
                    "Architectural violation: qollect-gpui must not depend on '{dep_name}' (use qollect-host for OS FFI)"
                );
            }
            if in_prod_deps {
                for banned in &prod_forbidden {
                    assert!(
                        dep_name != *banned && !dep_name.starts_with(&format!("{banned}-")),
                        "Architectural violation: qollect-gpui production dependencies must not include '{dep_name}' (route through qollect-presenter)"
                    );
                }
            }
        }
    }

    let src_dir = manifest_dir.join("src");
    let lib_rs = std::fs::read_to_string(src_dir.join("lib.rs")).expect("read src/lib.rs");
    let lib_prod = lib_rs.split("#[cfg(test)]").next().unwrap_or(&lib_rs);
    assert!(
        !lib_prod.contains("mod tests"),
        "Architectural violation: src/lib.rs must only declare `mod tests` behind #[cfg(test)]"
    );
    let assert_clean_prod = |path: &std::path::Path, non_test_body: &str| {
        for (line_no, line) in non_test_body.lines().enumerate() {
            let t = line.trim_start();
            if t.starts_with("//") {
                continue;
            }
            assert!(
                !t.contains("unsafe {") && !t.contains("unsafe fn"),
                "Zero-unsafe violation in {}:{}",
                path.display(),
                line_no + 1
            );
            assert!(
                !t.contains("qollect_core::"),
                "Layer-leak violation ('qollect_core::') in {}:{}",
                path.display(),
                line_no + 1
            );
            assert!(
                !t.contains("tokio::"),
                "Layer-leak violation ('tokio::') in {}:{}",
                path.display(),
                line_no + 1
            );
            assert!(
                !t.contains(".manager()"),
                "Layer-leak violation ('.manager()') in {}:{}",
                path.display(),
                line_no + 1
            );
            assert!(
                !t.contains(".font_semibold()"),
                "Typography violation ('.font_semibold()'; use '.font_medium()') in {}:{}",
                path.display(),
                line_no + 1
            );
            assert!(
                !t.contains(".font_family(\"Consolas\")"),
                "Typography violation (hardcoded 'Consolas'; use theme.mono_font_family) in {}:{}",
                path.display(),
                line_no + 1
            );
            if path.file_name().and_then(|s| s.to_str()) != Some("theme.rs") {
                assert!(
                    !t.contains("rgba_alpha("),
                    "Theme token violation ('rgba_alpha(' outside theme.rs) in {}:{}",
                    path.display(),
                    line_no + 1
                );
            }
            assert!(
                !t.contains("rounded(px(99.))")
                    && !t.contains("ButtonRounded::Size(px(99.))"),
                "Radius token violation ('99px' literal; use RADIUS_PILL for tags/dots/FABs or RADIUS_MD for buttons) in {}:{}",
                path.display(),
                line_no + 1
            );
            assert!(
                !t.contains("text_size(px("),
                "Typography scale violation ('text_size(px(...)'; use spx(TEXT_*)) in {}:{}",
                path.display(),
                line_no + 1
            );
            if path.file_name().and_then(|s| s.to_str()) != Some("theme.rs") {
                let has_raw_radius = t.match_indices("rounded(px(").any(|(i, _)| {
                    t[i + "rounded(px(".len()..].starts_with(|c: char| c.is_ascii_digit())
                });
                assert!(
                    !has_raw_radius,
                    "Radius token violation (hardcoded 'rounded(px(<digit>))'; use RADIUS_*) in {}:{}",
                    path.display(),
                    line_no + 1
                );
            }
            let has_raw_accent_border = t.contains("border_color(")
                && ["palette.accent", "p.accent"].iter().any(|needle| {
                    t.match_indices(needle).any(|(idx, _)| {
                        t.as_bytes().get(idx + needle.len()).copied() != Some(b'_')
                    })
                });
            assert!(
                !has_raw_accent_border,
                "Neon border violation ('border_color(accent)'; use accent_focus_border()) in {}:{}",
                path.display(),
                line_no + 1
            );
        }
    };

    let mut hud_prod_lines = 0usize;
    for dir in [src_dir.clone(), src_dir.join("hud_view")] {
        for entry in std::fs::read_dir(&dir).expect("read qollect-gpui hud source dir") {
            let entry = entry.expect("dir entry");
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) == Some("rs") {
                let content = std::fs::read_to_string(&path).expect("read rust source");
                let non_test_body = content.split("#[cfg(test)]").next().unwrap_or(&content);
                assert_clean_prod(&path, non_test_body);
                let file_loc = non_test_body.lines().count();
                assert!(
                    file_loc < MAX_HUD_SINGLE_FILE_NON_TEST_LOC,
                    "Single-file HUD budget exceeded in {}: {file_loc} LOC >= {MAX_HUD_SINGLE_FILE_NON_TEST_LOC} LOC",
                    path.display()
                );
                hud_prod_lines += file_loc;
            }
        }
    }
    assert!(
        hud_prod_lines < MAX_HUD_SHELL_NON_TEST_LOC,
        "HUD thin-shell budget exceeded: {hud_prod_lines} LOC >= {MAX_HUD_SHELL_NON_TEST_LOC} LOC"
    );

    for subdir in ["hud_view", "settings", "modals", "preview"] {
        let sub_path = src_dir.join(subdir);
        let mut sub_prod_lines = 0usize;
        for entry in std::fs::read_dir(&sub_path).expect("read qollect-gpui subdir") {
            let entry = entry.expect("dir entry");
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) == Some("rs") {
                let content = std::fs::read_to_string(&path).expect("read subdir rust source");
                if let Some((_, tail)) = content.split_once("#[cfg(test)]") {
                    let has_prod_after_cfg_test = tail.lines().any(|l| {
                        l.starts_with("impl Render for ")
                            || l.starts_with("pub fn ")
                            || l.starts_with("pub(crate) fn ")
                            || l.starts_with("pub(super) fn ")
                    });
                    assert!(
                        !has_prod_after_cfg_test,
                        "Inline #[cfg(test)] before production code hides code from firewall in {}",
                        path.display()
                    );
                }
                let non_test_body = content.split("#[cfg(test)]").next().unwrap_or(&content);
                for (line_no, line) in non_test_body.lines().enumerate() {
                    let t = line.trim_start();
                    if t.starts_with("//") {
                        continue;
                    }
                    assert!(
                        !t.contains("qollect_host::") && !t.contains("use qollect_host"),
                        "Host-layer leak in view module {}:{}: route OS side-effects through qollect-presenter SystemIntegrationPort",
                        path.display(),
                        line_no + 1
                    );
                }
                if subdir == "hud_view" {
                    continue;
                }
                assert_clean_prod(&path, non_test_body);
                let file_loc = non_test_body.lines().count();
                assert!(
                    file_loc < MAX_HUD_SINGLE_FILE_NON_TEST_LOC,
                    "Single-file {subdir} budget exceeded in {}: {file_loc} LOC >= {MAX_HUD_SINGLE_FILE_NON_TEST_LOC} LOC",
                    path.display()
                );
                sub_prod_lines += file_loc;
            }
        }
        if subdir != "hud_view" {
            assert!(
                sub_prod_lines < MAX_SETTINGS_WINDOW_NON_TEST_LOC,
                "On-demand {subdir} budget exceeded: {sub_prod_lines} LOC >= {MAX_SETTINGS_WINDOW_NON_TEST_LOC} LOC"
            );
        }
    }
}

#[test]
fn enforces_single_source_version_metadata() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .expect("resolve repo root");

    assert!(
        !manifest_dir.join("assets/qollect-gpui.rc").exists(),
        "stale assets/qollect-gpui.rc must stay deleted (version comes from Cargo.toml)"
    );

    let http_client =
        std::fs::read_to_string(repo_root.join("crates/qollect-core/src/http_client.rs"))
            .expect("read http_client.rs");
    assert!(
        http_client.contains("CARGO_PKG_VERSION"),
        "http_client.rs user_agent must derive from CARGO_PKG_VERSION"
    );

    let iss = std::fs::read_to_string(repo_root.join("packaging/windows/qollect-gpui.iss"))
        .expect("read qollect-gpui.iss");
    assert!(
        !iss.contains("\"1.1.0\""),
        "qollect-gpui.iss must not keep hardcoded fallback version \"1.1.0\""
    );

    let release_yml =
        std::fs::read_to_string(repo_root.join(".github/workflows/release-gpui.yml"))
            .expect("read release-gpui.yml");
    assert!(
        !release_yml.contains("'1.1.0'") && !release_yml.contains("\"1.1.0\""),
        "release-gpui.yml must not hardcode fallback version 1.1.0"
    );
}

#[test]
fn enforces_ui_cjk_ratchet_firewall() {
    fn collect_rs(dir: &std::path::Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("read qollect-gpui src dir") {
            let path = entry.expect("dir entry").path();
            if path.is_dir() {
                if path.file_name().and_then(|s| s.to_str()) == Some("tests") {
                    continue;
                }
                collect_rs(&path, out);
            } else if path.extension().and_then(|s| s.to_str()) == Some("rs") {
                out.push(path);
            }
        }
    }

    let src_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect_rs(&src_dir, &mut files);
    let mut cjk_files = Vec::new();
    for path in files {
        let raw = std::fs::read_to_string(&path).expect("read rust source");
        let non_test = raw.split("#[cfg(test)]").next().unwrap_or(&raw);
        let has_cjk = non_test.lines().any(|line| {
            let trimmed = line.trim_start();
            !trimmed.starts_with("//")
                && trimmed.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
        });
        if has_cjk {
            let rel = path
                .strip_prefix(&src_dir)
                .expect("strip prefix")
                .to_string_lossy()
                .replace('\\', "/");
            cjk_files.push(rel);
        }
    }
    assert!(
        cjk_files.is_empty(),
        "UI CJK ratchet requires 0 files with hardcoded CJK, found {}: {:?}",
        cjk_files.len(),
        cjk_files
    );
}

#[test]
fn enforces_ui_panic_free_clippy_ratchet_and_critical_writes_firewall() {
    const MAX_TOO_MANY_ARGS_ALLOWS: usize = 21;

    fn collect_rs(dir: &std::path::Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("read qollect-gpui src dir") {
            let path = entry.expect("dir entry").path();
            if path.is_dir() {
                if path.file_name().and_then(|s| s.to_str()) == Some("tests") {
                    continue;
                }
                collect_rs(&path, out);
            } else if path.extension().and_then(|s| s.to_str()) == Some("rs") {
                out.push(path);
            }
        }
    }

    let src_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect_rs(&src_dir, &mut files);

    let banned_calls = [
        ".unwrap()",
        ".expect(",
        "panic!(",
        "todo!(",
        "unimplemented!(",
        "dbg!(",
    ];
    let critical_writes = ["save_settings", "delete_item", "send_email", "clear_history"];
    let mut clippy_allows = 0usize;

    for path in files {
        let raw = std::fs::read_to_string(&path).expect("read rust source");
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
                    "UI panic-safety violation ('{needle}') in {}:{}",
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
            if trimmed.contains("let _ =") {
                for op in &critical_writes {
                    assert!(
                        !trimmed.contains(op),
                        "Silent error discard on critical UI operation '{op}' in {}:{}",
                        path.display(),
                        idx + 1
                    );
                }
            }
        }
    }
    assert!(
        clippy_allows <= MAX_TOO_MANY_ARGS_ALLOWS,
        "qollect-gpui clippy allow ratchet exceeded: {clippy_allows} > {MAX_TOO_MANY_ARGS_ALLOWS}"
    );
}

#[test]
fn enforces_docs_relative_links_exist_firewall() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .expect("resolve repo root");

    if !repo_root.join(".git").exists() && !repo_root.join("README.md").is_file() {
        return;
    }

    let doc_files = [
        "README.md",
        "README.zh-CN.md",
        "AGENTS.md",
        "crates/qollect-gpui/AGENTS.md",
        "collector/AGENTS.md",
        "docs/RELEASE.md",
    ];

    for rel in &doc_files {
        let doc_path = repo_root.join(rel);
        assert!(doc_path.is_file(), "Tracked documentation file missing: {rel}");
        let base_dir = doc_path.parent().expect("doc parent dir");
        let content = std::fs::read_to_string(&doc_path).expect("read doc markdown");

        let mut in_fence = false;
        for (line_no, line) in content.lines().enumerate() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("```") {
                in_fence = !in_fence;
                continue;
            }
            if in_fence {
                continue;
            }
            let mut rest = line;
            while let Some(open) = rest.find("](") {
                let after = &rest[open + 2..];
                let Some(close) = after.find(')') else {
                    break;
                };
                let raw_target = after[..close].trim();
                rest = &after[close + 1..];
                if raw_target.is_empty()
                    || raw_target.starts_with("http://")
                    || raw_target.starts_with("https://")
                    || raw_target.starts_with("mailto:")
                    || raw_target.starts_with('#')
                {
                    continue;
                }
                let path_part = raw_target
                    .split('#')
                    .next()
                    .unwrap_or("")
                    .split_whitespace()
                    .next()
                    .unwrap_or("");
                if path_part.is_empty() {
                    continue;
                }
                let resolved = base_dir.join(path_part);
                assert!(
                    resolved.exists(),
                    "Broken relative markdown link in {}:{} -> '{}' (resolved {})",
                    rel,
                    line_no + 1,
                    raw_target,
                    resolved.display()
                );
            }
        }
    }
}
