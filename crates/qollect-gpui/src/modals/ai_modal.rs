//! Lightweight native AI Assistant floating modal (`提炼 / 总结 / 润色 / 翻译 / 回复 / 自定义指令`).
//! Zero HTTP logic in UI: delegates cleanly to `ClipboardManager::run_ai_assistant_action`.

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{
    h_flex,
    input::{Input, InputEvent, InputState},
    v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, Entity, MouseButton, Subscription, Window, div, px};

use crate::theme::{MacHudPalette, lucide_icon, rgba_alpha};

pub const AI_PRESETS: &[(&str, &str)] = &[
    ("extract", "提炼本质"),
    ("summarize", "总结要点"),
    ("rewrite", "润色改写"),
    ("translate", "中英互译"),
    ("reply", "生成回复"),
];

pub struct AiModalState {
    pub seq: u64,
    pub item_id: String,
    pub source_text: String,
    pub active_preset: &'static str,
    pub prompt_input: Entity<InputState>,
    pub _sub: Subscription,
    pub is_loading: bool,
    pub output: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiModalEvent {
    Close,
    RunPreset(&'static str),
    RunCustom,
    CopyOutput,
    PasteOutput,
    SaveAsFavorite,
}

impl AiModalState {
    pub fn new<V: 'static>(
        seq: u64,
        item_id: String,
        source_text: String,
        window: &mut Window,
        cx: &mut Context<V>,
        on_enter: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        let prompt_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("输入自定义指令，回车运行（如：改写成更委婉的语气）...")
        });
        let sub = cx.subscribe_in(&prompt_input, window, move |this, _, ev: &InputEvent, w, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                on_enter(this, w, cx);
            }
        });
        Self {
            seq,
            item_id,
            source_text,
            active_preset: "extract",
            prompt_input,
            _sub: sub,
            is_loading: false,
            output: None,
            error: None,
        }
    }
}

