# Qollect 长期可维护性与彻底国际化（i18n）架构 Todo（独立规划）

> **隔离约束**：本文件为**独立新增**的可维护性与国际化架构待办，与 `2026-12-29-ui-polish-todo-and-acrylic-research.md`、`2026-12-29-interaction-design-and-tray-polish-todo.md`、`2026-12-29-cicd-speed-and-reliability-todo.md` 解耦。实施前请先确认并行任务已合入并重新核对行号。

---

## 一、长期可维护性与可扩展性清单

- [x] **K0-1 版本号收敛为唯一真源（`Cargo.toml`）**
  - **已落地（Wave 1）**：`crates/qollect-core/src/http_client.rs` 改用 `concat!("Qollect/", env!("CARGO_PKG_VERSION"))`；删除过时的 `crates/qollect-gpui/assets/qollect-gpui.rc` 及 `build.rs` 中的 `rerun-if-changed`；`packaging/windows/qollect-gpui.iss` 移除 `"1.1.0"` 兜底并改为 `#error` 强校验；`.github/workflows/release-gpui.yml` 在空输入时动态解析 `Cargo.toml`；新增 `enforces_single_source_version_metadata` 自动化防火墙测试。

- [x] **K1-1 逐步用强类型 `PresenterError` 替代 `Result<T, String>`**（已于 `v1.3.2` 全量收敛）
  - **已落地**：`crates/qollect-presenter/src/error.rs` 与 `i18n/errors.rs` 覆盖全部 28 种错误变体，存量 29 处 `Result<T, String>` 公开签名全部迁至 `PresenterResult<T>`，UI 调用端统一经 `show_err` 本地化展示。

- **K1-2 隔离 pre-1.0 的 `gpui-kit` 升级爆炸半径**（长期约定）
  - **现状**：`crates/qollect-gpui/Cargo.toml` 锁定 `gpui-kit = "1.1.0"` 与 `"gpui-pre"`，视图代码多处直接调用上游组件 API。
  - **约定**：保持高频复用原语（按钮、图标、tooltip、边框/阴影 token、动效时长）收敛在 `theme.rs` 与少量共享 helper；升级 `gpui-kit` 始终单开分支验证，不与业务功能混提。

- [x] **K2-1 SQLite Schema 降级 / 回滚保护**
  - **已落地（Wave 1）**：`migrations.rs` 在 `db_version > CURRENT_SCHEMA_VERSION` 时记录 `ERROR` 并直接返回 `Err(sqlx::Error::Protocol(...))` 拒绝打开写入，已补回归单测 `refuses_to_open_database_with_newer_schema_version`。

- **K2-2 守住克制的 Trait 边界**（长期约定）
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

- [x] **Phase 0（基线与边界）**：已落地 `crates/qollect-presenter/src/i18n/`（`Locale`、`errors`、`time`、`transforms`、`toasts`，无 `_ =>` 通配符）、目录非空/无 `{}` 残余校验单测，以及 `enforces_presenter_i18n_and_cjk_ratchet_firewall`（`<= 4` 文件）与 `enforces_ui_cjk_ratchet_firewall`（`<= 18` 文件）双棘轮防火墙。
- [x] **Phase 1（后端与错误解耦）**：配合 `K1-1` 已将 `transforms.rs`、`format.rs` 相对时间、`presenter/mod.rs`、`dispatch_items.rs`、`dispatch_paste.rs` 的错误与 Toast 文案全部迁入 `i18n/`，上述 5 个生产文件实现零裸写 CJK（`settings.rs` 等存量后续按需迁移）。
- [x] **Phase 2（托盘与核心视图迁移）**：已于 `v1.3.2` 全量迁移 `qollect-host` 托盘提示/错误、`qollect-presenter` 全域词表（`i18n/{patterns,hud,settings,time,email,errors}.rs`），以及 `qollect-gpui` 全部 18 个视图/弹窗/设置文件（`theme.rs`、`hud_view/`、`preview/`、`modals/`、`settings/`）。
- [x] **Phase 3（严苛防火墙收口 + 双语切换测试）**：已于 `v1.3.2` 完成——`enforces_presenter_i18n_and_cjk_ratchet_firewall` 与 `enforces_ui_cjk_ratchet_firewall` 双棘轮均收紧至 **0**；新增 `switches_locale_live_across_hud_preview_modals_and_mini` 无头 GPUI 测试与 `english_tray_tooltips_and_menu_labels_contain_zero_cjk_across_all_states` 托盘测试（Windows 实机多 DPI 英文宽度复核仍待 Windows 硬件手动核验）。

### 2.5 明确不做（防过度设计）

- 暂不支持 RTL（阿拉伯语/希伯来语）镜像布局；
- 暂不引入在线翻译平台 SaaS 同步链路；
- 切换语言后，用户已复制的历史剪贴板正文、用户自建标签和备注保持原样不翻译。
