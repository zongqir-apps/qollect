//! Pure offline bidirectional Unix timestamp <-> human datetime parser for structured preview
//! cards (relative human anchor + weekday + local / UTC ISO / Unix seconds / Unix milliseconds).

use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};

use crate::i18n::Locale;
use crate::i18n::patterns::normalize_cjk_datetime_input;
use crate::i18n::preview::{format_relative_timestamp, weekday_short_label};

const MIN_REASONABLE_TIMESTAMP_MS: i64 = 946_684_800_000; // 2000-01-01T00:00:00Z
const MAX_REASONABLE_TIMESTAMP_MS: i64 = 4_102_444_800_000; // 2100-01-01T00:00:00Z
const MAX_DATETIME_INPUT_LEN: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TimestampSourceKind {
    #[default]
    UnixSeconds,
    UnixMillis,
    DateTime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimestampPreviewDetail {
    pub raw_digits: String,
    pub is_millis: bool,
    #[serde(default)]
    pub source_kind: TimestampSourceKind,
    pub relative_label: String,
    pub weekday_label: String,
    pub local_datetime: String,
    pub utc_iso: String,
    pub unix_seconds: String,
    pub unix_millis: String,
}

fn strip_optional_quotes(raw: &str) -> &str {
    let trimmed = raw.trim();
    trimmed
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .or_else(|| trimmed.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
        .unwrap_or(trimmed)
        .trim()
}

fn parse_naive_local_to_ms(candidate: &str) -> Option<(i64, bool)> {
    const DATETIME_FMTS: &[(&str, bool)] = &[
        ("%Y-%m-%d %H:%M:%S%.f", true),
        ("%Y-%m-%dT%H:%M:%S%.f", true),
        ("%Y/%m/%d %H:%M:%S%.f", true),
        ("%Y-%m-%d %H:%M:%S", false),
        ("%Y-%m-%dT%H:%M:%S", false),
        ("%Y/%m/%d %H:%M:%S", false),
        ("%Y.%m.%d %H:%M:%S", false),
        ("%Y-%m-%d %H:%M", false),
        ("%Y-%m-%dT%H:%M", false),
        ("%Y/%m/%d %H:%M", false),
        ("%Y.%m.%d %H:%M", false),
    ];
    for &(fmt, has_frac) in DATETIME_FMTS {
        if let Ok(naive) = NaiveDateTime::parse_from_str(candidate, fmt) {
            let local_dt = Local.from_local_datetime(&naive).earliest()?;
            return Some((local_dt.timestamp_millis(), has_frac));
        }
    }
    const DATE_FMTS: &[&str] = &["%Y-%m-%d", "%Y/%m/%d", "%Y.%m.%d"];
    for &fmt in DATE_FMTS {
        if let Ok(date) = NaiveDate::parse_from_str(candidate, fmt) {
            let naive = date.and_hms_opt(0, 0, 0)?;
            let local_dt = Local.from_local_datetime(&naive).earliest()?;
            return Some((local_dt.timestamp_millis(), false));
        }
    }
    None
}

fn parse_human_datetime_to_ms(candidate: &str) -> Option<(i64, bool)> {
    // 1. RFC 3339 / ISO 8601 with explicit offset or Z
    if let Ok(dt) = DateTime::parse_from_rfc3339(candidate) {
        let has_sub = dt.timestamp_subsec_millis() > 0;
        return Some((dt.timestamp_millis(), has_sub));
    }
    // 2. Space-separated ISO datetime with explicit offset (e.g. "2026-12-31 20:45:12 +08:00" or "+0800")
    for fmt in [
        "%Y-%m-%d %H:%M:%S%.f%#z",
        "%Y-%m-%d %H:%M:%S %#z",
        "%Y-%m-%d %H:%M:%S%#z",
        "%Y/%m/%d %H:%M:%S %#z",
    ] {
        if let Ok(dt) = DateTime::parse_from_str(candidate, fmt) {
            let has_sub = dt.timestamp_subsec_millis() > 0;
            return Some((dt.timestamp_millis(), has_sub));
        }
    }
    // 3. RFC 2822 HTTP Date headers (e.g. "Thu, 31 Dec 2026 12:45:12 +0000")
    if let Ok(dt) = DateTime::parse_from_rfc2822(candidate) {
        return Some((dt.timestamp_millis(), false));
    }
    // 4. Local naive datetime or date (ASCII)
    if let Some(parsed) = parse_naive_local_to_ms(candidate) {
        return Some(parsed);
    }
    // 5. Chinese calendar format ("2026年12月31日 20:45:12" / "2026年12月31日")
    if let Some(norm) = normalize_cjk_datetime_input(candidate) {
        return parse_naive_local_to_ms(&norm);
    }
    None
}

/// Parse either a standalone Unix timestamp (10-digit sec / 13-digit ms) OR a human date/time
/// string (ISO 8601 / RFC 3339 / RFC 2822 / `YYYY-MM-DD HH:MM:SS` / `YYYY/MM/DD` / CJK date)
/// in `[2000, 2100]`, producing bidirectional conversion fields.
pub fn parse_timestamp_preview_detail(
    raw: &str,
    now_secs: i64,
    locale: Locale,
) -> Option<TimestampPreviewDetail> {
    let candidate = strip_optional_quotes(raw);
    if candidate.is_empty()
        || candidate.len() > MAX_DATETIME_INPUT_LEN
        || candidate.contains(['\r', '\n'])
    {
        return None;
    }

    let (ms, is_millis, source_kind) =
        if (candidate.len() == 10 || candidate.len() == 13)
            && candidate.bytes().all(|b| b.is_ascii_digit())
        {
            let val: i64 = candidate.parse().ok()?;
            let is_ms = candidate.len() == 13;
            let ms = if is_ms { val } else { val.checked_mul(1_000)? };
            let kind = if is_ms {
                TimestampSourceKind::UnixMillis
            } else {
                TimestampSourceKind::UnixSeconds
            };
            (ms, is_ms, kind)
        } else {
            let (ms, has_sub) = parse_human_datetime_to_ms(candidate)?;
            (ms, has_sub, TimestampSourceKind::DateTime)
        };

    if !(MIN_REASONABLE_TIMESTAMP_MS..=MAX_REASONABLE_TIMESTAMP_MS).contains(&ms) {
        return None;
    }
    let secs = ms.div_euclid(1_000);
    let sub_ms = ms.rem_euclid(1_000) as u32;
    let local_dt = Local.timestamp_millis_opt(ms).single()?;
    let utc_dt = Utc.timestamp_millis_opt(ms).single()?;

    let local_datetime = if is_millis && sub_ms > 0 {
        format!("{}.{:03}", local_dt.format("%Y-%m-%d %H:%M:%S"), sub_ms)
    } else {
        local_dt.format("%Y-%m-%d %H:%M:%S").to_string()
    };
    let utc_iso = if is_millis && sub_ms > 0 {
        format!("{}.{:03}Z", utc_dt.format("%Y-%m-%dT%H:%M:%S"), sub_ms)
    } else {
        utc_dt.format("%Y-%m-%dT%H:%M:%SZ").to_string()
    };

    Some(TimestampPreviewDetail {
        raw_digits: candidate.to_string(),
        is_millis,
        source_kind,
        relative_label: format_relative_timestamp(secs, now_secs, locale),
        weekday_label: weekday_short_label(local_dt.weekday().num_days_from_monday() as u8, locale)
            .to_string(),
        local_datetime,
        utc_iso,
        unix_seconds: secs.to_string(),
        unix_millis: ms.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_seconds_and_millis_with_relative_anchors() {
        let now = 1_767_225_600; // 2026-01-01T00:00:00Z
        let sec = parse_timestamp_preview_detail("1767225300", now, Locale::ZhCn).unwrap();
        assert!(!sec.is_millis);
        assert_eq!(sec.source_kind, TimestampSourceKind::UnixSeconds);
        assert_eq!(sec.relative_label, "5 分钟前");
        assert_eq!(sec.unix_seconds, "1767225300");
        assert_eq!(sec.unix_millis, "1767225300000");
        assert_eq!(sec.utc_iso, "2025-12-31T23:55:00Z");

        let future_ms = parse_timestamp_preview_detail("1767398400250", now, Locale::EnUs).unwrap();
        assert!(future_ms.is_millis);
        assert_eq!(future_ms.source_kind, TimestampSourceKind::UnixMillis);
        assert_eq!(future_ms.relative_label, "in 2d");
        assert_eq!(future_ms.utc_iso, "2026-01-03T00:00:00.250Z");

        assert!(parse_timestamp_preview_detail("123456", now, Locale::ZhCn).is_none());
        assert!(parse_timestamp_preview_detail("not-a-timestamp", now, Locale::ZhCn).is_none());
    }

    #[test]
    fn parses_human_datetime_strings_bidirectionally_to_unix_timestamps() {
        let now = 1_767_225_600; // 2026-01-01T00:00:00Z

        // RFC 3339 UTC
        let iso = parse_timestamp_preview_detail("2025-12-31T23:55:00Z", now, Locale::ZhCn).unwrap();
        assert_eq!(iso.source_kind, TimestampSourceKind::DateTime);
        assert_eq!(iso.unix_seconds, "1767225300");
        assert_eq!(iso.unix_millis, "1767225300000");
        assert_eq!(iso.relative_label, "5 分钟前");

        // RFC 3339 with explicit +08:00 offset & quotes
        let tz = parse_timestamp_preview_detail("\"2026-01-01T07:55:00+08:00\"", now, Locale::EnUs)
            .unwrap();
        assert_eq!(tz.source_kind, TimestampSourceKind::DateTime);
        assert_eq!(tz.unix_seconds, "1767225300");
        assert_eq!(tz.utc_iso, "2025-12-31T23:55:00Z");

        // Local naive datetime & date-only & CJK format
        let local_dt =
            parse_timestamp_preview_detail("2026-01-01 08:00:00", now, Locale::ZhCn).unwrap();
        assert_eq!(local_dt.source_kind, TimestampSourceKind::DateTime);
        assert_eq!(local_dt.local_datetime, "2026-01-01 08:00:00");

        let slash_date = parse_timestamp_preview_detail("2026/05/01", now, Locale::ZhCn).unwrap();
        assert_eq!(slash_date.source_kind, TimestampSourceKind::DateTime);
        assert_eq!(slash_date.local_datetime, "2026-05-01 00:00:00");

        let cjk_dt =
            parse_timestamp_preview_detail("2026年05月01日 14:30:00", now, Locale::ZhCn).unwrap();
        assert_eq!(cjk_dt.source_kind, TimestampSourceKind::DateTime);
        assert_eq!(cjk_dt.local_datetime, "2026-05-01 14:30:00");

        // Ordinary prose containing a date must NOT hijack text preview
        assert!(parse_timestamp_preview_detail("Meeting on 2026-05-01 at 14:30", now, Locale::EnUs).is_none());
    }
}
