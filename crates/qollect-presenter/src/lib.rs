pub mod actions;
pub mod app_runtime;
pub mod facade;
pub mod format;
pub mod model;
pub mod presenter;
pub mod settings;
pub mod transforms;

pub use actions::{PresenterAction, ShellEffect, UndoAction};
pub use app_runtime::{AppRuntime, StartupConfigSnapshot};
pub use facade::wait_either;
pub use qollect_core::core::safe_open::{FileEntryPreview, inspect_file_entries};
pub use format::{
    ColorSwatch, FileSummary, LinkSummary, QuickEntity, QuickEntityKind, TimelineBucket,
    TimelineTone, file_icon_for_ext,
};
pub use qollect_core::core::models::TagFacet;
pub use model::{
    CardViewModel, ContentTypeFilter, PasteQueueMode, PreviewViewModel, StreamFilterState,
    SurfaceMode, TimelineGroupOffsets, UiLayoutPrefs, ViewSnapshot, WindowDensity,
    extract_trailing_tag_prefix, extract_trailing_tag_prefix_with_known_tags,
    load_ui_layout_prefs, parse_inline_tag_query, save_ui_layout_prefs, update_ui_layout_prefs,
};
pub use presenter::{
    ClockFn, PreparedShareModal, PresenterEventBridge, QollectPresenter, SEARCH_DEBOUNCE_DELAY_MS,
};
pub use settings::{
    AiProviderKind, AiProviderProfileDto, AiSaveRequest, AiSettingsDto, BackupExportSummary,
    BackupImportSummary, CollectorSaveRequest, CollectorSettingsDto, CollectorSyncSummary,
    GeneralSettingsDto, OcrSettingsDto, SECRET_MASK_SENTINEL, SettingsPresenter, SettingsSnapshot,
    StorageSummaryDto, UpdateCheckResult, UpdateDownloadProgress, UpdateManifestDto,
};
pub use transforms::{
    apply_transform, resolve_matching_transforms, TransformCategory, TransformContext,
    TransformOption, TransformRuleId, ALL_TRANSFORM_RULES, MAX_TRANSFORM_MATCH_LENGTH,
};

#[cfg(test)]
mod tests;
