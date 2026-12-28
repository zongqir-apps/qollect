# Qollect Native GPUI 颜值与交互精修 To-do 及 Windows 真毛玻璃风险调研

## 文档定位与前置约束

- **定位**：Qollect Native GPUI 后续“**纯颜值与交互精修**”备忘待办清单，以及 Windows 真毛玻璃（Acrylic / Mica）与 1px 内高光边框的技术可行性及风险调研。本文档仅作规划与决策备忘，不绑定下个版本排期，按需挑项从长计议。
- **核心范围**：补齐中文字重、替换等宽代码字体、1px 内高光边框、120~160ms GPU 微动效、Windows 真毛玻璃评估。
- **前置硬门禁**：`crates/qollect-gpui` 顶层非测试代码行数当前为 **4,496 / 4,500**（`hud_view.rs` 单文件 2,736 行，仅剩 4 行余量）。在落地任何新增 UI 交互项前，必须先将 `hud_view.rs` 中独立辅助视图拆分或清理冗余路径，把水位压回安全线以下（建议 `<= 4,200`）。
- **跨模式验证铁律**：沿用 `AGENTS.md` 约定，每一项视觉或交互改动落地时，都必须同时验证 `Mini (320×450)` 与 `Normal (480×560)` 两种窗口形态，以及“**历史流区 + 收藏区 + 预览抽屉 + 设置页**”四处视图（含浅色/深色主题）。

---

## 一、UI 颜值与交互精修 To-do 清单（按 ROI 与风险分层）

### P0：低风险、纯渲染/静态资产，立竿见影

- [ ] **P0-1 补齐中文字重错配**（消除合成假粗体发虚）
  - **现状**：`crates/qollect-gpui/assets/fonts/` 仅内置 `AlibabaPuHuiTi-3-Regular.ttf`（7.2 MB）与 `AlibabaPuHuiTi-3-Medium.ttf`（6.9 MB），总计 14.1 MB，在 Windows 下走 Per-User OS 字体映射（`crates/qollect-gpui/src/theme.rs:45` `pre_register_os_fonts`，0 字节私堆拷贝）；但全仓 UI 代码共有 **32 处** `.font_semibold()` 调用。
  - **备选方案**（二选一，待拍板）：
    - **方案 A**（真字重）：增补 `AlibabaPuHuiTi-3-SemiBold.ttf`（安装包约 +7 MB，Windows 下继续走 OS 文件映射，不增运行内存），同步补全 `PUHUITI_FONT_SPECS` 与 `packaging/windows/qollect-gpui.iss`。
    - **方案 B**（零增量）：不增加安装包体积，将 32 处 `.font_semibold()` 统一收敛为 `.font_medium()`，彻底消灭 DirectWrite 合成假粗体。
  - **同步顺修**：`register_bundled_fonts`（`crates/qollect-gpui/src/theme.rs:70`）在非 OS 映射降级路径下当前只加载了 Regular 单字重，可按需补齐 Medium。
  - **验收标准**：历史流、收藏卡、设置页、弹窗标题在 100%/150%/200% DPI 下均无发虚或异常加粗。

- [ ] **P0-2 替换硬编码 `Consolas` 为现代等宽代码字体**
  - **现状**：3 处代码视图硬编码 `.font_family("Consolas")`（`crates/qollect-gpui/src/hud_view.rs:2360`、`crates/qollect-gpui/src/preview/mod.rs:1087`、`crates/qollect-gpui/src/preview/overlays.rs:535`），Windows 高分屏观感陈旧，Linux 下直接失效。
  - **方案**：内嵌一款开源现代等宽字体（如 `JetBrains Mono` 或 `Maple Mono` Regular + Medium，仅增加约 `300~500 KB` 安装包体积），抽统一常量 `CODE_FONT_FAMILY` 走同样的 OS 预注册与字体族配置。
  - **验收标准**：代码片段、JSON 预览与行内代码在 Win10/Win11/Linux 下均生效且中英文基线对齐自然。

- [ ] **P0-3 增加 1px 内高光玻璃边框**（Specular Rim）
  - **现状**：`qollect-hud-root`（`crates/qollect-gpui/src/hud_view.rs:2496-2504`）仅有单层 `.border_1().border_color(palette.window_border)`，在低透明度下边界略显发散；Win11 下 `crates/qollect-host/src/window_ctl.rs:733` 已设置 `DWMWA_BORDER_COLOR = DWMWA_COLOR_NONE`。
  - **方案**：复用已源码实证支持的 GPUI D3D11 原生内阴影 `BoxShadow::inset()`（`gpui-0.3.0/src/style.rs:349-360`、`gpui_renderer_d3d11-0.3.0/src/shaders.hlsl:994-999` SDF 抗锯齿裁剪），为主窗壳、预览抽屉、弹窗叠加极轻的 1px 顶部/内边缘高光（深色 `rgba(255,255,255,0.12~0.16)`，浅色搭配柔和外发丝线与顶部内亮边）。
  - **优势与成本**：零 Win32 侵入，Win10/Win11/Linux 全平台表现一致，无额外内存开销。
  - **验收标准**：`0.40` 与 `0.98` 两档透明度下窗体轮廓清晰，四角无 1px 缝隙或锯齿。

### P1：纯 GPU 交互手感升级（不加业务状态机）

- [ ] **P1-1 接入克制的 120~160ms GPU 微动效**
  - **现状**：全仓 `with_animation` / `with_spring` 使用数为 **0**，预览抽屉开合、弹窗浮现与复制反馈均为 0ms 瞬切，体感偏硬。
  - **能力实证**：`gpui-0.3.0/src/elements/animation.rs` 原生提供 `AnimationExt::with_animation` 与 `with_spring`，且自动遵循系统 `App::reduce_motion` 无障碍偏好。
  - **落地范围**（克制、不拖沓）：
    - 预览抽屉滑入/淡出（`140ms ease-out`）。
    - 弹窗浮现微缩放与淡入（`120ms`）。
    - 复制/粘贴触发时的卡片微高亮反馈。
    - 筛选态切换的平滑过渡。
  - **验收标准**：动画期间无掉帧，开启系统“减少动画”时自动回退静态终态，连续快按键盘切换不阻塞或残留残影。

- [ ] **P1-2 图标、卡片层级与细节打磨**
  - **图标策略**：继续沿用 `gpui-kit` 内置 Lucide SVG（矢量锐利、零自维护负担），不替换整套图标库；仅在空态、类型角标、色值文本（HEX/RGB 实色小圆点预览）等高频点做精细化打磨。
  - **前置配套**：同步拆解 `hud_view.rs` 中独立渲染片段，将 `qollect-gpui` 顶层非测试 LOC 压回安全水位（`<= 4,200`）。

### P2：高平台耦合、需真机验证后再定夺

- [ ] **P2-1 Windows 11 22H2+ 可选真毛玻璃实验项**（System Acrylic）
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
