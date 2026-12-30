# AGENTS.md

此文件为通用代码代理（Codex / Claude Code / 其他 CLI 代理）在本仓库工作时提供统一指导。

## 项目定位

Qollect 是基于 **Rust + GPUI**（纯原生 4-crate 架构，零 WebView2）的现代桌面剪贴板管理器，配套独立 Go 服务端 `collector/`。

核心产品取舍：**功能做减法，颜值与交互不妥协**——零配置可用、高质感深浅主题与顺手交互、低运行内存常驻。

一句话主心智：**热键瞬开 → 毫秒检索 → 粘贴即走 → 零打扰低占用**。任何新需求立项前先过这一关：是否拖慢唤出、抬高常驻内存、增加配置噪点或破坏简洁度。

### 核心刚需红线（绝不可删减清单 / Mandatory Core Capabilities）

- **内网办公 SMTP 邮件中继**（`qollect-core::email`、`qollect-presenter` 邮件门面、`qollect-gpui` 独立发信弹窗/右键与预览入口/设置页 SMTP 配置，以及 `lettre` 依赖）：属于用户内网办公的第一优先级刚需核心功能。**允许按职责模块化拆分与安全加固，严禁在任何瘦身、重构或依赖清理中删除、禁用或将 `lettre` 列入禁用清单**（已由 `qollect-core` 防火墙单测 `enforces_mandatory_email_relay_feature_present` 机器化锁死）。

### 明确不做清单（Non-goals）

- 不做桌面悬浮球、不做多张常驻钉屏小窗、不做插件市场或脚本扩展运行时。
- 不做默认“闲置销毁重建 HUD 窗”；临时 A/B 实验只允许短期环境变量开关，结论落地后必须删净，禁止长期保留隐藏分支或暴露成用户设置项。
- 不迁移离 GPUI / 不自研渲染引擎；不引入重型运行时库或未成熟小众依赖（先过下方“依赖三问”）。
- 不做 UI Automation 抓浏览器地址（仅保留轻量 `CF_HTML SourceURL:`）；不写死 Windows 私有注册表 hack（如 `NotifyIconSettings`）。

## 仓库核心工程铁律

1. **尽可能模块化**（四层单向硬边界）
   - 严格维护单向依赖：`qollect-core`（零 GUI 依赖，防火墙 `enforces_zero_gui_dependency_firewall`）← `qollect-presenter`（纯状态机、`AppRuntime`、同步门面、`SettingsPresenter` 与转换，零 GUI 依赖）← `qollect-gpui`（薄原生 UI 壳，`#![forbid(unsafe_code)]`，生产依赖禁止直连 `qollect-core` / `tokio` / `sqlx` / `reqwest` / `windows` FFI，生产代码禁止出现 `qollect_core::` / `tokio::` / `.manager()`，防火墙 `enforces_thin_shell_dependency_zero_unsafe_and_loc_budget_firewall`）。
   - `qollect-host` 禁止反向依赖 `qollect-core` / `qollect-presenter`（防火墙 `enforces_zero_ui_framework_and_zero_storage_firewall`）；`collector/` 独立演化部署。
   - 按清晰职责拆分模块，禁止跨层穿透与僵尸功能分支。

2. **设计优先，成熟库优先**（带反臃肿准入门禁）
   - 先定接口与数据流再编码；能复用的成熟库（如 GPUI 组件、Lucide 矢量图标、标准加解密、SQLite FTS5）优先引入，避免手写易错轮子。
   - **引入新依赖前必过三问**（防 `jieba-rs` / `warp` 覆辙）：
     1. 常驻内存与堆峰值增量多少？
     2. 是否拉起隐性后台线程或庞大传递依赖链？
     3. 是否有 OS/SQLite 原生能力或极简纯算法替代？

3. **务实的平台兼容性分级**
   - **Windows 10/11**（一等主力）：桌面交付主战场，热键、托盘、自动更新、DPI 缩放、圆角与视觉均以 Windows 实机体验为准；Win11 专属特性（如 DWM Backdrop）必须对 Win10 提供清晰降级。
   - **Linux**（二等研发与 CI 门禁）：保持全仓 `cargo test --workspace` 稳定编译与运行。
   - **macOS**（三等接口预留）：通过 trait / `qollect-host` 边界隔离平台细节，避免把 Win32 逻辑写死进核心业务层，同时不过度设计阻塞主力迭代。

