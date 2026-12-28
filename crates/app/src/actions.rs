use gpui::{Action, App, KeyBinding, actions};
use rust_dbeaver_core::KeybindingSettings;

actions!(
    rust_dbeaver,
    [
        ToggleCommandPalette,
        OpenPreferences,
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

fn bind_dynamic<A: Action>(
    cx: &App,
    keystrokes: &str,
    action: A,
    label: &str,
    out: &mut Vec<KeyBinding>,
    warnings: &mut Vec<String>,
) {
    match KeyBinding::load(keystrokes, Box::new(action), None, false, None, cx) {
        Ok(binding) => out.push(binding),
        Err(err) => warnings.push(format!(
            "Atalho inválido para '{label}' ('{keystrokes}'): {err}"
        )),
    }
}

/// Registra dinamicamente os atalhos globais configurados pelo usuário.
///
/// Retorna eventuais avisos caso alguma combinação customizada seja inválida.
pub fn register_keybindings(cx: &mut App, settings: &KeybindingSettings) -> Vec<String> {
    cx.clear_key_bindings();

    let mut bindings = Vec::new();
    let mut warnings = Vec::new();

    bind_dynamic(
        cx,
        &settings.get_or_default("toggle_command_palette"),
        ToggleCommandPalette,
        "toggle_command_palette",
        &mut bindings,
        &mut warnings,
    );
    bind_dynamic(
        cx,
        &settings.get_or_default("open_preferences"),
        OpenPreferences,
        "open_preferences",
        &mut bindings,
        &mut warnings,
    );
    bind_dynamic(
        cx,
        "escape",
        CloseOverlay,
        "close_overlay",
        &mut bindings,
        &mut warnings,
    );
    bind_dynamic(
        cx,
        &settings.get_or_default("toggle_sidebar"),
        ToggleSidebar,
        "toggle_sidebar",
        &mut bindings,
        &mut warnings,
    );
    bind_dynamic(
        cx,
        &settings.get_or_default("toggle_bottom_panel"),
        ToggleBottomPanel,
        "toggle_bottom_panel",
        &mut bindings,
        &mut warnings,
    );
    bind_dynamic(
        cx,
        &settings.get_or_default("toggle_theme"),
        ToggleTheme,
        "toggle_theme",
        &mut bindings,
        &mut warnings,
    );
    bind_dynamic(
        cx,
        &settings.get_or_default("new_sql_tab"),
        NewSqlTab,
        "new_sql_tab",
        &mut bindings,
        &mut warnings,
    );
    bind_dynamic(
        cx,
        &settings.get_or_default("close_active_tab"),
        CloseActiveTab,
        "close_active_tab",
        &mut bindings,
        &mut warnings,
    );
    bind_dynamic(
        cx,
        &settings.get_or_default("run_current_statement"),
        RunCurrentStatement,
        "run_current_statement",
        &mut bindings,
        &mut warnings,
    );
    bind_dynamic(
        cx,
        &settings.get_or_default("run_full_script"),
        RunFullScript,
        "run_full_script",
        &mut bindings,
        &mut warnings,
    );
    bind_dynamic(
        cx,
        &settings.get_or_default("format_sql"),
        FormatSql,
        "format_sql",
        &mut bindings,
        &mut warnings,
    );
    bind_dynamic(
        cx,
        &settings.get_or_default("toggle_comment"),
        ToggleComment,
        "toggle_comment",
        &mut bindings,
        &mut warnings,
    );
    bind_dynamic(
        cx,
        &settings.get_or_default("trigger_autocomplete"),
        TriggerAutocomplete,
        "trigger_autocomplete",
        &mut bindings,
        &mut warnings,
    );
    bind_dynamic(
        cx,
        &settings.get_or_default("save_sql_script"),
        SaveSqlScript,
        "save_sql_script",
        &mut bindings,
        &mut warnings,
    );
    bind_dynamic(
        cx,
        &settings.get_or_default("quit"),
        Quit,
        "quit",
        &mut bindings,
        &mut warnings,
    );

    cx.bind_keys(bindings);
    warnings
}
