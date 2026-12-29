[English](README.md) | 简体中文

# Qollect

基于 **Rust + GPUI**（零 WebView2 / Electron）的原生 **Windows 10/11** 桌面剪贴板管理器，配套可选的独立 Go 自托管归档服务（`collector/`）。

> **热键瞬开 -> 毫秒检索 -> 粘贴即走 -> 零打扰低占用。**

## 界面预览

| 浅色 · Normal (`480×560`) | 深色 · Normal (`480×560`) | 浅色 · Mini (`320×450`) |
| :---: | :---: | :---: |
| <img src="docs/screenshots/hud-light-normal.png" alt="Qollect 浅色 Normal 视图与 JSON 语法高亮" width="270" /> | <img src="docs/screenshots/hud-dark-normal.png" alt="Qollect 深色 Normal 视图与 JSON 语法高亮" width="270" /> | <img src="docs/screenshots/hud-light-mini.png" alt="Qollect 浅色 Mini 紧凑视图" width="180" /> |

## 平台聚焦

Qollect 有意将 **Windows 10/11 作为唯一的一等桌面交付平台**，不强行铺开跨平台包袱：

- **Windows 10/11**：原生 GPU 渲染、全局热键、系统托盘、多 DPI 窗口钳位、OS 字体文件映射，并为 Win11 DWM 特性提供清晰的 Win10 降级路径。
- **Linux**：仅用于日常研发与 CI 校验（不承诺原生 Wayland 桌面交付）。
- **macOS**：当前不作为活跃桌面目标。

## 竞品定位对比

与其在跨平台清单或插件生态上硬卷，Qollect 瞄准的是“**超轻量老牌 Win32 工具**”与“**高颜值但偏重的 WebView/Electron 新工具**”之间的空位：

| 工具 | 运行时与内存取向 | 界面与主题 | 检索与快捷动作 | 平台范围 | 客观取舍 |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **Qollect** | 原生 Rust + GPUI（零 WebView2 / Electron），有界缓存与工作集回收 | 浅/深双色矿物调色盘，`Mini` 与 `Normal` 双形态 | SQLite FTS5、`#标签`、粘贴队列、转换、快捷实体、离线二维码，以及默认关闭的 OCR/AI/SMTP | 专注 Windows 10/11 | GPUI 渲染栈较新；个人开源包暂无商业签名 |
| **Windows `Win+V`** | 系统内置 | 极简系统浮层 | 基础文本/图片/固定历史 | Windows 10/11 | 零安装成本，但缺少检索、标签与转换 |
| **Ditto** | 原生 Win32 C++ | 传统工具界面 | 成熟检索、局域网同步与脚本 | Windows | 多年验证极稳，但视觉与交互年代感强 |
| **EcoPaste** | Tauri（Windows 下依赖 WebView2） | 现代跨平台界面 | 历史、收藏、OCR、分组 | Windows / macOS / Linux | 平台覆盖广，但带 WebView2 运行时开销 |
| **CopyQ** | Qt C++ | 功能型桌面界面 | 强脚本、多标签页、自定义命令 | Windows / macOS / Linux | 可扩展性极强，但配置与心智较重 |

## 核心特性

- **零配置主链路**：按下 `Alt+X` 唤出即可直接键入检索（SQLite FTS5），按 `Enter` 粘贴并自动隐藏回托盘。
- **双形态与双主题**：支持 `Mini (320×450)` 与 `Normal (480×560)` 两种窗口密度、历史流与收藏区双视图，以及校准过的浅/深双色矿物主题。
- **高速检索与整理**：行内 `#标签` 补全、类型筛选、`AND/OR` 标签组合、时间分段（`Alt+1..4`）、内联快捷备注（`F2`）、多选以及 FIFO/LIFO 粘贴队列（`Alt+Q`）。
- **智能预览与本地转换**：支持色块预览、URL 解码、Base64 解码、JSON 美化/压缩、时间戳换算、混合文本与图片 OCR 快捷实体胶囊（验证码、邮箱、会议号、内嵌链接）及离线二维码分享。
- **克制的缓存纪律**：入库缩略图封顶 `640px`，原图仅在打开灯箱时按需解码；隐藏回托盘立即清空图片缓存并触发工作集回收。
- **默认关闭的可选增强**（零空闲开销）：
  - **本地 / AI OCR**：按需或自动识别截图文字。
  - **AI 助手与自动打标**：自带 API 凭据，本地敏感信息守卫默认生效。
  - **内网 SMTP 邮件中继**：直连企业/内网 SMTP 服务器发信，无需云端中转（项目保留的核心刚需能力）。
  - **自托管加密分享中继**：位于 [`share-worker/`](share-worker/README.md) 的可选 Cloudflare Worker + KV 模板，用于 >450 字节长文本、图片与文件跨端分享（默认留空关闭，本地 AES-256-GCM 加密，10 分钟自动销毁，支持可选 Bearer Token 鉴权）。
  - **自托管 Collector**：位于 [`collector/`](collector/README.md) 的独立 Go 归档服务，强制 HTTPS 与令牌鉴权。

## 隐私与纯本地架构承诺

- **100% 本地存储**：剪贴板历史、标签、备注与缩略图均保存在本机 SQLite/FTS5 数据库中；无账号体系、无统计埋点、无强制遥测。
- **敏感内容默认避让**：默认尊重密码管理器写入的 Windows 敏感标记（`ExcludeClipboardContentFromMonitorProcessing` / `CanIncludeInClipboardHistory`），避免误录密码。
- **默认零后台外联**：OCR AI 视觉识别、AI 助手、内网 SMTP、加密分享中继与 Go `collector/` 均为默认关闭状态，未手动配置绝不主动发起连接。
- **源码编译不访问个人域名**：社区与自编译版本默认直连 GitHub Releases 检查更新（`github.com/zongqir-apps/qollector/releases/latest`）；`dl.zongqir.com` 镜像仅在官方 CI 发布时通过编译期环境变量 `QOLLECT_UPDATE_MANIFEST_URL` 注入，且支持自动回退到 GitHub Releases。
- **诊断日志仅落本机**：崩溃与启动致命错误写入数据目录下的 `crash.log` 与 `runtime.log`（限制体积并自动脱敏密钥/令牌，绝不自动上传）。

## 下载与安装

从 [GitHub Releases](https://github.com/zongqir-apps/qollector/releases) 获取最新 Windows x64 构建：

- **免 UAC 安装包**：`Qollect-Setup-<version>-x64.exe`（安装至 `%LOCALAPPDATA%\Qollect-GPUI`）。
- **免安装便携包**：`Qollect-Portable-<version>-x64.zip`（完整解压并保持 `fonts\` 与 `qollect-gpui.exe` 同级；可通过 `QOLLECT_DATA_DIR` 指定便携数据目录；`gpui-v1.4.7` 之后的下一个发布标签开始随包提供）。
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
