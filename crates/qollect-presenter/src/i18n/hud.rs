//! Bilingual UI copy for HUD chrome, stream rows, preview drawer, and modals.
//! English strings are kept concise so `Mini (320x450)` never clips or wraps buttons vertically.

use super::Locale;
use crate::model::{PasteQueueMode, SurfaceMode};

#[derive(Debug, Clone, Copy)]
pub struct HudText {
    // Top bar & chrome
    pub tip_expand_normal: &'static str,
    pub tip_shrink_mini: &'static str,
    pub tip_quick_note: &'static str,
    pub tip_settings: &'static str,
    pub tip_unpin: &'static str,
    pub tip_pin: &'static str,
    pub tip_hide_tray: &'static str,
    pub tip_back_history: &'static str,
    pub tip_open_collection: &'static str,
    pub tip_filter_tag: &'static str,
    pub tip_filter_type: &'static str,
    pub btn_clear: &'static str,
    pub tray_pin_hint: &'static str,
    pub ph_search_history: &'static str,
    pub ph_search_collection: &'static str,
    pub ph_tag_filter_search: &'static str,
    pub btn_undo: &'static str,
    pub preview_binary_empty: &'static str,
    // Filter strip
    pub filter_all: &'static str,
    pub filter_text: &'static str,
    pub filter_image: &'static str,
    pub filter_link: &'static str,
    pub filter_file: &'static str,
    pub filter_code: &'static str,
    // Empty states
    pub empty_err_title: &'static str,
    pub empty_err_hint: &'static str,
    pub empty_filter_title: &'static str,
    pub empty_filter_hint: &'static str,
    pub empty_coll_title: &'static str,
    pub empty_coll_hint: &'static str,
    pub empty_hist_title: &'static str,
    pub empty_hist_hint: &'static str,
    pub btn_clear_filters: &'static str,
    // Card & stream
    pub placeholder_image: &'static str,
    pub placeholder_blank_record: &'static str,
    pub tip_quick_paste: &'static str,
    pub tip_open_link: &'static str,
    pub tip_open_file: &'static str,
    pub tip_reveal_folder: &'static str,
    pub tip_card_color: &'static str,
    pub tip_unfavorite: &'static str,
    pub tip_add_favorite: &'static str,
    pub tip_restore_favorite: &'static str,
    // HUD actions & toasts
    pub ph_inline_note: &'static str,
    pub ph_quick_note_text: &'static str,
    pub toast_share_text_copied: &'static str,
    pub toast_delete_confirm: &'static str,
    pub toast_ai_file_unsupported: &'static str,
    pub toast_ai_no_text: &'static str,
    pub toast_ai_copied: &'static str,
    pub toast_ai_replaced: &'static str,
    pub toast_ai_saved_fav: &'static str,
    pub toast_ai_tags_busy: &'static str,
    pub toast_ai_tags_running: &'static str,
    pub toast_ocr_busy: &'static str,
    pub toast_ocr_running: &'static str,
    // Preview & toolbar & overlays
    pub body_loading_image: &'static str,
    pub body_image_missing: &'static str,
    pub body_ocr_recognizing: &'static str,
    pub tip_ocr_busy: &'static str,
    pub tip_ocr_extract: &'static str,
    pub tip_copy_ocr: &'static str,
    pub toast_ocr_copied: &'static str,
    pub toast_file_path_copied: &'static str,
    pub btn_expand: &'static str,
    pub tip_preview_back: &'static str,
    pub tip_preview_lightbox: &'static str,
    pub tip_preview_copy: &'static str,
    pub tip_preview_unfav: &'static str,
    pub tip_preview_fav: &'static str,
    pub tip_preview_del_confirm: &'static str,
    pub tip_preview_del: &'static str,
    pub tip_preview_tag: &'static str,
    pub tip_preview_edit_note: &'static str,
    pub label_source_webpage: &'static str,
    pub btn_back_original: &'static str,
    pub tip_copy_swatch: &'static str,
    pub aria_note: &'static str,
    pub tip_save_note: &'static str,
    pub tip_cancel_esc: &'static str,
    pub overlay_loading_img: &'static str,
    pub title_edit_raw: &'static str,
    pub title_quick_note_fav: &'static str,
    pub tip_switch_note_color: &'static str,
    pub tip_close_esc: &'static str,
    pub quick_note_hint: &'static str,
    pub btn_save: &'static str,
    pub title_shortcut_help: &'static str,
    pub tip_ai_assistant: &'static str,
    pub tip_ai_tags_busy: &'static str,
    pub tip_ai_tags_gen: &'static str,
    pub tip_edit_raw: &'static str,
    pub tip_share_qr: &'static str,
    pub tip_send_email: &'static str,
    pub tip_save_img_downloads: &'static str,
    pub tip_open_link_browser: &'static str,
    pub tip_more_actions: &'static str,
    pub menu_ai_tags: &'static str,
    pub menu_save_img: &'static str,
    pub menu_reveal_short: &'static str,
    // Modals: AI
    pub ai_preset_extract: &'static str,
    pub ai_preset_summarize: &'static str,
    pub ai_preset_rewrite: &'static str,
    pub ai_preset_translate: &'static str,
    pub ai_preset_reply: &'static str,
    pub ph_ai_prompt: &'static str,
    pub ai_title: &'static str,
    pub ai_btn_running: &'static str,
    pub ai_btn_run: &'static str,
    pub ai_thinking: &'static str,
    pub ai_btn_retry: &'static str,
    pub ai_empty_hint: &'static str,
    pub ai_btn_replace: &'static str,
    pub ai_btn_save_fav: &'static str,
    pub ai_btn_copy: &'static str,
    // Modals: Context menu
    pub ctx_ms_merge: &'static str,
    pub ctx_ms_queue: &'static str,
    pub ctx_ms_tags: &'static str,
    pub ctx_ms_clear: &'static str,
    pub ctx_ms_del_confirm: &'static str,
    pub ctx_ms_del: &'static str,
    pub ctx_confirm_badge: &'static str,
    pub ctx_copy: &'static str,
    pub ctx_exit_multi: &'static str,
    pub ctx_enter_multi: &'static str,
    pub ctx_quick_paste: &'static str,
    pub ctx_tags: &'static str,
    pub ctx_edit_note: &'static str,
    pub ctx_edit_raw: &'static str,
    pub ctx_share_qr: &'static str,
    pub ctx_reveal_folder: &'static str,
    pub ctx_del_confirm: &'static str,
    pub ctx_del: &'static str,
    // Modals: File preview, lightbox, multi-select, share, tag
    pub fp_missing: &'static str,
    pub fp_copy_path: &'static str,
    pub fp_text_preview_hdr: &'static str,
    pub lb_save_copy: &'static str,
    pub lb_reveal: &'static str,
    pub ms_queue_off: &'static str,
    pub ms_queue_fifo: &'static str,
    pub ms_queue_lifo: &'static str,
    pub ms_merge_paste: &'static str,
    pub ms_merge_note: &'static str,
    pub ms_batch_fav: &'static str,
    pub ms_batch_tag: &'static str,
    pub ms_batch_del_confirm: &'static str,
    pub ms_batch_del: &'static str,
    pub ms_clear_sel: &'static str,
    pub share_generating: &'static str,
    pub share_offline_hint: &'static str,
    pub share_copy_text: &'static str,
    pub share_title: &'static str,
    pub ph_tag_batch: &'static str,
    pub ph_tag_single: &'static str,
    pub tag_title_single: &'static str,
}

