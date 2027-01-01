//! Bilingual copy for structured preview stage cards, inline feedback, and converged overflow menu.

use super::Locale;

#[derive(Debug, Clone, Copy)]
pub struct PreviewCardText {
    pub copied_inline: &'static str,
    pub tip_click_copy_shift_paste: &'static str,
    // Image backdrop
    pub tip_backdrop_auto: &'static str,
    pub tip_backdrop_checker: &'static str,
    pub tip_backdrop_dark: &'static str,
    // Link card
    pub link_open: &'static str,
    pub link_copy_host: &'static str,
    pub link_params_title: &'static str,
    pub link_tracking_badge: &'static str,
    pub link_decoded_badge: &'static str,
    pub link_raw_label: &'static str,
    pub link_collapse_params: &'static str,
    // Color card
    pub color_vs_white: &'static str,
    pub color_vs_black: &'static str,
    pub color_tint: &'static str,
    pub color_base: &'static str,
    pub color_shade: &'static str,
    // Timestamp card
    pub ts_unit_sec: &'static str,
    pub ts_unit_ms: &'static str,
    pub ts_unit_datetime: &'static str,
    pub ts_local: &'static str,
    pub ts_utc: &'static str,
    pub ts_unix_s: &'static str,
    pub ts_unix_ms: &'static str,
    // Hero entity card
    pub hero_otp_label: &'static str,
    pub hero_meeting_label: &'static str,
    pub hero_copy_btn: &'static str,
    pub hero_paste_btn: &'static str,
    // Converged overflow menu
    pub menu_add_tag: &'static str,
}

pub const PREVIEW_ZH: PreviewCardText = PreviewCardText {
    copied_inline: "已复制 ✓",
    tip_click_copy_shift_paste: "单击复制 · Shift+单击直接粘贴",
    tip_backdrop_auto: "画布底色：跟随主题（点按切棋盘格）",
    tip_backdrop_checker: "画布底色：透明棋盘格（点按切深色底）",
    tip_backdrop_dark: "画布底色：深炭底（点按恢复默认）",
    link_open: "打开",
    link_copy_host: "复制域名",
    link_params_title: "查询参数",
    link_tracking_badge: "追踪",
    link_decoded_badge: "已解码",
    link_raw_label: "完整链接",
    link_collapse_params: "收起参数",
    color_vs_white: "白底",
    color_vs_black: "黑底",
    color_tint: "浅 12%",
    color_base: "原色",
    color_shade: "深 12%",
    ts_unit_sec: "秒级时间戳",
    ts_unit_ms: "毫秒时间戳",
    ts_unit_datetime: "日期时间",
    ts_local: "本地时间",
    ts_utc: "ISO UTC",
    ts_unix_s: "Unix 秒",
    ts_unix_ms: "Unix 毫秒",
    hero_otp_label: "验证码",
    hero_meeting_label: "会议号",
    hero_copy_btn: "复制",
    hero_paste_btn: "直贴",
    menu_add_tag: "添加标签",
};

pub const PREVIEW_EN: PreviewCardText = PreviewCardText {
    copied_inline: "Copied ✓",
    tip_click_copy_shift_paste: "Click to copy · Shift+Click to paste",
    tip_backdrop_auto: "Backdrop: Theme default (click for checkerboard)",
    tip_backdrop_checker: "Backdrop: Checkerboard (click for dark)",
    tip_backdrop_dark: "Backdrop: Dark stage (click for default)",
    link_open: "Open",
    link_copy_host: "Copy Host",
    link_params_title: "Query Params",
    link_tracking_badge: "Track",
    link_decoded_badge: "Decoded",
    link_raw_label: "Full URL",
    link_collapse_params: "Collapse",
    color_vs_white: "On White",
    color_vs_black: "On Black",
    color_tint: "Tint +12%",
    color_base: "Base",
    color_shade: "Shade -12%",
    ts_unit_sec: "Unix Seconds",
    ts_unit_ms: "Unix Millis",
    ts_unit_datetime: "Date & Time",
    ts_local: "Local Time",
    ts_utc: "ISO UTC",
    ts_unix_s: "Unix (s)",
    ts_unix_ms: "Unix (ms)",
    hero_otp_label: "OTP Code",
    hero_meeting_label: "Meeting ID",
    hero_copy_btn: "Copy",
    hero_paste_btn: "Paste",
    menu_add_tag: "Add Tag",
};