4. **内存与性能平衡优先**（不走极端，守住基线）
   - 不为极限微优化牺牲可读性与颜值，但严守运行时内存与流畅度底线：
     - 后台托盘休眠保持低占用（释放瞬态缓存并触发 WorkingSet 回收）。
     - 所有内存缓存必须有界且及时清理（如 HUD 图片纹理缓存上限、关闭灯箱即清缓存）。
     - 检索与长列表优先 SQLite FTS5 与虚拟列表，禁止全量常驻或前端假过滤；字体优先走 OS 文件映射（0 私有堆拷贝）。

5. **允许安装包变大，死守运行时内存**
   - 安装包体积是一次性下载成本，允许为颜值、完整字重字体、现代等宽字体、矢量图标等静态资产适当放宽体积预算。
   - 严格区分“**静态资产体积**”（好妥协，零运行时状态复杂度）与“**运行时常驻堆内存与状态机负债**”（坏妥协，严格收敛）。

6. **单文件代码行数红线与存量棘轮**
   - **计量口径**：按**非测试生产代码行数**计算（`#[cfg(test)]` 超过约 200 行时独立拆至同级 `*_tests.rs` 或 `tests/`，避免因压行数抑制单测）。
   - **新增文件**：推荐 `<= 800` 行，硬上限 `1,000` 行；必须按领域职责内聚拆分，禁止机械横切（如 `part1.rs / part2.rs`）。
   - **单文件上限与零存量负债**：全仓所有 Rust 生产文件均已收敛至 1,000 行非测试代码以下（原超标文件 `clipboard_repo/`、`clipboard_manager/`、`presenter/`、`platform/windows/`、`window_ctl/`、`preview/`、`qollect-presenter/src/settings/`、`qollect-gpui/src/tests/` 均已按职责拆为内聚子模块目录，`settings/mod.rs`、`ai/mod.rs`、`tray_daemon.rs`、`collector/main.go` 亦均在 1,000 行以下，`presenter/lib.rs` 非测试代码为 27 行）；`qollect-core`、`qollect-presenter`、`qollect-host` 与 `qollect-gpui` 四个 crate 的防火墙测试均已将单文件 `< 1,000` 非测试行固化为自动门禁。

7. **单测与自动化测试优先**（防回归）
   - 新功能设计优先考虑可测性：业务逻辑、筛选、转换、状态流转下沉到无 GUI 依赖的 `qollect-core` / `qollect-presenter` 跑毫秒级单测；关键 UI 交互链由 `qollect-gpui` 的 `#[gpui_kit::test]` 覆盖。
   - **修 Bug 必补回归测试**：修复真实缺陷或重构状态机时，至少补充 1 条复现该问题的自动化单测。
   - **规则机器化**：架构边界、依赖禁令、零 `unsafe` 与 LOC 预算优先写进自动化防火墙测试与 CI 门禁。

8. **性能与内存预算即 Bug（硬门禁先于口号）**
   - 仿照现有 4 条架构防火墙，逐步将关键底线固化为可回归的自动化断言或基准（如隐藏后 `raw_items <= 16`、`image_cache == 0`、核心投影/检索耗时上限）；无实测数据支撑的“性能优化”一律先量化再动刀。

9. **零沉没成本，敢当场收刀**
   - 维护债大于真实收益的代码、原型 flag（含临时 `QOLLECT_EXPERIMENTAL_*`）和已废弃方案文档，不因“已经写过”而滞留；实验结束或收益证伪后立即删除/回滚，禁止僵尸分支长期腐蚀热路径。

10. **热路径纪律（惰性加载 + 零无谓分配）**
    - 渲染循环（如 `stream.rs`）、预览与剪贴板入库路径坚持惰性解码（缩略图封顶 `640px`，原图仅灯箱解）、隐藏真清缓存、慢 I/O 移出状态锁与冷启动帧；禁止在每帧循环里高频 `clone` 整张视图模型或重复做无意义字符串拼接。

