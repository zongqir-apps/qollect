# Qollect Native GPUI 颜值与交互精修 To-do 及 Windows 真毛玻璃风险调研

## 文档定位与前置约束

- **定位**：Qollect Native GPUI 后续“**纯颜值与交互精修**”备忘待办清单，以及 Windows 真毛玻璃（Acrylic / Mica）与 1px 内高光边框的技术可行性及风险调研。本文档仅作规划与决策备忘，不绑定下个版本排期，按需挑项从长计议。
- **核心范围**：补齐中文字重、替换等宽代码字体、1px 内高光边框、120~160ms GPU 微动效、Windows 真毛玻璃评估。
- **前置硬门禁（已达标）**：原 `hud_view.rs`（2,736 行）与全仓超千行文件（`platform/windows.rs`、`window_ctl.rs`、`preview/mod.rs`）均已拆分为内聚子模块；`crates/qollect-gpui` 顶层非测试代码已收敛至 `4,250` LOC 防火墙以内（`settings/handles.rs` 亦已拆出保留充足余量），全仓 0 个生产文件 ≥ 1,000 行。
- **跨模式验证铁律**：沿用 `AGENTS.md` 约定，每一项视觉或交互改动落地时，都必须同时验证 `Mini (320×450)` 与 `Normal (480×560)` 两种窗口形态，以及“**历史流区 + 收藏区 + 预览抽屉 + 设置页**”四处视图（含浅色/深色主题）。

---

## 一、UI 颜值与交互精修 To-do 清单（按 ROI 与风险分层）

### P0：低风险、纯渲染/静态资产，立竿见影

- [x] **P0-1 补齐中文字重错配**（已完成：采用方案 B 零增量，24 处 `.font_semibold()` 全部收敛为 `.font_medium()` 并纳入自动化防火墙；`register_bundled_fonts` 降级路径改为加载全部内置字重）
  - **现状**：`crates/qollect-gpui/assets/fonts/` 仅内置 `AlibabaPuHuiTi-3-Regular.ttf`（7.2 MB）与 `AlibabaPuHuiTi-3-Medium.ttf`（6.9 MB），总计 14.1 MB，在 Windows 下走 Per-User OS 字体映射（`crates/qollect-gpui/src/theme.rs:45` `pre_register_os_fonts`，0 字节私堆拷贝）；但全仓 UI 代码共有 **32 处** `.font_semibold()` 调用。
  - **备选方案**（二选一，待拍板）：
    - **方案 A**（真字重）：增补 `AlibabaPuHuiTi-3-SemiBold.ttf`（安装包约 +7 MB，Windows 下继续走 OS 文件映射，不增运行内存），同步补全 `PUHUITI_FONT_SPECS` 与 `packaging/windows/qollect-gpui.iss`。
    - **方案 B**（零增量）：不增加安装包体积，将 32 处 `.font_semibold()` 统一收敛为 `.font_medium()`，彻底消灭 DirectWrite 合成假粗体。
  - **同步顺修**：`register_bundled_fonts`（`crates/qollect-gpui/src/theme.rs:70`）在非 OS 映射降级路径下当前只加载了 Regular 单字重，可按需补齐 Medium。
  - **验收标准**：历史流、收藏卡、设置页、弹窗标题在 100%/150%/200% DPI 下均无发虚或异常加粗。

- [x] **P0-2 替换硬编码 `Consolas` 为现代等宽代码字体**（已完成：内置 `JetBrainsMono-Regular.ttf` 与 `JetBrainsMono-Medium.ttf`，纳入 OS 预注册与 Inno Setup；3 处硬编码 `"Consolas"` 全部切为 `cx.theme().mono_font_family` 并加入防火墙）
  - **现状**：3 处代码视图硬编码 `.font_family("Consolas")`（`crates/qollect-gpui/src/hud_view.rs:2360`、`crates/qollect-gpui/src/preview/mod.rs:1087`、`crates/qollect-gpui/src/preview/overlays.rs:535`），Windows 高分屏观感陈旧，Linux 下直接失效。
  - **方案**：内嵌一款开源现代等宽字体（如 `JetBrains Mono` 或 `Maple Mono` Regular + Medium，仅增加约 `300~500 KB` 安装包体积），抽统一常量 `CODE_FONT_FAMILY` 走同样的 OS 预注册与字体族配置。
  - **验收标准**：代码片段、JSON 预览与行内代码在 Win10/Win11/Linux 下均生效且中英文基线对齐自然。

- [x] **P0-3 增加 1px 内高光玻璃边框**（已完成：复用 `BoxShadow::inset()` 新增 `window_rim_shadows()` 并在 `drawer_shadows()` 叠加 1px 顶部内高光，覆盖主窗壳、设置窗与预览抽屉）
  - **现状**：`qollect-hud-root`（`crates/qollect-gpui/src/hud_view.rs:2496-2504`）仅有单层 `.border_1().border_color(palette.window_border)`，在低透明度下边界略显发散；Win11 下 `crates/qollect-host/src/window_ctl.rs:733` 已设置 `DWMWA_BORDER_COLOR = DWMWA_COLOR_NONE`。
  - **方案**：复用已源码实证支持的 GPUI D3D11 原生内阴影 `BoxShadow::inset()`（`gpui-0.3.0/src/style.rs:349-360`、`gpui_renderer_d3d11-0.3.0/src/shaders.hlsl:994-999` SDF 抗锯齿裁剪），为主窗壳、预览抽屉、弹窗叠加极轻的 1px 顶部/内边缘高光（深色 `rgba(255,255,255,0.12~0.16)`，浅色搭配柔和外发丝线与顶部内亮边）。
  - **优势与成本**：零 Win32 侵入，Win10/Win11/Linux 全平台表现一致，无额外内存开销。
  - **验收标准**：`0.40` 与 `0.98` 两档透明度下窗体轮廓清晰，四角无 1px 缝隙或锯齿。

### P1：纯 GPU 交互手感升级（不加业务状态机）

