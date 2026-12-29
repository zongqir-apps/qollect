//! Declarative tab panels for the independent `720×560` GPUI Settings Window.

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::button::{Button, ButtonRounded, ButtonVariants as _};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::separator::Separator;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    Sizable as _, Size, h_flex,
    input::{Input, InputState},
    v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, Entity, Window, div, px};

use super::SettingsWindowView;
use crate::theme::{MacHudPalette, pill_button};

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
            .child(section_heading("采集与感知", "剪贴板过滤规则与敏感隐私保护", p))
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
            ("中键卡片 / 托盘", "纯文本粘贴 / 暂停或恢复记录"),
            ("Tab", "在「历史」与「收藏」之间切换"),
            ("F2 / Alt+T", "快速编辑备注 / 标签"),
            ("Alt+D / Ctrl+M", "快捷切换 320×450 ↔ 480×560 尺寸"),
            ("? / F1", "打开主面板快捷键速查浮层"),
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
                            .child(action_pill("st-hk-rec", if self.recording_shortcut { "等待按键..." } else { "按键录制" }, self.recording_shortcut, cx, |t, w, cx| t.toggle_shortcut_recording(w, cx)))
                            .child(action_pill("st-hk-reset", "恢复默认", false, cx, |t, w, cx| t.reset_default_hotkey(w, cx)))
                            .child(action_pill("st-hk-apply", "应用", true, cx, |t, w, cx| t.apply_hotkey(w, cx))),
                    ),
            ))
            .child(card_shell(
                p,
                v_flex()
                    .w_full()
                    .gap(px(6.))
                    .child(div().text_size(px(12.)).font_medium().text_color(p.text_primary).child("常用操作快捷键"))
                    .children(cheatsheet.into_iter().map(|(k, desc)| {
                        h_flex().w_full().justify_between().items_center().py(px(3.))
                            .child(div().text_size(px(11.5)).text_color(p.text_secondary).child(desc))
                            .child(
                                Kbd::label(k)
                                    .px(px(7.))
                                    .py(px(2.))
                                    .rounded(px(5.))
                                    .bg(p.chip_bg)
                                    .text_size(px(11.))
                                    .text_color(p.text_primary),
                            )
                    })),
            ))
            .into_any_element()
    }

    pub(super) fn render_integrations_tab(
        &self,
        p: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ai_provider_label = self.ai.provider.label();
        let is_custom_ai = self.ai.provider.is_custom();

        v_flex()
            .w_full()
            .gap(px(12.))
            .child(section_heading("集成与识别", "Windows 下凭据通过系统 DPAPI 加密保存，留空即保持已存密钥不变", p))
            // 1. AI Config
            .child(card_shell(
                p,
                v_flex().w_full().gap(px(8.))
                    .child(toggle_row("st-ai-en", "AI 智能打标与命名", "自动为剪贴板内容生成 #AI: 语义标签与标题", self.ai.enabled, p, cx, |t, _, cx| { t.ai.enabled = !t.ai.enabled; cx.notify(); }))
                    .child(h_flex().w_full().justify_between().items_center()
                        .child(div().text_size(px(12.)).text_color(p.text_secondary).child(format!("当前供应商: {ai_provider_label}")))
                        .child(action_pill("st-ai-prov", "切换供应商", false, cx, |t, w, cx| t.cycle_ai_provider(w, cx))))
                    .when(is_custom_ai, |col| {
                        col.child(labeled_input("自定义 Base URL (OpenAI 兼容)", &self.ai_custom_url, "st-ai-url", p))
                    })
                    .child(h_flex().w_full().gap(px(8.))
                        .child(div().flex_1().child(labeled_secret_input("API Key", &self.ai_key, "st-ai-key", p)))
                        .child(div().flex_1().child(labeled_input("模型名称", &self.ai_model, "st-ai-model", p))))
                    .child(h_flex().w_full().justify_end().gap(px(6.))
                        .child(action_pill("st-ai-test", "测试连接", false, cx, |t, w, cx| t.save_or_test_ai(true, w, cx)))
                        .child(action_pill("st-ai-save", "保存 AI 配置", true, cx, |t, w, cx| t.save_or_test_ai(false, w, cx)))),
            ))
            // 2. Native Offline OCR Config
            .child(card_shell(
                p,
                v_flex().w_full().gap(px(8.))
                    .child(toggle_row("st-ocr-en", "本地系统文字识别（OCR）", "调用 OS 原生离线引擎（Windows.Media.Ocr / macOS Vision）", self.ocr.enabled, p, cx, |t, _, cx| { t.ocr.enabled = !t.ocr.enabled; cx.notify(); }))
                    .child(toggle_row("st-ocr-auto", "新图片自动 OCR", "截屏或复制图片进入历史时自动提取可搜索文本", self.ocr.auto_ocr, p, cx, |t, _, cx| { t.ocr.auto_ocr = !t.ocr.auto_ocr; cx.notify(); }))
                    .child(h_flex().w_full().justify_end().gap(px(6.))
                        .child(action_pill("st-ocr-test", "测试引擎", false, cx, |t, w, cx| t.save_or_test_ocr(true, w, cx)))
                        .child(action_pill("st-ocr-save", "保存 OCR 配置", true, cx, |t, w, cx| t.save_or_test_ocr(false, w, cx)))),
            ))
            // 3. Collector Config
            .child(card_shell(
                p,
                v_flex().w_full().gap(px(8.))
                    .child(toggle_row("st-col-en", "自托管分析收集（Collector）", "将剪贴板记录同步上报至你的自托管分析服务", self.collector.enabled, p, cx, |t, _, cx| { t.collector.enabled = !t.collector.enabled; cx.notify(); }))
                    .child(labeled_input("上报端点 URL", &self.collector_endpoint, "st-col-url", p))
                    .child(labeled_secret_input("认证 Token", &self.collector_token, "st-col-tok", p))
                    .child(h_flex().w_full().justify_end().gap(px(6.))
                        .child(action_pill("st-col-test", "测试连接", false, cx, |t, w, cx| t.save_or_test_collector(true, w, cx)))
                        .child(action_pill("st-col-sync", "立即同步", false, cx, |t, w, cx| t.sync_collector_now(w, cx)))
                        .child(action_pill("st-col-save", "保存配置", true, cx, |t, w, cx| t.save_or_test_collector(false, w, cx)))),
            ))
            .into_any_element()
    }

    pub(super) fn render_data_tab(
        &self,
        p: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mb = self.storage.db_bytes as f64 / (1024.0 * 1024.0);
        let dir_str = self.storage.data_dir_display.as_str();

        v_flex()
            .w_full()
            .gap(px(12.))
            .child(section_heading("数据与维护", "本地 SQLite 资产状态、自动清理策略与一键压缩", p))
            .child(card_shell(
                p,
                v_flex().w_full().gap(px(10.))
                    .child(
                        h_flex().w_full().gap(px(12.))
                            .child(stat_tile("活跃记录数", format!("{} 条", self.storage.active_count), p))
                            .child(stat_tile("数据库占用", format!("{mb:.1} MB"), p)),
                    )
                    .child(
                        h_flex().w_full().justify_between().items_center().gap(px(8.))
                            .child(div().flex_1().min_w_0().truncate().text_size(px(11.)).text_color(p.text_tertiary).child(format!("目录: {dir_str}")))
                            .child(action_pill("st-open-dir", "打开数据目录", false, cx, |t, w, cx| t.open_data_folder(w, cx))),
                    )
                    .child(hairline(p))
                    .child(
                        h_flex().w_full().justify_between().items_center().gap(px(8.))
                            .child(v_flex().gap(px(2.))
                                .child(div().text_size(px(12.5)).text_color(p.text_primary).child("JSON 备份与恢复"))
                                .child(div().text_size(px(11.)).text_color(p.text_tertiary).child("仅包含文本/链接/代码、标签、备注与收藏（不含大图片）")))
                            .child(
                                h_flex().gap(px(6.)).flex_shrink_0()
                                    .child(action_pill("st-export-json", "导出 JSON", false, cx, |t, w, cx| t.export_json_backup(w, cx)))
                                    .child(action_pill("st-import-json", "导入 JSON", false, cx, |t, w, cx| t.import_json_backup(w, cx))),
                            ),
                    )
                    .child(hairline(p))
                    .child(
                        h_flex().w_full().justify_between().items_center()
                            .child(v_flex().gap(px(2.))
                                .child(div().text_size(px(12.5)).text_color(p.text_primary).child("压缩整理数据库"))
                                .child(div().text_size(px(11.)).text_color(p.text_tertiary).child("执行 WAL Checkpoint + VACUUM，回收已删除条目空间")))
                            .child(action_pill("st-compact-db", "立即压缩", true, cx, |t, w, cx| t.compact_db(w, cx))),
                    )
                    .child(hairline(p))
                    .child(
                        h_flex().w_full().justify_between().items_center().gap(px(8.))
                            .child(v_flex().gap(px(2.))
                                .child(div().text_size(px(12.5)).text_color(p.danger_fg).child("清空全部数据"))
                                .child(div().text_size(px(11.)).text_color(p.text_tertiary).child("永久清除本地全部剪贴板历史、收藏与图片缓存（需二次确认）")))
                            .child({
                                let btn = Button::new("st-clear-all")
                                    .label(if self.clear_all_armed { "再点一次确认清空" } else { "清空全部数据" })
                                    .xsmall()
                                    .rounded(ButtonRounded::Size(px(99.)))
                                    .h(px(28.))
                                    .px(px(12.))
                                    .font_medium()
                                    .cursor_pointer()
                                    .danger();
                                let btn = if self.clear_all_armed { btn } else { btn.outline() };
                                btn.on_click(cx.listener(|t, _, w, cx| t.arm_or_confirm_clear_all_data(w, cx)))
                            }),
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
                    .child(h_flex().w_full().justify_end().child(action_pill("st-clean-save", "保存清理策略", true, cx, |t, w, cx| t.save_cleanup_policy(w, cx)))),
            ))
            .into_any_element()
    }

    pub(super) fn render_about_tab(
        &self,
        p: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cur = env!("QOLLECT_APP_VERSION");
        let avail = self.handles.available_update();
        let prog = self.update_progress;
        let pct = prog.and_then(|(d, tot)| tot.filter(|&t| t > 0).map(|t| ((d as f64 / t as f64) * 100.0).clamp(0.0, 100.0)));
        v_flex()
            .w_full()
            .gap(px(12.))
            .child(section_heading("关于与更新", "版本信息、R2 静默检查与 SHA-256 校验原地升级", p))
            .child(card_shell(
                p,
                v_flex().w_full().gap(px(10.))
                    .child(h_flex().w_full().justify_between().items_center()
                        .child(v_flex().gap(px(2.))
                            .child(div().text_size(px(13.5)).font_medium().text_color(p.text_primary).child(format!("Qollect Native GPUI v{cur}")))
                            .child(div().text_size(px(11.)).text_color(p.text_tertiary).child("零 WebView2 纯 Rust 原生剪贴板引擎 · 托盘休眠约 2 MB")))
                        .child(
                            pill_button(
                                "st-upd-check",
                                if self.update_checking { "检查中..." } else { "检查更新" },
                                avail.is_none(),
                            )
                            .loading(self.update_checking)
                            .on_click(cx.listener(|t, _, w, cx| t.check_for_updates_now(w, cx))),
                        ))
                    .when_some(self.update_status.clone(), |c, s| c.child(div().text_size(px(11.5)).text_color(p.accent).child(s)))
                    .when_some(self.update_error.clone(), |c, e| c.child(div().text_size(px(11.5)).text_color(p.danger_fg).child(e)))
                    .when_some(avail, |c, m| {
                        c.child(hairline(p))
                            .child(div().text_size(px(12.5)).font_medium().text_color(p.text_primary).child(format!("新版本可用：v{}", m.version)))
                            .when(!m.notes.trim().is_empty(), |col| col.child(div().text_size(px(11.5)).text_color(p.text_secondary).child(m.notes.clone())))
                            .when_some(prog, |col, (d, tot)| {
                                let mb = d as f64 / (1024.0 * 1024.0);
                                let info = match (tot, pct) {
                                    (Some(t), Some(pc)) => format!("{mb:.1} / {:.1} MB ({pc:.0}%)", t as f64 / (1024.0 * 1024.0)),
                                    _ => format!("{mb:.1} MB"),
                                };
                                col.child(v_flex().w_full().gap(px(4.))
                                    .child(
                                        Progress::new("st-upd-progress")
                                            .with_size(Size::Small)
                                            .color(p.accent)
                                            .loading(pct.is_none())
                                            .value(pct.unwrap_or(0.0) as f32)
                                            .accessibility_label("更新下载进度"),
                                    )
                                    .child(div().text_size(px(11.)).text_color(p.text_tertiary).child(info)))
                            })
                            .child(h_flex().w_full().justify_end().child(
                                pill_button(
                                    "st-upd-install",
                                    if self.update_downloading { "下载并校验中..." } else { "一键下载并安装" },
                                    true,
                                )
                                .loading(self.update_downloading)
                                .on_click(cx.listener(|t, _, w, cx| t.download_and_install_update(w, cx))),
                            ))
                    }),
            ))
            .into_any_element()
    }
}