pub static HUD_ZH: HudText = HudText {
    tip_expand_normal: "放大至 480×560 (Ctrl+M)",
    tip_shrink_mini: "缩小至 320×450 (Ctrl+M)",
    tip_quick_note: "快捷记录笔记",
    tip_settings: "设置 (Ctrl+,)",
    tip_unpin: "取消置顶（失焦自动隐藏）",
    tip_pin: "置顶固定窗口",
    tip_hide_tray: "隐藏到托盘 (Esc)",
    tip_back_history: "返回历史流 (Tab)",
    tip_open_collection: "查看收藏夹 (Tab)",
    tip_filter_tag: "按标签筛选",
    tip_filter_type: "按内容类型筛选",
    btn_clear: "清空",
    tray_pin_hint: "想鼠标一点就开？点右下角 ^ 把 Qollect 图标拖到任务栏即可（或随时按当前热键）",
    ph_search_history: "搜索内容、#标签、备注...",
    ph_search_collection: "搜索收藏内容、#标签...",
    ph_tag_filter_search: "筛标签...",
    btn_undo: "撤销",
    preview_binary_empty: "[二进制图片 / 无文本内容]",
    filter_all: "全部类型",
    filter_text: "文本",
    filter_image: "图片",
    filter_link: "链接",
    filter_file: "文件",
    filter_code: "代码",
    empty_err_title: "加载记录失败",
    empty_err_hint: "请稍后重试或检查数据库状态",
    empty_filter_title: "无匹配记录",
    empty_filter_hint: "尝试缩短关键词、清除筛选或按 Esc 重置",
    empty_coll_title: "收藏夹暂无条目",
    empty_coll_hint: "点击卡片星标或按 Alt+F 即可收藏",
    empty_hist_title: "暂无剪贴板记录",
    empty_hist_hint: "复制任意文本、图片或链接后将自动收录",
    btn_clear_filters: "清除全部筛选",
    placeholder_image: "[图片]",
    placeholder_blank_record: "（空白记录）",
    tip_quick_paste: "快速粘贴",
    tip_open_link: "打开链接",
    tip_open_file: "打开文件",
    tip_reveal_folder: "在文件夹中显示",
    tip_card_color: "设置卡片颜色",
    tip_unfavorite: "取消收藏",
    tip_add_favorite: "加入收藏",
    tip_restore_favorite: "恢复收藏",
    ph_inline_note: "输入备注，回车保存 (留空清除)...",
    ph_quick_note_text: "输入文本内容...",
    toast_share_text_copied: "已复制分享文本",
    toast_delete_confirm: "再按一次 Del / 再点一次删除以确认",
    toast_ai_file_unsupported: "文件条目不支持 AI 文本处理",
    toast_ai_no_text: "当前条目没有可供 AI 处理的文本",
    toast_ai_copied: "已复制 AI 生成结果",
    toast_ai_replaced: "已用 AI 结果替换原文",
    toast_ai_saved_fav: "已保存 AI 结果到收藏夹",
    toast_ai_tags_busy: "该条目的 AI 标签正在生成中，请勿重复点击",
    toast_ai_tags_running: "正在用 AI 生成标签与标题...",
    toast_ocr_busy: "图片文字识别进行中，请稍候...",
    toast_ocr_running: "正在识别图片文字...",
    body_loading_image: "正在加载预览图...",
    body_image_missing: "预览图文件不存在或已被清理",
    body_ocr_recognizing: "正在识别文字...",
    tip_ocr_busy: "正在 OCR 识别...",
    tip_ocr_extract: "OCR 提取图片文字",
    tip_copy_ocr: "复制 OCR 文字",
    toast_ocr_copied: "已复制 OCR 文本",
    toast_file_path_copied: "已复制文件路径",
    btn_expand: "展开",
    tip_preview_back: "收起预览 (Esc)",
    tip_preview_lightbox: "全屏查看大图",
    tip_preview_copy: "复制（不关窗）",
    tip_preview_unfav: "取消收藏 (Alt+F)",
    tip_preview_fav: "加入收藏 (Alt+F)",
    tip_preview_del_confirm: "再点一次确认删除",
    tip_preview_del: "删除此条记录",
    tip_preview_tag: "管理标签 (T)",
    tip_preview_edit_note: "点击编辑备注 (F2)",
    label_source_webpage: "来源网页",
    btn_back_original: "切回原文",
    tip_copy_swatch: "点击复制色值",
    aria_note: "备注",
    tip_save_note: "保存备注 (Enter / Ctrl+Enter)",
    tip_cancel_esc: "取消 (Esc)",
    overlay_loading_img: "加载图片...",
    title_edit_raw: "编辑原文",
    title_quick_note_fav: "新建收藏",
    tip_switch_note_color: "标记卡片底色",
    tip_close_esc: "关闭返回 (Esc)",
    quick_note_hint: "Ctrl+Enter 保存 · Enter 换行 · Esc 返回",
    btn_save: "保存",
    title_shortcut_help: "快捷键速查",
    tip_ai_assistant: "AI 随手助手（总结/润色/翻译）",
    tip_ai_tags_busy: "AI 标签生成中...",
    tip_ai_tags_gen: "AI 自动生成标签与标题",
    tip_edit_raw: "编辑原文",
    tip_share_qr: "离线二维码分享",
    tip_send_email: "发到邮箱",
    tip_save_img_downloads: "另存原图到下载目录",
    tip_open_link_browser: "在浏览器打开链接",
    tip_more_actions: "更多操作",
    menu_ai_tags: "AI 生成标签",
    menu_save_img: "另存原图",
    menu_reveal_short: "所在文件夹",
    ai_preset_extract: "提炼本质",
    ai_preset_summarize: "总结要点",
    ai_preset_rewrite: "润色改写",
    ai_preset_translate: "中英互译",
    ai_preset_reply: "生成回复",
    ph_ai_prompt: "输入自定义指令，回车运行（如：改写成更委婉的语气）...",
    ai_title: "AI 随手助手",
    ai_btn_running: "生成中",
    ai_btn_run: "运行",
    ai_thinking: "AI 思考中...",
    ai_btn_retry: "重试",
    ai_empty_hint: "点击上方任一快捷预设，或输入自定义指令立即处理。",
    ai_btn_replace: "替换原文",
    ai_btn_save_fav: "存为收藏",
    ai_btn_copy: "复制结果",
    ctx_ms_merge: "合并复制（不关窗）",
    ctx_ms_queue: "切换粘贴队列 (FIFO/LIFO)",
    ctx_ms_tags: "批量追加标签",
    ctx_ms_clear: "取消全部选择",
    ctx_ms_del_confirm: "再点一次确认批量删除",
    ctx_ms_del: "批量删除所选项",
    ctx_confirm_badge: "确认",
    ctx_copy: "复制",
    ctx_exit_multi: "退出多选模式",
    ctx_enter_multi: "进入多选模式",
    ctx_quick_paste: "复制并尝试快速粘贴",
    ctx_tags: "标签",
    ctx_edit_note: "编辑备注",
    ctx_edit_raw: "编辑原文",
    ctx_share_qr: "二维码分享",
    ctx_reveal_folder: "打开所在文件夹",
    ctx_del_confirm: "再点一次确认删除",
    ctx_del: "删除",
    fp_missing: "文件不存在或已移动",
    fp_copy_path: "复制路径",
    fp_text_preview_hdr: "文本速览（前 4KB）",
    lb_save_copy: "另存到下载",
    lb_reveal: "所在文件夹",
    ms_queue_off: "开启粘贴队列 (Alt+Q)",
    ms_queue_fifo: "粘贴队列：先进先出 (Alt+Q 切换)",
    ms_queue_lifo: "粘贴队列：后进先出 (Alt+Q 切换)",
    ms_merge_paste: "合并复制所选内容 (Ctrl+C)",
    ms_merge_note: "合并存为一条收藏笔记",
    ms_batch_fav: "批量收藏",
    ms_batch_tag: "批量追加标签 (T)",
    ms_batch_del_confirm: "再点确认批量删除",
    ms_batch_del: "批量删除 (Del)",
    ms_clear_sel: "取消多选 (Esc)",
    share_generating: "正在生成离线二维码...",
    share_offline_hint: "纯本地离线生成，内容不经过任何服务器",
    share_copy_text: "复制文本",
    share_title: "离线二维码分享",
    ph_tag_batch: "输入要追加的标签（保留原有标签）...",
    ph_tag_single: "输入或点选标签，Enter 添加...",
    tag_title_single: "标签",
};

