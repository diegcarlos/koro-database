mod actions;
mod app_view;
mod assets;
mod bridge;
mod connection_dialog;
mod theme;

use std::sync::Arc;

use gpui::{
    App, Bounds, TitlebarOptions, WindowBounds, WindowDecorations, WindowOptions, prelude::*, px,
    size,
};
use rust_dbeaver_core::{AppSettings, AppState, ConnectionsConfig, DriverRegistry, SecretStore};
use rust_dbeaver_postgres::PostgresDriver;
use rust_dbeaver_storage::{
    AppPaths, ConnectionsStore, JsonConnectionsStore, JsonSettingsStore, LocalSecretStore,
    SettingsStore,
};

use crate::actions::register_keybindings;
use crate::app_view::RootView;
use crate::assets::RemixAssets;
use crate::bridge::AsyncBridge;

/// Ponto de entrada da aplicação desktop RustDBeaver em GPUI.
fn main() {
    let paths = AppPaths::default_xdg();
    let settings_store = JsonSettingsStore::new(&paths);
    let connections_store = JsonConnectionsStore::new(&paths);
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

    let mut registry = DriverRegistry::new();
    registry.register(Arc::new(PostgresDriver));
    let drivers = registry.list();
    let bridge = Arc::new(AsyncBridge::new(
        Arc::new(registry),
        Arc::clone(&secret_store),
    ));
    let state = AppState::new(settings, drivers, connections_config);

    gpui_platform::application()
        .with_assets(RemixAssets)
        .run(move |cx: &mut App| {
            register_keybindings(cx);
            cx.activate(true);

            let bounds = Bounds::centered(None, size(px(1280.0), px(800.0)), cx);
            let task = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("RustDBeaver".into()),
                        appears_transparent: false,
                        traffic_light_position: None,
                    }),
                    app_id: Some("rust-dbeaver".into()),
                    window_decorations: Some(WindowDecorations::Server),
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