11. **反复修补三振熔断**（停止打补丁，转向局部重构）
    - **触发阈值**：同一模块、状态流或缺陷在 `git log` 中已历经 `>= 3` 轮补丁修复仍反复复发，或每次修补都引发“**修 A 坏 B**”的跷跷板回归时，**立即停止继续叠加特判补丁**。
    - **强制先设计再动刀**：先翻查该模块的历史修复提交、定位共同根因，输出**有边界的局部重构方案**（明确新状态机/所有权边界、不得破坏的不变量、权衡代价与回滚范围），经用户拍板后再动代码；严禁借机无边界重写无关模块，也不得破坏四层架构防火墙与核心刚需红线。

## 代码结构（现役）

- `crates/qollect-core/`: 核心领域模型、SQLite/FTS5 仓储、剪贴板监听、AI/本地 OCR/翻译守卫、离线二维码生成、Collector 上报（零 GUI 依赖）。
- `crates/qollect-presenter/`: 展示状态机、`AppRuntime` 启动器、同步/生命周期门面、`SettingsPresenter` 控制器、筛选条件组装与文本/格式转换（零 GUI 依赖）。
- `crates/qollect-host/`: 唯一 OS/Win32 隔离层（热键、托盘、单实例、窗口定位/圆角/DWM、开机自启、更新拉起、WorkingSet 回收）。
- `crates/qollect-gpui/`: 原生 GPU 界面壳（`#![forbid(unsafe_code)]`，含 HUD、预览抽屉、弹窗、设置页与内置资源）。
- `packaging/windows/`: Inno Setup 安装包脚本（`qollect-gpui.iss`）。
- `collector/`: 独立 Go 自托管采集与归档服务（`/healthz`、`/v1/clipboard-events`）。

## 常用命令与本地门禁（T0–T3 分级策略）

日常开发按 `git diff` 影响范围执行最小必要本地门禁，避免在低核 NAS 上与 `.github/workflows/ci.yml`（`mold` + `nextest` + `cargo-deny` + `clippy` + Windows check + Collector race）重复跑全仓重型检查：

| 档位 | 适用改动范围 | 本地必跑（精准最小集） | 本地跳过（交给 CI） |
| :--- | :--- | :--- | :--- |
| **T0** | 纯文档（`*.md` / `docs/**`），或纯升版出包（仅改 `Cargo.toml` + `Cargo.lock` 且前一业务提交已过对应门禁） | **0 编译**；纯升版仅用 `cargo update --workspace --offline` 秒级同步 `Cargo.lock` | 全部 Rust / Windows / Clippy / Go 检查 |
| **T1** | 单 Crate 定向改动（最常见：仅改 `qollect-gpui` / `qollect-core` / `qollect-presenter` 之一） | `cargo test -p <crate> --lib`；改动 `qollect-gpui` 必补 `cargo check -p qollect-gpui --bin qollect-gpui`（防 `test-support` 假绿，如 `0cedc8f`）；改了公开接口时加测直接上游 crate | 无关 crate 单测、doc-tests、Windows 交叉检查、Clippy、Collector Go |
| **T2** | 跨层 / Windows 平台 / 依赖变更（改 `qollect-host`、`#[cfg(target_os = "windows")]`、`Cargo.toml` 依赖或跨多 crate 契约） | 串行跑受影响 crates 的 `cargo test -p ... --lib`；触及 `qollect-host` / Win32 `cfg` / 依赖变更时串行补跑 `RUSTFLAGS="-D warnings" cargo check -p qollect-host -p qollect-gpui --target x86_64-pc-windows-gnu`（或按需 `--workspace`） | 未改动的 Collector Go、`cargo-deny`、全仓 Clippy |
| **T3** | 仅改 `collector/**`（Go 服务端） | `cd collector && go vet ./... && go test -race ./...` | 全部 Rust 与 Windows 检查 |

