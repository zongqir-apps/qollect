# Qollect GPUI UI 壳规范（`crates/qollect-gpui/`）

本 crate 是纯原生 GPU 界面壳（零 WebView2）。所有业务逻辑、状态机与筛选条件必须下沉到 `qollect-presenter` / `qollect-core`。

## 1. 薄 UI 壳硬防火墙（自动化测试锁死）

- `#![forbid(unsafe_code)]`；
- 生产依赖**严禁**直连 `qollect-core`、`tokio`、`sqlx`、`reqwest`、`windows` FFI；
- 生产代码**严禁**出现 `qollect_core::`、`tokio::`、`.manager()`（由 `enforces_thin_shell_dependency_zero_unsafe_and_loc_budget_firewall` 机器化拦截）；
- 单文件非测试代码硬上限 **1,000 行**（推荐 `<= 800` 行，单测超过 ~200 行拆至同级 `*_tests.rs` 或 `tests/`）。
- **核心刚需红线**：独立发信弹窗、右键与预览邮件入口、设置页 SMTP 配置（支撑内网办公邮件中继）严禁删减或禁用。

## 2. 视觉、热路径与双形态四视图铁律

1. **统一 Design Tokens**：色板、透明度、阴影、圆角与字号统一取自 `src/theme.rs`，克制使用强调色。
2. **动效与热路径纪律**：动效保持 `120~180ms ease-out` 并自动遵循 `reduce_motion`；长列表优先虚拟滚动；图片缩略图惰性解码封顶 `640px`（原图仅灯箱解），隐藏 30s 闲置后 `image_cache == 0`（关灯箱即刻清零），隐藏后 `raw_items <= 16`；禁止在渲染热路径高频 `clone` 整张视图模型或做慢 I/O。
3. **单一自由缩放窗与四视图铁律**：HUD 为单一自由拖拽窗口（默认 `420×540`，可自由缩放范围 `300×390` ~ `960×900`，宽度 `< 380px` 自动切紧凑态）；每次改动界面或交互，必评估紧凑窄窗（`300×390`）与常规宽窗（`420×540`）下的 **历史流区、收藏区、预览抽屉、设置页**，覆盖浅/深色主题与交互/空态/错态。
4. **窄窗防裁剪**：弹层与设置页在 `300×390`、`375×667`、`560×700` 下必须无裁剪、按钮不竖排挤压、内容可滚动。
5. **后端筛选优先**：搜索词、类型、标签、日期与收藏主筛选一律经 `qollect-presenter` 下推至 `qollect-core`（SQLite FTS5 / SQL），UI 壳禁做主列表内存过滤。

## 3. 本地必跑校验（T1）

```bash
cargo test -p qollect-gpui --lib
cargo check -p qollect-gpui --bin qollect-gpui   # 防 test-support 假绿，必跑
```
