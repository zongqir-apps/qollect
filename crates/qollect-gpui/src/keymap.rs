use gpui_kit::{App, KeyBinding, actions};

pub const HUD_KEY_CONTEXT: &str = "QollectHud";
pub const HUD_SEARCH_SCOPE_CONTEXT: &str = "QollectHudSearch";
pub const HUD_SEARCH_EMPTY_CONTEXT: &str = "QollectHudSearch QollectHudSearchEmpty";
pub const HUD_PREVIEW_CONTEXT: &str = "QollectHudPreview";
pub const HUD_PREVIEW_FIND_CONTEXT: &str = "QollectPreviewFind";
pub const HUD_TAG_FILTER_CONTEXT: &str = "QollectTagFilter";
pub const HUD_QUICK_NOTE_CONTEXT: &str = "QollectQuickNote";
const HUD_NON_INPUT_CONTEXT: &str = "QollectHud && !Input";
const SEARCH_INPUT_CASCADE: &str = "QollectHudSearch > Input";
const SEARCH_EMPTY_INPUT_CASCADE: &str = "QollectHudSearchEmpty > Input";
const PREVIEW_INPUT_CASCADE: &str = "QollectHudPreview > Input";
const PREVIEW_FIND_INPUT_CASCADE: &str = "QollectPreviewFind > Input";
const TAG_FILTER_INPUT_CASCADE: &str = "QollectTagFilter > Input";
const QUICK_NOTE_INPUT_CASCADE: &str = "QollectQuickNote > Input";

actions!(
    qollect_hud,
    [
        HudMoveDown,
        HudMoveUp,
        HudMovePageDown,
        HudMovePageUp,
        HudMoveFirst,
        HudMoveLast,
        HudSelectDown,
        HudSelectUp,
        HudConfirmPaste,
        HudConfirmPlainPaste,
        HudCopyOnly,
        HudToggleSurface,
        HudTogglePreview,
        HudOpenPreview,
        HudClosePreview,
        HudFocusSearch,
        HudSmartEscape,
        HudSaveQuickNote,
        HudSelectAllCards,
        HudCycleQueueMode,
        HudConfirmMergePaste,
        HudToggleFavorite,
        HudDeleteCard,
        HudQuickNote,
        HudQuickTag,
        HudZoomIn,
        HudZoomOut,
        HudZoomReset,
        HudOpenSettings,
        HudToggleShortcutHelp,
        HudJumpToday,
        HudJumpYesterday,
        HudJumpLast7Days,
        HudJumpOlder,
        HudQuickPaste1, HudQuickPaste2, HudQuickPaste3,
        HudQuickPaste4, HudQuickPaste5, HudQuickPaste6,
        HudQuickPaste7, HudQuickPaste8, HudQuickPaste9,
        HudQuickPlainPaste1, HudQuickPlainPaste2, HudQuickPlainPaste3,
        HudQuickPlainPaste4, HudQuickPlainPaste5, HudQuickPlainPaste6,
        HudQuickPlainPaste7, HudQuickPlainPaste8, HudQuickPlainPaste9,
    ]
);

