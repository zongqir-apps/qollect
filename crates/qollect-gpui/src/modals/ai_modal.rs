//! Lightweight native AI Assistant floating modal (`提炼 / 总结 / 润色 / 翻译 / 回复 / 自定义指令`).
//! Zero HTTP logic in UI: delegates cleanly to `ClipboardManager::run_ai_assistant_action`.

use gpui_kit::base::{StyledExt as _, input::TextareaState};
use gpui_kit::component::button::{Button, ButtonRounded, ButtonVariants as _};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    Sizable as _, Size, h_flex,
    input::{Input, InputEvent, InputState, Textarea},
    v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, Context, Entity, MouseButton, Subscription, Window,
    div, ease_out_quint, px,
};

use qollect_presenter::{Locale, hud_text};
use crate::keymap::{HUD_QUICK_NOTE_CONTEXT, HudSaveQuickNote, HudSmartEscape};
use crate::theme::{MacHudPalette, lucide_icon, pill_button};

fn ai_presets(locale: Locale) -> [(&'static str, &'static str); 5] {
    let h = hud_text(locale);
    [
        ("extract", h.ai_preset_extract),
        ("summarize", h.ai_preset_summarize),
        ("rewrite", h.ai_preset_rewrite),
        ("translate", h.ai_preset_translate),
        ("reply", h.ai_preset_reply),
    ]
}

pub struct AiModalState {
    pub seq: u64,
    pub item_id: String,
    pub source_text: String,
    pub active_preset: &'static str,
    pub last_custom_prompt: Option<String>,
    pub prompt_input: Entity<InputState>,
    pub output_textarea: Entity<TextareaState>,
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
    Retry,
    CopyOutput,
    ReplaceOriginal,
    SaveAsFavorite,
}

impl AiModalState {
    pub fn new<V: 'static>(
        seq: u64,
        item_id: String,
        source_text: String,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<V>,
        on_enter: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        let prompt_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(hud_text(locale).ph_ai_prompt)
        });
        let output_textarea = cx.new(|cx| TextareaState::new(window, cx).soft_wrap(true));
        let sub = cx.subscribe_in(&prompt_input, window, move |this, _, ev: &InputEvent, w, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                on_enter(this, w, cx);
            }
        });
        prompt_input.update(cx, |i, cx| i.focus(window, cx));
        Self {
            seq,
            item_id,
            source_text,
            active_preset: "extract",
            last_custom_prompt: None,
            prompt_input,
            output_textarea,
            _sub: sub,
            is_loading: false,
            output: None,
            error: None,
        }
    }

    pub fn set_output(&mut self, text: Option<String>, window: &mut Window, cx: &mut gpui_kit::App) {
        let v = text.clone().unwrap_or_default();
        self.output = text;
        self.output_textarea.update(cx, |ta, cx| ta.set_value(v, window, cx));
    }
}

