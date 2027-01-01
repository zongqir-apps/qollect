//! Structured Link Site Card preview stage (0 network I/O):
//! scheme badge + bold host + cleaned browser window title + one-click tracking sanitization
//! + percent-decoded Query parameter table + compact raw URL block.

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::TestSupportExt as _;
use gpui_kit::{AnyElement, ClickEvent, Context, MouseButton, SharedString, div};
use qollect_presenter::{
    PresenterAction, PreviewViewModel, UrlPreviewDetail, link_clean_copy_label,
    link_expand_params_label, preview_card_text,
};

use crate::hud_view::QollectHudView;
use crate::theme::{
    MacHudPalette, RADIUS_MD, RADIUS_SM, RADIUS_XS, TEXT_CONTROL, TEXT_META, TEXT_MICRO, lucide_icon,
    preview_card_col, spx, text_tooltip,
};

const INITIAL_VISIBLE_QUERY_PARAMS: usize = 5;

impl QollectHudView {
    pub(crate) fn render_link_preview_stage(
        &self,
        preview: &PreviewViewModel,
        detail: &UrlPreviewDetail,
        is_compact: bool,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let loc = self.locale();
        let p = preview_card_text(loc);
        let item_id = preview.id.clone();
        let host_copy = detail.host.clone();
        let host_copied = self.preview.is_inline_copied("link-host");
        let clean_copied = self.preview.is_inline_copied("link-clean");
        let raw_copied = self.preview.is_inline_copied("link-raw");
        let raw_for_copy = detail.raw_url.clone();
        let expanded = self.preview.url_params_expanded_id.as_deref() == Some(preview.id.as_str());
        let total_params = detail.params.len();
        let visible_count = if expanded || total_params <= INITIAL_VISIBLE_QUERY_PARAMS {
            total_params
        } else {
            INITIAL_VISIBLE_QUERY_PARAMS
        };
        let hidden_params = total_params.saturating_sub(visible_count);

        let (scheme_bg, scheme_fg) = if detail.is_secure {
            (palette.success_soft_bg(), palette.success_fg())
        } else {
            (palette.warning_soft_bg(), palette.warning_fg())
        };

        let mut stage = v_flex()
            .id("hud-preview-link-stage")
            .test_support()
            .aria_label(SharedString::from(detail.raw_url.clone()))
            .flex_1()
            .w_full()
            .px(spx(if is_compact { 8. } else { 12. }))
            .py(spx(8.))
            .gap(spx(8.))
            .overflow_y_scroll();

        // 1. Site header card
        let mut header_card = preview_card_col(RADIUS_MD, palette)
            .w_full()
            .p(spx(if is_compact { 9. } else { 11. }))
            .gap(spx(5.))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap(spx(6.))
                    .child(
                        div()
                            .flex_shrink_0()
                            .px(spx(6.))
                            .py(spx(1.5))
                            .rounded(spx(RADIUS_XS))
                            .bg(scheme_bg)
                            .text_size(spx(10.0))
                            .font_medium()
                            .text_color(scheme_fg)
                            .child(detail.scheme.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_size(spx(TEXT_CONTROL))
                            .font_medium()
                            .text_color(palette.text_primary)
                            .child(detail.host.clone()),
                    ),
            );

        if let Some(title) = detail.source_title.as_ref() {
            header_card = header_card.child(
                div()
                    .w_full()
                    .text_size(spx(TEXT_META))
                    .line_height(spx(17.))
                    .text_color(palette.text_secondary)
                    .child(title.clone()),
            );
        }

        if !detail.path.is_empty() || detail.fragment.is_some() {
            let path_line = match detail.fragment.as_deref() {
                Some(frag) if !detail.path.is_empty() => format!("{}#{frag}", detail.path),
                Some(frag) => format!("#{frag}"),
                None => detail.path.clone(),
            };
            header_card = header_card.child(
                div()
                    .w_full()
                    .truncate()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(spx(TEXT_MICRO))
                    .text_color(palette.text_tertiary)
                    .child(path_line),
            );
        }

        // Action row inside site card
        let open_id = item_id.clone();
        let mut action_row = h_flex()
            .w_full()
            .pt(spx(3.))
            .flex_wrap()
            .items_center()
            .gap(spx(6.));

        if let Some(cleaned) = detail.cleaned_url.clone() {
            let clean_lbl = if clean_copied {
                p.copied_inline.to_string()
            } else {
                link_clean_copy_label(loc, detail.stripped_tracking_count)
            };
            action_row = action_row.child(
                h_flex()
                    .id("btn-preview-link-clean")
                    .test_support()
                    .h(spx(24.))
                    .px(spx(8.))
                    .gap(spx(4.))
                    .items_center()
                    .rounded(spx(RADIUS_SM))
                    .bg(if clean_copied { palette.success_soft_bg() } else { palette.accent_soft_bg })
                    .border_1()
                    .border_color(if clean_copied { palette.success_fg() } else { palette.accent_focus_border() })
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.88))
                    .tooltip(text_tooltip(p.tip_click_copy_shift_paste))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        this.copy_or_paste_preview_snippet(
                            "link-clean".to_string(),
                            cleaned.clone(),
                            ev.modifiers().shift,
                            window,
                            cx,
                        );
                    }))
                    .child(lucide_icon(
                        if clean_copied { "check" } else { "wand-sparkles" },
                        11.0,
                        if clean_copied { palette.success_fg() } else { palette.accent },
                    ))
                    .child(
                        div()
                            .text_size(spx(TEXT_MICRO))
                            .font_medium()
                            .text_color(if clean_copied { palette.success_fg() } else { palette.accent })
                            .child(clean_lbl),
                    ),
            );
        }

        action_row = action_row
            .child(
                h_flex()
                    .id("btn-preview-link-open")
                    .test_support()
                    .h(spx(24.))
                    .px(spx(8.))
                    .gap(spx(4.))
                    .items_center()
                    .rounded(spx(RADIUS_SM))
                    .bg(palette.chip_bg)
                    .border_1()
                    .border_color(palette.hairline)
                    .cursor_pointer()
                    .hover(|s| s.bg(palette.hover_pill_bg))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.dispatch_intent(
                            PresenterAction::OpenItemTarget { item_id: open_id.clone() },
                            window,
                            cx,
                        );
                    }))
                    .child(lucide_icon("external-link", 11.0, palette.icon_muted))
                    .child(
                        div()
                            .text_size(spx(TEXT_MICRO))
                            .text_color(palette.text_secondary)
                            .child(p.link_open),
                    ),
            )
            .child(
                h_flex()
                    .id("btn-preview-link-host")
                    .test_support()
                    .h(spx(24.))
                    .px(spx(8.))
                    .gap(spx(4.))
                    .items_center()
                    .rounded(spx(RADIUS_SM))
                    .bg(if host_copied { palette.success_soft_bg() } else { palette.chip_bg })
                    .border_1()
                    .border_color(if host_copied { palette.success_fg() } else { palette.hairline })
                    .cursor_pointer()
                    .hover(|s| if host_copied { s } else { s.bg(palette.hover_pill_bg) })
                    .tooltip(text_tooltip(p.tip_click_copy_shift_paste))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        this.copy_or_paste_preview_snippet(
                            "link-host".to_string(),
                            host_copy.clone(),
                            ev.modifiers().shift,
                            window,
                            cx,
                        );
                    }))
                    .child(lucide_icon(
                        if host_copied { "check" } else { "copy" },
                        11.0,
                        if host_copied { palette.success_fg() } else { palette.icon_muted },
                    ))
                    .child(
                        div()
                            .text_size(spx(TEXT_MICRO))
                            .text_color(if host_copied { palette.success_fg() } else { palette.text_secondary })
                            .child(if host_copied { p.copied_inline } else { p.link_copy_host }),
                    ),
            );

        header_card = header_card.child(action_row);
        stage = stage.child(header_card);

        // 2. Decoded Query Parameters section
        if !detail.params.is_empty() {
            let mut params_box = v_flex().w_full().gap(spx(4.)).child(
                h_flex()
                    .w_full()
                    .px(spx(2.))
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(spx(TEXT_MICRO))
                            .font_medium()
                            .text_color(palette.text_tertiary)
                            .child(format!("{} ({total_params})", p.link_params_title)),
                    ),
            );

            for (ix, param) in detail.params.iter().take(visible_count).enumerate() {
                let row_id = SharedString::from(format!("preview-link-param-{ix}"));
                let fk = format!("link-param-{ix}");
                let badge = if param.is_tracking {
                    Some((p.link_tracking_badge.to_string(), true))
                } else if param.was_decoded {
                    Some((p.link_decoded_badge.to_string(), false))
                } else {
                    None
                };
                let tip = if param.was_decoded {
                    Some(format!("{} · Raw: {}", p.tip_click_copy_shift_paste, param.raw_value))
                } else {
                    None
                };
                params_box = params_box.child(self.render_copyable_kv_row(
                    row_id,
                    fk,
                    param.key.clone(),
                    param.decoded_value.clone(),
                    param.decoded_value.clone(),
                    tip,
                    param.is_tracking,
                    badge,
                    palette,
                    cx,
                ));
            }

            if total_params > INITIAL_VISIBLE_QUERY_PARAMS {
                let toggle_id = item_id.clone();
                let toggle_lbl = if hidden_params > 0 {
                    link_expand_params_label(loc, hidden_params)
                } else {
                    p.link_collapse_params.to_string()
                };
                params_box = params_box.child(
                    h_flex()
                        .id("btn-preview-link-toggle-params")
                        .test_support()
                        .w_full()
                        .h(spx(24.))
                        .gap(spx(4.))
                        .items_center()
                        .justify_center()
                        .rounded(spx(RADIUS_SM))
                        .bg(palette.chip_bg)
                        .cursor_pointer()
                        .hover(|s| s.bg(palette.hover_pill_bg))
                        .text_size(spx(TEXT_MICRO))
                        .text_color(palette.text_secondary)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_preview_url_params_expanded(toggle_id.clone(), cx);
                        }))
                        .child(lucide_icon(
                            if hidden_params > 0 { "chevron-down" } else { "chevron-up" },
                            11.0,
                            palette.text_tertiary,
                        ))
                        .child(toggle_lbl),
                );
            }

            stage = stage.child(params_box);
        }

        // 3. Compact raw URL well (click to copy raw URL cleanly)
        stage = stage.child(
            v_flex()
                .id("preview-link-raw-box")
                .test_support()
                .w_full()
                .p(spx(9.))
                .gap(spx(3.))
                .rounded(spx(RADIUS_MD))
                .bg(if raw_copied { palette.success_soft_bg() } else { palette.preview_card_bg() })
                .border_1()
                .border_color(if raw_copied { palette.success_fg() } else { palette.collection_card_border })
                .shadow(palette.collection_card_shadows())
                .cursor_pointer()
                .hover(|s| if raw_copied { s } else { s.bg(palette.preview_card_hover_bg()) })
                .tooltip(text_tooltip(p.tip_click_copy_shift_paste))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    this.copy_or_paste_preview_snippet(
                        "link-raw".to_string(),
                        raw_for_copy.clone(),
                        ev.modifiers().shift,
                        window,
                        cx,
                    );
                }))
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(spx(10.5))
                                .font_medium()
                                .text_color(if raw_copied { palette.success_fg() } else { palette.text_tertiary })
                                .child(if raw_copied { p.copied_inline } else { p.link_raw_label }),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_size(spx(TEXT_MICRO))
                        .line_height(spx(16.))
                        .text_color(palette.text_secondary)
                        .child(detail.raw_url.clone()),
                ),
        );

        stage.into_any_element()
    }
}