// --- Shared lightweight UI primitives for Settings tabs ---

fn section_heading(title: &'static str, subtitle: &'static str, p: &MacHudPalette) -> impl IntoElement {
    v_flex().w_full().gap(px(2.))
        .child(div().text_size(px(15.)).font_medium().text_color(p.text_primary).child(title))
        .child(div().text_size(px(11.5)).text_color(p.text_tertiary).child(subtitle))
}

fn card_shell(p: &MacHudPalette, content: impl IntoElement) -> impl IntoElement {
    div().w_full().p(px(14.)).rounded(px(10.)).bg(p.drawer_bg).border_1().border_color(p.hairline)
        .shadow(p.collection_card_shadows()).child(content)
}

fn hairline(p: &MacHudPalette) -> impl IntoElement {
    Separator::horizontal().w_full().h(px(1.)).color(p.hairline)
}

fn stat_tile(label: &'static str, value: String, p: &MacHudPalette) -> impl IntoElement {
    v_flex().flex_1().p(px(10.)).rounded(px(8.)).bg(p.input_bg).gap(px(2.))
        .child(div().text_size(px(11.)).text_color(p.text_tertiary).child(label))
        .child(div().text_size(px(15.)).font_medium().text_color(p.text_primary).child(value))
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
            Switch::new(id)
                .checked(checked)
                .color(p.accent)
                .accessibility_label(title)
                .cursor_pointer()
                .on_change(cx.listener(move |this, _next: &bool, window, cx| {
                    on_toggle(this, window, cx);
                })),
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
    cx: &mut Context<SettingsWindowView>,
    on_click: F,
) -> impl IntoElement
where
    F: Fn(&mut SettingsWindowView, &mut Window, &mut Context<SettingsWindowView>) + 'static,
{
    pill_button(id, label, primary)
        .on_click(cx.listener(move |this, _, window, cx| on_click(this, window, cx)))
}
