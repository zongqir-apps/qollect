use super::Locale;

pub fn ocr_indexed(locale: Locale, chars: usize) -> String {
    match locale {
        Locale::ZhCn => format!("已识别 {chars} 字并写入搜索索引"),
        Locale::EnUs => format!("Indexed {chars} OCR chars"),
    }
}

pub fn share_qr_copied(locale: Locale) -> String {
    match locale {
        Locale::ZhCn => "已生成离线二维码并复制文本".to_string(),
        Locale::EnUs => "Offline QR ready and text copied".to_string(),
    }
}

pub fn share_qr_copy_failed(locale: Locale, err: &str) -> String {
    match locale {
        Locale::ZhCn => format!("二维码已生成，但复制文本失败：{err}"),
        Locale::EnUs => format!("QR ready, but failed to copy text: {err}"),
    }
}

pub fn unfavorited(locale: Locale) -> String {
    match locale {
        Locale::ZhCn => "已取消收藏".to_string(),
        Locale::EnUs => "Removed from favorites".to_string(),
    }
}

pub fn batch_unfavorited(locale: Locale, count: usize) -> String {
    if count == 1 {
        return unfavorited(locale);
    }
    match locale {
        Locale::ZhCn => format!("已批量取消收藏 {count} 条内容"),
        Locale::EnUs => format!("Removed {count} items from favorites"),
    }
}

pub fn already_all_favorited(locale: Locale) -> String {
    match locale {
        Locale::ZhCn => "所选条目已在收藏夹中".to_string(),
        Locale::EnUs => "Selected items are already favorited".to_string(),
    }
}

pub fn none_favorited(locale: Locale) -> String {
    match locale {
        Locale::ZhCn => "所选条目均未收藏".to_string(),
        Locale::EnUs => "None of the selected items are favorited".to_string(),
    }
}

pub fn batch_favorited(locale: Locale, count: usize) -> String {
    match locale {
        Locale::ZhCn => format!("已批量收藏 {count} 条内容"),
        Locale::EnUs => format!("Favorited {count} items"),
    }
}

pub fn deleted(locale: Locale) -> String {
    match locale {
        Locale::ZhCn => "已删除".to_string(),
        Locale::EnUs => "Deleted".to_string(),
    }
}

pub fn deleted_many(locale: Locale, count: usize) -> String {
    match locale {
        Locale::ZhCn => format!("已删除 {count} 条记录"),
        Locale::EnUs => format!("Deleted {count} items"),
    }
}

pub fn undo_deleted(locale: Locale) -> String {
    match locale {
        Locale::ZhCn => "已撤销删除".to_string(),
        Locale::EnUs => "Deletion undone".to_string(),
    }
}

pub fn restored_many(locale: Locale, count: usize) -> String {
    if count == 1 {
        return undo_deleted(locale);
    }
    match locale {
        Locale::ZhCn => format!("已恢复 {count} 条记录"),
        Locale::EnUs => format!("Restored {count} items"),
    }
}

pub fn saved_edit(locale: Locale) -> String {
    match locale {
        Locale::ZhCn => "已保存修改".to_string(),
        Locale::EnUs => "Changes saved".to_string(),
    }
}

pub fn saved_quick_note_favorite(locale: Locale) -> String {
    match locale {
        Locale::ZhCn => "已保存到收藏夹".to_string(),
        Locale::EnUs => "Saved to favorites".to_string(),
    }
}

pub fn saved_quick_note(locale: Locale) -> String {
    match locale {
        Locale::ZhCn => "已保存快捷记录".to_string(),
        Locale::EnUs => "Quick note saved".to_string(),
    }
}

pub fn tags_appended(locale: Locale, updated: usize, tag_count: usize, failed: usize) -> String {
    match (locale, failed > 0) {
        (Locale::ZhCn, true) => {
            format!("已为 {updated} 条内容追加 {tag_count} 个标签（{failed} 条更新失败）")
        }
        (Locale::ZhCn, false) => format!("已为 {updated} 条内容追加 {tag_count} 个标签"),
        (Locale::EnUs, true) => {
            format!("Added {tag_count} tags to {updated} items ({failed} failed)")
        }
        (Locale::EnUs, false) => format!("Added {tag_count} tags to {updated} items"),
    }
}

pub fn merged_saved_favorite(locale: Locale, count: usize) -> String {
    match locale {
        Locale::ZhCn => format!("已将 {count} 条内容合并保存为收藏笔记"),
        Locale::EnUs => format!("Merged {count} items into a favorite note"),
    }
}

pub fn no_mergeable_content(locale: Locale) -> String {
    match locale {
        Locale::ZhCn => "所选条目不包含可合并的文本或 OCR 内容".to_string(),
        Locale::EnUs => "Selected items have no mergeable text or OCR content".to_string(),
    }
}

pub fn merged_copied(locale: Locale, count: usize) -> String {
    match locale {
        Locale::ZhCn => format!("已合并复制 {count} 条内容"),
        Locale::EnUs => format!("Copied {count} merged items"),
    }
}

pub fn copied_to_clipboard(locale: Locale) -> String {
    match locale {
        Locale::ZhCn => "已复制到剪贴板".to_string(),
        Locale::EnUs => "Copied to clipboard".to_string(),
    }
}

pub fn copied_plain_text(locale: Locale) -> String {
    match locale {
        Locale::ZhCn => "已复制纯文本".to_string(),
        Locale::EnUs => "Copied as plain text".to_string(),
    }
}

pub fn restored_original(locale: Locale) -> String {
    match locale {
        Locale::ZhCn => "已还原原文".to_string(),
        Locale::EnUs => "Restored original text".to_string(),
    }
}

pub fn transformed_and_copied(locale: Locale, label: &str) -> String {
    match locale {
        Locale::ZhCn => format!("已转换并复制：{label}"),
        Locale::EnUs => format!("Transformed & copied: {label}"),
    }
}

pub fn transformed_and_pasted(locale: Locale, label: &str) -> String {
    match locale {
        Locale::ZhCn => format!("已转换并粘贴：{label}"),
        Locale::EnUs => format!("Transformed & pasted: {label}"),
    }
}

pub fn copied_transform_result(locale: Locale, label: &str) -> String {
    match locale {
        Locale::ZhCn => format!("已复制转换结果：{label}"),
        Locale::EnUs => format!("Copied transform: {label}"),
    }
}

pub fn queue_item_remaining(locale: Locale, remaining: usize) -> String {
    match locale {
        Locale::ZhCn => format!("已粘贴当前项，队列剩余 {remaining} 项"),
        Locale::EnUs => format!("Pasted item · {remaining} left in queue"),
    }
}

pub fn new_item_captured_while_previewing(locale: Locale) -> String {
    match locale {
        Locale::ZhCn => "已捕获新记录，关闭预览可查看".to_string(),
        Locale::EnUs => "New item captured — close preview to view".to_string(),
    }
}

pub fn pinned_favorite_top(locale: Locale) -> String {
    match locale {
        Locale::ZhCn => "已置顶到收藏夹顶部".to_string(),
        Locale::EnUs => "Pinned to top of Favorites".to_string(),
    }
}

pub fn timeline_bucket_empty(locale: Locale, bucket_label: &str) -> String {
    match locale {
        Locale::ZhCn => format!("暂无「{bucket_label}」记录"),
        Locale::EnUs => format!("No items in {bucket_label}"),
    }
}
