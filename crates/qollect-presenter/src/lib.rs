pub mod actions;
pub mod app_runtime;
pub mod error;
pub mod facade;
pub mod format;
pub mod i18n;
pub mod model;
pub mod ports;
pub mod presenter;
pub mod settings;
pub mod share_settings;
pub mod transforms;

pub use actions::{PresenterAction, ShellEffect, UndoAction};
pub use app_runtime::{AppRuntime, StartupConfigSnapshot};
pub use error::{PresenterError, PresenterResult};
pub use facade::{ResolvedDragData, wait_either, wait_event_or_watch};
pub use qollect_core::core::safe_open::{
    FileEntryPreview, ImageFileMeta, inspect_file_entries, probe_image_file_meta,
};
pub use format::{
    ColorSwatch, FileSummary, LinkSummary, QuickEntity, QuickEntityKind,
    TimelineBucket, TimelineTone, TimestampPreviewDetail, TimestampSourceKind, UrlPreviewDetail,
    UrlQueryParam, file_icon_for_ext, parse_timestamp_preview_detail,
    parse_url_preview_detail, split_search_highlight_spans,
};
pub use i18n::email::{
    EmailText, email_text, load_failed as email_load_failed, save_failed as email_save_failed,
    sent_to as email_sent_to, test_failed as email_test_failed,
};
pub use i18n::hud::{HudText, hud_text};
pub use i18n::preview::{
    PreviewCardText, link_clean_copy_label, link_expand_params_label, preview_card_text,
};
pub use i18n::settings::{SettingsText, settings_text};
pub use i18n::time::timeline_bucket_label;
pub use i18n::{Locale, patterns as i18n_patterns};
pub use qollect_core::core::models::TagFacet;
pub use qollect_core::email::{EmailRelayConfig, MASKED_EMAIL_PASSWORD};
pub use model::{
    CardViewModel, ContentTypeFilter, DEFAULT_UI_SCALE_PCT, PasteQueueMode, PreviewViewModel,
    StreamFilterState, SurfaceMode, TimelineGroupOffsets, UI_SCALE_PRESETS, UiLayoutPrefs,
    ViewSnapshot, extract_trailing_tag_prefix,
    extract_trailing_tag_prefix_with_known_tags, normalize_ui_scale_pct, parse_inline_tag_query,
    step_ui_scale_pct, UI_PREFS_CONFIG_KEY,
};
pub use ports::{
    DEEP_IDLE_MEMORY_TRIM_DELAY, DEFAULT_TOGGLE_SHORTCUT, IDLE_MEMORY_TRIM_DELAY,
    NoopSystemIntegrationPort, SystemIntegrationPort, WORKING_SET_EMPTY_IDLE_DELAY,
    build_merged_email_relay_config, cycle_smtp_encryption, split_email_recipients,
};
pub use presenter::{
    ClockFn, PreparedShareModal, PresenterEventBridge, QollectPresenter, SEARCH_DEBOUNCE_DELAY_MS,
};
pub use settings::{
    AiProviderKind, AiProviderProfileDto, AiSaveRequest, AiSettingsDto, BackupExportSummary,
    BackupImportSummary, CollectorSaveRequest, CollectorSettingsDto, CollectorSyncSummary,
    GeneralSettingsDto, OcrEngineKind, OcrSaveRequest, OcrSettingsDto, PlatformCapabilitiesDto,
    SECRET_MASK_SENTINEL, SettingsPresenter, SettingsSnapshot,
    StorageSummaryDto, UpdateCheckResult, UpdateDownloadProgress, UpdateManifestDto,
};
pub use share_settings::{ShareRelaySaveRequest, ShareRelaySettingsDto};
pub use transforms::{
    apply_transform, resolve_matching_transforms, TransformCategory, TransformContext,
    TransformOption, TransformRuleId, ALL_TRANSFORM_RULES, MAX_TRANSFORM_MATCH_LENGTH,
};

#[cfg(test)]
mod tests;
