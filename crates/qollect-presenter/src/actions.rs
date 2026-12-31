use qollect_core::email::EmailRelayConfig;
use serde::{Deserialize, Serialize};

use crate::format::TimelineBucket;
use crate::model::{ContentTypeFilter, PasteQueueMode, SurfaceMode, WindowDensity};
use crate::transforms::TransformRuleId;

fn default_auto_favorite() -> bool {
    true
}

/// Pure user/system intents dispatched from any thin UI shell (`GPUI`, `TUI`, or test harness)
/// into `QollectPresenter`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PresenterAction {
    /// Hydrate initial items, tags, and language from `qollect-core`.
    Initialize,
    /// Notification from OS hotkey / tray that the panel visibility changed.
    SetPanelVisible(bool),
    /// Notification from the UI shell that the preview drawer opened or closed.
    /// While closed, `↑/↓` navigation skips DB full-body reads and filesystem `stat` calls.
    SetPreviewOpen(bool),
    /// Switch between `Normal` (`420x540`) and `Mini` (`300x390`) density.
    SetWindowDensity(WindowDensity),
    /// Toggle `History <-> Collection` (`Tab` shortcut).
    ToggleSurfaceMode,
    /// Explicitly select `History` or `Collection`.
    SetSurfaceMode(SurfaceMode),
    /// Move keyboard focus down (`ArrowDown` / `Ctrl+N` / `Ctrl+J`).
    MoveFocusDown,
    /// Move keyboard focus up (`ArrowUp` / `Ctrl+P` / `Ctrl+K`).
    MoveFocusUp,
    /// Jump keyboard focus down by a page (`PageDown`).
    MoveFocusPageDown,
    /// Jump keyboard focus up by a page (`PageUp`).
    MoveFocusPageUp,
    /// Jump keyboard focus to the first visible card (`Home`).
    MoveFocusFirst,
    /// Jump keyboard focus to the last loaded card (`End`).
    MoveFocusLast,
    /// Extend contiguous keyboard selection downward (`Shift+Down`).
    ExtendSelectionDown,
    /// Extend contiguous keyboard selection upward (`Shift+Up`).
    ExtendSelectionUp,
    /// Focus a specific card index (mouse click or hover).
    FocusIndex(usize),
    /// Jump focus to the first item of a timeline bucket (`Alt+1..4` in `History` mode).
    JumpToTimelineBucket(TimelineBucket),
    /// Focus the search input (`/` shortcut).
    FocusSearchInput,
    /// Live keystroke in the search box (updates `input_query` immediately and schedules debounce).
    UpdateSearchInput(String),
    /// Execute debounced search only if `seq` matches the latest input generation.
    CommitDebouncedSearch { seq: u64 },
    /// Execute search immediately without waiting for debounce timer.
    SearchImmediate(String),
    /// Atomically commit search query and paste the top match (never swallows Enter during debounce).
    SearchAndConfirmPaste {
        query: String,
        plain_text_only: bool,
    },
    /// Filter active stream by content type (`All`, `Text`, `Image`, `File`, `Link`, `Code`).
    SetTypeFilter(ContentTypeFilter),
    /// Filter active stream by source application name (`None` clears source filter).
    SetSourceFilter(Option<String>),
    /// Toggle a tag filter on the active stream (`History` and `Collection` keep separate tag filters).
    ToggleTagFilter(String),
    /// Toggle tag filter matching mode between AND (intersection) and OR (union).
    ToggleTagMatchMode,
    /// Clear only selected tag filters without resetting search text or type filter.
    ClearTagFilters,
    /// Consume a trailing `#prefix` in search input and promote `tag` into `selected_tags`.
    ApplyInlineTagSuggestion { tag: String },
    /// Reset active stream's search query and structured filters.
    ClearActiveFilters,
    /// Expand pagination window (`DEFAULT_PAGE_SIZE` increment up to `MAX_PAGE_LIMIT`).
    LoadMore,
    /// Toggle multi-select membership for an item ID (`Ctrl+Click` / `Alt+Click` / checkbox).
    ToggleSelectItem(String),
    /// Select a contiguous range of items from the current focus/anchor to `item_id` (`Shift+Click`).
    SelectRangeTo { item_id: String },
    /// Select all currently loaded cards (`Ctrl+A`).
    SelectAllVisible,
    /// Clear multi-select / queue (`Esc` stage 1).
    ClearSelection,
    /// Manually trigger OCR recognition on an image item and refresh its preview.
    RecognizeItemOcr { item_id: String },
    /// Two-stage Escape key handler:
    /// 1) If multi-select is non-empty -> clear selection;
    /// 2) Else if search/filter is active -> clear active filters;
    /// 3) Else -> hide panel window.
    HandleEscape,
    /// Cycle sequential paste queue mode (`Off -> Fifo -> Lifo -> Off`).
    CyclePasteQueueMode,
    /// Explicitly set paste queue mode.
    SetPasteQueueMode(PasteQueueMode),
    /// Confirm paste (`Enter` / double-click):
    /// - If `queue_mode != Off` and `selected_ids` is non-empty: pops next queued item (FIFO/LIFO),
    ///   writes to clipboard, triggers foreground paste, and keeps panel ready (or hides when queue empties).
    /// - Else pastes focused item (or top card `index 0` if `focused_index` is `None`) and hides panel.
    ConfirmPaste { plain_text_only: bool },
    /// Merge all `selected_ids` with `separator` (default `"\n"`), copy as plain text, and paste.
    ConfirmMergeSelectedPaste { separator: Option<String> },
    /// Merge all `selected_ids` with `separator` (default `"\n\n"`) and copy WITHOUT hiding HUD.
    CopyMergedSelected { separator: Option<String> },
    /// Copy focused item (or merged selected items if multi-select >= 2) WITHOUT hiding HUD (`Ctrl+C`).
    CopyFocusedOrSelected,
    /// Remove a single entry from recent searches.
    RemoveRecentSearch(String),
    /// Clear all persisted recent searches.
    ClearRecentSearches,
    /// 1-click quick-extracted entity (OTP code, meeting ID, URL, email, swatch).
    /// When `auto_paste` is true and auto-paste is enabled, hides HUD and pastes into previous app.
    PasteQuickEntity {
        value: String,
        #[serde(default = "default_auto_favorite")]
        auto_paste: bool,
    },
    /// Toggle transformed preview display for the focused item (`None` resets to raw text).
    TogglePreviewTransform { rule_id: Option<TransformRuleId> },
    /// Preview a smart transform in-place and copy the converted result to clipboard without hiding HUD.
    PreviewAndCopyTransform { rule_id: TransformRuleId },
    /// Apply a smart text transform against the full item body, copy to clipboard, and optionally auto-paste.
    ApplyTransformAndPaste {
        item_id: Option<String>,
        rule_id: TransformRuleId,
        paste_immediately: bool,
    },
    /// Toggle `Collection` favorite (`is_favorite`) on focused card or specific item ID.
    ToggleCollectionFavorite { item_id: Option<String> },
    /// Pin a favorite item to the top of the Collection order (`favorite_order = 1`).
    PinFavoriteToTop { item_id: String },
    /// Copy a specific item to system clipboard without hiding the HUD or auto-pasting.
    CopyItemOnly {
        item_id: String,
        plain_text_only: bool,
    },
    /// Atomically copy a specific item by ID, hide HUD, and trigger auto-paste if enabled.
    /// Eliminates async races from dispatching `FocusIndex` + `ConfirmPaste` separately.
    QuickPasteById {
        item_id: String,
        plain_text_only: bool,
    },
    /// Instantly paste the Nth visible card (`Ctrl+1..9`, 0-based `index`) and hide HUD.
    QuickPasteVisibleIndex {
        index: usize,
        plain_text_only: bool,
    },
    /// Atomically open the Quick Note overlay for a specific item ID.
    OpenQuickNoteById { item_id: String },
    /// Atomically open the Quick Tag overlay for a specific item ID.
    OpenQuickTagById { item_id: String },
    /// Delete a specific item by ID (soft delete with Undo Toast).
    DeleteItem { item_id: String },
    /// Delete focused item (or all `selected_ids` when multi-select is active; soft delete with Undo Toast).
    DeleteFocusedOrSelected,
    /// Restore previously soft-deleted items (from Undo Toast).
    RestoreDeletedItems { item_ids: Vec<String> },
    /// Edit the original text body of an existing item in place.
    UpdateItemContent { item_id: String, content: String },
    /// [CORE MANDATORY FEATURE — DO NOT REMOVE] Send an item via intranet SMTP email relay.
    SendItemEmail {
        item_id: String,
        #[serde(default)]
        recipients: Vec<String>,
        custom_subject: Option<String>,
        body_note: Option<String>,
    },
    /// [CORE MANDATORY FEATURE — DO NOT REMOVE] Save intranet SMTP relay settings.
    SaveEmailRelayConfig { config: EmailRelayConfig },
    /// [CORE MANDATORY FEATURE — DO NOT REMOVE] Test intranet SMTP relay connectivity.
    TestEmailRelayConnection {
        config: EmailRelayConfig,
        test_recipient: Option<String>,
    },
    /// Prepare an offline QR code payload for a text/link/code item.
    ShareItem { item_id: String },
    /// Create a standalone quick text note directly inside clipboard history (defaults to auto-favorite).
    CreateQuickNote {
        content: String,
        #[serde(default)]
        card_bg: Option<String>,
        #[serde(default = "default_auto_favorite")]
        auto_favorite: bool,
    },
    /// Persist card background tint (`default` | `sand` | `mint` | `sky` | `rose` | `violet`) in `metadata.card_bg`.
    SetItemCardBackground {
        item_id: String,
        background_id: String,
    },
    /// Reveal an image or file item inside the OS file manager (`explorer /select,...` on Windows).
    RevealItemInFolder { item_id: String },
    /// Open a link URL or local file safely via `qollect_core::core::safe_open`.
    OpenItemTarget { item_id: String },
    /// Save or clear `user_note` on an item.
    UpdateItemNote {
        item_id: String,
        note: Option<String>,
    },
    /// Replace user tags on an item.
    SetItemTags {
        item_id: String,
        tags: Vec<String>,
    },
    /// Incrementally append tags to multiple items WITHOUT overwriting their existing tags or AI tags.
    BatchAddItemTags {
        item_ids: Vec<String>,
        tags: Vec<String>,
    },
    /// Batch set/unset `is_favorite` for multiple selected items.
    BatchSetFavorite {
        item_ids: Vec<String>,
        favorite: bool,
    },
    /// Merge selected items into a new favorite quick-note card without hiding the HUD.
    MergeSelectedAsQuickNote {
        separator: Option<String>,
    },
    /// Open quick note overlay (`F2`).
    RequestQuickNote,
    /// Open quick tag overlay (`T` / `Ctrl+T`).
    RequestQuickTag,
    /// Refresh current stream projection when `qollect-core` emits `CoreEvent::ClipboardChanged`.
    RefreshFromCore,
}

/// Action attached to a 4-second Undo Toast banner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum UndoAction {
    RestoreDeleted(Vec<String>),
    RestoreFavorite(Vec<String>),
}

/// Declarative side-effects returned to the thin UI shell after state transitions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShellEffect {
    HideWindow,
    TriggerForegroundAutoPaste,
    ScrollToCardIndex(usize),
    EnsureCardVisible(usize),
    FocusSearchInput,
    ScheduleSearchCommit { seq: u64, delay_ms: u64 },
    OpenQuickNoteOverlay { item_id: String },
    OpenQuickTagOverlay { item_ids: Vec<String> },
    ToastFeedback { message: String },
    UndoToast { message: String, undo: UndoAction },
}