- [x] **P1-1 接入克制的 120~160ms GPU 微动效**（已完成：通过 GPUI 原生 `AnimationExt::with_animation` 接入预览抽屉 140ms 滑入、弹窗/筛选条/Toast 120ms 浮现、复制卡片 160ms 高亮环，自动遵循系统 `reduce_motion`）
  - **现状**：全仓 `with_animation` / `with_spring` 使用数为 **0**，预览抽屉开合、弹窗浮现与复制反馈均为 0ms 瞬切，体感偏硬。
  - **能力实证**：`gpui-0.3.0/src/elements/animation.rs` 原生提供 `AnimationExt::with_animation` 与 `with_spring`，且自动遵循系统 `App::reduce_motion` 无障碍偏好。
  - **落地范围**（克制、不拖沓）：
    - 预览抽屉滑入/淡出（`140ms ease-out`）。
    - 弹窗浮现微缩放与淡入（`120ms`）。
    - 复制/粘贴触发时的卡片微高亮反馈。
    - 筛选态切换的平滑过渡。
  - **验收标准**：动画期间无掉帧，开启系统“减少动画”时自动回退静态终态，连续快按键盘切换不阻塞或残留残影。

- [x] **P1-2 图标、卡片层级与细节打磨**（已完成：语义化类型角标色板、聚焦行 2.5px 左侧指示条、空态 44×44 圆标与副文案引导、色值 13×13 圆形色点；卡片背景与速记便签合并为统一 `CARD_BG_PRESETS` 色板）
  - **图标策略**：继续沿用 `gpui-kit` 内置 Lucide SVG（矢量锐利、零自维护负担），不替换整套图标库；仅在空态、类型角标、色值文本（HEX/RGB 实色小圆点预览）等高频点做精细化打磨。
  - **前置配套**：同步拆解 `hud_view.rs` 中独立渲染片段，将 `qollect-gpui` 顶层非测试 LOC 压回安全水位（`<= 4,200`）。

### P2：高平台耦合、需真机验证后再定夺

- [x] **P2-1 Windows 11 22H2+ 可选真毛玻璃实验项**（已于 `v1.3.2` 决定退役并删净 `QOLLECT_EXPERIMENTAL_ACRYLIC` 实验原型及 Win32 死分支，路线 C `Transparent + inset 1px` 玻璃高光边框作为唯一正式方案）
  - **准入门控**：必须同时满足第二节全部约束（仅 Build >= 22621、做成可选开关、同步 `DWMWA_USE_IMMERSIVE_DARK_MODE`、补 `DwmExtendFrameIntoClientArea`、解决或接受失焦退化灰底、Win10 强制降级纯半透明）。未过真机验收前不默认开启。

---

## 二、Windows 真毛玻璃（Acrylic / Mica）与 1px 高光边框落地风险调研

### 2.1 当前窗口渲染管线基线（源码实证）

- **窗口创建**：`gpui_platform_windows-0.3.0/src/window.rs:505-525` 创建 `WS_SYSMENU | WS_THICKFRAME | WS_MAXIMIZEBOX` 与 `WS_EX_APPWINDOW | WS_EX_NOREDIRECTIONBITMAP`（默认开启 DirectComposition）。
- **交换链与清屏**：`gpui_renderer_d3d11-0.3.0/src/directx_renderer.rs:1405-1413` 使用 `CreateSwapChainForComposition` + `DXGI_ALPHA_MODE_PREMULTIPLIED` + `DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL`；非 `Opaque` 窗口每帧清屏为 `[0.0, 0.0, 0.0, 0.0]`（`directx_renderer.rs:424-428`）。
- **现行外观**：`crates/qollect-gpui/src/main.rs:116` 与 `crates/qollect-gpui/src/settings/mod.rs:154` 均使用 `WindowBackgroundAppearance::Transparent`。
- **现行圆角与边框**：`crates/qollect-host/src/window_ctl.rs:716-750` 在 Win11 上调用 `DWMWCP_ROUND` + `DWMWA_BORDER_COLOR = DWMWA_COLOR_NONE`；在 Win10 上降级为 GDI `CreateRoundRectRgn` + `SetWindowRgn`。

### 2.2 三条技术路线横向对比

| 路线 | 实现机制 | 兼容性与风险 | 结论 |
| :--- | :--- | :--- | :--- |
| **路线 A**：直接切 GPUI `WindowBackgroundAppearance::Blurred` | 调用 Win10 遗留未公开接口 `SetWindowCompositionAttribute(state=4)` | 与 `WS_EX_NOREDIRECTIONBITMAP` 冲突，首帧/切焦易失效，高回报率鼠标拖窗严重掉帧 | **直接否决** |
| **路线 B**：Win11 官方 `DWMWA_SYSTEMBACKDROP_TYPE` + `DwmExtendFrameIntoClientArea` | 在 `qollect-host` 外挂 `DWMSBT_TRANSIENTWINDOW=3`（Acrylic）或 `DWMSBT_MAINWINDOW=2`（Mica）并扩展帧 `{-1,-1,-1,-1}` | 仅限 Win11 Build >= 22621；存在失焦退化灰底、暗色标志脱节、滚轮透明度冲突、边缘命中回归成本 | **唯一可行真毛玻璃路径，需真机实验** |
| **路线 C**：纯 GPUI 渲染层 | 保持 `Transparent` + 可调 Alpha（`0.40~1.00`）+ `BoxShadow::inset` 1px 内高光边框 | 零 Win32 侵入，Win10/Win11/Linux 全一致，无失焦闪烁与拖窗卡顿；缺点是无背后内容实时高斯模糊 | **零风险主力方案，建议优先落地** |

### 2.3 七大核心落地风险清单

