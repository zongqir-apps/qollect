//! Declarative tab panels for the independent `720×560` GPUI Settings Window.

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{
    h_flex,
    input::{Input, InputState},
    v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, Entity, Window, div, px};
use qollect_core::ai::AIProvider;

use super::SettingsWindowView;
use crate::theme::{MacHudPalette, rgba_alpha};

impl SettingsWindowView {
    pub(super) fn render_general_tab(
        &self,
        p: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        v_flex()
            .w_full()
            .gap(px(12.))
            .child(section_heading("常规与行为", "界面外观、语言、启动方式与核心粘贴交互", p))
            .child(card_shell(
                p,
                v_flex()
                    .w_full()
                    .gap(px(12.))
                    .child(choice_row(
                        "托盘与时间格式语言",
                        "切换系统托盘菜单与相对时间语言（主界面固定中文）",
                        &[("zh-CN", "简体中文"), ("en-US", "English")],
                        if self.general.language.starts_with("en") { "en-US" } else { "zh-CN" },
                        p,
                        cx,
                        |this, val, window, cx| {
                            this.general.language = val.to_string();
                            this.save_general_now("语言偏好已更新", window, cx);
                        },
                    ))
                    .child(hairline(p))
                    .child(choice_row(
                        "主题外观",
                        "浅色 / 深色或跟随 Windows 系统外观",
                        &[("system", "跟随系统"), ("light", "浅色"), ("dark", "深色")],
                        &self.general.theme_mode,
                        p,
                        cx,
                        |this, val, window, cx| {
                            this.general.theme_mode = val.to_string();
                            crate::theme::apply_theme_mode(val, Some(window), cx);
                            this.save_general_now("主题外观已即时切换", window, cx);
                        },
                    ))
                    .child(hairline(p))
                    .child(toggle_row(
                        "st-autostart",
                        "开机自启动",
                        "登录 Windows 时自动静默驻留系统托盘（免 UAC，约 3 MB WS）",
                        self.autostart_actual,
                        p,
                        cx,
                        |this, window, cx| this.toggle_autostart(window, cx),
                    ))
                    .child(hairline(p))
                    .child(toggle_row(
                        "st-autopaste",
                        "双击 / 回车自动粘贴",
                        "选中条目确认后自动回焦上一活动窗口并注入粘贴按键",
                        self.general.auto_paste_on_double_click,
                        p,
                        cx,
                        |this, window, cx| {
                            this.general.auto_paste_on_double_click = !this.general.auto_paste_on_double_click;
                            this.save_general_now("自动粘贴设置已保存", window, cx);
                        },
                    ))
                    .child(hairline(p))
                    .child(toggle_row(
                        "st-startup-fav",
                        "启动时默认打开收藏夹视图",
                        "开启后首次启动直接停留在收藏夹，关闭则默认进入历史时间流",
                        self.general.startup_favorites_view_enabled,
                        p,
                        cx,
                        |this, window, cx| {
                            this.general.startup_favorites_view_enabled = !this.general.startup_favorites_view_enabled;
                            this.save_general_now("默认启动视图已保存", window, cx);
                        },
                    )),
            ))
            .into_any_element()
    }

