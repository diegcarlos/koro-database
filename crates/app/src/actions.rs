use gpui::{App, KeyBinding, actions};

actions!(
    rust_dbeaver,
    [
        ToggleCommandPalette,
        CloseOverlay,
        ToggleSidebar,
        ToggleBottomPanel,
        ToggleTheme,
        NewSqlTab,
        CloseActiveTab,
        ClearLogs,
        RunCurrentStatement,
        RunFullScript,
        FormatSql,
        ToggleComment,
        TriggerAutocomplete,
        SaveSqlScript,
        Quit,
    ]
);

/// Registra os atalhos globais de teclado das Fases 1–3.
pub fn register_keybindings(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-shift-p", ToggleCommandPalette, None),
        KeyBinding::new("escape", CloseOverlay, None),
        KeyBinding::new("ctrl-b", ToggleSidebar, None),
        KeyBinding::new("ctrl-j", ToggleBottomPanel, None),
        KeyBinding::new("ctrl-shift-t", ToggleTheme, None),
        KeyBinding::new("ctrl-t", NewSqlTab, None),
        KeyBinding::new("ctrl-w", CloseActiveTab, None),
        KeyBinding::new("ctrl-enter", RunCurrentStatement, None),
        KeyBinding::new("ctrl-shift-enter", RunFullScript, None),
        KeyBinding::new("ctrl-shift-f", FormatSql, None),
        KeyBinding::new("ctrl-/", ToggleComment, None),
        KeyBinding::new("ctrl-space", TriggerAutocomplete, None),
        KeyBinding::new("ctrl-s", SaveSqlScript, None),
        KeyBinding::new("ctrl-q", Quit, None),
    ]);
}