1. **\[致命\] GPUI `Blurred` 与 DirectComposition 冲突且缺 Win11 Acrylic 映射**
   - **源码实证**：`gpui_platform_windows-0.3.0/src/window.rs:943-960` 中 `WindowBackgroundAppearance::Blurred` 仍调用 Win10 遗留 `SetWindowCompositionAttribute(ACCENT_ENABLE_ACRYLICBLURBEHIND=4)`；`DWMWA_SYSTEMBACKDROP_TYPE` 仅映射了 `MicaBackdrop (2)` 与 `MicaAltBackdrop (4)`，缺少 `DWMSBT_TRANSIENTWINDOW (3)`。
   - **后果**：在 Win11 + `WS_EX_NOREDIRECTIONBITMAP` 下，旧接口易在首帧呈现或切焦后被 DWM 废止失效，拖窗时叠加高回报率鼠标易跌至 10~20 FPS。
   - **规避**：彻底禁止直接启用 `WindowBackgroundAppearance::Blurred`。

2. **\[高危\] GPUI 未调用 `DwmExtendFrameIntoClientArea`**
   - **源码实证**：实查 `gpui_platform_windows-0.3.0/src/` 全仓无此调用，无边框仅依赖 `WM_NCCALCSIZE`（`events.rs:777-799`）裁去顶栏。
   - **后果**：若在 `qollect-host` 外挂 `DWMWA_SYSTEMBACKDROP_TYPE` 却不补 `MARGINS { -1, -1, -1, -1 }`，客户区将无法透出系统背景或顶部出现 1px 白/黑亮线。
   - **规避**：实验原型必须补齐 `DwmExtendFrameIntoClientArea`，并回归 `WM_NCHITTEST` 四周缩放边缘及最大化边距。

3. **\[高危\] 失焦自动退化为实心灰底**（置顶模式体验硬伤）
   - **机理**：微软 Fluent 设计规范强制 `DWMSBT_TRANSIENTWINDOW` 与 `Mica` 在窗口失焦时回退为纯色不透明底色。
   - **后果**：Qollect 开启“**置顶**”后，用户点回 IDE 或浏览器操作时，面板会瞬间从毛玻璃闪成不透明灰块，视觉割裂明显。
   - **规避**：需在真机实测失焦观感；若不可接受，应保持纯半透明路线或限定非置顶场景。

4. **\[高危\] 应用内明暗主题切换与 DWM 暗色标志脱节**
   - **源码实证**：GPUI 仅在建窗时调用一次 `configure_dwm_dark_mode`（`gpui_platform_windows-0.3.0/src/window.rs:574`），应用内手动切换浅/深色不会更新 `DWMWA_USE_IMMERSIVE_DARK_MODE`。
   - **后果**：Win11 Acrylic/Mica 底色直接受该标志控制，不补同步就会出现“**深色 UI 透白雾 / 浅色 UI 透黑灰**”错位。
   - **规避**：在 `theme.rs` 的 `apply_theme_mode` / `apply_win32_rounded_corners` 链路同步写入 `DWMWA_USE_IMMERSIVE_DARK_MODE`。

5. **\[高危\] Win10 `SetWindowRgn` 圆角与真毛玻璃互斥**
   - **源码实证**：`crates/qollect-host/src/window_ctl.rs:782-820` 在 Win10 下使用 GDI `CreateRoundRectRgn` + `SetWindowRgn` 硬裁圆角。
   - **后果**：叠加真毛玻璃会产生圆角锯齿黑边、原生阴影丢失，以及 `WM_SIZE` / 拖窗剧烈卡顿。
   - **规避**：**Win10 严禁启用真毛玻璃**，仅限 Win11 Build >= 22621。

6. **\[中危\] 与滚轮透明度 `0.40~1.00` 语义冲突及系统退化可读性**
   - **机理**：DWM 接管模糊半径与底层不透明下限后，滚轮只能调节上层染色遮罩透明度，无法在 40% 时看清背后文档（纯透视 vs 毛玻璃是两种交互意图）；且在 Windows 关闭“透明效果”、省电模式、RDP 远程桌面或虚拟机环境中系统会自动关闭模糊。
   - **后果**：若上层 `window_bg` alpha 设得过低，系统关闭模糊后会导致界面泛灰发糊、文字对比度下降。
   - **规避**：若实验开关上线，需单独设定叠加遮罩透明度下限，并在系统关闭透明效果时提供足够对比度的纯色托底。

7. **\[低危\] 1px 高光边框的 HiDPI 亚像素对齐**
   - **源码实证**：D3D11 着色器已原生支持 `Shadow.inset`（`gpui_renderer_d3d11-0.3.0/src/shaders.hlsl:994-999`）。
   - **规避**：在 `100% / 125% / 150% / 200%` DPI 缩放下实机检查与 Win11 `DWMWCP_ROUND`（8 DIP）及 Win10 圆角是否存在 1px 缝隙或锯齿。

### 2.4 决策与降级路径

```mermaid
flowchart TD
    A["视觉底座决策"] -->|"阶段一: 优先落地"| B["路线 C: Transparent + inset 1px 高光边框"]
    B --> C["补齐字体/等宽/120~160ms GPU 微动效"]
    A -->|"阶段二: 可选实验"| D{"OS 是否为 Win11 Build >= 22621?"}
    D -->|"否 (Win10/Linux)"| B
    D -->|"是"| E["外挂 DWMSBT_TRANSIENTWINDOW + DwmExtendFrameIntoClientArea"]
    E --> F["同步 DWMWA_USE_IMMERSIVE_DARK_MODE"]
    F --> G{"真机验收: 置顶失焦/拖窗帧率/对比度"}
    G -->|"通过"| H["设置页开放可选真毛玻璃开关"]
    G -->|"不达标"| B
```

### 2.5 建议落地节奏（从长计议版）

1. **阶段一**（零平台坑，拿下约 80% 视觉质感）：先拆减 `hud_view.rs` 将顶层非测试 LOC 压回 `<= 4,200` -> 落地 P0（字重决策 + 等宽字体 + 1px `inset` 高光边框）与 P1（120~160ms GPU 微动效）。
2. **阶段二**（独立实验验证，不绑定主线发布）：仅在具备 Win11 22H2+ 多 DPI 真机验证条件时，再做 `qollect-host` 侧 `DWMSBT_TRANSIENTWINDOW` + `DwmExtendFrameIntoClientArea` + `DWMWA_USE_IMMERSIVE_DARK_MODE` 联动原型，实测置顶失焦观感与拖窗帧率后，再决定是否做成设置页可选开关。