    pub(super) fn render_capture_tab(
        &self,
        p: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        v_flex()
            .w_full()
            .gap(px(12.))
            .child(section_heading("采集与感知", "剪贴板过滤规则、输入补录与微信/企业微信独立聊天感知", p))
            .child(card_shell(
                p,
                v_flex()
                    .w_full()
                    .gap(px(10.))
                    .child(toggle_row(
                        "st-noise",
                        "过滤无意义微小文本与纯数字",
                        "跳过单双字符或噪声纯数字片段，保持历史流干净",
                        self.general.filter_noise_digits_enabled,
                        p,
                        cx,
                        |this, window, cx| {
                            this.general.filter_noise_digits_enabled = !this.general.filter_noise_digits_enabled;
                            this.save_general_now("过滤规则已保存", window, cx);
                        },
                    ))
                    .child(hairline(p))
                    .child(toggle_row(
                        "st-dedupe",
                        "连续重复项折叠与更新置顶",
                        "重复复制相同内容时不产生冗余条目，直接更新时间置顶（推荐开启）",
                        self.general.collapse_duplicate_items_enabled,
                        p,
                        cx,
                        |this, window, cx| {
                            this.general.collapse_duplicate_items_enabled = !this.general.collapse_duplicate_items_enabled;
                            this.save_general_now("去重折叠设置已保存", window, cx);
                        },
                    ))
                    .child(hairline(p))
                    .child(toggle_row(
                        "st-sensitive",
                        "忽略密码管理器与敏感剪贴板",
                        "自动跳过 1Password / Bitwarden / KeePassXC 等敏感凭据",
                        self.general.ignore_sensitive_clipboard_enabled,
                        p,
                        cx,
                        |this, window, cx| {
                            this.general.ignore_sensitive_clipboard_enabled = !this.general.ignore_sensitive_clipboard_enabled;
                            this.save_general_now("隐私忽略设置已保存", window, cx);
                        },
                    ))
                    .child(hairline(p))
                    .child(toggle_row(
                        "st-input-cap",
                        "补录未进入剪贴板的输入",
                        "通过 Windows UIA 补录直输文本至历史（密码框与 Qollect 自身严格跳过）",
                        self.general.input_capture_enabled,
                        p,
                        cx,
                        |this, window, cx| {
                            this.general.input_capture_enabled = !this.general.input_capture_enabled;
                            this.save_general_now("输入补录状态已更新并实时生效", window, cx);
                        },
                    )),
            ))
            .child(card_shell(
                p,
                v_flex()
                    .w_full()
                    .gap(px(10.))
                    .child(toggle_row(
                        "st-chat-master",
                        "聊天上下文感知（总开关）",
                        "停留聊天窗口停顿 3 秒或切窗时自动抓取对话上下文并同步至 Collector",
                        self.general.chat_context_capture_enabled,
                        p,
                        cx,
                        |this, window, cx| {
                            this.general.chat_context_capture_enabled = !this.general.chat_context_capture_enabled;
                            this.save_general_now("聊天上下文感知已更新", window, cx);
                        },
                    ))
                    .child(hairline(p))
                    .child(toggle_row(
                        "st-chat-wechat",
                        "微信感知（WeChat / Weixin）",
                        "独立控制个人微信桌面端（wechat.exe / weixin.exe）的上下文抓取",
                        self.general.chat_context_wechat_enabled,
                        p,
                        cx,
                        |this, window, cx| {
                            this.general.chat_context_wechat_enabled = !this.general.chat_context_wechat_enabled;
                            this.save_general_now("微信感知开关已实时生效", window, cx);
                        },
                    ))
                    .child(hairline(p))
                    .child(toggle_row(
                        "st-chat-wecom",
                        "企业微信感知（WeCom / WXWork）",
                        "独立控制企业微信桌面端（wxwork.exe / wecom.exe）的上下文抓取",
                        self.general.chat_context_wecom_enabled,
                        p,
                        cx,
                        |this, window, cx| {
                            this.general.chat_context_wecom_enabled = !this.general.chat_context_wecom_enabled;
                            this.save_general_now("企业微信感知开关已实时生效", window, cx);
                        },
                    ))
                    .child(hairline(p))
                    .child(choice_row(
                        "聊天提取方式",
                        "本地 OCR 零 Token 消耗；云端视觉 LLM 识别角色与多轮对话更准确",
                        &[("local_ocr", "本地 OCR"), ("cloud_llm", "云端视觉 LLM")],
                        &self.general.chat_context_capture_mode,
                        p,
                        cx,
                        |this, val, window, cx| {
                            this.general.chat_context_capture_mode = val.to_string();
                            this.save_general_now("聊天提取方式已实时生效", window, cx);
                        },
                    )),
            ))
            .into_any_element()
    }