pub fn render_ai_modal<V: 'static, F>(
    modal: &AiModalState,
    palette: &MacHudPalette,
    cx: &mut Context<V>,
    on_event: F,
) -> AnyElement
where
    F: Fn(&mut V, AiModalEvent, &mut Window, &mut Context<V>) + Clone + 'static,
{
    let on_bg = on_event.clone();
    let on_x = on_event.clone();
    let on_custom = on_event.clone();
    let on_copy = on_event.clone();
    let on_paste = on_event.clone();
    let on_save = on_event.clone();

    let source_preview: String = modal.source_text.chars().take(80).collect();

    div()
        .id("hud-ai-modal-backdrop")
        .occlude()
        .absolute()
        .inset_0()
        .size_full()
        .bg(rgba_alpha(0x000000, if palette.is_dark { 0.42 } else { 0.20 }))
        .flex()
        .items_center()
        .justify_center()
        .px(px(14.))
        .on_mouse_down(MouseButton::Left, cx.listener(move |v, _, w, cx| {
            cx.stop_propagation();
            on_bg(v, AiModalEvent::Close, w, cx);
        }))
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .child(
            v_flex()
                .id("hud-ai-modal-card")
                .occlude()
                .w_full()
                .max_w(px(410.))
                .max_h(px(480.))
                .p(px(14.))
                .gap(px(10.))
                .rounded(px(12.))
                .bg(palette.drawer_bg)
                .border_1()
                .border_color(palette.input_border)
                .shadow(palette.drawer_shadows())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(7.))
                                .child(lucide_icon("bot", 15.0, palette.accent))
                                .child(div().text_size(px(13.)).font_semibold().text_color(palette.text_primary).child("AI 随手助手")),
                        )
                        .child(
                            div()
                                .id("btn-ai-modal-close")
                                .w(px(24.)).h(px(24.)).rounded(px(99.)).bg(palette.chip_bg)
                                .flex().items_center().justify_center().cursor_pointer()
                                .hover(|s| s.bg(palette.hover_pill_bg))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(move |v, _, w, cx| {
                                    cx.stop_propagation();
                                    on_x(v, AiModalEvent::Close, w, cx);
                                }))
                                .child(lucide_icon("x", 12.5, palette.text_secondary)),
                        ),
                )
                .child(
                    div()
                        .w_full().px(px(9.)).py(px(5.)).rounded(px(7.)).bg(palette.input_bg)
                        .text_size(px(11.)).text_color(palette.text_tertiary).truncate()
                        .child(format!("原文：{source_preview}")),
                )
                .child(
                    h_flex().w_full().flex_wrap().gap(px(5.)).children(AI_PRESETS.iter().enumerate().map(|(ix, &(key, label))| {
                        let active = modal.active_preset == key;
                        let cb = on_event.clone();
                        let hbg = if active { palette.accent_soft_bg } else { palette.hover_pill_bg };
                        div()
                            .id(("btn-ai-preset", ix))
                            .px(px(9.)).py(px(4.)).rounded(px(99.)).cursor_pointer()
                            .bg(if active { palette.accent_soft_bg } else { palette.chip_bg })
                            .text_size(px(11.5)).text_color(if active { palette.accent } else { palette.text_primary })
                            .hover(move |s| s.bg(hbg))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |v, _, w, cx| {
                                cx.stop_propagation();
                                cb(v, AiModalEvent::RunPreset(key), w, cx);
                            }))
                            .child(label)
                    })),
                )
                .child(
                    h_flex().w_full().gap(px(6.)).items_center()
                        .child(
                            div().flex_1().h(px(30.)).px(px(8.)).rounded(px(7.)).bg(palette.input_bg)
                                .border_1().border_color(palette.input_border).flex().items_center()
                                .child(Input::new(&modal.prompt_input).id("ai-custom-prompt").appearance(false).bordered(false).w_full()),
                        )
                        .child(
                            div()
                                .id("btn-ai-run-custom").h(px(30.)).px(px(12.)).rounded(px(7.))
                                .bg(palette.accent).text_color(palette.text_on_accent).text_size(px(11.5)).font_semibold()
                                .flex().items_center().justify_center().cursor_pointer()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(move |v, _, w, cx| {
                                    cx.stop_propagation();
                                    on_custom(v, AiModalEvent::RunCustom, w, cx);
                                }))
                                .child(if modal.is_loading { "生成中" } else { "运行" }),
                        ),
                )
                .child(
                    div()
                        .id("ai-result-canvas")
                        .w_full().min_h(px(130.)).max_h(px(220.)).p(px(10.)).rounded(px(8.))
                        .bg(palette.input_bg).border_1().border_color(palette.hairline)
                        .overflow_y_scroll()
                        .child(if modal.is_loading {
                            h_flex().w_full().py(px(30.)).justify_center().items_center().gap(px(6.))
                                .child(lucide_icon("loader-circle", 15.0, palette.accent))
                                .child(div().text_size(px(12.)).text_color(palette.text_secondary).child("AI 思考中..."))
                                .into_any_element()
                        } else if let Some(ref err) = modal.error {
                            div().text_size(px(11.5)).text_color(palette.danger_fg).child(err.clone()).into_any_element()
                        } else if let Some(ref out) = modal.output {
                            div().text_size(px(12.5)).line_height(px(19.)).text_color(palette.text_primary).child(out.clone()).into_any_element()
                        } else {
                            div().text_size(px(11.5)).text_color(palette.text_tertiary).child("点击上方任一快捷预设，或输入自定义指令立即处理。").into_any_element()
                        }),
                )
                .when(modal.output.is_some(), |col| {
                    col.child(
                        h_flex().w_full().justify_end().gap(px(6.))
                            .child(foot_btn("btn-ai-save-fav", "存为收藏", false, palette, cx, move |v, w, cx| on_save(v, AiModalEvent::SaveAsFavorite, w, cx)))
                            .child(foot_btn("btn-ai-copy", "复制结果", false, palette, cx, move |v, w, cx| on_copy(v, AiModalEvent::CopyOutput, w, cx)))
                            .child(foot_btn("btn-ai-paste", "直接粘贴", true, palette, cx, move |v, w, cx| on_paste(v, AiModalEvent::PasteOutput, w, cx))),
                    )
                }),
        )
        .into_any_element()
}

fn foot_btn<V: 'static, F>(
    id: &'static str,
    label: &'static str,
    primary: bool,
    palette: &MacHudPalette,
    cx: &mut Context<V>,
    on_click: F,
) -> impl IntoElement
where
    F: Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
{
    div()
        .id(id).h(px(26.)).px(px(11.)).rounded(px(99.)).cursor_pointer()
        .bg(if primary { palette.accent } else { palette.chip_bg })
        .text_color(if primary { palette.text_on_accent } else { palette.text_primary })
        .text_size(px(11.5)).font_semibold().flex().items_center().justify_center()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |v, _, w, cx| {
            cx.stop_propagation();
            on_click(v, w, cx);
        }))
        .child(label)
}