pub static HUD_EN: HudText = HudText {
    tip_expand_normal: "Expand to 480×560 (Ctrl+M)",
    tip_shrink_mini: "Shrink to 320×450 (Ctrl+M)",
    tip_quick_note: "Quick Note",
    tip_settings: "Settings (Ctrl+,)",
    tip_unpin: "Unpin (auto-hide on blur)",
    tip_pin: "Pin Window",
    tip_hide_tray: "Hide to Tray (Esc)",
    tip_back_history: "Back to History (Tab)",
    tip_open_collection: "Favorites (Tab)",
    tip_filter_tag: "Filter by Tag",
    tip_filter_type: "Filter by Type",
    btn_clear: "Clear",
    tray_pin_hint: "Tip: drag Qollect from the ^ tray overflow to your taskbar for one-click access",
    ph_search_history: "Search text, #tag, note...",
    ph_search_collection: "Search favorites, #tag...",
    ph_tag_filter_search: "Filter tags...",
    btn_undo: "Undo",
    preview_binary_empty: "[Binary image / No text]",
    filter_all: "All Types",
    filter_text: "Text",
    filter_image: "Image",
    filter_link: "Link",
    filter_file: "File",
    filter_code: "Code",
    empty_err_title: "Failed to load",
    empty_err_hint: "Retry later or check database status",
    empty_filter_title: "No matches",
    empty_filter_hint: "Try shorter terms, clear filters, or Esc",
    empty_coll_title: "No favorites yet",
    empty_coll_hint: "Click a star or press Alt+F to save",
    empty_hist_title: "Clipboard is empty",
    empty_hist_hint: "Copy text, images, or links to start",
    btn_clear_filters: "Clear Filters",
    placeholder_image: "[Image]",
    placeholder_blank_record: "(Empty item)",
    tip_quick_paste: "Quick Paste",
    tip_open_link: "Open Link",
    tip_open_file: "Open File",
    tip_reveal_folder: "Show in Folder",
    tip_card_color: "Card Color",
    tip_unfavorite: "Unfavorite",
    tip_add_favorite: "Favorite",
    tip_restore_favorite: "Restore Favorite",
    ph_inline_note: "Note (Enter saves, blank clears)...",
    ph_quick_note_text: "Type note text...",
    toast_share_text_copied: "Share text copied",
    toast_delete_confirm: "Press Del / click Delete again to confirm",
    toast_ai_file_unsupported: "AI text actions do not support file items",
    toast_ai_no_text: "No text available for AI",
    toast_ai_copied: "AI output copied",
    toast_ai_replaced: "Replaced original with AI output",
    toast_ai_saved_fav: "Saved AI output to favorites",
    toast_ai_tags_busy: "AI tags already generating for this item",
    toast_ai_tags_running: "Generating AI tags & title...",
    toast_ocr_busy: "OCR already running, please wait...",
    toast_ocr_running: "Running OCR...",
    body_loading_image: "Loading preview...",
    body_image_missing: "Preview image missing or deleted",
    body_ocr_recognizing: "Recognizing text...",
    tip_ocr_busy: "Running OCR...",
    tip_ocr_extract: "Extract Text (OCR)",
    tip_copy_ocr: "Copy OCR Text",
    toast_ocr_copied: "OCR text copied",
    toast_file_path_copied: "File path copied",
    btn_expand: "Expand",
    tip_preview_back: "Close Preview (Esc)",
    tip_preview_lightbox: "View Fullscreen",
    tip_preview_copy: "Copy (keep open)",
    tip_preview_unfav: "Unfavorite (Alt+F)",
    tip_preview_fav: "Favorite (Alt+F)",
    tip_preview_del_confirm: "Click again to delete",
    tip_preview_del: "Delete item",
    tip_preview_tag: "Manage Tags (T)",
    tip_preview_edit_note: "Edit Note (F2)",
    label_source_webpage: "Source Page",
    btn_back_original: "Original",
    tip_copy_swatch: "Copy color value",
    aria_note: "Note",
    tip_save_note: "Save Note (Enter / Ctrl+Enter)",
    tip_cancel_esc: "Cancel (Esc)",
    overlay_loading_img: "Loading image...",
    title_edit_raw: "Edit Original",
    title_quick_note_fav: "New Note",
    tip_switch_note_color: "Card Tint",
    tip_close_esc: "Close (Esc)",
    quick_note_hint: "Ctrl+Enter Save · Enter Newline · Esc Close",
    btn_save: "Save",
    title_shortcut_help: "Shortcuts",
    tip_ai_assistant: "AI Assistant (summarize/rewrite/translate)",
    tip_ai_tags_busy: "Generating AI tags...",
    tip_ai_tags_gen: "Generate AI Tags & Title",
    tip_edit_raw: "Edit Original",
    tip_share_qr: "Offline QR Share",
    tip_send_email: "Send Email",
    tip_save_img_downloads: "Save image to Downloads",
    tip_open_link_browser: "Open link in browser",
    tip_more_actions: "More Actions",
    menu_ai_tags: "AI Tags",
    menu_save_img: "Save Image",
    menu_reveal_short: "Show in Folder",
    ai_preset_extract: "Distill",
    ai_preset_summarize: "Summarize",
    ai_preset_rewrite: "Rewrite",
    ai_preset_translate: "Translate",
    ai_preset_reply: "Reply",
    ph_ai_prompt: "Custom prompt, Enter to run...",
    ai_title: "AI Assistant",
    ai_btn_running: "Working",
    ai_btn_run: "Run",
    ai_thinking: "Thinking...",
    ai_btn_retry: "Retry",
    ai_empty_hint: "Pick a preset above or enter a custom prompt.",
    ai_btn_replace: "Replace",
    ai_btn_save_fav: "Save Fav",
    ai_btn_copy: "Copy",
    ctx_ms_merge: "Merge Copy (stay open)",
    ctx_ms_queue: "Cycle Paste Queue (FIFO/LIFO)",
    ctx_ms_tags: "Add Tags to Selected",
    ctx_ms_clear: "Clear Selection",
    ctx_ms_del_confirm: "Click again to delete all",
    ctx_ms_del: "Delete Selected",
    ctx_confirm_badge: "Confirm",
    ctx_copy: "Copy",
    ctx_exit_multi: "Exit Multi-Select",
    ctx_enter_multi: "Select Item",
    ctx_quick_paste: "Copy & Quick Paste",
    ctx_tags: "Tags",
    ctx_edit_note: "Edit Note",
    ctx_edit_raw: "Edit Original",
    ctx_share_qr: "QR Share",
    ctx_reveal_folder: "Show in Folder",
    ctx_del_confirm: "Click again to delete",
    ctx_del: "Delete",
    fp_missing: "File missing or moved",
    fp_copy_path: "Copy Path",
    fp_text_preview_hdr: "Text Preview (first 4KB)",
    lb_save_copy: "Save Copy",
    lb_reveal: "Folder",
    ms_queue_off: "Enable Paste Queue (Alt+Q)",
    ms_queue_fifo: "Paste Queue: FIFO (Alt+Q)",
    ms_queue_lifo: "Paste Queue: LIFO (Alt+Q)",
    ms_merge_paste: "Merge Copy Selected (Ctrl+C)",
    ms_merge_note: "Merge as Favorite Note",
    ms_batch_fav: "Favorite Selected",
    ms_batch_tag: "Add Tags (T)",
    ms_batch_del_confirm: "Click again to delete",
    ms_batch_del: "Delete Selected (Del)",
    ms_clear_sel: "Clear Selection (Esc)",
    share_generating: "Generating offline QR...",
    share_offline_hint: "Generated locally; content never leaves your device",
    share_copy_text: "Copy Text",
    share_title: "Offline QR Share",
    ph_tag_batch: "Add tags (keeps existing)...",
    ph_tag_single: "Type or pick tag, Enter to add...",
    tag_title_single: "Tags",
};

