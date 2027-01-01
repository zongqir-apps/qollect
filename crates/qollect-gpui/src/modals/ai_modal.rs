//! Lightweight native AI Assistant floating modal (`提炼 / 总结 / 润色 / 翻译 / 回复 / 自定义指令`).
//! Zero HTTP logic in UI: delegates cleanly to `ClipboardManager::run_ai_assistant_action`.

use gpui_kit::base::{StyledExt as _, input::TextareaState};
use gpui_kit::component::button::{Button, ButtonRounded, ButtonVariants as _};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    Sizable as _, Size, h_flex,
    input::{InputEvent, InputState, Textarea},
    v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, Context, Entity, Focusable as _, MouseButton,
    Subscription, Window, div, ease_out_quint, px,
};

use qollect_presenter::{Locale, hud_text};
use crate::keymap::{HudSaveQuickNote, HudSmartEscape};
use crate::modals::{
    field_input_box, modal_backdrop, modal_card, modal_card_max_height, modal_close_btn,
    modal_header,
};
use crate::theme::{MacHudPalette, RADIUS_MD, RADIUS_SM, TEXT_CONTROL, TEXT_META, action_button, current_ui_scale, scale_px, spx};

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
    pub cancel_flag: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pub output: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiModalEvent {
    Close,
    Cancel,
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
            cancel_flag: None,
            output: None,
            error: None,
        }
    }

    pub fn cancel_in_flight(&mut self) {
        if let Some(flag) = self.cancel_flag.take() {
            flag.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        self.is_loading = false;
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
    window: &Window,
    cx: &mut Context<V>,
    on_event: F,
) -> AnyElement
where
    F: Fn(&mut V, AiModalEvent, &mut Window, &mut Context<V>) + Clone + 'static,
{
    let h = hud_text(locale);
    let on_esc = on_event.clone();
    let on_ctrl_enter = on_event.clone();
    let on_x = on_event.clone();
    let on_custom = on_event.clone();
    let on_cancel = on_event.clone();
    let on_retry = on_event.clone();
    let on_copy = on_event.clone();
    let on_replace = on_event.clone();
    let on_save = on_event.clone();

    let source_preview: String = modal.source_text.chars().take(80).collect();

    let close_btn = modal_close_btn("btn-ai-modal-close", None, palette)
        .on_click(cx.listener(move |v, _, w, cx| { cx.stop_propagation(); on_x(v, AiModalEvent::Close, w, cx); }));
    let output_focused = modal.output_textarea.read(cx).focus_handle(cx).is_focused(window);
    let scale = current_ui_scale();
    let canvas_max_h = if (f32::from(window.viewport_size().height) / scale) < 420.0 { 116.0 } else { 170.0 };
    let btn_r = scale_px(RADIUS_MD, scale);

    modal_backdrop("hud-ai-modal-backdrop", corner_r, palette)
        .on_action(cx.listener(move |v, _: &HudSmartEscape, w, cx| { cx.stop_propagation(); on_esc(v, AiModalEvent::Close, w, cx); }))
        .on_action(cx.listener(move |v, _: &HudSaveQuickNote, w, cx| {
            if output_focused {
                return;
            }
            cx.stop_propagation();
            on_ctrl_enter(v, AiModalEvent::RunCustom, w, cx);
        }))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            modal_card("hud-ai-modal-card", 410.0, palette)
                .max_h(px(modal_card_max_height(window)))
                .overflow_y_scroll()
                .child(modal_header("bot", h.ai_title, close_btn, palette))
                .child(
                    div()
                        .w_full().px(spx(9.)).py(spx(5.)).rounded(spx(RADIUS_SM)).bg(palette.surface_inset_bg())
                        .text_size(spx(TEXT_META)).text_color(palette.text_tertiary).truncate()
                        .child(qollect_presenter::i18n::hud::ai_source_prefix(locale, &source_preview)),
                )
                .child(
                    h_flex().w_full().flex_wrap().gap(spx(5.)).children(ai_presets(locale).into_iter().enumerate().map(|(ix, (key, label))| {
                        let active = modal.active_preset == key;
                        let busy = modal.is_loading;
                        let cb = on_event.clone();
                        let hbg = if active { palette.accent_soft_bg } else { palette.hover_pill_bg };
                        div()
                            .id(("btn-ai-preset", ix))
                            .px(spx(9.)).py(spx(4.)).rounded(spx(RADIUS_SM))
                            .when(busy, |d| d.cursor_default().opacity(0.6))
                            .when(!busy, |d| d.cursor_pointer().hover(move |s| s.bg(hbg)))
                            .bg(if active { palette.accent_soft_bg } else { palette.chip_bg })
                            .text_size(spx(TEXT_META)).text_color(if active { palette.accent } else { palette.text_primary })
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |v, _, w, cx| {
                                cx.stop_propagation();
                                if busy {
                                    return;
                                }
                                cb(v, AiModalEvent::RunPreset(key), w, cx);
                            }))
                            .child(label)
                    })),
                )
                .child(
                    h_flex().w_full().gap(spx(6.)).items_center()
                        .child(div().flex_1().min_w_0().child(field_input_box(&modal.prompt_input, "ai-custom-prompt", None, palette)))
                        .child(if modal.is_loading {
                            Button::new("btn-ai-stop")
                                .label(h.ai_btn_stop)
                                .danger()
                                .xsmall()
                                .rounded(ButtonRounded::Size(px(btn_r)))
                                .h(spx(30.))
                                .px(spx(12.))
                                .font_medium()
                                .cursor_pointer()
                                .on_click(cx.listener(move |v, _, w, cx| {
                                    cx.stop_propagation();
                                    on_cancel(v, AiModalEvent::Cancel, w, cx);
                                }))
                                .into_any_element()
                        } else {
                            Button::new("btn-ai-run-custom")
                                .label(h.ai_btn_run)
                                .primary()
                                .xsmall()
                                .rounded(ButtonRounded::Size(px(btn_r)))
                                .h(spx(30.))
                                .px(spx(12.))
                                .font_medium()
                                .cursor_pointer()
                                .on_click(cx.listener(move |v, _, w, cx| {
                                    cx.stop_propagation();
                                    on_custom(v, AiModalEvent::RunCustom, w, cx);
                                }))
                                .into_any_element()
                        }),
                )
                .child(
                    div()
                        .id("ai-result-canvas")
                        .w_full().flex_1().min_h(spx(90.)).max_h(spx(canvas_max_h)).p(spx(8.)).rounded(spx(RADIUS_MD))
                        .bg(palette.surface_inset_bg()).border_1().border_color(palette.hairline)
                        .overflow_hidden()
                        .child(if modal.is_loading && modal.output.as_deref().unwrap_or("").is_empty() {
                            h_flex().w_full().py(spx(30.)).justify_center().items_center().gap(spx(6.))
                                .child(Spinner::new().with_size(Size::Small).color(palette.accent))
                                .child(div().text_size(spx(TEXT_CONTROL)).text_color(palette.text_secondary).child(h.ai_thinking))
                                .into_any_element()
                        } else if let Some(ref err) = modal.error {
                            v_flex().w_full().gap(spx(8.))
                                .child(div().text_size(spx(TEXT_META)).text_color(palette.danger_fg).child(err.clone()))
                                .child(h_flex().child(foot_btn("btn-ai-retry", h.ai_btn_retry, false, cx, move |v, w, cx| on_retry(v, AiModalEvent::Retry, w, cx))))
                                .into_any_element()
                        } else if modal.output.is_some() {
                            Textarea::new(&modal.output_textarea).appearance(false).bordered(false).h_full().into_any_element()
                        } else {
                            div().text_size(spx(TEXT_META)).text_color(palette.text_tertiary).child(h.ai_empty_hint).into_any_element()
                        }),
                )
                .when(modal.output.is_some() && !modal.is_loading, |col| {
                    col.child(
                        h_flex().w_full().justify_end().gap(spx(6.))
                            .child(foot_btn("btn-ai-replace", h.ai_btn_replace, false, cx, move |v, w, cx| on_replace(v, AiModalEvent::ReplaceOriginal, w, cx)))
                            .child(foot_btn("btn-ai-save-fav", h.ai_btn_save_fav, false, cx, move |v, w, cx| on_save(v, AiModalEvent::SaveAsFavorite, w, cx)))
                            .child(foot_btn("btn-ai-copy", h.ai_btn_copy, true, cx, move |v, w, cx| on_copy(v, AiModalEvent::CopyOutput, w, cx))),
                    )
                })
                .with_animation(
                    "hud-ai-card-anim",
                    Animation::new(crate::theme::anim_duration(crate::theme::ANIM_FAST_MS)).with_easing(ease_out_quint()),
                    |el, d| el.opacity(0.35 + 0.65 * d).mt(spx((1.0 - d) * 6.0)),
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
    action_button(id, label, primary)
        .h(spx(26.))
        .px(spx(11.))
        .on_click(cx.listener(move |v, _, w, cx| {
            cx.stop_propagation();
            on_click(v, w, cx);
        }))
}
