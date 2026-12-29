# Qollect CI/CD 极致编译提速与零成本可靠性 Todo（独立规划）

> **隔离约束**：本文件为**独立新增**的 CI/CD 与工程门禁待办，与 `2026-12-29-ui-polish-todo-and-acrylic-research.md`、`2026-12-29-interaction-design-and-tray-polish-todo.md` 解耦。实施时只改 `.github/workflows/`、`.cargo/`、`Cargo.toml`（profile/dev-deps）与配置，不碰业务运行时代码。

## 一、现役基线（2026-12-29 实查，勿重复造轮子）

- `.cargo/config.toml`：已为 `x86_64-pc-windows-msvc` 配置 `linker = "rust-lld.exe"`。
- `Cargo.toml`：已设置 `[profile.dev] debug = "line-tables-only"`、`[profile.dev.package."*"] debug = false`、`[profile.release] strip = "symbols"`。
- `.github/workflows/ci.yml` & `release-gpui.yml`：已接入 `swatinem/rust-cache@v2`、Windows Defender 白名单、`release-gpui.yml` 已配置 `save-if: dev-fav` 复用缓存。
- **核心短板**：`ci.yml` 所有检查（`check --all-targets`、`test --lib`、`clippy`）全挤在慢且贵的 `windows-latest` 上；未设置 `CARGO_INCREMENTAL=0`；仍用单进程 `cargo test`；缺少依赖/安全/属性测试零成本门禁。

---

## 二、CI/CD 与编译提速（按 ROI 排序）

```mermaid
flowchart LR
    P["Push / PR"] --> L["Linux 极速门禁 (ubuntu-latest + mold 3.1 + nextest + clippy)"]
    P --> W["Windows 轻量门禁 (check + qollect-host Win32 FFI)"]
    P --> N["可选实验 job (nightly 并行前端 cargo check)"]
    L --> R["Release 发版 (stable + rust-lld.exe + thin LTO)"]
    W --> R
```

- [x] **C0-1 `ci.yml` 显式加 `CARGO_INCREMENTAL=0`**（5 秒改动）
  - **原因**：CI 环境下开启增量编译会撑大 `swatinem/rust-cache` 体积并拖慢缓存恢复与保存，关闭后整体更快更稳。
  - **落地**：已在 `.github/workflows/ci.yml` 顶层添加 `env: CARGO_INCREMENTAL: "0"`。

- [x] **C0-2 将主单测与 `clippy` 迁至 `ubuntu-latest`（Rust 1.90+ 默认 LLD）**（最高 ROI）
  - **现状**：`ci.yml` 的 `gpui-windows-gate` 全跑在 `windows-latest`。
  - **方案**：拆分两个并行 job——Linux 跑 `cargo test --workspace --lib` + `cargo clippy --workspace --lib -- -D clippy::correctness`；Windows 仅跑 `cargo check --workspace --all-targets` + `cargo test -p qollect-host --lib`（Win32 FFI 真验证）。
  - **落地**：已拆分为并行 `gpui-linux-gate`（`ubuntu-latest`）与轻量 `gpui-windows-gate`（`windows-latest`，移除 `clippy` 组件与全仓单测）。

- [x] **C0-3 引入 `cargo-nextest` 替代 `cargo test`**
  - **收益**：每个测试在独立进程并发执行，提速同时能顺手暴露 `APP_NAME_CACHE`、`HOTKEY_SUPPRESSION` 等全局 static 跨测试串扰。
  - **注意**：`ci.yml` 使用预编译安装 action（如 `taiki-e/install-action@nextest`），避免在 CI 里源码现编。
  - **落地**：`gpui-linux-gate` 已接入 `taiki-e/install-action@nextest` 并执行 `cargo nextest run --workspace --lib`。

- [x] **C1-1 Linux 开发机与 Linux CI 启用 `mold 3.1.0`**
  - **依据**：`mold 3.1.0`（2026 年 Rust 重写）在 Linux 链接阶段中位数显著快于 LLD（`wild 0.11.0` 亦为高速备选）。
  - **边界**：仅用于 Linux；Windows 正式发版继续留用 `rust-lld.exe`（`mold` Windows 支持仍处 beta，且编译/打包而非链接占发版大头，硬换收益仅约 2–5 秒）。
  - **落地**：CI Linux job 已接入 `rui314/setup-mold@v1` 并传递 `RUSTFLAGS="-C link-arg=-fuse-ld=mold"`；本机 NAS `/home/zongqir/.cargo/config.toml` 已固化 `jobs = 3` 与 `linker-features=+lld`（配合 `/vol1/1000/.cache/link-shims`）。

