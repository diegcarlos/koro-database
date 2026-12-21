use std::sync::Arc;

use gpui::{
    AnyElement, Context, FocusHandle, KeyDownEvent, MouseButton, MouseMoveEvent, MouseUpEvent,
    SharedString, Window, div, prelude::*, px,
};
use rust_dbeaver_core::{
    AppState, BottomPanelTab, ConnectionProfile, LogLevel, MetadataNode, MetadataNodeKind,
    MetadataPath, SecretStore, SslMode, ThemeMode, WorkspaceTab,
};
use rust_dbeaver_storage::{ConnectionsStore, JsonConnectionsStore, JsonSettingsStore, SettingsStore};
use uuid::Uuid;

use crate::actions::{
    ClearLogs, CloseActiveTab, CloseOverlay, NewSqlTab, Quit, ToggleBottomPanel,
    ToggleCommandPalette, ToggleSidebar, ToggleTheme,
};
use crate::assets::{IconName, icon};
use crate::bridge::AsyncBridge;
use crate::connection_dialog::{ConnectionDialogState, ConnectionField};
use crate::theme::ThemePalette;

/// Menus disponíveis na barra superior.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MenuKind {
    Arquivo,
    Exibir,
    BancoDeDados,
    Ferramentas,
    Ajuda,
}

impl MenuKind {
    const ALL: &'static [MenuKind] = &[
        Self::Arquivo,
        Self::Exibir,
        Self::BancoDeDados,
        Self::Ferramentas,
        Self::Ajuda,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Arquivo => "Arquivo",
            Self::Exibir => "Exibir",
            Self::BancoDeDados => "Banco de Dados",
            Self::Ferramentas => "Ferramentas",
            Self::Ajuda => "Ajuda",
        }
    }

    fn offset_x(self) -> f32 {
        match self {
            Self::Arquivo => 8.0,
            Self::Exibir => 72.0,
            Self::BancoDeDados => 132.0,
            Self::Ferramentas => 248.0,
            Self::Ajuda => 340.0,
        }
    }
}

/// Alvo atualmente sendo redimensionado via arraste de mouse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResizeTarget {
    Sidebar,
    BottomPanel,
}

/// Estado transitório de redimensionamento de um painel.
#[derive(Debug, Clone, Copy)]
struct ResizeState {
    target: ResizeTarget,
    start_pos: f32,
    start_size: f32,
}

/// Comandos executáveis via menus, toolbar, atalhos ou Command Palette.
#[derive(Debug, Clone, Copy)]
enum PaletteCommand {
    OpenCommandPalette,
    NewConnection,
    NewSqlTab,
    CloseActiveTab,
    ToggleSidebar,
    ToggleBottomPanel,
    ToggleTheme,
    ShowResults,
    ShowLogs,
    ShowMessages,
    ClearLogs,
    Quit,
}

struct MenuEntry {
    label: &'static str,
    shortcut: &'static str,
    icon_name: IconName,
    kind: MenuEntryAction,
}

enum MenuEntryAction {
    Command(PaletteCommand),
    FutureFeature { phase: &'static str, name: &'static str },
}

/// View raiz do aplicativo desktop em GPUI.
///
/// Apresenta o estado mantido em `AppState` e delega toda operação de rede,
/// autenticação e introspecção de metadados ao `AsyncBridge` (runtime Tokio).
pub struct RootView {
    state: AppState,
    settings_store: JsonSettingsStore,
    connections_store: JsonConnectionsStore,
    secret_store: Arc<dyn SecretStore>,
    bridge: Arc<AsyncBridge>,
    focus_handle: FocusHandle,
    open_menu: Option<MenuKind>,
    command_palette_open: bool,
    connection_dialog: Option<ConnectionDialogState>,
    filter_focused: bool,
    resize: Option<ResizeState>,
    persistence_status: SharedString,
}

