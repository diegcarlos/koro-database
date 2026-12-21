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
        Quit,
    ]
);

/// Registra os atalhos globais de teclado da Fase 1.
pub fn register_keybindings(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-shift-p", ToggleCommandPalette, None),
        KeyBinding::new("escape", CloseOverlay, None),
        KeyBinding::new("ctrl-b", ToggleSidebar, None),
        KeyBinding::new("ctrl-j", ToggleBottomPanel, None),
        KeyBinding::new("ctrl-shift-t", ToggleTheme, None),
        KeyBinding::new("ctrl-t", NewSqlTab, None),
        KeyBinding::new("ctrl-w", CloseActiveTab, None),
        KeyBinding::new("ctrl-q", Quit, None),
    ]);
}