    pub(super) fn render_shortcuts_tab(
        &self,
        p: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cheatsheet = [
            ("↑ / ↓ 或 Ctrl+J / K", "在历史流中上下移动焦点"),
            ("Enter / Shift+Enter", "自动粘贴 / 纯文本粘贴"),
            ("Tab", "在「历史」与「收藏」之间切换"),
            ("F2 / Alt+T", "快速编辑备注 / 标签"),
            ("Alt+D", "切换常规抽屉视图与 320×450 Mini 视图"),
            ("Esc", "逐层返回（关弹窗 → 清搜索 → 隐藏到托盘）"),
        ];

        v_flex()
            .w_full()
            .gap(px(12.))
            .child(section_heading("快捷键", "修改全局唤出热键后直接 Win32 热重载，无需重启", p))
            .child(card_shell(
                p,
                v_flex()
                    .w_full()
                    .gap(px(10.))
                    .child(toggle_row(
                        "st-hk-en",
                        "启用全局唤出快捷键",
                        "在任意应用中一键秒弹 Qollect 剪贴板面板",
                        self.general.toggle_window_shortcut_enabled,
                        p,
                        cx,
                        |this, window, cx| {
                            this.general.toggle_window_shortcut_enabled = !this.general.toggle_window_shortcut_enabled;
                            this.apply_hotkey(window, cx);
                        },
                    ))
                    .child(hairline(p))
                    .child(
                        h_flex().w_full().items_end().gap(px(6.))
                            .child(div().flex_1().child(labeled_input("全局唤出热键（可点击录制或直接输入）", &self.shortcut_input, "st-hk-input", p)))
                            .child(action_pill("st-hk-rec", if self.recording_shortcut { "等待按键..." } else { "按键录制" }, self.recording_shortcut, p, cx, |t, w, cx| t.toggle_shortcut_recording(w, cx)))
                            .child(action_pill("st-hk-reset", "恢复默认", false, p, cx, |t, w, cx| t.reset_default_hotkey(w, cx)))
                            .child(action_pill("st-hk-apply", "应用", true, p, cx, |t, w, cx| t.apply_hotkey(w, cx))),
                    ),
            ))
            .child(card_shell(
                p,
                v_flex()
                    .w_full()
                    .gap(px(6.))
                    .child(div().text_size(px(12.)).font_semibold().text_color(p.text_primary).child("常用操作快捷键"))
                    .children(cheatsheet.into_iter().map(|(k, desc)| {
                        h_flex().w_full().justify_between().items_center().py(px(3.))
                            .child(div().text_size(px(11.5)).text_color(p.text_secondary).child(desc))
                            .child(div().px(px(7.)).py(px(2.)).rounded(px(5.)).bg(p.chip_bg).text_size(px(11.)).text_color(p.text_primary).child(k))
                    })),
            ))
            .into_any_element()
    }

