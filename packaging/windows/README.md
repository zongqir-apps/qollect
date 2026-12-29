# Windows Packaging Guide

Qollect publishes two Windows x64 distribution artifacts from `.github/workflows/release-gpui.yml` on every `gpui-v*` tag:

- **Zero-UAC Installer**: `Qollect-Setup-<version>-x64.exe` (Inno Setup 6, installs into `%LOCALAPPDATA%\Qollect-GPUI`).
- **Portable ZIP**: `Qollect-Portable-<version>-x64.zip` (`qollect-gpui.exe`, bundled `fonts/*.ttf`, and `README-PORTABLE.txt`).
- **Checksums**: `SHA256SUMS.txt` containing SHA-256 digests for both the installer and the portable ZIP.

> Note: Portable ZIP packaging is added in the release workflow after `gpui-v1.4.7`. The first release carrying `Qollect-Portable-<version>-x64.zip` will be the next `gpui-v*` tag.

## Local Installer Build (Inno Setup 6)

```powershell
ISCC.exe `
  /DMyAppVersion=<version> `
  /DMyExePath=target\release\qollect-gpui.exe `
  /DMyOutputDir=dist-installer `
  packaging\windows\qollect-gpui.iss
```

The installer version is injected strictly from `Cargo.toml` (`[workspace.package].version`) via `/DMyAppVersion`. Do not add hardcoded fallback versions inside `qollect-gpui.iss`.

## Portable ZIP Layout & Data Directory

Keep the `fonts\` directory beside `qollect-gpui.exe` so bundled Alibaba PuHuiTi 3 and JetBrains Mono fonts load directly without fallback:

```text
Qollect-Portable-<version>-x64/
├── qollect-gpui.exe
├── README-PORTABLE.txt
└── fonts/
    ├── AlibabaPuHuiTi-3-Regular.ttf
    ├── AlibabaPuHuiTi-3-Medium.ttf
    ├── JetBrainsMono-Regular.ttf
    └── JetBrainsMono-Medium.ttf
```

- Default data directory: `%APPDATA%\com.qollect.clipboard` (`qollect.db`, `crash.log`, `runtime.log`).
- Self-contained portable mode: set `QOLLECT_DATA_DIR` before launching `qollect-gpui.exe` (for example `set QOLLECT_DATA_DIR=%~dp0data`).

## Scoop Manifest Template

A ready-to-adapt manifest lives at [`scoop/qollect.json`](scoop/qollect.json).

1. Wait for a `gpui-v*` release that publishes `Qollect-Portable-<version>-x64.zip` and `SHA256SUMS.txt`.
2. Replace `version`, the release tag in `architecture.64bit.url`, and `REPLACE_WITH_SHA256_FROM_SHA256SUMS_TXT` with the matching SHA-256 digest from `SHA256SUMS.txt`.
3. Validate and test locally on Windows:

```powershell
scoop install .\packaging\windows\scoop\qollect.json
scoop checkver -dir .\packaging\windows\scoop
```

4. Once verified (and after the repository meets bucket inclusion requirements), submit the manifest to a personal Scoop bucket or `ScoopInstaller/Extras`.

## Winget Submission Workflow

After publishing a `gpui-v*` GitHub Release:

```powershell
wingetcreate new https://github.com/zongqir-apps/qollector/releases/download/gpui-v<version>/Qollect-Setup-<version>-x64.exe
```

Verify the generated manifests locally (`winget validate --manifest <dir>`), confirm the installer is silent-compatible (`/VERYSILENT /NORESTART`), and open a PR against `microsoft/winget-pkgs`. For subsequent versions, run:

```powershell
wingetcreate update --urls https://github.com/zongqir-apps/qollector/releases/download/gpui-v<version>/Qollect-Setup-<version>-x64.exe --version <version> <PackageIdentifier>
```
