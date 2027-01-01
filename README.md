English | [简体中文](README.zh-CN.md) · [Website](https://qollect.zongqir.com) · [Releases](https://github.com/zongqir-apps/qollect/releases)

# Qollect

A fast, native **Windows 10/11** clipboard manager built with **Rust + GPUI** (zero WebView2 / Electron), paired with an optional self-hosted Go archive service (`collector/`).

> **Instant hotkey -> millisecond search -> paste & go -> low-memory resident.**

<p align="center">
  <img src="docs/screenshots/hero-banner.png" alt="Qollect — Native Rust + GPUI Clipboard Manager for Windows 10/11" width="840" />
</p>

<p align="center">
  <img src="docs/screenshots/qollect-promo.gif" alt="Qollect 12.5s feature reel: Alt+X summon, Light/Dark palettes, OKLCH Color & JSON preview, Favorites, and Mini mode" width="840" />
  <br />
  <sub><a href="docs/screenshots/qollect-promo.mp4">Watch 30fps HD MP4 (1.1 MB)</a></sub>
</p>

## Screenshots

| Light · History (`420×540`) | Dark · History (`420×540`) | Light · Favorites (`420×540`) |
| :---: | :---: | :---: |
| <img src="docs/screenshots/hud-light-normal.png" alt="Qollect Light Normal History stream" width="265" /> | <img src="docs/screenshots/hud-dark-normal.png" alt="Qollect Dark Normal History stream" width="265" /> | <img src="docs/screenshots/hud-light-favorites.png" alt="Qollect Light Favorites view with mineral-tinted cards" width="265" /> |
| **Color · OKLCH & WCAG Preview** | **Dark · JSON Syntax Preview** | **Light · Mini (`300×390`)** |
| <img src="docs/screenshots/hud-preview-color.png" alt="Qollect Color preview stage with OKLCH, Tint/Shade, and WCAG contrast" width="265" /> | <img src="docs/screenshots/hud-preview-code-dark.png" alt="Qollect Dark JSON syntax-highlighted preview drawer" width="265" /> | <img src="docs/screenshots/hud-light-mini.png" alt="Qollect Light Mini compact stream" width="192" /> |

## Platform Focus

Qollect deliberately focuses on **Windows 10/11 as its sole first-class desktop delivery target**:

- **Windows 10/11**: Native GPU rendering, global hotkey, system tray, DPI-aware window clamping, OS font mapping, and Win10 fallbacks for Windows 11 DWM features.
- **Linux**: Supported for local development and CI verification only (no native Wayland desktop claim).
- **macOS**: Not an active desktop target.

## Qollect vs. Windows `Win+V`

Qollect is designed for users who outgrow Windows' built-in clipboard history (`Win+V`) and want instant search, organization, and local text actions without sacrificing lightweight daily ergonomics:

| Dimension | Qollect | Windows `Win+V` |
| :--- | :--- | :--- |
| **Runtime & Footprint** | Native Rust + GPUI (zero WebView2 / Electron), bounded caches, idle WorkingSet trim | Built into Windows |
| **Search & Retrieval** | SQLite FTS5 full-text search, `#tag` inline queries, type & date filters (`Alt+1..4`) | No search or filtering |
| **Organization** | Favorites view, `AND/OR` tag facets, inline notes (`F2`), multi-select, FIFO/LIFO paste queue | Basic pin toggle |
| **Smart Preview & Actions** | Syntax-aware preview, color swatches, JSON/URL/Base64/timestamp transforms, quick entities, offline QR, opt-in OCR/AI/SMTP | Plain list preview only |
| **Trade-offs** | Unsigned indie installer; Windows 10/11 only | Zero install, built right into the OS |

## Key Features

- **Zero-config core workflow**: Press `Alt+X`, type immediately to filter via SQLite FTS5, hit `Enter` to paste and hide back to the tray.
- **Bounded rich-format fidelity (`CF_HTML` + `RTF`)**: Preserves tables and formatting when pasting back into Word, WPS, Feishu, or browsers (`Shift+Enter` always pastes clean plain text), with strict per-item size caps and on-demand loading.
- **Dual density modes, dual themes & UI scale**: Switch between compact `Mini (300×390)` and `Normal (420×540)` layouts across History and Favorites views, calibrated Light and Dark mineral palettes, and live global UI scaling (`90%–135%`, `Ctrl+= / - / 0`).
- **Fast retrieval & organization**: Inline `#tag` autocomplete, type filters, `AND/OR` tag facets, date buckets (`Alt+1..4`), quick inline notes (`F2`), multi-select, and FIFO/LIFO paste queues (`Alt+Q`).
- **Smart preview & local transforms**: Syntax-aware previews, color swatches, URL decode, Base64 decode, JSON pretty/compact, timestamp conversion, mixed-text/OCR quick-entity pills (OTP codes, emails, meeting IDs, embedded links), and offline QR sharing.
- **Strict cache discipline**: Thumbnails are capped at `640px`, full-resolution images decode only inside the Lightbox, and hiding the HUD clears image caches and trims the working set.
- **Opt-in integrations (disabled by default, zero idle overhead)**:
  - **Native WinRT / AI OCR**: Offline Windows `Windows.Media.Ocr` out of the box (zero resident model RAM), with optional AI Vision fallback.
  - **AI assistant & auto-tagging**: Bring your own API credentials; sensitive patterns are guarded locally.
  - **Intranet SMTP email relay**: Send clipboard items directly through a corporate/internal SMTP server (built-in core workflow, zero cloud dependency).
  - **Self-hosted E2EE Share Relay**: Optional Cloudflare Worker + KV relay under [`share-worker/`](share-worker/README.md) for >450B text, images, and files (empty & disabled by default, local AES-256-GCM, 10-minute TTL, optional Bearer token auth).
  - **Self-hosted Collector**: Optional Go archive service under [`collector/`](collector/README.md) with HTTPS enforcement and token auth.

## Privacy & Zero-Telemetry Architecture

- **100% local storage**: Clipboard history, tags, notes, and thumbnails stay inside a local SQLite/FTS5 database. There are no accounts, no analytics, and no forced telemetry.
- **Sensitive clipboard guard (on by default)**: Respects Windows clipboard exclusion flags (`ExcludeClipboardContentFromMonitorProcessing` / `CanIncludeInClipboardHistory`) used by password managers.
- **Zero idle outbound traffic**: Every optional integration (OCR AI Vision, AI Assistant, intranet SMTP, E2EE Share Relay, Go `collector/`) is disabled by default and never connects unless you configure it.
- **Source builds have zero personal-domain calls**: Community and source builds query GitHub Releases directly (`github.com/zongqir-apps/qollect/releases/latest`). The `dl.zongqir.com` mirror is only enabled at compile time in official CI releases via `QOLLECT_UPDATE_MANIFEST_URL`, with automatic fallback to GitHub Releases.
- **Local-only diagnostics**: Crashes and fatal startup errors write to `crash.log` / `runtime.log` in your data folder (bounded size, credentials/tokens redacted, never auto-uploaded).

## Download & Installation

Visit the [Qollect Website](https://qollect.zongqir.com) for an overview, or download the latest Windows x64 builds from [GitHub Releases](https://github.com/zongqir-apps/qollect/releases):

- **Installer (zero-UAC)**: `Qollect-Setup-<version>-x64.exe` (installs under `%LOCALAPPDATA%\Qollect-GPUI`).
- **Portable ZIP**: `Qollect-Portable-<version>-x64.zip` (extract with `fonts\` beside `qollect-gpui.exe`; set `QOLLECT_DATA_DIR` for self-contained data storage; available from `gpui-v1.4.8` onward).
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
| `Ctrl+=` / `Ctrl+-` / `Ctrl+0` | Adjust or reset global UI scale (`90%–135%`) |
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