    pub(super) fn render_integrations_tab(
        &self,
        p: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ai_provider_label = match &self.ai.current_provider {
            AIProvider::SiliconFlow => "硅基流动 (SiliconFlow)",
            AIProvider::Volcano => "火山引擎 (Volcano)",
            AIProvider::Alibaba => "阿里云百炼 (Alibaba)",
            AIProvider::OpenAI => "OpenAI",
            AIProvider::Gemini => "Google Gemini",
            AIProvider::Custom { .. } => "自定义 OpenAI 兼容",
        };

        let is_custom_ai = matches!(self.ai.current_provider, AIProvider::Custom { .. });

        v_flex()
            .w_full()
            .gap(px(12.))
            .child(section_heading("集成与识别", "所有密钥均加密保存，输入栏留空即保持已存密钥不变，点击眼睛可切换显隐", p))
            // 1. Email SMTP
            .child(card_shell(
                p,
                v_flex().w_full().gap(px(8.))
                    .child(toggle_row("st-em-en", "发件邮箱（SMTP 中继）", "支持右键一键将文本/图片/文件发送到指定邮箱", self.email.enabled, p, cx, |t, _, cx| { t.email.enabled = !t.email.enabled; cx.notify(); }))
                    .child(h_flex().w_full().gap(px(8.))
                        .child(div().flex_1().child(labeled_input("SMTP 服务器", &self.email_host, "st-em-host", p)))
                        .child(div().w(px(76.)).child(labeled_input("端口", &self.email_port, "st-em-port", p))))
                    .child(h_flex().w_full().gap(px(8.))
                        .child(div().flex_1().child(labeled_input("发件人邮箱", &self.email_from, "st-em-from", p)))
                        .child(div().flex_1().child(labeled_input("登录账号", &self.email_user, "st-em-user", p))))
                    .child(h_flex().w_full().gap(px(8.))
                        .child(div().flex_1().child(labeled_secret_input("授权码 / 密码", &self.email_pass, "st-em-pass", p)))
                        .child(div().flex_1().child(labeled_input("默认收件人", &self.email_recips, "st-em-recips", p))))
                    .child(h_flex().w_full().justify_between().items_center().pt(px(2.))
                        .child(action_pill("st-em-enc", if self.email.encryption == "starttls" { "加密: STARTTLS" } else if self.email.encryption == "none" { "加密: NONE" } else { "加密: TLS" }, false, p, cx, |t, _, cx| {
                            t.email.encryption = match t.email.encryption.as_str() { "tls" => "starttls", "starttls" => "none", _ => "tls" }.to_string();
                            cx.notify();
                        }))
                        .child(h_flex().gap(px(6.))
                            .child(action_pill("st-em-test", "测试连接", false, p, cx, |t, w, cx| t.save_email(true, w, cx)))
                            .child(action_pill("st-em-save", "保存邮箱配置", true, p, cx, |t, w, cx| t.save_email(false, w, cx))))),
            ))
            // 2. AI Config
            .child(card_shell(
                p,
                v_flex().w_full().gap(px(8.))
                    .child(toggle_row("st-ai-en", "AI 智能打标与命名", "自动为剪贴板内容生成 #AI: 语义标签与标题", self.ai.enabled, p, cx, |t, _, cx| { t.ai.enabled = !t.ai.enabled; cx.notify(); }))
                    .child(h_flex().w_full().justify_between().items_center()
                        .child(div().text_size(px(12.)).text_color(p.text_secondary).child(format!("当前供应商: {ai_provider_label}")))
                        .child(action_pill("st-ai-prov", "切换供应商", false, p, cx, |t, w, cx| t.cycle_ai_provider(w, cx))))
                    .when(is_custom_ai, |col| {
                        col.child(labeled_input("自定义 Base URL (OpenAI 兼容)", &self.ai_custom_url, "st-ai-url", p))
                    })
                    .child(h_flex().w_full().gap(px(8.))
                        .child(div().flex_1().child(labeled_secret_input("API Key", &self.ai_key, "st-ai-key", p)))
                        .child(div().flex_1().child(labeled_input("模型名称", &self.ai_model, "st-ai-model", p))))
                    .child(h_flex().w_full().justify_end().gap(px(6.))
                        .child(action_pill("st-ai-test", "测试连接", false, p, cx, |t, w, cx| t.save_or_test_ai(true, w, cx)))
                        .child(action_pill("st-ai-save", "保存 AI 配置", true, p, cx, |t, w, cx| t.save_or_test_ai(false, w, cx)))),
            ))
            // 3. OCR Config
            .child(card_shell(
                p,
                v_flex().w_full().gap(px(8.))
                    .child(toggle_row("st-ocr-en", "文字识别（OCR）", "为截图与图片自动提取可搜索文本", self.ocr.enabled, p, cx, |t, _, cx| { t.ocr.enabled = !t.ocr.enabled; cx.notify(); }))
                    .child(toggle_row("st-ocr-auto", "新图片自动 OCR", "截屏或复制图片进入历史时自动触发识别", self.ocr.auto_ocr, p, cx, |t, _, cx| { t.ocr.auto_ocr = !t.ocr.auto_ocr; cx.notify(); }))
                    .child(h_flex().w_full().justify_between().items_center()
                        .child(div().text_size(px(12.)).text_color(p.text_secondary).child(format!("当前引擎: {}", self.ocr.current_provider.name())))
                        .child(action_pill("st-ocr-prov", "切换 OCR 引擎", false, p, cx, |t, w, cx| t.cycle_ocr_provider(w, cx))))
                    .child(h_flex().w_full().gap(px(8.))
                        .child(div().flex_1().child(labeled_secret_input("API Key (云端引擎)", &self.ocr_key, "st-ocr-key", p)))
                        .child(div().flex_1().child(labeled_input("模型名 (可选)", &self.ocr_model, "st-ocr-model", p))))
                    .child(h_flex().w_full().justify_end().gap(px(6.))
                        .child(action_pill("st-ocr-test", "测试引擎", false, p, cx, |t, w, cx| t.save_or_test_ocr(true, w, cx)))
                        .child(action_pill("st-ocr-save", "保存 OCR 配置", true, p, cx, |t, w, cx| t.save_or_test_ocr(false, w, cx)))),
            ))
            // 4. Collector Config
            .child(card_shell(
                p,
                v_flex().w_full().gap(px(8.))
                    .child(toggle_row("st-col-en", "自托管分析收集（Collector）", "将剪贴板与聊天上下文同步上报至你的自托管分析服务", self.collector.enabled, p, cx, |t, _, cx| { t.collector.enabled = !t.collector.enabled; cx.notify(); }))
                    .child(labeled_input("上报端点 URL", &self.collector_endpoint, "st-col-url", p))
                    .child(labeled_secret_input("认证 Token", &self.collector_token, "st-col-tok", p))
                    .child(h_flex().w_full().justify_end().gap(px(6.))
                        .child(action_pill("st-col-test", "测试连接", false, p, cx, |t, w, cx| t.save_or_test_collector(true, w, cx)))
                        .child(action_pill("st-col-sync", "立即同步", false, p, cx, |t, w, cx| t.sync_collector_now(w, cx)))
                        .child(action_pill("st-col-save", "保存配置", true, p, cx, |t, w, cx| t.save_or_test_collector(false, w, cx)))),
            ))
            // 5. Share Config
            .child(card_shell(
                p,
                v_flex().w_full().gap(px(8.))
                    .child(div().text_size(px(13.)).font_semibold().text_color(p.text_primary).child("分享中继（Share Relay）"))
                    .child(labeled_input("中继服务 URL (留空使用默认 https://qollect-share.zongqir.com)", &self.share_relay_url, "st-sh-url", p))
                    .child(toggle_row("st-sh-nonascii", "强制上传非 ASCII 长文本", "避免中文二维码过密难以扫码", self.share.force_upload_non_ascii_text, p, cx, |t, _, cx| { t.share.force_upload_non_ascii_text = !t.share.force_upload_non_ascii_text; cx.notify(); }))
                    .child(h_flex().w_full().justify_end().gap(px(6.))
                        .child(action_pill("st-sh-test", "测试 /healthz", false, p, cx, |t, w, cx| t.save_or_test_share(true, w, cx)))
                        .child(action_pill("st-sh-save", "保存分享配置", true, p, cx, |t, w, cx| t.save_or_test_share(false, w, cx)))),
            ))
            .into_any_element()
    }

