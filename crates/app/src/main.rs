mod actions;
mod app_view;
mod assets;
mod theme;

use std::sync::Arc;

use gpui::{
    App, Bounds, TitlebarOptions, WindowBounds, WindowDecorations, WindowOptions, prelude::*, px,
    size,
};
use rust_dbeaver_core::{AppSettings, AppState, DriverRegistry};
use rust_dbeaver_postgres::PostgresDriver;
use rust_dbeaver_storage::{AppPaths, JsonSettingsStore, SettingsStore};

use crate::actions::register_keybindings;
use crate::app_view::RootView;
use crate::assets::RemixAssets;

/// Ponto de entrada da aplicação desktop RustDBeaver em GPUI.
fn main() {
    let paths = AppPaths::default_xdg();
    let settings_store = JsonSettingsStore::new(&paths);

    let (settings, load_warning) = match settings_store.load() {
        Ok(loaded) => (loaded, None),
        Err(err) => (AppSettings::default(), Some(err.to_string())),
    };

    let mut registry = DriverRegistry::new();
    registry.register(Arc::new(PostgresDriver));
    let state = AppState::new(settings, registry.list());

    gpui_platform::application()
        .with_assets(RemixAssets)
        .run(move |cx: &mut App| {
            register_keybindings(cx);
            cx.activate(true);

            let bounds = Bounds::centered(None, size(px(1240.0), px(780.0)), cx);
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
                    cx.new(|cx| RootView::new(state, settings_store, load_warning, window, cx))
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
