# Qollect 现役待办与待裁决清单

本文档是 `v1.3.2` 收口后 `docs/plans/` 下唯一的现役待办与待裁决清单。日常微瑕现象仍按流程登记于 [`docs/polish-backlog.md`](../polish-backlog.md)；已完成的 `2026-12-29` 专项计划与源码调研原文均已归档至 [`docs/archive/README.md`](../archive/README.md)。

## 一、Windows 真机实测与肉眼验收（仅缺硬件采样）

- [ ] **W-P1-1**：在 Windows 实机采集冷启动耗时、热键唤出首帧与空闲 `1h` WorkingSet，回填至 [`README.md`](../../README.md) 性能基线表（无头代码预算回归单测已落地）。
- [ ] **C2-1**：在 Windows 实机补齐 `6` 张固定状态基准截图（浅/深色 × Mini/Normal + 搜索态 + 空态），作为后续 UI 改版对照锚点。
- [ ] **i18n P3**：在 Windows `100% / 125% / 150% / 200%` DPI 下肉眼复核英文界面宽度与窄窗按钮防截断（无头 GPUI 与托盘测试已通过，双 CJK 棘轮均归 `0`）。
- [ ] **托盘与手势**：在 Win10/11 浅/深色任务栏与多 DPI 下核对 `4` 态托盘图标清晰度，并实机确认中键托盘暂停/恢复及中键卡片纯文本粘贴手势。

## 二、历史遗留待裁决项（拍板前不动代码）

- [ ] 老库历史迁移兼容逻辑（`restore_legacy_obfuscated_sqlite_header`、`config.master.key` / `qollect-sealed-v1`、`AIConfig::from_legacy`）是否已无老库包袱、可择机退役。
- [ ] “编辑原文前保留最初备份（后悔药）”功能是否立项。
- [ ] 色彩解析、会议号、验证码等快捷实体识别是否继续全量保留。
- [ ] `macOS` 预留平台文件继续保留作三等接口预留还是彻底裁剪。

## 三、已锁死防复发底线与按需备忘（非待办）

- **已定案否决路线**：不迁 CPUI、不默认上线“闲置销毁 HUD 窗”；Win11 `QOLLECT_EXPERIMENTAL_ACRYLIC` 已于 `v1.3.2` 退役（路线 C `Transparent + inset 1px` 为唯一正式方案）；常驻底部按键提示条已由 `P-002` 退役，改走 `?` / `F1` 弹窗与设置页速查表。
- **构建与发版节奏**：常规小版本保持 `Cargo.toml` 中 `[profile.release] lto = false`（`v1.3.2` 实测 `lto = "thin"` 将发版拉长至 `15m 40s`），仅大版本里程碑按需临时评估开启；NAS 本机编译统一使用 `/vol1/1000/.cache/qollector-target`（严禁 `/tmp`），并串行执行三道门禁。
- **依赖与架构守则**：`gpui-kit` / `gpui-pre` 升级须单开分支验证；Linux 仅作研发与 CI 门禁，暂不覆盖 Wayland；守住现有 `4` 个核心 Trait，不引入空转抽象；内网 SMTP 邮件中继为绝对刚需红线，严禁删减或禁用。
- **按需诊断工具**：多 Worktree 并发构建成为瓶颈时再评估 `sccache`（可接 R2）；排查 CPU 热点或测试覆盖盲区时按需使用 `samply` / `cargo-llvm-cov`。
