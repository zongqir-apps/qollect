English | [简体中文](README.zh-CN.md)

# Qollect

A fast, native **Windows 10/11** clipboard manager built with **Rust + GPUI** (zero WebView2 / Electron), paired with an optional self-hosted Go archive service (`collector/`).

> **Instant hotkey -> millisecond search -> paste & go -> low-memory resident.**

## Screenshots

| Light · Normal (`480×560`) | Dark · Normal (`480×560`) | Light · Mini (`320×450`) |
| :---: | :---: | :---: |
| <img src="docs/screenshots/hud-light-normal.png" alt="Qollect Light Normal with JSON syntax highlighting" width="270" /> | <img src="docs/screenshots/hud-dark-normal.png" alt="Qollect Dark Normal with JSON syntax highlighting" width="270" /> | <img src="docs/screenshots/hud-light-mini.png" alt="Qollect Light Mini compact stream" width="180" /> |

## Platform Focus

Qollect deliberately focuses on **Windows 10/11 as its sole first-class desktop delivery target**:

- **Windows 10/11**: Native GPU rendering, global hotkey, system tray, DPI-aware window clamping, OS font mapping, and Win10 fallbacks for Windows 11 DWM features.
- **Linux**: Supported for local development and CI verification only (no native Wayland desktop claim).
- **macOS**: Not an active desktop target.

## How Qollect Compares

Rather than competing on cross-platform checkboxes or plugin ecosystems, Qollect targets the gap between ultra-light legacy Win32 tools and heavy WebView/Electron apps:

| Tool | Runtime / Memory Approach | UI & Themes | Search & Smart Actions | Platform Focus | Trade-offs |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **Qollect** | Native Rust + GPUI (zero WebView2 / Electron), bounded caches, WorkingSet trim | Modern Light & Dark mineral themes, `Mini` & `Normal` densities | SQLite FTS5, `#tag`, paste queues, transforms, quick entities, offline QR, opt-in OCR/AI/SMTP | Windows 10/11 only | Newer GPUI renderer; unsigned indie installers |
| **Windows `Win+V`** | Built into OS | Minimal system flyout | Basic text/image/pin history | Windows 10/11 | Zero install, but no search, tags, or transforms |
| **Ditto** | Native Win32 C++ | Classic utility UI | Mature search, network sync, scripting | Windows | Battle-tested stability; dated visual ergonomics |
| **EcoPaste** | Tauri (WebView2 on Windows) | Modern cross-platform UI | History, favorites, OCR, grouping | Windows / macOS / Linux | Broad platform reach; WebView2 runtime overhead |
| **CopyQ** | Qt C++ | Functional desktop UI | Powerful scripting, tabs, custom commands | Windows / macOS / Linux | Extremely extensible; heavier UX and steeper setup |

## Key Features

- **Zero-config core workflow**: Press `Alt+X`, type immediately to filter via SQLite FTS5, hit `Enter` to paste and hide back to the tray.
- **Dual density modes & dual themes**: Switch between compact `Mini (320×450)` and `Normal (480×560)` layouts across History and Favorites views, with calibrated Light and Dark mineral palettes.
- **Fast retrieval & organization**: Inline `#tag` autocomplete, type filters, `AND/OR` tag facets, date buckets (`Alt+1..4`), quick inline notes (`F2`), multi-select, and FIFO/LIFO paste queues (`Alt+Q`).
- **Smart preview & local transforms**: Syntax-aware previews, color swatches, URL decode, Base64 decode, JSON pretty/compact, timestamp conversion, mixed-text/OCR quick-entity pills (OTP codes, emails, meeting IDs, embedded links), and offline QR sharing.
- **Strict cache discipline**: Thumbnails are capped at `640px`, full-resolution images decode only inside the Lightbox, and hiding the HUD clears image caches and trims the working set.
- **Opt-in integrations (disabled by default, zero idle overhead)**:
  - **Local / AI OCR**: Extract text from copied screenshots on demand or automatically.
  - **AI assistant & auto-tagging**: Bring your own API credentials; sensitive patterns are guarded locally.
  - **Intranet SMTP email relay**: Send clipboard items directly through a corporate/internal SMTP server (built-in core workflow, zero cloud dependency).
  - **Self-hosted E2EE Share Relay**: Optional Cloudflare Worker + KV relay under [`share-worker/`](share-worker/README.md) for >450B text, images, and files (empty & disabled by default, local AES-256-GCM, 10-minute TTL, optional Bearer token auth).
  - **Self-hosted Collector**: Optional Go archive service under [`collector/`](collector/README.md) with HTTPS enforcement and token auth.

## Privacy & Zero-Telemetry Architecture

