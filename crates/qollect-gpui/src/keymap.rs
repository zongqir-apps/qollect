use gpui_kit::{App, KeyBinding, actions};

pub const HUD_KEY_CONTEXT: &str = "QollectHud";
pub const HUD_SEARCH_SCOPE_CONTEXT: &str = "QollectHudSearch";
pub const HUD_TAG_FILTER_CONTEXT: &str = "QollectTagFilter";
pub const HUD_QUICK_NOTE_CONTEXT: &str = "QollectQuickNote";
const HUD_NON_INPUT_CONTEXT: &str = "QollectHud && !Input";
const SEARCH_INPUT_CASCADE: &str = "QollectHudSearch > Input";
const TAG_FILTER_INPUT_CASCADE: &str = "QollectTagFilter > Input";
const QUICK_NOTE_INPUT_CASCADE: &str = "QollectQuickNote > Input";

actions!(
    qollect_hud,
    [
        HudMoveDown,
        HudMoveUp,
        HudConfirmPaste,
        HudConfirmPlainPaste,
        HudCopyOnly,
        HudToggleSurface,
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
        HudToggleDensity,
        HudOpenSettings,
        HudToggleShortcutHelp,
        HudJumpToday,
        HudJumpYesterday,
        HudJumpLast7Days,
        HudJumpOlder,
        HudQuickPaste1, HudQuickPaste2, HudQuickPaste3,
        HudQuickPaste4, HudQuickPaste5, HudQuickPaste6,
        HudQuickPaste7, HudQuickPaste8, HudQuickPaste9,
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
    let toggle_mini_chord = if is_mac { "cmd-m" } else { "ctrl-m" };
    let merge_paste_chord = if is_mac { "cmd-shift-m" } else { "ctrl-shift-m" };
    let open_settings_chord = if is_mac { "cmd-," } else { "ctrl-," };
    let quick_tag_chord = if is_mac { "cmd-t" } else { "ctrl-t" };
    let save_note_chord = if is_mac { "cmd-enter" } else { "ctrl-enter" };

    let base_bindings = [
        // Quick Note / Modal bindings (`Ctrl+Enter` save/send, `Esc` dismiss)
        KeyBinding::new(save_note_chord, HudSaveQuickNote, Some(HUD_QUICK_NOTE_CONTEXT)),
        KeyBinding::new(save_note_chord, HudSaveQuickNote, Some(QUICK_NOTE_INPUT_CASCADE)),
        KeyBinding::new("escape", HudSmartEscape, Some(HUD_QUICK_NOTE_CONTEXT)),
        KeyBinding::new("escape", HudSmartEscape, Some(QUICK_NOTE_INPUT_CASCADE)),
        // Tag filter search box: Escape closes panel, Tab does NOT switch History/Collection surface
        KeyBinding::new("escape", HudSmartEscape, Some(HUD_TAG_FILTER_CONTEXT)),
        KeyBinding::new("escape", HudSmartEscape, Some(TAG_FILTER_INPUT_CASCADE)),
        // Root HUD surface bindings (single-char & editing keys guarded by `!Input` so text inputs never get hijacked)
        KeyBinding::new("down", HudMoveDown, Some(HUD_NON_INPUT_CONTEXT)),
        KeyBinding::new("ctrl-n", HudMoveDown, Some(HUD_NON_INPUT_CONTEXT)),
        KeyBinding::new("ctrl-j", HudMoveDown, Some(HUD_NON_INPUT_CONTEXT)),
        KeyBinding::new("up", HudMoveUp, Some(HUD_NON_INPUT_CONTEXT)),
        KeyBinding::new("ctrl-p", HudMoveUp, Some(HUD_NON_INPUT_CONTEXT)),
        KeyBinding::new("ctrl-k", HudMoveUp, Some(HUD_NON_INPUT_CONTEXT)),
        KeyBinding::new("enter", HudConfirmPaste, Some(HUD_NON_INPUT_CONTEXT)),
        KeyBinding::new("shift-enter", HudConfirmPlainPaste, Some(HUD_NON_INPUT_CONTEXT)),
        KeyBinding::new(copy_chord, HudCopyOnly, Some(HUD_NON_INPUT_CONTEXT)),
        KeyBinding::new("tab", HudToggleSurface, Some(HUD_NON_INPUT_CONTEXT)),
        KeyBinding::new("/", HudFocusSearch, Some(HUD_NON_INPUT_CONTEXT)),
        KeyBinding::new(focus_search_chord, HudFocusSearch, Some(HUD_KEY_CONTEXT)),
        KeyBinding::new(focus_search_chord, HudFocusSearch, Some(SEARCH_INPUT_CASCADE)),
        KeyBinding::new("escape", HudSmartEscape, Some(HUD_KEY_CONTEXT)),
        KeyBinding::new(select_all_chord, HudSelectAllCards, Some(HUD_NON_INPUT_CONTEXT)),
        KeyBinding::new("alt-q", HudCycleQueueMode, Some(HUD_NON_INPUT_CONTEXT)),
        KeyBinding::new(merge_paste_chord, HudConfirmMergePaste, Some(HUD_NON_INPUT_CONTEXT)),
        KeyBinding::new("alt-f", HudToggleFavorite, Some(HUD_NON_INPUT_CONTEXT)),
        KeyBinding::new("delete", HudDeleteCard, Some(HUD_NON_INPUT_CONTEXT)),
        KeyBinding::new("f2", HudQuickNote, Some(HUD_NON_INPUT_CONTEXT)),
        KeyBinding::new("alt-t", HudQuickTag, Some(HUD_NON_INPUT_CONTEXT)),
        KeyBinding::new(quick_tag_chord, HudQuickTag, Some(HUD_NON_INPUT_CONTEXT)),
        KeyBinding::new(toggle_mini_chord, HudToggleDensity, Some(HUD_NON_INPUT_CONTEXT)),
        KeyBinding::new("alt-d", HudToggleDensity, Some(HUD_NON_INPUT_CONTEXT)),
        KeyBinding::new(open_settings_chord, HudOpenSettings, Some(HUD_NON_INPUT_CONTEXT)),
        KeyBinding::new("?", HudToggleShortcutHelp, Some(HUD_NON_INPUT_CONTEXT)),
        KeyBinding::new("shift-/", HudToggleShortcutHelp, Some(HUD_NON_INPUT_CONTEXT)),
        KeyBinding::new("f1", HudToggleShortcutHelp, Some(HUD_KEY_CONTEXT)),
        KeyBinding::new("alt-1", HudJumpToday, Some(HUD_NON_INPUT_CONTEXT)),
        KeyBinding::new("alt-2", HudJumpYesterday, Some(HUD_NON_INPUT_CONTEXT)),
        KeyBinding::new("alt-3", HudJumpLast7Days, Some(HUD_NON_INPUT_CONTEXT)),
        KeyBinding::new("alt-4", HudJumpOlder, Some(HUD_NON_INPUT_CONTEXT)),
        // Spotlight-style passthrough while typing inside the HUD search input
        KeyBinding::new("down", HudMoveDown, Some(SEARCH_INPUT_CASCADE)),
        KeyBinding::new("ctrl-n", HudMoveDown, Some(SEARCH_INPUT_CASCADE)),
        KeyBinding::new("ctrl-j", HudMoveDown, Some(SEARCH_INPUT_CASCADE)),
        KeyBinding::new("up", HudMoveUp, Some(SEARCH_INPUT_CASCADE)),
        KeyBinding::new("ctrl-p", HudMoveUp, Some(SEARCH_INPUT_CASCADE)),
        KeyBinding::new("ctrl-k", HudMoveUp, Some(SEARCH_INPUT_CASCADE)),
        KeyBinding::new("tab", HudToggleSurface, Some(SEARCH_INPUT_CASCADE)),
        KeyBinding::new("escape", HudSmartEscape, Some(SEARCH_INPUT_CASCADE)),
        KeyBinding::new("f2", HudQuickNote, Some(SEARCH_INPUT_CASCADE)),
        KeyBinding::new("alt-q", HudCycleQueueMode, Some(SEARCH_INPUT_CASCADE)),
        KeyBinding::new("alt-f", HudToggleFavorite, Some(SEARCH_INPUT_CASCADE)),
        KeyBinding::new("alt-t", HudQuickTag, Some(SEARCH_INPUT_CASCADE)),
        KeyBinding::new(quick_tag_chord, HudQuickTag, Some(SEARCH_INPUT_CASCADE)),
        KeyBinding::new(toggle_mini_chord, HudToggleDensity, Some(SEARCH_INPUT_CASCADE)),
        KeyBinding::new("alt-d", HudToggleDensity, Some(SEARCH_INPUT_CASCADE)),
        KeyBinding::new(open_settings_chord, HudOpenSettings, Some(SEARCH_INPUT_CASCADE)),
        KeyBinding::new("f1", HudToggleShortcutHelp, Some(SEARCH_INPUT_CASCADE)),
        KeyBinding::new("alt-1", HudJumpToday, Some(SEARCH_INPUT_CASCADE)),
        KeyBinding::new("alt-2", HudJumpYesterday, Some(SEARCH_INPUT_CASCADE)),
        KeyBinding::new("alt-3", HudJumpLast7Days, Some(SEARCH_INPUT_CASCADE)),
        KeyBinding::new("alt-4", HudJumpOlder, Some(SEARCH_INPUT_CASCADE)),
    ];
    let mut bindings = base_bindings.to_vec();
    macro_rules! bind_qp { ($($c_win:literal, $c_mac:literal => $a:ident),+ $(,)?) => { $(
        let c = if is_mac { $c_mac } else { $c_win };
        bindings.push(KeyBinding::new(c, $a, Some(HUD_KEY_CONTEXT)));
        bindings.push(KeyBinding::new(c, $a, Some(SEARCH_INPUT_CASCADE)));
    )+ }; }
    bind_qp!(
        "ctrl-1", "cmd-1" => HudQuickPaste1, "ctrl-2", "cmd-2" => HudQuickPaste2, "ctrl-3", "cmd-3" => HudQuickPaste3,
        "ctrl-4", "cmd-4" => HudQuickPaste4, "ctrl-5", "cmd-5" => HudQuickPaste5, "ctrl-6", "cmd-6" => HudQuickPaste6,
        "ctrl-7", "cmd-7" => HudQuickPaste7, "ctrl-8", "cmd-8" => HudQuickPaste8, "ctrl-9", "cmd-9" => HudQuickPaste9
    );
    cx.bind_keys(bindings);
}
