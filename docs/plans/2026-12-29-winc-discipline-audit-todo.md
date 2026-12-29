# Winc 纪律实查整改清单（To-do）

> 创建日期：2026-12-29  
> 对照基准：`AGENTS.md`（提交 `f3302f2` 新增的一句话心智、`Non-goals`、第 8–10 条纪律）  
> 审计快照：`dev-fav` HEAD `71b20d2`（`gpui-v1.3.0`；仅记录实查确认的缺口，后续统一收口）

## 目标与范围

本文档集中收敛对照 Winc 5 条工程纪律实查出的 **8 项待修短板**。已做好的部分（4 层单向依赖防火墙、零 `unsafe`、隐藏截断 16 条 + 清图片缓存、`640px` 缩略图、50 MB 备份上限、`PRAGMA quick_check` 异步化）不再重复立项；版本号收口与 CI 提速等已有专项文档的条目仅做交叉引用，避免多处维护。

---

## P0：先止血（低成本、高收益）

- [x] **W-P0-1：消除 `stream.rs` 渲染热路径的高频克隆**
  - **状态**：已完成（2026-12-29）：`CardViewModel.id` 改为 `Arc<str>`（依赖 `serde` `"rc"` 特性）；`v_virtual_list` 循环外一次 `Arc::clone(&view.snapshot)`；`render_history_row` 与 `render_collection_card` 移除整卡 `card.clone()` 并改为右键点击时按 `ix` 惰性读取；闭包仅做 O(1) `Arc::clone`，事件回调派发时才 `.to_string()`。
  - **现状证据**：`crates/qollect-gpui/src/hud_view/stream.rs` 单文件存在 **64 处** `format!` / `.to_string()` / `.clone()`；
    - `render_history_row`（`stream.rs:114`、`163`）每条可见行对 `card.id` 克隆 **9 次**，并在第 `126` 行整卡 `card.clone()`；
    - `render_collection_card`（`stream.rs:434-435`、`455`）每张卡片对 `card.id` 克隆 **10 次**，并在第 `451` 行整卡 `card.clone()`。
  - **根因**：`CardViewModel.id` 为 `String`（堆分配深拷贝），而非 `Arc<str>` 或 `SharedString`。
  - **整改方向**：
    1. 将 `CardViewModel.id` 改为 `Arc<str>`（或在 GPUI 层持有 `SharedString`，仅做 O(1) 引用计数递增）；注意维护层边界，`qollect-presenter` 不引入 GUI 依赖，因此优先用 `Arc<str>`。
    2. 右键菜单仅传 `id` 或最小摘要字段，禁止整卡 `card.clone()`。
    3. 复查 `hud-row-group-{ix}` / `coll-card-group-{ix}`、`time_label`、`headline` 等逐帧字符串分配。
  - **验收标准**：`stream.rs` 中不再出现整卡 `card.clone()`；`cargo test --workspace --no-fail-fast` 通过。

- [x] **W-P0-2：修复 `ShareItem` 吞错仍弹“已复制”Toast**
  - **状态**：已完成（2026-12-29）：`presenter/mod.rs` 显式 `match` `copy_plain_text` 结果，失败时返回“二维码已生成，但复制文本失败：{err}”；已补回归单测 `share_item_reports_clipboard_write_failure_instead_of_claiming_copy_succeeded`。
  - **现状证据**：`crates/qollect-presenter/src/presenter/mod.rs:329` 使用 `let _ = self.manager.copy_plain_text(&prepared.text).await;`，剪贴板被占用或写入失败时仍返回“已生成离线二维码并复制文本”。
  - **整改方向**：显式处理 `Result`；失败时返回错误提示或明确区分“二维码已生成，但复制文本失败”。
  - **验收标准**：补充 1 条模拟 `copy_plain_text` 返回错误的单测，断言不再谎报成功。

- [x] **W-P0-3：收敛版本号单一真源 & 补一页极简 `README.md`**
  - **状态**：已完成（2026-12-29）：`http_client.rs` 改为 `CARGO_PKG_VERSION`，删除过期 `assets/qollect-gpui.rc` 并移除 `build.rs` 引用，`qollect-gpui.iss` 改为 `#error` 强校验，`release-gpui.yml` 默认解析 `Cargo.toml` 版本号；补齐 `enforces_single_source_version_metadata` 门禁与根目录精简 `README.md`。
  - **现状证据**：
    - 仓库根目录缺失 `README.md`，缺乏对外一句话定位、实测启动/内存数据与架构概览；
    - 版本号存在 4 处漂移：`Cargo.toml:11` = `1.3.0`（提交 `71b20d2` 仅改了 `Cargo.toml` / `Cargo.lock`）、`crates/qollect-gpui/assets/qollect-gpui.rc:15,19` = `1.2.0.0` / `1.2.0`、`packaging/windows/qollect-gpui.iss:6` 与 `.github/workflows/release-gpui.yml:12,49` = `1.1.0`、`crates/qollect-core/src/http_client.rs:14` = `Qollect/1.2`。
  - **交叉引用**：版本单一真源方案详见 [`2026-12-29-maintainability-and-i18n-architecture-todo.md`](./2026-12-29-maintainability-and-i18n-architecture-todo.md)。
  - **验收标准**：根目录新增精简 `README.md`（写清一句话主心智、构建/测试入口、占位待填 Windows 实测基线表）；全仓版本号仅以 `Cargo.toml` 为准，并有自动化校验防止再次漂移。

