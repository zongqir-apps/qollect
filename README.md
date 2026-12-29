# Qollect

基于 **Rust + GPUI**（纯原生 4-crate 架构，零 WebView2）的现代桌面剪贴板管理器，配套独立 Go 服务端 `collector/`。

> 核心心智：**热键瞬开 → 毫秒检索 → 粘贴即走 → 零打扰低占用**。

版本号以根目录 `Cargo.toml` 的 `[workspace.package].version` 为单一真源。

## 架构概览

| 模块 | 职责与边界 |
| :--- | :--- |
| `crates/qollect-core` | 核心领域模型、SQLite/FTS5 仓储、剪贴板监听、AI/OCR/翻译守卫、内网 SMTP 邮件中继、离线二维码与 Collector 上报（零 GUI 依赖） |
| `crates/qollect-presenter` | 纯状态机、`AppRuntime`、同步门面、`SettingsPresenter` 与视图投影（零 GUI 依赖，禁止直连 `sqlx` / `reqwest`） |
| `crates/qollect-host` | 唯一 OS / Win32 隔离层（热键、托盘、单实例、窗口定位/圆角/DWM、自启、更新拉起、WorkingSet 回收） |
| `crates/qollect-gpui` | 原生 GPU 薄 UI 壳（`#![forbid(unsafe_code)]`，禁止直连 `qollect-core` / `tokio` / `windows` FFI） |
| `collector/` | 独立 Go 自托管采集与归档服务（详见 [`collector/README.md`](./collector/README.md)） |

## 本地构建与门禁命令

在低核/NAS 开发机上建议将 `CARGO_TARGET_DIR` 指向 `/vol1/1000/.cache/qollector-target`（避免占用 `/tmp`），并**串行**执行以下门禁；全仓 Linux 与 Windows 交叉验证亦可由 `.github/workflows/ci.yml` 远端卸载执行。Linux 仅用于研发与 CI 门禁，暂不覆盖 Wayland 原生桌面特性。

```bash
# 定向单测（开发内循环）
cargo test -p qollect-core -p qollect-presenter -p qollect-host --no-fail-fast
cargo test -p qollect-gpui --no-fail-fast

# 全仓单测（含架构防火墙与 GPUI 交互测试）
cargo test --workspace --no-fail-fast

# Windows 交叉静态零告警检查
RUSTFLAGS="-D warnings" cargo check --workspace --target x86_64-pc-windows-gnu --all-targets

# Clippy 正确性检查
cargo clippy --workspace --lib -- -D clippy::correctness

# Collector Go 检查与竞态单测
cd collector && go vet ./... && go test -race ./...
```

## Windows 实机性能基线（待实测填入）

| 指标 | 当前实测值 | 硬件 / 系统 | 采样日期 | 备注 |
| :--- | :--- | :--- | :--- | :--- |
| 冷启动耗时 | 待实测填入 | 待填写 | 待填写 | 从进程启动到首帧可交互 |
| 热键唤出首帧 | 待实测填入 | 待填写 | 待填写 | 后台托盘休眠态按下全局热键到画面可见 |
| 空闲 1h WorkingSet | 待实测填入 | 待填写 | 待填写 | 隐藏托盘驻留 1 小时后私有内存/工作集 |

## 文档索引

- 工程纪律与协作规范：[`AGENTS.md`](./AGENTS.md)
- 现役待办与待裁决：[`docs/plans/active-todo.md`](./docs/plans/active-todo.md)
- 日常微瑕积压清单：[`docs/polish-backlog.md`](./docs/polish-backlog.md)
- 历史设计归档（非现役权威）：[`docs/archive/README.md`](./docs/archive/README.md)
- Collector 部署指南：[`collector/README.md`](./collector/README.md)