    pub(super) fn render_data_tab(
        &self,
        p: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mb = self.storage_bytes as f64 / (1024.0 * 1024.0);
        let dir_str = self.handles.manager.data_dir().to_string_lossy().to_string();

        v_flex()
            .w_full()
            .gap(px(12.))
            .child(section_heading("数据与维护", "本地 SQLite 资产状态、自动清理策略与一键压缩", p))
            .child(card_shell(
                p,
                v_flex().w_full().gap(px(10.))
                    .child(
                        h_flex().w_full().gap(px(12.))
                            .child(stat_tile("活跃记录数", format!("{} 条", self.storage_count), p))
                            .child(stat_tile("数据库占用", format!("{mb:.1} MB"), p)),
                    )
                    .child(
                        h_flex().w_full().justify_between().items_center().gap(px(8.))
                            .child(div().flex_1().min_w_0().truncate().text_size(px(11.)).text_color(p.text_tertiary).child(format!("目录: {dir_str}")))
                            .child(action_pill("st-open-dir", "打开数据目录", false, p, cx, |t, w, cx| t.open_data_folder(w, cx))),
                    )
                    .child(hairline(p))
                    .child(
                        h_flex().w_full().justify_between().items_center()
                            .child(v_flex().gap(px(2.))
                                .child(div().text_size(px(12.5)).text_color(p.text_primary).child("压缩整理数据库"))
                                .child(div().text_size(px(11.)).text_color(p.text_tertiary).child("执行 WAL Checkpoint + VACUUM，回收已删除条目空间")))
                            .child(action_pill("st-compact-db", "立即压缩", true, p, cx, |t, w, cx| t.compact_db(w, cx))),
                    )
                    .child(hairline(p))
                    .child(
                        h_flex().w_full().justify_between().items_center().gap(px(8.))
                            .child(v_flex().gap(px(2.))
                                .child(div().text_size(px(12.5)).text_color(p.text_primary).child("备份与迁移（JSON）"))
                                .child(div().text_size(px(11.)).text_color(p.text_tertiary).child("导出至数据目录/backups，或从最新备份去重导入")))
                            .child(
                                h_flex().gap(px(6.))
                                    .child(action_pill("st-export-json", "导出备份", false, p, cx, |t, w, cx| t.export_backup_json(w, cx)))
                                    .child(action_pill("st-import-json", "导入最新备份", false, p, cx, |t, w, cx| t.import_latest_backup_json(w, cx))),
                            ),
                    )
                    .child(hairline(p))
                    .child(
                        h_flex().w_full().justify_between().items_center().gap(px(8.))
                            .child(v_flex().gap(px(2.))
                                .child(div().text_size(px(12.5)).text_color(p.danger_fg).child("清空全部数据"))
                                .child(div().text_size(px(11.)).text_color(p.text_tertiary).child("永久清除本地全部剪贴板历史、收藏与图片缓存（需二次确认）")))
                            .child(
                                div().id("st-clear-all").h(px(28.)).px(px(12.)).rounded(px(99.))
                                    .bg(if self.clear_all_armed { p.danger_fg } else { p.danger_hover_bg })
                                    .text_color(if self.clear_all_armed { p.text_on_accent } else { p.danger_fg })
                                    .text_size(px(11.5)).font_semibold().flex().items_center().justify_center().cursor_pointer()
                                    .on_click(cx.listener(|t, _, w, cx| t.arm_or_confirm_clear_all_data(w, cx)))
                                    .child(if self.clear_all_armed { "再点一次确认清空" } else { "清空全部数据" }),
                            ),
                    ),
            ))
            .child(card_shell(
                p,
                v_flex().w_full().gap(px(10.))
                    .child(toggle_row("st-clean-en", "自动清理超期历史", "收藏项永久受保护，不会被自动清理删除", self.general.auto_cleanup_enabled, p, cx, |t, w, cx| {
                        t.general.auto_cleanup_enabled = !t.general.auto_cleanup_enabled;
                        let msg = if t.general.auto_cleanup_enabled {
                            "已开启自动清理超期历史"
                        } else {
                            "已关闭自动清理超期历史"
                        };
                        t.save_general_now(msg, w, cx);
                    }))
                    .child(h_flex().w_full().gap(px(8.))
                        .child(div().flex_1().child(labeled_input("最大保留条数", &self.cleanup_max_items_input, "st-clean-max", p)))
                        .child(div().flex_1().child(labeled_input("最长保留天数", &self.cleanup_max_days_input, "st-clean-days", p))))
                    .child(h_flex().w_full().justify_end().child(action_pill("st-clean-save", "保存清理策略", true, p, cx, |t, w, cx| t.save_cleanup_policy(w, cx)))),
            ))
            .into_any_element()
    }
}