---

## 三、内存减脂与唤醒延迟优化备忘 To-do（仅做参考，供后续 AI 实施）

> **背景与定位**：本节整理自 2026-12-29 对 Winc / CPUI 与现役 `qollect-*` + `gpui_renderer_d3d11-0.3.0` 源码的对比审计，**仅作参考备忘，不强制绑定排期**。结论是：**保持现役 `SW_HIDE` 热驻留瞬开，不迁 CPUI、不默认上线“闲置销毁 HUD 窗”，优先落地全机型通吃、零变慢风险的确定性减脂项。**

### 3.1 现役已做对的基线（实施时勿误删 / 勿重复造轮子）

- **PuHuiTi 3 OS 零拷贝字体映射**：`crates/qollect-gpui/src/theme.rs:45-58`（`pre_register_os_fonts`，省约 35 MB 私有堆）。
- **Settings 独立窗按需创建销毁**：`crates/qollect-gpui/src/settings/mod.rs:1`（关闭即 0 MB）。
- **隐藏 / 关灯箱即清 GPU 图片缓存**：`crates/qollect-gpui/src/hud_view/state.rs:126-134`、`crates/qollect-gpui/src/hud_view/actions.rs:418`。
- **0Hz 闲置与虚拟列表**：`crates/qollect-gpui/src/hud_view/mod.rs:192-206`（`tokio::sync::watch` 事件唤醒）、`v_virtual_list`、`RENDER_TRUNCATE_BYTE_THRESHOLD = 50 KB`（`crates/qollect-presenter/src/format.rs:5`）。
- **全局 `MiMalloc` 与有界 SQLite**：`crates/qollect-gpui/src/main.rs:10`、`crates/qollect-core/src/repository/clipboard_repo.rs:182-188`（`cache_size = -2000`、`mmap_size = 4194304`、`max_connections(2)`）。
- **GPUI 着色器已预编译**：实查 `gpui_renderer_d3d11-0.3.0/src/directx_renderer.rs:1793` 使用 `include_bytes!(... .cso)`，无运行时 HLSL 编译。

### 3.2 推荐落地的零副作用减脂清单（按 ROI 排序）

- [x] **M0-1 预览抽屉改用中尺寸预览图，不再直解 4K/5K 原图**（已完成：入库缩略图统一为 `640px`，预览抽屉优先复用缩略图并收紧 `MAX_HUD_CACHED_IMAGES = 8`，原图仅在点击放大 Lightbox 时按需解码，已补 GPUI 缓存计数回归单测）
  - **现状**：`crates/qollect-gpui/src/preview/mod.rs:784-788, 828` 直接把 `raw_image_path` 喂给 `img(...).image_cache(&self.image_cache)`；`crates/qollect-gpui/src/hud_view/mod.rs:26` 的 `MAX_HUD_CACHED_IMAGES = 12` 只按张数计数、不按字节封顶。连续浏览 12 张 4K 截图可产生最高约 396 MB（`3840×2160×4×12`）瞬时 RGBA 解码峰值并撑大 `DirectXAtlas`。
  - **参考改法**：
    - 仅在用户显式点击放大 **Lightbox**（`crates/qollect-gpui/src/modals/lightbox_modal.rs:144`）时解码 `raw_image_path`。
    - 预览抽屉改用现有缩略图（如观感偏糊，可将 `crates/qollect-core/src/core/clipboard_manager.rs:621, 1990` 的缩略图目标边长从 `300` 适度升至 `640~960`，或按需惰性生成预览图并设字节上限）。
    - 可同步将缓存策略收紧（例如对大图单独限制缓存条数 `<= 2`）。
  - **单测 / 验收**：确认预览抽屉不触发 `raw_image_path` 解码、Lightbox 仍可查看清晰原图；验证 Mini/Normal 双形态图片区清晰度与无裁剪。

- [x] **M0-2 隐藏时真正截断 `raw_items` 并无条件清空 `preview_textarea`**（已完成：隐藏时保留顶部 16 条防闪并 `shrink_to_fit()`，跳过隐藏态 preview hydration，UI 侧无条件清空 `preview_textarea` / `synced_preview_text` / `last_preview_source_text`，并补回归单测）
  - **现状**：
    - `crates/qollect-presenter/src/presenter.rs:121-134`（`reset_on_panel_hidden`）只将 `page_limit` 重置回 `DEFAULT_PAGE_SIZE (60)`，**未截断或清空 `state.raw_items`**（滚动加载后最多保留 `MAX_PAGE_LIMIT = 1000` 条记录及其克隆的 `ViewSnapshot.cards`）。
    - `crates/qollect-gpui/src/hud_view/state.rs:163` 仅在 `synced_preview_text.len() > 2048` 时清空 `preview_textarea`，小文本及 `last_preview_source_text` 仍常驻。
  - **参考改法**：
    - `crates/qollect-presenter/src/presenter.rs:335` 的 `SetPanelVisible(true)` 本来每次唤醒都会重查 SQLite（`reload_stream_into_state`）。
    - 隐藏时将 `state.raw_items` 截断至顶部 `12~20` 条并 `shrink_to_fit()`（**避免直接清成 `[]`，以防唤醒至 SQLite 返回前 1–2 帧闪空态**），再发布精简快照；`state.rs` 无条件清空 `preview_textarea`、`synced_preview_text` 与 `last_preview_source_text`。
  - **单测 / 验收**：在 `qollect-presenter` 补充回归单测——加载超过 60 条后触发 `SetPanelVisible(false)`，断言 `raw_items.len() <= 20` 且再次 `SetPanelVisible(true)` 正常恢复首屏 60 条。

- [x] **M1-1 修复 `PRAGMA shrink_memory` 对双连接池可能漏缩的问题**（已完成：循环 `try_acquire` 逐连接执行 `PRAGMA shrink_memory`，并补双连接池回归单测）
  - **现状**：`crates/qollect-core/src/repository/clipboard_repo.rs:186-188` 配置了 `max_connections(2)`，但 `shrink_memory()`（`clipboard_repo.rs:239-247`）仅对池执行 1 次 `PRAGMA shrink_memory`，只保证缩到 1 条连接。
  - **参考改法**：将 `min_connections` 维持 `1` 并确认或显式逐连接收缩 / 评估是否仅保留 `max_connections(1)`（需验证后台入库写与 UI 搜索读不相互阻塞后再定）。

