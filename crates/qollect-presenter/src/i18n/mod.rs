pub mod email; // [CORE MANDATORY FEATURE — DO NOT REMOVE]
pub mod errors;
pub mod hud;
pub mod patterns;
pub mod preview;
pub mod settings;
pub mod time;
pub mod toasts;
pub mod transforms;

/// Supported UI & presenter locales.
/// Keep matches exhaustive (no `_ =>` wildcard) so adding a new variant forces compile-time coverage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Locale {
    ZhCn,
    EnUs,
}

impl Locale {
    pub const ALL: [Self; 2] = [Self::ZhCn, Self::EnUs];

    /// Parse a BCP-47/config language tag into a supported `Locale`.
    pub fn from_tag(raw: &str) -> Self {
        let lower = raw.trim().to_ascii_lowercase();
        if lower == "en" || lower.starts_with("en-") || lower.starts_with("en_") {
            Self::EnUs
        } else {
            Self::ZhCn
        }
    }

    pub const fn as_tag(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::EnUs => "en-US",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::TimelineBucket;
    use crate::settings::AiProviderKind;
    use crate::transforms::ALL_TRANSFORM_RULES;

    fn has_cjk(s: &str) -> bool {
        s.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
    }

    fn assert_clean_msg(label: &str, msg: &str) {
        assert!(!msg.trim().is_empty(), "empty i18n message for {label}");
        assert!(
            !msg.contains('{') && !msg.contains('}'),
            "unreplaced placeholder residue in {label}: {msg}"
        );
    }

    #[test]
    fn enforces_i18n_catalog_non_empty_and_no_placeholder_residue() {
        assert_eq!(Locale::from_tag("en"), Locale::EnUs);
        assert_eq!(Locale::from_tag("en-US"), Locale::EnUs);
        assert_eq!(Locale::from_tag("en_GB"), Locale::EnUs);
        assert_eq!(Locale::from_tag("zh-CN"), Locale::ZhCn);
        assert_eq!(Locale::from_tag(""), Locale::ZhCn);
        assert_eq!(Locale::from_tag("ja-JP"), Locale::ZhCn);

        for (k, v) in email::EMAIL_ZH.all_fields() {
            assert_clean_msg(&format!("email_zh.{k}"), v);
        }
        for (k, v) in email::EMAIL_EN.all_fields() {
            assert_clean_msg(&format!("email_en.{k}"), v);
            assert!(!has_cjk(v), "CJK leaked into email_en.{k}: {v}");
        }
        for (k, v) in hud::HUD_ZH.all_fields() {
            assert_clean_msg(&format!("hud_zh.{k}"), v);
        }
        for (k, v) in hud::HUD_EN.all_fields() {
            assert_clean_msg(&format!("hud_en.{k}"), v);
            assert!(!has_cjk(v), "CJK leaked into hud_en.{k}: {v}");
        }
        for (k, v) in settings::SETTINGS_ZH.all_fields() {
            assert_clean_msg(&format!("settings_zh.{k}"), v);
        }
        for (k, v) in settings::SETTINGS_EN.all_fields() {
            assert_clean_msg(&format!("settings_en.{k}"), v);
            assert!(!has_cjk(v), "CJK leaked into settings_en.{k}: {v}");
        }
        for (k, v) in preview::PREVIEW_ZH.all_fields() {
            assert_clean_msg(&format!("preview_zh.{k}"), v);
        }
        for (k, v) in preview::PREVIEW_EN.all_fields() {
            assert_clean_msg(&format!("preview_en.{k}"), v);
            assert!(!has_cjk(v), "CJK leaked into preview_en.{k}: {v}");
        }

        for bucket in [
            TimelineBucket::Today,
            TimelineBucket::Yesterday,
            TimelineBucket::Last7Days,
            TimelineBucket::Older,
        ] {
            let zh = time::timeline_bucket_label(Locale::ZhCn, bucket);
            let en = time::timeline_bucket_label(Locale::EnUs, bucket);
            assert_clean_msg("timeline zh", zh);
            assert_clean_msg("timeline en", en);
            assert!(!has_cjk(en), "CJK leaked into timeline en: {en}");
            assert_ne!(zh, en);
        }

        for provider in AiProviderKind::ALL {
            let zh = settings::provider_display_name(provider, Locale::ZhCn);
            let en = settings::provider_display_name(provider, Locale::EnUs);
            assert_clean_msg("provider zh", zh);
            assert_clean_msg("provider en", en);
            assert!(!has_cjk(en), "CJK leaked into provider en: {en}");
        }

        for (k, v) in hud::shortcut_help_rows(Locale::EnUs) {
            assert!(!has_cjk(k) && !has_cjk(v), "CJK leaked into hud shortcut EN: {k} / {v}");
        }
        for (k, v) in settings::shortcuts_cheatsheet_rows(Locale::EnUs) {
            assert!(!has_cjk(k) && !has_cjk(v), "CJK leaked into settings shortcut EN: {k} / {v}");
        }
        assert!(
            settings::shortcuts_cheatsheet_rows(Locale::ZhCn)
                .iter()
                .any(|(k, _)| k.contains("Ctrl+O"))
        );
        assert!(
            settings::shortcuts_cheatsheet_rows(Locale::EnUs)
                .iter()
                .any(|(k, _)| k.contains("Ctrl+O"))
        );

        for &rule in ALL_TRANSFORM_RULES {
            let zh_label = transforms::transform_label(rule, Locale::ZhCn);
            let en_label = transforms::transform_label(rule, Locale::EnUs);
            assert_clean_msg("transform_label zh", zh_label);
            assert_clean_msg("transform_label en", en_label);
            assert_ne!(zh_label, en_label, "transform label missing translation for {rule:?}");

            let zh_title = transforms::transform_title(rule, Locale::ZhCn);
            let en_title = transforms::transform_title(rule, Locale::EnUs);
            assert_clean_msg("transform_title zh", zh_title);
            assert_clean_msg("transform_title en", en_title);
            assert_ne!(zh_title, en_title, "transform title missing translation for {rule:?}");
        }

        for key in errors::ErrorMessageKey::ALL {
            let zh = errors::format_error(Locale::ZhCn, key, Some("sample-detail"));
            let en = errors::format_error(Locale::EnUs, key, Some("sample-detail"));
            assert_clean_msg("error zh", &zh);
            assert_clean_msg("error en", &en);
            assert!(!has_cjk(&en), "CJK leaked into error en {key:?}: {en}");
            assert_ne!(zh, en, "error message missing translation for {key:?}");

            let zh_no_detail = errors::format_error(Locale::ZhCn, key, None);
            let en_no_detail = errors::format_error(Locale::EnUs, key, None);
            assert_clean_msg("error zh none", &zh_no_detail);
            assert_clean_msg("error en none", &en_no_detail);
        }

        for locale in Locale::ALL {
            assert_clean_msg("just_now", time::just_now(locale));
            assert_clean_msg("minutes_ago", &time::minutes_ago(locale, 5));

            let samples = [
                toasts::ocr_indexed(locale, 42),
                toasts::share_qr_copied(locale),
                toasts::share_qr_copy_failed(locale, "busy"),
                toasts::unfavorited(locale),
                toasts::batch_unfavorited(locale, 3),
                toasts::already_all_favorited(locale),
                toasts::none_favorited(locale),
                toasts::batch_favorited(locale, 3),
                toasts::deleted(locale),
                toasts::deleted_many(locale, 3),
                toasts::undo_deleted(locale),
                toasts::restored_many(locale, 3),
                toasts::saved_edit(locale),
                toasts::saved_quick_note_favorite(locale),
                toasts::saved_quick_note(locale),
                toasts::tags_appended(locale, 2, 3, 0),
                toasts::tags_appended(locale, 2, 3, 1),
                toasts::merged_saved_favorite(locale, 2),
                toasts::no_mergeable_content(locale),
                toasts::merged_copied(locale, 2),
                toasts::copied_to_clipboard(locale),
                toasts::copied_plain_text(locale),
                toasts::restored_original(locale),
                toasts::transformed_and_copied(locale, "JSON"),
                toasts::transformed_and_pasted(locale, "JSON"),
                toasts::copied_transform_result(locale, "JSON"),
            ];
            for msg in samples {
                assert_clean_msg("toast", &msg);
                if locale == Locale::EnUs {
                    assert!(!has_cjk(&msg), "CJK leaked into EN toast: {msg}");
                }
            }
        }

        assert_ne!(time::just_now(Locale::ZhCn), time::just_now(Locale::EnUs));
        assert_ne!(
            time::minutes_ago(Locale::ZhCn, 5),
            time::minutes_ago(Locale::EnUs, 5)
        );
        assert_ne!(
            toasts::share_qr_copied(Locale::ZhCn),
            toasts::share_qr_copied(Locale::EnUs)
        );
        assert_ne!(
            toasts::deleted(Locale::ZhCn),
            toasts::deleted(Locale::EnUs)
        );
    }
}