```bash
# T0：纯升版同步 Cargo.lock（0 编译）
cargo update --workspace --offline

# T1：单 Crate 定向单测 + UI 非测试 bin 校验
cargo test -p <crate> --lib
cargo check -p qollect-gpui --bin qollect-gpui

# T2：Windows 交叉静态零告警检查（触及 qollect-host / Win32 cfg / 依赖时串行补跑）
RUSTFLAGS="-D warnings" cargo check -p qollect-host -p qollect-gpui --target x86_64-pc-windows-gnu

# T3：Collector Go 检查与竞态单测（仅改 collector/** 时运行）
cd collector && go vet ./... && go test -race ./...

# 可选全仓参考命令（仅大重构或合主线前按需手动执行；日常已卸载至 ci.yml）
cargo test --workspace --no-fail-fast
RUSTFLAGS="-D warnings" cargo check --workspace --target x86_64-pc-windows-gnu --all-targets
cargo clippy --workspace --lib -- -D clippy::correctness
```

- **低核本机编译建议**：在低核开发机上可按需在个人 `.cargo/config.toml` 中限制 `[build] jobs` 并将 `CARGO_TARGET_DIR` 指向空间充足的独立目录（避免落入易满的 `/tmp`）。
- **低核/NAS 环境串行校验与 CI 卸载**：不要并发执行 Linux `cargo test` 与 Windows `cargo check`（避免多核争抢与 Swap 抖动拖慢 10 倍以上），需要跨档串行执行时按顺序运行。重型全仓门禁已卸载至 `.github/workflows/ci.yml`：Linux 并行跑 `cargo-deny` + `mold` + `nextest` + `clippy`，Windows 仅跑轻量 `cargo check --all-targets` 与 `qollect-host` Win32 FFI 单测，Collector 独立跑 `go vet` + `go test -race`。

## 检索筛选与数据语义约束

1. **后端筛选优先**：历史流与收藏区的搜索词、类型、标签、日期、收藏等主筛选条件，一律通过 `qollect-presenter` 下推至 `qollect-core`（SQLite FTS5 / SQL）执行，UI 壳不得承担主列表内存过滤职责。
2. **收藏区解耦语义**：收藏区主数据源严格绑定 `is_favorite` 与独立筛选态；已废弃的 `workbench_pinned` 业务分支不再恢复，SQLite `is_pinned` 列仅保留兼容老库。

## UI 视觉、交互与双形态一致性约束

1. 统一使用 `crates/qollect-gpui/src/theme.rs` 中的 Design Tokens（色板、透明度、阴影、圆角、字号），克制使用强调色。
2. 动效保持短而跟手（约 `120~180ms ease-out`，自动遵循 `reduce_motion`），长列表优先虚拟滚动流畅度。
3. **双形态四视图铁律**：每次修改界面或交互逻辑，必须综合评估 `Mini (340×460)` 与 `Normal (420×540)`（宽度 `< 380px` 自动切紧凑态，`Normal` 最小宽度锁在 `380px`）下的**历史流区、收藏区、预览抽屉、设置页**，以及浅色/深色主题和交互态/空态/错误态。
4. 弹层与设置页在窄窗（`340×460`、`375×667`、`560×700`）下必须无裁剪、按钮不竖排挤压、内容可滚动。

## Collector 服务端 / Docker 部署（必读）

当任务包含 `Collector`、剪贴板上传、服务器部署、Docker、Docker Compose、HTTPS、Caddy、日志归档或服务端 AI 分析时，**必须先完整阅读 [`collector/README.md`](collector/README.md)**，再修改配置、编排文件或给出部署命令。Collector 是独立的 Go 服务，不属于 GPUI 桌面客户端构建或发版流程。

按部署场景继续阅读对应文件：