pub const fn hud_text(locale: Locale) -> &'static HudText {
    match locale {
        Locale::ZhCn => &HUD_ZH,
        Locale::EnUs => &HUD_EN,
    }
}

pub fn type_display_label(
    locale: Locale,
    item_type: &str,
    code_language: Option<&str>,
) -> &'static str {
    if code_language.is_some() {
        return match locale {
            Locale::ZhCn => "代码",
            Locale::EnUs => "Code",
        };
    }
    match (locale, item_type) {
        (Locale::ZhCn, "image") => "图片",
        (Locale::ZhCn, "link") => "链接",
        (Locale::ZhCn, "file") => "文件",
        (Locale::ZhCn, _) => "文本",
        (Locale::EnUs, "image") => "Image",
        (Locale::EnUs, "link") => "Link",
        (Locale::EnUs, "file") => "File",
        (Locale::EnUs, _) => "Text",
    }
}

pub const fn search_placeholder(locale: Locale, mode: SurfaceMode) -> &'static str {
    let h = hud_text(locale);
    match mode {
        SurfaceMode::History => h.ph_search_history,
        SurfaceMode::Collection => h.ph_search_collection,
    }
}

pub const fn queue_tooltip(locale: Locale, mode: PasteQueueMode) -> &'static str {
    let h = hud_text(locale);
    match mode {
        PasteQueueMode::Off => h.ms_queue_off,
        PasteQueueMode::Fifo => h.ms_queue_fifo,
        PasteQueueMode::Lifo => h.ms_queue_lifo,
    }
}

