[English](README.md) | 简体中文 · [官网主页](https://qollect.zongqir.com) · [版本下载](https://github.com/zongqir-apps/qollect/releases)

# Qollect

基于 **Rust + GPUI**（零 WebView2 / Electron）的原生 **Windows 10/11** 桌面剪贴板管理器，配套可选的独立 Go 自托管归档服务（`collector/`）。

> **热键瞬开 -> 毫秒检索 -> 粘贴即走 -> 零打扰低占用。**

<p align="center">
  <img src="docs/screenshots/hero-banner.png" alt="Qollect — 原生 Rust + GPUI Windows 10/11 剪贴板管理器" width="840" />
</p>

<p align="center">
  <img src="docs/screenshots/qollect-promo.gif" alt="Qollect 12.5 秒演示动图：Alt+X 瞬开、明暗矿物主题、OKLCH 色板与 JSON 语法预览、收藏区与 Mini 模式" width="840" />
  <br />
  <sub><a href="docs/screenshots/qollect-promo.mp4">查看 30fps 高清 MP4（1.1 MB）</a></sub>
</p>

## 界面预览

| 浅色 · 历史流 (`420×540`) | 深色 · 历史流 (`420×540`) | 浅色 · 收藏区 (`420×540`) |
| :---: | :---: | :---: |
| <img src="docs/screenshots/hud-light-normal.png" alt="Qollect 浅色 Normal 历史流" width="265" /> | <img src="docs/screenshots/hud-dark-normal.png" alt="Qollect 深色 Normal 历史流" width="265" /> | <img src="docs/screenshots/hud-light-favorites.png" alt="Qollect 浅色收藏区低饱和矿物着色卡片" width="265" /> |
| **色板预览 · OKLCH 与对比度** | **深色预览 · JSON 语法高亮** | **浅色 · Mini** (`300×390`) |
| <img src="docs/screenshots/hud-preview-color.png" alt="Qollect 色板智能预览：OKLCH、色阶与 WCAG 对比度" width="265" /> | <img src="docs/screenshots/hud-preview-code-dark.png" alt="Qollect 深色 JSON 语法高亮预览抽屉" width="265" /> | <img src="docs/screenshots/hud-light-mini.png" alt="Qollect 浅色 Mini 紧凑视图" width="192" /> |

## 平台聚焦

Qollect 有意将 **Windows 10/11 作为唯一的一等桌面交付平台**，不强行铺开跨平台包袱：

- **Windows 10/11**：原生 GPU 渲染、全局热键、系统托盘、多 DPI 窗口钳位、OS 字体文件映射，并为 Win11 DWM 特性提供清晰的 Win10 降级路径。
- **Linux**：仅用于日常研发与 CI 校验（不承诺原生 Wayland 桌面交付）。
- **macOS**：当前不作为活跃桌面目标。

## 与 Windows 内置 `Win+V` 对比

Qollect 面向觉得 Windows 自带剪贴板历史（`Win+V`）不够用、希望在保持轻量跟手的同时拥有高速检索、标签整理与本地转换能力的用户：

| 维度 | Qollect | Windows `Win+V` |
| :--- | :--- | :--- |
| **运行时与占用** | 原生 Rust + GPUI（零 WebView2 / Electron），有界缓存与空闲工作集回收 | 系统内置 |
| **检索与筛选** | SQLite FTS5 全文检索、行内 `#标签` 查询、类型与日期分段（`Alt+1..4`） | 无搜索与筛选 |
| **整理与批处理** | 收藏区、`AND/OR` 标签组合、内联备注（`F2`）、多选与 FIFO/LIFO 粘贴队列 | 仅基础固定项 |
| **预览与快捷动作** | 代码高亮预览、色块、JSON/URL/Base64/时间戳转换、快捷实体胶囊、离线二维码及默认关闭的 OCR/AI/SMTP | 仅基础列表预览 |
| **客观取舍** | 个人开源包暂无商业签名；专注 Windows 10/11 | 零安装成本，系统开箱即用 |

## 核心特性

- **零配置主链路**：按下 `Alt+X` 唤出即可直接键入检索（SQLite FTS5），按 `Enter` 粘贴并自动隐藏回托盘。
- **有界富文本保真**（`CF_HTML` + `RTF`）：粘贴回 Word / WPS / 飞书 / 网页时保留表格与排版样式（`Shift+Enter` 始终粘贴纯净文本），严格限制单条体积且仅在粘贴时按需加载。
- **双形态、双主题与全局缩放**：支持 `Mini (300×390)` 与 `Normal (420×540)` 两种窗口密度、历史流与收藏区双视图、校准过的浅/深双色矿物主题，以及 `90%–135%` 全局 UI 缩放（`Ctrl+= / - / 0`）。
- **高速检索与整理**：行内 `#标签` 补全、类型筛选、`AND/OR` 标签组合、时间分段（`Alt+1..4`）、内联快捷备注（`F2`）、多选以及 FIFO/LIFO 粘贴队列（`Alt+Q`）。
- **智能预览与本地转换**：支持色块预览、URL 解码、Base64 解码、JSON 美化/压缩、时间戳换算、混合文本与图片 OCR 快捷实体胶囊（验证码、邮箱、会议号、内嵌链接）及离线二维码分享。
- **克制的缓存纪律**：入库缩略图封顶 `640px`，原图仅在打开灯箱时按需解码；隐藏回托盘立即清空图片缓存并触发工作集回收。
- **默认关闭的可选增强**（零空闲开销）：
  - **系统原生 WinRT / AI OCR**：默认调用 Windows 内置 `Windows.Media.Ocr` 离线识别（零模型常驻内存），并可选配 AI 视觉模型兜底。
  - **AI 助手与自动打标**：自带 API 凭据，本地敏感信息守卫默认生效。
  - **内网 SMTP 邮件中继**：直连企业/内网 SMTP 服务器发信，无需云端中转（项目保留的核心刚需能力）。
  - **自托管加密分享中继**：位于 [`share-worker/`](share-worker/README.md) 的可选 Cloudflare Worker + KV 模板，用于 >450 字节长文本、图片与文件跨端分享（默认留空关闭，本地 AES-256-GCM 加密，10 分钟自动销毁，支持可选 Bearer Token 鉴权）。
  - **自托管 Collector**：位于 [`collector/`](collector/README.md) 的独立 Go 归档服务，强制 HTTPS 与令牌鉴权。

## 隐私与纯本地架构承诺

- **100% 本地存储**：剪贴板历史、标签、备注与缩略图均保存在本机 SQLite/FTS5 数据库中；无账号体系、无统计埋点、无强制遥测。
- **敏感内容默认避让**：默认尊重密码管理器写入的 Windows 敏感标记（`ExcludeClipboardContentFromMonitorProcessing` / `CanIncludeInClipboardHistory`），避免误录密码。
- **默认零后台外联**：OCR AI 视觉识别、AI 助手、内网 SMTP、加密分享中继与 Go `collector/` 均为默认关闭状态，未手动配置绝不主动发起连接。
- **源码编译不访问个人域名**：社区与自编译版本默认直连 GitHub Releases 检查更新（`github.com/zongqir-apps/qollect/releases/latest`）；`dl.zongqir.com` 镜像仅在官方 CI 发布时通过编译期环境变量 `QOLLECT_UPDATE_MANIFEST_URL` 注入，且支持自动回退到 GitHub Releases。
- **诊断日志仅落本机**：崩溃与启动致命错误写入数据目录下的 `crash.log` 与 `runtime.log`（限制体积并自动脱敏密钥/令牌，绝不自动上传）。

## 下载与安装

前往 [Qollect 官网](https://qollect.zongqir.com) 浏览介绍，或从 [GitHub Releases](https://github.com/zongqir-apps/qollect/releases) 获取最新 Windows x64 构建：

- **免 UAC 安装包**：`Qollect-Setup-<version>-x64.exe`（安装至 `%LOCALAPPDATA%\Qollect-GPUI`）。
- **免安装便携包**：`Qollect-Portable-<version>-x64.zip`（完整解压并保持 `fonts\` 与 `qollect-gpui.exe` 同级；可通过 `QOLLECT_DATA_DIR` 指定便携数据目录；自 `gpui-v1.4.8` 起随版本提供）。
- **官方镜像更新清单**：<https://dl.zongqir.com/releases/latest/gpui-latest.json>
- **Scoop / Winget 打包模板**：见 [`packaging/windows/README.md`](packaging/windows/README.md)。

### 内置更新校验与回退

官方 CI 安装包通过编译期 `QOLLECT_UPDATE_MANIFEST_URL` 优先请求 `dl.zongqir.com`；当镜像不可达时，**自动回退到 GitHub Releases**（通过 `/releases/latest` 重定向与 `SHA256SUMS.txt` 解析，避开 GitHub REST API 匿名限流）。未注入该变量的源码编译版本直接请求 GitHub Releases。全链路强制 HTTPS、重定向域名白名单及安装前流式 SHA-256 校验。

### Windows SmartScreen 与哈希校验

Qollect 是个人独立开源项目，当前 Windows 构建暂未购买商业代码签名证书，首次运行可能触发 Windows SmartScreen“未知发布者”提示。建议运行前对照对应 GitHub Release 中的 `SHA256SUMS.txt` 校验哈希：

```powershell
Get-FileHash -Algorithm SHA256 .\Qollect-Setup-<version>-x64.exe
Get-FileHash -Algorithm SHA256 .\Qollect-Portable-<version>-x64.zip
```

隐私说明与私密漏洞反馈渠道见 [SECURITY.md](SECURITY.md)。

## 快捷键速查

所有快捷键开箱即用；在窗口内按 `?` 或 `F1` 可随时查看速查浮层。

| 快捷键 | 功能 |
| :--- | :--- |
| `Alt+X` | 全局唤出/隐藏窗口（可在设置中修改） |
| `ArrowUp` / `ArrowDown`（`Ctrl+P` / `Ctrl+N` / `Ctrl+K` / `Ctrl+J`） | 上下移动焦点 |
| `Enter` / `Shift+Enter` | 粘贴选中项（或纯文本）并隐藏 |
| `Ctrl+1..9` | 快速粘贴当前可见第 1–9 项 |
| `Ctrl+C` | 仅复制选中项（不隐藏窗口） |
| `/` 或 `Ctrl+F` | 聚焦搜索框（也可直接打字触发搜索） |
| `Tab` | 切换历史流与收藏区 |
| `Alt+1..4` | 跳转今天 / 昨天 / 近 7 天 / 更早 |
| `F2` | 内联编辑备注 |
| `Alt+F` | 切换收藏 |
| `Alt+T` / `Ctrl+T` | 快捷编辑标签 |
| `Alt+Q` | 循环切换粘贴队列模式（关闭 / `FIFO` / `LIFO`） |
| `Ctrl+Shift+M` | 合并粘贴已选条目 |
| `Ctrl+M` / `Alt+D` | 切换 `Mini` / `Normal` 窗口密度 |
| `Ctrl+=` / `Ctrl+-` / `Ctrl+0` | 调整或重置全局 UI 缩放（`90%–135%`） |
| `Ctrl+,` | 打开设置 |
| `?` / `F1` | 开关快捷键速查表 |
| `Esc` | 分层退出（弹窗 -> 筛选/抽屉 -> 多选 -> 隐藏） |

## 架构与开发

项目采用单向四层 Rust Workspace 加独立 Go 服务：

| 模块 | 职责 |
| :--- | :--- |
| `crates/qollect-core` | 领域模型、SQLite/FTS5 仓储、剪贴板监听、OCR/AI/翻译守卫、内网 SMTP 邮件中继、离线二维码与更新器 |
| `crates/qollect-presenter` | 状态机、`AppRuntime`、同步/异步门面、`SettingsPresenter` 与视图模型投影（零 GUI 依赖） |
| `crates/qollect-host` | OS / Win32 隔离层（热键、托盘、单实例、窗口定位/DWM、开机自启与工作集回收） |
| `crates/qollect-gpui` | 原生 GPU 薄 UI 壳（`#![forbid(unsafe_code)]`，禁止直连 `core`/`tokio`/`windows`） |
| `collector/` | 独立 Go 自托管归档服务（[`collector/README.md`](collector/README.md)） |

源码编译、门禁命令与 PR 规范详见 [CONTRIBUTING.md](CONTRIBUTING.md)。

## 开源协议

本项目基于 [ISC License](LICENSE) 开源。