pub const fn preview_card_text(locale: Locale) -> &'static PreviewCardText {
    match locale {
        Locale::ZhCn => &PREVIEW_ZH,
        Locale::EnUs => &PREVIEW_EN,
    }
}

pub fn link_clean_copy_label(locale: Locale, stripped: usize) -> String {
    match locale {
        Locale::ZhCn => format!("净化复制 (-{stripped})"),
        Locale::EnUs => format!("Clean Copy (-{stripped})"),
    }
}

pub fn link_expand_params_label(locale: Locale, hidden: usize) -> String {
    match locale {
        Locale::ZhCn => format!("展开其余 {hidden} 个参数"),
        Locale::EnUs => format!("Show {hidden} more params"),
    }
}

pub fn weekday_short_label(weekday_mon0: u8, locale: Locale) -> &'static str {
    match locale {
        Locale::ZhCn => match weekday_mon0 {
            0 => "周一",
            1 => "周二",
            2 => "周三",
            3 => "周四",
            4 => "周五",
            5 => "周六",
            _ => "周日",
        },
        Locale::EnUs => match weekday_mon0 {
            0 => "Mon",
            1 => "Tue",
            2 => "Wed",
            3 => "Thu",
            4 => "Fri",
            5 => "Sat",
            _ => "Sun",
        },
    }
}

pub fn format_relative_timestamp(ts_secs: i64, now_secs: i64, locale: Locale) -> String {
    let diff = now_secs - ts_secs;
    let abs = diff.unsigned_abs();
    let is_future = diff < 0;

    if abs < 45 {
        return match locale {
            Locale::ZhCn => "刚刚".to_string(),
            Locale::EnUs => "Just now".to_string(),
        };
    }

    let (count, zh_unit, en_unit) = if abs < 3_600 {
        ((abs / 60).max(1), "分钟", "min")
    } else if abs < 86_400 {
        (abs / 3_600, "小时", "hr")
    } else if abs < 86_400 * 30 {
        (abs / 86_400, "天", "d")
    } else if abs < 86_400 * 365 {
        ((abs / (86_400 * 30)).max(1), "个月", "mo")
    } else {
        ((abs / (86_400 * 365)).max(1), "年", "yr")
    };

    match (locale, is_future) {
        (Locale::ZhCn, false) => format!("{count} {zh_unit}前"),
        (Locale::ZhCn, true) => format!("{count} {zh_unit}后"),
        (Locale::EnUs, false) => format!("{count}{en_unit} ago"),
        (Locale::EnUs, true) => format!("in {count}{en_unit}"),
    }
}

#[cfg(test)]
impl PreviewCardText {
    pub(super) fn all_fields(&self) -> [(&'static str, &'static str); 29] {
        [
            ("copied_inline", self.copied_inline),
            ("tip_click_copy_shift_paste", self.tip_click_copy_shift_paste),
            ("tip_backdrop_auto", self.tip_backdrop_auto),
            ("tip_backdrop_checker", self.tip_backdrop_checker),
            ("tip_backdrop_dark", self.tip_backdrop_dark),
            ("link_open", self.link_open),
            ("link_copy_host", self.link_copy_host),
            ("link_params_title", self.link_params_title),
            ("link_tracking_badge", self.link_tracking_badge),
            ("link_decoded_badge", self.link_decoded_badge),
            ("link_raw_label", self.link_raw_label),
            ("link_collapse_params", self.link_collapse_params),
            ("color_vs_white", self.color_vs_white),
            ("color_vs_black", self.color_vs_black),
            ("color_tint", self.color_tint),
            ("color_base", self.color_base),
            ("color_shade", self.color_shade),
            ("ts_unit_sec", self.ts_unit_sec),
            ("ts_unit_ms", self.ts_unit_ms),
            ("ts_unit_datetime", self.ts_unit_datetime),
            ("ts_local", self.ts_local),
            ("ts_utc", self.ts_utc),
            ("ts_unix_s", self.ts_unix_s),
            ("ts_unix_ms", self.ts_unix_ms),
            ("hero_otp_label", self.hero_otp_label),
            ("hero_meeting_label", self.hero_meeting_label),
            ("hero_copy_btn", self.hero_copy_btn),
            ("hero_paste_btn", self.hero_paste_btn),
            ("menu_add_tag", self.menu_add_tag),
        ]
    }
}
