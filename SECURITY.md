# Security Policy

## Supported Versions

Security fixes are delivered on the latest `gpui-v1.x` release line. Older versions do not receive backports.

| Version | Supported |
| :--- | :--- |
| Latest `gpui-v1.x` | Yes |
| Older `gpui-v1.x` / archived builds | No |

## Privacy & Local-First Guarantees

- **Local storage by default**: Clipboard history, tags, notes, and thumbnails stay on your machine inside a local SQLite database with FTS5 indexing.
- **No forced telemetry**: Qollect does not send usage analytics or clipboard contents to any remote server unless you explicitly enable an optional feature.
- **Opt-in integrations**: Local/AI OCR, AI tagging/assistant, intranet SMTP email relay, and the self-hosted Go `collector/` archive server are disabled by default and only run when configured by you.
- **Updater transport & integrity checks**: The built-in updater enforces HTTPS and a strict host allowlist (`github.com`, GitHub release asset domains, and optional `dl.zongqir.com`). Source builds query GitHub Releases directly with zero calls to personal domains; official CI builds opt into `dl.zongqir.com` via compile-time `QOLLECT_UPDATE_MANIFEST_URL` and automatically fall back to GitHub Releases. Every redirect hop is validated, and every downloaded installer is stream-verified against a 64-character SHA-256 checksum before atomic replacement.
- **Local-only diagnostics**: Panic hooks, Windows SEH crash entries, and fatal startup failures write exclusively to local `crash.log` / `runtime.log` files in your data directory (bounded size, common API keys/tokens/credentials redacted, never auto-uploaded).

## Unsigned Windows Installers & Verification

Qollect is an independent open-source project and its Windows builds (`Qollect-Setup-<version>-x64.exe` and `Qollect-Portable-<version>-x64.zip`) are currently **unsigned** (no commercial EV/OV code-signing certificate). As a result, Windows SmartScreen may show an "Unknown publisher" prompt on first launch, and heuristic scanners may occasionally flag global hotkey, clipboard listener, or auto-paste behavior.

Before running a downloaded artifact, verify its SHA-256 checksum against the matching `SHA256SUMS.txt` attached to the [GitHub Release](https://github.com/zongqir-apps/qollector/releases):

```powershell
Get-FileHash -Algorithm SHA256 .\Qollect-Setup-<version>-x64.exe
Get-FileHash -Algorithm SHA256 .\Qollect-Portable-<version>-x64.zip
```

Compare the uppercase/lowercase hex digest printed by PowerShell with the entry in `SHA256SUMS.txt`. You can also build directly from source by following [CONTRIBUTING.md](CONTRIBUTING.md).

## Reporting a Vulnerability

Please report suspected security issues privately through GitHub Security Advisories instead of opening a public issue:

- <https://github.com/zongqir-apps/qollector/security/advisories/new>

When reporting, include the Qollect version (`gpui-v*`), Windows build, reproduction steps, and potential impact. Please allow time for triage and a fix release before public disclosure.
