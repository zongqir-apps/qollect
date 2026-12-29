# Qollect 微瑕与体验打磨清单（Polish Backlog）

## 文档定位与日常用法

本文件是 Qollect 长期维护的活文档，用于沉淀平时发现、但不阻塞主线开发的微瑕与手感问题。

- **用户只负责记现象**：在“**待处理**（Open）”区按模板追加“现象 + 触发场景（可选）”即可，不需要替 AI 设计实现方案，也不需要自己抽时间做专项回归验收。
- **平时只登记、不动手**：除非用户口头喊清，或低风险 `Open` 条目攒满 `3~5` 条，AI 只负责登记条目并提醒开启清理批次，不顺手修改业务代码。
- **不混入规划文档**：本文件固定位于 `docs/polish-backlog.md`，不混入带日期的 `docs/plans/` 专题方案目录。

---

## AI 执行硬契约（动工前必读，违反即停）

0. **分析优先，严禁记录即改**：用户每报新问题，AI 第一步永远只查源码做根因分析、标定风险域与不变量，并给出 2~3 个备选方案（含推荐项）登记入档；未经用户确认具体改法与批次前，严禁改动任何业务代码。
1. **现象优先、解法自决、严禁过度设计**：用户描述的只是现象与体感，不是实现指令；解法由 AI 按最优工程方案独立决策。优先复用 `crates/qollect-gpui/src/theme.rs` Design Token 与 `qollect-presenter` 状态层，严守 `AGENTS.md` 的四层单向依赖防火墙、Non-goals、单文件 `< 1,000` 非测试行红线与零 `unsafe` 铁律；不引入无必要新依赖或隐藏开关。
2. **收刀门**（防小病大治与高危混入）：动工前先由 AI 为每条补齐分诊（根因、改动半径、不得破坏的不变量）。凡牵涉焦点抢占、全局热键、窗口显隐时序、Win32 消息钩子、SQLite Schema 或新增常驻状态，强制标 `[HIGH-RISK]` 移入“**高风险隔离评审**”单独评审，严禁混入微瑕直发批次；若修复收益低于新增复杂度或维护债，直接标 `[WONTFIX]` 迁入“**收刀止损**”并写明理由。
3. **反跷跷板三件套**：
   - **先立不变量**：动笔前必须在条目内写明“**不得破坏的相邻行为**”，明确排查共享耦合点（如 `hud_view` 状态、全局 Token、`Mini < 380px` 断点）。
   - **双边回归测试**：凡涉及逻辑、状态流转、筛选、快捷键或布局切换的改动，必补“**旧行为不坏 + 新问题已修**”的双边自动化测试（`qollect-core` / `qollect-presenter` / `#[gpui_kit::test]`）。
   - **双形态四视图核查**：每条必须显式核对 `Mini (320×450)` 与 `Normal (480×560)` 双形态、四视图（历史流 / 收藏区 / 预览抽屉 / 设置页）及浅/深色主题；窄窗（`320×450`、`375×667`、`560×700`）不得出现裁剪或按钮竖排挤压。
4. **小批限流与一题一原子 Commit**：触发节奏为“**用户口头喊清**”或“**低风险 `Open` 攒满 `3~5` 条**”。单批严控 `3~5` 条同域低风险项，严禁跨风险域大杂烩混改。每条完成并跑通定向单测后立即独立 `git commit`（严禁多条混提，严禁 `git add -A` / `git add .`），确保任意一条出现跷跷板时可在 30 秒内单点 `git revert <sha>`。
5. **整批分级门禁**：批次全部原子提交后，按 `AGENTS.md` 的 **T0–T3** 分级策略针对本批实际改动域执行对应门禁（严禁并发执行 Linux 与 Windows 编译；`clippy` 与 `cargo-deny` 卸载至 CI）：
   - **T1**（单 Crate）：受影响 crate 的 `cargo test -p <crate> --lib`（改 `qollect-gpui` 必补 `cargo check -p qollect-gpui --bin qollect-gpui` 防 `test-support` 假绿；改公开接口加测直接上游 crate）。
   - **T2**（跨层 / `qollect-host` / Win32 `cfg` / 依赖）：串行补跑 `RUSTFLAGS="-D warnings" cargo check -p qollect-host -p qollect-gpui --target x86_64-pc-windows-gnu`。
   - **T3**（`collector/`）：仅当改动触及 `collector/` 时运行 `cd collector && go vet ./... && go test -race ./...`。
6. **策略 A 收口发包与零负担验收**（日常自用即验收）：整批对应档位门禁通过且确认无 `[HIGH-RISK]` 项混入后，纯升版提交走 **T0 零重编**——仅 bump `Cargo.toml` 中 `[workspace.package].version` 并执行 `cargo update --workspace --offline` 秒级同步 `Cargo.lock`（不重跑业务单测与 Windows/Go 检查），提交后推送当前主开发分支及带注释标签 `gpui-v<version>` 至双远端（`origin` + `github`），触发 `.github/workflows/release-gpui.yml`。发布后必验：
   - `https://github.com/zongqir-apps/qollector/releases/tag/gpui-v<version>`
   - `https://dl.zongqir.com/releases/latest/gpui-latest.json`（版本号与 SHA-256 正确）
   - `https://dl.zongqir.com/releases/gpui-v<version>/Qollect-Setup-<version>-x64.exe` 可下载
   - 同步把本批条目迁入“**已发布归档**（Released）”，写明版本号、`Commit SHA`、改动摘要与 1 句实机副作用观察点。
   - **回滚 SLA**：日常使用中若发现某条引入跷跷板，用户只需报编号（如 `P-003`），AI 立即 `git revert <sha>`、重跑门禁并补发下一 patch 版本。