1. 服务器已有 Caddy/Nginx 等 HTTPS 反向代理：阅读 [`collector/docker-compose.yml`](collector/docker-compose.yml) 和 [`collector/.env.example`](collector/.env.example)。该模式只绑定 `127.0.0.1`，由现有反向代理对外提供 HTTPS。
2. 服务器没有现成反向代理：阅读 [`collector/docker-compose.standalone.yml`](collector/docker-compose.standalone.yml)、[`collector/Caddyfile`](collector/Caddyfile) 和 [`collector/.env.example`](collector/.env.example)。该模式自带 Caddy 并占用 `80/443`。
3. 变更 Collector 的接收、鉴权、文本截断、归档或保留行为：额外阅读 [`collector/main.go`](collector/main.go) 和 [`collector/main_test.go`](collector/main_test.go)。
4. 发布 Collector 镜像：阅读 [`.github/workflows/collector-image.yml`](.github/workflows/collector-image.yml)；该流程由 `collector-v*` 标签触发，和桌面客户端 Release 分开。

部署约束：两种 Compose 模式只能二选一；不要在已有 Caddy 的服务器再启动 standalone 模式；生产环境不要将 Collector 的纯 HTTP 端口直接暴露到公网；`QOLLECT_TOKEN` 必须在服务器的 `.env` 中设置为长随机值。

## GPUI 桌面端发版流程

1. **唯一触发方式**：合并/提交代码至主开发分支（当前 `main`）且前置业务提交已按 **T1/T2** 通过对应本地门禁后，纯升版提交走 **T0 零重编**——更新 `Cargo.toml` 中 `[workspace.package].version` 并执行 `cargo update --workspace --offline` 秒级同步 `Cargo.lock`（无需重跑全仓单测、Windows 交叉检查或未改动的 Collector Go 测试），提交并推送分支及带注释标签 `gpui-v<version>` 至远端（`origin`），由 [`.github/workflows/release-gpui.yml`](.github/workflows/release-gpui.yml) 自动注入版本号编译、生成 Inno Setup 安装包与 Portable ZIP、上传 GitHub Release 与 R2。
2. **发布后必验收**：
   - `https://github.com/zongqir-apps/qollect/releases/tag/gpui-v<version>`
   - `https://dl.zongqir.com/releases/latest/gpui-latest.json`（版本号与 SHA-256 正确）
   - `https://dl.zongqir.com/releases/gpui-v<version>/Qollect-Setup-<version>-x64.exe` 可下载。
3. **发版节奏与 Release 保留策略**：
   - **低频攒批发版**：纯内部重构、纯文档变更或无用户感知的小改动不单独发版，留待下一轮有实际功能或 Bug 修复时一并打包。
   - **总量锁在 3 条**：GitHub Releases 只保留最近 3 条（小版本里程碑与当前 `Latest`）；同线发新补丁（如 `gpui-v1.4.8`）并通过上述第 2 步验收后，删除被替代的同线旧补丁及超出 3 条的早期 Release 与 Tag，避免补丁墙堆积。
   - **安全红线**：严禁删除当前生效的 `Latest`、`gpui-latest.json` 或 Scoop 清单正在引用的 Release；清理旧版本必须在**新版验收完全通过后**再执行。
4. 历史 Tauri 代码仅保留在离线归档包中，不再在远端 `origin` 保留旧归档标签，也不再执行旧 `npm` / Tauri 发版步骤。

## 通用开发与提交前自检

1. 对话与说明优先使用中文；变更尽量小步，避免无关重构；不提交临时文件或调试产物。
2. **验证通过默认即提交**（避免长会话遗漏提交）：
   - 在开发分支完成一轮改动并跑通对应验证门禁后，**无需等待用户催问，直接精确暂存改动文件并执行本地提交**（严禁 `git add -A` / `git add .`）。
   - 默认仅执行本地 `git commit`，不自动 `git push`、打 Tag 或升级版本号（除非用户明确要求）。
   - 仅在验证失败、用户明确叫停提交、或存在未拍板的破坏性决策时暂缓提交。
3. 提交前自检：
   1. 按改动范围执行对应 **T0–T3** 本地门禁（严禁并发执行 Linux 与 Windows 编译；大重构或合主线前按需手动补跑全仓 `cargo test --workspace`）。
   2. 检查新增文件是否超过 800/1,000 行（非测试代码）、存量超标文件是否净增。
   3. 检查是否补齐回归单测。
   4. UI 改动是否覆盖 Mini/Normal 双模式与四处视图。
