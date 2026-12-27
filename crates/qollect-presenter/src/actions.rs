use serde::{Deserialize, Serialize};

use crate::format::TimelineBucket;
use crate::model::{ContentTypeFilter, PasteQueueMode, SurfaceMode, WindowDensity};
use crate::transforms::TransformRuleId;

/// Pure user/system intents dispatched from any thin UI shell (`GPUI`, `TUI`, or test harness)
/// into `QollectPresenter`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PresenterAction {
    /// Hydrate initial items, tags, and language from `qollect-core`.
    Initialize,
    /// Notification from OS hotkey / tray that the panel visibility changed.
    SetPanelVisible(bool),
    /// Switch between `Normal` (`800x600`) and `Mini` (`320x450`) density.
    SetWindowDensity(WindowDensity),
    /// Toggle `History <-> Collection` (`Tab` shortcut).
    ToggleSurfaceMode,
    /// Explicitly select `History` or `Collection`.
    SetSurfaceMode(SurfaceMode),
    /// Move keyboard focus down (`ArrowDown` / `Ctrl+N` / `Ctrl+J`).
    MoveFocusDown,
    /// Move keyboard focus up (`ArrowUp` / `Ctrl+P` / `Ctrl+K`).
    MoveFocusUp,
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
    /// Filter active stream by content type (`All`, `Text`, `Image`, `File`, `Link`, `Code`).
    SetTypeFilter(ContentTypeFilter),
    /// Toggle a tag filter on the active stream (`History` and `Collection` keep separate tag filters).
    ToggleTagFilter(String),
    /// Toggle `is_pinned` (`Workbench` pin filter) on the active stream.
    ToggleWorkbenchPinnedFilter,
    /// Reset active stream's search query and structured filters.
    ClearActiveFilters,
    /// Expand pagination window (`DEFAULT_PAGE_SIZE` increment up to `MAX_PAGE_LIMIT`).
    LoadMore,
    /// Toggle multi-select membership for an item ID (`Alt+Click` / checkbox).
    ToggleSelectItem(String),
    /// Select all currently loaded cards (`Ctrl+A`).
    SelectAllVisible,
    /// Clear multi-select / queue (`Esc` stage 1).
    ClearSelection,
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
    /// 1-click copy & paste of a quick-extracted entity (OTP code, meeting ID, URL, email).
    PasteQuickEntity { value: String },
    /// Toggle transformed preview display for the focused item (`None` resets to raw text).
    TogglePreviewTransform { rule_id: Option<TransformRuleId> },
    /// Apply a smart text transform against the full item body, copy to clipboard, and optionally auto-paste.
    ApplyTransformAndPaste {
        item_id: Option<String>,
        rule_id: TransformRuleId,
        paste_immediately: bool,
    },
    /// Toggle `Collection` favorite (`is_favorite`) on focused card or specific item ID.
    ToggleCollectionFavorite { item_id: Option<String> },
    /// Toggle `Workbench` pin (`is_pinned`) on focused card or specific item ID.
    ToggleWorkbenchPin { item_id: Option<String> },
    /// Delete focused item (or all `selected_ids` when multi-select is active).
    DeleteFocusedOrSelected,
    /// Create a standalone quick text note directly inside clipboard history.
    CreateQuickNote { content: String },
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
    /// Open quick note overlay (`F2`).
    RequestQuickNote,
    /// Open quick tag overlay (`T` / `Ctrl+T`).
    RequestQuickTag,
    /// Refresh current stream projection when `qollect-core` emits `CoreEvent::ClipboardChanged`.
    RefreshFromCore,
}

/// Declarative side-effects returned to the thin UI shell after state transitions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShellEffect {
    HideWindow,
    TriggerForegroundAutoPaste,
    ScrollToCardIndex(usize),
    FocusSearchInput,
    ScheduleSearchCommit { seq: u64, delay_ms: u64 },
    OpenQuickNoteOverlay { item_id: String },
    OpenQuickTagOverlay { item_ids: Vec<String> },
    ToastFeedback { message: String },
}