impl RootView {
    /// Cria a view raiz, foca o container principal para atalhos e registra avisos iniciais.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        state: AppState,
        settings_store: JsonSettingsStore,
        connections_store: JsonConnectionsStore,
        secret_store: Arc<dyn SecretStore>,
        bridge: Arc<AsyncBridge>,
        load_warnings: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);

        let mut view = Self {
            state,
            settings_store,
            connections_store,
            secret_store,
            bridge,
            focus_handle,
            open_menu: None,
            command_palette_open: false,
            connection_dialog: None,
            filter_focused: false,
            resize: None,
            persistence_status: SharedString::from("Configurações sincronizadas"),
        };

        for warning in load_warnings {
            view.state.push_log(LogLevel::Warning, "storage", warning);
            view.persistence_status = SharedString::from("Aviso ao carregar dados locais");
        }

        view
    }

    fn persist_settings(&mut self) {
        match self.settings_store.save(&self.state.settings) {
            Ok(()) => self.persistence_status = SharedString::from("Configurações salvas"),
            Err(err) => {
                self.state
                    .push_log(LogLevel::Error, "storage", err.to_string());
                self.persistence_status = SharedString::from("Erro ao salvar configurações");
            }
        }
    }

    fn persist_connections(&mut self) {
        if let Err(err) = self.connections_store.save(&self.state.connections_config()) {
            self.state
                .push_log(LogLevel::Error, "storage", err.to_string());
            self.persistence_status = SharedString::from("Erro ao salvar conexões");
        } else {
            self.persistence_status = SharedString::from("Conexões salvas");
        }
    }

    fn open_new_connection_dialog(&mut self, cx: &mut Context<Self>) {
        self.open_menu = None;
        self.command_palette_open = false;
        self.filter_focused = false;
        self.connection_dialog = Some(ConnectionDialogState::new_postgres());
        cx.notify();
    }

    fn open_edit_connection_dialog(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let Some(profile) = self.state.connections.iter().find(|c| c.id == id).cloned() else {
            return;
        };
        let password = match self.secret_store.get_password(id) {
            Ok(pwd) => pwd,
            Err(err) => {
                self.state
                    .push_log(LogLevel::Warning, "security", err.to_string());
                None
            }
        };
        self.open_menu = None;
        self.command_palette_open = false;
        self.filter_focused = false;
        self.connection_dialog = Some(ConnectionDialogState::from_profile(&profile, password));
        cx.notify();
    }

    fn submit_connection_dialog(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.connection_dialog.clone() else {
            return;
        };
        match dialog.build_profile() {
            Ok(profile) => {
                let id = profile.id;
                if let Some(pwd) = dialog.password_opt() {
                    if let Err(err) = self.secret_store.set_password(id, &pwd) {
                        if let Some(d) = self.connection_dialog.as_mut() {
                            d.error_message = Some(err.to_string());
                        }
                        cx.notify();
                        return;
                    }
                } else {
                    let _ = self.secret_store.delete_password(id);
                }

                self.state.upsert_connection(profile);
                self.persist_connections();
                self.connection_dialog = None;
                cx.notify();
            }
            Err(msg) => {
                if let Some(d) = self.connection_dialog.as_mut() {
                    d.error_message = Some(msg);
                }
                cx.notify();
            }
        }
    }

    fn test_connection_from_dialog(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.connection_dialog.as_mut() else {
            return;
        };
        let profile = match dialog.build_profile() {
            Ok(p) => p,
            Err(msg) => {
                dialog.error_message = Some(msg);
                cx.notify();
                return;
            }
        };
        let password = dialog.password_opt();
        dialog.error_message = None;
        dialog.test_feedback = None;
        dialog.testing = true;

        let rx = self.bridge.test_connection(profile, password);
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(dialog) = this.connection_dialog.as_mut() {
                    dialog.testing = false;
                    match outcome {
                        Ok(Ok(res)) => {
                            let short_ver = res
                                .server_version
                                .split(',')
                                .next()
                                .unwrap_or(&res.server_version)
                                .to_string();
                            dialog.test_feedback = Some((
                                true,
                                format!("Conectado em {} ms · {}", res.elapsed_ms, short_ver),
                            ));
                            this.state.push_log(
                                LogLevel::Info,
                                "postgres",
                                format!("Teste bem-sucedido ({} ms): {short_ver}", res.elapsed_ms),
                            );
                        }
                        Ok(Err(err)) => {
                            dialog.test_feedback = Some((false, err.to_string()));
                            this.state
                                .push_log(LogLevel::Error, "postgres", format!("Teste falhou: {err}"));
                        }
                        Err(_) => {
                            dialog.test_feedback =
                                Some((false, "Falha interna no canal assíncrono.".into()));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn connect_profile(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if self.state.connecting_ids.contains(&id) {
            return;
        }
        let Some(profile) = self.state.connections.iter().find(|c| c.id == id).cloned() else {
            return;
        };

        self.state.mark_connecting(id);
        self.state.push_log(
            LogLevel::Info,
            "connections",
            format!("Conectando a '{}' ({})...", profile.name, profile.endpoint_label()),
        );
        let rx = self.bridge.connect(profile);
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(Ok((version, roots))) => {
                        let short_ver = version
                            .split(',')
                            .next()
                            .unwrap_or(&version)
                            .to_string();
                        this.state.mark_connected(id, short_ver.clone());
                        this.state.set_connection_roots(id, roots);
                        this.state
                            .record_connection_history(id, true, short_ver.clone());
                        this.state.push_log(
                            LogLevel::Info,
                            "connections",
                            format!("Conectado com sucesso: {short_ver}"),
                        );
                        this.persist_connections();
                    }
                    Ok(Err(err)) => {
                        this.state.mark_disconnected(id);
                        this.state
                            .record_connection_history(id, false, err.to_string());
                        this.state.push_log(
                            LogLevel::Error,
                            "connections",
                            format!("Falha ao conectar: {err}"),
                        );
                        this.state.select_bottom_tab(BottomPanelTab::Logs);
                        this.persist_connections();
                    }
                    Err(_) => {
                        this.state.mark_disconnected(id);
                        this.state.push_log(
                            LogLevel::Error,
                            "connections",
                            "Canal assíncrono encerrado inesperadamente.",
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn disconnect_profile(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let rx = self.bridge.disconnect(id);
        self.state.mark_disconnected(id);
        self.state
            .push_log(LogLevel::Info, "connections", "Conexão encerrada.");
        cx.notify();

        cx.spawn(async move |_this, _cx| {
            let _ = rx.await;
        })
        .detach();
    }

    fn delete_profile(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if self.state.connected_ids.contains(&id) {
            self.disconnect_profile(id, cx);
        }
        let _ = self.secret_store.delete_password(id);
        self.state.delete_connection(id);
        self.persist_connections();
        cx.notify();
    }

    fn duplicate_profile(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if let Some(copy) = self.state.duplicate_connection(id) {
            if let Ok(Some(pwd)) = self.secret_store.get_password(id) {
                let _ = self.secret_store.set_password(copy.id, &pwd);
            }
            self.persist_connections();
            cx.notify();
        }
    }

    fn refresh_connection_metadata(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if !self.state.connected_ids.contains(&id) {
            self.connect_profile(id, cx);
            return;
        }
        let rx = self.bridge.load_children(id, MetadataPath::Connection);
        self.state
            .push_log(LogLevel::Info, "navigator", "Atualizando metadados...");
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(Ok(roots)) => {
                        this.state.set_connection_roots(id, roots);
                        this.state
                            .push_log(LogLevel::Info, "navigator", "Metadados atualizados.");
                    }
                    Ok(Err(err)) => {
                        this.state.push_log(
                            LogLevel::Error,
                            "navigator",
                            format!("Erro ao atualizar metadados: {err}"),
                        );
                    }
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle_or_load_node(
        &mut self,
        connection_id: Uuid,
        node_id: String,
        path: MetadataPath,
        loaded: bool,
        loading: bool,
        cx: &mut Context<Self>,
    ) {
        if loading || matches!(path, MetadataPath::Leaf) {
            return;
        }
        if loaded {
            self.state.toggle_node_expanded(connection_id, &node_id);
            cx.notify();
            return;
        }

        self.state.set_node_loading(connection_id, &node_id, true);
        let rx = self.bridge.load_children(connection_id, path);
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(Ok(children)) => {
                        this.state
                            .set_node_children(connection_id, &node_id, children);
                    }
                    Ok(Err(err)) => {
                        this.state.set_node_loading(connection_id, &node_id, false);
                        this.state.push_log(
                            LogLevel::Error,
                            "navigator",
                            format!("Erro ao expandir nó: {err}"),
                        );
                        this.state.select_bottom_tab(BottomPanelTab::Logs);
                    }
                    Err(_) => {
                        this.state.set_node_loading(connection_id, &node_id, false);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let mods = &event.keystroke.modifiers;

        if self.connection_dialog.is_some() {
            if key == "escape" {
                self.connection_dialog = None;
                cx.notify();
                return;
            }
            if key == "tab" {
                if let Some(dialog) = self.connection_dialog.as_mut() {
                    dialog.active_field = if mods.shift {
                        dialog.active_field.prev()
                    } else {
                        dialog.active_field.next()
                    };
                }
                cx.notify();
                return;
            }
            if key == "enter" {
                self.submit_connection_dialog(cx);
                return;
            }
            if key == "backspace" {
                if let Some(dialog) = self.connection_dialog.as_mut() {
                    dialog.active_value_mut().pop();
                    dialog.error_message = None;
                }
                cx.notify();
                return;
            }
            if !mods.control
                && !mods.alt
                && !mods.platform
                && let Some(ch) = &event.keystroke.key_char
                && !ch.is_empty()
                && !ch.chars().any(|c| c.is_control())
            {
                if let Some(dialog) = self.connection_dialog.as_mut() {
                    if matches!(dialog.active_field, ConnectionField::Port | ConnectionField::Timeout)
                        && !ch.chars().all(|c| c.is_ascii_digit())
                    {
                        return;
                    }
                    dialog.active_value_mut().push_str(ch);
                    dialog.error_message = None;
                }
                cx.notify();
            }
            return;
        }

        if self.filter_focused {
            if key == "escape" {
                self.filter_focused = false;
                cx.notify();
                return;
            }
            if key == "backspace" {
                let mut current = self.state.navigator_filter.clone();
                current.pop();
                self.state.set_navigator_filter(current);
                cx.notify();
                return;
            }
            if !mods.control
                && !mods.alt
                && !mods.platform
                && let Some(ch) = &event.keystroke.key_char
                && !ch.is_empty()
                && !ch.chars().any(|c| c.is_control())
            {
                let mut current = self.state.navigator_filter.clone();
                current.push_str(ch);
                self.state.set_navigator_filter(current);
                cx.notify();
            }
        }
    }

    fn execute_command(&mut self, command: PaletteCommand, cx: &mut Context<Self>) {
        self.open_menu = None;
        self.command_palette_open = false;

        match command {
            PaletteCommand::OpenCommandPalette => {
                self.command_palette_open = true;
            }
            PaletteCommand::NewConnection => {
                self.open_new_connection_dialog(cx);
                return;
            }
            PaletteCommand::NewSqlTab => {
                self.state.open_sql_tab();
            }
            PaletteCommand::CloseActiveTab => {
                let active = self.state.active_tab;
                self.state.close_tab(active);
            }
            PaletteCommand::ToggleSidebar => {
                self.state.toggle_sidebar();
                self.persist_settings();
            }
            PaletteCommand::ToggleBottomPanel => {
                self.state.toggle_bottom_panel();
                self.persist_settings();
            }
            PaletteCommand::ToggleTheme => {
                self.state.toggle_theme();
                self.persist_settings();
            }
            PaletteCommand::ShowResults => {
                self.state.select_bottom_tab(BottomPanelTab::Results);
                self.persist_settings();
            }
            PaletteCommand::ShowLogs => {
                self.state.select_bottom_tab(BottomPanelTab::Logs);
                self.persist_settings();
            }
            PaletteCommand::ShowMessages => {
                self.state.select_bottom_tab(BottomPanelTab::Messages);
                self.persist_settings();
            }
            PaletteCommand::ClearLogs => {
                self.state.clear_logs();
            }
            PaletteCommand::Quit => {
                cx.quit();
            }
        }
        cx.notify();
    }

    fn notify_future_feature(
        &mut self,
        phase: &'static str,
        name: &'static str,
        cx: &mut Context<Self>,
    ) {
        self.open_menu = None;
        self.state.push_log(
            LogLevel::Warning,
            "roadmap",
            format!("Recurso '{name}' planejado para a {phase} (ainda não implementado)."),
        );
        self.state.select_bottom_tab(BottomPanelTab::Logs);
        cx.notify();
    }

    fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(resize) = self.resize else {
            return;
        };

        match resize.target {
            ResizeTarget::Sidebar => {
                let current_x: f32 = event.position.x.into();
                let delta = current_x - resize.start_pos;
                self.state.set_sidebar_width(resize.start_size + delta);
            }
            ResizeTarget::BottomPanel => {
                let current_y: f32 = event.position.y.into();
                let delta = resize.start_pos - current_y;
                self.state
                    .set_bottom_panel_height(resize.start_size + delta);
            }
        }
        cx.notify();
    }

    fn finish_resize(&mut self, cx: &mut Context<Self>) {
        if self.resize.take().is_some() {
            self.persist_settings();
            cx.notify();
        }
    }

    fn node_icon(kind: MetadataNodeKind) -> IconName {
        match kind {
            MetadataNodeKind::Connection | MetadataNodeKind::Database => IconName::Database,
            MetadataNodeKind::Schema | MetadataNodeKind::Folder => IconName::Folder,
            MetadataNodeKind::Table => IconName::Table,
            MetadataNodeKind::View | MetadataNodeKind::MaterializedView => IconName::Eye,
            MetadataNodeKind::Column | MetadataNodeKind::Sequence => IconName::ListOrdered,
            MetadataNodeKind::Index | MetadataNodeKind::Trigger => IconName::Flashlight,
            MetadataNodeKind::PrimaryKey | MetadataNodeKind::ForeignKey => IconName::Key,
            MetadataNodeKind::Constraint => IconName::Lock,
            MetadataNodeKind::Function | MetadataNodeKind::Procedure => IconName::Functions,
            MetadataNodeKind::Event => IconName::Flashlight,
            MetadataNodeKind::Role | MetadataNodeKind::User => IconName::User,
            MetadataNodeKind::Extension => IconName::Plug,
        }
    }

    fn render_metadata_node(
        &self,
        node: &MetadataNode,
        depth: usize,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let indent = px(10.0 + (depth as f32) * 14.0);
        let conn_id = node.connection_id;
        let node_id = node.id.clone();
        let node_path = node.path.clone();
        let loaded = node.loaded;
        let loading = node.loading;
        let expanded = node.expanded;
        let has_children = node.has_children;
        let name = node.name.clone();
        let detail = node.detail.clone();
        let kind_icon = Self::node_icon(node.kind);

        let chevron = if has_children {
            Some(if expanded {
                IconName::ArrowDown
            } else {
                IconName::ArrowRight
            })
        } else {
            None
        };

        let mut container = div().flex().flex_col().child(
            div()
                .id(SharedString::from(format!("node-{node_id}")))
                .pl(indent)
                .pr_2()
                .py(px(3.0))
                .rounded(px(4.0))
                .cursor_pointer()
                .hover(|h| h.bg(palette.surface_elevated))
                .flex()
                .items_center()
                .justify_between()
                .gap_1()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.filter_focused = false;
                    this.toggle_or_load_node(
                        conn_id,
                        node_id.clone(),
                        node_path.clone(),
                        loaded,
                        loading,
                        cx,
                    );
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .min_w_0()
                        .when_some(chevron, |s, ch| {
                            s.child(icon(ch, 12.0, palette.text_secondary))
                        })
                        .when(chevron.is_none(), |s| s.child(div().w(px(12.0))))
                        .child(icon(
                            kind_icon,
                            13.0,
                            match node.kind {
                                MetadataNodeKind::Database
                                | MetadataNodeKind::Table
                                | MetadataNodeKind::PrimaryKey => palette.primary,
                                MetadataNodeKind::ForeignKey => palette.warning,
                                _ => palette.text_secondary,
                            },
                        ))
                        .child(
                            div()
                                .text_xs()
                                .text_color(palette.text_primary)
                                .truncate()
                                .child(name),
                        ),
                )
                .when(loading, |s| {
                    s.child(
                        div()
                            .text_xs()
                            .text_color(palette.primary)
                            .child("Carregando..."),
                    )
                })
                .when(!loading && detail.is_some(), |s| {
                    s.child(
                        div()
                            .text_xs()
                            .text_color(palette.text_secondary)
                            .child(detail.unwrap_or_default()),
                    )
                }),
        );

        if expanded {
            if node.children.is_empty() && loaded {
                container = container.child(
                    div()
                        .pl(indent + px(26.0))
                        .py(px(2.0))
                        .text_xs()
                        .text_color(palette.text_secondary)
                        .child("(vazio)"),
                );
            } else {
                for child in &node.children {
                    container =
                        container.child(self.render_metadata_node(child, depth + 1, palette, cx));
                }
            }
        }

        container.into_any_element()
    }

    fn menu_entries(menu: MenuKind) -> Vec<MenuEntry> {
        match menu {
            MenuKind::Arquivo => vec![
                MenuEntry {
                    label: "Nova Conexão...",
                    shortcut: "",
                    icon_name: IconName::Database,
                    kind: MenuEntryAction::Command(PaletteCommand::NewConnection),
                },
                MenuEntry {
                    label: "Nova aba SQL",
                    shortcut: "Ctrl+T",
                    icon_name: IconName::FileCode,
                    kind: MenuEntryAction::Command(PaletteCommand::NewSqlTab),
                },
                MenuEntry {
                    label: "Fechar aba ativa",
                    shortcut: "Ctrl+W",
                    icon_name: IconName::Close,
                    kind: MenuEntryAction::Command(PaletteCommand::CloseActiveTab),
                },
                MenuEntry {
                    label: "Abrir arquivo SQL [Fase 3]",
                    shortcut: "",
                    icon_name: IconName::Folder,
                    kind: MenuEntryAction::FutureFeature {
                        phase: "Fase 3",
                        name: "Abrir arquivo SQL",
                    },
                },
                MenuEntry {
                    label: "Sair",
                    shortcut: "Ctrl+Q",
                    icon_name: IconName::Stop,
                    kind: MenuEntryAction::Command(PaletteCommand::Quit),
                },
            ],
            MenuKind::Exibir => vec![
                MenuEntry {
                    label: "Alternar Database Navigator",
                    shortcut: "Ctrl+B",
                    icon_name: IconName::LayoutLeft,
                    kind: MenuEntryAction::Command(PaletteCommand::ToggleSidebar),
                },
                MenuEntry {
                    label: "Alternar Painel Inferior",
                    shortcut: "Ctrl+J",
                    icon_name: IconName::LayoutBottom,
                    kind: MenuEntryAction::Command(PaletteCommand::ToggleBottomPanel),
                },
                MenuEntry {
                    label: "Alternar Tema Claro/Escuro",
                    shortcut: "Ctrl+Shift+T",
                    icon_name: IconName::Sun,
                    kind: MenuEntryAction::Command(PaletteCommand::ToggleTheme),
                },
                MenuEntry {
                    label: "Command Palette",
                    shortcut: "Ctrl+Shift+P",
                    icon_name: IconName::Command,
                    kind: MenuEntryAction::Command(PaletteCommand::OpenCommandPalette),
                },
            ],
            MenuKind::BancoDeDados => vec![
                MenuEntry {
                    label: "Nova Conexão PostgreSQL...",
                    shortcut: "",
                    icon_name: IconName::Database,
                    kind: MenuEntryAction::Command(PaletteCommand::NewConnection),
                },
                MenuEntry {
                    label: "Executar SQL [Fase 3]",
                    shortcut: "",
                    icon_name: IconName::Play,
                    kind: MenuEntryAction::FutureFeature {
                        phase: "Fase 3",
                        name: "Executar SQL",
                    },
                },
                MenuEntry {
                    label: "Editor de Estrutura DDL [Fase 5]",
                    shortcut: "",
                    icon_name: IconName::Table,
                    kind: MenuEntryAction::FutureFeature {
                        phase: "Fase 5",
                        name: "Editor de Estrutura DDL",
                    },
                },
            ],
            MenuKind::Ferramentas => vec![
                MenuEntry {
                    label: "Ver Resultados",
                    shortcut: "",
                    icon_name: IconName::Table,
                    kind: MenuEntryAction::Command(PaletteCommand::ShowResults),
                },
                MenuEntry {
                    label: "Ver Logs",
                    shortcut: "",
                    icon_name: IconName::TerminalBox,
                    kind: MenuEntryAction::Command(PaletteCommand::ShowLogs),
                },
                MenuEntry {
                    label: "Ver Mensagens",
                    shortcut: "",
                    icon_name: IconName::Message,
                    kind: MenuEntryAction::Command(PaletteCommand::ShowMessages),
                },
                MenuEntry {
                    label: "Limpar Logs",
                    shortcut: "",
                    icon_name: IconName::DeleteBin,
                    kind: MenuEntryAction::Command(PaletteCommand::ClearLogs),
                },
                MenuEntry {
                    label: "Data Transfer [Fase 6]",
                    shortcut: "",
                    icon_name: IconName::Refresh,
                    kind: MenuEntryAction::FutureFeature {
                        phase: "Fase 6",
                        name: "Data Transfer",
                    },
                },
            ],
            MenuKind::Ajuda => vec![MenuEntry {
                label: "Preferências [Fase 7]",
                shortcut: "",
                icon_name: IconName::Settings,
                kind: MenuEntryAction::FutureFeature {
                    phase: "Fase 7",
                    name: "Tela completa de Preferências",
                },
            }],
        }
    }

    fn render_menu_bar(&self, palette: &ThemePalette, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .h(px(28.0))
            .w_full()
            .bg(palette.surface)
            .border_b_1()
            .border_color(palette.border)
            .px_2()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .children(MenuKind::ALL.iter().copied().map(|menu| {
                        let is_open = self.open_menu == Some(menu);
                        div()
                            .id(SharedString::from(format!("menu-{}", menu.label())))
                            .px_2()
                            .py(px(3.0))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .text_xs()
                            .text_color(if is_open {
                                palette.text_on_primary
                            } else {
                                palette.text_primary
                            })
                            .when(is_open, |s| s.bg(palette.primary))
                            .when(!is_open, |s| s.hover(|h| h.bg(palette.surface_elevated)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.filter_focused = false;
                                this.open_menu = if this.open_menu == Some(menu) {
                                    None
                                } else {
                                    Some(menu)
                                };
                                this.command_palette_open = false;
                                cx.notify();
                            }))
                            .child(menu.label())
                    })),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .pr_2()
                    .child(icon(IconName::Database, 13.0, palette.primary))
                    .child(
                        div()
                            .text_xs()
                            .text_color(palette.text_secondary)
                            .child("RustDBeaver · Fase 2"),
                    ),
            )
    }

    fn render_toolbar(&self, palette: &ThemePalette, cx: &mut Context<Self>) -> impl IntoElement {
        let is_dark = self.state.settings.theme == ThemeMode::Dark;
        let sidebar_on = self.state.settings.layout.sidebar_visible;
        let bottom_on = self.state.settings.layout.bottom_panel_visible;

        div()
            .h(px(40.0))
            .w_full()
            .bg(palette.surface_elevated)
            .border_b_1()
            .border_color(palette.border)
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("tb-new-conn")
                            .px_2()
                            .py_1()
                            .rounded(px(5.0))
                            .bg(palette.primary)
                            .hover(|h| h.bg(palette.primary_hover))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_1()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.execute_command(PaletteCommand::NewConnection, cx);
                            }))
                            .child(icon(IconName::Plug, 14.0, palette.text_on_primary))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_on_primary)
                                    .child("Nova Conexão"),
                            ),
                    )
                    .child(
                        div()
                            .id("tb-new-sql")
                            .px_2()
                            .py_1()
                            .rounded(px(5.0))
                            .border_1()
                            .border_color(palette.border)
                            .bg(palette.surface)
                            .hover(|h| h.border_color(palette.primary))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_1()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.execute_command(PaletteCommand::NewSqlTab, cx);
                            }))
                            .child(icon(IconName::Add, 14.0, palette.primary))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child("Novo SQL"),
                            ),
                    )
                    .child(
                        div()
                            .id("tb-toggle-sidebar")
                            .px_2()
                            .py_1()
                            .rounded(px(5.0))
                            .border_1()
                            .border_color(if sidebar_on {
                                palette.primary
                            } else {
                                palette.border
                            })
                            .bg(if sidebar_on {
                                palette.primary_tint(0.14).into()
                            } else {
                                palette.surface
                            })
                            .hover(|h| h.bg(palette.subtle_hover()))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_1()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.execute_command(PaletteCommand::ToggleSidebar, cx);
                            }))
                            .child(icon(
                                IconName::LayoutLeft,
                                14.0,
                                if sidebar_on {
                                    palette.primary
                                } else {
                                    palette.text_secondary
                                },
                            ))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child("Navigator"),
                            ),
                    )
                    .child(
                        div()
                            .id("tb-toggle-bottom")
                            .px_2()
                            .py_1()
                            .rounded(px(5.0))
                            .border_1()
                            .border_color(if bottom_on {
                                palette.primary
                            } else {
                                palette.border
                            })
                            .bg(if bottom_on {
                                palette.primary_tint(0.14).into()
                            } else {
                                palette.surface
                            })
                            .hover(|h| h.bg(palette.subtle_hover()))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_1()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.execute_command(PaletteCommand::ToggleBottomPanel, cx);
                            }))
                            .child(icon(
                                IconName::LayoutBottom,
                                14.0,
                                if bottom_on {
                                    palette.primary
                                } else {
                                    palette.text_secondary
                                },
                            ))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child("Painel"),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("tb-command-palette")
                            .px_2()
                            .py_1()
                            .rounded(px(5.0))
                            .border_1()
                            .border_color(palette.border)
                            .bg(palette.surface)
                            .hover(|h| h.border_color(palette.primary))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_2()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_menu = None;
                                this.filter_focused = false;
                                this.command_palette_open = !this.command_palette_open;
                                cx.notify();
                            }))
                            .child(icon(IconName::Search, 13.0, palette.text_secondary))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child("Comandos"),
                            )
                            .child(
                                div()
                                    .px_1()
                                    .rounded(px(3.0))
                                    .bg(palette.surface_elevated)
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child("Ctrl+Shift+P"),
                            ),
                    )
                    .child(
                        div()
                            .id("tb-theme")
                            .px_2()
                            .py_1()
                            .rounded(px(5.0))
                            .border_1()
                            .border_color(palette.border)
                            .bg(palette.surface)
                            .hover(|h| h.border_color(palette.primary))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_1()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.execute_command(PaletteCommand::ToggleTheme, cx);
                            }))
                            .child(icon(
                                if is_dark {
                                    IconName::Sun
                                } else {
                                    IconName::Moon
                                },
                                14.0,
                                palette.primary,
                            ))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child(if is_dark { "Claro" } else { "Escuro" }),
                            ),
                    ),
            )
    }

    fn render_sidebar(&self, palette: &ThemePalette, cx: &mut Context<Self>) -> impl IntoElement {
        let width = self.state.settings.layout.sidebar_width;
        let filtered: Vec<ConnectionProfile> = self
            .state
            .filtered_connections()
            .into_iter()
            .cloned()
            .collect();
        let fav_only = self.state.navigator_favorites_only;
        let filter_text = self.state.navigator_filter.clone();

        div()
            .w(px(width))
            .h_full()
            .flex_shrink_0()
            .bg(palette.surface)
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(32.0))
                    .px_3()
                    .border_b_1()
                    .border_color(palette.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .text_color(palette.text_secondary)
                            .child("DATABASE NAVIGATOR"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .id("sb-add-conn")
                                    .p(px(2.0))
                                    .rounded(px(4.0))
                                    .cursor_pointer()
                                    .hover(|h| h.bg(palette.surface_elevated))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_new_connection_dialog(cx);
                                    }))
                                    .child(icon(IconName::Add, 13.0, palette.primary)),
                            )
                            .child(
                                div()
                                    .id("sb-refresh")
                                    .p(px(2.0))
                                    .rounded(px(4.0))
                                    .cursor_pointer()
                                    .hover(|h| h.bg(palette.surface_elevated))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(id) = this.state.selected_connection_id {
                                            this.refresh_connection_metadata(id, cx);
                                        } else {
                                            this.state.push_log(
                                                LogLevel::Info,
                                                "navigator",
                                                "Conecte-se a um banco para atualizar metadados.",
                                            );
                                            cx.notify();
                                        }
                                    }))
                                    .child(icon(IconName::Refresh, 13.0, palette.text_secondary)),
                            ),
                    ),
            )
            // Barra de busca e filtro de favoritos
            .child(
                div()
                    .px_2()
                    .py_2()
                    .border_b_1()
                    .border_color(palette.border)
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .id("sb-filter-input")
                            .flex_1()
                            .h(px(26.0))
                            .px_2()
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(if self.filter_focused {
                                palette.primary
                            } else {
                                palette.border
                            })
                            .bg(palette.background)
                            .cursor_text()
                            .flex()
                            .items_center()
                            .gap_1()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.filter_focused = true;
                                cx.notify();
                            }))
                            .child(icon(IconName::Search, 12.0, palette.text_secondary))
                            .child(
                                div()
                                    .text_xs()
                                    .truncate()
                                    .text_color(if filter_text.is_empty() {
                                        palette.text_secondary
                                    } else {
                                        palette.text_primary
                                    })
                                    .child(if filter_text.is_empty() {
                                        "Filtrar conexões...".to_string()
                                    } else {
                                        filter_text
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .id("sb-filter-fav")
                            .h(px(26.0))
                            .w(px(26.0))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(if fav_only {
                                palette.primary
                            } else {
                                palette.border
                            })
                            .bg(if fav_only {
                                palette.primary_tint(0.14).into()
                            } else {
                                palette.background
                            })
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.state.toggle_favorites_only();
                                cx.notify();
                            }))
                            .child(icon(
                                if fav_only {
                                    IconName::StarFill
                                } else {
                                    IconName::Star
                                },
                                13.0,
                                if fav_only {
                                    palette.primary
                                } else {
                                    palette.text_secondary
                                },
                            )),
                    ),
            )
            // Lista de conexões + árvore lazy
            .child(
                div()
                    .id("sidebar-scroll")
                    .flex_1()
                    .p_2()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .overflow_y_scroll()
                    .when(filtered.is_empty(), |s| {
                        s.child(
                            div()
                                .p_3()
                                .rounded(px(6.0))
                                .border_1()
                                .border_color(palette.border)
                                .bg(palette.background)
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(icon(IconName::Filter, 13.0, palette.primary))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(palette.text_primary)
                                                .child(if self.state.connections.is_empty() {
                                                    "Nenhuma conexão salva"
                                                } else {
                                                    "Nenhum resultado para o filtro"
                                                }),
                                        ),
                                )
                                .when(self.state.connections.is_empty(), |b| {
                                    b.child(
                                        div()
                                            .id("sb-empty-new-conn")
                                            .px_2()
                                            .py_1()
                                            .rounded(px(4.0))
                                            .bg(palette.primary)
                                            .hover(|h| h.bg(palette.primary_hover))
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .gap_1()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.open_new_connection_dialog(cx);
                                            }))
                                            .child(icon(
                                                IconName::Add,
                                                12.0,
                                                palette.text_on_primary,
                                            ))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(palette.text_on_primary)
                                                    .child("Criar Conexão PostgreSQL"),
                                            ),
                                    )
                                }),
                        )
                    })
                    .children(filtered.into_iter().map(|conn| {
                        let id = conn.id;
                        let is_connected = self.state.connected_ids.contains(&id);
                        let is_connecting = self.state.connecting_ids.contains(&id);
                        let is_fav = conn.favorite;
                        let roots = self
                            .state
                            .navigator_trees
                            .get(&id)
                            .cloned()
                            .unwrap_or_default();

                        div()
                            .rounded(px(6.0))
                            .border_1()
                            .border_color(if is_connected {
                                palette.primary
                            } else {
                                palette.border
                            })
                            .bg(palette.background)
                            .p_2()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_1()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .min_w_0()
                                            .child(icon(
                                                IconName::Database,
                                                14.0,
                                                if is_connected {
                                                    palette.success
                                                } else if is_connecting {
                                                    palette.warning
                                                } else {
                                                    palette.text_secondary
                                                },
                                            ))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(palette.text_primary)
                                                    .truncate()
                                                    .child(conn.name.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!("fav-{id}")))
                                                    .p(px(2.0))
                                                    .rounded(px(3.0))
                                                    .cursor_pointer()
                                                    .hover(|h| h.bg(palette.surface_elevated))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.state.toggle_favorite_connection(id);
                                                        this.persist_connections();
                                                        cx.notify();
                                                    }))
                                                    .child(icon(
                                                        if is_fav {
                                                            IconName::StarFill
                                                        } else {
                                                            IconName::Star
                                                        },
                                                        12.0,
                                                        if is_fav {
                                                            palette.primary
                                                        } else {
                                                            palette.text_secondary
                                                        },
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!("conn-toggle-{id}")))
                                                    .p(px(2.0))
                                                    .rounded(px(3.0))
                                                    .cursor_pointer()
                                                    .hover(|h| h.bg(palette.surface_elevated))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        if is_connected {
                                                            this.disconnect_profile(id, cx);
                                                        } else {
                                                            this.connect_profile(id, cx);
                                                        }
                                                    }))
                                                    .child(icon(
                                                        if is_connected {
                                                            IconName::Plug2
                                                        } else {
                                                            IconName::Plug
                                                        },
                                                        12.0,
                                                        if is_connected {
                                                            palette.error
                                                        } else {
                                                            palette.success
                                                        },
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!("edit-{id}")))
                                                    .p(px(2.0))
                                                    .rounded(px(3.0))
                                                    .cursor_pointer()
                                                    .hover(|h| h.bg(palette.surface_elevated))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.open_edit_connection_dialog(id, cx);
                                                    }))
                                                    .child(icon(
                                                        IconName::Edit,
                                                        12.0,
                                                        palette.text_secondary,
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!("dup-{id}")))
                                                    .p(px(2.0))
                                                    .rounded(px(3.0))
                                                    .cursor_pointer()
                                                    .hover(|h| h.bg(palette.surface_elevated))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.duplicate_profile(id, cx);
                                                    }))
                                                    .child(icon(
                                                        IconName::FileCopy,
                                                        12.0,
                                                        palette.text_secondary,
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!("del-{id}")))
                                                    .p(px(2.0))
                                                    .rounded(px(3.0))
                                                    .cursor_pointer()
                                                    .hover(|h| h.bg(palette.surface_elevated))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.delete_profile(id, cx);
                                                    }))
                                                    .child(icon(
                                                        IconName::DeleteBin,
                                                        12.0,
                                                        palette.error,
                                                    )),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child(conn.endpoint_label())
                                    .child(if is_connecting {
                                        "Conectando..."
                                    } else if is_connected {
                                        "Online"
                                    } else {
                                        "Offline"
                                    }),
                            )
                            .when(is_connected && !roots.is_empty(), |s| {
                                s.child(
                                    div()
                                        .pt_1()
                                        .border_t_1()
                                        .border_color(palette.border)
                                        .flex()
                                        .flex_col()
                                        .children(
                                            roots
                                                .iter()
                                                .map(|n| self.render_metadata_node(n, 0, palette, cx)),
                                        ),
                                )
                            })
                    })),
            )
    }

    fn render_sidebar_handle(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id("resize-sidebar")
            .w(px(4.0))
            .h_full()
            .flex_shrink_0()
            .bg(palette.border)
            .hover(|h| h.bg(palette.primary))
            .cursor_col_resize()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                    this.resize = Some(ResizeState {
                        target: ResizeTarget::Sidebar,
                        start_pos: event.position.x.into(),
                        start_size: this.state.settings.layout.sidebar_width,
                    });
                    cx.notify();
                }),
            )
    }

    fn render_tabs_bar(&self, palette: &ThemePalette, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .h(px(34.0))
            .w_full()
            .bg(palette.surface)
            .border_b_1()
            .border_color(palette.border)
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .h_full()
                    .children(self.state.tabs.iter().enumerate().map(|(idx, tab)| {
                        let is_active = idx == self.state.active_tab;
                        let title = tab.title().to_string();
                        let tab_icon = match tab {
                            WorkspaceTab::Welcome => IconName::Database,
                            WorkspaceTab::SqlEditor { .. } => IconName::FileCode,
                        };
                        div()
                            .id(SharedString::from(format!("ws-tab-{idx}")))
                            .h_full()
                            .px_3()
                            .flex()
                            .items_center()
                            .gap_2()
                            .cursor_pointer()
                            .border_r_1()
                            .border_color(palette.border)
                            .when(is_active, |s| {
                                s.bg(palette.background)
                                    .border_t_2()
                                    .border_color(palette.primary)
                            })
                            .when(!is_active, |s| s.hover(|h| h.bg(palette.surface_elevated)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.state.select_tab(idx);
                                cx.notify();
                            }))
                            .child(icon(
                                tab_icon,
                                13.0,
                                if is_active {
                                    palette.primary
                                } else {
                                    palette.text_secondary
                                },
                            ))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(if is_active {
                                        palette.text_primary
                                    } else {
                                        palette.text_secondary
                                    })
                                    .child(title),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("ws-tab-close-{idx}")))
                                    .p(px(2.0))
                                    .rounded(px(3.0))
                                    .hover(|h| h.bg(palette.surface_elevated))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.state.close_tab(idx);
                                        cx.notify();
                                    }))
                                    .child(icon(IconName::Close, 12.0, palette.text_secondary)),
                            )
                    })),
            )
            .child(
                div()
                    .id("ws-tab-add")
                    .mr_2()
                    .p_1()
                    .rounded(px(4.0))
                    .cursor_pointer()
                    .hover(|h| h.bg(palette.surface_elevated))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.execute_command(PaletteCommand::NewSqlTab, cx);
                    }))
                    .child(icon(IconName::Add, 14.0, palette.text_secondary)),
            )
    }

    fn render_active_tab_content(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        match self.state.active_tab_ref() {
            Some(WorkspaceTab::SqlEditor { title, .. }) => div()
                .flex_1()
                .w_full()
                .bg(palette.background)
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .pb_2()
                        .border_b_1()
                        .border_color(palette.border)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(icon(IconName::FileCode, 15.0, palette.primary))
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(palette.text_primary)
                                        .child(title.clone()),
                                ),
                        )
                        .child(
                            div()
                                .id("sql-run-placeholder")
                                .px_2()
                                .py_1()
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(palette.border)
                                .bg(palette.surface_elevated)
                                .cursor_pointer()
                                .hover(|h| h.border_color(palette.primary))
                                .flex()
                                .items_center()
                                .gap_1()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.notify_future_feature(
                                        "Fase 3",
                                        "Execução de consultas SQL",
                                        cx,
                                    );
                                }))
                                .child(icon(IconName::Play, 13.0, palette.primary))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.text_secondary)
                                        .child("Executar [Fase 3]"),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .p_4()
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(palette.border)
                        .bg(palette.surface)
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .text_color(palette.text_primary)
                                .child("Aba SQL pronta para o editor nativo"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(palette.text_secondary)
                                .child(
                                    "O editor de texto real com syntax highlighting, autocomplete, execução assíncrona e histórico de queries será implementado na Fase 3.",
                                ),
                        ),
                )
                .into_any_element(),
            _ => self.render_welcome_content(palette, cx).into_any_element(),
        }
    }

    fn render_welcome_content(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let shortcuts = [
            ("Ctrl+Shift+P", "Abrir Command Palette"),
            ("Ctrl+T", "Nova aba SQL"),
            ("Ctrl+W", "Fechar aba ativa"),
            ("Ctrl+B", "Alternar Database Navigator"),
            ("Ctrl+J", "Alternar Painel Inferior"),
            ("Ctrl+Shift+T", "Alternar Tema Claro/Escuro"),
            ("Esc", "Fechar menu, modal ou Command Palette"),
            ("Ctrl+Q", "Encerrar aplicação"),
        ];

        div()
            .id("welcome-scroll")
            .flex_1()
            .w_full()
            .bg(palette.background)
            .p_6()
            .flex()
            .flex_col()
            .gap_5()
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .p_2()
                            .rounded(px(8.0))
                            .bg(if self.state.settings.theme == ThemeMode::Light {
                                palette.primary_soft.into()
                            } else {
                                palette.primary_tint(0.14)
                            })
                            .border_1()
                            .border_color(palette.primary)
                            .child(icon(IconName::Database, 22.0, palette.primary)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_lg()
                                    .text_color(palette.text_primary)
                                    .child("RustDBeaver — Conexões e PostgreSQL (Fase 2)"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child(format!(
                                        "{} conexão(ões) salva(s) · {} ativa(s) · {} driver(s) registrado(s)",
                                        self.state.connections.len(),
                                        self.state.connected_ids.len(),
                                        self.state.drivers.len(),
                                    )),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .p_4()
                            .rounded(px(8.0))
                            .border_1()
                            .border_color(palette.border)
                            .bg(palette.surface)
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.primary)
                                    .child("AÇÕES RÁPIDAS"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap_2()
                                    .child(
                                        div()
                                            .id("welcome-new-conn")
                                            .px_3()
                                            .py_1()
                                            .rounded(px(5.0))
                                            .bg(palette.primary)
                                            .hover(|h| h.bg(palette.primary_hover))
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(palette.text_on_primary)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.open_new_connection_dialog(cx);
                                            }))
                                            .child("Nova Conexão PostgreSQL"),
                                    )
                                    .child(
                                        div()
                                            .id("welcome-new-sql")
                                            .px_3()
                                            .py_1()
                                            .rounded(px(5.0))
                                            .border_1()
                                            .border_color(palette.border)
                                            .bg(palette.surface_elevated)
                                            .hover(|h| h.border_color(palette.primary))
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(palette.text_primary)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.execute_command(PaletteCommand::NewSqlTab, cx);
                                            }))
                                            .child("Abrir aba SQL"),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .p_4()
                            .rounded(px(8.0))
                            .border_1()
                            .border_color(palette.border)
                            .bg(palette.surface)
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.primary)
                                    .child("DRIVERS REGISTRADOS"),
                            )
                            .children(self.state.drivers.iter().map(|d| {
                                div()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child(format!(
                                        "{} ({}) — {}",
                                        d.display_name,
                                        d.default_port
                                            .map(|p| format!("porta {p}"))
                                            .unwrap_or_else(|| "local".into()),
                                        d.capabilities.enabled_labels().join(", ")
                                    ))
                            })),
                    ),
            )
            .child(
                div()
                    .p_4()
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(palette.border)
                    .bg(palette.surface)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(palette.primary)
                            .child("ATALHOS DE TECLADO"),
                    )
                    .children(shortcuts.iter().map(|(key, desc)| {
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .py(px(2.0))
                            .border_b_1()
                            .border_color(palette.surface_elevated)
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child(*desc),
                            )
                            .child(
                                div()
                                    .px_2()
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .bg(palette.surface_elevated)
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child(*key),
                            )
                    })),
            )
    }

    fn render_bottom_handle(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id("resize-bottom")
            .h(px(4.0))
            .w_full()
            .flex_shrink_0()
            .bg(palette.border)
            .hover(|h| h.bg(palette.primary))
            .cursor_row_resize()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                    this.resize = Some(ResizeState {
                        target: ResizeTarget::BottomPanel,
                        start_pos: event.position.y.into(),
                        start_size: this.state.settings.layout.bottom_panel_height,
                    });
                    cx.notify();
                }),
            )
    }

    fn render_bottom_panel(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let height = self.state.settings.layout.bottom_panel_height;
        let active_tab = self.state.settings.layout.active_bottom_tab;
        let tabs = [
            (BottomPanelTab::Results, IconName::Table),
            (BottomPanelTab::Logs, IconName::TerminalBox),
            (BottomPanelTab::Messages, IconName::Message),
        ];

        div()
            .h(px(height))
            .w_full()
            .flex_shrink_0()
            .bg(palette.surface)
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(30.0))
                    .px_2()
                    .border_b_1()
                    .border_color(palette.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .h_full()
                            .gap_1()
                            .children(tabs.iter().map(|(tab, tab_icon)| {
                                let selected = *tab == active_tab;
                                let tab_value = *tab;
                                div()
                                    .id(SharedString::from(format!("bp-{}", tab.label())))
                                    .h_full()
                                    .px_2()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .cursor_pointer()
                                    .when(selected, |s| {
                                        s.border_b_2().border_color(palette.primary)
                                    })
                                    .hover(|h| h.bg(palette.surface_elevated))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.state.select_bottom_tab(tab_value);
                                        this.persist_settings();
                                        cx.notify();
                                    }))
                                    .child(icon(
                                        *tab_icon,
                                        13.0,
                                        if selected {
                                            palette.primary
                                        } else {
                                            palette.text_secondary
                                        },
                                    ))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(if selected {
                                                palette.text_primary
                                            } else {
                                                palette.text_secondary
                                            })
                                            .child(tab.label()),
                                    )
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .when(active_tab == BottomPanelTab::Logs, |s| {
                                s.child(
                                    div()
                                        .id("bp-clear-logs")
                                        .px_2()
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .cursor_pointer()
                                        .hover(|h| h.bg(palette.surface_elevated))
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.execute_command(PaletteCommand::ClearLogs, cx);
                                        }))
                                        .child(icon(
                                            IconName::DeleteBin,
                                            12.0,
                                            palette.text_secondary,
                                        ))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(palette.text_secondary)
                                                .child("Limpar"),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .id("bp-close")
                                    .p(px(2.0))
                                    .rounded(px(4.0))
                                    .cursor_pointer()
                                    .hover(|h| h.bg(palette.surface_elevated))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.execute_command(PaletteCommand::ToggleBottomPanel, cx);
                                    }))
                                    .child(icon(IconName::Close, 13.0, palette.text_secondary)),
                            ),
                    ),
            )
            .child(
                div()
                    .id("bottom-panel-scroll")
                    .flex_1()
                    .p_3()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(match active_tab {
                        BottomPanelTab::Results => div()
                            .text_xs()
                            .text_color(palette.text_secondary)
                            .child(
                                "Nenhum resultado ainda. O Data Grid virtualizado e a execução SQL chegam nas Fases 3 e 4.",
                            ),
                        BottomPanelTab::Messages => div()
                            .text_xs()
                            .text_color(palette.text_secondary)
                            .child(
                                "Sem mensagens do servidor. Notices e mensagens SQL serão exibidos aqui na Fase 3.",
                            ),
                        BottomPanelTab::Logs => div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .children(self.state.logs.iter().map(|entry| {
                                let level_color = match entry.level {
                                    LogLevel::Info => palette.success,
                                    LogLevel::Warning => palette.warning,
                                    LogLevel::Error => palette.error,
                                };
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .text_xs()
                                    .child(
                                        div()
                                            .text_color(palette.text_secondary)
                                            .child(format!("#{}", entry.sequence)),
                                    )
                                    .child(
                                        div()
                                            .text_color(level_color)
                                            .child(entry.level.label()),
                                    )
                                    .child(
                                        div()
                                            .text_color(palette.primary)
                                            .child(format!("[{}]", entry.source)),
                                    )
                                    .child(
                                        div()
                                            .text_color(palette.text_primary)
                                            .child(entry.message.clone()),
                                    )
                            })),
                    }),
            )
    }

    fn render_status_bar(&self, palette: &ThemePalette, cx: &mut Context<Self>) -> impl IntoElement {
        let active_title = self
            .state
            .active_tab_ref()
            .map(|t| t.title().to_string())
            .unwrap_or_default();

        div()
            .h(px(24.0))
            .w_full()
            .bg(palette.surface_elevated)
            .border_t_1()
            .border_color(palette.border)
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .text_xs()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().text_color(palette.text_primary).child(active_title))
                    .child(
                        div()
                            .text_color(palette.text_secondary)
                            .child(format!(
                                "{} conexão(ões) ativa(s)",
                                self.state.connected_ids.len()
                            )),
                    )
                    .child(
                        div()
                            .text_color(palette.text_secondary)
                            .child(self.persistence_status.clone()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .text_color(palette.text_secondary)
                            .child("Ctrl+Shift+P: Comandos"),
                    )
                    .child(
                        div()
                            .id("status-theme")
                            .cursor_pointer()
                            .text_color(palette.primary)
                            .hover(|h| h.text_color(palette.primary_hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.execute_command(PaletteCommand::ToggleTheme, cx);
                            }))
                            .child(format!("Tema: {}", self.state.settings.theme.label())),
                    ),
            )
    }

    fn render_open_menu_overlay(
        &self,
        menu: MenuKind,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let entries = Self::menu_entries(menu);

        div()
            .absolute()
            .top(px(28.0))
            .left_0()
            .right_0()
            .bottom_0()
            .id("menu-backdrop")
            .on_click(cx.listener(|this, _, _, cx| {
                this.open_menu = None;
                cx.notify();
            }))
            .child(
                div()
                    .absolute()
                    .top(px(2.0))
                    .left(px(menu.offset_x()))
                    .w(px(270.0))
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(palette.border)
                    .bg(palette.surface_elevated)
                    .p_1()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(entries.into_iter().enumerate().map(|(idx, entry)| {
                        let action = entry.kind;
                        let is_future = matches!(action, MenuEntryAction::FutureFeature { .. });
                        div()
                            .id(SharedString::from(format!("menu-item-{idx}")))
                            .px_2()
                            .py(px(6.0))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .hover(|h| h.bg(palette.primary_tint(0.16)))
                            .flex()
                            .items_center()
                            .justify_between()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                match action {
                                    MenuEntryAction::Command(cmd) => this.execute_command(cmd, cx),
                                    MenuEntryAction::FutureFeature { phase, name } => {
                                        this.notify_future_feature(phase, name, cx)
                                    }
                                }
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(icon(
                                        entry.icon_name,
                                        14.0,
                                        if is_future {
                                            palette.text_secondary
                                        } else {
                                            palette.primary
                                        },
                                    ))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(if is_future {
                                                palette.text_secondary
                                            } else {
                                                palette.text_primary
                                            })
                                            .child(entry.label),
                                    ),
                            )
                            .when(!entry.shortcut.is_empty(), |s| {
                                s.child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.text_secondary)
                                        .child(entry.shortcut),
                                )
                            })
                    })),
            )
    }

    fn render_command_palette(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let commands = [
            (
                "Nova Conexão PostgreSQL",
                "",
                IconName::Plug,
                PaletteCommand::NewConnection,
            ),
            ("Nova aba SQL", "Ctrl+T", IconName::FileCode, PaletteCommand::NewSqlTab),
            (
                "Fechar aba ativa",
                "Ctrl+W",
                IconName::Close,
                PaletteCommand::CloseActiveTab,
            ),
            (
                "Alternar Database Navigator",
                "Ctrl+B",
                IconName::LayoutLeft,
                PaletteCommand::ToggleSidebar,
            ),
            (
                "Alternar Painel Inferior",
                "Ctrl+J",
                IconName::LayoutBottom,
                PaletteCommand::ToggleBottomPanel,
            ),
            (
                "Alternar Tema Claro/Escuro",
                "Ctrl+Shift+T",
                IconName::Sun,
                PaletteCommand::ToggleTheme,
            ),
            (
                "Mostrar aba Resultados",
                "",
                IconName::Table,
                PaletteCommand::ShowResults,
            ),
            (
                "Mostrar aba Logs",
                "",
                IconName::TerminalBox,
                PaletteCommand::ShowLogs,
            ),
            (
                "Mostrar aba Mensagens",
                "",
                IconName::Message,
                PaletteCommand::ShowMessages,
            ),
            (
                "Limpar Logs da sessão",
                "",
                IconName::DeleteBin,
                PaletteCommand::ClearLogs,
            ),
            (
                "Encerrar RustDBeaver",
                "Ctrl+Q",
                IconName::Stop,
                PaletteCommand::Quit,
            ),
        ];

        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .bg(palette.backdrop())
            .flex()
            .justify_center()
            .pt(px(84.0))
            .id("palette-backdrop")
            .on_click(cx.listener(|this, _, _, cx| {
                this.command_palette_open = false;
                cx.notify();
            }))
            .child(
                div()
                    .w(px(520.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(palette.primary)
                    .bg(palette.surface)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .h(px(40.0))
                            .px_3()
                            .border_b_1()
                            .border_color(palette.border)
                            .bg(palette.surface_elevated)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(icon(IconName::Command, 15.0, palette.primary))
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(palette.text_primary)
                                            .child("Command Palette"),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child("Esc para fechar"),
                            ),
                    )
                    .child(
                        div()
                            .p_2()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .children(commands.iter().enumerate().map(
                                |(idx, (label, shortcut, ico, cmd))| {
                                    let cmd = *cmd;
                                    div()
                                        .id(SharedString::from(format!("pal-cmd-{idx}")))
                                        .px_3()
                                        .py_2()
                                        .rounded(px(5.0))
                                        .cursor_pointer()
                                        .hover(|h| h.bg(palette.primary_tint(0.18)))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.execute_command(cmd, cx);
                                        }))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .child(icon(*ico, 14.0, palette.primary))
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(palette.text_primary)
                                                        .child(*label),
                                                ),
                                        )
                                        .when(!shortcut.is_empty(), |s| {
                                            s.child(
                                                div()
                                                    .px_2()
                                                    .py(px(2.0))
                                                    .rounded(px(4.0))
                                                    .bg(palette.surface_elevated)
                                                    .text_xs()
                                                    .text_color(palette.text_secondary)
                                                    .child(*shortcut),
                                            )
                                        })
                                },
                            )),
                    ),
            )
    }

    fn render_connection_dialog(
        &self,
        dialog: &ConnectionDialogState,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let is_editing = dialog.editing_id.is_some();
        let active_field = dialog.active_field;
        let ssl_mode = dialog.ssl_mode;
        let favorite = dialog.favorite;
        let testing = dialog.testing;
        let feedback = dialog.test_feedback.clone();
        let error_msg = dialog.error_message.clone();

        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .bg(palette.backdrop())
            .flex()
            .items_center()
            .justify_center()
            .id("conn-dialog-backdrop")
            .on_click(cx.listener(|this, _, _, cx| {
                this.connection_dialog = None;
                cx.notify();
            }))
            .child(
                div()
                    .w(px(520.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(palette.primary)
                    .bg(palette.surface)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .h(px(42.0))
                            .px_4()
                            .border_b_1()
                            .border_color(palette.border)
                            .bg(palette.surface_elevated)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(icon(IconName::Database, 16.0, palette.primary))
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(palette.text_primary)
                                            .child(if is_editing {
                                                "Editar Conexão PostgreSQL"
                                            } else {
                                                "Nova Conexão PostgreSQL"
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("conn-dialog-close")
                                    .p_1()
                                    .rounded(px(4.0))
                                    .cursor_pointer()
                                    .hover(|h| h.bg(palette.background))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.connection_dialog = None;
                                        cx.notify();
                                    }))
                                    .child(icon(IconName::Close, 14.0, palette.text_secondary)),
                            ),
                    )
                    .child(
                        div()
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .children(ConnectionField::ALL.iter().copied().map(|field| {
                                let focused = field == active_field;
                                let value = dialog.display_value(field);
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .child(
                                        div()
                                            .w(px(96.0))
                                            .text_xs()
                                            .text_color(palette.text_secondary)
                                            .child(field.label()),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!(
                                                "cf-{}",
                                                field.label()
                                            )))
                                            .flex_1()
                                            .h(px(30.0))
                                            .px_2()
                                            .rounded(px(5.0))
                                            .border_1()
                                            .border_color(if focused {
                                                palette.primary
                                            } else {
                                                palette.border
                                            })
                                            .bg(palette.background)
                                            .cursor_text()
                                            .flex()
                                            .items_center()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                if let Some(d) = this.connection_dialog.as_mut() {
                                                    d.active_field = field;
                                                }
                                                cx.notify();
                                            }))
                                            .text_xs()
                                            .text_color(palette.text_primary)
                                            .child(if focused {
                                                format!("{value}|")
                                            } else {
                                                value
                                            }),
                                    )
                            }))
                            // Seletor SSL/TLS
                            .child(
                                div()
                                    .pt_1()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .child(
                                        div()
                                            .w(px(96.0))
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .text_xs()
                                            .text_color(palette.text_secondary)
                                            .child(icon(
                                                IconName::ShieldCheck,
                                                12.0,
                                                palette.primary,
                                            ))
                                            .child("SSL/TLS"),
                                    )
                                    .child(
                                        div().flex().flex_wrap().gap_1().children(
                                            SslMode::ALL.iter().copied().map(|mode| {
                                                let selected = mode == ssl_mode;
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "ssl-{}",
                                                        mode.label()
                                                    )))
                                                    .px_2()
                                                    .py(px(3.0))
                                                    .rounded(px(4.0))
                                                    .border_1()
                                                    .border_color(if selected {
                                                        palette.primary
                                                    } else {
                                                        palette.border
                                                    })
                                                    .bg(if selected {
                                                        palette.primary_tint(0.18).into()
                                                    } else {
                                                        palette.background
                                                    })
                                                    .cursor_pointer()
                                                    .text_xs()
                                                    .text_color(if selected {
                                                        palette.primary
                                                    } else {
                                                        palette.text_secondary
                                                    })
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        if let Some(d) =
                                                            this.connection_dialog.as_mut()
                                                        {
                                                            d.ssl_mode = mode;
                                                        }
                                                        cx.notify();
                                                    }))
                                                    .child(mode.label())
                                            }),
                                        ),
                                    ),
                            )
                            // Toggle favorito
                            .child(
                                div()
                                    .pt_1()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .id("conn-dialog-fav")
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        if let Some(d) = this.connection_dialog.as_mut() {
                                            d.favorite = !d.favorite;
                                        }
                                        cx.notify();
                                    }))
                                    .child(icon(
                                        if favorite {
                                            IconName::StarFill
                                        } else {
                                            IconName::Star
                                        },
                                        14.0,
                                        if favorite {
                                            palette.primary
                                        } else {
                                            palette.text_secondary
                                        },
                                    ))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_primary)
                                            .child("Marcar conexão como favorita"),
                                    ),
                            )
                            .when_some(error_msg, |s, msg| {
                                s.child(
                                    div()
                                        .p_2()
                                        .rounded(px(5.0))
                                        .border_1()
                                        .border_color(palette.error)
                                        .bg(palette.background)
                                        .text_xs()
                                        .text_color(palette.error)
                                        .child(msg),
                                )
                            })
                            .when_some(feedback, |s, (ok, msg)| {
                                s.child(
                                    div()
                                        .p_2()
                                        .rounded(px(5.0))
                                        .border_1()
                                        .border_color(if ok {
                                            palette.success
                                        } else {
                                            palette.error
                                        })
                                        .bg(palette.background)
                                        .text_xs()
                                        .text_color(if ok {
                                            palette.success
                                        } else {
                                            palette.error
                                        })
                                        .child(msg),
                                )
                            }),
                    )
                    .child(
                        div()
                            .px_4()
                            .py_3()
                            .border_t_1()
                            .border_color(palette.border)
                            .bg(palette.surface_elevated)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .id("conn-dialog-test")
                                    .px_3()
                                    .py_1()
                                    .rounded(px(5.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .bg(palette.surface)
                                    .hover(|h| h.border_color(palette.primary))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.test_connection_from_dialog(cx);
                                    }))
                                    .child(icon(IconName::Plug, 13.0, palette.primary))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_primary)
                                            .child(if testing {
                                                "Testando..."
                                            } else {
                                                "Testar Conexão"
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .id("conn-dialog-cancel")
                                            .px_3()
                                            .py_1()
                                            .rounded(px(5.0))
                                            .border_1()
                                            .border_color(palette.border)
                                            .bg(palette.surface)
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(palette.text_secondary)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.connection_dialog = None;
                                                cx.notify();
                                            }))
                                            .child("Cancelar"),
                                    )
                                    .child(
                                        div()
                                            .id("conn-dialog-save")
                                            .px_3()
                                            .py_1()
                                            .rounded(px(5.0))
                                            .bg(palette.primary)
                                            .hover(|h| h.bg(palette.primary_hover))
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(palette.text_on_primary)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.submit_connection_dialog(cx);
                                            }))
                                            .child("Salvar"),
                                    ),
                            ),
                    ),
            )
    }
}

