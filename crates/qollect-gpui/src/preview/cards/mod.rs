//! Modular structured preview stage cards (Image 2.0, Link Site Card, Color Stage,
//! Timestamp Stage, and Hero OTP / Meeting ID quick-action strip).

pub(super) mod color;
pub(super) mod image;
pub(super) mod link;
pub(super) mod timestamp;

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::TestSupportExt as _;
use gpui_kit::{AnyElement, ClickEvent, Context, MouseButton, SharedString, Window, div};
use qollect_presenter::{PresenterAction, QuickEntity, QuickEntityKind, preview_card_text};

/// Backdrop surface mode for inspecting transparent PNGs / light icons inside the image stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ImageBackdropMode {
    #[default]
    Auto,
    Checkerboard,
    Dark,
}

impl ImageBackdropMode {
    pub(crate) const fn next(self) -> Self {
        match self {
            Self::Auto => Self::Checkerboard,
            Self::Checkerboard => Self::Dark,
            Self::Dark => Self::Auto,
        }
    }
}

use crate::hud_view::QollectHudView;
use crate::theme::{
    MacHudPalette, RADIUS_MD, RADIUS_SM, RADIUS_XS, TEXT_CONTROL, TEXT_META, TEXT_MICRO, TEXT_TITLE,
    lucide_icon, spx, text_tooltip,
};

pub(super) fn format_byte_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{} KB", (bytes + 512) / 1024)
    } else {
        format!("{bytes} B")
    }
}

/// Split `quick_entities` into an elevated Hero entity (first VerificationCode or MeetingId)
/// and remaining secondary chips (URL / Email / extra entities).
pub(super) fn split_hero_entity(entities: &[QuickEntity]) -> (Option<&QuickEntity>, Vec<&QuickEntity>) {
    let hero_idx = entities
        .iter()
        .position(|e| matches!(e.kind, QuickEntityKind::VerificationCode | QuickEntityKind::MeetingId));
    match hero_idx {
        Some(idx) => {
            let hero = &entities[idx];
            let rest = entities
                .iter()
                .enumerate()
                .filter_map(|(i, e)| (i != idx).then_some(e))
                .collect();
            (Some(hero), rest)
        }
        None => (None, entities.iter().collect()),
    }
}

impl QollectHudView {
    pub(crate) fn cycle_preview_image_backdrop(&mut self, cx: &mut Context<Self>) {
        self.preview.image_backdrop = self.preview.image_backdrop.next();
        cx.notify();
    }

    pub(crate) fn toggle_preview_url_params_expanded(&mut self, item_id: String, cx: &mut Context<Self>) {
        if self.preview.url_params_expanded_id.as_deref() == Some(item_id.as_str()) {
            self.preview.url_params_expanded_id = None;
        } else {
            self.preview.url_params_expanded_id = Some(item_id);
        }
        cx.notify();
    }

