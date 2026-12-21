//! Núcleo independente de UI do RustDBeaver.
//!
//! Este crate define contratos de drivers, capabilities, modelos de conexão e
//! metadados, configurações persistíveis e o estado puro da aplicação (`AppState`).
//! Por diretriz arquitetural, não possui nenhuma dependência de GPUI.

pub mod capabilities;
pub mod connection;
pub mod driver;
pub mod error;
pub mod metadata;
pub mod settings;
pub mod state;

pub use capabilities::DatabaseCapabilities;
pub use connection::{ConnectionFolder, ConnectionProfile, DriverKind, SshTunnelConfig, SslMode};
pub use driver::{DatabaseDriver, DriverDescriptor, DriverRegistry};
pub use error::CoreError;
pub use metadata::{MetadataNode, MetadataNodeKind};
pub use settings::{
    AppSettings, BOTTOM_PANEL_HEIGHT_MAX, BOTTOM_PANEL_HEIGHT_MIN, EDITOR_FONT_SIZE_MAX,
    EDITOR_FONT_SIZE_MIN, EditorSettings, LayoutSettings, SIDEBAR_WIDTH_MAX, SIDEBAR_WIDTH_MIN,
    ThemeMode,
};
pub use state::{AppState, BottomPanelTab, LogEntry, LogLevel, WorkspaceTab};

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    struct DummyDriver;

    impl DatabaseDriver for DummyDriver {
        fn id(&self) -> &'static str {
            "dummy"
        }

        fn kind(&self) -> DriverKind {
            DriverKind::Sqlite
        }

        fn display_name(&self) -> &'static str {
            "Dummy SQLite"
        }

        fn default_port(&self) -> Option<u16> {
            None
        }

        fn capabilities(&self) -> DatabaseCapabilities {
            DatabaseCapabilities {
                supports_transactions: true,
                ..Default::default()
            }
        }
    }

    #[test]
    fn settings_sanitize_clamps_invalid_values() {
        let mut settings = AppSettings::default();
        settings.layout.sidebar_width = 9999.0;
        settings.layout.bottom_panel_height = -10.0;
        settings.editor.font_size = 99;
        settings.editor.tab_size = 0;

        let sanitized = settings.sanitized();
        assert_eq!(sanitized.layout.sidebar_width, SIDEBAR_WIDTH_MAX);
        assert_eq!(sanitized.layout.bottom_panel_height, BOTTOM_PANEL_HEIGHT_MIN);
        assert_eq!(sanitized.editor.font_size, EDITOR_FONT_SIZE_MAX);
        assert_eq!(sanitized.editor.tab_size, EditorSettings::default().tab_size);
    }

    #[test]
    fn driver_registry_registers_and_lists_drivers() {
        let mut registry = DriverRegistry::new();
        registry.register(Arc::new(DummyDriver));

        assert!(registry.get("dummy").is_some());
        assert!(registry.get("missing").is_none());

        let list = registry.list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].display_name, "Dummy SQLite");
        assert!(list[0].capabilities.supports_transactions);
        assert!(!list[0].capabilities.supports_schemas);
    }

    #[test]
    fn app_state_manages_tabs_safely() {
        let mut state = AppState::new(AppSettings::default(), vec![]);
        assert_eq!(state.tabs.len(), 1);
        assert_eq!(state.active_tab_ref().unwrap().title(), "Boas-vindas");

        let idx1 = state.open_sql_tab();
        assert_eq!(idx1, 1);
        assert_eq!(state.active_tab_ref().unwrap().title(), "Script-1.sql");

        let idx2 = state.open_sql_tab();
        assert_eq!(idx2, 2);
        state.select_tab(1);
        assert_eq!(state.active_tab, 1);

        state.close_tab(0);
        assert_eq!(state.active_tab, 0);
        assert_eq!(state.active_tab_ref().unwrap().title(), "Script-1.sql");

        state.close_tab(0);
        state.close_tab(0);
        assert_eq!(state.tabs.len(), 1);
        assert_eq!(state.active_tab_ref().unwrap().title(), "Boas-vindas");
    }

    #[test]
    fn app_state_toggles_theme_and_panels_with_clamping() {
        let mut state = AppState::new(AppSettings::default(), vec![]);
        assert_eq!(state.settings.theme, ThemeMode::Dark);
        state.toggle_theme();
        assert_eq!(state.settings.theme, ThemeMode::Light);

        state.toggle_sidebar();
        assert!(!state.settings.layout.sidebar_visible);
        state.set_sidebar_width(50.0);
        assert_eq!(state.settings.layout.sidebar_width, SIDEBAR_WIDTH_MIN);

        state.toggle_bottom_panel();
        assert!(!state.settings.layout.bottom_panel_visible);
        state.select_bottom_tab(BottomPanelTab::Messages);
        assert!(state.settings.layout.bottom_panel_visible);
        assert_eq!(state.settings.layout.active_bottom_tab, BottomPanelTab::Messages);

        state.set_bottom_panel_height(1000.0);
        assert_eq!(state.settings.layout.bottom_panel_height, BOTTOM_PANEL_HEIGHT_MAX);
    }

    #[test]
    fn app_state_clears_and_records_logs() {
        let mut state = AppState::new(AppSettings::default(), vec![]);
        assert_eq!(state.logs.len(), 1);
        state.push_log(LogLevel::Warning, "test", "Aviso de teste");
        assert_eq!(state.logs.len(), 2);

        state.clear_logs();
        assert_eq!(state.logs.len(), 1);
        assert_eq!(state.logs[0].source, "logs");
    }
}
