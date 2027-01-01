//! Dedicated bidirectional Unix Timestamp <-> Date/Time Stage:
//! front-loads human relative anchor + weekday + 4 click-to-copy rows (automatically putting
//! Unix Seconds / Millis first when the clip is a human date/time string, or Local / UTC first
//! when the clip is a Unix timestamp).

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::TestSupportExt as _;
use gpui_kit::{AnyElement, Context, SharedString, div};
use qollect_presenter::{TimestampPreviewDetail, TimestampSourceKind, preview_card_text};

use crate::hud_view::QollectHudView;
use crate::theme::{
    MacHudPalette, RADIUS_MD, RADIUS_XS, TEXT_CONTROL, TEXT_MICRO, TEXT_TITLE, lucide_icon,
    preview_card_col, spx,
};

impl QollectHudView {
    pub(crate) fn render_timestamp_preview_stage(
        &self,
        detail: &TimestampPreviewDetail,
        is_compact: bool,
        palette: &MacHudPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = preview_card_text(self.locale());
        let unit_badge = match detail.source_kind {
            TimestampSourceKind::UnixSeconds => p.ts_unit_sec,
            TimestampSourceKind::UnixMillis => p.ts_unit_ms,
            TimestampSourceKind::DateTime => p.ts_unit_datetime,
        };

        let hero_card = preview_card_col(RADIUS_MD, palette)
            .w_full()
            .p(spx(if is_compact { 9. } else { 11. }))
            .gap(spx(5.))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(spx(6.))
                    .child(
                        h_flex()
                            .min_w_0()
                            .items_center()
                            .gap(spx(6.))
                            .child(lucide_icon("clock", 13.5, palette.accent))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(spx(if is_compact { TEXT_CONTROL } else { TEXT_TITLE }))
                                    .font_medium()
                                    .text_color(palette.text_primary)
                                    .child(format!("{} · {}", detail.relative_label, detail.weekday_label)),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .px(spx(6.))
                            .py(spx(1.5))
                            .rounded(spx(RADIUS_XS))
                            .bg(palette.accent_soft_bg)
                            .text_size(spx(10.0))
                            .font_medium()
                            .text_color(palette.accent)
                            .child(unit_badge),
                    ),
            )
            .child(
                div()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(spx(TEXT_MICRO))
                    .text_color(palette.text_tertiary)
                    .child(detail.raw_digits.clone()),
            );

        // When the copied text is a human date/time string, put Unix s / ms at the top!
        let rows = if detail.source_kind == TimestampSourceKind::DateTime {
            [
                ("ts-row-sec", p.ts_unix_s, detail.unix_seconds.clone()),
                ("ts-row-ms", p.ts_unix_ms, detail.unix_millis.clone()),
                ("ts-row-utc", p.ts_utc, detail.utc_iso.clone()),
                ("ts-row-local", p.ts_local, detail.local_datetime.clone()),
            ]
        } else {
            [
                ("ts-row-local", p.ts_local, detail.local_datetime.clone()),
                ("ts-row-utc", p.ts_utc, detail.utc_iso.clone()),
                ("ts-row-sec", p.ts_unix_s, detail.unix_seconds.clone()),
                ("ts-row-ms", p.ts_unix_ms, detail.unix_millis.clone()),
            ]
        };

        v_flex()
            .id("hud-preview-timestamp-stage")
            .test_support()
            .aria_label(SharedString::from(detail.local_datetime.clone()))
            .flex_1()
            .w_full()
            .px(spx(if is_compact { 8. } else { 12. }))
            .py(spx(8.))
            .gap(spx(8.))
            .overflow_y_scroll()
            .child(hero_card)
            .child(
                v_flex()
                    .w_full()
                    .gap(spx(5.))
                    .children(rows.into_iter().map(|(id, lbl, val)| {
                        self.render_copyable_kv_row(
                            SharedString::from(id),
                            id.to_string(),
                            lbl.to_string(),
                            val.clone(),
                            val,
                            None,
                            false,
                            None,
                            palette,
                            cx,
                        )
                    })),
            )
            .into_any_element()
    }
}
