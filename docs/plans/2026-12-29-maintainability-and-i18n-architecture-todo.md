# Qollect 长期可维护性与彻底国际化（i18n）架构 Todo（独立规划）

> **隔离约束**：本文件为**独立新增**的可维护性与国际化架构待办，与 `2026-12-29-ui-polish-todo-and-acrylic-research.md`、`2026-12-29-interaction-design-and-tray-polish-todo.md`、`2026-12-29-cicd-speed-and-reliability-todo.md` 解耦。实施前请先确认并行任务已合入并重新核对行号。

---

## 一、长期可维护性与可扩展性清单

- [ ] **K0-1 版本号收敛为唯一真源（`Cargo.toml`）**
  - **现状**：实查存在多处版本漂移——`Cargo.toml` 为 `1.2.1`；`crates/qollect-gpui/assets/qollect-gpui.rc:15,19` 仍为 `1.2.0.0` / `1.2.0`；`packaging/windows/qollect-gpui.iss:6` 与 `.github/workflows/release-gpui.yml:49` 兜底值仍为 `1.1.0`；`crates/qollect-core/src/http_client.rs:14` 的 `user_agent` 写死为 `Qollect/1.2`。
  - **方案**：以 `[workspace.package].version` 为唯一真源；`build.rs` / 发版工作流动态注入 `.rc` 版本与 `User-Agent`，移除 `iss` 和 workflow 中过时的硬编码兜底版本；可补一条测试断言发版元数据与 `CARGO_PKG_VERSION` 一致。

- [ ] **K1-1 逐步用强类型 `PresenterError` 替代 `Result<T, String>`**
  - **现状**：`qollect-presenter` 对外接口几乎全返回 `Result<..., String>`（`qollect-core` + `qollect-presenter` 错误/unwrap 匹配达 344 处），且用户提示文案直接硬编码拼在 `core` / `presenter` 层。
  - **方案**：不搞一次性大爆炸重写，从新接口与高改动路径开始引入极简枚举（`NotFound` / `Validation` / `Storage` / `Network` / `Cancelled` / `PermissionDenied`），**后端只返回错误码与结构化参数，展示文案统一由 UI 层通过 i18n 目录翻译**。
  - **收益**：UI 可按错误语义精准决策（如条目已删静默跳过、网络超时提供重试按钮），且彻底解除后端对中文文案的耦合。

- [ ] **K1-2 隔离 pre-1.0 的 `gpui-kit` 升级爆炸半径**
  - **现状**：`crates/qollect-gpui/Cargo.toml` 锁定 `gpui-kit = "1.1.0"` 与 `"gpui-pre"`，视图代码多处直接调用上游组件 API。
  - **约定**：保持高频复用原语（按钮、图标、tooltip、边框/阴影 token、动效时长）收敛在 `theme.rs` 与少量共享 helper；升级 `gpui-kit` 始终单开分支验证，不与业务功能混提。

- [ ] **K2-1 SQLite Schema 降级 / 回滚保护**
  - **背景**：个人 dogfooding 允许激进试新版本，回滚老版本安装包是常见逃生路径。
  - **方案**：确保迁移前自动备份（沿用现有 `backup_database_before_migration`）；若旧版程序打开了更高 `schema_version` 的数据库，明确报错拒绝覆盖写入，保护新数据不被老代码破坏。

- [ ] **K2-2 守住克制的 Trait 边界**
  - **现状**：全仓仅 4 个核心 `pub trait`（`PlatformClipboard`、`OcrProvider`、`HudShellHost`、`CoreEventSink`），抽象极为干净。
  - **约定**：严禁为“未来可能”提前引入插件注册表或空转抽象层，坚持真实需求驱动。

---

## 二、彻底且防漏的国际化（i18n）架构方案

### 2.1 目标与核心防漏机制

核心要求：**彻底覆盖、后续好演进、把“漏翻译 / 写死中文”变成编译期或 CI 门禁报错，而不是靠人工肉眼检查。**

```mermaid
flowchart LR
    T["唯一翻译真源 (zh-CN / en-US)"] --> G["强类型 Key / Catalog (零拼写错)"]
    G --> H["qollect-host (托盘菜单/Tooltip)"]
    G --> P["qollect-presenter (错误码/转换名称/时间)"]
    G --> U["qollect-gpui (HUD/预览/弹窗/设置)"]
    F["CI 防火墙测试 (enforces_i18n_parity_and_no_hardcoded_cjk)"] --> G
    F --> U
    F --> P
```

### 2.2 技术选型（严守 `AGENTS.md` 零臃肿三问）