---

## 条目录入模板

```markdown
### [P-NNN] 简短现象标题
- **状态**：`Open` | **风险域**：待 AI 评估（`LOW` / `HIGH-RISK` / `WONTFIX`）
- **现象（用户填）**：出现了什么不对劲的画面、文字或交互体感
- **场景（用户填）**：Mini / Normal · 历史流 / 收藏区 / 预览抽屉 / 设置页 · 浅 / 深色（不确定可留空）
- **AI 分诊（动工前填）**：
  - **根因与改动半径**：待填
  - **不得破坏的不变量**：待填
  - **双边测试与双形态核查**：待填
  - **决定**：`Fix` / `HIGH-RISK` / `WONTFIX`
```

---

## 待处理（Open）

<!-- 按上面模板递增追加；低风险条目攒满 3~5 条或用户口头喊清时启动清理批次。 -->

---

## 高风险隔离评审（High-Risk / Deferred）

<!-- 触及焦点抢占、全局热键、窗口显隐时序、Win32 消息钩子、SQLite Schema 或新增常驻状态的条目统一移入此处，单独评审，严禁混入微瑕直发批次。 -->

---

## 已发布归档（Released）

### v1.3.1 (2026-12-29)

- `[P-001]` `Alt+X` 唤出后偶发关不掉 -> 新增 7 分支确定性开关状态机 + 120ms 防抖 + `WM_HOTKEY` 提权 `AllowSetForegroundWindow` 与 `AttachThreadInput` 兜底激活 | `v1.3.1` | commit `c8ab3d1` | 观察点：跨全屏/置顶/连续快速按 `Alt+X` 是否一按即关且不向搜索框漏字符
- `[P-002]` 底部常驻快捷键提示栏占空间 -> 砍掉常驻底栏且顶栏不加问号，保留 `? / F1` 浮层并补齐设置页快捷键速查表 | `v1.3.1` | commit `c8b1ec7` | 观察点：日常列表底部净空是否舒适，Toast 与回顶按钮无遮挡
- `[P-003]` 标签筛选下拉堆满纯 AI 标签 -> 筛选面板、Tag Picker、行内 `#` 补全与 Tab 补全仅留手动标签（`!is_ai_only`），AI 标签继续留 FTS5 后台检索 | `v1.3.1` | commit `26bdd04` | 观察点：无手动标签时顶栏标签按钮隐藏，搜索关键词仍可命中 AI 标签条目
- `[P-004]` 设置页缺少 AI OCR 选项 -> 恢复复用主 AI 凭据的 `AI 视觉` OCR 引擎（支持设为默认自动识别 + 可选视觉模型名覆盖），并在保存 AI 配置时联锁刷新缓存引擎 | `v1.3.1` | commit `338f0f4` | 观察点：切至 `AI 视觉` 后“测试引擎”与自动/手动识图均生效，切换或更新 AI Key 后无需重启
- `[P-005]` 托盘切换双视图超宽裁切 -> 移除托盘冗余视图切换菜单项，升级 Win32 原子缩放钳位（`SetWindowPos` 去 `SWP_NOSIZE`），收紧 `normal_width/height` 上限至 `360..=760` / `400..=900`（顺带清理 `main.rs` 残留导入 `5efd12e`） | `v1.3.1` | commit `2906f1e` | 观察点：高 DPI 与屏幕右边缘切换 `Mini ↔ Normal` 时窗口不超界、不裁切
- `[P-006]` 文件预览速览非 UTF-8 乱码 -> 引入 `encoding_rs` 支持 `UTF-16 LE/BE BOM`、`UTF-8 BOM`、严格 `UTF-8` 与 `GB18030` 回退，并加 `5%` 异常/控制字符硬熔断 | `v1.3.1` | commit `b05b90e` | 观察点：GBK/GB18030 中文 `.txt`/`.csv` 正常可读，伪文本/异常编码自动收起速览不现菱形乱码
- `[P-007]` 设置页文案充满工程师黑话 -> 全设置页统一去内部术语（移除 `Native GPUI`、`WebView2`、`Rust`、`R2`、`SHA-256`、`DPAPI`、`Win32`、`UAC/WS` 与硬编码休眠内存数字） | `v1.3.1` | commit `60a86ac` | 观察点：窄窗下各设置 tab 新文案无换行错位或裁剪

<!-- 单行索引格式示例：
- `[P-001]` 现象简述 -> 方案摘要 | `v1.3.1` | commit `<sha>` | 观察点：1 句实机副作用提示
-->

---

## 收刀止损（Wontfix）

<!-- 单行索引格式示例：
- `[P-002]` 现象简述 -> 收刀理由（收益低于复杂度 / 违背 Non-goals / 现有平台限制）
-->