pub const fn shortcut_help_rows(locale: Locale) -> [(&'static str, &'static str); 13] {
    match locale {
        Locale::ZhCn => [
            ("↑ / ↓ · Ctrl+J/K", "上下移动焦点"),
            ("Enter / 双击", "自动粘贴到上一窗口"),
            ("Ctrl+1..9", "一键直贴前 9 条可见卡片"),
            ("Shift+Enter", "纯文本粘贴（去格式）"),
            ("Ctrl+C", "仅复制（不隐藏窗口）"),
            ("中键卡片 / 托盘", "纯文本粘贴 / 暂停或恢复记录"),
            ("单击卡片", "打开 / 切换预览抽屉"),
            ("Tab", "切换「历史 / 收藏」"),
            ("直接打字 · Ctrl+F", "即时搜索（支持 #标签）"),
            ("F2 / Ctrl+T", "快速备注 / 管理标签"),
            ("Alt+F / Del×2", "收藏 / 二次确认删除"),
            ("Ctrl+M / Alt+D", "切换 320×450 ↔ 480×560"),
            ("Ctrl+, / F1 / Esc", "设置 / 速查 / 逐层退出"),
        ],
        Locale::EnUs => [
            ("↑ / ↓ · Ctrl+J/K", "Move focus up / down"),
            ("Enter / Dbl-click", "Paste into previous window"),
            ("Ctrl+1..9", "Quick-paste visible card 1–9"),
            ("Shift+Enter", "Paste as plain text"),
            ("Ctrl+C", "Copy only (keep open)"),
            ("Mid-click Card / Tray", "Plain paste / Pause recording"),
            ("Click card", "Open / toggle preview"),
            ("Tab", "Switch History / Favorites"),
            ("Type · Ctrl+F", "Instant search (#tag supported)"),
            ("F2 / Ctrl+T", "Quick note / Edit tags"),
            ("Alt+F / Del×2", "Favorite / Confirm delete"),
            ("Ctrl+M / Alt+D", "Toggle 320×450 ↔ 480×560"),
            ("Ctrl+, / F1 / Esc", "Settings / Help / Dismiss"),
        ],
    }
}

