# Qollect (`tool/qollector`) — 根导航地图与工程铁律

Qollect 是基于 **Rust + GPUI**（纯原生 4-crate，零 WebView2）的桌面剪贴板管理器，配套独立 Go 服务端 `collector/`。主心智：**热键瞬开 → 毫秒检索 → 粘贴即走 → 零打扰低占用**（功能做减法，颜值与交互不妥协）。

## 1. 按需分层导航

| 改动范围 | 必读子规范 | 职责说明 |
| :--- | :--- | :--- |
| **桌面 UI 壳（`crates/qollect-gpui/`）** | [crates/qollect-gpui/AGENTS.md](crates/qollect-gpui/AGENTS.md) | 薄壳防火墙、`theme.rs` Tokens、热路径惰性解码、Mini/Normal 双形态四视图铁律 |
| **Go 服务端（`collector/`）** | [collector/AGENTS.md](collector/AGENTS.md) | 独立采集服务、Docker Compose 双模式、Caddy 鉴权与 `collector-v*` 镜像发布 |
| **桌面端发版（Tag / Release）** | [docs/RELEASE.md](docs/RELEASE.md) | T0 零重编升版、`gpui-v<ver>` 发布、3 项必验收 URL 与 3 条 Release 保留红线 |
| **其余目录** | `crates/qollect-core/` · `crates/qollect-presenter/` · `crates/qollect-host/` · `packaging/windows/` | 核心 SQLite/FTS5 与领域模型（零 GUI）、状态机与门面（零 GUI）、唯一 OS/Win32 层、Inno Setup |

## 2. 不可删减红线与 Non-goals

- **核心刚需（绝不可删）**：**内网办公 SMTP 邮件中继**（`qollect-core::email`、`qollect-presenter` 邮件门面、`qollect-gpui` 发信弹窗与设置页、`lettre` 依赖）由防火墙单测 `enforces_mandatory_email_relay_feature_present` 锁死，严禁删除、禁用或列入禁用清单。
- **Non-goals**：不做桌面悬浮球/多张常驻钉屏窗/插件市场/脚本运行时；不做默认“闲置销毁重建 HUD 窗”（临时 `QOLLECT_EXPERIMENTAL_*` 结论落地必删净）；不迁离 GPUI/不自研引擎/不自维护上游 GPUI Fork；不做 UI Automation 抓浏览器地址或跨进程取输入光标（仅留 `CF_HTML SourceURL:` 与原生 `GetGUIThreadInfo` 降级）；不写死 Win32 私有注册表 hack（如 `NotifyIconSettings`）。

## 3. 核心工程铁律

1. **四层单向硬边界（自动化防火墙锁死）**：`qollect-core`（零 GUI）← `qollect-presenter`（纯状态机/门面，零 GUI）← `qollect-gpui`（`#![forbid(unsafe_code)]`，禁直连 core/tokio/sqlx/reqwest/windows）；`qollect-host` 禁反向依赖 core/presenter；`collector/` 独立部署。
2. **成熟库优先 + 新依赖三问**：优先成熟库，引入前必过三问——(1) 常驻内存/堆峰值增量？(2) 是否拉起后台线程或庞大传递依赖？(3) 是否有 OS/SQLite 原生或极简算法替代？
3. **平台分级**：Windows 10/11 一等主力（Win11 DWM 特性必对 Win10 降级）；Linux 二等研发与 CI；macOS 三等通过 `qollect-host` trait 预留边界。
4. **允许静态包变大，死守运行时内存**：允许为完整字体/矢量图标放宽安装包体积，但严格控制后台常驻内存（WorkingSet 回收、有界缓存、SQLite FTS5 + 虚拟列表、字体 OS 映射）；内存/性能底线优先固化为自动化断言。
5. **单文件非测试代码硬上限**：推荐 `<= 800` 行，硬上限 **`1,000` 行**（4 个 crate 防火墙单测已固化，禁机械横切 `part1.rs`；超过 ~200 行单测拆至 `*_tests.rs` 或 `tests/`）。
6. **单测、零沉没成本与三振转防火墙**：生产代码由工作区 `clippy` 与 4-crate `enforces_*_firewall` 锁死零 `unwrap`/`expect`/`panic`、凭据零明文日志与 `allow(clippy::*)` 棘轮；修 Bug 必补回归单测，**同类回归出现 `>= 2` 次必须固化为对应 crate 的 `enforces_*_firewall` 静态/契约检查**；收益证伪的代码与实验 flag 立即删除；同一模块历 `>= 3` 轮补丁仍反复回归或“修 A 坏 B”时，**立即停止叠补丁**，查 `git log` 定位根因并先出有边界的局部重构方案拍板再动刀。
7. **检索与收藏语义**：历史流与收藏区主筛选一律下推至 `qollect-core`（SQLite FTS5/SQL）；收藏区严绑 `is_favorite`，废弃 `workbench_pinned` 不恢复（`is_pinned` 仅留老库兼容）。
8. **低技术债与可维护性优先（防过度工程红线）**：宁可少一个锦上添花的特性，也**绝不引入难以维护的结构性技术债**；凡涉及以下高债方案默认拒绝（确需引入须先亮明长期维护代价再拍板）——(1) 自维护上游框架 Fork；(2) 与 SQLite 并行的内存热索引/双写状态同步；(3) UI Automation / 跨进程 Hook / 私有 OS 黑科技；(4) 为边角体验叠脆弱窗口动效或无收益过度拆包。加功能前必自检：**单人半年后回头看能否一眼看懂、不靠黑魔法就能改得动？**