- **推荐主方案：零重依赖强类型目录 + 双重 CI 自动化防火墙**（推荐 `qollect-i18n` 小模块或置于 `qollect-presenter/src/i18n/`）：
  - **不推荐盲引重型运行时库**：如完整 ICU 全家桶（包体与常驻数据大）。若未来需扩展 5+ 语言或复杂复数规则，可再无痛评估轻量的 `rust-i18n`（编译期展开）或 `fluent-bundle`。
  - **当前 2 语言（`zh-CN` / `en-US`）最优解**：
    1. 定义强类型 `Locale` 枚举（`ZhCn` / `EnUs`，后续加语言只需新增变体，编译器会自动报错列出全仓所有漏配分支！）。
    2. 定义分域消息结构（按 `common`、`hud`、`preview`、`settings`、`modals`、`tray`、`errors`、`transforms` 拆分），或用带参数占位符的强类型枚举方法（如 `fn deleted_toast(count: usize) -> String`）——**彻底消灭字符串 Key 拼错和参数个数不匹配**。
    3. **禁止在 `core` / `presenter` 拼面向用户的中文句子**：`core` 仅返回强类型错误/状态；`presenter` 投影 `ViewSnapshot` 时按当前 `Locale` 翻译，或把语义 Key 交给 UI 层翻译。

### 2.3 三道防漏自动化防火墙（写进 `#[test]` / CI）

1. **Key 100% 对等门禁（编译期保障）**：
   - 使用穷举 `match locale { Locale::ZhCn => ..., Locale::EnUs => ... }`（禁止写 `_ =>` 兜底分支！）。
   - 若未来采用 JSON/TOML/YAML 资源文件方案，则必须配 `enforces_i18n_key_parity` 单测，断言所有语言文件 Key 集合与 `{param}` 占位符 100% 一致，缺失或多余直接红灯。
2. **禁止硬编码中文防火墙（`enforces_no_hardcoded_cjk_in_ui`）**：
   - 仿照现役 `enforces_thin_shell_dependency_zero_unsafe_and_loc_budget_firewall`，扫描 `qollect-gpui/src/`、`qollect-presenter/src/`（排除 `i18n/` 目录、注释、`#[cfg(test)]` 与显式白名单如语言自称 `"简体中文"`），发现裸写中文字符字面量直接失败。
   - **效果**：无论是人还是后续 AI，只要在界面里偷懒写死一句中文，CI 立刻拦住。
3. **空字符串与占位符残余校验**：
   - 断言所有译文 `trim()` 非空、不包含未替换的 `{...}` 模板残余、按钮文案不含截断风险超长字符（按模块设合理长度上限警示）。

### 2.4 分阶段实施路径（防止一次性大改炸掉主线）

- **Phase 0（基线与边界）**：先确认现役 `language` 字段的唯一真源（`general_cfg.language`），建好 `i18n/` 模块框架（按模块拆小，严守单文件 `< 800` 行）和 `enforces_no_hardcoded_cjk` 存量棘轮（先锁定允许文件计数，只减不增！）。
- **Phase 1（后端与错误解耦）**：配合 `K1-1` 把 `presenter` / `settings` 的中文错误 Toast 与 `transforms.rs`、`format.rs` 相对时间文案迁入 `i18n/`。
- **Phase 2（托盘与核心视图迁移）**：迁移 `tray_daemon.rs` 菜单/Tooltip、`hud_view/`、`preview/`、`modals/`、`settings/panels.rs` 与 `context_menu.rs`。
- **Phase 3（严苛防火墙收口 + 英文版宽度验收）**：
  - 将 `enforces_no_hardcoded_cjk` 棘轮阈值收紧至 **0**，并开启语言切换实时生效测试（无需重启即可切换托盘/HUD/设置页）。
  - **英文文本膨胀验收（必做！）**：英文标签通常比中文长 `20%~40%`——必须在 **`Mini (320×450)`**、`Normal (480×560)` 及窄窗设置页（`375×667`、`560×700`）下逐页核对按钮不竖排挤压、不截断、不重叠。
  - **单测补齐**：在 `qollect-gpui` 增加 `#[gpui_kit::test]` 覆盖中/英切换后四处视图（历史流/收藏区/预览抽屉/设置页）实时刷新且无遗留旧语言字符串。

### 2.5 明确不做（防过度设计）

- 暂不支持 RTL（阿拉伯语/希伯来语）镜像布局；
- 暂不引入在线翻译平台 SaaS 同步链路；
- 切换语言后，用户已复制的历史剪贴板正文、用户自建标签和备注保持原样不翻译。