/// Register Qollect HUD keyboard bindings.
/// Must be called AFTER `gpui_kit::init(cx)` so Spotlight-style navigation bindings
/// (`ArrowDown`, `ArrowUp`, `Tab`, `Escape`, `F2`, `Alt+1..4`) inside `QollectHudSearch > Input`
/// take precedence over generic single-line input bindings while leaving text editing intact.
pub fn register_hud_keybindings(cx: &mut App) {
    let is_mac = cx.platform_info().is_mac();
    let select_all_chord = if is_mac { "cmd-a" } else { "ctrl-a" };
    let copy_chord = if is_mac { "cmd-c" } else { "ctrl-c" };
    let focus_search_chord = if is_mac { "cmd-f" } else { "ctrl-f" };
    let toggle_preview_chord = if is_mac { "cmd-o" } else { "ctrl-o" };
    let merge_paste_chord = if is_mac { "cmd-shift-m" } else { "ctrl-shift-m" };
    let open_settings_chord = if is_mac { "cmd-," } else { "ctrl-," };
    let quick_tag_chord = if is_mac { "cmd-t" } else { "ctrl-t" };
    let save_note_chord = if is_mac { "cmd-enter" } else { "ctrl-enter" };
    let zoom_in_eq_chord = if is_mac { "cmd-=" } else { "ctrl-=" };
    let zoom_in_plus_chord = if is_mac { "cmd-+" } else { "ctrl-+" };
    let zoom_out_chord = if is_mac { "cmd--" } else { "ctrl--" };
    let zoom_reset_chord = if is_mac { "cmd-0" } else { "ctrl-0" };

    let mut bindings = vec![
        // Quick Note / Modal bindings (`Ctrl+Enter` save/send, `Esc` dismiss)
        KeyBinding::new(save_note_chord, HudSaveQuickNote, Some(HUD_QUICK_NOTE_CONTEXT)),
        KeyBinding::new(save_note_chord, HudSaveQuickNote, Some(QUICK_NOTE_INPUT_CASCADE)),
        KeyBinding::new("escape", HudSmartEscape, Some(HUD_QUICK_NOTE_CONTEXT)),
        KeyBinding::new("escape", HudSmartEscape, Some(QUICK_NOTE_INPUT_CASCADE)),
        // Tag filter search box: Escape closes panel, Tab does NOT switch History/Collection surface
        KeyBinding::new("escape", HudSmartEscape, Some(HUD_TAG_FILTER_CONTEXT)),
        KeyBinding::new("escape", HudSmartEscape, Some(TAG_FILTER_INPUT_CASCADE)),
        // In-preview Ctrl+F find box: isolate from QollectHudPreview > Input so Enter/Delete stay native
        KeyBinding::new("escape", HudSmartEscape, Some(HUD_PREVIEW_FIND_CONTEXT)),
        KeyBinding::new("escape", HudSmartEscape, Some(PREVIEW_FIND_INPUT_CASCADE)),
        // Non-input-only editing/single-key bindings (never hijack text inputs, including empty search)
        KeyBinding::new("enter", HudConfirmPaste, Some(HUD_NON_INPUT_CONTEXT)),
        KeyBinding::new("shift-enter", HudConfirmPlainPaste, Some(HUD_NON_INPUT_CONTEXT)),
        KeyBinding::new("/", HudFocusSearch, Some(HUD_NON_INPUT_CONTEXT)),
        KeyBinding::new("?", HudToggleShortcutHelp, Some(HUD_NON_INPUT_CONTEXT)),
        KeyBinding::new("shift-/", HudToggleShortcutHelp, Some(HUD_NON_INPUT_CONTEXT)),
        // Preview drawer readonly Editor passthrough (keep Up/Down/Ctrl+C/Ctrl+A/Space native)
        KeyBinding::new("enter", HudConfirmPaste, Some(PREVIEW_INPUT_CASCADE)),
        KeyBinding::new("shift-enter", HudConfirmPlainPaste, Some(PREVIEW_INPUT_CASCADE)),
        KeyBinding::new("ctrl-n", HudMoveDown, Some(PREVIEW_INPUT_CASCADE)),
        KeyBinding::new("ctrl-j", HudMoveDown, Some(PREVIEW_INPUT_CASCADE)),
        KeyBinding::new("ctrl-p", HudMoveUp, Some(PREVIEW_INPUT_CASCADE)),
        KeyBinding::new("ctrl-k", HudMoveUp, Some(PREVIEW_INPUT_CASCADE)),
        KeyBinding::new("alt-f", HudToggleFavorite, Some(PREVIEW_INPUT_CASCADE)),
        KeyBinding::new("f2", HudQuickNote, Some(PREVIEW_INPUT_CASCADE)),
        KeyBinding::new("alt-t", HudQuickTag, Some(PREVIEW_INPUT_CASCADE)),
        KeyBinding::new(quick_tag_chord, HudQuickTag, Some(PREVIEW_INPUT_CASCADE)),
        KeyBinding::new("delete", HudDeleteCard, Some(PREVIEW_INPUT_CASCADE)),
    ];
    macro_rules! bind_non_input_and_empty_search { ($($c:expr => $a:ident),+ $(,)?) => { $(
        bindings.push(KeyBinding::new($c, $a, Some(HUD_NON_INPUT_CONTEXT)));
        bindings.push(KeyBinding::new($c, $a, Some(SEARCH_EMPTY_INPUT_CASCADE)));
    )+ }; }
    bind_non_input_and_empty_search!(
        copy_chord => HudCopyOnly,
        select_all_chord => HudSelectAllCards,
        "delete" => HudDeleteCard,
        "space" => HudTogglePreview,
        "home" => HudMoveFirst,
        "end" => HudMoveLast,
        "right" => HudOpenPreview,
        "left" => HudClosePreview,
    );
    macro_rules! bind_non_input_and_search { ($($c:expr => $a:ident),+ $(,)?) => { $(
        bindings.push(KeyBinding::new($c, $a, Some(HUD_NON_INPUT_CONTEXT)));
        bindings.push(KeyBinding::new($c, $a, Some(SEARCH_INPUT_CASCADE)));
    )+ }; }
    macro_rules! bind_hud_search_and_preview { ($($c:expr => $a:ident),+ $(,)?) => { $(
        bindings.push(KeyBinding::new($c, $a, Some(HUD_KEY_CONTEXT)));
        bindings.push(KeyBinding::new($c, $a, Some(SEARCH_INPUT_CASCADE)));
        bindings.push(KeyBinding::new($c, $a, Some(PREVIEW_INPUT_CASCADE)));
    )+ }; }
    // Shared root surface + Spotlight-style search passthrough bindings
    bind_non_input_and_search!(
        "down" => HudMoveDown, "ctrl-n" => HudMoveDown, "ctrl-j" => HudMoveDown,
        "up" => HudMoveUp, "ctrl-p" => HudMoveUp, "ctrl-k" => HudMoveUp,
        "pagedown" => HudMovePageDown, "pageup" => HudMovePageUp,
        "shift-down" => HudSelectDown, "shift-up" => HudSelectUp,
        "tab" => HudToggleSurface, "f2" => HudQuickNote,
        "alt-q" => HudCycleQueueMode, "alt-f" => HudToggleFavorite,
        merge_paste_chord => HudConfirmMergePaste,
        "alt-t" => HudQuickTag, quick_tag_chord => HudQuickTag,
        open_settings_chord => HudOpenSettings,
        "alt-1" => HudJumpToday, "alt-2" => HudJumpYesterday,
        "alt-3" => HudJumpLast7Days, "alt-4" => HudJumpOlder,
    );
    bind_hud_search_and_preview!(
        focus_search_chord => HudFocusSearch,
        toggle_preview_chord => HudTogglePreview,
        zoom_in_eq_chord => HudZoomIn,
        zoom_in_plus_chord => HudZoomIn,
        zoom_out_chord => HudZoomOut,
        zoom_reset_chord => HudZoomReset,
        "escape" => HudSmartEscape,
        "f1" => HudToggleShortcutHelp,
    );
    macro_rules! bind_qp { ($($c_win:literal, $c_mac:literal => $a:ident),+ $(,)?) => { $(
        let c = if is_mac { $c_mac } else { $c_win };
        bind_hud_search_and_preview!(c => $a);
    )+ }; }
    bind_qp!(
        "ctrl-1", "cmd-1" => HudQuickPaste1, "ctrl-2", "cmd-2" => HudQuickPaste2, "ctrl-3", "cmd-3" => HudQuickPaste3,
        "ctrl-4", "cmd-4" => HudQuickPaste4, "ctrl-5", "cmd-5" => HudQuickPaste5, "ctrl-6", "cmd-6" => HudQuickPaste6,
        "ctrl-7", "cmd-7" => HudQuickPaste7, "ctrl-8", "cmd-8" => HudQuickPaste8, "ctrl-9", "cmd-9" => HudQuickPaste9,
        "ctrl-shift-1", "cmd-shift-1" => HudQuickPlainPaste1, "ctrl-shift-2", "cmd-shift-2" => HudQuickPlainPaste2, "ctrl-shift-3", "cmd-shift-3" => HudQuickPlainPaste3,
        "ctrl-shift-4", "cmd-shift-4" => HudQuickPlainPaste4, "ctrl-shift-5", "cmd-shift-5" => HudQuickPlainPaste5, "ctrl-shift-6", "cmd-shift-6" => HudQuickPlainPaste6,
        "ctrl-shift-7", "cmd-shift-7" => HudQuickPlainPaste7, "ctrl-shift-8", "cmd-shift-8" => HudQuickPlainPaste8, "ctrl-shift-9", "cmd-shift-9" => HudQuickPlainPaste9
    );
    cx.bind_keys(bindings);
}
