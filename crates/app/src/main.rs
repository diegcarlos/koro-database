#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod advanced_tools;
mod app_view;
mod assets;
mod bridge;
mod components;
mod connection_dialog;
mod data_grid;
mod preferences_ui;
mod sql_editor;
mod structure_editor;
mod theme;
mod updater;
mod views;

use std::sync::Arc;

use gpui::{
    App, Bounds, TitlebarOptions, WindowBounds, WindowDecorations, WindowOptions, prelude::*, px,
    size,
};
use rust_dbeaver_core::{
    AppSettings, AppState, ConnectionsConfig, DriverRegistry, QueryHistoryConfig, SecretStore,
};
use rust_dbeaver_firebird::FirebirdDriver;
use rust_dbeaver_mssql::SqlServerDriver;
use rust_dbeaver_mysql::{MariaDbDriver, MySqlDriver};
use rust_dbeaver_oracle::OracleDriver;
use rust_dbeaver_postgres::PostgresDriver;
use rust_dbeaver_sqlite::SqliteDriver;
use rust_dbeaver_storage::{
    AppPaths, ConnectionsStore, HistoryStore, JsonConnectionsStore, JsonHistoryStore,
    JsonSessionStore, JsonSettingsStore, LocalSecretStore, SessionStore, SettingsStore,
};

use crate::actions::register_keybindings;
use crate::app_view::RootView;
use crate::assets::RemixAssets;
use crate::bridge::AsyncBridge;

/// Ponto de entrada da aplicação desktop KORO - Database Studio em GPUI.
fn main() {
    let paths = AppPaths::default_xdg();
    let scripts_dir = paths.scripts_dir();
    let exports_dir = paths.exports_dir();
    let settings_store = JsonSettingsStore::new(&paths);
    let connections_store = JsonConnectionsStore::new(&paths);
    let history_store = JsonHistoryStore::new(&paths);
    let session_store = JsonSessionStore::new(&paths);
    let secret_store: Arc<dyn SecretStore> = Arc::new(LocalSecretStore::new(&paths));

    let mut warnings = Vec::new();
    let settings = match settings_store.load() {
        Ok(loaded) => loaded,
        Err(err) => {
            warnings.push(err.to_string());
            AppSettings::default()
        }
    };
    let connections_config = match connections_store.load() {
        Ok(loaded) => loaded,
        Err(err) => {
            warnings.push(err.to_string());
            ConnectionsConfig::default()
        }
    };
    let history_config = match history_store.load() {
        Ok(loaded) => loaded,
        Err(err) => {
            warnings.push(err.to_string());
            QueryHistoryConfig::default()
        }
    };

    let keybindings_for_boot = settings.keybindings.clone();
    let restore_session = settings.general.restore_session_on_startup;

    let mut registry = DriverRegistry::new();
    registry.register(Arc::new(PostgresDriver));
    registry.register(Arc::new(MySqlDriver));
    registry.register(Arc::new(MariaDbDriver));
    registry.register(Arc::new(SqliteDriver));
    registry.register(Arc::new(FirebirdDriver));
    registry.register(Arc::new(SqlServerDriver));
    registry.register(Arc::new(OracleDriver));
    let drivers = registry.list();
    let bridge = Arc::new(AsyncBridge::new(
        Arc::new(registry),
        Arc::clone(&secret_store),
    ));
    let mut state = AppState::new(settings, drivers, connections_config, history_config);

    if restore_session {
        match session_store.load() {
            Ok(Some(snapshot)) => {
                state.restore_session_snapshot(snapshot);
            }
            Ok(None) => {}
            Err(err) => warnings.push(err.to_string()),
        }
    }

    gpui_platform::application()
        .with_assets(RemixAssets)
        .run(move |cx: &mut App| {
            let kb_warnings = register_keybindings(cx, &keybindings_for_boot);
            warnings.extend(kb_warnings);
            cx.activate(true);

            let bounds = Bounds::centered(None, size(px(1280.0), px(800.0)), cx);
            let task = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("KORO - Database Studio".into()),
                        appears_transparent: true,
                        traffic_light_position: None,
                    }),
                    app_id: Some("koro-database-studio".into()),
                    window_decorations: Some(WindowDecorations::Client),
                    focus: true,
                    show: true,
                    ..Default::default()
                },
                move |window, cx| {
                    cx.new(|cx| {
                        RootView::new(
                            state,
                            settings_store,
                            connections_store,
                            history_store,
                            session_store,
                            scripts_dir,
                            exports_dir,
                            secret_store,
                            bridge,
                            warnings,
                            window,
                            cx,
                        )
                    })
                },
            );

            cx.spawn(async move |_| {
                if let Err(err) = task.await {
                    eprintln!("Falha ao abrir janela GPUI: {err:?}");
                }
            })
            .detach();
        });
}
