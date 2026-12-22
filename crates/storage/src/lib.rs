//! Camada de persistência local do RustDBeaver.

pub mod connections_store;
pub mod history_store;
pub mod paths;
pub mod script_io;
pub mod secret_store;
pub mod session_store;
pub mod settings_store;
pub mod transfer_io;

pub use connections_store::{ConnectionsStore, JsonConnectionsStore};
pub use history_store::{HistoryStore, JsonHistoryStore};
pub use paths::AppPaths;
pub use script_io::{load_sql_script, save_sql_script};
pub use secret_store::LocalSecretStore;
pub use session_store::{JsonSessionStore, SessionStore};
pub use settings_store::{JsonSettingsStore, SettingsStore};
pub use transfer_io::{read_transfer_file, write_transfer_file};

#[cfg(test)]
mod tests {
    use std::fs;

    use rust_dbeaver_core::{
        AppSettings, BottomPanelTab, ConnectionProfile, ConnectionsConfig, QueryHistoryConfig,
        QueryHistoryEntry, SIDEBAR_WIDTH_MAX, SecretStore, ThemeMode,
    };
    use uuid::Uuid;

    use super::*;

    #[test]
    fn returns_default_when_settings_file_does_not_exist() {
        let dir = tempfile::tempdir().unwrap();
        let store = JsonSettingsStore::new(&AppPaths::from_root(dir.path().to_path_buf()));

        let loaded = store.load().unwrap();
        assert_eq!(loaded, AppSettings::default());
    }

    #[test]
    fn saves_and_reloads_settings_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let store = JsonSettingsStore::new(&AppPaths::from_root(dir.path().to_path_buf()));

        let mut settings = AppSettings::default();
        settings.theme = ThemeMode::Light;
        settings.layout.sidebar_visible = false;
        settings.layout.sidebar_width = 320.0;
        settings.layout.active_bottom_tab = BottomPanelTab::Messages;
        settings.editor.font_size = 16;

        store.save(&settings).unwrap();
        assert!(store.path().exists());
        assert!(!store.path().with_extension("json.tmp").exists());

        let reloaded = store.load().unwrap();
        assert_eq!(reloaded, settings);
    }

    #[test]
    fn sanitizes_out_of_range_values_on_load() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_root(dir.path().to_path_buf());
        let store = JsonSettingsStore::new(&paths);

        fs::write(
            paths.settings_file(),
            r#"{"layout":{"sidebar_width":9999.0}}"#,
        )
        .unwrap();

        let loaded = store.load().unwrap();
        assert_eq!(loaded.layout.sidebar_width, SIDEBAR_WIDTH_MAX);
    }

    #[test]
    fn returns_error_on_invalid_json() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_root(dir.path().to_path_buf());
        let store = JsonSettingsStore::new(&paths);

        fs::write(paths.settings_file(), "{ invalid json").unwrap();
        let result = store.load();
        assert!(result.is_err());
    }

    #[test]
    fn saves_exports_and_imports_connections_without_passwords() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_root(dir.path().to_path_buf());
        let store = JsonConnectionsStore::new(&paths);

        let mut profile = ConnectionProfile::new_postgres_default();
        profile.name = "Dev PG".into();
        let config = ConnectionsConfig {
            folders: vec![],
            profiles: vec![profile.clone()],
            history: vec![],
        };

        store.save(&config).unwrap();
        let loaded = store.load().unwrap();
        assert_eq!(loaded.profiles.len(), 1);
        assert_eq!(loaded.profiles[0].name, "Dev PG");

        let export_path = dir.path().join("exported.json");
        store.export_to_path(&config, &export_path).unwrap();
        let imported = store.import_from_path(&export_path).unwrap();
        assert_eq!(imported, config);
    }

    #[test]
    fn local_secret_store_roundtrip_and_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_root(dir.path().to_path_buf());
        let store = LocalSecretStore::new(&paths);
        let id = Uuid::new_v4();

        assert_eq!(store.get_password(id).unwrap(), None);
        store.set_password(id, "super-secret-pg").unwrap();
        assert_eq!(
            store.get_password(id).unwrap().as_deref(),
            Some("super-secret-pg")
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(store.path()).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        store.delete_password(id).unwrap();
        assert_eq!(store.get_password(id).unwrap(), None);
    }

    #[test]
    fn history_store_and_script_io_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_root(dir.path().to_path_buf());
        let hist_store = JsonHistoryStore::new(&paths);

        let config = QueryHistoryConfig {
            entries: vec![QueryHistoryEntry {
                id: Uuid::new_v4(),
                connection_id: None,
                connection_name: "Local".into(),
                sql: "SELECT 1;".into(),
                timestamp_unix: 1_700_000_000,
                elapsed_ms: 4,
                row_count: 1,
                success: true,
                error: None,
            }],
        };

        hist_store.save(&config).unwrap();
        let loaded = hist_store.load().unwrap();
        assert_eq!(loaded, config);

        let script_path = paths.scripts_dir().join("teste.sql");
        save_sql_script(&script_path, "SELECT now();").unwrap();
        let script_text = load_sql_script(&script_path).unwrap();
        assert_eq!(script_text, "SELECT now();");
    }

    #[test]
    fn transfer_io_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_root(dir.path().to_path_buf());
        let export_path = paths.exports_dir().join("users.csv");
        let content = "id,name\n1,Ada\n";

        write_transfer_file(&export_path, content).unwrap();
        assert!(export_path.exists());
        assert_eq!(read_transfer_file(&export_path).unwrap(), content);
    }

    #[test]
    fn session_store_roundtrip_and_clear() {
        use rust_dbeaver_core::{SavedTab, SessionSnapshot};

        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_root(dir.path().to_path_buf());
        let store = JsonSessionStore::new(&paths);

        assert!(store.load().unwrap().is_none());

        let snapshot = SessionSnapshot {
            tabs: vec![
                SavedTab::Welcome,
                SavedTab::SqlEditor {
                    title: "Script-1".into(),
                    content: "SELECT 1;".into(),
                    file_path: None,
                    connection_id: None,
                    cursor_line: 0,
                    cursor_col: 9,
                },
            ],
            active_tab: 1,
            selected_connection_id: None,
            saved_at_unix: 1_700_000_001,
        };

        store.save(&snapshot).unwrap();
        let loaded = store.load().unwrap().expect("sessão salva");
        assert_eq!(loaded, snapshot);

        store.clear().unwrap();
        assert!(store.load().unwrap().is_none());
    }
}