- [x] **M1-2 启动期 `PRAGMA quick_check(1)` 后移 + 30s 自动查更新延迟触发**（已完成：`quick_check(1)` 后移至启动 2s 后异步执行；更新检查改为首次打开 HUD 或设置页时单次触发，`--minimized` 启动不拉起 TLS）
  - **现状**：
    - `crates/qollect-presenter/src/app_runtime.rs:58` 在 `gpui_kit::application().run(...)` 前同步 `block_on` 执行 `init_core_and_presenter`，其中 `crates/qollect-core/src/repository/clipboard_repo.rs:197` 同步跑 `PRAGMA quick_check(1)`，阻塞冷启动首帧。
    - `crates/qollect-gpui/src/hud_view/mod.rs:319-336` 在启动 30s 后自动联网查更新（即使最小化未使用过），提前拉起 `reqwest` + `rustls` TLS 栈（`crates/qollect-core/src/updater.rs:100-110`）。
  - **参考改法**：`quick_check(1)` 移至首帧渲染后的后台任务（校验异常时记日志并走恢复/提示）；启动查更新推迟至首次打开 HUD 或设置页后触发。

- [x] **M1-3 复核 `15s` 阶段 `K32EmptyWorkingSet` 是否造成唤醒缺页微卡顿**（已完成：按拍板拆出 `trim_process_heap()`，15s/180s 仅执行 `mi_collect(true)` + `HeapCompact` + `PRAGMA shrink_memory`，`K32EmptyWorkingSet` 推迟至 3600s 深度闲置）
  - **现状**：`crates/qollect-gpui/src/host.rs:25-26` 在隐藏 `15s` / `180s` 后调用 `trim_win32_working_set()`（`crates/qollect-host/src/window_ctl.rs:454-465`），其中 `K32EmptyWorkingSet` 会强行把热代码页与 OS 映射字体页踢出物理工作集。
  - **参考改法**：保留 `mi_collect(true)` 与 `PRAGMA shrink_memory`，在 Win10/11 实机对比“保留 `15s K32EmptyWorkingSet` vs 推迟到更长闲置或移除”的唤醒延迟与工作集差异后再拍板。

- [x] **M2-1 收紧截图入库瞬时解码峰值（可选）**（已完成：`MAX_SAFE_IMAGE_DIM` 收紧为 `12_000`、`MAX_SAFE_IMAGE_PIXELS` 收紧为 `36_000_000`、`max_alloc` 上限收紧为 `256 MB`，哈希复用 `as_rgba8()` 避免多余整帧拷贝，缩略图统一为 `DEFAULT_THUMBNAIL_MAX_DIM = 640`）
  - **现状**：`crates/qollect-core/src/core/clipboard_manager.rs:557` + `crates/qollect-core/src/core/thumbnail.rs:6, 48-51` 允许最高 `64 MP`、`512 MB max_alloc` 全量解码后再缩至缩略图，高频复制大图时易拉高瞬时堆与 MiMalloc 留存。
  - **参考改法**：评估按头尺寸做合理上限校验/分步降采样，确保不损正常高清截图入库体验。

### 3.3 明确暂缓 / 不推荐事项（防止后续 AI 走弯路）

- **不推荐：默认启用“闲置销毁 HUD 窗（方案 A）”**
  - **原因**：`gpui_renderer_d3d11-0.3.0/src/gpui_renderer_d3d11.rs:28-64` 中 `D3D11Session`（`DirectXDevices` + 驱动堆）为进程级全局共享，销毁单个 HUD 窗无法释放大头驱动底座（理论稳态仅省约 `15–25 MB`，含 `BUFFER_COUNT=3` 交换链约 `7.3 MB` @1.5× DPI 与初始 `1024²` 图集约 `5 MB`），在 `16 GB` 主流机型上仅占约 `0.11%`；却可能把低配/混显/节能笔记本的每次唤醒拖至 `100–250 ms`（典型估算 `25–75 ms`，须重绘 `DirectXAtlas` 中文字形）。
  - **若未来确有真实用户内存反馈才重开评估**：届时须将 `host.rs:387` 的托盘/热键协调器从 `window.spawn` 提升至应用级 `cx.spawn`，在 `window_ctl.rs` 清理 `registered_hud_hwnd` 与 `PREV_AUX_WNDPROCS`（防 HWND 复用），且**不得**在设置页增加面向普通用户的开关（违背“零配置做减法”定位），也不得保留永久隐藏的僵尸分支；仅允许用临时环境变量做 Win 实机 A/B 测，测完二选一收敛。
- **不推荐：现在将 Qollect 从 GPUI 重写为 CPUI（Winc 引擎）**
  - **原因**：`DEEIX-AI/cpui`（创建于 2026-11-28，当前 `0.4.3`）极早期且 API 变动剧烈；Windows 端刚在 `0.4.3`（PR #579）因 D3D11 驱动内存与 MPO 抖动回退为 GDI `softbuffer`，无背景模糊且高质感圆角/动画/毛玻璃上限受限。仅作长期观察，至少待其 Windows 呈现稳定过 `0.x` 期后再评估。
- **实施前注意约束**：改完上述任一代码项后，按 `AGENTS.md` 串行跑通 `cargo test --workspace --no-fail-fast`、`RUSTFLAGS="-D warnings" cargo check --workspace --target x86_64-pc-windows-gnu --all-targets` 与 `cargo clippy --workspace --lib -- -D clippy::correctness`，并遵守 `window_ctl/`、`platform/windows.rs` 等存量超标文件“只减不增”棘轮规则。

---

## 四、架构病灶与并发债务备忘 To-do（基于 HEAD 实证，仅做参考）

> **定位**：独立于颜值精修与内存减脂，记录全仓架构审计发现的 5 个真实结构性问题（优先修复前两条高危并发/线程问题）。