    /// Click = copy quietly to clipboard + 1.2s inline emerald `✓` flash (stays in preview, no accidental paste).
    /// Shift+Click = auto-paste directly into the previous foreground app.
    pub(crate) fn copy_or_paste_preview_snippet(
        &mut self,
        feedback_key: String,
        value: String,
        paste_now: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if value.is_empty() {
            return;
        }
        if paste_now {
            self.dispatch_intent(
                PresenterAction::PasteQuickEntity { value, auto_paste: true },
                window,
                cx,
            );
            return;
        }
        self.preview.inline_copied_seq = self.preview.inline_copied_seq.wrapping_add(1);
        let seq = self.preview.inline_copied_seq;
        self.preview.inline_copied_key = Some(feedback_key);
        cx.notify();

        let presenter = Arc::clone(&self.presenter);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { presenter.copy_plain_text_async(value).await })
                .await;
            if let Err(err) = res {
                let _ = this.update_in(cx, |v, w, cx| v.show_err(err, w, cx));
                return;
            }
            cx.background_executor().timer(Duration::from_millis(1200)).await;
            let _ = this.update_in(cx, |v, _, cx| {
                if v.preview.inline_copied_seq == seq {
                    v.preview.inline_copied_key = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Elevated top Hero strip for high-value instant actions (OTP verification code / Meeting ID).
    pub(super) fn render_hero_entity_card(
        &self,
        entity: &QuickEntity,
        is_compact: bool,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = preview_card_text(self.locale());
        let (icon, kind_label) = match entity.kind {
            QuickEntityKind::VerificationCode => ("key-round", p.hero_otp_label),
            QuickEntityKind::MeetingId => ("video", p.hero_meeting_label),
            _ => ("sparkles", ""),
        };
        let copy_key = "hero-entity-copy".to_string();
        let is_copied = self.preview.is_inline_copied(&copy_key);
        let copy_val = entity.value.clone();
        let paste_val = entity.value.clone();
        let copy_key_click = copy_key.clone();

        h_flex()
            .id("hud-preview-hero-entity")
            .test_support()
            .mx(spx(if is_compact { 8. } else { 12. }))
            .mt(spx(8.))
            .mb(spx(2.))
            .px(spx(if is_compact { 9. } else { 11. }))
            .py(spx(if is_compact { 7. } else { 8. }))
            .gap(spx(8.))
            .items_center()
            .justify_between()
            .rounded(spx(RADIUS_MD))
            .bg(if is_copied { palette.success_soft_bg() } else { palette.accent_soft_bg })
            .border_1()
            .border_color(if is_copied { palette.success_fg() } else { palette.accent_focus_border() })
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(spx(8.))
                    .child(
                        div()
                            .flex_shrink_0()
                            .w(spx(24.))
                            .h(spx(24.))
                            .rounded(spx(RADIUS_SM))
                            .bg(palette.drawer_bg)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(lucide_icon(
                                if is_copied { "check" } else { icon },
                                13.0,
                                if is_copied { palette.success_fg() } else { palette.accent },
                            )),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(spx(1.))
                            .child(
                                div()
                                    .text_size(spx(TEXT_MICRO))
                                    .text_color(if is_copied { palette.success_fg() } else { palette.text_tertiary })
                                    .child(if is_copied { p.copied_inline } else { kind_label }),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .text_size(spx(if is_compact { TEXT_CONTROL } else { TEXT_TITLE }))
                                    .font_medium()
                                    .text_color(palette.text_primary)
                                    .child(entity.label.clone()),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(spx(4.))
                    .child(
                        div()
                            .id("btn-preview-hero-copy")
                            .test_support()
                            .h(spx(24.))
                            .px(spx(8.))
                            .rounded(spx(RADIUS_SM))
                            .bg(palette.drawer_bg)
                            .border_1()
                            .border_color(palette.hairline)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_size(spx(TEXT_MICRO))
                            .font_medium()
                            .text_color(if is_copied { palette.success_fg() } else { palette.text_primary })
                            .hover(|s| s.bg(palette.hover_pill_bg))
                            .tooltip(text_tooltip(p.tip_click_copy_shift_paste))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                                cx.stop_propagation();
                                this.copy_or_paste_preview_snippet(
                                    copy_key_click.clone(),
                                    copy_val.clone(),
                                    ev.modifiers().shift,
                                    window,
                                    cx,
                                );
                            }))
                            .child(if is_copied { p.copied_inline } else { p.hero_copy_btn }),
                    )
                    .child(
                        div()
                            .id("btn-preview-hero-paste")
                            .test_support()
                            .h(spx(24.))
                            .px(spx(8.))
                            .rounded(spx(RADIUS_SM))
                            .bg(palette.accent)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_size(spx(TEXT_MICRO))
                            .font_medium()
                            .text_color(palette.text_on_accent)
                            .hover(|s| s.opacity(0.90))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.copy_or_paste_preview_snippet(
                                    "hero-entity-paste".to_string(),
                                    paste_val.clone(),
                                    true,
                                    window,
                                    cx,
                                );
                            }))
                            .child(p.hero_paste_btn),
                    ),
            )
            .into_any_element()
    }

    /// Reusable click-to-copy (Shift+click to paste) key-value row with inline emerald `✓` flash.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_copyable_kv_row(
        &self,
        id: SharedString,
        feedback_key: String,
        label: String,
        value: String,
        copy_value: String,
        tooltip_override: Option<String>,
        dimmed: bool,
        badge: Option<(String, bool)>,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = preview_card_text(self.locale());
        let is_copied = self.preview.is_inline_copied(&feedback_key);
        let tip = tooltip_override.unwrap_or_else(|| p.tip_click_copy_shift_paste.to_string());
        let fk_click = feedback_key.clone();

        h_flex()
            .id(id)
            .test_support()
            .w_full()
            .min_h(spx(28.))
            .px(spx(9.))
            .py(spx(4.))
            .gap(spx(8.))
            .items_center()
            .justify_between()
            .rounded(spx(RADIUS_SM))
            .bg(if is_copied { palette.success_soft_bg() } else { palette.preview_card_bg() })
            .border_1()
            .border_color(if is_copied { palette.success_fg() } else { palette.collection_card_border })
            .shadow(palette.collection_card_shadows())
            .cursor_pointer()
            .hover(|s| if is_copied { s } else { s.bg(palette.preview_card_hover_bg()) })
            .tooltip(text_tooltip(tip))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                cx.stop_propagation();
                this.copy_or_paste_preview_snippet(
                    fk_click.clone(),
                    copy_value.clone(),
                    ev.modifiers().shift,
                    window,
                    cx,
                );
            }))
            .child(
                div()
                    .flex_shrink_0()
                    .max_w(spx(116.))
                    .truncate()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(spx(TEXT_MICRO))
                    .font_medium()
                    .text_color(if dimmed { palette.text_tertiary } else { palette.text_secondary })
                    .child(label),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .justify_end()
                    .gap(spx(5.))
                    .when_some(badge.filter(|_| !is_copied), |row, (badge_lbl, is_warn)| {
                        row.child(
                            div()
                                .flex_shrink_0()
                                .px(spx(4.5))
                                .py(spx(1.))
                                .rounded(spx(RADIUS_XS))
                                .bg(if is_warn { palette.warning_soft_bg() } else { palette.accent_soft_bg })
                                .text_size(spx(10.0))
                                .font_medium()
                                .text_color(if is_warn { palette.warning_fg() } else { palette.accent })
                                .child(badge_lbl),
                        )
                    })
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_size(spx(TEXT_META))
                            .text_color(if is_copied {
                                palette.success_fg()
                            } else if dimmed {
                                palette.text_tertiary
                            } else {
                                palette.text_primary
                            })
                            .child(if is_copied { p.copied_inline.to_string() } else { value }),
                    ),
            )
            .into_any_element()
    }
}