---

## P1：补齐硬预算与缓存体验

- [ ] **W-P1-1：建立性能/内存硬门禁与实测基线台账**
  - **状态**：代码预算回归已完成（`projects_200_realistic_items_within_budget_and_truncates_hidden_raw_items`）；Windows 实机冷启动、热键首帧与空闲 1h WorkingSet 数据待 Windows 硬件手动采样回填至 `README.md`。
  - **现状证据**：当前全仓 6 条 `enforces_*` 防火墙均只守护依赖/安全/LOC，**0 个基准测试（`*bench*`）**；`.github/workflows/ci.yml` 仅跑 `check` / `test --lib` / `clippy::correctness`，无任何耗时或内存预算。
  - **整改方向**：
    1. 在 `qollect-presenter` 补充轻量可重复的投影/筛选耗时断言（Linux 开发机与 CI 均可跑，留足宽裕阈值防抖动，先建立基线数据）；
    2. 在 Windows 实机采集一次冷启动、热键唤出首帧、空闲 1h WorkingSet 数据，写入根目录 `README.md` 作为后续回归锚点；
    3. 视情况与 [`2026-12-29-cicd-speed-and-reliability-todo.md`](./2026-12-29-cicd-speed-and-reliability-todo.md) 联动纳入 CI 观测。
  - **验收标准**：至少新增 1 条自动化性能/内存预算断言，且拥有带日期、硬件与口径说明的 Windows 实机基线记录。

- [x] **W-P1-2：改进 `image_cache` 超过 8 张即整池清空的粗暴驱逐**
  - **状态**：已完成（2026-12-29）：新增 `hud_view/image_cache.rs` 的有界 LRU `BoundedImageCache`（`MAX_HUD_CACHED_IMAGES = 12`），可见态超上限仅驱逐最旧条目，隐藏态与关闭灯箱仍 100% 清空；已补单测 `bounded_image_cache_evicts_only_lru_entries_and_clears_on_hide`。
  - **现状证据**：`crates/qollect-gpui/src/hud_view/state.rs:162-169` 在 `image_cache.len() > MAX_HUD_CACHED_IMAGES`（8）时直接调用 `cache.clear()`，滚动经过第 9 张图会把当前屏幕仍可见的缩略图一起清掉并触发重复解码。
  - **整改方向**：保留“隐藏时 100% `cache.clear()`”硬纪律不变；可见态改为按小型有界容量驱逐最旧条目（或基于可见窗口索引保留 + 合理上限，如 12–16 张）。
  - **验收标准**：补充测试验证隐藏后 `image_cache.len() == 0`，且可见态滚动超上限不会清空整池。

---

## P2：零沉没成本收刀与代码整洁度

- [x] **W-P2-1：清理过期 `docs/plans/` 设计稿 & 给实验亚克力开关定去留**
  - **状态**：已完成（2026-12-29，`v1.3.2`）：21 份历史文档与 `visual-regression-baseline.md`、`style-system-boundary.md` 均已迁入 `docs/archive/`；`QOLLECT_EXPERIMENTAL_ACRYLIC` 实验原型与死分支已整段删除。
  - **现状证据**：
    - `docs/plans/` 堆积 **25 份**文档，含大量 2026-02～03 旧 Tauri 时代设计（如 `multi-workbench`、旧样式 Phase1），容易误导后续 AI 误判现役架构；
    - `crates/qollect-host/src/window_ctl/wndproc_guard.rs:102-103` 仍保留 `QOLLECT_EXPERIMENTAL_ACRYLIC` 实验开关。
  - **整改方向**：
    1. 将已废止/已归档的历史设计稿统一移至 `docs/archive/` 并在头部标明“历史归档，非现役约束”；
    2. Win11 实机验收 `QOLLECT_EXPERIMENTAL_ACRYLIC` 后二选一：**转正**（去掉实验 env var）或**整段删除**，禁止长期滞留。
  - **验收标准**：`docs/plans/` 仅保留现役有效规划；实验开关完成去留决策并删净死分支。