- [x] **A0-1 拆分 `dispatch()` 全局 `state.lock().await` 中的慢速 I/O**（已完成：`RecognizeItemOcr` / `ShareItem` / `RevealItemInFolder` / `OpenItemTarget` 均已移出 `PresenterState` 互斥锁，并补阻塞型 mock OCR 并发不阻塞回归单测）
  - **现状**：`crates/qollect-presenter/src/presenter/mod.rs:287` 进入 `dispatch()` 即持有唯一的 `tokio::sync::Mutex<PresenterState>`，并在锁内 `.await` 执行慢操作（如 `crates/qollect-presenter/src/presenter/dispatch_items.rs:21` 的 `recognize_image_and_update`，以及多处 `update_item` / `set_favorite` / `copy_plain_text`）。单次 OCR 耗时 1–10s 期间，所有搜索、上下键、切 tab 甚至 `SetPanelVisible(false)` 都会排队阻塞。
  - **参考改法**：慢速 I/O（优先 `RecognizeItemOcr`）移出锁外：加锁读快照/参数 -> 释放锁异步执行 -> 完成后重新加锁更新状态并发布快照。
  - **回归单测**：构造阻塞型 mock OCR，并发发起 `RecognizeItemOcr` 与 `MoveFocusDown` / `UpdateSearchInput`，断言后者不被 OCR 阻塞。

- [x] **A0-2 收敛 `facade.rs` 与 `settings.rs` 共 17 处 `block_on()` 跨池硬桥接**（已完成：`FALLBACK_RUNTIME` 限制 `worker_threads(1)` 并加告警；新增非阻塞 `run_on_tokio()` 桥接，HUD 与 Settings 运行时调用全量切至 `*_async().await`；`shutdown_sync` 加 3s 超时边界）
  - **现状**：`crates/qollect-presenter/src/facade.rs:30-65, 140`（7 处）与 `crates/qollect-presenter/src/settings.rs:358-587`（10 处）在 GPUI `background_executor` 工作线程里调用 `qollect_core::async_rt::block_on(...)` 等待 Tokio 完成；退出路径 `shutdown_sync()` 直接在 UI 线程 `block_on`。此外 `crates/qollect-core/src/async_rt.rs:7, 24` 隐含默认全核的 `FALLBACK_RUNTIME`。
  - **参考改法**：长耗时操作（AI/OCR/更新/同步）改走通道/async Future 回调，避免死占 GPUI 工作线程；`FALLBACK_RUNTIME` 显式限制 `worker_threads(1)` 并加告警日志。

- [x] **A1-1 应用级协调器与启动更新检查脱离 HUD 窗口寿命**（已完成：`attach_resident_daemon_coordinator` 事件循环提升至应用级 `cx.spawn`，延迟更新检查收归 `SettingsRuntimeHandles` 并以应用级任务执行）
  - **现状**：`crates/qollect-gpui/src/host.rs:387` 把进程级 `TrayDaemonEvent` 循环挂在 `window.spawn`；`crates/qollect-gpui/src/hud_view/mod.rs:319` 把 `schedule_startup_update_check` 寄生在 `QollectHudView`。
  - **参考改法**：后续顺手将两者提至应用级 `cx.spawn`，减少 `SettingsRuntimeHandles.hud_window` 等跨窗口耦合。

- [x] **A1-2 持续消化存量巨文件与测试/文档漂移**（已完成：`platform/windows.rs`、`window_ctl.rs`、`preview/mod.rs` 已在前序提交拆分，`presenter/src/lib.rs` 的 1,316 行单测已迁出至独立 `tests.rs`，`settings/mod.rs` 的 `SettingsRuntimeHandles` 已拆至 `settings/handles.rs`，前置 LOC 门禁说明已同步）
  - **现状**：`crates/qollect-core/src/platform/windows.rs`（1,279 行）、`crates/qollect-gpui/src/preview/mod.rs`（1,041 行）仍超千行红线；`crates/qollect-gpui/src/settings/mod.rs`（973 行）与 `crates/qollect-core/src/ai/mod.rs`（946 行）逼近红线；`crates/qollect-presenter/src/lib.rs`（1,357 行，约 1,330 行为测试）未按规范拆独立 `*_tests.rs`。注：`window_ctl.rs` 已开始拆分为 `crates/qollect-host/src/window_ctl/` 目录（2026-12-29），本文档前文旧路径引用及 `hud_view.rs 2,736 行` 描述待后续顺手同步。
  - **参考改法**：按棘轮原则逐步按职责拆小；将 `presenter/src/lib.rs` 的测试迁至独立测试模块。

- [x] **A2-1 明确双配置真源边界并治理 Win32 全局 static**（已完成：`UiLayoutPrefs` 注明双真源边界且 `clear_all_data_async` 同步擦除明文搜索历史/速记草稿；`APP_NAME_CACHE` 已切为有界 FIFO `BoundedStringCache` 并补单测）
  - **现状**：业务配置在 SQLite `config_repo`，UI 状态在独立 `gpui_ui_state.json`（`crates/qollect-presenter/src/model.rs:6` 用全局 `Mutex<()>` 串行整文件读写）；Win32 侧分散着 `HOTKEY_SUPPRESSION` / `PREV_AUX_WNDPROCS`、`EXTERNAL_WINDOW_MRU`、`APP_NAME_CACHE`（满容量直接 `clear()` 全清抖动，`crates/qollect-core/src/platform/windows.rs:18`）。
  - **参考改法**：确保备份/重置逻辑同步覆盖两处真源；`APP_NAME_CACHE` 改为有界淘汰而非全清；不急于一次性迁移 `gpui_ui_state.json`。

---

## 五、终极派工分级（可直接丢给下一个 AI 执行）

### 5.1 毋庸置疑 · 零争议必改 6 项（推荐按序实施）