pub fn render_ai_modal<V: 'static, F>(
    modal: &AiModalState,
    locale: Locale,
    corner_r: f32,
    palette: &MacHudPalette,
    cx: &mut Context<V>,
    on_event: F,
) -> AnyElement
where
    F: Fn(&mut V, AiModalEvent, &mut Window, &mut Context<V>) + Clone + 'static,
{
    let h = hud_text(locale);
    let on_bg = on_event.clone();
    let on_esc = on_event.clone();
    let on_ctrl_enter = on_event.clone();
    let on_x = on_event.clone();
    let on_custom = on_event.clone();
    let on_retry = on_event.clone();
    let on_copy = on_event.clone();
    let on_replace = on_event.clone();
    let on_save = on_event.clone();

    let source_preview: String = modal.source_text.chars().take(80).collect();

    div()
        .id("hud-ai-modal-backdrop")
        .key_context(HUD_QUICK_NOTE_CONTEXT)
        .occlude()
        .absolute()
        .inset_0()
        .size_full()
        .rounded(px(corner_r))
        .bg(palette.modal_scrim())
        .flex()
        .items_center()
        .justify_center()
        .px(px(14.))
        .on_action(cx.listener(move |v, _: &HudSmartEscape, w, cx| {
            cx.stop_propagation();
            on_esc(v, AiModalEvent::Close, w, cx);
        }))
        .on_action(cx.listener(move |v, _: &HudSaveQuickNote, w, cx| {
            cx.stop_propagation();
            on_ctrl_enter(v, AiModalEvent::RunCustom, w, cx);
        }))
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
                .max_h(px(415.))
                .overflow_y_scroll()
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
                                .child(div().text_size(px(13.)).font_medium().text_color(palette.text_primary).child(h.ai_title)),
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
                        .child(qollect_presenter::i18n::hud::ai_source_prefix(locale, &source_preview)),
                )
                .child(
                    h_flex().w_full().flex_wrap().gap(px(5.)).children(ai_presets(locale).into_iter().enumerate().map(|(ix, (key, label))| {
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
                            Button::new("btn-ai-run-custom")
                                .label(if modal.is_loading { h.ai_btn_running } else { h.ai_btn_run })
                                .primary()
                                .xsmall()
                                .loading(modal.is_loading)
                                .rounded(ButtonRounded::Size(px(7.)))
                                .h(px(30.))
                                .px(px(12.))
                                .font_medium()
                                .cursor_pointer()
                                .on_click(cx.listener(move |v, _, w, cx| {
                                    cx.stop_propagation();
                                    on_custom(v, AiModalEvent::RunCustom, w, cx);
                                })),
                        ),
                )
                .child(
                    div()
                        .id("ai-result-canvas")
                        .w_full().h(px(150.)).p(px(8.)).rounded(px(8.))
                        .bg(palette.input_bg).border_1().border_color(palette.hairline)
                        .overflow_hidden()
                        .child(if modal.is_loading {
                            h_flex().w_full().py(px(30.)).justify_center().items_center().gap(px(6.))
                                .child(Spinner::new().with_size(Size::Small).color(palette.accent))
                                .child(div().text_size(px(12.)).text_color(palette.text_secondary).child(h.ai_thinking))
                                .into_any_element()
                        } else if let Some(ref err) = modal.error {
                            v_flex().w_full().gap(px(8.))
                                .child(div().text_size(px(11.5)).text_color(palette.danger_fg).child(err.clone()))
                                .child(h_flex().child(foot_btn("btn-ai-retry", h.ai_btn_retry, false, cx, move |v, w, cx| on_retry(v, AiModalEvent::Retry, w, cx))))
                                .into_any_element()
                        } else if modal.output.is_some() {
                            Textarea::new(&modal.output_textarea).appearance(false).bordered(false).h_full().into_any_element()
                        } else {
                            div().text_size(px(11.5)).text_color(palette.text_tertiary).child(h.ai_empty_hint).into_any_element()
                        }),
                )
                .when(modal.output.is_some(), |col| {
                    col.child(
                        h_flex().w_full().justify_end().gap(px(6.))
                            .child(foot_btn("btn-ai-replace", h.ai_btn_replace, false, cx, move |v, w, cx| on_replace(v, AiModalEvent::ReplaceOriginal, w, cx)))
                            .child(foot_btn("btn-ai-save-fav", h.ai_btn_save_fav, false, cx, move |v, w, cx| on_save(v, AiModalEvent::SaveAsFavorite, w, cx)))
                            .child(foot_btn("btn-ai-copy", h.ai_btn_copy, true, cx, move |v, w, cx| on_copy(v, AiModalEvent::CopyOutput, w, cx))),
                    )
                })
                .with_animation(
                    "hud-ai-card-anim",
                    Animation::new(std::time::Duration::from_millis(crate::theme::ANIM_FAST_MS)).with_easing(ease_out_quint()),
                    |el, d| el.opacity(0.35 + 0.65 * d).mt(px((1.0 - d) * 6.0)),
                ),
        )
        .into_any_element()
}

fn foot_btn<V: 'static, F>(
    id: &'static str,
    label: &'static str,
    primary: bool,
    cx: &mut Context<V>,
    on_click: F,
) -> impl IntoElement
where
    F: Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
{
    pill_button(id, label, primary)
        .h(px(26.))
        .px(px(11.))
        .on_click(cx.listener(move |v, _, w, cx| {
            cx.stop_propagation();
            on_click(v, w, cx);
        }))
}