// --- Shared lightweight UI primitives for Settings tabs ---

fn section_heading(title: &'static str, subtitle: &'static str, p: &MacHudPalette) -> impl IntoElement {
    v_flex().w_full().gap(px(2.))
        .child(div().text_size(px(15.)).font_semibold().text_color(p.text_primary).child(title))
        .child(div().text_size(px(11.5)).text_color(p.text_tertiary).child(subtitle))
}

fn card_shell(p: &MacHudPalette, content: impl IntoElement) -> impl IntoElement {
    div().w_full().p(px(14.)).rounded(px(10.)).bg(p.drawer_bg).border_1().border_color(p.hairline)
        .shadow(p.collection_card_shadows()).child(content)
}

fn hairline(p: &MacHudPalette) -> impl IntoElement {
    div().w_full().h(px(1.)).bg(p.hairline)
}

fn stat_tile(label: &'static str, value: String, p: &MacHudPalette) -> impl IntoElement {
    v_flex().flex_1().p(px(10.)).rounded(px(8.)).bg(p.input_bg).gap(px(2.))
        .child(div().text_size(px(11.)).text_color(p.text_tertiary).child(label))
        .child(div().text_size(px(15.)).font_semibold().text_color(p.text_primary).child(value))
}

fn labeled_input(label: &'static str, state: &Entity<InputState>, id: &'static str, p: &MacHudPalette) -> impl IntoElement {
    v_flex().w_full().gap(px(4.))
        .child(div().text_size(px(11.5)).text_color(p.text_secondary).child(label))
        .child(
            div().w_full().h(px(30.)).px(px(8.)).rounded(px(7.)).bg(p.input_bg).border_1().border_color(p.input_border).flex().items_center()
                .child(Input::new(state).id(id).appearance(false).bordered(false).w_full()),
        )
}