pub fn opacity_toast(locale: Locale, pct: i32) -> String {
    match locale {
        Locale::ZhCn => format!("窗口透明度 {pct}%"),
        Locale::EnUs => format!("Window opacity {pct}%"),
    }
}

pub fn settings_update_tooltip(locale: Locale, version: &str) -> String {
    match locale {
        Locale::ZhCn => format!("设置 (Ctrl+,) · 发现新版 v{version}"),
        Locale::EnUs => format!("Settings (Ctrl+,) · Update v{version}"),
    }
}

pub fn save_failed(locale: Locale, err: &str) -> String {
    match locale {
        Locale::ZhCn => format!("保存失败：{err}"),
        Locale::EnUs => format!("Save failed: {err}"),
    }
}

pub fn ai_tags_generated(locale: Locale, count: usize) -> String {
    match locale {
        Locale::ZhCn => format!("AI 已生成 {count} 个标签"),
        Locale::EnUs => format!("Generated {count} AI tags"),
    }
}

pub fn saved_image_to_downloads(locale: Locale, name: &str) -> String {
    match locale {
        Locale::ZhCn => format!("已保存到下载目录: {name}"),
        Locale::EnUs => format!("Saved to Downloads: {name}"),
    }
}

pub fn source_preview_label(locale: Locale, host: &str) -> String {
    match locale {
        Locale::ZhCn => format!("来源：{host}"),
        Locale::EnUs => format!("Source: {host}"),
    }
}

pub fn preview_content_stats(locale: Locale, chars: usize, lines: usize) -> String {
    match locale {
        Locale::ZhCn => format!("{chars} 字 · {lines} 行"),
        Locale::EnUs => format!("{chars} chars · {lines} {}", if lines == 1 { "line" } else { "lines" }),
    }
}

pub fn titlebar_surface_status(
    locale: Locale,
    mode: SurfaceMode,
    visible_count: usize,
    filtered: bool,
) -> String {
    match locale {
        Locale::ZhCn => {
            if filtered {
                format!(
                    "{} · {} 条",
                    if mode == SurfaceMode::Collection { "收藏夹" } else { "筛选" },
                    visible_count
                )
            } else if mode == SurfaceMode::Collection {
                if visible_count > 0 {
                    format!("收藏夹 · {visible_count}")
                } else {
                    "收藏夹".to_string()
                }
            } else {
                "Qollect".to_string()
            }
        }
        Locale::EnUs => {
            if filtered {
                format!(
                    "{} · {}",
                    if mode == SurfaceMode::Collection { "Favorites" } else { "Filtered" },
                    visible_count
                )
            } else if mode == SurfaceMode::Collection {
                if visible_count > 0 {
                    format!("Favorites · {visible_count}")
                } else {
                    "Favorites".to_string()
                }
            } else {
                "Qollect".to_string()
            }
        }
    }
}

pub fn open_source_tooltip(locale: Locale, url: &str) -> String {
    match locale {
        Locale::ZhCn => format!("打开来源页面：{url}"),
        Locale::EnUs => format!("Open source page: {url}"),
    }
}

pub fn transform_preview_label(locale: Locale, label: &str) -> String {
    match locale {
        Locale::ZhCn => format!("已转换预览：{label}"),
        Locale::EnUs => format!("Transformed: {label}"),
    }
}

pub fn transform_revert_tooltip(locale: Locale, label: &str) -> String {
    match locale {
        Locale::ZhCn => format!("切回原文（当前：{label}）"),
        Locale::EnUs => format!("Back to original (active: {label})"),
    }
}