1. **A0-1**：把 `RecognizeItemOcr` 等慢速 I/O 移出 `PresenterState` 全局 `Mutex`（`crates/qollect-presenter/src/presenter/mod.rs:287`、`dispatch_items.rs:21`）+ 补并发不阻塞单测。
2. **M0-1**：预览抽屉改用中尺寸缩略图，不再直解 `raw_image_path`（`crates/qollect-gpui/src/preview/mod.rs:784-788`）；原图留给 Lightbox。
3. **M0-2**：隐藏时截断 `raw_items`（保留顶部 `12~20` 条防闪）并无条件清空 `preview_textarea`（`crates/qollect-presenter/src/presenter/mod.rs`、`crates/qollect-gpui/src/hud_view/state.rs:163`）。
4. **M1-2（前半）**：将启动期 `PRAGMA quick_check(1)` 移至首帧渲染后异步执行（`crates/qollect-presenter/src/app_runtime.rs:58`、`crates/qollect-core/src/repository/clipboard_repo/mod.rs`）。
5. **M1-1 + A0-2（局部）**：修复 `PRAGMA shrink_memory` 对双连接池只收缩 1 次的问题，并将 `async_rt.rs:7, 24` 的 `FALLBACK_RUNTIME` 限制为 `worker_threads(1)`。
6. **去手搓微优化（若保留二维码）**：[x] 已启用 `qrcode` `features = ["image"]`，删掉 `share/qr_generator.rs` 双循环 `put_pixel`（已完成）。

### 5.2 方向明确但不紧急（第二批按需推进）

- **A0-2（主体）**：收敛 `facade.rs` 与 `settings.rs` 共 17 处 `block_on()` 跨池硬桥接。
- **A1-1**：把 `host.rs:387` 托盘协调器与 `hud_view/mod.rs:319` 启动查更新提到应用级 `cx.spawn`。
- **A1-2**：拆分超千行文件（`platform/windows.rs`、`preview/mod.rs`）并迁移 `presenter/src/lib.rs` 内的 1,300+ 行测试。

### 5.3 人工逐项拍板结论（2026-12-29 已锁定）

| 项目 | 拍板结论 | 备注 / 给后续 AI 的边界 |
| :--- | :--- | :--- |
| **自动更新检查时机** | **后置** | 从开机 30s 改为首次打开 HUD 或设置页后再查（避免 `--minimized` 启动白拉起 TLS）。 |
| **离线二维码分享** | **保留 + 简化** | 启用现成依赖 `qrcode` 的 `features = ["image"]`，删掉 `share/qr_generator.rs` 手写 `put_pixel` 循环（像素效果一致）。 |
| **内置 AI 助手弹窗** | **保留** | 用户在用，且后续可能继续调整；勿擅自删除，注意避免绑死在 `block_on` 或全局锁。 |
| **6 色卡片背景** | **保留** | 用户有时会用；后续可顺手与 QuickNote 5 色合并为一套调色板定义。 |
| **独立「速记便签（QuickNote）」弹窗** | **保留** | 用户当临时草稿纸使用，且底层 `CreateQuickNote` 被“AI 存为收藏”与“多选合并成便签”复用。 |
| **`K32EmptyWorkingSet` 时机** | **推迟至 1 小时（3600s）** | `mi_collect(true)` 与 `PRAGMA shrink_memory` 仍保留在 15s / 180s；避免工作期高频热键唤醒缺页微卡顿。 |
| **M0-1 预览抽屉缩略图边长** | **`640px`** | 仅在用户点击放大 Lightbox 时才解码 `raw_image_path` 原图。 |
| **`code_language.rs` 语言识别** | **收紧为 4 种** | 仅准确识别 `JSON / SQL / Shell / HTML`（零新依赖，不引入 `betlang` 等冷门库，降低误判与维护负担）。 |
| **`content_policy.rs` 数字噪声过滤** | **维持现状** | 已有设置开关与单测覆盖，本次不改。 |
| **Collector 云端采集** | **暂不动 / 默认保留** | 未列入删减清单，如需调整须再确认。 |
| **卡片备注 UI 优化（新记备忘）** | **已完成** | 已去掉全屏黑幕居中弹窗；改为预览抽屉内联单行编辑条（抽屉关闭时回退为无遮罩底部停靠条），命名统一为 `ItemNoteInlineEditor`。 |
| **JSON 导出/导入备份（来自 `SSD/` 对账）** | **已完成** | 已新增 `core/backup.rs`（仅导/入文本、链接、代码、标签、备注、收藏与元数据，跳过图片/文件，按 `content_hash` 幂等合并），并在设置页「数据与维护」接入原生文件对话框入口。 |
| **采集网页来源 URL（`source_url`）** | **已完成** | 已在 `platform/mod.rs` + `platform/windows/formats.rs` 实现 `CF_HTML` 头部 `SourceURL:` 轻量读取（限 4096 字节、仅放行 HTTP/HTTPS，零 UI Automation），并在预览抽屉展示可点击来源胶囊。 |
| **独立钉代码悬浮小窗（Pin Window）** | **暂缓** | 现役主窗置顶 + Mini 模式已覆盖单条盯屏；GPUI 每多开 1 窗会新增交换链与图集（约 8–15 MB/个），除非明确需要同时钉多张小窗，否则不立项。 |

- **已明确否决项**：默认启用“闲置销毁 HUD 窗（方案 A）”、将 Qollect 从 GPUI 重写迁 CPUI。

### 5.4 旧设计稿（`SSD/`）对账与后续清理备忘

- `SSD/` 下 4 份 2026-02-12 的旧 `ClipBox` 设计稿已与 HEAD `78f8c85` 完成对清：
  - **补回项**已并入上表（JSON 导出/导入、`CF_HTML SourceURL:`）；非线性微动效已在第一节 P1-1 记录。
  - **明确暂缓/降级项**：独立 Pin 小窗、真磨砂玻璃（见第二节）、HTML/RTF 富文本原样保留、向量搜索/插件接口。
  - **已完成清理（2026-12-29）**：`.tmp/`、`.lh/`、`SSD/`（4 份旧 `ClipBox` 设计稿对清后已移除）、重复 `hex_nibble`（合并至 `format.rs` 的 `pub(crate) fn hex_nibble`）、遗留 Tauri 注释（`events.rs`、`async_rt.rs`、`platform/windows/mod.rs`）。
  - **仍保留的兼容逻辑与未拍板项**：老库迁移逻辑（`restore_legacy_obfuscated_sqlite_header`、`config.master.key` / `qollect-sealed-v1`、`AIConfig::from_legacy`）、“编辑原文前保留最初备份（后悔药）”、色彩解析/会议号验证码快捷实体是否保留、macOS 预留平台文件去留。

