//! Camada de persistência local do RustDBeaver.

pub mod paths;
pub mod settings_store;

pub use paths::AppPaths;
pub use settings_store::{JsonSettingsStore, SettingsStore};

#[cfg(test)]
mod tests {
    use std::fs;

    use rust_dbeaver_core::{AppSettings, BottomPanelTab, SIDEBAR_WIDTH_MAX, ThemeMode};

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
}
