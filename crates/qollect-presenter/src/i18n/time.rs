use super::Locale;
use crate::format::TimelineBucket;

pub const fn just_now(locale: Locale) -> &'static str {
    match locale {
        Locale::ZhCn => "刚刚",
        Locale::EnUs => "Just now",
    }
}

pub fn minutes_ago(locale: Locale, mins: i64) -> String {
    match locale {
        Locale::ZhCn => format!("{mins}分钟前"),
        Locale::EnUs => format!("{mins}m ago"),
    }
}

pub const fn timeline_bucket_label(locale: Locale, bucket: TimelineBucket) -> &'static str {
    match (locale, bucket) {
        (Locale::ZhCn, TimelineBucket::Today) => "今天",
        (Locale::ZhCn, TimelineBucket::Yesterday) => "昨天",
        (Locale::ZhCn, TimelineBucket::Last7Days) => "近 7 天",
        (Locale::ZhCn, TimelineBucket::Older) => "更早",
        (Locale::EnUs, TimelineBucket::Today) => "Today",
        (Locale::EnUs, TimelineBucket::Yesterday) => "Yesterday",
        (Locale::EnUs, TimelineBucket::Last7Days) => "Last 7 Days",
        (Locale::EnUs, TimelineBucket::Older) => "Older",
    }
}
