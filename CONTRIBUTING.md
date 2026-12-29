# Contributing to Qollect

Thanks for considering a contribution to Qollect. Before proposing changes, keep the project's core product constraint in mind:

> **Instant hotkey -> millisecond search -> paste & go -> low-memory resident.**

Changes should stay focused, preserve low idle memory usage, avoid unnecessary background threads, and keep the interface uncluttered.

## Platform Focus

- **Windows 10/11** is the primary desktop delivery target (with graceful Windows 10 fallbacks for Windows 11 DWM features).
- **Linux** is supported for local development and CI verification (no Wayland native desktop claim).
- **macOS** is not an active desktop target.

## Architecture Overview

Qollect enforces a strict unidirectional 4-crate dependency graph plus a standalone Go service:

| Crate / Path | Responsibility | Boundary |
| :--- | :--- | :--- |
| `crates/qollect-core` | Domain models, SQLite/FTS5 storage, clipboard watcher, OCR/AI/translation guards, intranet SMTP email relay, offline QR generation, updater | Zero GUI dependencies |
| `crates/qollect-presenter` | State machine, `AppRuntime`, sync/async facades, `SettingsPresenter`, view-model projections | Zero GUI dependencies; no direct `sqlx` or `reqwest` |
| `crates/qollect-host` | OS / Win32 isolation (global hotkey, tray icon, single instance, window placement/corners/DWM, autostart, WorkingSet trim) | Cannot depend on `core` or `presenter` |
| `crates/qollect-gpui` | Thin native GPU UI shell powered by GPUI (`#![forbid(unsafe_code)]`) | No direct `qollect-core`, `tokio`, `sqlx`, `reqwest`, or `windows` FFI |
| `collector/` | Standalone Go self-hosted clipboard archive service | Independent build and deployment lifecycle |

These boundaries are enforced by automated firewall unit tests in the workspace.

## Local Build & Verification

### Prerequisites

- Rust stable toolchain (edition 2021/2024 as declared in crate manifests)
- Optional: Go toolchain if modifying `collector/`
- Optional: `x86_64-pc-windows-gnu` target for cross-checking Windows platform code from Linux

### Common Commands

```bash
# Run workspace tests
cargo test --workspace

# Check the non-test GPUI binary target when modifying qollect-gpui
cargo check -p qollect-gpui --bin qollect-gpui

# Targeted crate test loop
cargo test -p qollect-core --lib
cargo test -p qollect-presenter --lib
cargo test -p qollect-gpui --lib

# Cross-check Windows target (when editing qollect-host or Windows cfg paths)
RUSTFLAGS="-D warnings" cargo check -p qollect-host -p qollect-gpui --target x86_64-pc-windows-gnu

# Collector Go checks (only when editing collector/)
cd collector && go vet ./... && go test -race ./...
```

## Engineering Guidelines

1. **Zero `unsafe` in UI shell**: `qollect-gpui` keeps `#![forbid(unsafe_code)]`; isolate OS FFI strictly inside `qollect-host`.
2. **Modular file size**: Keep non-test production Rust files under 1,000 lines (800 recommended) by splitting along domain responsibilities.
3. **Regression tests required**: Bug fixes and state-machine refactors must include automated tests reproducing the issue.
4. **Dependency minimalism**: Before adding a crate, check its idle heap overhead, hidden background threads, transitive graph, and whether OS/SQLite/stdlib already solves the problem.
5. **UI consistency**: Use tokens from `crates/qollect-gpui/src/theme.rs` and verify both `Mini (320×450)` and `Normal (480×560)` sizes across History, Favorites, Preview Drawer, and Settings in both Light and Dark themes.
6. **Core capability note**: The optional intranet SMTP email relay (`qollect-core::email` and its `lettre` dependency) is a core supported workflow and must not be removed during cleanups.

## Pull Request Checklist

- Keep commits small and single-purpose.
- Run the relevant test commands above and note what you verified in the PR description.
- For UI changes, attach screenshots covering light/dark themes and compact (`Mini`) width when relevant.
- Update bilingual documentation (`README.md` / `README.zh-CN.md`) if user-facing behavior or shortcuts change.