- [x] **C1-2 评估 `release` profile 开启 `lto = "thin"`（结论：常规小版本保持 `lto = false`）**
  - **实测结论（2026-12-29，`gpui-v1.3.2`）**：启用 `lto = "thin"` 后，Windows 发版 CI `release-gpui.yml` 总耗时从 `v1.3.1` 的 `4m 28s` 升至 `15m 40s`（`build-gpui-installer` `15m 37s`，含首次重建缓存与恢复 `lettre`）；安装包受内置字体（约 14.1 MB）主导，净增至 `23,239,783 B`（`+549,103 B`，叠加 `lettre` 与双语词表）。
  - **决策**：小版本/Patch 发版已回退 `lto = false` 保证出包速度（仅在有需要的大版本里程碑时临时评估开启）。
  - **现状**：`Cargo.toml` 当前为 `lto = false`、`codegen-units = 16`。
  - **方案**：在 `release-gpui.yml` 实测对比 `lto = "thin"`（或进一步测试 `lto = "fat"` + `codegen-units = 1`）的编译增量、安装包体积与运行性能，再决定是否固化。
  - **暂缓原因**：需结合下一次正式发版 CI 实测编译耗时与产物体积对比后再拍板。

- [x] **C2-1 并行实验 `nightly` 并行前端快速 `check` job**（已于 `v1.3.2` 在 `.github/workflows/ci.yml` 新增非阻塞 `gpui-nightly-check` job，`continue-on-error: true`、`RUSTFLAGS="-Z threads=0"`，正式发版 `release-gpui.yml` 保持 `stable`）
  - **背景**：Rust 编译器团队已于 2026-11-16 在 nightly 默认启用并行前端（官方测试单 crate `cargo check` 最多提速约 30–44%）。
  - **策略**：可在 `ci.yml` 增加非阻塞（`continue-on-error: true`）或独立快速反馈 job 尝鲜；正式 `release-gpui.yml` 保持 `stable`，待 2027 年稳定化后再切换。
  - **暂缓原因**：实验性非阻塞特性，当前优先稳定落地 Linux + mold + nextest 主链路。

- **C2-2 按需项：多 Worktree / 并行 AI 环境接入 `sccache`（可接 Cloudflare R2）**
  - **场景**：多分支或并行 AI 开发时，`rust-cache` 按分支隔离会重复编 `gpui-kit`、`sqlx`、`reqwest` 等重依赖。接入 `sccache`（本地盘或现有 R2）可跨分支共享编译产物。
  - **约束**：启用 `sccache` 时必须配合 `CARGO_INCREMENTAL=0`。
  - **暂缓原因**：涉及 R2 凭据与本地存储运维配置，待多 Worktree 并发构建成为瓶颈时再推进。

---

## 三、零运行时成本可靠性与质量工具（全在 `dev` / CI）

- [x] **Q0-1 接入 `cargo-deny`（供应链与重复依赖门禁）**
  - **收益**：0 运行内存、0 安装包增量；自动拦截重复大依赖（如同时拉入两份 `windows` / `image` / `rustls`）、CVE 漏洞与许可证冲突。
  - **落地**：已新增 `deny.toml`（禁用 `jieba-rs` / `tauri` / `warp`，校验许可证与未知源），并在 `gpui-linux-gate` 接入 `taiki-e/install-action@cargo-deny` 与 `cargo deny check`。

- [x] **Q1-1 为纯算法模块引入 `proptest` 属性测试**
  - **目标模块**：`qollect-core` 的 `tokenizer.rs`、`safe_open.rs`、`qollect-presenter` 的 `transforms.rs` 与 `format.rs`。
  - **重点**：随机输入 CJK / Emoji / 畸形字节与边界长度，断言零 panic 与 UTF-8 边界安全。
  - **落地**：已新增 `crates/qollect-core/tests/proptest_algorithms.rs` 与 `crates/qollect-presenter/tests/proptest_and_snapshots.rs`（`ProptestConfig::with_cases(64)`）。

- [x] **Q1-2 为 `projection.rs` 引入 `insta` 快照测试**
  - **收益**：锁定 `ViewSnapshot` / `CardViewModel` 投影结构，防止 UI 重构时悄悄丢字段或格式回归。
  - **落地**：已在 `crates/qollect-presenter/Cargo.toml` 添加 `insta`（`json` feature）并在 `proptest_and_snapshots.rs` 锁定文本/链接/代码三类 `CardViewModel` 内联 JSON 快照（`time_label` 归一化以跨时区/语言稳定）。

- **Q2-1 按需项：使用 `cargo-llvm-cov` / `samply`**
  - **用途**：定位核心模块覆盖盲区与 Windows 实机唤醒/滚动真实 CPU 热点。
  - **暂缓原因**：按需诊断工具，无需常驻 CI 门禁。

---

## 四、本地 Linux（NAS）防爆盘约定

- **严禁将 `CARGO_TARGET_DIR` 指向 `/tmp`**：本机根分区 `/` 仅 117 GB，2026-12-29 曾因废弃 `/tmp/qollect-cargo-target`（38 GB）飙至 98%。
- **统一落在 `/vol1` 大盘**：本地编译/测试统一保持 `CARGO_TARGET_DIR=/vol1/1000/.cache/qollector-target`（`/vol1` 总量 7.3 TB，余量充足）。
- **明确避免的坑**：不为追新往 `qollect-core` 生产依赖里引入重型运行库（如 ONNX、OpenTelemetry 全家桶、`jieba-rs`），守住 Qollect 的低常驻内存基线。