---

## 六、精致度（Craft）二次精修备忘 To-do（2026-12-29 实查补充）

> **定位**：聚焦“功能之外一眼能看出贵不贵”的 5 项视觉细节缺口（零新依赖、不改业务架构），按 ROI 排序；配合 [`2026-12-29-winc-discipline-audit-todo.md`](./2026-12-29-winc-discipline-audit-todo.md) 中的 `W-P2-4`（29 处生产硬编码 `rgba_alpha` 清零）一并收口。

- [x] **C0-1 浅色模式补齐 3 层明度阶梯**（已于 `v1.3.2` 落地：`window_bg=#F6F6F8` 画布、纯白 `#FFFFFF` 抽屉/输入/收藏卡，校准 `row_focused_bg`、`hairline` 与 `window_border`，并补 `light_theme_has_three_layer_luminance_and_calm_accent_selection` 单测）
  - **现状证据**：`crates/qollect-gpui/src/theme.rs:368-375` 中深色模式已做 3 层（`#1E1E22` 画布 → `#28282E` 抽屉 → `#2A2A2F` 输入），但浅色模式 `window_bg` 与 `drawer_bg` 全为纯白 `#FFFFFF`，`row_focused_bg` 仅 `4.2%` 蓝、`hairline` 仅 `4.5%` 黑，白贴白显平。
  - **改法**：将浅色 `window_bg` 微调为极浅中性灰（如 `#F6F6F8`），让抽屉、收藏卡、输入框保持纯白浮出；同步微校 `row_focused_bg`、`hairline` 与 `window_border` 对比度。
  - **验收标准**：`Mini (320×450)` 与 `Normal (480×560)` 浅色四视图层次分明，无发灰或发糊感，0.40/0.98 透明度下均清晰。

- [x] **C0-2 Mini 态元数据字号降级，拉开正文与时间层级**（已于 `v1.3.2` 落地：`render_history_row` 时间戳与 `source_app` 降至 `10.5px` / `11.0px`，`render_collection_card` 时间戳降至 `11.0px`）
  - **现状证据**：`crates/qollect-gpui/src/hud_view/stream.rs:281` 行头时间戳写死 `12px`，而 Mini 紧凑态正文同样为 `12px`（`stream.rs:326`），视觉主次糊成一片。
  - **改法**：时间戳与 `source_app` 统一下调至 `10.5px` 或 `11px` 并弱化对比度；收敛为 3 级字号体系（正文 `13px/12px`、辅助 `11.5px/11px`、角标与提示 `10.5px`），尽量配合等宽数字对齐。
  - **验收标准**：`320×450` Mini 模式下扫读时正文第一眼最突出，时间与来源明显退后一级。

- [x] **C0-3 收敛多选高亮色 `#83D84A` 与类型角标饱和度**（已于 `v1.3.2` 落地：`row_selected_bg` 收敛回强调蓝浅底，下调 `type_badge_colors` 饱和度，单测锁定色相）
  - **现状证据**：`crates/qollect-gpui/src/theme.rs:341, 372` 的 `row_selected_bg` 使用荧光草绿 `#83D84A`，叠加类型角标 4 色（紫/蓝/绿/橙）+ 收藏金 + 强调蓝，320px 小窗内色彩略杂。
  - **改法**：将 `row_selected_bg` 统一收回到 `accent` 同色系浅底（或极中性石墨灰），适度降低类型角标饱和度，全窗坚持“单一强调色 + 收藏金克制点缀”。
  - **验收标准**：多选态与聚焦态区分明确但色相统一，浅/深色下均无刺眼跳色。

- [x] **C1-1 Mini 顶栏去“框套框”降噪（向 Omnibox 命令面板演进）**（已于 `v1.3.2` 落地：低频顶栏图标默认压淡并在悬停标题栏时提亮，搜索栏右侧未激活按钮移除硬描边改用 `chip_bg` 轻填充）
  - **现状证据**：`crates/qollect-gpui/src/hud_view/chrome.rs:22-150` 在 `320px` 宽度内顶栏常驻 5 个图标按钮、搜索栏右侧又并排 2~3 个描边小方块，略偏缩小版工具栏。
  - **改法**：低频顶栏图标默认压淡（hover 窗顶区域提亮），搜索栏旁按钮去掉多余硬描边改极浅填充微底；后续可按需将 `#tag` / `@type` 演进为输入框内联可退格 Chip。
  - **验收标准**：`320×450` 首眼视觉聚焦在“搜索框 + 首批内容行”，不显拥挤且所有入口仍一键可达。

- [x] **C2-1 搜索命中词高亮、日期分组锚点与 6 张视觉基准图**（代码与无头 GPUI 测试已于 `v1.3.2` 落地：历史流按 `timeline_offsets` 渲染 `hud-date-group` 分组头，搜索命中词施加 `card-search-hit` 高亮底色；6 张 Windows 实机对比截图仍待 Windows 硬件手动采样）
  - **现状证据**：`crates/qollect-gpui/src/hud_view/stream.rs` 当前仅过滤不标亮命中词，无“今天 / 昨天 / 更早”极细分组分隔线；`docs/visual-regression-baseline.md` 尚未固化完整对比截图。
  - **改法**：搜索态为正文匹配片段施加极轻主色底或加粗高亮；按天插入极细弱化分组头；锁死 6 张固定状态基准图（浅/深 × Mini/Normal + 搜索态 + 空态）用于每次 UI 改版验收，并顺带校验未来英文 i18n 文案膨胀不爆框。
  - **验收标准**：搜索态 0.3 秒定位命中位置；历史流跨天节奏清晰；UI 改版有固定对照基线。