fn labeled_secret_input(label: &'static str, state: &Entity<InputState>, id: &'static str, p: &MacHudPalette) -> impl IntoElement {
    v_flex().w_full().gap(px(4.))
        .child(div().text_size(px(11.5)).text_color(p.text_secondary).child(label))
        .child(
            div().w_full().h(px(30.)).px(px(8.)).rounded(px(7.)).bg(p.input_bg).border_1().border_color(p.input_border).flex().items_center()
                .child(Input::new(state).id(id).mask_toggle().appearance(false).bordered(false).w_full()),
        )
}

fn toggle_row<F>(
    id: &'static str,
    title: &'static str,
    desc: &'static str,
    checked: bool,
    p: &MacHudPalette,
    cx: &mut Context<SettingsWindowView>,
    on_toggle: F,
) -> impl IntoElement
where
    F: Fn(&mut SettingsWindowView, &mut Window, &mut Context<SettingsWindowView>) + 'static,
{
    h_flex().w_full().items_center().justify_between().gap(px(12.))
        .child(
            v_flex().flex_1().min_w_0().gap(px(2.))
                .child(div().text_size(px(12.5)).text_color(p.text_primary).child(title))
                .child(div().text_size(px(11.)).text_color(p.text_tertiary).child(desc)),
        )
        .child(
            div()
                .id(id).w(px(38.)).h(px(22.)).p(px(2.)).rounded(px(99.)).cursor_pointer().flex().items_center()
                .bg(if checked { p.accent } else { rgba_alpha(0x8E8E93, 0.35) })
                .when(checked, |el| el.justify_end())
                .on_click(cx.listener(move |this, _, window, cx| on_toggle(this, window, cx)))
                .child(div().w(px(18.)).h(px(18.)).rounded(px(99.)).bg(rgba_alpha(0xFFFFFF, 1.0))),
        )
}

fn choice_row<F>(
    title: &'static str,
    desc: &'static str,
    options: &[(&'static str, &'static str)],
    current: &str,
    p: &MacHudPalette,
    cx: &mut Context<SettingsWindowView>,
    on_pick: F,
) -> impl IntoElement
where
    F: Fn(&mut SettingsWindowView, &'static str, &mut Window, &mut Context<SettingsWindowView>) + Clone + 'static,
{
    h_flex().w_full().items_center().justify_between().gap(px(12.))
        .child(
            v_flex().flex_1().min_w_0().gap(px(2.))
                .child(div().text_size(px(12.5)).text_color(p.text_primary).child(title))
                .child(div().text_size(px(11.)).text_color(p.text_tertiary).child(desc)),
        )
        .child(
            h_flex().gap(px(4.)).flex_shrink_0().children(options.iter().enumerate().map(|(ix, &(val, label))| {
                let active = current == val;
                let cb = on_pick.clone();
                let hover_bg = if active { p.accent_soft_bg } else { p.hover_pill_bg };
                div()
                    .id(gpui_kit::SharedString::from(format!("st-choice-{title}-{ix}"))).px(px(9.)).py(px(4.)).rounded(px(6.)).cursor_pointer()
                    .text_size(px(11.5))
                    .bg(if active { p.accent_soft_bg } else { p.chip_bg })
                    .text_color(if active { p.accent } else { p.text_secondary })
                    .hover(move |s| s.bg(hover_bg))
                    .on_click(cx.listener(move |this, _, window, cx| cb(this, val, window, cx)))
                    .child(label)
            })),
        )
}

fn action_pill<F>(
    id: &'static str,
    label: &'static str,
    primary: bool,
    p: &MacHudPalette,
    cx: &mut Context<SettingsWindowView>,
    on_click: F,
) -> impl IntoElement
where
    F: Fn(&mut SettingsWindowView, &mut Window, &mut Context<SettingsWindowView>) + 'static,
{
    let hover_bg = if primary { p.accent } else { p.hover_pill_bg };
    div()
        .id(id).h(px(28.)).px(px(12.)).rounded(px(99.)).cursor_pointer()
        .bg(if primary { p.accent } else { p.chip_bg })
        .text_color(if primary { p.text_on_accent } else { p.text_primary })
        .text_size(px(11.5)).font_semibold().flex().items_center().justify_center().flex_shrink_0()
        .hover(move |s| s.bg(hover_bg))
        .on_click(cx.listener(move |this, _, window, cx| on_click(this, window, cx)))
        .child(label)
}
