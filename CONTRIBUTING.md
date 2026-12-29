# Contributing to Qollect

Thanks for considering a contribution to Qollect. Before proposing changes, keep the project's core product constraint in mind:

> **Instant hotkey -> millisecond search -> paste & go -> low-memory resident.**

Changes should stay focused, preserve low idle memory usage, avoid unnecessary background threads, and keep the interface uncluttered.

## Platform Focus

- **Windows 10/11** is the primary desktop delivery target (with graceful Windows 10 fallbacks for Windows 11 DWM features).
- **Linux** is supported for local development and CI verification (no Wayland native desktop claim).
- **macOS** is not an active desktop target.

## Product Boundaries & Non-Goals (Read Before Opening a PR)

Qollect intentionally stays small and focused. Pull requests that introduce the following will be declined to protect wakeup speed, idle memory, and codebase simplicity:

| Non-Goal | Rationale |
| :--- | :--- |
| Floating desktop balls (360-style widgets) | Adds permanent visual clutter and background overlay state |
| Multiple always-on pinned sticky windows | Competes with the single transient HUD model |
| Plugin marketplace or script extension runtime | Raises idle memory, attack surface, and long-term API debt |
| UI Automation browser address scraping | Too slow and fragile; only lightweight `CF_HTML SourceURL:` is kept |
| Private Windows registry hacks (e.g. `NotifyIconSettings`) | Brittle across Windows builds |
| Migrating off GPUI or replacing the renderer | Violates the single native architecture bet |
| Removing the intranet SMTP email relay | `qollect-core::email` and `lettre` are a mandatory supported workflow |

Also avoid adding default "destroy and recreate HUD on idle" branches or permanent hidden feature flags.

## Issue-First Policy for Large Changes

- **Direct PR welcome**: Bug fixes with regression tests, documentation updates, small polish, and test coverage improvements.
- **Open an Issue first**: New user-facing features, new Rust dependencies, UI surface/navigation changes, multi-crate refactors, or anything touching `qollect-host` Win32 hooks. Use the [Feature Request template](.github/ISSUE_TEMPLATE/feature_request.yml) so scope, memory impact, and Non-Goals are aligned before you write code.

## Automated Architecture & Budget Firewalls

These limits are mechanically enforced by `cargo test` in CI:

- **4-crate unidirectional dependency graph**: `qollect-core` (zero GUI) <- `qollect-presenter` (zero GUI, zero direct `sqlx`/`reqwest`) <- `qollect-gpui` (no direct `qollect-core`, `tokio`, `sqlx`, `reqwest`, or `windows` FFI); `qollect-host` cannot depend on `core` or `presenter`.
- **Zero `unsafe` in UI shell**: `qollect-gpui` carries `#![forbid(unsafe_code)]`; OS FFI lives strictly in `qollect-host`.
- **Single-file LOC limit**: Every non-test production Rust file across all 4 crates (`qollect-core`, `qollect-presenter`, `qollect-host`, `qollect-gpui`) must remain `< 1,000` lines (`<= 800` recommended). Split tests into sibling `tests.rs` or `crates/qollect-gpui/src/tests/`.
- **UI shell & view budgets**: `qollect-gpui` HUD core (`src/*.rs` + `src/hud_view/*.rs`) must stay `< 4,250` non-test LOC; each on-demand view subdir (`settings`, `modals`, `preview`) must stay `< 1,800` non-test LOC.
- **Design & i18n ratchets**: Use `theme.rs` tokens (no raw `rounded(px(<digit>))`, no `rgba_alpha(` outside `theme.rs`, no neon `border_color(accent)`), and keep zero hardcoded production CJK outside `crates/qollect-presenter/src/i18n/`.
- **Mandatory core capability guard**: `enforces_mandatory_email_relay_feature_present` ensures the intranet SMTP relay (`qollect-core::email` + `lettre`) stays intact.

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
