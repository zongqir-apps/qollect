//! Pre-hydrated File Metadata & scrollable 4KB Text Snippet Preview renderer (zero disk IO in render).

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, Window, div};
use qollect_presenter::{FileEntryPreview, Locale, file_icon_for_ext, hud_text};

use crate::theme::{MacHudPalette, RADIUS_MD, RADIUS_SM, TEXT_CONTROL, TEXT_META, TEXT_MICRO, lucide_icon, spx, text_tooltip};

#[derive(Debug, Clone)]
pub enum FilePreviewAction {
    Open(String),
    Reveal(String),
    CopyPath(String),
}

fn fmt_file_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

pub fn render_file_preview_stage<V: 'static, F>(
    entries: &[FileEntryPreview],
    locale: Locale,
    palette: &MacHudPalette,
    cx: &mut Context<V>,
    on_action: F,
) -> AnyElement
where
    F: Fn(&mut V, FilePreviewAction, &mut Window, &mut Context<V>) + Clone + 'static,
{
    let h = hud_text(locale);
    let snippet_opt = entries
        .first()
        .filter(|_| entries.len() == 1)
        .and_then(|e| e.text_snippet.clone());

    v_flex()
        .id("hud-preview-file-stage").flex_1().w_full().px(spx(12.)).py(spx(6.)).gap(spx(8.)).overflow_y_scroll()
        .children(entries.iter().enumerate().map(|(ix, entry)| {
            let (p_open, p_rev, p_copy) = (entry.path.clone(), entry.path.clone(), entry.path.clone());
            let (on_o, on_r, on_c) = (on_action.clone(), on_action.clone(), on_action.clone());
            let ext = entry.name.rsplit_once('.').map(|(_, e)| e);
            let icon = file_icon_for_ext(ext, entry.is_dir);
            let meta_line = if !entry.exists {
                h.fp_missing.to_string()
            } else if entry.is_dir {
                qollect_presenter::i18n::hud::folder_meta(locale, &entry.parent_dir)
            } else {
                format!("{} · {}", fmt_file_size(entry.size_bytes), entry.parent_dir)
            };
            h_flex()
                .id(("file-preview-row", ix)).w_full().p(spx(9.)).gap(spx(8.)).items_center().justify_between()
                .rounded(spx(RADIUS_MD)).bg(palette.preview_card_bg()).border_1().border_color(palette.collection_card_border).shadow(palette.collection_card_shadows())
                .child(
                    h_flex().flex_1().min_w_0().items_center().gap(spx(8.))
                        .child(lucide_icon(icon, 15.0, if entry.exists { palette.accent } else { palette.text_tertiary }))
                        .child(
                            v_flex().flex_1().min_w_0().gap(spx(2.))
                                .child(div().text_size(spx(TEXT_CONTROL)).font_medium().text_color(palette.text_primary).truncate().child(entry.name.clone()))
                                .child(div().text_size(spx(TEXT_MICRO)).text_color(if entry.exists { palette.text_tertiary } else { palette.danger_fg }).truncate().child(meta_line)),
                        ),
                )
                .child(
                    h_flex().flex_shrink_0().gap(spx(4.))
                        .when(entry.exists, |row| {
                            row.child(mini_btn(("fp-open", ix), "external-link", h.tip_open_file, palette, cx, move |v, w, cx| on_o(v, FilePreviewAction::Open(p_open.clone()), w, cx)))
                                .child(mini_btn(("fp-rev", ix), "folder-open", h.tip_reveal_folder, palette, cx, move |v, w, cx| on_r(v, FilePreviewAction::Reveal(p_rev.clone()), w, cx)))
                        })
                        .child(mini_btn(("fp-cp", ix), "copy", h.fp_copy_path, palette, cx, move |v, w, cx| on_c(v, FilePreviewAction::CopyPath(p_copy.clone()), w, cx))),
                )
        }))
        .when_some(snippet_opt, |col, text| {
            col.child(
                v_flex().w_full().p(spx(10.)).gap(spx(4.)).rounded(spx(RADIUS_MD)).bg(palette.preview_card_bg()).border_1().border_color(palette.collection_card_border).shadow(palette.collection_card_shadows())
                    .child(div().text_size(spx(TEXT_MICRO)).text_color(palette.accent).child(h.fp_text_preview_hdr))
                    .child(
                        div().id("file-preview-snippet").w_full().max_h(spx(200.)).overflow_y_scroll()
                            .text_size(spx(TEXT_META)).line_height(spx(17.)).text_color(palette.text_primary).child(text),
                    ),
            )
        })
        .into_any_element()
}

fn mini_btn<V: 'static, F>(
    id: (&'static str, usize), icon: &'static str, tip: &'static str, palette: &MacHudPalette, cx: &mut Context<V>, on_click: F,
) -> impl IntoElement
where
    F: Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
{
    div().id(id).w(spx(24.)).h(spx(24.)).rounded(spx(RADIUS_SM)).bg(palette.chip_bg).border_1().border_color(palette.hairline)
        .flex().items_center().justify_center().cursor_pointer().tooltip(text_tooltip(tip)).hover(|s| s.bg(palette.hover_pill_bg))
        .on_click(cx.listener(move |v, _, w, cx| { cx.stop_propagation(); on_click(v, w, cx); }))
        .child(lucide_icon(icon, 11.5, palette.text_secondary))
}