impl Render for RootView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = ThemePalette::from_mode(self.state.settings.theme);
        let sidebar_visible = self.state.settings.layout.sidebar_visible;
        let bottom_visible = self.state.settings.layout.bottom_panel_visible;

        div()
            .id("root")
            .track_focus(&self.focus_handle)
            .size_full()
            .relative()
            .bg(palette.background)
            .text_color(palette.text_primary)
            .flex()
            .flex_col()
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_action(cx.listener(|this, _: &ToggleCommandPalette, _, cx| {
                this.open_menu = None;
                this.filter_focused = false;
                this.command_palette_open = !this.command_palette_open;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &CloseOverlay, _, cx| {
                this.open_menu = None;
                this.command_palette_open = false;
                this.connection_dialog = None;
                this.filter_focused = false;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| {
                this.execute_command(PaletteCommand::ToggleSidebar, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleBottomPanel, _, cx| {
                this.execute_command(PaletteCommand::ToggleBottomPanel, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleTheme, _, cx| {
                this.execute_command(PaletteCommand::ToggleTheme, cx);
            }))
            .on_action(cx.listener(|this, _: &NewSqlTab, _, cx| {
                this.execute_command(PaletteCommand::NewSqlTab, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseActiveTab, _, cx| {
                this.execute_command(PaletteCommand::CloseActiveTab, cx);
            }))
            .on_action(cx.listener(|this, _: &ClearLogs, _, cx| {
                this.execute_command(PaletteCommand::ClearLogs, cx);
            }))
            .on_action(cx.listener(|this, _: &Quit, _, cx| {
                this.execute_command(PaletteCommand::Quit, cx);
            }))
            .on_mouse_move(cx.listener(Self::handle_mouse_move))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    this.finish_resize(cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    this.finish_resize(cx);
                }),
            )
            .child(self.render_menu_bar(&palette, cx))
            .child(self.render_toolbar(&palette, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .when(sidebar_visible, |s| {
                        s.child(self.render_sidebar(&palette, cx))
                            .child(self.render_sidebar_handle(&palette, cx))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(self.render_tabs_bar(&palette, cx))
                            .child(self.render_active_tab_content(&palette, cx))
                            .when(bottom_visible, |s| {
                                s.child(self.render_bottom_handle(&palette, cx))
                                    .child(self.render_bottom_panel(&palette, cx))
                            }),
                    ),
            )
            .child(self.render_status_bar(&palette, cx))
            .when_some(self.open_menu, |s, menu| {
                s.child(self.render_open_menu_overlay(menu, &palette, cx))
            })
            .when(self.command_palette_open, |s| {
                s.child(self.render_command_palette(&palette, cx))
            })
            .when_some(self.connection_dialog.clone(), |s, dialog| {
                s.child(self.render_connection_dialog(&dialog, &palette, cx))
            })
    }
}