- **100% local storage**: Clipboard history, tags, notes, and thumbnails stay inside a local SQLite/FTS5 database. There are no accounts, no analytics, and no forced telemetry.
- **Sensitive clipboard guard (on by default)**: Respects Windows clipboard exclusion flags (`ExcludeClipboardContentFromMonitorProcessing` / `CanIncludeInClipboardHistory`) used by password managers.
- **Zero idle outbound traffic**: Every optional integration (OCR AI Vision, AI Assistant, intranet SMTP, E2EE Share Relay, Go `collector/`) is disabled by default and never connects unless you configure it.
- **Source builds have zero personal-domain calls**: Community and source builds query GitHub Releases directly (`github.com/zongqir-apps/qollector/releases/latest`). The `dl.zongqir.com` mirror is only enabled at compile time in official CI releases via `QOLLECT_UPDATE_MANIFEST_URL`, with automatic fallback to GitHub Releases.
- **Local-only diagnostics**: Crashes and fatal startup errors write to `crash.log` / `runtime.log` in your data folder (bounded size, credentials/tokens redacted, never auto-uploaded).

## Download & Installation

Download the latest Windows x64 builds from [GitHub Releases](https://github.com/zongqir-apps/qollector/releases):

- **Installer (zero-UAC)**: `Qollect-Setup-<version>-x64.exe` (installs under `%LOCALAPPDATA%\Qollect-GPUI`).
- **Portable ZIP**: `Qollect-Portable-<version>-x64.zip` (extract with `fonts\` beside `qollect-gpui.exe`; set `QOLLECT_DATA_DIR` for self-contained data storage; introduced in releases after `gpui-v1.4.7`).
- **Mirror manifest (official builds)**: <https://dl.zongqir.com/releases/latest/gpui-latest.json>
- **Scoop / Winget maintainer templates**: see [`packaging/windows/README.md`](packaging/windows/README.md).

### Built-in Updater Integrity

Official CI builds check `dl.zongqir.com` first (via compile-time `QOLLECT_UPDATE_MANIFEST_URL`) and **automatically fall back to GitHub Releases** (`/releases/latest` redirect + `SHA256SUMS.txt`, avoiding GitHub REST API rate limits) when the mirror is unreachable. Source builds without `QOLLECT_UPDATE_MANIFEST_URL` check GitHub Releases directly. Every update enforces HTTPS, a strict host allowlist across redirects, and mandatory streaming SHA-256 verification before launch.

### Windows SmartScreen & Checksum Verification

Because Qollect is an independent open-source project without a commercial code-signing certificate, Windows SmartScreen may show an "Unknown publisher" warning on first run. Verify the installer or portable ZIP against `SHA256SUMS.txt` from the matching GitHub Release before running it:

```powershell
Get-FileHash -Algorithm SHA256 .\Qollect-Setup-<version>-x64.exe
Get-FileHash -Algorithm SHA256 .\Qollect-Portable-<version>-x64.zip
```

See [SECURITY.md](SECURITY.md) for privacy details and private vulnerability reporting.

## Keyboard Shortcuts

All shortcuts work out of the box; press `?` or `F1` inside the HUD anytime to open the cheatsheet.

| Shortcut | Action |
| :--- | :--- |
| `Alt+X` | Global toggle HUD (configurable in Settings) |
| `ArrowUp` / `ArrowDown` (`Ctrl+P` / `Ctrl+N` / `Ctrl+K` / `Ctrl+J`) | Move selection |
| `Enter` / `Shift+Enter` | Paste selected item (or plain text) and hide |
| `Ctrl+1..9` | Quick paste visible item 1–9 |
| `Ctrl+C` | Copy selected item without hiding |
| `/` or `Ctrl+F` | Focus search input (or start typing directly) |
| `Tab` | Switch between History and Favorites |
| `Alt+1..4` | Jump to Today / Yesterday / Last 7 Days / Older |
| `F2` | Quick inline note |
| `Alt+F` | Toggle favorite |
| `Alt+T` / `Ctrl+T` | Quick tag editor |
| `Alt+Q` | Cycle paste queue mode (`Off` / `FIFO` / `LIFO`) |
| `Ctrl+Shift+M` | Merge-paste selected items |
| `Ctrl+M` / `Alt+D` | Toggle `Mini` / `Normal` window density |
| `Ctrl+,` | Open Settings |
| `?` / `F1` | Toggle shortcut cheatsheet |
| `Esc` | Layered dismiss (modal -> filter/drawer -> selection -> hide) |

## Architecture & Development

Qollect is organized as a unidirectional 4-crate Rust workspace plus an independent Go collector:

| Module | Role |
| :--- | :--- |
| `crates/qollect-core` | Domain models, SQLite/FTS5 storage, clipboard watcher, OCR/AI/translation guards, intranet SMTP email relay, offline QR, updater |
| `crates/qollect-presenter` | State machine, `AppRuntime`, sync/async facades, `SettingsPresenter`, view-model projections (zero GUI deps) |
| `crates/qollect-host` | OS / Win32 isolation (hotkey, tray, single instance, window placement/DWM, autostart, WorkingSet trim) |
| `crates/qollect-gpui` | Thin native GPU UI shell (`#![forbid(unsafe_code)]`, zero direct `core`/`tokio`/`windows` deps) |
| `collector/` | Standalone Go self-hosted archive service ([`collector/README.md`](collector/README.md)) |

Interested in building from source or submitting a PR? Read [CONTRIBUTING.md](CONTRIBUTING.md).

## License

Released under the [ISC License](LICENSE).