pub fn transform_copy_tooltip(locale: Locale, label: &str) -> String {
    match locale {
        Locale::ZhCn => format!("转换并复制：{label}"),
        Locale::EnUs => format!("Transform & copy: {label}"),
    }
}

pub fn transform_menu_label(locale: Locale, label: &str) -> String {
    match locale {
        Locale::ZhCn => format!("转换：{label}"),
        Locale::EnUs => format!("Transform: {label}"),
    }
}

pub fn ai_source_prefix(locale: Locale, source_preview: &str) -> String {
    match locale {
        Locale::ZhCn => format!("原文：{source_preview}"),
        Locale::EnUs => format!("Source: {source_preview}"),
    }
}

pub fn folder_meta(locale: Locale, parent_dir: &str) -> String {
    match locale {
        Locale::ZhCn => format!("文件夹 · {parent_dir}"),
        Locale::EnUs => format!("Folder · {parent_dir}"),
    }
}

pub fn batch_tag_title(locale: Locale, count: usize) -> String {
    match locale {
        Locale::ZhCn => format!("批量追加标签 ({count} 条)"),
        Locale::EnUs => format!("Add Tags ({count} items)"),
    }
}

#[cfg(test)]
impl HudText {
    pub fn all_fields(&self) -> Vec<(&'static str, &'static str)> {
        vec![
            ("tip_expand_normal", self.tip_expand_normal),
            ("tip_shrink_mini", self.tip_shrink_mini),
            ("tip_quick_note", self.tip_quick_note),
            ("tip_settings", self.tip_settings),
            ("tip_unpin", self.tip_unpin),
            ("tip_pin", self.tip_pin),
            ("tip_hide_tray", self.tip_hide_tray),
            ("tip_back_history", self.tip_back_history),
            ("tip_open_collection", self.tip_open_collection),
            ("tip_filter_tag", self.tip_filter_tag),
            ("tip_filter_type", self.tip_filter_type),
            ("btn_clear", self.btn_clear),
            ("tray_pin_hint", self.tray_pin_hint),
            ("ph_search_history", self.ph_search_history),
            ("ph_search_collection", self.ph_search_collection),
            ("ph_tag_filter_search", self.ph_tag_filter_search),
            ("btn_undo", self.btn_undo),
            ("preview_binary_empty", self.preview_binary_empty),
            ("filter_all", self.filter_all),
            ("filter_text", self.filter_text),
            ("filter_image", self.filter_image),
            ("filter_link", self.filter_link),
            ("filter_file", self.filter_file),
            ("filter_code", self.filter_code),
            ("empty_err_title", self.empty_err_title),
            ("empty_err_hint", self.empty_err_hint),
            ("empty_filter_title", self.empty_filter_title),
            ("empty_filter_hint", self.empty_filter_hint),
            ("empty_coll_title", self.empty_coll_title),
            ("empty_coll_hint", self.empty_coll_hint),
            ("empty_hist_title", self.empty_hist_title),
            ("empty_hist_hint", self.empty_hist_hint),
            ("btn_clear_filters", self.btn_clear_filters),
            ("placeholder_image", self.placeholder_image),
            ("placeholder_blank_record", self.placeholder_blank_record),
            ("tip_quick_paste", self.tip_quick_paste),
            ("tip_open_link", self.tip_open_link),
            ("tip_open_file", self.tip_open_file),
            ("tip_reveal_folder", self.tip_reveal_folder),
            ("tip_card_color", self.tip_card_color),
            ("tip_unfavorite", self.tip_unfavorite),
            ("tip_add_favorite", self.tip_add_favorite),
            ("tip_restore_favorite", self.tip_restore_favorite),
            ("ph_inline_note", self.ph_inline_note),
            ("ph_quick_note_text", self.ph_quick_note_text),
            ("toast_share_text_copied", self.toast_share_text_copied),
            ("toast_delete_confirm", self.toast_delete_confirm),
            ("toast_ai_file_unsupported", self.toast_ai_file_unsupported),
            ("toast_ai_no_text", self.toast_ai_no_text),
            ("toast_ai_copied", self.toast_ai_copied),
            ("toast_ai_replaced", self.toast_ai_replaced),
            ("toast_ai_saved_fav", self.toast_ai_saved_fav),
            ("toast_ai_tags_busy", self.toast_ai_tags_busy),
            ("toast_ai_tags_running", self.toast_ai_tags_running),
            ("toast_ocr_busy", self.toast_ocr_busy),
            ("toast_ocr_running", self.toast_ocr_running),
            ("body_loading_image", self.body_loading_image),
            ("body_image_missing", self.body_image_missing),
            ("body_ocr_recognizing", self.body_ocr_recognizing),
            ("tip_ocr_busy", self.tip_ocr_busy),
            ("tip_ocr_extract", self.tip_ocr_extract),
            ("tip_copy_ocr", self.tip_copy_ocr),
            ("toast_ocr_copied", self.toast_ocr_copied),
            ("toast_file_path_copied", self.toast_file_path_copied),
            ("btn_expand", self.btn_expand),
            ("tip_preview_back", self.tip_preview_back),
            ("tip_preview_lightbox", self.tip_preview_lightbox),
            ("tip_preview_copy", self.tip_preview_copy),
            ("tip_preview_unfav", self.tip_preview_unfav),
            ("tip_preview_fav", self.tip_preview_fav),
            ("tip_preview_del_confirm", self.tip_preview_del_confirm),
            ("tip_preview_del", self.tip_preview_del),
            ("tip_preview_tag", self.tip_preview_tag),
            ("tip_preview_edit_note", self.tip_preview_edit_note),
            ("label_source_webpage", self.label_source_webpage),
            ("btn_back_original", self.btn_back_original),
            ("tip_copy_swatch", self.tip_copy_swatch),
            ("aria_note", self.aria_note),
            ("tip_save_note", self.tip_save_note),
            ("tip_cancel_esc", self.tip_cancel_esc),
            ("overlay_loading_img", self.overlay_loading_img),
            ("title_edit_raw", self.title_edit_raw),
            ("title_quick_note_fav", self.title_quick_note_fav),
            ("tip_switch_note_color", self.tip_switch_note_color),
            ("tip_close_esc", self.tip_close_esc),
            ("quick_note_hint", self.quick_note_hint),
            ("btn_save", self.btn_save),
            ("title_shortcut_help", self.title_shortcut_help),
            ("tip_ai_assistant", self.tip_ai_assistant),
            ("tip_ai_tags_busy", self.tip_ai_tags_busy),
            ("tip_ai_tags_gen", self.tip_ai_tags_gen),
            ("tip_edit_raw", self.tip_edit_raw),
            ("tip_share_qr", self.tip_share_qr),
            ("tip_send_email", self.tip_send_email),
            ("tip_save_img_downloads", self.tip_save_img_downloads),
            ("tip_open_link_browser", self.tip_open_link_browser),
            ("tip_more_actions", self.tip_more_actions),
            ("menu_ai_tags", self.menu_ai_tags),
            ("menu_save_img", self.menu_save_img),
            ("menu_reveal_short", self.menu_reveal_short),
            ("ai_preset_extract", self.ai_preset_extract),
            ("ai_preset_summarize", self.ai_preset_summarize),
            ("ai_preset_rewrite", self.ai_preset_rewrite),
            ("ai_preset_translate", self.ai_preset_translate),
            ("ai_preset_reply", self.ai_preset_reply),
            ("ph_ai_prompt", self.ph_ai_prompt),
            ("ai_title", self.ai_title),
            ("ai_btn_running", self.ai_btn_running),
            ("ai_btn_run", self.ai_btn_run),
            ("ai_thinking", self.ai_thinking),
            ("ai_btn_retry", self.ai_btn_retry),
            ("ai_empty_hint", self.ai_empty_hint),
            ("ai_btn_replace", self.ai_btn_replace),
            ("ai_btn_save_fav", self.ai_btn_save_fav),
            ("ai_btn_copy", self.ai_btn_copy),
            ("ctx_ms_merge", self.ctx_ms_merge),
            ("ctx_ms_queue", self.ctx_ms_queue),
            ("ctx_ms_tags", self.ctx_ms_tags),
            ("ctx_ms_clear", self.ctx_ms_clear),
            ("ctx_ms_del_confirm", self.ctx_ms_del_confirm),
            ("ctx_ms_del", self.ctx_ms_del),
            ("ctx_confirm_badge", self.ctx_confirm_badge),
            ("ctx_copy", self.ctx_copy),
            ("ctx_exit_multi", self.ctx_exit_multi),
            ("ctx_enter_multi", self.ctx_enter_multi),
            ("ctx_quick_paste", self.ctx_quick_paste),
            ("ctx_tags", self.ctx_tags),
            ("ctx_edit_note", self.ctx_edit_note),
            ("ctx_edit_raw", self.ctx_edit_raw),
            ("ctx_share_qr", self.ctx_share_qr),
            ("ctx_reveal_folder", self.ctx_reveal_folder),
            ("ctx_del_confirm", self.ctx_del_confirm),
            ("ctx_del", self.ctx_del),
            ("fp_missing", self.fp_missing),
            ("fp_copy_path", self.fp_copy_path),
            ("fp_text_preview_hdr", self.fp_text_preview_hdr),
            ("lb_save_copy", self.lb_save_copy),
            ("lb_reveal", self.lb_reveal),
            ("ms_queue_off", self.ms_queue_off),
            ("ms_queue_fifo", self.ms_queue_fifo),
            ("ms_queue_lifo", self.ms_queue_lifo),
            ("ms_merge_paste", self.ms_merge_paste),
            ("ms_merge_note", self.ms_merge_note),
            ("ms_batch_fav", self.ms_batch_fav),
            ("ms_batch_tag", self.ms_batch_tag),
            ("ms_batch_del_confirm", self.ms_batch_del_confirm),
            ("ms_batch_del", self.ms_batch_del),
            ("ms_clear_sel", self.ms_clear_sel),
            ("share_generating", self.share_generating),
            ("share_offline_hint", self.share_offline_hint),
            ("share_copy_text", self.share_copy_text),
            ("share_title", self.share_title),
            ("ph_tag_batch", self.ph_tag_batch),
            ("ph_tag_single", self.ph_tag_single),
            ("tag_title_single", self.tag_title_single),
        ]
    }
}
