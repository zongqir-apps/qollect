---
write_flow: off
---

# GPUI 桌面端发版流程与 Release 保留策略

## 1. 测试包自测 vs 正式发版（双通道硬隔离）

- **Windows 真机自测（零噪音）**：通过 GitHub Actions 手动触发 [../.github/workflows/release-gpui.yml](../.github/workflows/release-gpui.yml)（`workflow_dispatch`，保持默认 `publish=false`）。该模式仅编译并上传 7 天有效的 Actions Artifact（`Qollect-Setup-*.exe` 与 `Qollect-Portable-*.zip`），**跳过 GitHub Release 与 R2 `gpui-latest.json` 更新**，不产生版本通知也不打扰用户。
- **正式发版（T0 零重编升版）**：在 `wip/*` 分支收敛并通过 **T1/T2** 本地门禁、`git merge --squash` 合入 `main` 后，纯升版走 **T0 零重编**：

1. 更新根 `Cargo.toml` 中 `[workspace.package].version`；
2. 执行 `cargo update --workspace --offline` 秒级同步 `Cargo.lock`（无需重跑全仓单测、Windows 交叉检查或未改动的 Collector Go 测试）；
3. 提交并推送分支及带注释标签 `gpui-v<version>` 至 `origin`；
4. 由 [../.github/workflows/release-gpui.yml](../.github/workflows/release-gpui.yml) 自动注入版本号编译、生成 Inno Setup 安装包与 Portable ZIP、上传 GitHub Release 与 R2。

## 2. 发布后必验收（3 项全绿）

- `https://github.com/zongqir-apps/qollect/releases/tag/gpui-v<version>`
- `https://dl.zongqir.com/releases/latest/gpui-latest.json`（版本号与 SHA-256 正确）
- `https://dl.zongqir.com/releases/gpui-v<version>/Qollect-Setup-<version>-x64.exe` 可下载。

## 3. 发版节奏与 Release 保留策略

- **固定发版窗 + P0 准入红线**：常规功能/修复/视觉打磨攒批按 **每 1–2 周最多 1 版** 的节律发布；纯内部重构、纯文档变更或非致命小微调一律不单独发版，仅在出现**启动崩溃、数据丢失、核心粘贴彻底失效**三类 P0 缺陷时允许打破窗口紧急热修。
- **总量锁在 3 条**：GitHub Releases 只保留最近 3 条（小版本里程碑与当前 `Latest`）；发新版并通过上述第 2 步验收且同步 Scoop 清单后，删除被替代的旧补丁及超出 3 条的早期 Release 与 Tag。
- **安全红线**：严禁删除当前生效的 `Latest`、`gpui-latest.json` 或 Scoop 清单正在引用的 Release；清理旧版本必须在**新版验收完全通过且 Scoop 已更新后**再执行。
- 历史 Tauri 代码仅保留在离线归档包中，不再在 `origin` 保留旧归档标签，亦不再执行旧 `npm`/Tauri 发版步骤。