- [x] **W-P2-2：合并 `media.rs` 重复 PNG 编码 & 给延迟 `quick_check` 加取消句柄**
  - **状态**：已完成（2026-12-29）：`media.rs` 统一 RGBA 缓冲区后单次哈希与 PNG 编码；`ClipboardRepository` 新增 `AtomicBool` + `Notify` 取消机制（`Drop` 自动取消）与 `spawn_deferred_quick_check_with_delay`；同时顺手落地 `K2-1` SQLite schema 降级拒绝保护；均已补单测。
  - **现状证据**：
    - `crates/qollect-core/src/core/clipboard_manager/media.rs:135-172` 的 `if/else` 重复写了两次完全相同的 `PngEncoder::new(&mut png).write_image(...)` 逻辑；
    - `crates/qollect-core/src/repository/clipboard_repo/mod.rs:156-173` 的 `spawn_deferred_quick_check` 用裸 `tokio::spawn` + `sleep(2s)`，无取消信号或任务句柄。
  - **整改方向**：
    1. 统一获取 `Cow`/切片或提前转 `rgba` 后复用一份编码逻辑；
    2. 为 `spawn_deferred_quick_check` 接入取消信号（如 `AtomicBool` 或 `JoinHandle` 托管），确保短命进程/测试库快速退出时不触发尾日志与悬挂任务。
  - **验收标准**：`media.rs` 消除重复编码块；相关单测覆盖提前取消路径且全量测试通过。

- [x] **W-P2-3：关注接近 900 行红线的两份业务文件（已完成拆分）**
  - **状态**：已完成（2026-12-29，`v1.3.2`）：`crates/qollect-core/src/ai/mod.rs` 已拆分为 `config.rs` / `prompts.rs` / `mod.rs`；`crates/qollect-gpui/src/settings/mod.rs` 已拆分为 `mod.rs` / `actions.rs` / `panels.rs` / `handles.rs`，全仓生产文件均远低于 1,000 行上限。
  - **现状证据**：`crates/qollect-core/src/ai/mod.rs`（892 非测试行）、`crates/qollect-gpui/src/settings/mod.rs`（867 非测试行），均已超过 800 行推荐线，逼近 1,000 行防火墙上限（`crates/qollect-gpui/src/lib.rs` 总计 986 行，含测试）。
  - **整改方向**：无需单独停工硬拆，但下次向这两份文件新增功能时，优先按领域职责拆出子模块。
  - **验收标准**：新增功能后上述文件不突破 1,000 非测试行，且净行数呈下降趋势。

- [x] **W-P2-4：清零 `theme.rs` 外 29 处生产硬编码 `rgba_alpha(...)`**
  - **状态**：已完成（2026-12-29）：在 `MacHudPalette` 补齐 `transparent_bg`、`modal_scrim`、`toast_bg`、`toast_border`、`toast_action_bg`、`qr_surface_bg`、`quick_note_circle_bg`、`lightbox_palette`、`card_bg_preset_swatch` 与 `quick_note_check_fg`；全仓 `theme.rs` 外生产代码 `rgba_alpha(` 归零（仅 `lib.rs` 单测断言保留），并在 `enforces_thin_shell_dependency_zero_unsafe_and_loc_budget_firewall` 固化为自动门禁。
  - **现状证据**：剔除 `lib.rs` 7 处单测断言后，`crates/qollect-gpui/src/` 仍有 29 处硬编码色值分散在 `modals/lightbox_modal.rs`（6）、`settings/mod.rs`（5）、`preview/overlays.rs`（5）、`hud_view/mod.rs`（3）、`hud_view/chrome.rs`（3）、`hud_view/stream.rs`（3）以及 `ai/share/tag_modal.rs`（4）；其中 `chrome.rs` 与 `stream.rs` 多为 `rgba_alpha(0x000000, 0.0)` 透明占位色。
  - **整改方向**：
    1. 透明占位统一改用 `gpui::transparent_black()`（或 `theme.rs` 常量）；
    2. 灯箱胶囊、Modal 遮罩、Toast 底色/描边/按钮悬停色收口进 `MacHudPalette`；
    3. 收口完成后可按需补一条防火墙测试，禁止 `theme.rs` 之外出现裸色值字面量。
  - **验收标准**：生产代码除 `theme.rs` 外 `rgba_alpha(` 归零（或仅剩数据驱动的动态色值转换），浅/深色主题视觉无回退。

- **W-P2-5（长期约定）：隔离 `gpui-pre` 升级面 & 明确 Linux Wayland 暂不覆盖**
  - **状态**：长期观察（不阻塞当前主力 Windows 交付）。
  - **现状证据**：`crates/qollect-gpui/Cargo.toml` 锁定 `gpui-kit = "1.1.0"` + `"gpui-pre"`（`gpui 0.3.0`）；Linux 依赖仅启用 `x11` feature，未启用 Wayland。
  - **整改方向**：
    1. 未来升级独立版 GPUI / 新版 `gpui-kit` 时单独开分支验证，避免与业务变更混提；
    2. 在 `AGENTS.md` 或 `README.md` 持续明确 Linux 以编译与 CI 门禁为主，暂不投入 Wayland 原生踩坑。
  - **验收标准**：升级动作隔离于独立分支，无未验证的 feature 蔓延。

---

## 执行前检查清单（长期约定）

- 全程在 NAS 上串行跑门禁（禁止并发 Linux `cargo test` 与 Windows `cargo check`）
- `CARGO_TARGET_DIR` 指向 `/vol1/1000/.cache/qollector-target`（严禁 `/tmp`）
- 每完成一项即补对应回归单测，并通过精确 `git add <file>` 小步提交
