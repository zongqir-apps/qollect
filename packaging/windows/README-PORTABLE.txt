Qollect Portable (Windows x64)
==============================

English
-------
1. Extract the entire ZIP archive so the `fonts\` folder stays beside `qollect-gpui.exe`.
2. Run `qollect-gpui.exe` directly — no administrator privileges or installer required.
3. Default data directory: `%APPDATA%\com.qollect.clipboard`
   (stores `qollect.db`, `crash.log`, and `runtime.log`).
4. Self-contained portable data mode:
   To store all data inside a folder next to the executable, launch with:
     set QOLLECT_DATA_DIR=%~dp0data
     start "" "%~dp0qollect-gpui.exe"
5. Integrity check:
   Verify the ZIP checksum against `SHA256SUMS.txt` from the matching GitHub Release:
     https://github.com/zongqir-apps/qollector/releases
   PowerShell command:
     Get-FileHash -Algorithm SHA256 .\Qollect-Portable-<version>-x64.zip

简体中文
--------
1. 请完整解压整个压缩包，确保 `fonts\` 目录与 `qollect-gpui.exe` 位于同一级目录。
2. 直接双击运行 `qollect-gpui.exe`，无需安装、无需管理员权限。
3. 默认数据目录：`%APPDATA%\com.qollect.clipboard`
   （包含 `qollect.db`、`crash.log` 与 `runtime.log`）。
4. 完全便携数据模式：
   如需将数据保存在程序同级目录，可使用以下命令启动：
     set QOLLECT_DATA_DIR=%~dp0data
     start "" "%~dp0qollect-gpui.exe"
5. 完整性校验：
   运行前建议对照对应 GitHub Release 中的 `SHA256SUMS.txt` 校验哈希：
     https://github.com/zongqir-apps/qollector/releases
   PowerShell 校验命令：
     Get-FileHash -Algorithm SHA256 .\Qollect-Portable-<version>-x64.zip