## 4. T0–T3 分级门禁（优先 Windows 原生或 CI，避免低配 Linux 宿主重编译）

> 重型全仓门禁（`mold` + `nextest` + `cargo-deny` + `clippy` + Windows check + Collector race）由 `.github/workflows/ci.yml` 承担。**避免在低核 Linux 宿主（如 NAS）本地编译或运行 Rust 测试**，T1/T2 优先在 Windows 原生开发环境或 CI 中执行（若工作区存在本机私有规则如 `GEMINI.md` / `.agents/rules/`，以本机规则指定的构建机为准）。

| 档位 | 改动范围 | 必跑最小验证集 |
| :--- | :--- | :--- |
| **T0** | 纯文档，或纯升版（仅 `Cargo.toml`+`Cargo.lock` 且前提交已过检） | **0 编译**；纯升版跑 `cargo update --workspace --offline` |
| **T1** | 单 Crate 改动（最常见） | Windows 原生执行 `cargo test -p <crate> --lib`；改 `qollect-gpui` 必补 `cargo check -p qollect-gpui --bin qollect-gpui`；改公开接口加测直接上游 crate |
| **T2** | 跨层 / `qollect-host` / Win32 `cfg` / `Cargo.toml` 依赖变更 | Windows 原生执行受影响 crates 单测 + `RUSTFLAGS="-D warnings" cargo check -p qollect-host -p qollect-gpui`（或交由 CI Windows job 验收） |
| **T3** | 仅改 `collector/**` | `cd collector && go vet ./... && go test -race ./...` |

## 5. 短命分支开发、Squash 合入与提交前自检

- **隔离草稿与公开 `main`**：日常开发、UI 视觉微调与多轮试错一律在本地短命分支（如 `wip/<topic>`）进行，跑通对应 T0–T3 门禁后可精确暂存（严禁 `git add -A` / `.`）做本地小步 commit 方便回滚，**严禁把未收敛微调或 `autosync` 机器提交直接推上 `origin/main`**。
- **主题收敛后 Squash 归档**：一个完整主题验证稳定后，切回 `main` 执行 `git merge --squash wip/<topic>` 压成 **1 条高信噪比提交**并立即删除 `wip/<topic>` 分支；除非用户明确要求，不自动 `git push` / 打 Tag / 升版。
- **测试包禁走正式发版**：日常 Windows 真机验证优先在 Windows 开发机原生构建；仅需向外部用户分发测试包或本机 Windows 环境不可用时，再在 GitHub Actions 手动触发 `Release GPUI Installer`（保持默认 `publish=false`）拉取 Artifact 自测，不打 Tag、不发 Release、不更新 `gpui-latest.json`。
- **提交前核对**：(1) 对应 T0–T3 门禁通过；(2) 新增/修改文件未超 800/1,000 非测试行；(3) 补齐回归单测；(4) UI 改动覆盖 Mini/Normal 双形态与四视图。
