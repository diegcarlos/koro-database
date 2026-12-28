use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    AnyElement, ClipboardItem, Context, FocusHandle, KeyDownEvent, MouseButton, MouseMoveEvent,
    MouseUpEvent, ScrollHandle, ScrollStrategy, SharedString, UniformListScrollHandle, Window,
    WindowControlArea, div, point, prelude::*, px, uniform_list,
};
use rust_dbeaver_core::{
    AppState, BottomPanelTab, CellValue, ColumnSpec, ConnectionProfile, DriverKind,
    ExecutionPlanNode, IndexSpec, KEYBINDING_DEFS, LogLevel, MetadataNode, MetadataNodeKind,
    MetadataPath, PAGE_SIZE_MAX, PAGE_SIZE_MIN, QueryResultSet, SecretStore, SortSpec, SslMode,
    TablePageRequest, ThemeMode,
    TransferExportOptions, TransferFormat, TransferMode, TransferReport, WorkspaceTab,
    auto_layout_erd, build_import_insert_statements, build_postgres_mutations, export_erd_mermaid,
    export_result_set, format_row_as_csv, format_row_as_sql_insert, generate_alter_table_ddl,
    generate_create_role_sql, generate_create_table_ddl, generate_drop_role_sql,
    generate_drop_table_ddl, generate_grant_sql, generate_revoke_sql, parse_csv_rows,
    parse_json_rows,
};
use rust_dbeaver_sql::{
    CatalogHints, CompletionItem, CompletionKind, SqlDialect, TokenKind, format_sql,
    line_col_to_byte_offset, should_auto_trigger, split_statements, statement_at_offset,
    suggest_completions_for_dialect, toggle_line_comment, tokenize_line,
};
use rust_dbeaver_storage::{
    ConnectionsStore, HistoryStore, JsonConnectionsStore, JsonHistoryStore, JsonSessionStore,
    JsonSettingsStore, SessionStore, SettingsStore, read_transfer_file, save_sql_script,
    write_transfer_file,
};
use uuid::Uuid;

use crate::actions::{
    ClearLogs, CloseActiveTab, CloseOverlay, FormatSql, NewSqlTab, OpenPreferences, Quit,
    RunCurrentStatement, RunFullScript, SaveSqlScript, ToggleBottomPanel, ToggleCommandPalette,
    ToggleComment, ToggleSidebar, ToggleTheme, TriggerAutocomplete, register_keybindings,
};
use crate::advanced_tools::{
    ErdDragState, MonitoringSubTab, TransferField, TransferFormState, UserField, UserFormState,
};
use crate::assets::{IconName, brand_icon, brand_logo, driver_logo, icon};
use crate::bridge::AsyncBridge;
use crate::connection_dialog::{ConnectionDialogState, ConnectionField};
use crate::data_grid::{InlineEditState, pretty_inspect_value};
use crate::preferences_ui::{PreferencesCategory, PreferencesField, PreferencesUiState};
use crate::sql_editor::{
    EditorHistoryMap, apply_completion, backspace_at, backspace_word_at, catalog_hints_from_erd,
    clamp_cursor, collect_catalog_hints, dedent_line_at, delete_at, delete_selection,
    delete_word_at, duplicate_line_at, end_position, insert_newline_with_indent, insert_text_at,
    line_selection_columns, merge_catalog_hints, move_word_left, move_word_right,
    ordered_selection, selected_text, word_bounds_at,
};
use crate::structure_editor::{
    DestructiveConfirmState, StructureFormField, StructureFormState, StructureSubTab,
};
use crate::theme::ThemePalette;
use crate::updater::{
    CURRENT_VERSION, InstallOutcome, ReleaseAsset, ReleaseInfo, UpdateCheckOutcome,
    relaunch_updated_app,
};

const GRID_ROW_NUM_WIDTH: f32 = 46.0;
const GRID_COL_WIDTH: f32 = 160.0;
const RESULTS_ROW_NUM_WIDTH: f32 = 38.0;
const RESULTS_COL_WIDTH: f32 = 150.0;

/// Tooltip reutilizável com título e descrição para ações e ícones da interface.
struct ActionTooltip {
    title: SharedString,
    description: SharedString,
    palette: ThemePalette,
}

impl Render for ActionTooltip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(270.0))
            .px(px(10.0))
            .py(px(8.0))
            .rounded(px(6.0))
            .border_1()
            .border_color(self.palette.border)
            .bg(self.palette.surface_elevated)
            .shadow_md()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .w_full()
                    .text_xs()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(self.palette.text_primary)
                    .child(self.title.clone()),
            )
            .child(
                div()
                    .w_full()
                    .text_xs()
                    .text_color(self.palette.text_secondary)
                    .child(self.description.clone()),
            )
    }
}

/// Constrói um closure de tooltip para elementos interativos do GPUI.
fn action_tooltip(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    palette: &ThemePalette,
) -> impl Fn(&mut Window, &mut gpui::App) -> gpui::AnyView + 'static {
    let title = title.into();
    let description = description.into();
    let palette = *palette;
    move |_, cx| {
        cx.new(|_| ActionTooltip {
            title: title.clone(),
            description: description.clone(),
            palette,
        })
        .into()
    }
}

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

/// Barra de rolagem visual atualmente sendo arrastada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScrollbarTarget {
    GridX,
    GridY,
    ResultsX,
}

/// Estado transitório de arraste de uma barra de rolagem visual.
#[derive(Debug, Clone, Copy)]
struct ScrollbarDragState {
    target: ScrollbarTarget,
    start_mouse: f32,
    start_scroll: f32,
    max_scroll: f32,
    track_travel: f32,
}

/// Estado do fluxo de verificação e instalação de atualizações via GitHub.
#[derive(Debug, Clone)]
enum UpdateModalState {
    Idle,
    Checking,
    UpToDate {
        current_version: String,
        latest_version: String,
    },
    Available(ReleaseInfo),
    Downloading(String),
    Installed(InstallOutcome),
    Error(String),
}

/// Comandos executáveis via menus, toolbar, atalhos ou Command Palette.
#[derive(Debug, Clone, Copy)]
enum PaletteCommand {
    OpenCommandPalette,
    OpenPreferences,
    CheckUpdates,
    NewConnection,
    NewTableStructure,
    NewSqlTab,
    ExplainCurrentSql,
    OpenMonitoring,
    OpenErDiagram,
    OpenDataTransfer,
    OpenUserManager,
    CloseActiveTab,
    RunCurrentStatement,
    RunFullScript,
    FormatSql,
    SaveSqlScript,
    ToggleSidebar,
    ToggleBottomPanel,
    ToggleTheme,
    ShowResults,
    ShowLogs,
    ShowMessages,
    ShowHistory,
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
}

/// View raiz do aplicativo desktop em GPUI.
///
/// Apresenta o estado mantido em `AppState` e delega toda operação de rede,
/// autenticação, introspecção e execução SQL ao `AsyncBridge` (runtime Tokio).
pub struct RootView {
    state: AppState,
    settings_store: JsonSettingsStore,
    connections_store: JsonConnectionsStore,
    history_store: JsonHistoryStore,
    session_store: JsonSessionStore,
    scripts_dir: PathBuf,
    exports_dir: PathBuf,
    secret_store: Arc<dyn SecretStore>,
    bridge: Arc<AsyncBridge>,
    focus_handle: FocusHandle,
    open_menu: Option<MenuKind>,
    command_palette_open: bool,
    connection_dialog: Option<ConnectionDialogState>,
    filter_focused: bool,
    editor_focused: bool,
    editor_selection_anchor: Option<(usize, usize)>,
    editor_dragging: bool,
    editor_history: EditorHistoryMap,
    input_select_all: bool,
    grid_filter_focused: bool,
    grid_page_size_focused: bool,
    grid_page_size_input: String,
    grid_scroll_handle: UniformListScrollHandle,
    grid_x_scroll_handle: ScrollHandle,
    results_x_scroll_handle: ScrollHandle,
    cell_edit: Option<InlineEditState>,
    structure_form: StructureFormState,
    destructive_confirm: Option<DestructiveConfirmState>,
    autocomplete_items: Vec<CompletionItem>,
    autocomplete_selected: usize,
    catalog_cache: HashMap<Uuid, CatalogHints>,
    resize: Option<ResizeState>,
    scrollbar_drag: Option<ScrollbarDragState>,
    monitoring_subtab: MonitoringSubTab,
    transfer_form: TransferFormState,
    user_form: UserFormState,
    erd_drag: Option<ErdDragState>,
    conn_drag_source: Option<Uuid>,
    conn_drag_over: Option<Uuid>,
    prefs_ui: PreferencesUiState,
    update_modal_open: bool,
    update_state: UpdateModalState,
    available_update: Option<ReleaseInfo>,
    persistence_status: SharedString,
}

impl RootView {
    /// Cria a view raiz, foca o container principal para atalhos e registra avisos iniciais.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        state: AppState,
        settings_store: JsonSettingsStore,
        connections_store: JsonConnectionsStore,
        history_store: JsonHistoryStore,
        session_store: JsonSessionStore,
        scripts_dir: PathBuf,
        exports_dir: PathBuf,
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
            history_store,
            session_store,
            scripts_dir,
            exports_dir,
            secret_store,
            bridge,
            focus_handle,
            open_menu: None,
            command_palette_open: false,
            connection_dialog: None,
            filter_focused: false,
            editor_focused: false,
            editor_selection_anchor: None,
            editor_dragging: false,
            editor_history: EditorHistoryMap::default(),
            input_select_all: false,
            grid_filter_focused: false,
            grid_page_size_focused: false,
            grid_page_size_input: "50".to_string(),
            grid_scroll_handle: UniformListScrollHandle::new(),
            grid_x_scroll_handle: ScrollHandle::new(),
            results_x_scroll_handle: ScrollHandle::new(),
            cell_edit: None,
            structure_form: StructureFormState::default(),
            destructive_confirm: None,
            autocomplete_items: Vec::new(),
            autocomplete_selected: 0,
            catalog_cache: HashMap::new(),
            resize: None,
            scrollbar_drag: None,
            monitoring_subtab: MonitoringSubTab::default(),
            transfer_form: TransferFormState::default(),
            user_form: UserFormState::default(),
            erd_drag: None,
            conn_drag_source: None,
            conn_drag_over: None,
            prefs_ui: PreferencesUiState::default(),
            update_modal_open: false,
            update_state: UpdateModalState::Idle,
            available_update: None,
            persistence_status: SharedString::from("Configurações sincronizadas"),
        };

        for warning in load_warnings {
            view.state.push_log(LogLevel::Warning, "storage", warning);
            view.persistence_status = SharedString::from("Aviso ao carregar dados locais");
        }

        // Verificação silenciosa de nova versão no GitHub Releases ao iniciar.
        view.check_for_updates_async(false, cx);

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

    fn persist_session(&mut self) {
        if !self.state.settings.general.auto_save_session {
            return;
        }
        let snapshot = self.state.capture_session_snapshot();
        if let Err(err) = self.session_store.save(&snapshot) {
            self.state
                .push_log(LogLevel::Error, "session", err.to_string());
        }
    }

    fn persist_connections(&mut self) {
        if let Err(err) = self
            .connections_store
            .save(&self.state.connections_config())
        {
            self.state
                .push_log(LogLevel::Error, "storage", err.to_string());
            self.persistence_status = SharedString::from("Erro ao salvar conexões");
        } else {
            self.persistence_status = SharedString::from("Conexões salvas");
        }
    }

    fn persist_history(&mut self) {
        if let Err(err) = self.history_store.save(&self.state.query_history_config()) {
            self.state
                .push_log(LogLevel::Error, "storage", err.to_string());
        }
    }

    /// Verifica atualizações disponíveis no GitHub Releases de forma assíncrona.
    fn check_for_updates_async(&mut self, open_modal: bool, cx: &mut Context<Self>) {
        if open_modal {
            self.update_modal_open = true;
            self.update_state = UpdateModalState::Checking;
            cx.notify();
        }

        let rx = self.bridge.check_for_updates();
        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(Ok(UpdateCheckOutcome::UpdateAvailable {
                        current_version: _,
                        release,
                    })) => {
                        this.state.push_log(
                            LogLevel::Info,
                            "updater",
                            format!("Nova versão disponível no GitHub: {}", release.tag_name),
                        );
                        this.available_update = Some(release.clone());
                        if open_modal || this.update_modal_open {
                            this.update_state = UpdateModalState::Available(release);
                        }
                    }
                    Ok(Ok(UpdateCheckOutcome::UpToDate {
                        current_version,
                        latest_version,
                    })) => {
                        this.available_update = None;
                        if open_modal || this.update_modal_open {
                            this.update_state = UpdateModalState::UpToDate {
                                current_version,
                                latest_version,
                            };
                        }
                    }
                    Ok(Err(err)) => {
                        if open_modal || this.update_modal_open {
                            this.update_state = UpdateModalState::Error(err.clone());
                        }
                        this.state.push_log(
                            LogLevel::Warning,
                            "updater",
                            format!("Falha ao verificar atualizações: {err}"),
                        );
                    }
                    Err(_) => {
                        if open_modal || this.update_modal_open {
                            this.update_state = UpdateModalState::Error(
                                "Canal de verificação de atualização foi encerrado.".to_string(),
                            );
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Baixa e instala/abre o artefato selecionado do GitHub Releases.
    fn install_update_asset(&mut self, asset: ReleaseAsset, cx: &mut Context<Self>) {
        let asset_name = asset.name.clone();
        self.update_state = UpdateModalState::Downloading(asset_name.clone());
        self.state.push_log(
            LogLevel::Info,
            "updater",
            format!("Baixando atualização: {asset_name}"),
        );
        cx.notify();

        let rx = self.bridge.download_and_install_update(asset);
        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(Ok(install_outcome)) => {
                        this.state.push_log(
                            LogLevel::Info,
                            "updater",
                            format!("Atualização baixada com sucesso: {asset_name}"),
                        );
                        this.update_state = UpdateModalState::Installed(install_outcome);
                    }
                    Ok(Err(err)) => {
                        this.state.push_log(
                            LogLevel::Error,
                            "updater",
                            format!("Erro ao instalar atualização: {err}"),
                        );
                        this.update_state = UpdateModalState::Error(err);
                    }
                    Err(_) => {
                        this.update_state = UpdateModalState::Error(
                            "Falha interna ao aguardar download da atualização.".to_string(),
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_new_connection_dialog(&mut self, cx: &mut Context<Self>) {
        self.open_menu = None;
        self.command_palette_open = false;
        self.filter_focused = false;
        self.editor_focused = false;
        self.autocomplete_items.clear();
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
        self.editor_focused = false;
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
                            this.state.push_log(
                                LogLevel::Error,
                                "postgres",
                                format!("Teste falhou: {err}"),
                            );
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
            format!(
                "Conectando a '{}' ({})...",
                profile.name,
                profile.endpoint_label()
            ),
        );
        let rx = self.bridge.connect(profile);
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(Ok((version, roots))) => {
                        let short_ver = version.split(',').next().unwrap_or(&version).to_string();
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
                        this.prefetch_catalog_for_connection(id, cx);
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
        self.catalog_cache.remove(&id);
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

    fn active_sql_connection_id(&self) -> Option<Uuid> {
        if let Some(WorkspaceTab::SqlEditor { connection_id, .. }) = self.state.active_tab_ref()
            && let Some(id) = connection_id
            && self.state.connected_ids.contains(id)
        {
            return Some(*id);
        }
        self.state
            .selected_connection_id
            .filter(|id| self.state.connected_ids.contains(id))
            .or_else(|| self.state.connected_ids.iter().copied().next())
    }

    fn active_sql_dialect(&self) -> SqlDialect {
        let Some(conn_id) = self.active_sql_connection_id() else {
            return SqlDialect::Generic;
        };
        let Some(profile) = self.state.connections.iter().find(|c| c.id == conn_id) else {
            return SqlDialect::Generic;
        };
        match profile.driver {
            DriverKind::PostgreSql | DriverKind::CockroachDb => SqlDialect::PostgreSql,
            DriverKind::MySql | DriverKind::MariaDb => SqlDialect::MySql,
            DriverKind::Sqlite => SqlDialect::Sqlite,
            DriverKind::Firebird => SqlDialect::Firebird,
            DriverKind::SqlServer => SqlDialect::SqlServer,
            DriverKind::Oracle => SqlDialect::Oracle,
            _ => SqlDialect::Generic,
        }
    }

    fn run_sql(&mut self, full_script: bool, cx: &mut Context<Self>) {
        let tab_idx = self.state.active_tab;
        let Some(conn_id) = self.active_sql_connection_id() else {
            self.state.push_message(
                true,
                "Nenhuma conexão ativa. Conecte-se a um servidor PostgreSQL antes de executar SQL.",
            );
            self.state.select_bottom_tab(BottomPanelTab::Messages);
            cx.notify();
            return;
        };

        let sql_to_run = match self.state.tabs.get_mut(tab_idx) {
            Some(WorkspaceTab::SqlEditor {
                content,
                cursor_line,
                cursor_col,
                running,
                connection_id,
                last_error,
                ..
            }) => {
                *connection_id = Some(conn_id);
                *last_error = None;
                let stmt = if full_script {
                    let parts = split_statements(content);
                    if parts.is_empty() {
                        content.trim().to_string()
                    } else {
                        parts
                            .into_iter()
                            .map(|s| s.text)
                            .collect::<Vec<_>>()
                            .join(";\n")
                    }
                } else if let Some(anchor) = self.editor_selection_anchor
                    && anchor != (*cursor_line, *cursor_col)
                {
                    let sel = selected_text(content, anchor, (*cursor_line, *cursor_col));
                    if sel.trim().is_empty() {
                        let offset = line_col_to_byte_offset(content, *cursor_line, *cursor_col);
                        statement_at_offset(content, offset)
                            .map(|s| s.text)
                            .unwrap_or_default()
                    } else {
                        sel.trim().to_string()
                    }
                } else {
                    let offset = line_col_to_byte_offset(content, *cursor_line, *cursor_col);
                    statement_at_offset(content, offset)
                        .map(|s| s.text)
                        .unwrap_or_default()
                };
                if stmt.trim().is_empty() {
                    self.state
                        .push_message(true, "Nenhuma instrução SQL para executar.");
                    self.state.select_bottom_tab(BottomPanelTab::Messages);
                    cx.notify();
                    return;
                }
                *running = true;
                stmt
            }
            _ => {
                self.state.open_sql_tab();
                self.state.push_message(
                    false,
                    "Nova aba SQL aberta. Digite uma consulta e pressione Ctrl+Enter.",
                );
                self.state.select_bottom_tab(BottomPanelTab::Messages);
                cx.notify();
                return;
            }
        };

        let max_rows = self.state.settings.database.max_result_rows;
        self.autocomplete_items.clear();
        let rx = self
            .bridge
            .execute_query(conn_id, sql_to_run.clone(), max_rows);
        self.state.push_log(
            LogLevel::Info,
            "sql",
            format!("Executando SQL: {}", sql_to_run.replace('\n', " ")),
        );
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(Ok(res)) => {
                        let row_count = res.rows.len();
                        let elapsed = res.elapsed_ms;
                        let summary = if res.columns.is_empty() {
                            format!(
                                "Comando concluído em {elapsed} ms ({} linha(s) afetada(s)).",
                                res.rows_affected.unwrap_or(0)
                            )
                        } else if res.truncated {
                            format!(
                                "{row_count} linha(s) exibidas (limite de {max_rows} atingido) em {elapsed} ms."
                            )
                        } else {
                            format!("{row_count} linha(s) retornada(s) em {elapsed} ms.")
                        };

                        if let Some(WorkspaceTab::SqlEditor {
                            running,
                            last_result,
                            last_error,
                            ..
                        }) = this.state.tabs.get_mut(tab_idx)
                        {
                            *running = false;
                            *last_result = Some(res);
                            *last_error = None;
                        }
                        this.state.push_message(false, summary.clone());
                        this.state.push_log(LogLevel::Info, "sql", summary);
                        this.state.record_query_history(
                            Some(conn_id),
                            sql_to_run,
                            elapsed,
                            row_count,
                            true,
                            None,
                        );
                        this.persist_history();
                        this.state.select_bottom_tab(BottomPanelTab::Results);
                    }
                    Ok(Err(err)) => {
                        let err_text = err.to_string();
                        if let Some(WorkspaceTab::SqlEditor {
                            running,
                            last_error,
                            ..
                        }) = this.state.tabs.get_mut(tab_idx)
                        {
                            *running = false;
                            *last_error = Some(err_text.clone());
                        }
                        this.state.push_message(true, err_text.clone());
                        this.state
                            .push_log(LogLevel::Error, "sql", format!("Erro SQL: {err_text}"));
                        this.state.record_query_history(
                            Some(conn_id),
                            sql_to_run,
                            0,
                            0,
                            false,
                            Some(err_text),
                        );
                        this.persist_history();
                        this.state.select_bottom_tab(BottomPanelTab::Messages);
                    }
                    Err(_) => {
                        if let Some(WorkspaceTab::SqlEditor { running, .. }) =
                            this.state.tabs.get_mut(tab_idx)
                        {
                            *running = false;
                        }
                        this.state
                            .push_message(true, "Falha interna ao aguardar resultado da query.");
                        this.state.select_bottom_tab(BottomPanelTab::Messages);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn cancel_active_query(&mut self, cx: &mut Context<Self>) {
        let Some(conn_id) = self.active_sql_connection_id() else {
            return;
        };
        let rx = self.bridge.cancel_query(conn_id);
        self.state.push_log(
            LogLevel::Warning,
            "sql",
            "Solicitando cancelamento da consulta...",
        );
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(Ok(())) => this.state.push_message(false, "Cancelamento solicitado."),
                    Ok(Err(err)) => this
                        .state
                        .push_message(true, format!("Falha ao cancelar: {err}")),
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn format_active_sql(&mut self, cx: &mut Context<Self>) {
        if let Some(WorkspaceTab::SqlEditor {
            content,
            cursor_line,
            cursor_col,
            dirty,
            ..
        }) = self.state.tabs.get_mut(self.state.active_tab)
        {
            *content = format_sql(content);
            *dirty = true;
            clamp_cursor(content, cursor_line, cursor_col);
            self.state
                .push_log(LogLevel::Info, "sql", "Script SQL formatado.");
            cx.notify();
        }
    }

    fn toggle_comment_active_line(&mut self, cx: &mut Context<Self>) {
        if let Some(WorkspaceTab::SqlEditor {
            content,
            cursor_line,
            cursor_col,
            dirty,
            ..
        }) = self.state.tabs.get_mut(self.state.active_tab)
        {
            *content = toggle_line_comment(content, *cursor_line);
            *dirty = true;
            clamp_cursor(content, cursor_line, cursor_col);
            cx.notify();
        }
    }

    fn trigger_autocomplete(&mut self, cx: &mut Context<Self>) {
        self.refresh_autocomplete(false, cx);
    }

    fn prefetch_catalog_for_connection(&mut self, conn_id: Uuid, cx: &mut Context<Self>) {
        let Some(profile) = self
            .state
            .connections
            .iter()
            .find(|c| c.id == conn_id)
            .cloned()
        else {
            return;
        };
        let schema = match profile.driver {
            DriverKind::PostgreSql | DriverKind::CockroachDb => "public".to_string(),
            DriverKind::MySql | DriverKind::MariaDb => profile.database.clone(),
            DriverKind::Sqlite => "main".to_string(),
            DriverKind::Firebird => "PUBLIC".to_string(),
            DriverKind::SqlServer => "dbo".to_string(),
            DriverKind::Oracle => profile.username.to_ascii_uppercase(),
            _ => "public".to_string(),
        };
        let database = profile.database.clone();
        self.catalog_cache.entry(conn_id).or_default();
        let rx = self.bridge.fetch_schema_erd(conn_id, database, schema);
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(erd)) = rx.await {
                let _ = this.update(cx, |this, cx| {
                    let hints = catalog_hints_from_erd(&erd);
                    this.catalog_cache.insert(conn_id, hints);
                    if !this.autocomplete_items.is_empty() {
                        this.refresh_autocomplete(true, cx);
                    }
                });
            }
        })
        .detach();
    }

    fn refresh_autocomplete(&mut self, auto_triggered: bool, cx: &mut Context<Self>) {
        let Some(WorkspaceTab::SqlEditor {
            content,
            cursor_line,
            cursor_col,
            ..
        }) = self.state.active_tab_ref()
        else {
            self.autocomplete_items.clear();
            return;
        };
        let offset = line_col_to_byte_offset(content, *cursor_line, *cursor_col);
        if auto_triggered && !should_auto_trigger(content, offset) {
            if !self.autocomplete_items.is_empty() {
                self.autocomplete_items.clear();
                cx.notify();
            }
            return;
        }
        let active_conn = self.active_sql_connection_id();
        let needs_prefetch = active_conn.is_some_and(|id| !self.catalog_cache.contains_key(&id));
        let roots = active_conn
            .and_then(|id| self.state.navigator_trees.get(&id))
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let tree_catalog = collect_catalog_hints(roots);
        let catalog = match active_conn.and_then(|id| self.catalog_cache.get(&id)) {
            Some(cached) => merge_catalog_hints(cached, &tree_catalog),
            None => tree_catalog,
        };
        let dialect = self.active_sql_dialect();
        self.autocomplete_items = suggest_completions_for_dialect(content, offset, &catalog, dialect);
        if self.autocomplete_items.is_empty() || self.autocomplete_selected >= self.autocomplete_items.len() {
            self.autocomplete_selected = 0;
        }
        if needs_prefetch && let Some(id) = active_conn {
            self.prefetch_catalog_for_connection(id, cx);
        }
        cx.notify();
    }

    fn accept_autocomplete(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(item) = self.autocomplete_items.get(index).cloned() else {
            return;
        };
        if let Some(WorkspaceTab::SqlEditor {
            id,
            content,
            cursor_line,
            cursor_col,
            dirty,
            ..
        }) = self.state.tabs.get_mut(self.state.active_tab)
        {
            self.editor_history
                .record(*id, content, *cursor_line, *cursor_col);
            apply_completion(content, cursor_line, cursor_col, &item.insert_text);
            *dirty = true;
        }
        self.autocomplete_items.clear();
        self.autocomplete_selected = 0;
        cx.notify();
    }

    fn open_table_data(
        &mut self,
        connection_id: Uuid,
        database: String,
        schema: String,
        table: String,
        cx: &mut Context<Self>,
    ) {
        self.filter_focused = false;
        self.editor_focused = false;
        self.grid_filter_focused = false;
        self.grid_page_size_focused = false;
        self.cell_edit = None;
        self.autocomplete_items.clear();
        let tab_idx = self
            .state
            .open_table_data_tab(connection_id, database, schema, table);
        let applied_page_size = self
            .state
            .settings
            .database
            .default_page_size
            .clamp(PAGE_SIZE_MIN, PAGE_SIZE_MAX);
        if let Some(WorkspaceTab::TableData { page_size, .. }) = self.state.tabs.get_mut(tab_idx) {
            *page_size = applied_page_size;
        }
        self.grid_page_size_input = applied_page_size.to_string();
        self.load_table_page_for_tab(tab_idx, cx);
    }

    fn load_table_page_for_tab(&mut self, tab_idx: usize, cx: &mut Context<Self>) {
        let Some(WorkspaceTab::TableData {
            connection_id,
            database,
            schema,
            table,
            page,
            page_size,
            sort,
            filter_where,
            loading,
            pending,
            selected_cell,
            ..
        }) = self.state.tabs.get_mut(tab_idx)
        else {
            return;
        };

        *loading = true;
        pending.discard_all();
        *selected_cell = None;
        self.cell_edit = None;

        let conn_id = *connection_id;
        let request = TablePageRequest {
            database: database.clone(),
            schema: schema.clone(),
            table: table.clone(),
            page: *page,
            page_size: *page_size,
            sort: sort.clone(),
            filter_where: filter_where.clone(),
        };
        let rx = self.bridge.fetch_table_page(conn_id, request);
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(Ok(page_res)) => {
                        let count = page_res.result.rows.len();
                        let elapsed = page_res.result.elapsed_ms;
                        let sql_used = page_res.result.statement.clone();
                        if let Some(WorkspaceTab::TableData {
                            primary_key_columns,
                            result,
                            has_more,
                            loading,
                            ..
                        }) = this.state.tabs.get_mut(tab_idx)
                        {
                            *primary_key_columns = page_res.primary_key_columns;
                            *result = Some(page_res.result);
                            *has_more = page_res.has_more;
                            *loading = false;
                        }
                        this.state.push_log(
                            LogLevel::Info,
                            "data_grid",
                            format!(
                                "Página carregada: {count} linha(s) em {elapsed} ms | SQL: {sql_used}"
                            ),
                        );
                    }
                    Ok(Err(err)) => {
                        if let Some(WorkspaceTab::TableData { loading, .. }) =
                            this.state.tabs.get_mut(tab_idx)
                        {
                            *loading = false;
                        }
                        this.state.push_message(true, format!("Data Grid: {err}"));
                        this.state
                            .push_log(LogLevel::Error, "data_grid", err.to_string());
                        this.state.select_bottom_tab(BottomPanelTab::Messages);
                    }
                    Err(_) => {
                        if let Some(WorkspaceTab::TableData { loading, .. }) =
                            this.state.tabs.get_mut(tab_idx)
                        {
                            *loading = false;
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_cell_edit(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = self.cell_edit.take() else {
            return;
        };
        let new_val = edit.into_cell_value();
        if let Some(WorkspaceTab::TableData {
            result, pending, ..
        }) = self.state.tabs.get_mut(self.state.active_tab)
        {
            let orig_len = result.as_ref().map(|r| r.rows.len()).unwrap_or(0);
            if edit.row_index < orig_len {
                pending.stage_cell_edit(edit.row_index, edit.col_index, new_val);
            } else {
                let ins_idx = edit.row_index - orig_len;
                if let Some(row) = pending.inserted_rows.get_mut(ins_idx)
                    && let Some(slot) = row.get_mut(edit.col_index)
                {
                    *slot = new_val;
                }
            }
        }
        cx.notify();
    }

    fn save_table_changes(&mut self, cx: &mut Context<Self>) {
        let tab_idx = self.state.active_tab;
        let payload = match self.state.tabs.get(tab_idx) {
            Some(WorkspaceTab::TableData {
                connection_id,
                database,
                schema,
                table,
                primary_key_columns,
                result,
                pending,
                ..
            }) => {
                let Some(res) = result.as_ref() else {
                    return;
                };
                if pending.is_empty() {
                    return;
                }
                match build_postgres_mutations(
                    schema,
                    table,
                    &res.columns,
                    primary_key_columns,
                    &res.rows,
                    pending,
                ) {
                    Ok(stmts) => (*connection_id, database.clone(), stmts),
                    Err(err) => {
                        self.state.push_message(true, err.to_string());
                        self.state
                            .push_log(LogLevel::Error, "data_grid", err.to_string());
                        self.state.select_bottom_tab(BottomPanelTab::Messages);
                        cx.notify();
                        return;
                    }
                }
            }
            _ => return,
        };

        let (conn_id, database, stmts) = payload;
        let rx = self.bridge.apply_table_changes(conn_id, database, stmts);
        self.state.push_log(
            LogLevel::Info,
            "data_grid",
            "Aplicando alterações em transação...",
        );
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(Ok(affected)) => {
                        this.state.push_message(
                            false,
                            format!(
                                "Transação concluída (COMMIT): {affected} linha(s) afetada(s)."
                            ),
                        );
                        this.state.push_log(
                            LogLevel::Info,
                            "data_grid",
                            format!("COMMIT ok ({affected} linha(s))."),
                        );
                        this.load_table_page_for_tab(tab_idx, cx);
                    }
                    Ok(Err(err)) => {
                        this.state
                            .push_message(true, format!("Alterações revertidas (ROLLBACK): {err}"));
                        this.state.push_log(
                            LogLevel::Error,
                            "data_grid",
                            format!("ROLLBACK: {err}"),
                        );
                        this.state.select_bottom_tab(BottomPanelTab::Messages);
                    }
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn effective_row(
        result: &QueryResultSet,
        pending: &rust_dbeaver_core::PendingChanges,
        row_index: usize,
    ) -> Vec<CellValue> {
        if row_index < result.rows.len() {
            let mut row = result.rows[row_index].clone();
            for (c_idx, slot) in row.iter_mut().enumerate() {
                if let Some(updated) = pending.updated_cells.get(&(row_index, c_idx)) {
                    *slot = updated.clone();
                }
            }
            row
        } else {
            let ins_idx = row_index - result.rows.len();
            pending
                .inserted_rows
                .get(ins_idx)
                .cloned()
                .unwrap_or_default()
        }
    }

    fn copy_selected_cell(&mut self, cx: &mut Context<Self>) {
        let Some(WorkspaceTab::TableData {
            result: Some(res),
            pending,
            selected_cell: Some((r_idx, c_idx)),
            ..
        }) = self.state.active_tab_ref()
        else {
            return;
        };
        let row = Self::effective_row(res, pending, *r_idx);
        if let Some(cell) = row.get(*c_idx) {
            cx.write_to_clipboard(ClipboardItem::new_string(cell.display_text()));
            self.state
                .push_log(LogLevel::Info, "clipboard", "Valor da célula copiado.");
            cx.notify();
        }
    }

    fn copy_selected_row_csv(&mut self, cx: &mut Context<Self>) {
        let Some(WorkspaceTab::TableData {
            result: Some(res),
            pending,
            selected_cell: Some((r_idx, _)),
            ..
        }) = self.state.active_tab_ref()
        else {
            return;
        };
        let row = Self::effective_row(res, pending, *r_idx);
        let csv = format_row_as_csv(&res.columns, &row);
        cx.write_to_clipboard(ClipboardItem::new_string(csv));
        self.state
            .push_log(LogLevel::Info, "clipboard", "Linha copiada como CSV.");
        cx.notify();
    }

    fn copy_selected_row_insert(&mut self, cx: &mut Context<Self>) {
        let Some(WorkspaceTab::TableData {
            schema,
            table,
            result: Some(res),
            pending,
            selected_cell: Some((r_idx, _)),
            ..
        }) = self.state.active_tab_ref()
        else {
            return;
        };
        let row = Self::effective_row(res, pending, *r_idx);
        let sql = format_row_as_sql_insert(schema, table, &res.columns, &row);
        cx.write_to_clipboard(ClipboardItem::new_string(sql));
        self.state.push_log(
            LogLevel::Info,
            "clipboard",
            "Linha copiada como SQL INSERT.",
        );
        cx.notify();
    }

    fn open_new_table_editor(
        &mut self,
        connection_id: Uuid,
        database: String,
        schema: String,
        cx: &mut Context<Self>,
    ) {
        self.structure_form = StructureFormState::default();
        self.state
            .open_new_table_tab(connection_id, database, schema);
        cx.notify();
    }

    fn open_table_structure(
        &mut self,
        connection_id: Uuid,
        database: String,
        schema: String,
        table: String,
        cx: &mut Context<Self>,
    ) {
        self.structure_form = StructureFormState::default();
        let tab_idx = self
            .state
            .open_table_structure_tab(connection_id, database, schema, table);
        self.load_table_structure_for_tab(tab_idx, cx);
    }

    fn load_table_structure_for_tab(&mut self, tab_idx: usize, cx: &mut Context<Self>) {
        let Some(WorkspaceTab::TableStructure {
            connection_id,
            database,
            schema,
            table,
            loading,
            ..
        }) = self.state.tabs.get_mut(tab_idx)
        else {
            return;
        };
        *loading = true;
        let rx = self.bridge.fetch_table_structure(
            *connection_id,
            database.clone(),
            schema.clone(),
            table.clone(),
        );
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(Ok(spec)) => {
                        if let Some(WorkspaceTab::TableStructure {
                            original,
                            draft,
                            loading,
                            ..
                        }) = this.state.tabs.get_mut(tab_idx)
                        {
                            *original = Some(spec.clone());
                            *draft = spec;
                            *loading = false;
                        }
                        this.state.push_log(
                            LogLevel::Info,
                            "ddl",
                            "Estrutura da tabela carregada.",
                        );
                    }
                    Ok(Err(err)) => {
                        if let Some(WorkspaceTab::TableStructure { loading, .. }) =
                            this.state.tabs.get_mut(tab_idx)
                        {
                            *loading = false;
                        }
                        this.state.push_message(true, format!("DDL: {err}"));
                        this.state.push_log(LogLevel::Error, "ddl", err.to_string());
                        this.state.select_bottom_tab(BottomPanelTab::Messages);
                    }
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_structure_ddl(&mut self, cx: &mut Context<Self>) {
        let tab_idx = self.state.active_tab;
        let (conn_id, database, statements, destructive, is_new) =
            match self.state.tabs.get(tab_idx) {
                Some(WorkspaceTab::TableStructure {
                    connection_id,
                    database,
                    original,
                    draft,
                    ..
                }) => {
                    if draft.is_new {
                        match generate_create_table_ddl(draft) {
                            Ok(stmts) => (*connection_id, database.clone(), stmts, false, true),
                            Err(err) => {
                                self.state.push_message(true, err.to_string());
                                self.state.select_bottom_tab(BottomPanelTab::Messages);
                                cx.notify();
                                return;
                            }
                        }
                    } else if let Some(orig) = original {
                        match generate_alter_table_ddl(orig, draft) {
                            Ok((stmts, destr)) => {
                                (*connection_id, database.clone(), stmts, destr, false)
                            }
                            Err(err) => {
                                self.state.push_message(true, err.to_string());
                                self.state.select_bottom_tab(BottomPanelTab::Messages);
                                cx.notify();
                                return;
                            }
                        }
                    } else {
                        return;
                    }
                }
                _ => return,
            };

        if statements.is_empty() {
            self.state
                .push_message(false, "Nenhuma alteração estrutural pendente.");
            self.state.select_bottom_tab(BottomPanelTab::Messages);
            cx.notify();
            return;
        }

        if destructive {
            self.destructive_confirm = Some(DestructiveConfirmState {
                connection_id: conn_id,
                database,
                tab_idx,
                title: "Confirmar alteração estrutural destrutiva".into(),
                statements,
                closes_tab_on_success: false,
            });
            cx.notify();
            return;
        }

        self.execute_ddl_batch(conn_id, database, tab_idx, statements, false, is_new, cx);
    }

    fn execute_ddl_batch(
        &mut self,
        connection_id: Uuid,
        database: String,
        tab_idx: usize,
        statements: Vec<String>,
        close_tab_on_success: bool,
        was_new: bool,
        cx: &mut Context<Self>,
    ) {
        let rx = self
            .bridge
            .apply_table_changes(connection_id, database, statements.clone());
        self.state
            .push_log(LogLevel::Info, "ddl", "Aplicando DDL em transação...");
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(Ok(_)) => {
                        this.state
                            .push_message(false, "DDL aplicado com sucesso (COMMIT).");
                        this.state
                            .push_log(LogLevel::Info, "ddl", "DDL aplicado com sucesso.");
                        if close_tab_on_success {
                            this.state.close_tab(tab_idx);
                        } else if was_new {
                            if let Some(WorkspaceTab::TableStructure {
                                draft,
                                table,
                                title,
                                ..
                            }) = this.state.tabs.get_mut(tab_idx)
                            {
                                draft.is_new = false;
                                *table = draft.table.clone();
                                *title = format!("DDL {}.{}", draft.schema, draft.table);
                            }
                            this.load_table_structure_for_tab(tab_idx, cx);
                        } else {
                            this.load_table_structure_for_tab(tab_idx, cx);
                        }
                    }
                    Ok(Err(err)) => {
                        this.state
                            .push_message(true, format!("DDL revertido (ROLLBACK): {err}"));
                        this.state
                            .push_log(LogLevel::Error, "ddl", format!("DDL ROLLBACK: {err}"));
                        this.state.select_bottom_tab(BottomPanelTab::Messages);
                    }
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn handle_structure_form_key(
        &mut self,
        key: &str,
        mods: &gpui::Modifiers,
        key_char: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let Some(field) = self.structure_form.focused_field else {
            return;
        };
        if key == "escape" {
            self.structure_form.focused_field = None;
            self.input_select_all = false;
            cx.notify();
            return;
        }
        let mut sel_all = self.input_select_all;
        let changed = match field {
            StructureFormField::TableName => {
                if let Some(WorkspaceTab::TableStructure { draft, .. }) =
                    self.state.tabs.get_mut(self.state.active_tab)
                {
                    Self::apply_single_line_input_key(
                        &mut draft.table,
                        &mut sel_all,
                        key,
                        mods,
                        key_char,
                        false,
                        cx,
                    )
                } else {
                    false
                }
            }
            StructureFormField::NewColName => Self::apply_single_line_input_key(
                &mut self.structure_form.new_col_name,
                &mut sel_all,
                key,
                mods,
                key_char,
                false,
                cx,
            ),
            StructureFormField::NewColType => Self::apply_single_line_input_key(
                &mut self.structure_form.new_col_type,
                &mut sel_all,
                key,
                mods,
                key_char,
                false,
                cx,
            ),
            StructureFormField::NewColDefault => Self::apply_single_line_input_key(
                &mut self.structure_form.new_col_default,
                &mut sel_all,
                key,
                mods,
                key_char,
                false,
                cx,
            ),
            StructureFormField::NewIdxName => Self::apply_single_line_input_key(
                &mut self.structure_form.new_idx_name,
                &mut sel_all,
                key,
                mods,
                key_char,
                false,
                cx,
            ),
            StructureFormField::NewIdxColumns => Self::apply_single_line_input_key(
                &mut self.structure_form.new_idx_columns,
                &mut sel_all,
                key,
                mods,
                key_char,
                false,
                cx,
            ),
        };
        self.input_select_all = sel_all;
        if changed {
            cx.notify();
        }
    }

    fn save_active_sql_script(&mut self, cx: &mut Context<Self>) {
        let scripts_dir = self.scripts_dir.clone();
        let save_info = match self.state.tabs.get(self.state.active_tab) {
            Some(WorkspaceTab::SqlEditor {
                title,
                content,
                file_path,
                ..
            }) => {
                let target = file_path
                    .as_ref()
                    .map(PathBuf::from)
                    .unwrap_or_else(|| scripts_dir.join(title));
                Some((target, content.clone()))
            }
            _ => None,
        };

        let Some((target, content)) = save_info else {
            return;
        };
        match save_sql_script(&target, &content) {
            Ok(()) => {
                let saved_path = target.display().to_string();
                if let Some(WorkspaceTab::SqlEditor {
                    dirty, file_path, ..
                }) = self.state.tabs.get_mut(self.state.active_tab)
                {
                    *dirty = false;
                    *file_path = Some(saved_path.clone());
                }
                self.state.push_log(
                    LogLevel::Info,
                    "scripts",
                    format!("Script salvo em {saved_path}"),
                );
                self.persistence_status = SharedString::from("Script SQL salvo");
                self.persist_session();
            }
            Err(err) => {
                self.state
                    .push_log(LogLevel::Error, "scripts", err.to_string());
                self.state.select_bottom_tab(BottomPanelTab::Logs);
            }
        }
        cx.notify();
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
            self.handle_dialog_key(key, mods, event.keystroke.key_char.as_deref(), cx);
            return;
        }

        if self.filter_focused {
            self.handle_filter_key(key, mods, event.keystroke.key_char.as_deref(), cx);
            return;
        }

        if self.cell_edit.is_some() {
            self.handle_cell_edit_key(key, mods, event.keystroke.key_char.as_deref(), cx);
            return;
        }

        if self.structure_form.focused_field.is_some()
            && matches!(
                self.state.active_tab_ref(),
                Some(WorkspaceTab::TableStructure { .. })
            )
        {
            self.handle_structure_form_key(key, mods, event.keystroke.key_char.as_deref(), cx);
            return;
        }

        if self.prefs_ui.editing_field.is_some()
            && matches!(self.state.active_tab_ref(), Some(WorkspaceTab::Preferences))
        {
            self.handle_preferences_key(key, mods, event.keystroke.key_char.as_deref(), cx);
            return;
        }

        if self.transfer_form.active_field.is_some()
            && matches!(
                self.state.active_tab_ref(),
                Some(WorkspaceTab::DataTransfer { .. })
            )
        {
            self.handle_transfer_form_key(key, mods, event.keystroke.key_char.as_deref(), cx);
            return;
        }

        if self.user_form.active_field.is_some()
            && matches!(
                self.state.active_tab_ref(),
                Some(WorkspaceTab::UserManager { .. })
            )
        {
            self.handle_user_form_key(key, mods, event.keystroke.key_char.as_deref(), cx);
            return;
        }

        if self.grid_page_size_focused
            && matches!(
                self.state.active_tab_ref(),
                Some(WorkspaceTab::TableData { .. })
            )
        {
            self.handle_grid_page_size_key(key, mods, event.keystroke.key_char.as_deref(), cx);
            return;
        }

        if self.grid_filter_focused
            && matches!(
                self.state.active_tab_ref(),
                Some(WorkspaceTab::TableData { .. })
            )
        {
            self.handle_grid_filter_key(key, mods, event.keystroke.key_char.as_deref(), cx);
            return;
        }

        if self.editor_focused
            && matches!(
                self.state.active_tab_ref(),
                Some(WorkspaceTab::SqlEditor { .. })
            )
        {
            self.handle_editor_key(key, mods, event.keystroke.key_char.as_deref(), cx);
            return;
        }

        if matches!(
            self.state.active_tab_ref(),
            Some(WorkspaceTab::TableData { .. })
        ) {
            self.handle_grid_nav_key(key, mods, cx);
        }
    }

    fn handle_grid_nav_key(&mut self, key: &str, mods: &gpui::Modifiers, cx: &mut Context<Self>) {
        if mods.control || mods.alt || mods.platform {
            return;
        }
        let tab_idx = self.state.active_tab;
        let Some(WorkspaceTab::TableData {
            result: Some(res),
            pending,
            selected_cell,
            hidden_columns,
            ..
        }) = self.state.tabs.get_mut(tab_idx)
        else {
            return;
        };

        let total_rows = res.rows.len() + pending.inserted_rows.len();
        if total_rows == 0 {
            return;
        }
        let visible_cols: Vec<usize> = (0..res.columns.len())
            .filter(|idx| !hidden_columns.contains(idx))
            .collect();
        if visible_cols.is_empty() {
            return;
        }

        let (cur_row, cur_col) = selected_cell.unwrap_or((0, visible_cols[0]));
        let cur_col_pos = visible_cols.iter().position(|c| *c == cur_col).unwrap_or(0);

        match key {
            "up" => {
                let next_row = cur_row.saturating_sub(1);
                *selected_cell = Some((next_row, visible_cols[cur_col_pos]));
                self.grid_scroll_handle
                    .scroll_to_item(next_row, ScrollStrategy::Nearest);
                cx.notify();
            }
            "down" => {
                let next_row = (cur_row + 1).min(total_rows - 1);
                *selected_cell = Some((next_row, visible_cols[cur_col_pos]));
                self.grid_scroll_handle
                    .scroll_to_item(next_row, ScrollStrategy::Nearest);
                cx.notify();
            }
            "pageup" => {
                let next_row = cur_row.saturating_sub(10);
                *selected_cell = Some((next_row, visible_cols[cur_col_pos]));
                self.grid_scroll_handle
                    .scroll_to_item(next_row, ScrollStrategy::Nearest);
                cx.notify();
            }
            "pagedown" => {
                let next_row = (cur_row + 10).min(total_rows - 1);
                *selected_cell = Some((next_row, visible_cols[cur_col_pos]));
                self.grid_scroll_handle
                    .scroll_to_item(next_row, ScrollStrategy::Nearest);
                cx.notify();
            }
            "home" => {
                *selected_cell = Some((0, visible_cols[cur_col_pos]));
                self.grid_scroll_handle
                    .scroll_to_item(0, ScrollStrategy::Top);
                cx.notify();
            }
            "end" => {
                let last = total_rows - 1;
                *selected_cell = Some((last, visible_cols[cur_col_pos]));
                self.grid_scroll_handle
                    .scroll_to_item(last, ScrollStrategy::Bottom);
                cx.notify();
            }
            "left" => {
                let next_pos = cur_col_pos.saturating_sub(1);
                *selected_cell = Some((cur_row, visible_cols[next_pos]));
                self.scroll_grid_col_into_view(next_pos);
                cx.notify();
            }
            "right" => {
                let next_pos = (cur_col_pos + 1).min(visible_cols.len() - 1);
                *selected_cell = Some((cur_row, visible_cols[next_pos]));
                self.scroll_grid_col_into_view(next_pos);
                cx.notify();
            }
            "tab" => {
                let next_pos = if mods.shift {
                    cur_col_pos.saturating_sub(1)
                } else {
                    (cur_col_pos + 1).min(visible_cols.len() - 1)
                };
                *selected_cell = Some((cur_row, visible_cols[next_pos]));
                self.scroll_grid_col_into_view(next_pos);
                cx.notify();
            }
            "enter" | "f2" => {
                let row = Self::effective_row(res, pending, cur_row);
                let val = row
                    .get(visible_cols[cur_col_pos])
                    .unwrap_or(&CellValue::Null);
                *selected_cell = Some((cur_row, visible_cols[cur_col_pos]));
                self.cell_edit = Some(InlineEditState::from_cell(
                    cur_row,
                    visible_cols[cur_col_pos],
                    val,
                ));
                cx.notify();
            }
            _ => {}
        }
    }

    /// Ajusta o scroll horizontal do Data Grid para manter a coluna selecionada visível.
    fn scroll_grid_col_into_view(&self, col_pos: usize) {
        let col_left = GRID_ROW_NUM_WIDTH + (col_pos as f32) * GRID_COL_WIDTH;
        let col_right = col_left + GRID_COL_WIDTH;
        let cur_scroll_x = (-f32::from(self.grid_x_scroll_handle.offset().x)).max(0.0);
        let view_w = f32::from(self.grid_x_scroll_handle.bounds().size.width);
        let max_x = f32::from(self.grid_x_scroll_handle.max_offset().x).max(0.0);
        if view_w <= 0.0 {
            return;
        }
        let next_x = if col_left < cur_scroll_x {
            col_left
        } else if col_right > cur_scroll_x + view_w {
            (col_right - view_w).max(0.0)
        } else {
            return;
        };
        let clamped = next_x.clamp(0.0, max_x);
        self.grid_x_scroll_handle
            .set_offset(point(px(-clamped), px(0.0)));
    }

    /// Aplica edição padrão de linha única (`Ctrl+A/C/X/V/Backspace`, substituição de seleção).
    fn apply_single_line_input_key(
        target: &mut String,
        select_all: &mut bool,
        key: &str,
        mods: &gpui::Modifiers,
        key_char: Option<&str>,
        digits_only: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let ctrl_or_cmd = mods.control || mods.platform;
        if ctrl_or_cmd && !mods.alt {
            match key {
                "a" => {
                    *select_all = !target.is_empty();
                    return true;
                }
                "c" => {
                    cx.write_to_clipboard(ClipboardItem::new_string(target.clone()));
                    return false;
                }
                "x" => {
                    cx.write_to_clipboard(ClipboardItem::new_string(target.clone()));
                    target.clear();
                    *select_all = false;
                    return true;
                }
                "v" => {
                    if let Some(item) = cx.read_from_clipboard()
                        && let Some(raw) = item.text()
                    {
                        let clean: String = raw
                            .replace("\r\n", " ")
                            .replace(['\n', '\r'], " ");
                        let filtered: String = if digits_only {
                            clean.chars().filter(|c| c.is_ascii_digit()).collect()
                        } else {
                            clean
                        };
                        if !filtered.is_empty() {
                            if *select_all {
                                target.clear();
                                *select_all = false;
                            }
                            target.push_str(&filtered);
                            return true;
                        }
                    }
                    return false;
                }
                "backspace" => {
                    target.clear();
                    *select_all = false;
                    return true;
                }
                _ => return false,
            }
        }

        if key == "backspace" || key == "delete" {
            if *select_all {
                target.clear();
                *select_all = false;
            } else {
                target.pop();
            }
            return true;
        }

        if !mods.control
            && !mods.alt
            && !mods.platform
            && let Some(ch) = key_char
            && !ch.is_empty()
            && !ch.chars().any(|c| c.is_control())
        {
            if digits_only && !ch.chars().all(|c| c.is_ascii_digit()) {
                return false;
            }
            if *select_all {
                target.clear();
                *select_all = false;
            }
            target.push_str(ch);
            return true;
        }

        if key == "space" && !digits_only && !mods.control && !mods.alt && !mods.platform {
            if *select_all {
                target.clear();
                *select_all = false;
            }
            target.push(' ');
            return true;
        }

        false
    }

    fn handle_dialog_key(
        &mut self,
        key: &str,
        mods: &gpui::Modifiers,
        key_char: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if key == "escape" {
            self.connection_dialog = None;
            self.input_select_all = false;
            cx.notify();
            return;
        }
        if key == "tab" {
            self.input_select_all = false;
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
            self.input_select_all = false;
            self.submit_connection_dialog(cx);
            return;
        }
        let mut sel_all = self.input_select_all;
        let changed = if let Some(dialog) = self.connection_dialog.as_mut() {
            let digits_only = matches!(
                dialog.active_field,
                ConnectionField::Port | ConnectionField::Timeout
            );
            let ok = Self::apply_single_line_input_key(
                dialog.active_value_mut(),
                &mut sel_all,
                key,
                mods,
                key_char,
                digits_only,
                cx,
            );
            if ok {
                dialog.error_message = None;
            }
            ok
        } else {
            false
        };
        self.input_select_all = sel_all;
        if changed {
            cx.notify();
        }
    }

    fn handle_filter_key(
        &mut self,
        key: &str,
        mods: &gpui::Modifiers,
        key_char: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if key == "escape" {
            self.filter_focused = false;
            self.input_select_all = false;
            cx.notify();
            return;
        }
        let mut current = self.state.navigator_filter.clone();
        let mut sel_all = self.input_select_all;
        let changed = Self::apply_single_line_input_key(
            &mut current,
            &mut sel_all,
            key,
            mods,
            key_char,
            false,
            cx,
        );
        self.input_select_all = sel_all;
        if changed {
            self.state.set_navigator_filter(current);
            cx.notify();
        }
    }

    fn apply_grid_page_size(&mut self, tab_idx: usize, cx: &mut Context<Self>) {
        let fallback = self
            .state
            .tabs
            .get(tab_idx)
            .and_then(|t| match t {
                WorkspaceTab::TableData { page_size, .. } => Some(*page_size),
                _ => None,
            })
            .unwrap_or(50);
        let parsed = self
            .grid_page_size_input
            .trim()
            .parse::<usize>()
            .unwrap_or(fallback)
            .clamp(PAGE_SIZE_MIN, PAGE_SIZE_MAX);
        if let Some(WorkspaceTab::TableData {
            page, page_size, ..
        }) = self.state.tabs.get_mut(tab_idx)
        {
            *page_size = parsed;
            *page = 0;
        }
        self.grid_page_size_input = parsed.to_string();
        self.grid_page_size_focused = false;
        self.input_select_all = false;
        self.load_table_page_for_tab(tab_idx, cx);
    }

    fn handle_grid_page_size_key(
        &mut self,
        key: &str,
        mods: &gpui::Modifiers,
        key_char: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let tab_idx = self.state.active_tab;
        if key == "escape" {
            if let Some(WorkspaceTab::TableData { page_size, .. }) = self.state.tabs.get(tab_idx) {
                self.grid_page_size_input = page_size.to_string();
            }
            self.grid_page_size_focused = false;
            self.input_select_all = false;
            cx.notify();
            return;
        }
        if key == "enter" {
            self.apply_grid_page_size(tab_idx, cx);
            return;
        }
        // Permite apenas dígitos e comandos de edição/clipboard
        let ctrl_or_cmd = mods.control || mods.platform;
        if !ctrl_or_cmd && key != "backspace" {
            if let Some(ch) = key_char
                && !ch.is_empty()
                && !ch.chars().all(|c| c.is_ascii_digit())
            {
                return;
            }
        }
        let mut sel_all = self.input_select_all;
        let changed = Self::apply_single_line_input_key(
            &mut self.grid_page_size_input,
            &mut sel_all,
            key,
            mods,
            key_char,
            false,
            cx,
        );
        self.input_select_all = sel_all;
        if changed {
            // Garante apenas dígitos após colar (Ctrl+V)
            self.grid_page_size_input.retain(|c| c.is_ascii_digit());
            if self.grid_page_size_input.len() > 5 {
                self.grid_page_size_input.truncate(5);
            }
            cx.notify();
        }
    }

    fn handle_grid_filter_key(
        &mut self,
        key: &str,
        mods: &gpui::Modifiers,
        key_char: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let tab_idx = self.state.active_tab;
        if key == "escape" {
            self.grid_filter_focused = false;
            self.input_select_all = false;
            cx.notify();
            return;
        }
        if key == "enter" {
            if let Some(WorkspaceTab::TableData { page, .. }) = self.state.tabs.get_mut(tab_idx) {
                *page = 0;
            }
            self.grid_filter_focused = false;
            self.input_select_all = false;
            self.load_table_page_for_tab(tab_idx, cx);
            return;
        }
        let mut sel_all = self.input_select_all;
        let changed = if let Some(WorkspaceTab::TableData { filter_where, .. }) =
            self.state.tabs.get_mut(tab_idx)
        {
            Self::apply_single_line_input_key(
                filter_where,
                &mut sel_all,
                key,
                mods,
                key_char,
                false,
                cx,
            )
        } else {
            false
        };
        self.input_select_all = sel_all;
        if changed {
            cx.notify();
        }
    }

    fn handle_cell_edit_key(
        &mut self,
        key: &str,
        mods: &gpui::Modifiers,
        key_char: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if key == "escape" {
            self.cell_edit = None;
            self.input_select_all = false;
            cx.notify();
            return;
        }
        if key == "enter" {
            self.input_select_all = false;
            self.apply_cell_edit(cx);
            return;
        }
        let mut sel_all = self.input_select_all;
        let changed = if let Some(edit) = self.cell_edit.as_mut() {
            let ok = Self::apply_single_line_input_key(
                &mut edit.buffer,
                &mut sel_all,
                key,
                mods,
                key_char,
                false,
                cx,
            );
            if ok {
                edit.set_null = false;
            }
            ok
        } else {
            false
        };
        self.input_select_all = sel_all;
        if changed {
            cx.notify();
        }
    }

    fn editor_text_origin_x(&self) -> f32 {
        let sidebar = if self.state.settings.layout.sidebar_visible {
            self.state.settings.layout.sidebar_width + 4.0
        } else {
            0.0
        };
        let gutter = if self.state.settings.editor.show_line_numbers {
            32.0 + 12.0
        } else {
            0.0
        };
        // Padding horizontal do container (p_3 = 12) + padding da linha (px_1 = 4) + borda (1)
        sidebar + 12.0 + 4.0 + 1.0 + gutter
    }

    fn editor_col_from_mouse_x(&self, mouse_x: f32, line_text: &str) -> usize {
        let font_size = self.state.settings.editor.font_size.max(10) as f32;
        let char_w = (font_size * 0.602).max(5.0);
        let rel_x = (mouse_x - self.editor_text_origin_x()).max(0.0);
        let max_col = line_text.chars().count();
        ((rel_x / char_w).round() as usize).min(max_col)
    }

    fn render_sql_tokens(
        text: &str,
        dialect: SqlDialect,
        palette: &ThemePalette,
        selected_bg: Option<gpui::Hsla>,
    ) -> AnyElement {
        if text.is_empty() {
            return div().into_any_element();
        }
        div()
            .flex()
            .items_center()
            .when_some(selected_bg, |d, bg| d.bg(bg).rounded(px(2.0)))
            .children(tokenize_line(text, dialect).into_iter().map(|tok| {
                let display = tok.text.replace(' ', "\u{00a0}");
                div()
                    .text_color(Self::token_color(tok.kind, palette))
                    .child(display)
            }))
            .into_any_element()
    }

    fn handle_editor_key(
        &mut self,
        key: &str,
        mods: &gpui::Modifiers,
        key_char: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        // Navegação no popup de autocomplete (não intercepta Shift/Ctrl+Setas de seleção)
        if !self.autocomplete_items.is_empty() && !mods.shift && !mods.control && !mods.platform {
            match key {
                "escape" => {
                    self.autocomplete_items.clear();
                    cx.notify();
                    return;
                }
                "down" => {
                    self.autocomplete_selected =
                        (self.autocomplete_selected + 1) % self.autocomplete_items.len();
                    cx.notify();
                    return;
                }
                "up" => {
                    self.autocomplete_selected = if self.autocomplete_selected == 0 {
                        self.autocomplete_items.len() - 1
                    } else {
                        self.autocomplete_selected - 1
                    };
                    cx.notify();
                    return;
                }
                "tab" | "enter" => {
                    self.accept_autocomplete(self.autocomplete_selected, cx);
                    return;
                }
                _ => {}
            }
        }

        let ctrl_or_cmd = mods.control || mods.platform;
        if ctrl_or_cmd && !mods.alt {
            match key {
                "z" => {
                    if let Some(WorkspaceTab::SqlEditor {
                        id,
                        content,
                        cursor_line,
                        cursor_col,
                        dirty,
                        ..
                    }) = self.state.tabs.get_mut(self.state.active_tab)
                    {
                        let snap = if mods.shift {
                            self.editor_history
                                .redo(*id, content, *cursor_line, *cursor_col)
                        } else {
                            self.editor_history
                                .undo(*id, content, *cursor_line, *cursor_col)
                        };
                        if let Some(s) = snap {
                            *content = s.content;
                            *cursor_line = s.cursor_line;
                            *cursor_col = s.cursor_col;
                            *dirty = true;
                            self.editor_selection_anchor = None;
                            self.autocomplete_items.clear();
                            cx.notify();
                        }
                    }
                    return;
                }
                "y" => {
                    if let Some(WorkspaceTab::SqlEditor {
                        id,
                        content,
                        cursor_line,
                        cursor_col,
                        dirty,
                        ..
                    }) = self.state.tabs.get_mut(self.state.active_tab)
                        && let Some(s) = self
                            .editor_history
                            .redo(*id, content, *cursor_line, *cursor_col)
                    {
                        *content = s.content;
                        *cursor_line = s.cursor_line;
                        *cursor_col = s.cursor_col;
                        *dirty = true;
                        self.editor_selection_anchor = None;
                        self.autocomplete_items.clear();
                        cx.notify();
                    }
                    return;
                }
                "d" => {
                    if let Some(WorkspaceTab::SqlEditor {
                        id,
                        content,
                        cursor_line,
                        cursor_col,
                        dirty,
                        ..
                    }) = self.state.tabs.get_mut(self.state.active_tab)
                    {
                        self.editor_history
                            .record(*id, content, *cursor_line, *cursor_col);
                        duplicate_line_at(content, cursor_line, cursor_col);
                        *dirty = true;
                        self.editor_selection_anchor = None;
                        self.autocomplete_items.clear();
                        cx.notify();
                    }
                    return;
                }
                "a" => {
                    if let Some(WorkspaceTab::SqlEditor {
                        content,
                        cursor_line,
                        cursor_col,
                        ..
                    }) = self.state.tabs.get_mut(self.state.active_tab)
                    {
                        self.editor_selection_anchor = Some((0, 0));
                        let (end_l, end_c) = end_position(content);
                        *cursor_line = end_l;
                        *cursor_col = end_c;
                        cx.notify();
                    }
                    return;
                }
                "c" => {
                    let to_copy = match self.state.tabs.get(self.state.active_tab) {
                        Some(WorkspaceTab::SqlEditor {
                            content,
                            cursor_line,
                            cursor_col,
                            ..
                        }) => {
                            if let Some(anchor) = self.editor_selection_anchor
                                && anchor != (*cursor_line, *cursor_col)
                            {
                                selected_text(content, anchor, (*cursor_line, *cursor_col))
                            } else {
                                content
                                    .split('\n')
                                    .nth(*cursor_line)
                                    .unwrap_or("")
                                    .to_string()
                            }
                        }
                        _ => return,
                    };
                    cx.write_to_clipboard(ClipboardItem::new_string(to_copy));
                    return;
                }
                "x" => {
                    if let Some(WorkspaceTab::SqlEditor {
                        id,
                        content,
                        cursor_line,
                        cursor_col,
                        dirty,
                        ..
                    }) = self.state.tabs.get_mut(self.state.active_tab)
                        && let Some(anchor) = self.editor_selection_anchor.take()
                        && anchor != (*cursor_line, *cursor_col)
                    {
                        self.editor_history
                            .record(*id, content, *cursor_line, *cursor_col);
                        let txt = selected_text(content, anchor, (*cursor_line, *cursor_col));
                        cx.write_to_clipboard(ClipboardItem::new_string(txt));
                        delete_selection(content, anchor, cursor_line, cursor_col);
                        *dirty = true;
                        cx.notify();
                    }
                    return;
                }
                "v" => {
                    let Some(paste_raw) = cx.read_from_clipboard().and_then(|c| c.text()) else {
                        return;
                    };
                    let paste = paste_raw.replace("\r\n", "\n").replace('\r', "\n");
                    if let Some(WorkspaceTab::SqlEditor {
                        id,
                        content,
                        cursor_line,
                        cursor_col,
                        dirty,
                        ..
                    }) = self.state.tabs.get_mut(self.state.active_tab)
                    {
                        self.editor_history
                            .record(*id, content, *cursor_line, *cursor_col);
                        if let Some(anchor) = self.editor_selection_anchor.take()
                            && anchor != (*cursor_line, *cursor_col)
                        {
                            delete_selection(content, anchor, cursor_line, cursor_col);
                        }
                        insert_text_at(content, cursor_line, cursor_col, &paste);
                        *dirty = true;
                        cx.notify();
                    }
                    return;
                }
                "backspace" => {
                    if let Some(WorkspaceTab::SqlEditor {
                        id,
                        content,
                        cursor_line,
                        cursor_col,
                        dirty,
                        ..
                    }) = self.state.tabs.get_mut(self.state.active_tab)
                    {
                        self.editor_history
                            .record(*id, content, *cursor_line, *cursor_col);
                        if let Some(anchor) = self.editor_selection_anchor.take()
                            && anchor != (*cursor_line, *cursor_col)
                        {
                            delete_selection(content, anchor, cursor_line, cursor_col);
                        } else {
                            backspace_word_at(content, cursor_line, cursor_col);
                        }
                        *dirty = true;
                        cx.notify();
                    }
                    return;
                }
                "delete" => {
                    if let Some(WorkspaceTab::SqlEditor {
                        id,
                        content,
                        cursor_line,
                        cursor_col,
                        dirty,
                        ..
                    }) = self.state.tabs.get_mut(self.state.active_tab)
                    {
                        self.editor_history
                            .record(*id, content, *cursor_line, *cursor_col);
                        if let Some(anchor) = self.editor_selection_anchor.take()
                            && anchor != (*cursor_line, *cursor_col)
                        {
                            delete_selection(content, anchor, cursor_line, cursor_col);
                        } else {
                            delete_word_at(content, *cursor_line, *cursor_col);
                        }
                        *dirty = true;
                        cx.notify();
                    }
                    return;
                }
                "left" | "right" | "up" | "down" | "home" | "end" => {
                    if let Some(WorkspaceTab::SqlEditor {
                        content,
                        cursor_line,
                        cursor_col,
                        ..
                    }) = self.state.tabs.get_mut(self.state.active_tab)
                    {
                        if mods.shift {
                            if self.editor_selection_anchor.is_none() {
                                self.editor_selection_anchor = Some((*cursor_line, *cursor_col));
                            }
                        } else {
                            self.editor_selection_anchor = None;
                        }
                        match key {
                            "left" => move_word_left(content, cursor_line, cursor_col),
                            "right" => move_word_right(content, cursor_line, cursor_col),
                            "up" => {
                                if *cursor_line > 0 {
                                    *cursor_line -= 1;
                                    clamp_cursor(content, cursor_line, cursor_col);
                                }
                            }
                            "down" => {
                                let total_lines = content.split('\n').count();
                                if *cursor_line + 1 < total_lines {
                                    *cursor_line += 1;
                                    clamp_cursor(content, cursor_line, cursor_col);
                                }
                            }
                            "home" => {
                                *cursor_line = 0;
                                *cursor_col = 0;
                            }
                            "end" => {
                                let (end_l, end_c) = end_position(content);
                                *cursor_line = end_l;
                                *cursor_col = end_c;
                            }
                            _ => {}
                        }
                        self.autocomplete_items.clear();
                        self.autocomplete_selected = 0;
                        cx.notify();
                    }
                    return;
                }
                _ => return,
            }
        }

        if mods.alt {
            return;
        }

        let mut anchor = self.editor_selection_anchor;
        let ac_was_open = !self.autocomplete_items.is_empty();
        let mut ac_action: Option<bool> = None; // Some(true) = refresh auto, Some(false) = clear
        let Some(WorkspaceTab::SqlEditor {
            id: tab_id,
            content,
            cursor_line,
            cursor_col,
            dirty,
            ..
        }) = self.state.tabs.get_mut(self.state.active_tab)
        else {
            return;
        };
        let tab_id = *tab_id;

        let clear_sel_if_present =
            |anc: &mut Option<(usize, usize)>, txt: &mut String, cl: &mut usize, cc: &mut usize| -> bool {
                if let Some(a) = anc.take()
                    && a != (*cl, *cc)
                {
                    delete_selection(txt, a, cl, cc);
                    return true;
                }
                false
            };

        match key {
            "enter" => {
                self.editor_history
                    .record(tab_id, content, *cursor_line, *cursor_col);
                clear_sel_if_present(&mut anchor, content, cursor_line, cursor_col);
                insert_newline_with_indent(content, cursor_line, cursor_col);
                *dirty = true;
                ac_action = Some(false);
            }
            "backspace" => {
                self.editor_history
                    .record(tab_id, content, *cursor_line, *cursor_col);
                if !clear_sel_if_present(&mut anchor, content, cursor_line, cursor_col) {
                    backspace_at(content, cursor_line, cursor_col);
                }
                *dirty = true;
                if ac_was_open {
                    ac_action = Some(true);
                }
            }
            "delete" => {
                self.editor_history
                    .record(tab_id, content, *cursor_line, *cursor_col);
                if !clear_sel_if_present(&mut anchor, content, cursor_line, cursor_col) {
                    delete_at(content, *cursor_line, *cursor_col);
                }
                *dirty = true;
                if ac_was_open {
                    ac_action = Some(true);
                }
            }
            "tab" => {
                self.editor_history
                    .record(tab_id, content, *cursor_line, *cursor_col);
                if mods.shift {
                    dedent_line_at(content, *cursor_line, cursor_col);
                } else {
                    clear_sel_if_present(&mut anchor, content, cursor_line, cursor_col);
                    insert_text_at(content, cursor_line, cursor_col, "    ");
                }
                *dirty = true;
                ac_action = Some(false);
            }
            "left" | "right" | "up" | "down" | "home" | "end" => {
                ac_action = Some(false);
                if mods.shift {
                    if anchor.is_none() {
                        anchor = Some((*cursor_line, *cursor_col));
                    }
                } else {
                    anchor = None;
                }
                match key {
                    "left" => {
                        if *cursor_col > 0 {
                            *cursor_col -= 1;
                        } else if *cursor_line > 0 {
                            *cursor_line -= 1;
                            *cursor_col = content
                                .split('\n')
                                .nth(*cursor_line)
                                .map(|l| l.chars().count())
                                .unwrap_or(0);
                        }
                    }
                    "right" => {
                        let line_len = content
                            .split('\n')
                            .nth(*cursor_line)
                            .map(|l| l.chars().count())
                            .unwrap_or(0);
                        let total_lines = content.split('\n').count();
                        if *cursor_col < line_len {
                            *cursor_col += 1;
                        } else if *cursor_line + 1 < total_lines {
                            *cursor_line += 1;
                            *cursor_col = 0;
                        }
                    }
                    "up" => {
                        if *cursor_line > 0 {
                            *cursor_line -= 1;
                            clamp_cursor(content, cursor_line, cursor_col);
                        }
                    }
                    "down" => {
                        let total_lines = content.split('\n').count();
                        if *cursor_line + 1 < total_lines {
                            *cursor_line += 1;
                            clamp_cursor(content, cursor_line, cursor_col);
                        }
                    }
                    "home" => *cursor_col = 0,
                    "end" => {
                        *cursor_col = content
                            .split('\n')
                            .nth(*cursor_line)
                            .map(|l| l.chars().count())
                            .unwrap_or(0);
                    }
                    _ => {}
                }
            }
            _ => {
                if let Some(ch) = key_char
                    && !ch.is_empty()
                    && !ch.chars().any(|c| c.is_control())
                {
                    self.editor_history
                        .record(tab_id, content, *cursor_line, *cursor_col);
                    clear_sel_if_present(&mut anchor, content, cursor_line, cursor_col);
                    insert_text_at(content, cursor_line, cursor_col, ch);
                    *dirty = true;
                    let triggers_ac = ch.chars().all(|c| {
                        c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '$' || c == '"'
                    });
                    ac_action = Some(triggers_ac);
                } else {
                    return;
                }
            }
        }
        self.editor_selection_anchor = anchor;
        match ac_action {
            Some(true) => {
                self.refresh_autocomplete(true, cx);
                return;
            }
            Some(false) => {
                self.autocomplete_items.clear();
                self.autocomplete_selected = 0;
            }
            None => {}
        }
        cx.notify();
    }

    fn execute_command(&mut self, command: PaletteCommand, cx: &mut Context<Self>) {
        self.open_menu = None;
        self.command_palette_open = false;

        match command {
            PaletteCommand::OpenCommandPalette => {
                self.command_palette_open = true;
            }
            PaletteCommand::OpenPreferences => {
                self.state.open_preferences_tab();
                self.editor_focused = false;
                self.filter_focused = false;
                self.prefs_ui.editing_field = None;
            }
            PaletteCommand::CheckUpdates => {
                if let Some(release) = self.available_update.clone() {
                    self.update_modal_open = true;
                    self.update_state = UpdateModalState::Available(release);
                    cx.notify();
                } else {
                    self.check_for_updates_async(true, cx);
                }
                return;
            }
            PaletteCommand::NewConnection => {
                self.open_new_connection_dialog(cx);
                return;
            }
            PaletteCommand::NewTableStructure => {
                if let Some(conn_id) = self.active_sql_connection_id() {
                    let db = self
                        .state
                        .connections
                        .iter()
                        .find(|c| c.id == conn_id)
                        .map(|c| c.database.clone())
                        .unwrap_or_else(|| "postgres".into());
                    self.open_new_table_editor(conn_id, db, "public".into(), cx);
                } else {
                    self.state.push_message(
                        true,
                        "Conecte-se a um servidor PostgreSQL para abrir o Editor DDL.",
                    );
                    self.state.select_bottom_tab(BottomPanelTab::Messages);
                    cx.notify();
                }
                return;
            }
            PaletteCommand::NewSqlTab => {
                self.state.open_sql_tab();
                self.editor_focused = true;
                self.filter_focused = false;
                self.persist_session();
            }
            PaletteCommand::ExplainCurrentSql => {
                self.run_explain_for_active_sql(false, cx);
                return;
            }
            PaletteCommand::OpenMonitoring => {
                if let Some(conn_id) = self.active_sql_connection_id() {
                    let name = self
                        .state
                        .connections
                        .iter()
                        .find(|c| c.id == conn_id)
                        .map(|c| c.name.clone())
                        .unwrap_or_else(|| "PostgreSQL".into());
                    self.open_monitoring(conn_id, &name, cx);
                } else {
                    self.state.push_message(
                        true,
                        "Conecte-se a um servidor PostgreSQL para abrir o Monitoramento.",
                    );
                    self.state.select_bottom_tab(BottomPanelTab::Messages);
                    cx.notify();
                }
                return;
            }
            PaletteCommand::OpenErDiagram => {
                if let Some(conn_id) = self.active_sql_connection_id() {
                    let db = self
                        .state
                        .connections
                        .iter()
                        .find(|c| c.id == conn_id)
                        .map(|c| c.database.clone())
                        .unwrap_or_else(|| "postgres".into());
                    self.open_erd(conn_id, db, "public".into(), cx);
                } else {
                    self.state.push_message(
                        true,
                        "Conecte-se a um servidor PostgreSQL para abrir o ER Diagram.",
                    );
                    self.state.select_bottom_tab(BottomPanelTab::Messages);
                    cx.notify();
                }
                return;
            }
            PaletteCommand::OpenDataTransfer => {
                let conn_id = self.active_sql_connection_id();
                let db = conn_id
                    .and_then(|cid| self.state.connections.iter().find(|c| c.id == cid))
                    .map(|c| c.database.clone())
                    .unwrap_or_else(|| "postgres".into());
                let source_res = match self.state.active_tab_ref() {
                    Some(WorkspaceTab::SqlEditor { last_result, .. }) => last_result.clone(),
                    Some(WorkspaceTab::TableData { result, .. }) => result.clone(),
                    _ => None,
                };
                self.open_data_transfer(
                    conn_id,
                    db,
                    "public".into(),
                    String::new(),
                    source_res,
                    TransferMode::Export,
                    cx,
                );
                return;
            }
            PaletteCommand::OpenUserManager => {
                if let Some(conn_id) = self.active_sql_connection_id() {
                    let name = self
                        .state
                        .connections
                        .iter()
                        .find(|c| c.id == conn_id)
                        .map(|c| c.name.clone())
                        .unwrap_or_else(|| "PostgreSQL".into());
                    self.open_user_manager(conn_id, &name, cx);
                } else {
                    self.state.push_message(
                        true,
                        "Conecte-se a um servidor PostgreSQL para gerenciar Usuários e Roles.",
                    );
                    self.state.select_bottom_tab(BottomPanelTab::Messages);
                    cx.notify();
                }
                return;
            }
            PaletteCommand::CloseActiveTab => {
                let active = self.state.active_tab;
                self.state.close_tab(active);
                self.autocomplete_items.clear();
                self.persist_session();
            }
            PaletteCommand::RunCurrentStatement => {
                self.run_sql(false, cx);
                return;
            }
            PaletteCommand::RunFullScript => {
                self.run_sql(true, cx);
                return;
            }
            PaletteCommand::FormatSql => {
                self.format_active_sql(cx);
                return;
            }
            PaletteCommand::SaveSqlScript => {
                self.save_active_sql_script(cx);
                return;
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
            PaletteCommand::ShowHistory => {
                self.state.select_bottom_tab(BottomPanelTab::History);
                self.persist_settings();
            }
            PaletteCommand::ClearLogs => {
                self.state.clear_logs();
            }
            PaletteCommand::Quit => {
                self.persist_session();
                cx.quit();
            }
        }
        cx.notify();
    }

    fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(drag) = self.erd_drag {
            let tab_idx = self.state.active_tab;
            if let Some(WorkspaceTab::ErDiagram {
                diagram: Some(erd), ..
            }) = self.state.tabs.get_mut(tab_idx)
            {
                let mx = f32::from(event.position.x);
                let my = f32::from(event.position.y);
                let zoom = erd.zoom.max(0.25);
                match drag {
                    ErdDragState::Table {
                        index,
                        start_mouse_x,
                        start_mouse_y,
                        orig_x,
                        orig_y,
                    } => {
                        if let Some(tbl) = erd.tables.get_mut(index) {
                            tbl.x = orig_x + (mx - start_mouse_x) / zoom;
                            tbl.y = orig_y + (my - start_mouse_y) / zoom;
                        }
                    }
                    ErdDragState::Pan {
                        start_mouse_x,
                        start_mouse_y,
                        orig_pan_x,
                        orig_pan_y,
                    } => {
                        erd.pan_x = orig_pan_x + (mx - start_mouse_x);
                        erd.pan_y = orig_pan_y + (my - start_mouse_y);
                    }
                }
                cx.notify();
            }
            return;
        }

        if let Some(drag) = self.scrollbar_drag {
            let current = match drag.target {
                ScrollbarTarget::GridY => f32::from(event.position.y),
                ScrollbarTarget::GridX | ScrollbarTarget::ResultsX => f32::from(event.position.x),
            };
            let delta_scroll =
                ((current - drag.start_mouse) / drag.track_travel.max(1.0)) * drag.max_scroll;
            let next_scroll = (drag.start_scroll + delta_scroll).clamp(0.0, drag.max_scroll);

            match drag.target {
                ScrollbarTarget::GridX => {
                    self.grid_x_scroll_handle
                        .set_offset(point(px(-next_scroll), px(0.0)));
                }
                ScrollbarTarget::ResultsX => {
                    self.results_x_scroll_handle
                        .set_offset(point(px(-next_scroll), px(0.0)));
                }
                ScrollbarTarget::GridY => {
                    let h = self.grid_scroll_handle.0.borrow().base_handle.clone();
                    let cur_x = h.offset().x;
                    h.set_offset(point(cur_x, px(-next_scroll)));
                }
            }
            cx.notify();
            return;
        }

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
        let mut changed = false;
        if self.editor_dragging {
            self.editor_dragging = false;
            if let Some(WorkspaceTab::SqlEditor {
                cursor_line,
                cursor_col,
                ..
            }) = self.state.active_tab_ref()
                && self.editor_selection_anchor == Some((*cursor_line, *cursor_col))
            {
                self.editor_selection_anchor = None;
            }
            changed = true;
        }
        if self.erd_drag.take().is_some() {
            changed = true;
        }
        if self.conn_drag_source.take().is_some() | self.conn_drag_over.take().is_some() {
            changed = true;
        }
        if self.scrollbar_drag.take().is_some() {
            changed = true;
        }
        if self.resize.take().is_some() {
            self.persist_settings();
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }

    /// Renderiza uma barra de rolagem horizontal clicável e arrastável.
    fn render_horizontal_scrollbar(
        &self,
        id_prefix: &'static str,
        handle: &ScrollHandle,
        total_content_width: f32,
        target: ScrollbarTarget,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let bounds = handle.bounds();
        let viewport_w = f32::from(bounds.size.width);
        let mut max_x = f32::from(handle.max_offset().x).max(0.0);
        if max_x <= 0.5 && viewport_w > 1.0 && total_content_width > viewport_w {
            max_x = (total_content_width - viewport_w).max(0.0);
        }
        if max_x <= 1.0 || viewport_w <= 1.0 {
            return div().into_any_element();
        }

        let scroll_x = (-f32::from(handle.offset().x)).clamp(0.0, max_x);
        let content_w = viewport_w + max_x;
        let thumb_w = ((viewport_w / content_w) * viewport_w).clamp(40.0, viewport_w);
        let track_travel = (viewport_w - thumb_w).max(1.0);
        let thumb_left = (scroll_x / max_x) * track_travel;
        let is_dragging = matches!(self.scrollbar_drag, Some(d) if d.target == target);
        let origin_x = f32::from(bounds.origin.x);
        let handle_track = handle.clone();

        div()
            .id(SharedString::from(format!("{id_prefix}-track")))
            .h(px(12.0))
            .w_full()
            .flex_shrink_0()
            .bg(palette.surface)
            .border_t_1()
            .border_color(palette.border)
            .relative()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                    let mouse_x = f32::from(event.position.x);
                    let rel_x = mouse_x - origin_x - thumb_w * 0.5;
                    let ratio = (rel_x / track_travel).clamp(0.0, 1.0);
                    let new_scroll = ratio * max_x;
                    handle_track.set_offset(point(px(-new_scroll), px(0.0)));
                    this.scrollbar_drag = Some(ScrollbarDragState {
                        target,
                        start_mouse: mouse_x,
                        start_scroll: new_scroll,
                        max_scroll: max_x,
                        track_travel,
                    });
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id(SharedString::from(format!("{id_prefix}-thumb")))
                    .absolute()
                    .top(px(2.0))
                    .bottom(px(2.0))
                    .left(px(thumb_left))
                    .w(px(thumb_w))
                    .rounded(px(4.0))
                    .bg(if is_dragging {
                        gpui::Hsla::from(palette.primary)
                    } else {
                        palette.primary_tint(0.55)
                    })
                    .hover(|h| h.bg(palette.primary))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.scrollbar_drag = Some(ScrollbarDragState {
                                target,
                                start_mouse: f32::from(event.position.x),
                                start_scroll: scroll_x,
                                max_scroll: max_x,
                                track_travel,
                            });
                            cx.notify();
                        }),
                    ),
            )
            .into_any_element()
    }

    /// Renderiza uma barra de rolagem vertical clicável e arrastável.
    fn render_vertical_scrollbar(
        &self,
        id_prefix: &'static str,
        handle: &ScrollHandle,
        target: ScrollbarTarget,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let bounds = handle.bounds();
        let viewport_h = f32::from(bounds.size.height);
        let max_y = f32::from(handle.max_offset().y).max(0.0);
        if max_y <= 1.0 || viewport_h <= 1.0 {
            return div().into_any_element();
        }

        let scroll_y = (-f32::from(handle.offset().y)).clamp(0.0, max_y);
        let content_h = viewport_h + max_y;
        let thumb_h = ((viewport_h / content_h) * viewport_h).clamp(32.0, viewport_h);
        let track_travel = (viewport_h - thumb_h).max(1.0);
        let thumb_top = (scroll_y / max_y) * track_travel;
        let is_dragging = matches!(self.scrollbar_drag, Some(d) if d.target == target);
        let origin_y = f32::from(bounds.origin.y);
        let handle_track = handle.clone();

        div()
            .id(SharedString::from(format!("{id_prefix}-track")))
            .w(px(12.0))
            .h_full()
            .flex_shrink_0()
            .bg(palette.surface)
            .border_l_1()
            .border_color(palette.border)
            .relative()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                    let mouse_y = f32::from(event.position.y);
                    let rel_y = mouse_y - origin_y - thumb_h * 0.5;
                    let ratio = (rel_y / track_travel).clamp(0.0, 1.0);
                    let new_scroll = ratio * max_y;
                    let cur_x = handle_track.offset().x;
                    handle_track.set_offset(point(cur_x, px(-new_scroll)));
                    this.scrollbar_drag = Some(ScrollbarDragState {
                        target,
                        start_mouse: mouse_y,
                        start_scroll: new_scroll,
                        max_scroll: max_y,
                        track_travel,
                    });
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id(SharedString::from(format!("{id_prefix}-thumb")))
                    .absolute()
                    .left(px(2.0))
                    .right(px(2.0))
                    .top(px(thumb_top))
                    .h(px(thumb_h))
                    .rounded(px(4.0))
                    .bg(if is_dragging {
                        gpui::Hsla::from(palette.primary)
                    } else {
                        palette.primary_tint(0.55)
                    })
                    .hover(|h| h.bg(palette.primary))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.scrollbar_drag = Some(ScrollbarDragState {
                                target,
                                start_mouse: f32::from(event.position.y),
                                start_scroll: scroll_y,
                                max_scroll: max_y,
                                track_travel,
                            });
                            cx.notify();
                        }),
                    ),
            )
            .into_any_element()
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

    fn token_color(kind: TokenKind, palette: &ThemePalette) -> gpui::Rgba {
        match kind {
            TokenKind::Keyword => palette.primary,
            TokenKind::DataType => palette.warning,
            TokenKind::Function => palette.warning,
            TokenKind::String => palette.success,
            TokenKind::Number => palette.warning,
            TokenKind::Comment => palette.text_secondary,
            _ => palette.text_primary,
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
        let can_open_data = matches!(
            node.kind,
            MetadataNodeKind::Table | MetadataNodeKind::View | MetadataNodeKind::MaterializedView
        ) && node.database.is_some()
            && node.schema.is_some();
        let open_db = node.database.clone().unwrap_or_default();
        let open_schema = node.schema.clone().unwrap_or_default();
        let open_table = node.name.clone();
        let open_data_id = format!("open-data-{node_id}");
        let open_ddl_id = format!("open-ddl-{node_id}");
        let new_tbl_id = format!("new-tbl-{node_id}");
        let is_schema = node.kind == MetadataNodeKind::Schema && node.database.is_some();
        let is_table = node.kind == MetadataNodeKind::Table
            && node.database.is_some()
            && node.schema.is_some();
        let sch_db = node.database.clone().unwrap_or_default();
        let sch_name = node.name.clone();
        let erd_db = sch_db.clone();
        let erd_schema = sch_name.clone();
        let open_erd_id = format!("open-erd-{node_id}");
        let ddl_db = open_db.clone();
        let ddl_schema = open_schema.clone();
        let ddl_table = open_table.clone();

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
                        .flex_1()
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
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .flex_shrink_0()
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
                        })
                        .when(is_table, |s| {
                            s.child(
                                div()
                                    .id(SharedString::from(open_ddl_id))
                                    .p(px(2.0))
                                    .rounded(px(3.0))
                                    .hover(|h| h.bg(palette.primary_tint(0.22)))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.open_table_structure(
                                            conn_id,
                                            ddl_db.clone(),
                                            ddl_schema.clone(),
                                            ddl_table.clone(),
                                            cx,
                                        );
                                    }))
                                    .child(icon(IconName::Edit, 11.0, palette.text_secondary)),
                            )
                        })
                        .when(can_open_data, |s| {
                            s.child(
                                div()
                                    .id(SharedString::from(open_data_id))
                                    .p(px(2.0))
                                    .rounded(px(3.0))
                                    .hover(|h| h.bg(palette.primary_tint(0.22)))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.open_table_data(
                                            conn_id,
                                            open_db.clone(),
                                            open_schema.clone(),
                                            open_table.clone(),
                                            cx,
                                        );
                                    }))
                                    .child(icon(IconName::Table, 11.0, palette.primary)),
                            )
                        })
                        .when(is_schema, |s| {
                            s.child(
                                div()
                                    .id(SharedString::from(open_erd_id))
                                    .p(px(2.0))
                                    .rounded(px(3.0))
                                    .hover(|h| h.bg(palette.primary_tint(0.22)))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.open_erd(
                                            conn_id,
                                            erd_db.clone(),
                                            erd_schema.clone(),
                                            cx,
                                        );
                                    }))
                                    .child(icon(IconName::LayoutLeft, 11.0, palette.warning)),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(new_tbl_id))
                                    .p(px(2.0))
                                    .rounded(px(3.0))
                                    .hover(|h| h.bg(palette.primary_tint(0.22)))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.open_new_table_editor(
                                            conn_id,
                                            sch_db.clone(),
                                            sch_name.clone(),
                                            cx,
                                        );
                                    }))
                                    .child(icon(IconName::Add, 11.0, palette.primary)),
                            )
                        }),
                ),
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
                    label: "Salvar script SQL",
                    shortcut: "Ctrl+S",
                    icon_name: IconName::Save,
                    kind: MenuEntryAction::Command(PaletteCommand::SaveSqlScript),
                },
                MenuEntry {
                    label: "Fechar aba ativa",
                    shortcut: "Ctrl+W",
                    icon_name: IconName::Close,
                    kind: MenuEntryAction::Command(PaletteCommand::CloseActiveTab),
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
                    label: "Executar Instrução SQL",
                    shortcut: "Ctrl+Enter",
                    icon_name: IconName::Play,
                    kind: MenuEntryAction::Command(PaletteCommand::RunCurrentStatement),
                },
                MenuEntry {
                    label: "Executar Script Completo",
                    shortcut: "Ctrl+Shift+Enter",
                    icon_name: IconName::Play,
                    kind: MenuEntryAction::Command(PaletteCommand::RunFullScript),
                },
                MenuEntry {
                    label: "Formatar SQL",
                    shortcut: "Ctrl+Shift+F",
                    icon_name: IconName::Magic,
                    kind: MenuEntryAction::Command(PaletteCommand::FormatSql),
                },
                MenuEntry {
                    label: "Nova Tabela (Editor DDL)",
                    shortcut: "",
                    icon_name: IconName::Table,
                    kind: MenuEntryAction::Command(PaletteCommand::NewTableStructure),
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
                    label: "Ver Histórico (Query Manager)",
                    shortcut: "",
                    icon_name: IconName::History,
                    kind: MenuEntryAction::Command(PaletteCommand::ShowHistory),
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
                    label: "Execution Plan (EXPLAIN)",
                    shortcut: "",
                    icon_name: IconName::Flashlight,
                    kind: MenuEntryAction::Command(PaletteCommand::ExplainCurrentSql),
                },
                MenuEntry {
                    label: "Monitoramento (Sessões / Locks)",
                    shortcut: "",
                    icon_name: IconName::TerminalBox,
                    kind: MenuEntryAction::Command(PaletteCommand::OpenMonitoring),
                },
                MenuEntry {
                    label: "ER Diagram do Schema",
                    shortcut: "",
                    icon_name: IconName::LayoutLeft,
                    kind: MenuEntryAction::Command(PaletteCommand::OpenErDiagram),
                },
                MenuEntry {
                    label: "Data Transfer (Import / Export)",
                    shortcut: "",
                    icon_name: IconName::Refresh,
                    kind: MenuEntryAction::Command(PaletteCommand::OpenDataTransfer),
                },
                MenuEntry {
                    label: "Usuários, Roles e Grants",
                    shortcut: "",
                    icon_name: IconName::User,
                    kind: MenuEntryAction::Command(PaletteCommand::OpenUserManager),
                },
            ],
            MenuKind::Ajuda => vec![
                MenuEntry {
                    label: "Verificar Atualizações...",
                    shortcut: "",
                    icon_name: IconName::Refresh,
                    kind: MenuEntryAction::Command(PaletteCommand::CheckUpdates),
                },
                MenuEntry {
                    label: "Preferências",
                    shortcut: "Ctrl+,",
                    icon_name: IconName::Settings,
                    kind: MenuEntryAction::Command(PaletteCommand::OpenPreferences),
                },
            ],
        }
    }

    fn render_menu_bar(
        &self,
        window: &Window,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let is_maximized = window.is_maximized();
        div()
            .h(px(34.0))
            .w_full()
            .bg(palette.surface)
            .border_b_1()
            .border_color(palette.border)
            .pl_3()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .pr_2()
                            .child(brand_icon(18.0))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child("KORO"),
                            ),
                    )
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
            // Área central arrastável (Client-Side Decorations)
            .child(
                div()
                    .id("titlebar-drag")
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag)
                    .on_mouse_down(MouseButton::Left, |ev, window, _| {
                        if ev.click_count >= 2 {
                            window.zoom_window();
                        } else {
                            window.start_window_move();
                        }
                    }),
            )
            // Controles próprios da janela: Minimizar, Maximizar/Restaurar e Fechar
            .child(
                div()
                    .h_full()
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .child(
                        div()
                            .id("win-btn-min")
                            .w(px(36.0))
                            .h_full()
                            .window_control_area(WindowControlArea::Min)
                            .cursor_pointer()
                            .hover(|h| h.bg(palette.surface_elevated))
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(|_, window, _| {
                                window.minimize_window();
                            })
                            .child(
                                div()
                                    .w(px(10.0))
                                    .h(px(1.5))
                                    .bg(palette.text_secondary),
                            ),
                    )
                    .child(
                        div()
                            .id("win-btn-max")
                            .w(px(36.0))
                            .h_full()
                            .window_control_area(WindowControlArea::Max)
                            .cursor_pointer()
                            .hover(|h| h.bg(palette.surface_elevated))
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(|_, window, _| {
                                window.zoom_window();
                            })
                            .child(if is_maximized {
                                div()
                                    .relative()
                                    .w(px(11.0))
                                    .h(px(11.0))
                                    .child(
                                        div()
                                            .absolute()
                                            .top_0()
                                            .right_0()
                                            .w(px(8.0))
                                            .h(px(8.0))
                                            .border_1()
                                            .border_color(palette.text_secondary),
                                    )
                                    .child(
                                        div()
                                            .absolute()
                                            .bottom_0()
                                            .left_0()
                                            .w(px(8.0))
                                            .h(px(8.0))
                                            .bg(palette.surface)
                                            .border_1()
                                            .border_color(palette.text_secondary),
                                    )
                            } else {
                                div()
                                    .w(px(10.0))
                                    .h(px(10.0))
                                    .border_1()
                                    .border_color(palette.text_secondary)
                            }),
                    )
                    .child(
                        div()
                            .id("win-btn-close")
                            .w(px(40.0))
                            .h_full()
                            .window_control_area(WindowControlArea::Close)
                            .cursor_pointer()
                            .hover(|h| h.bg(palette.error))
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.persist_session();
                                cx.quit();
                            }))
                            .child(icon(IconName::Close, 14.0, palette.text_secondary)),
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
                            .id("tb-run-sql")
                            .px_2()
                            .py_1()
                            .rounded(px(5.0))
                            .border_1()
                            .border_color(palette.border)
                            .bg(palette.surface)
                            .hover(|h| h.border_color(palette.success))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_1()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.execute_command(PaletteCommand::RunCurrentStatement, cx);
                            }))
                            .child(icon(IconName::Play, 13.0, palette.success))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child("Executar"),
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
                                    .tooltip(action_tooltip(
                                        "Nova Conexão",
                                        "Abre o assistente para criar e configurar uma nova conexão de banco de dados.",
                                        palette,
                                    ))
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
                                    .tooltip(action_tooltip(
                                        "Atualizar Metadados",
                                        "Recarrega schemas, tabelas e objetos da conexão selecionada.",
                                        palette,
                                    ))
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
                                this.editor_focused = false;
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
                            .tooltip(action_tooltip(
                                if fav_only {
                                    "Mostrar Todas as Conexões"
                                } else {
                                    "Filtrar Favoritas"
                                },
                                if fav_only {
                                    "Exibe todas as conexões salvas na lista."
                                } else {
                                    "Exibe apenas as conexões marcadas como favoritas."
                                },
                                palette,
                            ))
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
                                            div().text_xs().text_color(palette.text_primary).child(
                                                if self.state.connections.is_empty() {
                                                    "Nenhuma conexão salva"
                                                } else {
                                                    "Nenhum resultado para o filtro"
                                                },
                                            ),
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
                                                    .child("Criar Nova Conexão"),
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
                        let is_drag_source = self.conn_drag_source == Some(id);
                        let is_drag_target = self.conn_drag_source.is_some_and(|s| s != id)
                            && self.conn_drag_over == Some(id);
                        let roots = self
                            .state
                            .navigator_trees
                            .get(&id)
                            .cloned()
                            .unwrap_or_default();

                        div()
                            .id(SharedString::from(format!("conn-card-{id}")))
                            .w_full()
                            .overflow_hidden()
                            .rounded(px(6.0))
                            .border_1()
                            .border_color(if is_drag_target || is_connected {
                                palette.primary
                            } else {
                                palette.border
                            })
                            .bg(if is_drag_target {
                                palette.primary_tint(0.12)
                            } else if is_drag_source {
                                palette.primary_tint(0.06)
                            } else {
                                gpui::Hsla::from(palette.background)
                            })
                            .p_2()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.conn_drag_source = Some(id);
                                    this.conn_drag_over = Some(id);
                                    cx.notify();
                                }),
                            )
                            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                                if this.conn_drag_source.is_some()
                                    && this.conn_drag_over != Some(id)
                                {
                                    this.conn_drag_over = Some(id);
                                    cx.notify();
                                }
                            }))
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    if let Some(src) = this.conn_drag_source.take() {
                                        this.conn_drag_over = None;
                                        if src != id && this.state.reorder_connection(src, id) {
                                            this.persist_connections();
                                        }
                                        cx.stop_propagation();
                                        cx.notify();
                                    }
                                }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_1()
                                    .min_w_0()
                                    .cursor_grab()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .flex_1()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "conn-driver-{id}"
                                                    )))
                                                    .relative()
                                                    .size(px(22.0))
                                                    .flex_shrink_0()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .tooltip(action_tooltip(
                                                        format!(
                                                            "{} • {}",
                                                            conn.driver.display_name(),
                                                            if is_connecting {
                                                                "Conectando..."
                                                            } else if is_connected {
                                                                "Online"
                                                            } else {
                                                                "Offline"
                                                            }
                                                        ),
                                                        format!(
                                                            "Endpoint: {} — arraste o card para reordenar.",
                                                            conn.endpoint_label()
                                                        ),
                                                        palette,
                                                    ))
                                                    .child(driver_logo(conn.driver, 18.0))
                                                    .child(
                                                        div()
                                                            .absolute()
                                                            .right_0()
                                                            .bottom_0()
                                                            .size(px(7.0))
                                                            .rounded(px(4.0))
                                                            .border_1()
                                                            .border_color(palette.background)
                                                            .bg(if is_connected {
                                                                palette.success
                                                            } else if is_connecting {
                                                                palette.warning
                                                            } else {
                                                                palette.border
                                                            }),
                                                    ),
                                            )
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
                                            .flex_shrink_0()
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation();
                                            })
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!("fav-{id}")))
                                                    .p(px(2.0))
                                                    .rounded(px(3.0))
                                                    .cursor_pointer()
                                                    .hover(|h| h.bg(palette.surface_elevated))
                                                    .tooltip(action_tooltip(
                                                        if is_fav {
                                                            "Remover dos Favoritos"
                                                        } else {
                                                            "Favoritar Conexão"
                                                        },
                                                        if is_fav {
                                                            "Remove esta conexão da lista de favoritas."
                                                        } else {
                                                            "Marca esta conexão como favorita para acesso rápido."
                                                        },
                                                        palette,
                                                    ))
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
                                                    .id(SharedString::from(format!(
                                                        "conn-toggle-{id}"
                                                    )))
                                                    .p(px(2.0))
                                                    .rounded(px(3.0))
                                                    .cursor_pointer()
                                                    .hover(|h| h.bg(palette.surface_elevated))
                                                    .tooltip(action_tooltip(
                                                        if is_connected {
                                                            "Desconectar"
                                                        } else {
                                                            "Conectar"
                                                        },
                                                        if is_connected {
                                                            "Encerra a sessão ativa com este banco de dados."
                                                        } else {
                                                            "Estabelece conexão e carrega os metadados do banco."
                                                        },
                                                        palette,
                                                    ))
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
                                                    .tooltip(action_tooltip(
                                                        "Editar Conexão",
                                                        "Altera host, porta, credenciais, SSL ou propriedades desta conexão.",
                                                        palette,
                                                    ))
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
                                                    .tooltip(action_tooltip(
                                                        "Duplicar Conexão",
                                                        "Cria uma cópia desta conexão com as mesmas configurações.",
                                                        palette,
                                                    ))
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
                                                    .tooltip(action_tooltip(
                                                        "Excluir Conexão",
                                                        "Remove permanentemente esta conexão da lista salva.",
                                                        palette,
                                                    ))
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
                                    .gap_2()
                                    .min_w_0()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .child(conn.endpoint_label()),
                                    )
                                    .child(
                                        div().flex_shrink_0().child(if is_connecting {
                                            "Conectando..."
                                        } else if is_connected {
                                            "Online"
                                        } else {
                                            "Offline"
                                        }),
                                    ),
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
                                            roots.iter().map(|n| {
                                                self.render_metadata_node(n, 0, palette, cx)
                                            }),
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
            .child(div().flex().items_center().h_full().children(
                self.state.tabs.iter().enumerate().map(|(idx, tab)| {
                    let is_active = idx == self.state.active_tab;
                    let title = match tab {
                        WorkspaceTab::SqlEditor {
                            title, dirty: true, ..
                        } => {
                            format!("{title} *")
                        }
                        WorkspaceTab::TableData { title, pending, .. } if !pending.is_empty() => {
                            format!("{title} *")
                        }
                        other => other.title().to_string(),
                    };
                    let tab_icon = match tab {
                        WorkspaceTab::Welcome => IconName::Database,
                        WorkspaceTab::SqlEditor { .. } => IconName::FileCode,
                        WorkspaceTab::TableData { .. } => IconName::Table,
                        WorkspaceTab::TableStructure { .. } => IconName::Edit,
                        WorkspaceTab::ExecutionPlan { .. } => IconName::Flashlight,
                        WorkspaceTab::Monitoring { .. } => IconName::TerminalBox,
                        WorkspaceTab::ErDiagram { .. } => IconName::LayoutLeft,
                        WorkspaceTab::DataTransfer { .. } => IconName::Refresh,
                        WorkspaceTab::UserManager { .. } => IconName::User,
                        WorkspaceTab::Preferences => IconName::Settings,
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
                            this.editor_focused = matches!(
                                this.state.active_tab_ref(),
                                Some(WorkspaceTab::SqlEditor { .. })
                            );
                            this.autocomplete_items.clear();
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
                                    this.autocomplete_items.clear();
                                    cx.notify();
                                }))
                                .child(icon(IconName::Close, 12.0, palette.text_secondary)),
                        )
                }),
            ))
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
    ) -> AnyElement {
        match self.state.active_tab_ref() {
            Some(WorkspaceTab::SqlEditor {
                content,
                cursor_line,
                cursor_col,
                running,
                ..
            }) => self
                .render_sql_editor(
                    content.clone(),
                    *cursor_line,
                    *cursor_col,
                    *running,
                    palette,
                    cx,
                )
                .into_any_element(),
            Some(WorkspaceTab::TableData { .. }) => {
                self.render_table_data_tab(palette, cx).into_any_element()
            }
            Some(WorkspaceTab::TableStructure { .. }) => self
                .render_table_structure_tab(palette, cx)
                .into_any_element(),
            Some(WorkspaceTab::ExecutionPlan { .. }) => self
                .render_execution_plan_tab(palette, cx)
                .into_any_element(),
            Some(WorkspaceTab::Monitoring { .. }) => {
                self.render_monitoring_tab(palette, cx).into_any_element()
            }
            Some(WorkspaceTab::ErDiagram { .. }) => {
                self.render_erd_tab(palette, cx).into_any_element()
            }
            Some(WorkspaceTab::DataTransfer { .. }) => self
                .render_data_transfer_tab(palette, cx)
                .into_any_element(),
            Some(WorkspaceTab::UserManager { .. }) => {
                self.render_user_manager_tab(palette, cx).into_any_element()
            }
            Some(WorkspaceTab::Preferences) => {
                self.render_preferences_tab(palette, cx).into_any_element()
            }
            _ => self.render_welcome_content(palette, cx).into_any_element(),
        }
    }

    fn truncate_grid_cell(text: &str, max_chars: usize) -> String {
        let mut out = String::with_capacity(text.len().min(max_chars + 4));
        let mut count = 0usize;
        for ch in text.chars() {
            if count >= max_chars {
                out.push('…');
                return out;
            }
            if ch == '\n' || ch == '\r' {
                out.push(' ');
            } else {
                out.push(ch);
            }
            count += 1;
        }
        out
    }

    fn render_table_data_tab(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tab_idx = self.state.active_tab;
        let Some(WorkspaceTab::TableData {
            connection_id: dg_conn_id,
            database: dg_database,
            schema: dg_schema,
            table: dg_table,
            page,
            page_size,
            sort,
            filter_where,
            primary_key_columns,
            result,
            has_more,
            loading,
            pending,
            selected_cell,
            hidden_columns,
            ..
        }) = self.state.active_tab_ref()
        else {
            return div().flex_1().into_any_element();
        };

        let dg_conn_id = *dg_conn_id;
        let dg_database = dg_database.clone();
        let dg_schema = dg_schema.clone();
        let dg_table = dg_table.clone();

        let page = *page;
        let page_size = *page_size;
        let has_more = *has_more;
        let loading = *loading;
        let filter_where = filter_where.clone();
        let pending_count = pending.total_count();
        let has_pk = !primary_key_columns.is_empty();
        let hidden_count = hidden_columns.len();
        let selected_cell = *selected_cell;
        let sort_clone = sort.clone();

        let (visible_cols, total_rows, inspector_info) = match result {
            Some(res) => {
                let cols: Vec<(usize, String, String)> = res
                    .columns
                    .iter()
                    .enumerate()
                    .filter(|(idx, _)| !hidden_columns.contains(idx))
                    .map(|(idx, c)| (idx, c.name.clone(), c.type_name.clone()))
                    .collect();
                let total = res.rows.len() + pending.inserted_rows.len();
                let insp = selected_cell.and_then(|(r_idx, c_idx)| {
                    let col = res.columns.get(c_idx)?;
                    let row = Self::effective_row(res, pending, r_idx);
                    let cell = row.get(c_idx).unwrap_or(&CellValue::Null);
                    Some((
                        col.name.clone(),
                        col.type_name.clone(),
                        pretty_inspect_value(cell, &col.type_name),
                        cell.clone(),
                    ))
                });
                (cols, total, insp)
            }
            None => (Vec::new(), 0, None),
        };

        let list_element: AnyElement = match result {
            None => div()
                .flex_1()
                .p_4()
                .text_xs()
                .text_color(palette.text_secondary)
                .child(if loading {
                    "Carregando registros do servidor..."
                } else {
                    "Sem dados carregados."
                })
                .into_any_element(),
            Some(res) => {
                let res_clone = res.clone();
                let pending_clone = pending.clone();
                let cols_clone = visible_cols.clone();
                let palette_copy = *palette;
                let entity = cx.entity().clone();

                uniform_list("table-data-virtual-list", total_rows, move |range, _, _| {
                    range
                        .map(|r_idx| {
                            let is_inserted = r_idx >= res_clone.rows.len();
                            let is_deleted =
                                !is_inserted && pending_clone.deleted_rows.contains(&r_idx);
                            let row = Self::effective_row(&res_clone, &pending_clone, r_idx);
                            let bg = if is_deleted {
                                palette_copy.background
                            } else if r_idx % 2 == 1 {
                                palette_copy.background
                            } else {
                                palette_copy.surface
                            };

                            div()
                                .id(SharedString::from(format!("td-row-{r_idx}")))
                                .h(px(26.0))
                                .w_full()
                                .bg(bg)
                                .border_b_1()
                                .border_color(palette_copy.border)
                                .flex()
                                .items_center()
                                .child(
                                    div()
                                        .w(px(GRID_ROW_NUM_WIDTH))
                                        .flex_shrink_0()
                                        .px_2()
                                        .text_xs()
                                        .text_color(if is_deleted {
                                            palette_copy.error
                                        } else if is_inserted {
                                            palette_copy.success
                                        } else {
                                            palette_copy.text_secondary
                                        })
                                        .child(if is_deleted {
                                            format!("-{}", r_idx + 1)
                                        } else if is_inserted {
                                            "+".to_string()
                                        } else {
                                            format!("{}", page * page_size + r_idx + 1)
                                        }),
                                )
                                .children(cols_clone.iter().map(|(c_idx, _, _)| {
                                    let c_idx = *c_idx;
                                    let cell = row.get(c_idx).unwrap_or(&CellValue::Null);
                                    let is_edited =
                                        pending_clone.updated_cells.contains_key(&(r_idx, c_idx));
                                    let is_sel = selected_cell == Some((r_idx, c_idx));
                                    let entity_clone = entity.clone();

                                    div()
                                        .id(SharedString::from(format!("td-c-{r_idx}-{c_idx}")))
                                        .w(px(GRID_COL_WIDTH))
                                        .flex_shrink_0()
                                        .h_full()
                                        .px_2()
                                        .border_r_1()
                                        .border_color(palette_copy.border)
                                        .when(is_sel, |s| s.bg(palette_copy.primary_tint(0.22)))
                                        .when(!is_sel && is_edited, |s| {
                                            s.bg(palette_copy.primary_tint(0.12))
                                        })
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .text_xs()
                                        .truncate()
                                        .text_color(if is_deleted {
                                            palette_copy.error
                                        } else if cell.is_null() {
                                            palette_copy.warning
                                        } else if is_inserted {
                                            palette_copy.success
                                        } else {
                                            palette_copy.text_primary
                                        })
                                        .on_click(move |_, _, cx| {
                                            entity_clone.update(cx, |this, cx| {
                                                this.grid_filter_focused = false;
                                                this.grid_page_size_focused = false;
                                                this.editor_focused = false;
                                                this.cell_edit = None;
                                                if let Some(WorkspaceTab::TableData {
                                                    selected_cell,
                                                    ..
                                                }) = this.state.tabs.get_mut(tab_idx)
                                                {
                                                    *selected_cell = Some((r_idx, c_idx));
                                                }
                                                cx.notify();
                                            });
                                        })
                                        .child(Self::truncate_grid_cell(&cell.display_text(), 120))
                                }))
                        })
                        .collect()
                })
                .track_scroll(&self.grid_scroll_handle)
                .size_full()
                .into_any_element()
            }
        };

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .bg(palette.background)
            .flex()
            .flex_col()
            // Toolbar de filtro, paginação, edição e cópia
            .child(
                div()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(palette.border)
                    .bg(palette.surface)
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id("dg-filter")
                                    .w(px(240.0))
                                    .h(px(26.0))
                                    .px_2()
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(if self.grid_filter_focused {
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
                                        this.grid_filter_focused = true;
                                        this.grid_page_size_focused = false;
                                        this.filter_focused = false;
                                        this.editor_focused = false;
                                        this.cell_edit = None;
                                        cx.notify();
                                    }))
                                    .child(icon(IconName::Filter, 12.0, palette.primary))
                                    .child(
                                        div()
                                            .text_xs()
                                            .truncate()
                                            .text_color(if filter_where.is_empty() {
                                                palette.text_secondary
                                            } else {
                                                palette.text_primary
                                            })
                                            .child(if filter_where.is_empty() {
                                                "Filtro WHERE (Enter)".to_string()
                                            } else {
                                                filter_where
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("dg-refresh")
                                    .p_1()
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .cursor_pointer()
                                    .hover(|h| h.border_color(palette.primary))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.load_table_page_for_tab(tab_idx, cx);
                                    }))
                                    .child(icon(IconName::Refresh, 13.0, palette.primary)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .id("dg-add-row")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(WorkspaceTab::TableData {
                                            result: Some(res),
                                            pending,
                                            ..
                                        }) = this.state.tabs.get_mut(tab_idx)
                                        {
                                            pending.stage_insert_row(res.columns.len());
                                            cx.notify();
                                        }
                                    }))
                                    .child("+ Linha"),
                            )
                            .child(
                                div()
                                    .id("dg-dup-row")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(WorkspaceTab::TableData {
                                            result: Some(res),
                                            pending,
                                            selected_cell: Some((r_idx, _)),
                                            ..
                                        }) = this.state.tabs.get_mut(tab_idx)
                                        {
                                            let dup = Self::effective_row(res, pending, *r_idx);
                                            pending.stage_duplicate_row(dup);
                                            cx.notify();
                                        }
                                    }))
                                    .child("Duplicar"),
                            )
                            .child(
                                div()
                                    .id("dg-del-row")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.error)
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.error)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(WorkspaceTab::TableData {
                                            result: Some(res),
                                            pending,
                                            selected_cell: Some((r_idx, _)),
                                            ..
                                        }) = this.state.tabs.get_mut(tab_idx)
                                            && *r_idx < res.rows.len()
                                        {
                                            pending.toggle_delete_row(*r_idx);
                                            cx.notify();
                                        }
                                    }))
                                    .child("Excluir"),
                            )
                            .when(pending_count > 0, |s| {
                                s.child(
                                    div()
                                        .id("dg-save")
                                        .px_2()
                                        .py(px(3.0))
                                        .rounded(px(4.0))
                                        .bg(palette.primary)
                                        .hover(|h| h.bg(palette.primary_hover))
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(palette.text_on_primary)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.save_table_changes(cx);
                                        }))
                                        .child(format!("Salvar ({pending_count})")),
                                )
                                .child(
                                    div()
                                        .id("dg-discard")
                                        .px_2()
                                        .py(px(3.0))
                                        .rounded(px(4.0))
                                        .border_1()
                                        .border_color(palette.border)
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(palette.text_secondary)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(WorkspaceTab::TableData {
                                                pending, ..
                                            }) = this.state.tabs.get_mut(tab_idx)
                                            {
                                                pending.discard_all();
                                                this.cell_edit = None;
                                                cx.notify();
                                            }
                                        }))
                                        .child("Descartar"),
                                )
                            })
                            .child(
                                div()
                                    .id("dg-copy-csv")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.copy_selected_row_csv(cx);
                                    }))
                                    .child("CSV"),
                            )
                            .child(
                                div()
                                    .id("dg-copy-ins")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.copy_selected_row_insert(cx);
                                    }))
                                    .child("INSERT"),
                            )
                            .child({
                                let db = dg_database.clone();
                                let sc = dg_schema.clone();
                                let tbl = dg_table.clone();
                                div()
                                    .id("dg-export")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.primary)
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let res = match this.state.tabs.get(tab_idx) {
                                            Some(WorkspaceTab::TableData { result, .. }) => {
                                                result.clone()
                                            }
                                            _ => None,
                                        };
                                        this.open_data_transfer(
                                            Some(dg_conn_id),
                                            db.clone(),
                                            sc.clone(),
                                            tbl.clone(),
                                            res,
                                            TransferMode::Export,
                                            cx,
                                        );
                                    }))
                                    .child("Exportar")
                            })
                            .child({
                                let db = dg_database.clone();
                                let sc = dg_schema.clone();
                                let tbl = dg_table.clone();
                                div()
                                    .id("dg-import")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .hover(|h| h.border_color(palette.primary))
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_data_transfer(
                                            Some(dg_conn_id),
                                            db.clone(),
                                            sc.clone(),
                                            tbl.clone(),
                                            None,
                                            TransferMode::Import,
                                            cx,
                                        );
                                    }))
                                    .child("Importar")
                            })
                            .when(hidden_count > 0, |s| {
                                s.child(
                                    div()
                                        .id("dg-show-cols")
                                        .px_2()
                                        .py(px(3.0))
                                        .rounded(px(4.0))
                                        .border_1()
                                        .border_color(palette.primary)
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(palette.primary)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(WorkspaceTab::TableData {
                                                hidden_columns,
                                                ..
                                            }) = this.state.tabs.get_mut(tab_idx)
                                            {
                                                hidden_columns.clear();
                                                cx.notify();
                                            }
                                        }))
                                        .child(format!("Mostrar +{hidden_count}")),
                                )
                            }),
                    ),
            )
            // Área do grid com scroll horizontal (X) sincronizado entre cabeçalho e linhas,
            // scroll vertical (Y) virtualizado e barras de rolagem visuais arrastáveis
            .child({
                let total_grid_width_f32 =
                    GRID_ROW_NUM_WIDTH + (visible_cols.len() as f32) * GRID_COL_WIDTH;
                let total_grid_width = px(total_grid_width_f32);
                let grid_y_handle = self.grid_scroll_handle.0.borrow().base_handle.clone();
                let y_scrollbar = self.render_vertical_scrollbar(
                    "dg-scroll-y",
                    &grid_y_handle,
                    ScrollbarTarget::GridY,
                    palette,
                    cx,
                );
                let x_scrollbar = self.render_horizontal_scrollbar(
                    "dg-scroll-x",
                    &self.grid_x_scroll_handle,
                    total_grid_width_f32,
                    ScrollbarTarget::GridX,
                    palette,
                    cx,
                );

                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .flex()
                            .overflow_hidden()
                            .child(
                                div()
                                    .id("table-data-scroll-x")
                                    .flex_1()
                                    .min_h_0()
                                    .w_full()
                                    .overflow_x_scroll()
                                    .track_scroll(&self.grid_x_scroll_handle)
                                    .on_scroll(cx.listener(|_, _, _, cx| {
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .min_w(total_grid_width)
                                            .w_full()
                                            .h_full()
                                            .flex()
                                            .flex_col()
                                            // Cabeçalho de colunas clicável (sort no banco + ocultar)
                                            .child(
                                                div()
                                                    .h(px(28.0))
                                                    .w_full()
                                                    .bg(palette.surface_elevated)
                                                    .border_b_1()
                                                    .border_color(palette.border)
                                                    .flex()
                                                    .items_center()
                                                    .child(
                                                        div()
                                                            .w(px(GRID_ROW_NUM_WIDTH))
                                                            .flex_shrink_0()
                                                            .px_2()
                                                            .text_xs()
                                                            .text_color(palette.text_secondary)
                                                            .child("#"),
                                                    )
                                                    .children(visible_cols.iter().map(
                                                        |(c_idx, name, ty)| {
                                                            let col_idx = *c_idx;
                                                            let col_name = name.clone();
                                                            let sort_indicator = sort_clone
                                                                .as_ref()
                                                                .filter(|s| s.column == *name)
                                                                .map(|s| s.direction.as_sql())
                                                                .unwrap_or("");

                                                            div()
                                                                .id(SharedString::from(format!(
                                                                    "dg-hdr-{col_idx}"
                                                                )))
                                                                .w(px(GRID_COL_WIDTH))
                                                                .flex_shrink_0()
                                                                .h_full()
                                                                .px_2()
                                                                .border_r_1()
                                                                .border_color(palette.border)
                                                                .flex()
                                                                .items_center()
                                                                .justify_between()
                                                                .cursor_pointer()
                                                                .on_click(cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        if let Some(
                                                                            WorkspaceTab::TableData {
                                                                                sort,
                                                                                page,
                                                                                ..
                                                                            },
                                                                        ) = this
                                                                            .state
                                                                            .tabs
                                                                            .get_mut(tab_idx)
                                                                        {
                                                                            *sort = SortSpec::toggle_for_column(
                                                                                sort.as_ref(),
                                                                                &col_name,
                                                                            );
                                                                            *page = 0;
                                                                            this.load_table_page_for_tab(
                                                                                tab_idx, cx,
                                                                            );
                                                                        }
                                                                    },
                                                                ))
                                                                .child(
                                                                    div()
                                                                        .flex()
                                                                        .items_center()
                                                                        .gap_1()
                                                                        .min_w_0()
                                                                        .child(
                                                                            div()
                                                                                .text_xs()
                                                                                .text_color(
                                                                                    palette.primary,
                                                                                )
                                                                                .truncate()
                                                                                .child(
                                                                                    name.clone(),
                                                                                ),
                                                                        )
                                                                        .child(
                                                                            div()
                                                                                .text_xs()
                                                                                .text_color(
                                                                                    palette
                                                                                        .text_secondary,
                                                                                )
                                                                                .child(ty.clone()),
                                                                        )
                                                                        .when(
                                                                            !sort_indicator
                                                                                .is_empty(),
                                                                            |s| {
                                                                                s.child(
                                                                                    div()
                                                                                        .text_xs()
                                                                                        .text_color(
                                                                                            palette
                                                                                                .warning,
                                                                                        )
                                                                                        .child(
                                                                                            sort_indicator,
                                                                                        ),
                                                                                )
                                                                            },
                                                                        ),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .id(SharedString::from(
                                                                            format!(
                                                                                "dg-hide-{col_idx}"
                                                                            ),
                                                                        ))
                                                                        .p(px(2.0))
                                                                        .hover(|h| {
                                                                            h.bg(palette.background)
                                                                        })
                                                                        .on_click(cx.listener(
                                                                            move |this, _, _, cx| {
                                                                                cx.stop_propagation();
                                                                                if let Some(
                                                                                    WorkspaceTab::TableData {
                                                                                        hidden_columns,
                                                                                        ..
                                                                                    },
                                                                                ) = this
                                                                                    .state
                                                                                    .tabs
                                                                                    .get_mut(tab_idx)
                                                                                {
                                                                                    hidden_columns
                                                                                        .insert(
                                                                                            col_idx,
                                                                                        );
                                                                                    cx.notify();
                                                                                }
                                                                            },
                                                                        ))
                                                                        .child(icon(
                                                                            IconName::Eye,
                                                                            11.0,
                                                                            palette.text_secondary,
                                                                        )),
                                                                )
                                                        },
                                                    )),
                                            )
                                            // Área virtualizada com scroll Y explícito
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_h_0()
                                                    .w_full()
                                                    .overflow_hidden()
                                                    .flex()
                                                    .flex_col()
                                                    .child(list_element),
                                            ),
                                    ),
                            )
                            .child(y_scrollbar),
                    )
                    .child(x_scrollbar)
            })
            // Barra de edição inline + Inspetor de Valor (JSON/texto/NULL)
            .child(
                div()
                    .px_3()
                    .py_2()
                    .border_t_1()
                    .border_color(palette.border)
                    .bg(palette.surface)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(match (&self.cell_edit, inspector_info) {
                                (Some(edit), Some((col_name, ty, _, _))) => div()
                                    .flex_1()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.primary)
                                            .child(format!("{col_name} ({ty}):")),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .h(px(26.0))
                                            .px_2()
                                            .rounded(px(4.0))
                                            .border_1()
                                            .border_color(palette.primary)
                                            .bg(palette.background)
                                            .flex()
                                            .items_center()
                                            .text_xs()
                                            .text_color(if edit.set_null {
                                                palette.warning
                                            } else {
                                                palette.text_primary
                                            })
                                            .child(if edit.set_null {
                                                "NULL".to_string()
                                            } else {
                                                format!("{}|", edit.buffer)
                                            }),
                                    )
                                    .child(
                                        div()
                                            .id("dg-set-null")
                                            .px_2()
                                            .py(px(3.0))
                                            .rounded(px(4.0))
                                            .border_1()
                                            .border_color(palette.warning)
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(palette.warning)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                if let Some(e) = this.cell_edit.as_mut() {
                                                    e.set_null = true;
                                                }
                                                this.apply_cell_edit(cx);
                                            }))
                                            .child("NULL"),
                                    )
                                    .child(
                                        div()
                                            .id("dg-apply-cell")
                                            .px_2()
                                            .py(px(3.0))
                                            .rounded(px(4.0))
                                            .bg(palette.primary)
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(palette.text_on_primary)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.apply_cell_edit(cx);
                                            }))
                                            .child("Aplicar"),
                                    )
                                    .into_any_element(),
                                (None, Some((col_name, ty, pretty, cell_val))) => div()
                                    .flex_1()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .flex_1()
                                            .text_xs()
                                            .truncate()
                                            .text_color(palette.text_secondary)
                                            .child(format!("{col_name} ({ty}): {pretty}")),
                                    )
                                    .when_some(selected_cell, |s, (r_idx, c_idx)| {
                                        let cv = cell_val.clone();
                                        s.child(
                                            div()
                                                .id("dg-edit-cell-btn")
                                                .px_2()
                                                .py(px(3.0))
                                                .rounded(px(4.0))
                                                .border_1()
                                                .border_color(palette.primary)
                                                .cursor_pointer()
                                                .text_xs()
                                                .text_color(palette.primary)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.grid_filter_focused = false;
                                                    this.grid_page_size_focused = false;
                                                    this.editor_focused = false;
                                                    this.cell_edit = Some(
                                                        InlineEditState::from_cell(
                                                            r_idx, c_idx, &cv,
                                                        ),
                                                    );
                                                    cx.notify();
                                                }))
                                                .child("Editar (Enter)"),
                                        )
                                    })
                                    .into_any_element(),
                                _ => div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child(if has_pk {
                                        "Clique em uma célula para inspecionar ou editar."
                                    } else {
                                        "Tabela sem PRIMARY KEY (somente leitura para UPDATE/DELETE)."
                                    })
                                    .into_any_element(),
                            }),
                    )
                    .child(
                        div()
                            .id("dg-copy-cell")
                            .px_2()
                            .py(px(3.0))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(palette.border)
                            .cursor_pointer()
                            .text_xs()
                            .text_color(palette.text_secondary)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.copy_selected_cell(cx);
                            }))
                            .child("Copiar célula"),
                    ),
            )
            // Barra de paginação dedicada (Prev / Next / Limite configurável)
            .child({
                let range_label = if total_rows == 0 {
                    "0 registros".to_string()
                } else {
                    let start = page * page_size + 1;
                    let end = page * page_size + total_rows;
                    let plus = if has_more { "+" } else { "" };
                    format!("Exibindo {start}–{end}{plus}")
                };
                let page_size_display = if self.grid_page_size_focused {
                    if self.grid_page_size_input.is_empty() {
                        "|".to_string()
                    } else {
                        format!("{}|", self.grid_page_size_input)
                    }
                } else {
                    page_size.to_string()
                };

                div()
                    .w_full()
                    .px_3()
                    .py(px(6.0))
                    .border_t_1()
                    .border_color(palette.border)
                    .bg(palette.surface)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id("dg-prev")
                                    .px_3()
                                    .py(px(4.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(if page > 0 {
                                        palette.primary
                                    } else {
                                        palette.border
                                    })
                                    .bg(if page > 0 {
                                        palette.primary_tint(0.14)
                                    } else {
                                        gpui::Hsla::from(palette.background)
                                    })
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(if page > 0 {
                                        palette.text_primary
                                    } else {
                                        palette.text_secondary
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.grid_page_size_focused = false;
                                        if let Some(WorkspaceTab::TableData { page, .. }) =
                                            this.state.tabs.get_mut(tab_idx)
                                            && *page > 0
                                        {
                                            *page -= 1;
                                            this.load_table_page_for_tab(tab_idx, cx);
                                        }
                                    }))
                                    .child("◀ Prev"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child(format!("Página {} · {range_label}", page + 1)),
                            )
                            .child(
                                div()
                                    .id("dg-next")
                                    .px_3()
                                    .py(px(4.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(if has_more {
                                        palette.primary
                                    } else {
                                        palette.border
                                    })
                                    .bg(if has_more {
                                        palette.primary_tint(0.14)
                                    } else {
                                        gpui::Hsla::from(palette.background)
                                    })
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(if has_more {
                                        palette.text_primary
                                    } else {
                                        palette.text_secondary
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.grid_page_size_focused = false;
                                        if has_more
                                            && let Some(WorkspaceTab::TableData { page, .. }) =
                                                this.state.tabs.get_mut(tab_idx)
                                        {
                                            *page += 1;
                                            this.load_table_page_for_tab(tab_idx, cx);
                                        }
                                    }))
                                    .child("Next ▶"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child("Limite:"),
                            )
                            .child(
                                div()
                                    .id("dg-page-size")
                                    .w(px(64.0))
                                    .h(px(24.0))
                                    .px_2()
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(if self.grid_page_size_focused {
                                        palette.primary
                                    } else {
                                        palette.border
                                    })
                                    .bg(palette.background)
                                    .cursor_text()
                                    .flex()
                                    .items_center()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.grid_page_size_focused = true;
                                        this.grid_filter_focused = false;
                                        this.filter_focused = false;
                                        this.editor_focused = false;
                                        this.cell_edit = None;
                                        this.grid_page_size_input = page_size.to_string();
                                        this.input_select_all = true;
                                        cx.notify();
                                    }))
                                    .child(page_size_display),
                            )
                            .child(
                                div()
                                    .id("dg-page-size-apply")
                                    .px_2()
                                    .py(px(4.0))
                                    .rounded(px(4.0))
                                    .bg(palette.primary)
                                    .hover(|h| h.bg(palette.primary_hover))
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_on_primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.apply_grid_page_size(tab_idx, cx);
                                    }))
                                    .child("Aplicar"),
                            ),
                    )
            })
            .into_any_element()
    }

    fn render_sql_editor(
        &self,
        content: String,
        cursor_line: usize,
        cursor_col: usize,
        running: bool,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active_conn_label = self
            .active_sql_connection_id()
            .and_then(|id| self.state.connections.iter().find(|c| c.id == id))
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "Sem conexão ativa".to_string());

        let lines: Vec<String> = content.split('\n').map(ToOwned::to_owned).collect();

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .relative()
            .bg(palette.background)
            .flex()
            .flex_col()
            // Barra de ferramentas do SQL Editor
            .child(
                div()
                    .h(px(34.0))
                    .px_3()
                    .border_b_1()
                    .border_color(palette.border)
                    .bg(palette.surface)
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
                                    .id("sql-run-stmt")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .bg(palette.primary)
                                    .hover(|h| h.bg(palette.primary_hover))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.run_sql(false, cx);
                                    }))
                                    .child(icon(IconName::Play, 12.0, palette.text_on_primary))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_on_primary)
                                            .child(if running {
                                                "Executando..."
                                            } else {
                                                "Executar"
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("sql-run-script")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .bg(palette.surface_elevated)
                                    .hover(|h| h.border_color(palette.primary))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.run_sql(true, cx);
                                    }))
                                    .child(icon(IconName::Play, 12.0, palette.success))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_primary)
                                            .child("Script"),
                                    ),
                            )
                            .when(running, |s| {
                                s.child(
                                    div()
                                        .id("sql-cancel")
                                        .px_2()
                                        .py(px(3.0))
                                        .rounded(px(4.0))
                                        .border_1()
                                        .border_color(palette.error)
                                        .bg(palette.surface_elevated)
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.cancel_active_query(cx);
                                        }))
                                        .child(icon(IconName::Stop, 12.0, palette.error))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(palette.error)
                                                .child("Cancelar"),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .id("sql-format")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .bg(palette.surface_elevated)
                                    .hover(|h| h.border_color(palette.primary))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.format_active_sql(cx);
                                    }))
                                    .child(icon(IconName::Magic, 12.0, palette.primary))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_primary)
                                            .child("Formatar"),
                                    ),
                            )
                            .child(
                                div()
                                    .id("sql-explain")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .bg(palette.surface_elevated)
                                    .hover(|h| h.border_color(palette.primary))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.run_explain_for_active_sql(false, cx);
                                    }))
                                    .child(icon(IconName::Flashlight, 12.0, palette.warning))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_primary)
                                            .child("EXPLAIN"),
                                    ),
                            )
                            .child(
                                div()
                                    .id("sql-explain-analyze")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .bg(palette.surface_elevated)
                                    .hover(|h| h.border_color(palette.primary))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.run_explain_for_active_sql(true, cx);
                                    }))
                                    .child(icon(IconName::Flashlight, 12.0, palette.primary))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_primary)
                                            .child("ANALYZE"),
                                    ),
                            )
                            .child(
                                div()
                                    .id("sql-autocomplete")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .bg(palette.surface_elevated)
                                    .hover(|h| h.border_color(palette.primary))
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.editor_focused = true;
                                        this.trigger_autocomplete(cx);
                                    }))
                                    .child("Sugestões (Ctrl+Space)"),
                            )
                            .child(
                                div()
                                    .id("sql-save")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .bg(palette.surface_elevated)
                                    .hover(|h| h.border_color(palette.primary))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.save_active_sql_script(cx);
                                    }))
                                    .child(icon(IconName::Save, 12.0, palette.text_secondary))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_primary)
                                            .child("Salvar"),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .child(
                                div()
                                    .text_color(palette.text_secondary)
                                    .child(format!("Ln {}, Col {}", cursor_line + 1, cursor_col + 1)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .px_2()
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .bg(palette.surface_elevated)
                                    .child(icon(
                                        IconName::Database,
                                        12.0,
                                        if self.active_sql_connection_id().is_some() {
                                            palette.success
                                        } else {
                                            palette.text_secondary
                                        },
                                    ))
                                    .child(
                                        div()
                                            .text_color(palette.text_primary)
                                            .child(active_conn_label),
                                    ),
                            ),
                    ),
            )
            // Área editável com numeração de linhas e syntax highlighting
            .child(
                div()
                    .id("sql-editor-area")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .p_3()
                    .overflow_y_scroll()
                    .cursor_text()
                    .border_1()
                    .border_color(if self.editor_focused {
                        palette.primary_tint(0.5).into()
                    } else {
                        palette.background
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.editor_focused = true;
                        this.filter_focused = false;
                        this.open_menu = None;
                        cx.notify();
                    }))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .when(content.is_empty() && !self.editor_focused, |s| {
                        s.child(
                            div()
                                .text_xs()
                                .text_color(palette.text_secondary)
                                .child(
                                    "Clique aqui para digitar SQL · Ctrl+Enter executa · Ctrl+Shift+F formata · Ctrl+Space sugestões",
                                ),
                        )
                    })
                    .children(lines.into_iter().enumerate().map(|(line_idx, line_text)| {
                        let is_current_line = line_idx == cursor_line;
                        let dialect = self.active_sql_dialect();
                        let font_size = self.state.settings.editor.font_size.max(10) as f32;
                        let line_chars: Vec<char> = line_text.chars().collect();
                        let line_len = line_chars.len();
                        let sel_range = self
                            .editor_selection_anchor
                            .filter(|a| *a != (cursor_line, cursor_col))
                            .map(|a| ordered_selection(a, (cursor_line, cursor_col)));
                        let line_sel = sel_range
                            .and_then(|sel| line_selection_columns(line_idx, line_len, sel));
                        let line_has_sel = sel_range
                            .is_some_and(|(start, end)| line_idx >= start.0 && line_idx <= end.0);
                        let line_for_down = line_text.clone();
                        let line_for_move = line_text.clone();

                        // Constrói trechos com destaque exato apenas nos caracteres selecionados
                        // e o cursor laranja na coluna exata.
                        let mut cut_points = vec![0usize, line_len];
                        if let Some((s, e)) = line_sel {
                            cut_points.push(s.min(line_len));
                            cut_points.push(e.min(line_len));
                        }
                        if is_current_line && self.editor_focused {
                            cut_points.push(cursor_col.min(line_len));
                        }
                        cut_points.sort_unstable();
                        cut_points.dedup();

                        let mut segment_elements: Vec<AnyElement> = Vec::new();
                        if line_chars.is_empty() && is_current_line && self.editor_focused {
                            segment_elements.push(
                                div()
                                    .w(px(2.0))
                                    .h(px(font_size + 3.0))
                                    .bg(palette.primary)
                                    .into_any_element(),
                            );
                        } else {
                            let mut cursor_inserted = false;
                            for pair in cut_points.windows(2) {
                                let (a, b) = (pair[0], pair[1]);
                                if is_current_line
                                    && self.editor_focused
                                    && !cursor_inserted
                                    && a == cursor_col.min(line_len)
                                {
                                    segment_elements.push(
                                        div()
                                            .w(px(2.0))
                                            .h(px(font_size + 3.0))
                                            .bg(palette.primary)
                                            .into_any_element(),
                                    );
                                    cursor_inserted = true;
                                }
                                if a < b {
                                    let seg: String = line_chars[a..b].iter().collect();
                                    let in_sel = line_sel.is_some_and(|(s, e)| a >= s && b <= e);
                                    let bg = if in_sel {
                                        Some(palette.primary_tint(0.36))
                                    } else {
                                        None
                                    };
                                    segment_elements.push(Self::render_sql_tokens(
                                        &seg, dialect, palette, bg,
                                    ));
                                }
                            }
                            if is_current_line && self.editor_focused && !cursor_inserted {
                                segment_elements.push(
                                    div()
                                        .w(px(2.0))
                                        .h(px(font_size + 3.0))
                                        .bg(palette.primary)
                                        .into_any_element(),
                                );
                            }
                        }

                        div()
                            .id(SharedString::from(format!("sql-ln-{line_idx}")))
                            .flex()
                            .items_center()
                            .gap_3()
                            .px_1()
                            .rounded(px(3.0))
                            .when(!line_has_sel && is_current_line && self.editor_focused, |s| {
                                s.bg(palette.surface)
                            })
                            .cursor_text()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    this.editor_focused = true;
                                    this.filter_focused = false;
                                    this.input_select_all = false;
                                    this.autocomplete_items.clear();
                                    let clicked_col = this.editor_col_from_mouse_x(
                                        f32::from(ev.position.x),
                                        &line_for_down,
                                    );
                                    if let Some(WorkspaceTab::SqlEditor {
                                        cursor_line,
                                        cursor_col,
                                        ..
                                    }) = this.state.tabs.get_mut(this.state.active_tab)
                                    {
                                        if ev.click_count >= 3 {
                                            this.editor_selection_anchor = Some((line_idx, 0));
                                            *cursor_line = line_idx;
                                            *cursor_col = line_for_down.chars().count();
                                            this.editor_dragging = false;
                                        } else if ev.click_count == 2 {
                                            let (ws, we) =
                                                word_bounds_at(&line_for_down, clicked_col);
                                            this.editor_selection_anchor = Some((line_idx, ws));
                                            *cursor_line = line_idx;
                                            *cursor_col = we;
                                            this.editor_dragging = false;
                                        } else if ev.modifiers.shift {
                                            if this.editor_selection_anchor.is_none() {
                                                this.editor_selection_anchor =
                                                    Some((*cursor_line, *cursor_col));
                                            }
                                            *cursor_line = line_idx;
                                            *cursor_col = clicked_col;
                                            this.editor_dragging = true;
                                        } else {
                                            this.editor_selection_anchor =
                                                Some((line_idx, clicked_col));
                                            *cursor_line = line_idx;
                                            *cursor_col = clicked_col;
                                            this.editor_dragging = true;
                                        }
                                    }
                                    cx.notify();
                                }),
                            )
                            .on_mouse_move(cx.listener(
                                move |this, ev: &MouseMoveEvent, _, cx| {
                                    if !this.editor_dragging {
                                        return;
                                    }
                                    let drag_col = this.editor_col_from_mouse_x(
                                        f32::from(ev.position.x),
                                        &line_for_move,
                                    );
                                    if let Some(WorkspaceTab::SqlEditor {
                                        cursor_line,
                                        cursor_col,
                                        ..
                                    }) = this.state.tabs.get_mut(this.state.active_tab)
                                        && (*cursor_line != line_idx || *cursor_col != drag_col)
                                    {
                                        *cursor_line = line_idx;
                                        *cursor_col = drag_col;
                                        cx.notify();
                                    }
                                },
                            ))
                            .when(self.state.settings.editor.show_line_numbers, |s| {
                                s.child(
                                    div()
                                        .w(px(32.0))
                                        .flex_shrink_0()
                                        .text_xs()
                                        .text_color(if is_current_line {
                                            palette.primary
                                        } else {
                                            palette.text_secondary
                                        })
                                        .child(format!("{:>3}", line_idx + 1)),
                                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .font_family("monospace")
                                    .text_size(px(font_size))
                                    .min_h(px(font_size + 5.0))
                                    .children(segment_elements),
                            )
                    })),
            )
            // Popup de autocomplete contextual por dialeto (janela deslizante sem overflow)
            .when(!self.autocomplete_items.is_empty(), |s| {
                let dialect_label = self.active_sql_dialect().label();
                let popup_top = (76.0 + (cursor_line as f32) * 20.0).min(260.0);
                let popup_left = (52.0 + (cursor_col as f32) * 7.2).min(460.0);
                let total_items = self.autocomplete_items.len();
                let max_visible = 8usize;
                let window_start = self
                    .autocomplete_selected
                    .saturating_sub(max_visible - 1)
                    .min(total_items.saturating_sub(max_visible));
                let visible_items: Vec<(usize, &CompletionItem)> = self
                    .autocomplete_items
                    .iter()
                    .enumerate()
                    .skip(window_start)
                    .take(max_visible)
                    .collect();

                s.child(
                    div()
                        .absolute()
                        .top(px(popup_top))
                        .left(px(popup_left))
                        .w(px(380.0))
                        .overflow_hidden()
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(palette.primary)
                        .bg(palette.surface_elevated)
                        .p_1()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .px_2()
                                .py(px(3.0))
                                .border_b_1()
                                .border_color(palette.border)
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.primary)
                                        .child(format!("Sugestões · {dialect_label}")),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.text_secondary)
                                        .child(format!("{total_items} itens")),
                                ),
                        )
                        .children(visible_items.into_iter().map(|(idx, item)| {
                            let selected = idx == self.autocomplete_selected;
                            let badge_color = match item.kind {
                                CompletionKind::Table => palette.primary,
                                CompletionKind::Column => palette.success,
                                CompletionKind::Schema => palette.warning,
                                CompletionKind::Function => palette.primary_hover,
                                CompletionKind::Keyword => palette.text_secondary,
                                CompletionKind::Snippet => palette.text_primary,
                            };
                            div()
                                .id(SharedString::from(format!("ac-{idx}")))
                                .px_2()
                                .py(px(4.0))
                                .rounded(px(4.0))
                                .cursor_pointer()
                                .when(selected, |d| d.bg(palette.primary_tint(0.22)))
                                .hover(|h| h.bg(palette.primary_tint(0.16)))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.accept_autocomplete(idx, cx);
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .w(px(28.0))
                                                .flex_shrink_0()
                                                .text_xs()
                                                .text_color(badge_color)
                                                .child(item.kind.label()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(palette.text_primary)
                                                .truncate()
                                                .child(item.label.clone()),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.text_secondary)
                                        .flex_shrink_0()
                                        .child(item.detail.clone()),
                                )
                        }))
                        .child(
                            div()
                                .px_2()
                                .py(px(3.0))
                                .border_t_1()
                                .border_color(palette.border)
                                .text_xs()
                                .text_color(palette.text_secondary)
                                .child("↑↓ navegar · Tab/Enter aceitar · Esc fechar"),
                        ),
                )
            })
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
            ("Ctrl+Enter", "Executar instrução SQL atual"),
            ("Ctrl+Shift+Enter", "Executar script SQL completo"),
            ("Ctrl+Shift+F", "Formatar SQL"),
            ("Ctrl+/", "Comentar/descomentar linha SQL"),
            ("Ctrl+Space", "Autocomplete SQL"),
            ("Ctrl+S", "Salvar script SQL"),
            ("Ctrl+B", "Alternar Database Navigator"),
            ("Ctrl+J", "Alternar Painel Inferior"),
            ("Ctrl+Shift+T", "Alternar Tema Claro/Escuro"),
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
                    .flex_col()
                    .gap_2()
                    .child(brand_logo(56.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(palette.text_primary)
                                    .child("KORO - Database Studio"),
                            )
                            .child(div().text_xs().text_color(palette.text_secondary).child(
                                format!(
                                    "· {} conexão(ões) · {} ativa(s) · {} consulta(s) no histórico",
                                    self.state.connections.len(),
                                    self.state.connected_ids.len(),
                                    self.state.query_history.len(),
                                ),
                            )),
                    ),
            )
            .child(
                div().flex().gap_3().child(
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
                                        .child("Abrir Editor SQL"),
                                ),
                        ),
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

    fn render_results_view(
        &self,
        result: Option<&QueryResultSet>,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(res) = result else {
            return div()
                .text_xs()
                .text_color(palette.text_secondary)
                .child("Nenhum resultado na aba ativa. Execute uma consulta SQL com Ctrl+Enter.")
                .into_any_element();
        };

        if res.columns.is_empty() {
            return div()
                .text_xs()
                .text_color(palette.success)
                .child(format!(
                    "Comando executado com sucesso em {} ms · {} linha(s) afetada(s).",
                    res.elapsed_ms,
                    res.rows_affected.unwrap_or(0)
                ))
                .into_any_element();
        }

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(palette.primary)
                    .child(format!(
                        "{} linha(s) · {} ms{}",
                        res.rows.len(),
                        res.elapsed_ms,
                        if res.truncated { " (truncado)" } else { "" }
                    )),
            )
            .child({
                let total_results_width_f32 =
                    RESULTS_ROW_NUM_WIDTH + (res.columns.len() as f32) * RESULTS_COL_WIDTH;
                let total_results_width = px(total_results_width_f32);
                let rows_clone = res.rows.clone();
                let row_count = rows_clone.len();
                let palette_copy = *palette;
                let x_scrollbar = self.render_horizontal_scrollbar(
                    "res-scroll-x",
                    &self.results_x_scroll_handle,
                    total_results_width_f32,
                    ScrollbarTarget::ResultsX,
                    palette,
                    cx,
                );

                div()
                    .flex_1()
                    .min_h_0()
                    .border_1()
                    .border_color(palette.border)
                    .rounded(px(4.0))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("sql-results-scroll-x")
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .overflow_x_scroll()
                            .track_scroll(&self.results_x_scroll_handle)
                            .on_scroll(cx.listener(|_, _, _, cx| {
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .min_w(total_results_width)
                                    .w_full()
                                    .h_full()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .h(px(26.0))
                                            .w_full()
                                            .bg(palette.surface_elevated)
                                            .border_b_1()
                                            .border_color(palette.border)
                                            .flex()
                                            .items_center()
                                            .child(
                                                div()
                                                    .w(px(RESULTS_ROW_NUM_WIDTH))
                                                    .flex_shrink_0()
                                                    .px_2()
                                                    .text_xs()
                                                    .text_color(palette.text_secondary)
                                                    .child("#"),
                                            )
                                            .children(res.columns.iter().map(|col| {
                                                div()
                                                    .w(px(RESULTS_COL_WIDTH))
                                                    .flex_shrink_0()
                                                    .px_2()
                                                    .flex()
                                                    .items_center()
                                                    .gap_1()
                                                    .min_w_0()
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(palette.primary)
                                                            .truncate()
                                                            .child(col.name.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(palette.text_secondary)
                                                            .child(col.type_name.clone()),
                                                    )
                                            })),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_h(px(90.0))
                                            .w_full()
                                            .overflow_hidden()
                                            .flex()
                                            .flex_col()
                                            .child(
                                                uniform_list(
                                                    "sql-results-virtual-list",
                                                    row_count,
                                                    move |range, _, _| {
                                                        range
                                                            .map(|r_idx| {
                                                                let row = &rows_clone[r_idx];
                                                                div()
                                                                    .h(px(24.0))
                                                                    .w_full()
                                                                    .border_b_1()
                                                                    .border_color(
                                                                        palette_copy
                                                                            .surface_elevated,
                                                                    )
                                                                    .bg(if r_idx % 2 == 1 {
                                                                        palette_copy.background
                                                                    } else {
                                                                        palette_copy.surface
                                                                    })
                                                                    .flex()
                                                                    .items_center()
                                                                    .child(
                                                                        div()
                                                                            .w(px(
                                                                                RESULTS_ROW_NUM_WIDTH,
                                                                            ))
                                                                            .flex_shrink_0()
                                                                            .px_2()
                                                                            .text_xs()
                                                                            .text_color(
                                                                                palette_copy
                                                                                    .text_secondary,
                                                                            )
                                                                            .child(format!(
                                                                                "{}",
                                                                                r_idx + 1
                                                                            )),
                                                                    )
                                                                    .children(row.iter().map(
                                                                        |cell| {
                                                                            div()
                                                                                .w(px(
                                                                                    RESULTS_COL_WIDTH,
                                                                                ))
                                                                                .flex_shrink_0()
                                                                                .px_2()
                                                                                .text_xs()
                                                                                .truncate()
                                                                                .text_color(
                                                                                    if cell
                                                                                        .is_null()
                                                                                    {
                                                                                        palette_copy
                                                                                            .warning
                                                                                    } else {
                                                                                        palette_copy
                                                                                            .text_primary
                                                                                    },
                                                                                )
                                                                                .child(
                                                                                    Self::truncate_grid_cell(
                                                                                        &cell.display_text(),
                                                                                        120,
                                                                                    ),
                                                                                )
                                                                        },
                                                                    ))
                                                            })
                                                            .collect()
                                                    },
                                                )
                                                .size_full(),
                                            ),
                                    ),
                            ),
                    )
                    .child(x_scrollbar)
            })
            .into_any_element()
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
            (BottomPanelTab::History, IconName::History),
        ];
        let active_result = match self.state.active_tab_ref() {
            Some(WorkspaceTab::SqlEditor { last_result, .. }) => last_result.as_ref(),
            _ => None,
        };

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
                            .when(active_tab == BottomPanelTab::History, |s| {
                                s.child(
                                    div()
                                        .id("bp-clear-history")
                                        .px_2()
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .cursor_pointer()
                                        .hover(|h| h.bg(palette.surface_elevated))
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.state.clear_query_history();
                                            this.persist_history();
                                            cx.notify();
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
                    .min_h_0()
                    .p_3()
                    .when(active_tab != BottomPanelTab::Results, |s| {
                        s.overflow_y_scroll()
                    })
                    .when(active_tab == BottomPanelTab::Results, |s| {
                        s.overflow_hidden()
                    })
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(match active_tab {
                        BottomPanelTab::Results => {
                            self.render_results_view(active_result, palette, cx)
                        }
                        BottomPanelTab::Messages => {
                            if self.state.messages.is_empty() {
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child("Sem mensagens do servidor ainda.")
                                    .into_any_element()
                            } else {
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .children(self.state.messages.iter().rev().map(|m| {
                                        div()
                                            .text_xs()
                                            .text_color(if m.is_error {
                                                palette.error
                                            } else {
                                                palette.text_primary
                                            })
                                            .child(format!("#{} · {}", m.sequence, m.text))
                                    }))
                                    .into_any_element()
                            }
                        }
                        BottomPanelTab::History => {
                            if self.state.query_history.is_empty() {
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child("Nenhuma consulta executada ainda.")
                                    .into_any_element()
                            } else {
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .children(self.state.query_history.iter().enumerate().map(
                                        |(idx, entry)| {
                                            let sql_copy = entry.sql.clone();
                                            let conn_id = entry.connection_id;
                                            let preview: String = entry
                                                .sql
                                                .replace('\n', " ")
                                                .chars()
                                                .take(90)
                                                .collect();
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap_2()
                                                .px_2()
                                                .py(px(3.0))
                                                .rounded(px(4.0))
                                                .bg(palette.background)
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap_2()
                                                        .min_w_0()
                                                        .text_xs()
                                                        .child(
                                                            div()
                                                                .text_color(if entry.success {
                                                                    palette.success
                                                                } else {
                                                                    palette.error
                                                                })
                                                                .child(if entry.success {
                                                                    "OK"
                                                                } else {
                                                                    "ERRO"
                                                                }),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_color(palette.primary)
                                                                .child(
                                                                    entry.connection_name.clone(),
                                                                ),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_color(palette.text_secondary)
                                                                .child(format!(
                                                                    "{} ms · {} lin.",
                                                                    entry.elapsed_ms,
                                                                    entry.row_count
                                                                )),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_color(palette.text_primary)
                                                                .truncate()
                                                                .child(preview),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "hist-open-{idx}"
                                                        )))
                                                        .px_2()
                                                        .py(px(2.0))
                                                        .rounded(px(3.0))
                                                        .border_1()
                                                        .border_color(palette.border)
                                                        .cursor_pointer()
                                                        .hover(|h| h.border_color(palette.primary))
                                                        .text_xs()
                                                        .text_color(palette.text_primary)
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                this.state
                                                                    .open_sql_tab_with_content(
                                                                        "Histórico.sql".into(),
                                                                        sql_copy.clone(),
                                                                        conn_id,
                                                                    );
                                                                this.editor_focused = true;
                                                                cx.notify();
                                                            },
                                                        ))
                                                        .child("Abrir"),
                                                )
                                        },
                                    ))
                                    .into_any_element()
                            }
                        }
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
                                    .child(div().text_color(level_color).child(entry.level.label()))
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
                            }))
                            .into_any_element(),
                    }),
            )
    }

    fn render_status_bar(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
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
                    .child(div().text_color(palette.text_secondary).child(format!(
                        "{} conexão(ões) ativa(s)",
                        self.state.connected_ids.len()
                    )))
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
                    .when_some(self.available_update.clone(), |s, release| {
                        s.child(
                            div()
                                .id("status-update-available")
                                .px_2()
                                .py(px(2.0))
                                .rounded(px(4.0))
                                .bg(palette.primary_tint(0.18))
                                .cursor_pointer()
                                .text_color(palette.primary)
                                .hover(|h| h.bg(palette.primary_tint(0.28)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.execute_command(PaletteCommand::CheckUpdates, cx);
                                }))
                                .child(format!("Atualização {}", release.tag_name)),
                        )
                    })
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
                    .w(px(285.0))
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
                                }
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(icon(entry.icon_name, 14.0, palette.primary))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_primary)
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
                "Nova Conexão",
                "",
                IconName::Plug,
                PaletteCommand::NewConnection,
            ),
            (
                "Nova aba SQL",
                "Ctrl+T",
                IconName::FileCode,
                PaletteCommand::NewSqlTab,
            ),
            (
                "Executar Instrução SQL",
                "Ctrl+Enter",
                IconName::Play,
                PaletteCommand::RunCurrentStatement,
            ),
            (
                "Executar Script Completo",
                "Ctrl+Shift+Enter",
                IconName::Play,
                PaletteCommand::RunFullScript,
            ),
            (
                "Formatar SQL",
                "Ctrl+Shift+F",
                IconName::Magic,
                PaletteCommand::FormatSql,
            ),
            (
                "Salvar Script SQL",
                "Ctrl+S",
                IconName::Save,
                PaletteCommand::SaveSqlScript,
            ),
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
                "Execution Plan (EXPLAIN)",
                "",
                IconName::Flashlight,
                PaletteCommand::ExplainCurrentSql,
            ),
            (
                "Monitoramento (Sessões / Locks / Stats)",
                "",
                IconName::TerminalBox,
                PaletteCommand::OpenMonitoring,
            ),
            (
                "ER Diagram do Schema",
                "",
                IconName::LayoutLeft,
                PaletteCommand::OpenErDiagram,
            ),
            (
                "Data Transfer (Importar / Exportar)",
                "",
                IconName::Refresh,
                PaletteCommand::OpenDataTransfer,
            ),
            (
                "Usuários, Roles e Grants",
                "",
                IconName::User,
                PaletteCommand::OpenUserManager,
            ),
            (
                "Mostrar aba Resultados",
                "",
                IconName::Table,
                PaletteCommand::ShowResults,
            ),
            (
                "Mostrar Histórico (Query Manager)",
                "",
                IconName::History,
                PaletteCommand::ShowHistory,
            ),
            (
                "Preferências e Atalhos",
                "Ctrl+,",
                IconName::Settings,
                PaletteCommand::OpenPreferences,
            ),
            (
                "Verificar Atualizações (GitHub)",
                "",
                IconName::Refresh,
                PaletteCommand::CheckUpdates,
            ),
            (
                "Mostrar aba Logs",
                "",
                IconName::TerminalBox,
                PaletteCommand::ShowLogs,
            ),
            (
                "Encerrar KORO - Database Studio",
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
                        div().p_2().flex().flex_col().gap_1().children(
                            commands.iter().enumerate().map(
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
                            ),
                        ),
                    ),
            )
    }

    fn render_destructive_confirm_modal(
        &self,
        confirm: &DestructiveConfirmState,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let preview = confirm.statements.join(";\n");
        let conn_id = confirm.connection_id;
        let database = confirm.database.clone();
        let tab_idx = confirm.tab_idx;
        let statements = confirm.statements.clone();
        let close_tab = confirm.closes_tab_on_success;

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
            .id("ddl-confirm-backdrop")
            .child(
                div()
                    .w(px(540.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(palette.error)
                    .bg(palette.surface)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(40.0))
                            .px_4()
                            .border_b_1()
                            .border_color(palette.border)
                            .bg(palette.surface_elevated)
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(icon(IconName::DeleteBin, 15.0, palette.error))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(palette.text_primary)
                                    .child(confirm.title.clone()),
                            ),
                    )
                    .child(
                        div()
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.warning)
                                    .child(
                                        "Atenção: esta operação é destrutiva e pode causar perda permanente de dados.",
                                    ),
                            )
                            .child(
                                div()
                                    .p_3()
                                    .rounded(px(5.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .bg(palette.background)
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child(format!("{preview};")),
                            ),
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
                            .justify_end()
                            .gap_2()
                            .child(
                                div()
                                    .id("ddl-confirm-cancel")
                                    .px_3()
                                    .py_1()
                                    .rounded(px(5.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.destructive_confirm = None;
                                        cx.notify();
                                    }))
                                    .child("Cancelar"),
                            )
                            .child(
                                div()
                                    .id("ddl-confirm-exec")
                                    .px_3()
                                    .py_1()
                                    .rounded(px(5.0))
                                    .bg(palette.error)
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_on_primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.destructive_confirm = None;
                                        this.execute_ddl_batch(
                                            conn_id,
                                            database.clone(),
                                            tab_idx,
                                            statements.clone(),
                                            close_tab,
                                            false,
                                            cx,
                                        );
                                    }))
                                    .child("Confirmar e Executar"),
                            ),
                    ),
            )
    }

    fn render_table_structure_tab(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tab_idx = self.state.active_tab;
        let Some(WorkspaceTab::TableStructure {
            connection_id,
            database,
            schema,
            table,
            original,
            draft,
            loading,
            ..
        }) = self.state.active_tab_ref()
        else {
            return div().flex_1().into_any_element();
        };

        let conn_id = *connection_id;
        let db = database.clone();
        let schema_name = schema.clone();
        let table_name = table.clone();
        let is_new = draft.is_new;
        let loading = *loading;
        let draft_clone = draft.clone();
        let ddl_preview_lines: Vec<String> = if draft.is_new {
            generate_create_table_ddl(draft).unwrap_or_else(|e| vec![format!("-- {e}")])
        } else if let Some(orig) = original {
            generate_alter_table_ddl(orig, draft)
                .map(|(stmts, _)| {
                    if stmts.is_empty() {
                        vec!["-- Nenhuma alteração pendente.".to_string()]
                    } else {
                        stmts
                    }
                })
                .unwrap_or_else(|e| vec![format!("-- {e}")])
        } else {
            vec!["-- Carregando estrutura...".to_string()]
        };
        let sub_tab = self.structure_form.active_sub_tab;
        let focused = self.structure_form.focused_field;

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(palette.background)
            .flex()
            .flex_col()
            // Toolbar DDL
            .child(
                div()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(palette.border)
                    .bg(palette.surface)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id("ddl-tbl-name")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(
                                        if focused == Some(StructureFormField::TableName) {
                                            palette.primary
                                        } else {
                                            palette.border
                                        },
                                    )
                                    .bg(palette.background)
                                    .cursor_text()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.structure_form.focused_field =
                                            Some(StructureFormField::TableName);
                                        this.editor_focused = false;
                                        this.filter_focused = false;
                                        this.grid_filter_focused = false;
                                        this.grid_page_size_focused = false;
                                        cx.notify();
                                    }))
                                    .child(format!(
                                        "{}.{}{}",
                                        schema_name,
                                        draft_clone.table,
                                        if focused == Some(StructureFormField::TableName) {
                                            "|"
                                        } else {
                                            ""
                                        }
                                    )),
                            )
                            .children(
                                [
                                    (StructureSubTab::Columns, "Colunas"),
                                    (
                                        StructureSubTab::IndexesAndConstraints,
                                        "Índices & Constraints",
                                    ),
                                    (StructureSubTab::DdlPreview, "SQL DDL"),
                                ]
                                .into_iter()
                                .map(|(st, lbl)| {
                                    let active = sub_tab == st;
                                    div()
                                        .id(SharedString::from(format!("ddl-sub-{lbl}")))
                                        .px_2()
                                        .py(px(3.0))
                                        .rounded(px(4.0))
                                        .cursor_pointer()
                                        .border_1()
                                        .border_color(if active {
                                            palette.primary
                                        } else {
                                            palette.border
                                        })
                                        .bg(if active {
                                            palette.primary_tint(0.16).into()
                                        } else {
                                            palette.surface_elevated
                                        })
                                        .text_xs()
                                        .text_color(if active {
                                            palette.primary
                                        } else {
                                            palette.text_secondary
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.structure_form.active_sub_tab = st;
                                            cx.notify();
                                        }))
                                        .child(lbl)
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
                                    .id("ddl-copy")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .on_click(cx.listener({
                                        let sql_text = ddl_preview_lines.join(";\n");
                                        move |this, _, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                format!("{sql_text};"),
                                            ));
                                            this.state.push_log(
                                                LogLevel::Info,
                                                "clipboard",
                                                "SQL DDL copiado.",
                                            );
                                            cx.notify();
                                        }
                                    }))
                                    .child("Copiar DDL"),
                            )
                            .when(!is_new, |s| {
                                s.child(
                                    div()
                                        .id("ddl-drop-tbl")
                                        .px_2()
                                        .py(px(3.0))
                                        .rounded(px(4.0))
                                        .border_1()
                                        .border_color(palette.error)
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(palette.error)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let drop_sql =
                                                generate_drop_table_ddl(&schema_name, &table_name);
                                            this.destructive_confirm =
                                                Some(DestructiveConfirmState {
                                                    connection_id: conn_id,
                                                    database: db.clone(),
                                                    tab_idx,
                                                    title: "Confirmar exclusão de tabela".into(),
                                                    statements: vec![drop_sql],
                                                    closes_tab_on_success: true,
                                                });
                                            cx.notify();
                                        }))
                                        .child("Excluir Tabela"),
                                )
                            })
                            .child(
                                div()
                                    .id("ddl-apply")
                                    .px_3()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .bg(palette.primary)
                                    .hover(|h| h.bg(palette.primary_hover))
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_on_primary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.apply_structure_ddl(cx);
                                    }))
                                    .child(if loading {
                                        "Carregando..."
                                    } else {
                                        "Aplicar DDL"
                                    }),
                            ),
                    ),
            )
            // Conteúdo da sub-aba
            .child(
                div()
                    .id("ddl-body-scroll")
                    .flex_1()
                    .p_4()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(match sub_tab {
                        StructureSubTab::Columns => div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .children(draft_clone.columns.iter().enumerate().map(|(c_idx, col)| {
                                div()
                                    .px_3()
                                    .py_2()
                                    .rounded(px(5.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .bg(palette.surface)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_xs()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_3()
                                            .child(
                                                div()
                                                    .text_color(palette.primary)
                                                    .child(col.name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_color(palette.text_secondary)
                                                    .child(col.data_type.clone()),
                                            )
                                            .when_some(col.default_expr.clone(), |s, def| {
                                                s.child(
                                                    div()
                                                        .text_color(palette.text_secondary)
                                                        .child(format!("DEFAULT {def}")),
                                                )
                                            })
                                            .when(col.primary_key, |s| {
                                                s.child(
                                                    div().text_color(palette.warning).child("PK"),
                                                )
                                            })
                                            .when(col.not_null, |s| {
                                                s.child(
                                                    div()
                                                        .text_color(palette.success)
                                                        .child("NOT NULL"),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "ddl-nn-{c_idx}"
                                                    )))
                                                    .cursor_pointer()
                                                    .text_color(palette.text_secondary)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        if let Some(WorkspaceTab::TableStructure {
                                                            draft,
                                                            ..
                                                        }) = this.state.tabs.get_mut(tab_idx)
                                                            && let Some(c) =
                                                                draft.columns.get_mut(c_idx)
                                                        {
                                                            c.not_null = !c.not_null;
                                                        }
                                                        cx.notify();
                                                    }))
                                                    .child("Toggle NOT NULL"),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "ddl-rmc-{c_idx}"
                                                    )))
                                                    .cursor_pointer()
                                                    .text_color(palette.error)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        if let Some(WorkspaceTab::TableStructure {
                                                            draft,
                                                            ..
                                                        }) = this.state.tabs.get_mut(tab_idx)
                                                            && c_idx < draft.columns.len()
                                                        {
                                                            draft.columns.remove(c_idx);
                                                        }
                                                        cx.notify();
                                                    }))
                                                    .child("Remover"),
                                            ),
                                    )
                            }))
                            // Formulário para adicionar nova coluna
                            .child(
                                div()
                                    .mt_2()
                                    .p_3()
                                    .rounded(px(6.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .bg(palette.surface_elevated)
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .children(
                                        [
                                            (
                                                StructureFormField::NewColName,
                                                self.structure_form.new_col_name.clone(),
                                                "nome_coluna",
                                            ),
                                            (
                                                StructureFormField::NewColType,
                                                self.structure_form.new_col_type.clone(),
                                                "tipo",
                                            ),
                                            (
                                                StructureFormField::NewColDefault,
                                                self.structure_form.new_col_default.clone(),
                                                "default (opcional)",
                                            ),
                                        ]
                                        .into_iter()
                                        .map(
                                            |(field, val, placeholder)| {
                                                let is_f = focused == Some(field);
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "ddl-f-{}",
                                                        field.label()
                                                    )))
                                                    .w(px(160.0))
                                                    .h(px(26.0))
                                                    .px_2()
                                                    .rounded(px(4.0))
                                                    .border_1()
                                                    .border_color(if is_f {
                                                        palette.primary
                                                    } else {
                                                        palette.border
                                                    })
                                                    .bg(palette.background)
                                                    .cursor_text()
                                                    .flex()
                                                    .items_center()
                                                    .text_xs()
                                                    .text_color(if val.is_empty() {
                                                        palette.text_secondary
                                                    } else {
                                                        palette.text_primary
                                                    })
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.structure_form.focused_field =
                                                            Some(field);
                                                        this.editor_focused = false;
                                                        this.filter_focused = false;
                                                        this.grid_filter_focused = false;
                                                        this.grid_page_size_focused = false;
                                                        cx.notify();
                                                    }))
                                                    .child(if val.is_empty() && !is_f {
                                                        placeholder.to_string()
                                                    } else if is_f {
                                                        format!("{val}|")
                                                    } else {
                                                        val
                                                    })
                                            },
                                        ),
                                    )
                                    .child(
                                        div()
                                            .id("ddl-new-col-nn")
                                            .px_2()
                                            .py(px(3.0))
                                            .rounded(px(4.0))
                                            .border_1()
                                            .border_color(if self.structure_form.new_col_not_null {
                                                palette.primary
                                            } else {
                                                palette.border
                                            })
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(palette.text_primary)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.structure_form.new_col_not_null =
                                                    !this.structure_form.new_col_not_null;
                                                cx.notify();
                                            }))
                                            .child("NOT NULL"),
                                    )
                                    .child(
                                        div()
                                            .id("ddl-new-col-pk")
                                            .px_2()
                                            .py(px(3.0))
                                            .rounded(px(4.0))
                                            .border_1()
                                            .border_color(if self.structure_form.new_col_pk {
                                                palette.primary
                                            } else {
                                                palette.border
                                            })
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(palette.text_primary)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.structure_form.new_col_pk =
                                                    !this.structure_form.new_col_pk;
                                                cx.notify();
                                            }))
                                            .child("PK"),
                                    )
                                    .child(
                                        div()
                                            .id("ddl-add-col")
                                            .px_3()
                                            .py(px(3.0))
                                            .rounded(px(4.0))
                                            .bg(palette.primary)
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(palette.text_on_primary)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let name = this
                                                    .structure_form
                                                    .new_col_name
                                                    .trim()
                                                    .to_string();
                                                let ty = this
                                                    .structure_form
                                                    .new_col_type
                                                    .trim()
                                                    .to_string();
                                                if name.is_empty() || ty.is_empty() {
                                                    return;
                                                }
                                                let default_expr = if this
                                                    .structure_form
                                                    .new_col_default
                                                    .trim()
                                                    .is_empty()
                                                {
                                                    None
                                                } else {
                                                    Some(
                                                        this.structure_form
                                                            .new_col_default
                                                            .trim()
                                                            .to_string(),
                                                    )
                                                };
                                                let col = ColumnSpec {
                                                    name,
                                                    data_type: ty,
                                                    not_null: this.structure_form.new_col_not_null,
                                                    default_expr,
                                                    primary_key: this.structure_form.new_col_pk,
                                                };
                                                if let Some(WorkspaceTab::TableStructure {
                                                    draft,
                                                    ..
                                                }) = this.state.tabs.get_mut(tab_idx)
                                                {
                                                    draft.columns.push(col);
                                                }
                                                this.structure_form.new_col_name.clear();
                                                this.structure_form.new_col_default.clear();
                                                this.structure_form.new_col_not_null = false;
                                                this.structure_form.new_col_pk = false;
                                                cx.notify();
                                            }))
                                            .child("+ Adicionar Coluna"),
                                    ),
                            )
                            .into_any_element(),
                        StructureSubTab::IndexesAndConstraints => div()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(div().text_xs().text_color(palette.primary).child("ÍNDICES"))
                            .children(draft_clone.indexes.iter().enumerate().map(|(idx_i, idx)| {
                                div()
                                    .px_3()
                                    .py_2()
                                    .rounded(px(5.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .bg(palette.surface)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_xs()
                                    .child(format!(
                                        "{} ({}) {}",
                                        idx.name,
                                        idx.columns.join(", "),
                                        if idx.unique { "[UNIQUE]" } else { "" }
                                    ))
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("ddl-rmi-{idx_i}")))
                                            .cursor_pointer()
                                            .text_color(palette.error)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if let Some(WorkspaceTab::TableStructure {
                                                    draft,
                                                    ..
                                                }) = this.state.tabs.get_mut(tab_idx)
                                                    && idx_i < draft.indexes.len()
                                                {
                                                    draft.indexes.remove(idx_i);
                                                }
                                                cx.notify();
                                            }))
                                            .child("Remover"),
                                    )
                            }))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .children(
                                        [
                                            (
                                                StructureFormField::NewIdxName,
                                                self.structure_form.new_idx_name.clone(),
                                                "idx_nome",
                                            ),
                                            (
                                                StructureFormField::NewIdxColumns,
                                                self.structure_form.new_idx_columns.clone(),
                                                "col1, col2",
                                            ),
                                        ]
                                        .into_iter()
                                        .map(
                                            |(field, val, placeholder)| {
                                                let is_f = focused == Some(field);
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "ddl-idx-f-{}",
                                                        field.label()
                                                    )))
                                                    .w(px(180.0))
                                                    .h(px(26.0))
                                                    .px_2()
                                                    .rounded(px(4.0))
                                                    .border_1()
                                                    .border_color(if is_f {
                                                        palette.primary
                                                    } else {
                                                        palette.border
                                                    })
                                                    .bg(palette.background)
                                                    .cursor_text()
                                                    .flex()
                                                    .items_center()
                                                    .text_xs()
                                                    .text_color(if val.is_empty() {
                                                        palette.text_secondary
                                                    } else {
                                                        palette.text_primary
                                                    })
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.structure_form.focused_field =
                                                            Some(field);
                                                        cx.notify();
                                                    }))
                                                    .child(if val.is_empty() && !is_f {
                                                        placeholder.to_string()
                                                    } else if is_f {
                                                        format!("{val}|")
                                                    } else {
                                                        val
                                                    })
                                            },
                                        ),
                                    )
                                    .child(
                                        div()
                                            .id("ddl-idx-uniq")
                                            .px_2()
                                            .py(px(3.0))
                                            .rounded(px(4.0))
                                            .border_1()
                                            .border_color(if self.structure_form.new_idx_unique {
                                                palette.primary
                                            } else {
                                                palette.border
                                            })
                                            .cursor_pointer()
                                            .text_xs()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.structure_form.new_idx_unique =
                                                    !this.structure_form.new_idx_unique;
                                                cx.notify();
                                            }))
                                            .child("UNIQUE"),
                                    )
                                    .child(
                                        div()
                                            .id("ddl-add-idx")
                                            .px_3()
                                            .py(px(3.0))
                                            .rounded(px(4.0))
                                            .bg(palette.primary)
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(palette.text_on_primary)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let name = this
                                                    .structure_form
                                                    .new_idx_name
                                                    .trim()
                                                    .to_string();
                                                let cols: Vec<String> = this
                                                    .structure_form
                                                    .new_idx_columns
                                                    .split(',')
                                                    .map(|s| s.trim().to_string())
                                                    .filter(|s| !s.is_empty())
                                                    .collect();
                                                if name.is_empty() || cols.is_empty() {
                                                    return;
                                                }
                                                if let Some(WorkspaceTab::TableStructure {
                                                    draft,
                                                    ..
                                                }) = this.state.tabs.get_mut(tab_idx)
                                                {
                                                    draft.indexes.push(IndexSpec {
                                                        name,
                                                        columns: cols,
                                                        unique: this.structure_form.new_idx_unique,
                                                    });
                                                }
                                                this.structure_form.new_idx_name.clear();
                                                this.structure_form.new_idx_columns.clear();
                                                this.structure_form.new_idx_unique = false;
                                                cx.notify();
                                            }))
                                            .child("+ Índice"),
                                    ),
                            )
                            .child(
                                div()
                                    .mt_2()
                                    .text_xs()
                                    .text_color(palette.primary)
                                    .child("FOREIGN KEYS"),
                            )
                            .children(draft_clone.foreign_keys.iter().map(|fk| {
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child(format!(
                                        "{}: ({}) -> {}.{}({})",
                                        fk.name,
                                        fk.column,
                                        fk.ref_schema,
                                        fk.ref_table,
                                        fk.ref_column
                                    ))
                            }))
                            .child(
                                div()
                                    .mt_2()
                                    .text_xs()
                                    .text_color(palette.primary)
                                    .child("CONSTRAINTS"),
                            )
                            .children(draft_clone.constraints.iter().map(|c| {
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child(format!("{} [{}]: {}", c.name, c.kind, c.definition))
                            }))
                            .into_any_element(),
                        StructureSubTab::DdlPreview => div()
                            .p_3()
                            .rounded(px(6.0))
                            .border_1()
                            .border_color(palette.border)
                            .bg(palette.surface)
                            .flex()
                            .flex_col()
                            .gap_2()
                            .children(
                                ddl_preview_lines
                                    .into_iter()
                                    .flat_map(|stmt| {
                                        let formatted = format!("{stmt};");
                                        formatted.lines().map(ToOwned::to_owned).collect::<Vec<_>>()
                                    })
                                    .map(|line| {
                                        div().flex().items_center().text_xs().children(
                                            tokenize_line(&line, SqlDialect::PostgreSql)
                                                .into_iter()
                                                .map(|tok| {
                                                    div()
                                                        .text_color(Self::token_color(
                                                            tok.kind, palette,
                                                        ))
                                                        .child(tok.text)
                                                }),
                                        )
                                    }),
                            )
                            .into_any_element(),
                    }),
            )
            .into_any_element()
    }

    fn render_connection_dialog(
        &self,
        dialog: &ConnectionDialogState,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let is_editing = dialog.editing_id.is_some();
        let selected_driver = dialog.driver;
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
                                    .child(driver_logo(selected_driver, 20.0))
                                    .child(div().text_sm().text_color(palette.text_primary).child(
                                        if is_editing {
                                            format!("Editar Conexão — {}", selected_driver.display_name())
                                        } else {
                                            format!("Nova Conexão — {}", selected_driver.display_name())
                                        },
                                    )),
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
                            .when(!is_editing, |s| {
                                s.child(
                                    div()
                                        .pb_2()
                                        .flex()
                                        .flex_wrap()
                                        .gap_1()
                                        .children(
                                            DriverKind::PRIMARY_UI_DRIVERS.iter().copied().map(
                                                |kind| {
                                                    let active = kind == selected_driver;
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "drv-pick-{}",
                                                            kind.driver_id()
                                                        )))
                                                        .px_2()
                                                        .py_1()
                                                        .rounded(px(5.0))
                                                        .border_1()
                                                        .border_color(if active {
                                                            palette.primary
                                                        } else {
                                                            palette.border
                                                        })
                                                        .bg(if active {
                                                            palette.primary_tint(0.18)
                                                        } else {
                                                            gpui::Hsla::from(palette.background)
                                                        })
                                                        .cursor_pointer()
                                                        .flex()
                                                        .items_center()
                                                        .gap_1()
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                if let Some(d) =
                                                                    this.connection_dialog.as_mut()
                                                                {
                                                                    d.set_driver(kind);
                                                                }
                                                                cx.notify();
                                                            },
                                                        ))
                                                        .child(driver_logo(kind, 16.0))
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(if active {
                                                                    palette.primary
                                                                } else {
                                                                    palette.text_secondary
                                                                })
                                                                .child(match kind {
                                                                    DriverKind::SqlServer => {
                                                                        "SQL Server"
                                                                    }
                                                                    DriverKind::Oracle => "Oracle",
                                                                    other => other.display_name(),
                                                                }),
                                                        )
                                                },
                                            ),
                                        ),
                                )
                            })
                            .children(
                                ConnectionField::visible_for(selected_driver)
                                    .iter()
                                    .copied()
                                    .map(|field| {
                                        let focused = field == active_field;
                                        let value = dialog.display_value(field);
                                        let lbl = field.label_for(selected_driver);
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_3()
                                            .child(
                                                div()
                                                    .w(px(124.0))
                                                    .text_xs()
                                                    .text_color(palette.text_secondary)
                                                    .child(lbl),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!("cf-{lbl}")))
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
                                                        if let Some(d) =
                                                            this.connection_dialog.as_mut()
                                                        {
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
                                    }),
                            )
                            .when(!selected_driver.is_file_based(), |s| {
                                s.child(
                                    div()
                                        .pt_1()
                                        .flex()
                                        .items_center()
                                        .gap_3()
                                        .child(
                                            div()
                                                .w(px(124.0))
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
                                        .child(div().flex().flex_wrap().gap_1().children(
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
                                        )),
                                )
                            })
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
                                    .child(div().text_xs().text_color(palette.text_primary).child(
                                        if testing {
                                            "Testando..."
                                        } else {
                                            "Testar Conexão"
                                        },
                                    )),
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
            .on_action(cx.listener(|this, _: &OpenPreferences, _, cx| {
                this.execute_command(PaletteCommand::OpenPreferences, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseOverlay, _, cx| {
                this.open_menu = None;
                this.command_palette_open = false;
                this.connection_dialog = None;
                this.update_modal_open = false;
                this.filter_focused = false;
                this.autocomplete_items.clear();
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
            .on_action(cx.listener(|this, _: &RunCurrentStatement, _, cx| {
                this.run_sql(false, cx);
            }))
            .on_action(cx.listener(|this, _: &RunFullScript, _, cx| {
                this.run_sql(true, cx);
            }))
            .on_action(cx.listener(|this, _: &FormatSql, _, cx| {
                this.format_active_sql(cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleComment, _, cx| {
                this.toggle_comment_active_line(cx);
            }))
            .on_action(cx.listener(|this, _: &TriggerAutocomplete, _, cx| {
                this.trigger_autocomplete(cx);
            }))
            .on_action(cx.listener(|this, _: &SaveSqlScript, _, cx| {
                this.save_active_sql_script(cx);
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
            .child(self.render_menu_bar(window, &palette, cx))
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
            .when_some(self.destructive_confirm.clone(), |s, confirm| {
                s.child(self.render_destructive_confirm_modal(&confirm, &palette, cx))
            })
            .when(self.update_modal_open, |s| {
                s.child(self.render_update_modal(&palette, cx))
            })
    }
}

impl RootView {
    /// Renderiza o modal de verificação e instalação de atualizações via GitHub Releases.
    fn render_update_modal(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id("update-modal-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .bg(palette.backdrop())
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(540.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(palette.border)
                    .bg(palette.surface)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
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
                                    .child(icon(IconName::Refresh, 15.0, palette.primary))
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(palette.text_primary)
                                            .child("Atualizações via GitHub"),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child(format!("Versão atual: v{CURRENT_VERSION}")),
                            ),
                    )
                    .child(match &self.update_state {
                        UpdateModalState::Idle | UpdateModalState::Checking => div()
                            .p_5()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(icon(IconName::Refresh, 16.0, palette.primary))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(palette.text_primary)
                                    .child("Consultando GitHub Releases..."),
                            ),
                        UpdateModalState::UpToDate {
                            current_version,
                            latest_version,
                        } => div()
                            .p_5()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(icon(IconName::Play, 15.0, palette.success))
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(palette.text_primary)
                                            .child("O KORO - Database Studio já está atualizado!"),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child(format!(
                                        "Versão instalada: v{current_version} • Último release no GitHub: v{latest_version}"
                                    )),
                            ),
                        UpdateModalState::Available(release) => {
                            let release_clone = release.clone();
                            let recommended = release.recommended_asset.clone();
                            div()
                                .p_4()
                                .flex()
                                .flex_col()
                                .gap_3()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(palette.primary)
                                                .child(release.title.clone()),
                                        )
                                        .child(
                                            div()
                                                .px_2()
                                                .py(px(2.0))
                                                .rounded(px(4.0))
                                                .bg(palette.primary_tint(0.16))
                                                .text_xs()
                                                .text_color(palette.primary)
                                                .child(release.tag_name.clone()),
                                        ),
                                )
                                .child(
                                    div()
                                        .max_h(px(160.0))
                                        .p_3()
                                        .rounded(px(6.0))
                                        .border_1()
                                        .border_color(palette.border)
                                        .bg(palette.background)
                                        .text_xs()
                                        .text_color(palette.text_secondary)
                                        .overflow_hidden()
                                        .child(release.notes.clone()),
                                )
                                .when_some(recommended.clone(), |s, asset| {
                                    let size_mb = asset.size as f64 / (1024.0 * 1024.0);
                                    s.child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_primary)
                                            .child(format!(
                                                "Pacote recomendado: {} ({size_mb:.1} MB)",
                                                asset.name
                                            )),
                                    )
                                })
                                .when(recommended.is_none(), |s| {
                                    s.child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.warning)
                                            .child(format!(
                                                "Nenhum pacote automático encontrado para este sistema. Release: {}",
                                                release_clone.html_url
                                            )),
                                    )
                                })
                        }
                        UpdateModalState::Downloading(name) => div()
                            .p_5()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(palette.text_primary)
                                    .child(format!("Baixando {name}...")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child("Aguarde enquanto o pacote é transferido do GitHub Releases."),
                            ),
                        UpdateModalState::Installed(outcome) => {
                            let (title, detail) = match outcome {
                                InstallOutcome::ReplacedNeedsRestart(path) => (
                                    "Atualização aplicada! Reinicie para usar a nova versão.",
                                    format!("Executável atualizado em: {}", path.display()),
                                ),
                                InstallOutcome::DownloadedAndLaunched(path) => (
                                    "Atualização baixada e aberta!",
                                    format!("Arquivo salvo em: {}", path.display()),
                                ),
                                InstallOutcome::DownloadedOnly(path) => (
                                    "Atualização baixada!",
                                    format!("Execute manualmente o arquivo salvo em: {}", path.display()),
                                ),
                            };
                            div()
                                .p_5()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(palette.success)
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.text_secondary)
                                        .child(detail),
                                )
                        }
                        UpdateModalState::Error(err) => div()
                            .p_5()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(palette.error)
                                    .child("Não foi possível concluir a atualização"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child(err.clone()),
                            ),
                    })
                    .child(
                        div()
                            .px_4()
                            .py_3()
                            .border_t_1()
                            .border_color(palette.border)
                            .bg(palette.surface_elevated)
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap_2()
                            .when(
                                !matches!(
                                    self.update_state,
                                    UpdateModalState::Checking | UpdateModalState::Downloading(_)
                                ),
                                |s| {
                                    s.child(
                                        div()
                                            .id("update-recheck-btn")
                                            .px_3()
                                            .py(px(6.0))
                                            .rounded(px(4.0))
                                            .border_1()
                                            .border_color(palette.border)
                                            .bg(palette.surface)
                                            .hover(|h| h.bg(palette.background))
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(palette.text_primary)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.check_for_updates_async(true, cx);
                                            }))
                                            .child("Verificar Novamente"),
                                    )
                                },
                            )
                            .when_some(
                                match &self.update_state {
                                    UpdateModalState::Available(r) => r.recommended_asset.clone(),
                                    _ => None,
                                },
                                |s, asset| {
                                    s.child(
                                        div()
                                            .id("update-install-btn")
                                            .px_3()
                                            .py(px(6.0))
                                            .rounded(px(4.0))
                                            .bg(palette.primary)
                                            .hover(|h| h.bg(palette.primary_hover))
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(palette.text_on_primary)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.install_update_asset(asset.clone(), cx);
                                            }))
                                            .child("Baixar e Instalar"),
                                    )
                                },
                            )
                            .when_some(
                                match &self.update_state {
                                    UpdateModalState::Installed(
                                        InstallOutcome::ReplacedNeedsRestart(p),
                                    ) => Some(p.clone()),
                                    _ => None,
                                },
                                |s, path| {
                                    s.child(
                                        div()
                                            .id("update-relaunch-btn")
                                            .px_3()
                                            .py(px(6.0))
                                            .rounded(px(4.0))
                                            .bg(palette.primary)
                                            .hover(|h| h.bg(palette.primary_hover))
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(palette.text_on_primary)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if let Err(err) = relaunch_updated_app(Some(&path))
                                                {
                                                    this.update_state =
                                                        UpdateModalState::Error(err);
                                                    cx.notify();
                                                }
                                            }))
                                            .child("Reiniciar Agora"),
                                    )
                                },
                            )
                            .child(
                                div()
                                    .id("update-close-btn")
                                    .px_3()
                                    .py(px(6.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .bg(palette.surface)
                                    .hover(|h| h.bg(palette.background))
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.update_modal_open = false;
                                        cx.notify();
                                    }))
                                    .child("Fechar"),
                            ),
                    ),
            )
    }
}

// ---------------------------------------------------------------------------
// Fase 6 — Ferramentas Avançadas (EXPLAIN, Monitoramento, ERD, Transfer, Roles)
// ---------------------------------------------------------------------------

impl RootView {
    /// Abre a aba de Execution Plan para a instrução SQL atual do editor ativo.
    fn run_explain_for_active_sql(&mut self, analyze: bool, cx: &mut Context<Self>) {
        let Some(conn_id) = self.active_sql_connection_id() else {
            self.state.push_message(
                true,
                "Conecte-se a um servidor PostgreSQL para executar EXPLAIN.",
            );
            self.state.select_bottom_tab(BottomPanelTab::Messages);
            cx.notify();
            return;
        };

        let sql = match self.state.active_tab_ref() {
            Some(WorkspaceTab::SqlEditor {
                content,
                cursor_line,
                cursor_col,
                ..
            }) => {
                let offset = line_col_to_byte_offset(content, *cursor_line, *cursor_col);
                statement_at_offset(content, offset)
                    .map(|s| s.text)
                    .unwrap_or_else(|| content.trim().to_string())
            }
            _ => String::new(),
        };

        if sql.trim().is_empty() {
            self.state.push_message(
                true,
                "Abra um SQL Editor com uma consulta válida para executar EXPLAIN.",
            );
            self.state.select_bottom_tab(BottomPanelTab::Messages);
            cx.notify();
            return;
        }

        let tab_idx = self
            .state
            .open_execution_plan_tab(conn_id, sql.clone(), analyze);
        let rx = self.bridge.explain_query(conn_id, sql, analyze);
        self.state.push_log(
            LogLevel::Info,
            "explain",
            if analyze {
                "Executando EXPLAIN ANALYZE..."
            } else {
                "Executando EXPLAIN..."
            },
        );
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(WorkspaceTab::ExecutionPlan {
                    loading,
                    plan,
                    error,
                    ..
                }) = this.state.tabs.get_mut(tab_idx)
                {
                    *loading = false;
                    match outcome {
                        Ok(Ok(parsed)) => {
                            *plan = Some(parsed);
                            *error = None;
                        }
                        Ok(Err(err)) => {
                            *error = Some(err.to_string());
                        }
                        Err(_) => {
                            *error = Some("Canal assíncrono do EXPLAIN encerrado.".into());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Abre ou atualiza a aba de Monitoramento para a conexão indicada.
    fn open_monitoring(&mut self, conn_id: Uuid, conn_name: &str, cx: &mut Context<Self>) {
        let tab_idx = self.state.open_monitoring_tab(conn_id, conn_name);
        self.refresh_monitoring_tab(tab_idx, conn_id, cx);
    }

    fn refresh_monitoring_tab(&mut self, tab_idx: usize, conn_id: Uuid, cx: &mut Context<Self>) {
        if let Some(WorkspaceTab::Monitoring { loading, error, .. }) =
            self.state.tabs.get_mut(tab_idx)
        {
            *loading = true;
            *error = None;
        }
        let rx = self.bridge.fetch_monitoring_snapshot(conn_id);
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(WorkspaceTab::Monitoring {
                    loading,
                    snapshot,
                    error,
                    ..
                }) = this.state.tabs.get_mut(tab_idx)
                {
                    *loading = false;
                    match outcome {
                        Ok(Ok(snap)) => {
                            *snapshot = Some(snap);
                            *error = None;
                        }
                        Ok(Err(err)) => {
                            *error = Some(err.to_string());
                        }
                        Err(_) => {
                            *error = Some("Falha interna ao coletar monitoramento.".into());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn control_backend_session(
        &mut self,
        tab_idx: usize,
        conn_id: Uuid,
        pid: i32,
        terminate: bool,
        cx: &mut Context<Self>,
    ) {
        let rx = self.bridge.control_session_backend(conn_id, pid, terminate);
        let action = if terminate { "encerrar" } else { "cancelar" };
        self.state.push_log(
            LogLevel::Info,
            "monitor",
            format!("Solicitando {action} backend PID {pid}..."),
        );
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(Ok(true)) => {
                        this.state.push_message(
                            false,
                            format!("Sinal enviado com sucesso para PID {pid} ({action})."),
                        );
                        this.refresh_monitoring_tab(tab_idx, conn_id, cx);
                    }
                    Ok(Ok(false)) => {
                        this.state.push_message(
                            true,
                            format!("Servidor retornou false ao tentar {action} PID {pid}."),
                        );
                    }
                    Ok(Err(err)) => {
                        this.state.push_message(true, err.to_string());
                    }
                    Err(_) => {
                        this.state.push_message(true, "Canal assíncrono encerrado.");
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Abre ou atualiza a aba de ER Diagram para um schema.
    fn open_erd(
        &mut self,
        conn_id: Uuid,
        database: String,
        schema: String,
        cx: &mut Context<Self>,
    ) {
        let tab_idx = self
            .state
            .open_erd_tab(conn_id, database.clone(), schema.clone());
        self.refresh_erd_tab(tab_idx, conn_id, database, schema, cx);
    }

    fn refresh_erd_tab(
        &mut self,
        tab_idx: usize,
        conn_id: Uuid,
        database: String,
        schema: String,
        cx: &mut Context<Self>,
    ) {
        if let Some(WorkspaceTab::ErDiagram { loading, error, .. }) =
            self.state.tabs.get_mut(tab_idx)
        {
            *loading = true;
            *error = None;
        }
        let rx = self.bridge.fetch_schema_erd(conn_id, database, schema);
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(WorkspaceTab::ErDiagram {
                    loading,
                    diagram,
                    error,
                    ..
                }) = this.state.tabs.get_mut(tab_idx)
                {
                    *loading = false;
                    match outcome {
                        Ok(Ok(erd)) => {
                            *diagram = Some(erd);
                            *error = None;
                        }
                        Ok(Err(err)) => {
                            *error = Some(err.to_string());
                        }
                        Err(_) => {
                            *error = Some("Falha interna ao carregar ER Diagram.".into());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Abre a aba de Data Transfer pré-preenchida com caminho padrão e opções.
    #[allow(clippy::too_many_arguments)]
    fn open_data_transfer(
        &mut self,
        conn_id: Option<Uuid>,
        database: String,
        schema: String,
        table: String,
        source_result: Option<QueryResultSet>,
        mode: TransferMode,
        cx: &mut Context<Self>,
    ) {
        let base_name = if table.trim().is_empty() {
            "exportacao"
        } else {
            table.trim()
        };
        let ext = self.transfer_form.format.extension();
        self.transfer_form.mode = mode;
        self.transfer_form.delimiter = self.state.settings.data_formats.csv_delimiter.clone();
        self.transfer_form.include_header = self.state.settings.data_formats.export_include_header;
        self.transfer_form.null_repr = self.state.settings.data_formats.null_display.clone();
        self.transfer_form.batch_size = self
            .state
            .settings
            .data_formats
            .import_batch_size
            .to_string();
        self.transfer_form.file_path = self
            .exports_dir
            .join(format!("{base_name}.{ext}"))
            .display()
            .to_string();
        self.transfer_form.active_field = None;
        self.state
            .open_data_transfer_tab(conn_id, database, schema, table, source_result);
        cx.notify();
    }

    fn execute_data_transfer(&mut self, cx: &mut Context<Self>) {
        let tab_idx = self.state.active_tab;
        let Some(WorkspaceTab::DataTransfer {
            connection_id,
            database,
            schema,
            table,
            source_result,
            ..
        }) = self.state.tabs.get(tab_idx).cloned()
        else {
            return;
        };

        let file_path = self.transfer_form.file_path.trim().to_string();
        if file_path.is_empty() {
            if let Some(WorkspaceTab::DataTransfer { last_error, .. }) =
                self.state.tabs.get_mut(tab_idx)
            {
                *last_error = Some("Informe o caminho completo do arquivo.".into());
            }
            cx.notify();
            return;
        }

        let format = self.transfer_form.format;
        let delimiter = self.transfer_form.delimiter_char();
        let include_header = self.transfer_form.include_header;
        let null_repr = self.transfer_form.null_repr.clone();
        let batch_size = self.transfer_form.parsed_batch_size();
        let mode = self.transfer_form.mode;
        let started = std::time::Instant::now();

        match mode {
            TransferMode::Export => {
                let Some(result) = source_result else {
                    if let Some(WorkspaceTab::DataTransfer { last_error, .. }) =
                        self.state.tabs.get_mut(tab_idx)
                    {
                        *last_error = Some(
                            "Nenhum conjunto de dados carregado. Abra a aba a partir do Data Grid ou de um resultado SQL."
                                .into(),
                        );
                    }
                    cx.notify();
                    return;
                };
                let fq_table = if table.trim().is_empty() {
                    String::new()
                } else if schema.trim().is_empty() {
                    table.clone()
                } else {
                    format!("{schema}.{table}")
                };
                let content = export_result_set(
                    &result,
                    &TransferExportOptions {
                        format,
                        delimiter,
                        include_header,
                        null_repr,
                        table_name: fq_table,
                    },
                );
                let target_path = PathBuf::from(&file_path);
                match write_transfer_file(&target_path, &content) {
                    Ok(saved) => {
                        let report = TransferReport {
                            mode,
                            format,
                            rows_processed: result.rows.len(),
                            statements_executed: 0,
                            elapsed_ms: started.elapsed().as_millis() as u64,
                            file_path: saved.display().to_string(),
                        };
                        if let Some(WorkspaceTab::DataTransfer {
                            last_report,
                            last_error,
                            ..
                        }) = self.state.tabs.get_mut(tab_idx)
                        {
                            *last_report = Some(report);
                            *last_error = None;
                        }
                        self.state.push_log(
                            LogLevel::Info,
                            "transfer",
                            format!(
                                "Exportadas {} linha(s) em {} para {}.",
                                result.rows.len(),
                                format.label(),
                                saved.display()
                            ),
                        );
                    }
                    Err(err) => {
                        if let Some(WorkspaceTab::DataTransfer { last_error, .. }) =
                            self.state.tabs.get_mut(tab_idx)
                        {
                            *last_error = Some(err.to_string());
                        }
                    }
                }
                cx.notify();
            }
            TransferMode::Import => {
                let Some(conn_id) = connection_id else {
                    if let Some(WorkspaceTab::DataTransfer { last_error, .. }) =
                        self.state.tabs.get_mut(tab_idx)
                    {
                        *last_error = Some(
                            "Conecte-se a um banco PostgreSQL para executar importação.".into(),
                        );
                    }
                    cx.notify();
                    return;
                };
                let raw = match read_transfer_file(std::path::Path::new(&file_path)) {
                    Ok(txt) => txt,
                    Err(err) => {
                        if let Some(WorkspaceTab::DataTransfer { last_error, .. }) =
                            self.state.tabs.get_mut(tab_idx)
                        {
                            *last_error = Some(err.to_string());
                        }
                        cx.notify();
                        return;
                    }
                };
                let parsed = match format {
                    TransferFormat::Csv => parse_csv_rows(&raw, delimiter, include_header),
                    TransferFormat::Txt => parse_csv_rows(&raw, '\t', include_header),
                    TransferFormat::Json => parse_json_rows(&raw),
                    TransferFormat::Sql | TransferFormat::Xml => Err(rust_dbeaver_core::CoreError::Validation(
                        "Importação direta suportada para CSV, TXT e JSON. Para SQL use o SQL Editor."
                            .into(),
                    )),
                };
                let (cols, rows) = match parsed {
                    Ok(pair) => pair,
                    Err(err) => {
                        if let Some(WorkspaceTab::DataTransfer { last_error, .. }) =
                            self.state.tabs.get_mut(tab_idx)
                        {
                            *last_error = Some(err.to_string());
                        }
                        cx.notify();
                        return;
                    }
                };
                let row_count = rows.len();
                let stmts = match build_import_insert_statements(
                    &schema, &table, &cols, &rows, &null_repr, batch_size,
                ) {
                    Ok(s) => s,
                    Err(err) => {
                        if let Some(WorkspaceTab::DataTransfer { last_error, .. }) =
                            self.state.tabs.get_mut(tab_idx)
                        {
                            *last_error = Some(err.to_string());
                        }
                        cx.notify();
                        return;
                    }
                };
                let stmt_count = stmts.len();
                if let Some(WorkspaceTab::DataTransfer {
                    running,
                    last_error,
                    ..
                }) = self.state.tabs.get_mut(tab_idx)
                {
                    *running = true;
                    *last_error = None;
                }
                let rx = self.bridge.apply_table_changes(conn_id, database, stmts);
                cx.notify();

                cx.spawn(async move |this, cx| {
                    let outcome = rx.await;
                    let _ = this.update(cx, |this, cx| {
                        if let Some(WorkspaceTab::DataTransfer {
                            running,
                            last_report,
                            last_error,
                            ..
                        }) = this.state.tabs.get_mut(tab_idx)
                        {
                            *running = false;
                            match outcome {
                                Ok(Ok(_)) => {
                                    *last_report = Some(TransferReport {
                                        mode,
                                        format,
                                        rows_processed: row_count,
                                        statements_executed: stmt_count,
                                        elapsed_ms: started.elapsed().as_millis() as u64,
                                        file_path: file_path.clone(),
                                    });
                                    *last_error = None;
                                }
                                Ok(Err(err)) => {
                                    *last_error = Some(err.to_string());
                                }
                                Err(_) => {
                                    *last_error =
                                        Some("Canal assíncrono de importação encerrado.".into());
                                }
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }

    /// Abre ou atualiza a aba de gerenciamento de Usuários, Roles e Grants.
    fn open_user_manager(&mut self, conn_id: Uuid, conn_name: &str, cx: &mut Context<Self>) {
        let tab_idx = self.state.open_user_manager_tab(conn_id, conn_name);
        self.refresh_user_manager_tab(tab_idx, conn_id, cx);
    }

    fn refresh_user_manager_tab(&mut self, tab_idx: usize, conn_id: Uuid, cx: &mut Context<Self>) {
        if let Some(WorkspaceTab::UserManager { loading, error, .. }) =
            self.state.tabs.get_mut(tab_idx)
        {
            *loading = true;
            *error = None;
        }
        let rx = self.bridge.fetch_roles_snapshot(conn_id);
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(WorkspaceTab::UserManager {
                    loading,
                    snapshot,
                    error,
                    ..
                }) = this.state.tabs.get_mut(tab_idx)
                {
                    *loading = false;
                    match outcome {
                        Ok(Ok(snap)) => {
                            *snapshot = Some(snap);
                            *error = None;
                        }
                        Ok(Err(err)) => {
                            *error = Some(err.to_string());
                        }
                        Err(_) => {
                            *error = Some("Falha interna ao carregar roles e permissões.".into());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn run_role_sql(&mut self, tab_idx: usize, conn_id: Uuid, sql: String, cx: &mut Context<Self>) {
        let rx = self.bridge.execute_query(conn_id, sql.clone(), 10);
        self.state.push_log(LogLevel::Info, "roles", sql);
        cx.notify();

        cx.spawn(async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(Ok(_)) => {
                        this.state
                            .push_message(false, "Operação de role/permissão aplicada.");
                        this.refresh_user_manager_tab(tab_idx, conn_id, cx);
                    }
                    Ok(Err(err)) => {
                        this.state.push_message(true, err.to_string());
                    }
                    Err(_) => {
                        this.state.push_message(true, "Canal assíncrono encerrado.");
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn handle_transfer_form_key(
        &mut self,
        key: &str,
        mods: &gpui::Modifiers,
        key_char: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if key == "escape" {
            self.transfer_form.active_field = None;
            self.input_select_all = false;
            cx.notify();
            return;
        }
        if key == "enter" {
            self.input_select_all = false;
            self.execute_data_transfer(cx);
            return;
        }
        let mut sel_all = self.input_select_all;
        let changed = if let Some(target) = self.transfer_form.active_text_mut() {
            Self::apply_single_line_input_key(
                target,
                &mut sel_all,
                key,
                mods,
                key_char,
                false,
                cx,
            )
        } else {
            false
        };
        self.input_select_all = sel_all;
        if changed {
            cx.notify();
        }
    }

    fn handle_user_form_key(
        &mut self,
        key: &str,
        mods: &gpui::Modifiers,
        key_char: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if key == "escape" {
            self.user_form.active_field = None;
            self.input_select_all = false;
            cx.notify();
            return;
        }
        let mut sel_all = self.input_select_all;
        let changed = if let Some(target) = self.user_form.active_text_mut() {
            Self::apply_single_line_input_key(
                target,
                &mut sel_all,
                key,
                mods,
                key_char,
                false,
                cx,
            )
        } else {
            false
        };
        self.input_select_all = sel_all;
        if changed {
            cx.notify();
        }
    }

    fn render_plan_node_rows(
        node: &ExecutionPlanNode,
        depth: usize,
        max_cost: f64,
        palette: &ThemePalette,
        out: &mut Vec<AnyElement>,
    ) {
        let ratio = if max_cost > 0.0 {
            (node.total_cost / max_cost).clamp(0.03, 1.0)
        } else {
            0.05
        };
        let bar_w = (ratio * 140.0) as f32;
        let indent = px((depth as f32) * 18.0);
        let rel_label = match (&node.relation, &node.alias) {
            (Some(r), Some(a)) if r != a => format!(" on {r} ({a})"),
            (Some(r), _) => format!(" on {r}"),
            _ => String::new(),
        };
        let actual_label = match (node.actual_time_ms, node.actual_rows) {
            (Some(t), Some(r)) => format!(" · actual: {t:.2} ms / {r:.0} rows"),
            _ => String::new(),
        };

        out.push(
            div()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(palette.border)
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .pl(indent)
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.primary)
                                        .child(format!("{}{}", node.node_type, rel_label)),
                                )
                                .child(div().text_xs().text_color(palette.text_secondary).child(
                                    format!(
                                        "cost: {:.2}..{:.2} · rows: {:.0}{}",
                                        node.startup_cost,
                                        node.total_cost,
                                        node.plan_rows,
                                        actual_label
                                    ),
                                )),
                        )
                        .when_some(node.index_cond.clone(), |s, cond| {
                            s.child(
                                div()
                                    .text_xs()
                                    .text_color(palette.success)
                                    .child(format!("Index Cond: {cond}")),
                            )
                        })
                        .when_some(node.filter.clone(), |s, flt| {
                            s.child(
                                div()
                                    .text_xs()
                                    .text_color(palette.warning)
                                    .child(format!("Filter: {flt}")),
                            )
                        }),
                )
                .child(
                    div()
                        .w(px(140.0))
                        .h(px(8.0))
                        .rounded(px(4.0))
                        .bg(palette.surface_elevated)
                        .overflow_hidden()
                        .flex_shrink_0()
                        .child(
                            div()
                                .h_full()
                                .w(px(bar_w))
                                .rounded(px(4.0))
                                .bg(palette.primary),
                        ),
                )
                .into_any_element(),
        );

        for child in &node.children {
            Self::render_plan_node_rows(child, depth + 1, max_cost, palette, out);
        }
    }

    fn render_execution_plan_tab(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tab_idx = self.state.active_tab;
        let Some(WorkspaceTab::ExecutionPlan {
            sql,
            analyze,
            loading,
            show_raw_json,
            plan,
            error,
            ..
        }) = self.state.active_tab_ref()
        else {
            return div().flex_1().into_any_element();
        };

        let sql = sql.clone();
        let analyze = *analyze;
        let loading = *loading;
        let show_raw_json = *show_raw_json;
        let plan = plan.clone();
        let error = error.clone();

        let body: AnyElement = if loading {
            div()
                .p_4()
                .text_xs()
                .text_color(palette.text_secondary)
                .child("Gerando plano de execução no servidor...")
                .into_any_element()
        } else if let Some(err) = error {
            div()
                .p_4()
                .text_xs()
                .text_color(palette.error)
                .child(err)
                .into_any_element()
        } else if let Some(plan) = plan {
            if show_raw_json {
                div()
                    .p_3()
                    .text_xs()
                    .text_color(palette.text_primary)
                    .child(plan.raw_json)
                    .into_any_element()
            } else if let Some(root) = &plan.root {
                let mut rows = Vec::new();
                Self::render_plan_node_rows(root, 0, root.total_cost, palette, &mut rows);
                div().flex().flex_col().children(rows).into_any_element()
            } else {
                div()
                    .p_4()
                    .text_xs()
                    .text_color(palette.text_secondary)
                    .child("Plano retornado sem nó raiz.")
                    .into_any_element()
            }
        } else {
            div()
                .p_4()
                .text_xs()
                .text_color(palette.text_secondary)
                .child("Sem plano carregado.")
                .into_any_element()
        };

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(palette.background)
            .flex()
            .flex_col()
            .child(
                div()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(palette.border)
                    .bg(palette.surface)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(icon(IconName::Flashlight, 14.0, palette.primary))
                            .child(div().text_xs().text_color(palette.text_primary).child(
                                if analyze {
                                    "EXPLAIN ANALYZE"
                                } else {
                                    "EXPLAIN"
                                },
                            ))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .truncate()
                                    .child(sql),
                            ),
                    )
                    .child(
                        div()
                            .id("explain-toggle-json")
                            .px_2()
                            .py(px(3.0))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(palette.border)
                            .cursor_pointer()
                            .text_xs()
                            .text_color(palette.primary)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(WorkspaceTab::ExecutionPlan { show_raw_json, .. }) =
                                    this.state.tabs.get_mut(tab_idx)
                                {
                                    *show_raw_json = !*show_raw_json;
                                    cx.notify();
                                }
                            }))
                            .child(if show_raw_json {
                                "Ver Árvore"
                            } else {
                                "Ver JSON"
                            }),
                    ),
            )
            .child(
                div()
                    .id("explain-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
            .into_any_element()
    }

    fn render_monitoring_tab(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tab_idx = self.state.active_tab;
        let Some(WorkspaceTab::Monitoring {
            connection_id,
            loading,
            snapshot,
            error,
            ..
        }) = self.state.active_tab_ref()
        else {
            return div().flex_1().into_any_element();
        };
        let conn_id = *connection_id;
        let loading = *loading;
        let snapshot = snapshot.clone();
        let error = error.clone();
        let sub = self.monitoring_subtab;

        let content: AnyElement = if loading {
            div()
                .p_4()
                .text_xs()
                .text_color(palette.text_secondary)
                .child("Coletando métricas do servidor...")
                .into_any_element()
        } else if let Some(err) = error {
            div()
                .p_4()
                .text_xs()
                .text_color(palette.error)
                .child(err)
                .into_any_element()
        } else if let Some(snap) = snapshot {
            match sub {
                MonitoringSubTab::Sessions => div()
                    .flex()
                    .flex_col()
                    .children(snap.sessions.iter().map(|s| {
                        let pid = s.pid;
                        div()
                            .px_3()
                            .py_2()
                            .border_b_1()
                            .border_color(palette.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(palette.primary)
                                                    .child(format!("PID {pid}")),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(palette.text_primary)
                                                    .child(format!("{}@{}", s.user, s.database)),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(if s.state == "active" {
                                                        palette.success
                                                    } else {
                                                        palette.text_secondary
                                                    })
                                                    .child(format!(
                                                        "{} · {} ms",
                                                        s.state, s.duration_ms
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_secondary)
                                            .truncate()
                                            .child(s.query.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .flex_shrink_0()
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("mon-cancel-{pid}")))
                                            .px_2()
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .border_1()
                                            .border_color(palette.warning)
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(palette.warning)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.control_backend_session(
                                                    tab_idx, conn_id, pid, false, cx,
                                                );
                                            }))
                                            .child("Cancelar"),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("mon-term-{pid}")))
                                            .px_2()
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .border_1()
                                            .border_color(palette.error)
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(palette.error)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.control_backend_session(
                                                    tab_idx, conn_id, pid, true, cx,
                                                );
                                            }))
                                            .child("Encerrar"),
                                    ),
                            )
                    }))
                    .into_any_element(),
                MonitoringSubTab::Locks => div()
                    .flex()
                    .flex_col()
                    .children(snap.locks.iter().map(|l| {
                        div()
                            .px_3()
                            .py_2()
                            .border_b_1()
                            .border_color(palette.border)
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.primary)
                                    .child(format!("PID {}", l.pid)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child(format!("{} · {}", l.lock_type, l.mode)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(if l.granted {
                                        palette.success
                                    } else {
                                        palette.error
                                    })
                                    .child(if l.granted { "GRANTED" } else { "WAITING" }),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .truncate()
                                    .child(l.relation.clone()),
                            )
                    }))
                    .into_any_element(),
                MonitoringSubTab::Stats => div()
                    .flex()
                    .flex_col()
                    .children(snap.db_stats.iter().map(|st| {
                        let mb = (st.size_bytes as f64) / (1024.0 * 1024.0);
                        div()
                            .px_3()
                            .py_2()
                            .border_b_1()
                            .border_color(palette.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.primary)
                                            .child(st.database.clone()),
                                    )
                                    .child(
                                        div().text_xs().text_color(palette.text_secondary).child(
                                            format!(
                                                "conexões: {} · commits: {} · rollbacks: {}",
                                                st.num_backends, st.xact_commit, st.xact_rollback
                                            ),
                                        ),
                                    ),
                            )
                            .child(div().text_xs().text_color(palette.success).child(format!(
                                "cache hit: {:.1}% · {:.1} MB",
                                st.cache_hit_ratio, mb
                            )))
                    }))
                    .into_any_element(),
            }
        } else {
            div()
                .p_4()
                .text_xs()
                .text_color(palette.text_secondary)
                .child("Sem snapshot carregado.")
                .into_any_element()
        };

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(palette.background)
            .flex()
            .flex_col()
            .child(
                div()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(palette.border)
                    .bg(palette.surface)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div().flex().items_center().gap_2().children(
                            [
                                (MonitoringSubTab::Sessions, "Sessões"),
                                (MonitoringSubTab::Locks, "Locks"),
                                (MonitoringSubTab::Stats, "Estatísticas"),
                            ]
                            .into_iter()
                            .map(|(tab, label)| {
                                let active = sub == tab;
                                div()
                                    .id(SharedString::from(format!("mon-tab-{label}")))
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .cursor_pointer()
                                    .bg(if active {
                                        palette.primary_tint(0.22)
                                    } else {
                                        gpui::Hsla::from(palette.surface_elevated)
                                    })
                                    .text_xs()
                                    .text_color(if active {
                                        palette.primary
                                    } else {
                                        palette.text_secondary
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.monitoring_subtab = tab;
                                        cx.notify();
                                    }))
                                    .child(label)
                            }),
                        ),
                    )
                    .child(
                        div()
                            .id("mon-refresh")
                            .px_2()
                            .py(px(3.0))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(palette.border)
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_1()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.refresh_monitoring_tab(tab_idx, conn_id, cx);
                            }))
                            .child(icon(IconName::Refresh, 12.0, palette.primary))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child("Atualizar"),
                            ),
                    ),
            )
            .child(
                div()
                    .id("mon-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(content),
            )
            .into_any_element()
    }

    fn render_erd_tab(&self, palette: &ThemePalette, cx: &mut Context<Self>) -> impl IntoElement {
        let tab_idx = self.state.active_tab;
        let Some(WorkspaceTab::ErDiagram {
            connection_id,
            database,
            schema,
            loading,
            diagram,
            error,
            ..
        }) = self.state.active_tab_ref()
        else {
            return div().flex_1().into_any_element();
        };
        let conn_id = *connection_id;
        let db = database.clone();
        let sc = schema.clone();
        let loading = *loading;
        let diagram = diagram.clone();
        let error = error.clone();
        let zoom_pct = diagram
            .as_ref()
            .map(|d| (d.zoom * 100.0) as i32)
            .unwrap_or(100);

        let canvas: AnyElement = if loading {
            div()
                .p_4()
                .text_xs()
                .text_color(palette.text_secondary)
                .child("Gerando diagrama ER do schema...")
                .into_any_element()
        } else if let Some(err) = error {
            div()
                .p_4()
                .text_xs()
                .text_color(palette.error)
                .child(err)
                .into_any_element()
        } else if let Some(erd) = diagram {
            let zoom = erd.zoom.max(0.25);
            let pan_x = erd.pan_x;
            let pan_y = erd.pan_y;
            let relations = erd.relations.clone();
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .overflow_hidden()
                .child(
                    div()
                        .id("erd-canvas")
                        .flex_1()
                        .min_h_0()
                        .bg(palette.background)
                        .relative()
                        .overflow_hidden()
                        .cursor_grab()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, ev: &gpui::MouseDownEvent, _, _| {
                                this.erd_drag = Some(ErdDragState::Pan {
                                    start_mouse_x: f32::from(ev.position.x),
                                    start_mouse_y: f32::from(ev.position.y),
                                    orig_pan_x: pan_x,
                                    orig_pan_y: pan_y,
                                });
                            }),
                        )
                        .children(erd.tables.iter().enumerate().map(|(t_idx, table)| {
                            let left = pan_x + table.x * zoom;
                            let top = pan_y + table.y * zoom;
                            let width = 230.0 * zoom;
                            let orig_x = table.x;
                            let orig_y = table.y;
                            div()
                                .id(SharedString::from(format!("erd-tbl-{t_idx}")))
                                .absolute()
                                .left(px(left))
                                .top(px(top))
                                .w(px(width))
                                .rounded(px(6.0))
                                .border_1()
                                .border_color(palette.border)
                                .bg(palette.surface)
                                .overflow_hidden()
                                .child(
                                    div()
                                        .id(SharedString::from(format!("erd-hdr-{t_idx}")))
                                        .px_2()
                                        .py_1()
                                        .bg(palette.surface_elevated)
                                        .border_b_1()
                                        .border_color(palette.primary)
                                        .cursor_grab()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(
                                                move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                                    cx.stop_propagation();
                                                    this.erd_drag = Some(ErdDragState::Table {
                                                        index: t_idx,
                                                        start_mouse_x: f32::from(ev.position.x),
                                                        start_mouse_y: f32::from(ev.position.y),
                                                        orig_x,
                                                        orig_y,
                                                    });
                                                },
                                            ),
                                        )
                                        .child(icon(IconName::Table, 12.0, palette.primary))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(palette.text_primary)
                                                .truncate()
                                                .child(table.name.clone()),
                                        ),
                                )
                                .children(table.columns.iter().map(|col| {
                                    div()
                                        .px_2()
                                        .py(px(2.0))
                                        .border_b_1()
                                        .border_color(palette.border)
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
                                                .when(col.is_pk, |s| {
                                                    s.child(icon(
                                                        IconName::Key,
                                                        10.0,
                                                        palette.primary,
                                                    ))
                                                })
                                                .when(col.is_fk, |s| {
                                                    s.child(icon(
                                                        IconName::Key,
                                                        10.0,
                                                        palette.warning,
                                                    ))
                                                })
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(palette.text_primary)
                                                        .truncate()
                                                        .child(col.name.clone()),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(palette.text_secondary)
                                                .child(col.data_type.clone()),
                                        )
                                }))
                        })),
                )
                .child(
                    div()
                        .w(px(260.0))
                        .flex_shrink_0()
                        .bg(palette.surface)
                        .border_l_1()
                        .border_color(palette.border)
                        .p_2()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .id("erd-rels-scroll")
                        .overflow_y_scroll()
                        .child(
                            div()
                                .text_xs()
                                .text_color(palette.primary)
                                .child(format!("Relacionamentos ({})", relations.len())),
                        )
                        .children(relations.into_iter().map(|rel| {
                            div()
                                .p_2()
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(palette.border)
                                .bg(palette.background)
                                .flex()
                                .flex_col()
                                .child(div().text_xs().text_color(palette.text_primary).child(
                                    format!(
                                        "{}.{} -> {}.{}",
                                        rel.source_table,
                                        rel.source_column,
                                        rel.target_table,
                                        rel.target_column
                                    ),
                                ))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.text_secondary)
                                        .child(rel.name),
                                )
                        })),
                )
                .into_any_element()
        } else {
            div()
                .p_4()
                .text_xs()
                .text_color(palette.text_secondary)
                .child("Sem diagrama.")
                .into_any_element()
        };

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(palette.border)
                    .bg(palette.surface)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(icon(IconName::LayoutLeft, 14.0, palette.primary))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child(format!("ER Diagram: {db}.{sc}")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id("erd-zoom-out")
                                    .px_2()
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(WorkspaceTab::ErDiagram {
                                            diagram: Some(erd),
                                            ..
                                        }) = this.state.tabs.get_mut(tab_idx)
                                        {
                                            erd.zoom = (erd.zoom - 0.15).max(0.4);
                                            cx.notify();
                                        }
                                    }))
                                    .child("-"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child(format!("{zoom_pct}%")),
                            )
                            .child(
                                div()
                                    .id("erd-zoom-in")
                                    .px_2()
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(WorkspaceTab::ErDiagram {
                                            diagram: Some(erd),
                                            ..
                                        }) = this.state.tabs.get_mut(tab_idx)
                                        {
                                            erd.zoom = (erd.zoom + 0.15).min(2.0);
                                            cx.notify();
                                        }
                                    }))
                                    .child("+"),
                            )
                            .child(
                                div()
                                    .id("erd-autolayout")
                                    .px_2()
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(WorkspaceTab::ErDiagram {
                                            diagram: Some(erd),
                                            ..
                                        }) = this.state.tabs.get_mut(tab_idx)
                                        {
                                            auto_layout_erd(erd);
                                            erd.pan_x = 0.0;
                                            erd.pan_y = 0.0;
                                            cx.notify();
                                        }
                                    }))
                                    .child("Auto-Organizar"),
                            )
                            .child(
                                div()
                                    .id("erd-copy-mermaid")
                                    .px_2()
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.primary)
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(WorkspaceTab::ErDiagram {
                                            diagram: Some(erd),
                                            ..
                                        }) = this.state.tabs.get(tab_idx)
                                        {
                                            let mermaid = export_erd_mermaid(erd);
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                mermaid,
                                            ));
                                            this.state.push_message(
                                                false,
                                                "Diagrama Mermaid copiado para a área de transferência.",
                                            );
                                            cx.notify();
                                        }
                                    }))
                                    .child("Copiar Mermaid"),
                            )
                            .child(
                                div()
                                    .id("erd-refresh")
                                    .p_1()
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.refresh_erd_tab(
                                            tab_idx,
                                            conn_id,
                                            db.clone(),
                                            sc.clone(),
                                            cx,
                                        );
                                    }))
                                    .child(icon(IconName::Refresh, 12.0, palette.primary)),
                            ),
                    ),
            )
            .child(canvas)
            .into_any_element()
    }

    fn render_data_transfer_tab(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(WorkspaceTab::DataTransfer {
            schema,
            table,
            source_result,
            running,
            last_report,
            last_error,
            ..
        }) = self.state.active_tab_ref()
        else {
            return div().flex_1().into_any_element();
        };

        let target_label = if table.is_empty() {
            "Resultado SQL em memória".to_string()
        } else {
            format!("{schema}.{table}")
        };
        let row_info = source_result
            .as_ref()
            .map(|r| format!("{} linha(s) pronta(s)", r.rows.len()))
            .unwrap_or_else(|| "Nenhum resultado em memória".into());
        let running = *running;
        let last_report = last_report.clone();
        let last_error = last_error.clone();
        let form = self.transfer_form.clone();

        let render_input = |id: &'static str,
                            label: &'static str,
                            value: String,
                            field: TransferField,
                            cx: &mut Context<Self>| {
            let focused = form.active_field == Some(field);
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(palette.text_secondary)
                        .child(label),
                )
                .child(
                    div()
                        .id(id)
                        .h(px(28.0))
                        .px_2()
                        .rounded(px(4.0))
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
                        .text_xs()
                        .text_color(palette.text_primary)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.transfer_form.active_field = Some(field);
                            this.editor_focused = false;
                            this.filter_focused = false;
                            cx.notify();
                        }))
                        .child(value),
                )
        };

        div()
            .id("transfer-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(palette.background)
            .overflow_y_scroll()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(icon(IconName::Refresh, 16.0, palette.primary))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(palette.text_primary)
                                    .child(format!("Data Transfer — {target_label}")),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(palette.text_secondary)
                            .child(row_info),
                    ),
            )
            .child(
                div().flex().items_center().gap_2().children(
                    [
                        (TransferMode::Export, "Exportar"),
                        (TransferMode::Import, "Importar"),
                    ]
                    .into_iter()
                    .map(|(m, lbl)| {
                        let active = form.mode == m;
                        div()
                            .id(SharedString::from(format!("tr-mode-{lbl}")))
                            .px_3()
                            .py_1()
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(if active {
                                palette.primary
                            } else {
                                palette.border
                            })
                            .bg(if active {
                                palette.primary_tint(0.22)
                            } else {
                                gpui::Hsla::from(palette.surface)
                            })
                            .cursor_pointer()
                            .text_xs()
                            .text_color(if active {
                                palette.primary
                            } else {
                                palette.text_secondary
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.transfer_form.mode = m;
                                cx.notify();
                            }))
                            .child(lbl)
                    }),
                ),
            )
            .child(div().flex().items_center().gap_2().children(
                TransferFormat::ALL.iter().copied().map(|fmt| {
                    let active = form.format == fmt;
                    div()
                        .id(SharedString::from(format!("tr-fmt-{}", fmt.label())))
                        .px_2()
                        .py(px(3.0))
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(if active {
                            palette.primary
                        } else {
                            palette.border
                        })
                        .cursor_pointer()
                        .text_xs()
                        .text_color(if active {
                            palette.primary
                        } else {
                            palette.text_secondary
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.transfer_form.format = fmt;
                            let p = PathBuf::from(&this.transfer_form.file_path);
                            this.transfer_form.file_path =
                                p.with_extension(fmt.extension()).display().to_string();
                            cx.notify();
                        }))
                        .child(fmt.label())
                }),
            ))
            .child(
                div()
                    .p_3()
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(palette.border)
                    .bg(palette.surface)
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(render_input(
                        "tr-file-path",
                        "Caminho do arquivo",
                        form.file_path.clone(),
                        TransferField::FilePath,
                        cx,
                    ))
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .child(div().w(px(100.0)).child(render_input(
                                "tr-delim",
                                "Delimitador",
                                form.delimiter.clone(),
                                TransferField::Delimiter,
                                cx,
                            )))
                            .child(div().w(px(140.0)).child(render_input(
                                "tr-null",
                                "Representação NULL",
                                form.null_repr.clone(),
                                TransferField::NullRepr,
                                cx,
                            )))
                            .child(div().w(px(120.0)).child(render_input(
                                "tr-batch",
                                "Batch size",
                                form.batch_size.clone(),
                                TransferField::BatchSize,
                                cx,
                            ))),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .id("tr-header-toggle")
                                    .px_2()
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(palette.border)
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(if form.include_header {
                                        palette.success
                                    } else {
                                        palette.text_secondary
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.transfer_form.include_header =
                                            !this.transfer_form.include_header;
                                        cx.notify();
                                    }))
                                    .child(if form.include_header {
                                        "Cabeçalho: SIM"
                                    } else {
                                        "Cabeçalho: NÃO"
                                    }),
                            )
                            .child(
                                div()
                                    .id("tr-execute")
                                    .px_4()
                                    .py_1()
                                    .rounded(px(4.0))
                                    .bg(palette.primary)
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_on_primary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.execute_data_transfer(cx);
                                    }))
                                    .child(if running { "Executando..." } else { "Executar" }),
                            ),
                    ),
            )
            .when_some(last_error, |s, err| {
                s.child(
                    div()
                        .p_3()
                        .rounded(px(5.0))
                        .border_1()
                        .border_color(palette.error)
                        .bg(palette.surface)
                        .text_xs()
                        .text_color(palette.error)
                        .child(err),
                )
            })
            .when_some(last_report, |s, rep| {
                s.child(
                    div()
                        .p_3()
                        .rounded(px(5.0))
                        .border_1()
                        .border_color(palette.success)
                        .bg(palette.surface)
                        .text_xs()
                        .text_color(palette.success)
                        .child(format!(
                            "Concluído ({}) · {} linha(s) · {} lote(s) SQL · {} ms · {}",
                            rep.format.label(),
                            rep.rows_processed,
                            rep.statements_executed,
                            rep.elapsed_ms,
                            rep.file_path
                        )),
                )
            })
            .into_any_element()
    }

    fn render_user_manager_tab(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tab_idx = self.state.active_tab;
        let Some(WorkspaceTab::UserManager {
            connection_id,
            loading,
            snapshot,
            error,
            ..
        }) = self.state.active_tab_ref()
        else {
            return div().flex_1().into_any_element();
        };
        let conn_id = *connection_id;
        let loading = *loading;
        let snapshot = snapshot.clone();
        let error = error.clone();
        let form = self.user_form.clone();

        let default_db = self
            .state
            .connections
            .iter()
            .find(|c| c.id == conn_id)
            .map(|c| c.database.clone())
            .unwrap_or_else(|| "postgres".into());

        let render_input = |id: &'static str,
                            placeholder: &'static str,
                            value: String,
                            field: UserField,
                            cx: &mut Context<Self>| {
            let focused = form.active_field == Some(field);
            div()
                .id(id)
                .h(px(26.0))
                .px_2()
                .rounded(px(4.0))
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
                .text_xs()
                .text_color(if value.is_empty() {
                    palette.text_secondary
                } else {
                    palette.text_primary
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.user_form.active_field = Some(field);
                    this.editor_focused = false;
                    this.filter_focused = false;
                    cx.notify();
                }))
                .child(if value.is_empty() {
                    placeholder.to_string()
                } else if field == UserField::RolePassword {
                    "*".repeat(value.chars().count())
                } else {
                    value
                })
        };

        let body: AnyElement = if loading {
            div()
                .p_4()
                .text_xs()
                .text_color(palette.text_secondary)
                .child("Carregando roles e permissões...")
                .into_any_element()
        } else if let Some(err) = error {
            div()
                .p_4()
                .text_xs()
                .text_color(palette.error)
                .child(err)
                .into_any_element()
        } else if let Some(snap) = snapshot {
            div()
                .flex()
                .flex_col()
                .gap_3()
                .p_3()
                // Formulário Criar Role
                .child(
                    div()
                        .p_3()
                        .rounded(px(6.0))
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
                                .child("Criar Role / Usuário"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().w(px(160.0)).child(render_input(
                                    "um-role-name",
                                    "nome_role",
                                    form.role_name.clone(),
                                    UserField::RoleName,
                                    cx,
                                )))
                                .child(div().w(px(160.0)).child(render_input(
                                    "um-role-pass",
                                    "senha (opcional)",
                                    form.role_password.clone(),
                                    UserField::RolePassword,
                                    cx,
                                )))
                                .child(
                                    div()
                                        .id("um-create-role")
                                        .px_3()
                                        .py_1()
                                        .rounded(px(4.0))
                                        .bg(palette.primary)
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(palette.text_on_primary)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let pw = if this.user_form.role_password.is_empty() {
                                                None
                                            } else {
                                                Some(this.user_form.role_password.as_str())
                                            };
                                            match generate_create_role_sql(
                                                &this.user_form.role_name,
                                                pw,
                                                this.user_form.can_login,
                                                this.user_form.is_superuser,
                                                this.user_form.can_create_db,
                                            ) {
                                                Ok(sql) => {
                                                    this.user_form.role_name.clear();
                                                    this.user_form.role_password.clear();
                                                    this.run_role_sql(tab_idx, conn_id, sql, cx);
                                                }
                                                Err(err) => {
                                                    this.state.push_message(true, err.to_string());
                                                    cx.notify();
                                                }
                                            }
                                        }))
                                        .child("Criar Role"),
                                ),
                        ),
                )
                // Lista de Roles
                .child(
                    div()
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(palette.border)
                        .bg(palette.surface)
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .px_3()
                                .py_2()
                                .border_b_1()
                                .border_color(palette.border)
                                .text_xs()
                                .text_color(palette.primary)
                                .child(format!("Roles ({})", snap.roles.len())),
                        )
                        .children(snap.roles.iter().map(|r| {
                            let r_name = r.name.clone();
                            let db_for_drop = default_db.clone();
                            let mut flags = Vec::new();
                            if r.is_superuser {
                                flags.push("SUPERUSER");
                            }
                            if r.can_login {
                                flags.push("LOGIN");
                            }
                            if r.can_create_db {
                                flags.push("CREATEDB");
                            }
                            if r.can_create_role {
                                flags.push("CREATEROLE");
                            }
                            div()
                                .px_3()
                                .py_1()
                                .border_b_1()
                                .border_color(palette.border)
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(icon(IconName::User, 12.0, palette.primary))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(palette.text_primary)
                                                .child(r.name.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(palette.text_secondary)
                                                .child(flags.join(" · ")),
                                        ),
                                )
                                .child(
                                    div()
                                        .id(SharedString::from(format!("um-drop-{r_name}")))
                                        .px_2()
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .border_1()
                                        .border_color(palette.error)
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(palette.error)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Ok(sql) = generate_drop_role_sql(&r_name) {
                                                this.destructive_confirm =
                                                    Some(DestructiveConfirmState {
                                                        connection_id: conn_id,
                                                        database: db_for_drop.clone(),
                                                        tab_idx,
                                                        title: format!("Excluir role '{r_name}'"),
                                                        statements: vec![
                                                            sql.trim_end_matches(';').to_string(),
                                                        ],
                                                        closes_tab_on_success: false,
                                                    });
                                                cx.notify();
                                            }
                                        }))
                                        .child("Excluir"),
                                )
                        })),
                )
                // Formulário GRANT / REVOKE
                .child(
                    div()
                        .p_3()
                        .rounded(px(6.0))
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
                                .child("Conceder / Revogar Privilégio"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().w(px(110.0)).child(render_input(
                                    "um-g-priv",
                                    "SELECT",
                                    form.grant_privilege.clone(),
                                    UserField::GrantPrivilege,
                                    cx,
                                )))
                                .child(div().w(px(110.0)).child(render_input(
                                    "um-g-schema",
                                    "schema",
                                    form.grant_schema.clone(),
                                    UserField::GrantSchema,
                                    cx,
                                )))
                                .child(div().w(px(130.0)).child(render_input(
                                    "um-g-table",
                                    "tabela",
                                    form.grant_table.clone(),
                                    UserField::GrantTable,
                                    cx,
                                )))
                                .child(div().w(px(130.0)).child(render_input(
                                    "um-g-role",
                                    "role",
                                    form.grant_role.clone(),
                                    UserField::GrantRole,
                                    cx,
                                )))
                                .child(
                                    div()
                                        .id("um-grant-btn")
                                        .px_2()
                                        .py_1()
                                        .rounded(px(4.0))
                                        .bg(palette.success)
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(palette.text_on_primary)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            match generate_grant_sql(
                                                &this.user_form.grant_privilege,
                                                &this.user_form.grant_schema,
                                                &this.user_form.grant_table,
                                                &this.user_form.grant_role,
                                            ) {
                                                Ok(sql) => {
                                                    this.run_role_sql(tab_idx, conn_id, sql, cx);
                                                }
                                                Err(err) => {
                                                    this.state.push_message(true, err.to_string());
                                                    cx.notify();
                                                }
                                            }
                                        }))
                                        .child("GRANT"),
                                )
                                .child(
                                    div()
                                        .id("um-revoke-btn")
                                        .px_2()
                                        .py_1()
                                        .rounded(px(4.0))
                                        .border_1()
                                        .border_color(palette.error)
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(palette.error)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            match generate_revoke_sql(
                                                &this.user_form.grant_privilege,
                                                &this.user_form.grant_schema,
                                                &this.user_form.grant_table,
                                                &this.user_form.grant_role,
                                            ) {
                                                Ok(sql) => {
                                                    this.run_role_sql(tab_idx, conn_id, sql, cx);
                                                }
                                                Err(err) => {
                                                    this.state.push_message(true, err.to_string());
                                                    cx.notify();
                                                }
                                            }
                                        }))
                                        .child("REVOKE"),
                                ),
                        ),
                )
                // Lista de Grants
                .child(
                    div()
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(palette.border)
                        .bg(palette.surface)
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .px_3()
                                .py_2()
                                .border_b_1()
                                .border_color(palette.border)
                                .text_xs()
                                .text_color(palette.primary)
                                .child(format!("Permissões de Tabela ({})", snap.grants.len())),
                        )
                        .children(snap.grants.iter().take(120).map(|g| {
                            div()
                                .px_3()
                                .py_1()
                                .border_b_1()
                                .border_color(palette.border)
                                .flex()
                                .items_center()
                                .gap_3()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.primary)
                                        .child(g.grantee.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.success)
                                        .child(g.privilege.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.text_secondary)
                                        .child(format!("{}.{}", g.schema, g.object_name)),
                                )
                        })),
                )
                .into_any_element()
        } else {
            div()
                .p_4()
                .text_xs()
                .text_color(palette.text_secondary)
                .child("Sem dados de roles carregados.")
                .into_any_element()
        };

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(palette.background)
            .flex()
            .flex_col()
            .child(
                div()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(palette.border)
                    .bg(palette.surface)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(icon(IconName::ShieldCheck, 14.0, palette.primary))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child("Usuários, Roles e Permissões"),
                            ),
                    )
                    .child(
                        div()
                            .id("um-refresh")
                            .px_2()
                            .py(px(3.0))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(palette.border)
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_1()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.refresh_user_manager_tab(tab_idx, conn_id, cx);
                            }))
                            .child(icon(IconName::Refresh, 12.0, palette.primary))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child("Atualizar"),
                            ),
                    ),
            )
            .child(
                div()
                    .id("um-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
            .into_any_element()
    }
}

// ---------------------------------------------------------------------------
// Fase 7 — Preferências por Categoria e Atalhos Configuráveis
// ---------------------------------------------------------------------------

impl RootView {
    /// Trata entrada de teclado quando um campo textual/atalho de Preferências está focado.
    fn handle_preferences_key(
        &mut self,
        key: &str,
        mods: &gpui::Modifiers,
        key_char: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if key == "escape" {
            self.prefs_ui.editing_field = None;
            self.prefs_ui.edit_buffer.clear();
            self.input_select_all = false;
            cx.notify();
            return;
        }
        if key == "enter" {
            self.input_select_all = false;
            self.apply_preferences_edit(cx);
            return;
        }
        let mut sel_all = self.input_select_all;
        let changed = Self::apply_single_line_input_key(
            &mut self.prefs_ui.edit_buffer,
            &mut sel_all,
            key,
            mods,
            key_char,
            false,
            cx,
        );
        self.input_select_all = sel_all;
        if changed {
            cx.notify();
        }
    }

    fn apply_preferences_edit(&mut self, cx: &mut Context<Self>) {
        let Some(field) = self.prefs_ui.editing_field.take() else {
            return;
        };
        let value = std::mem::take(&mut self.prefs_ui.edit_buffer);
        let trimmed = value.trim().to_string();

        match field {
            PreferencesField::NullDisplay => {
                if !trimmed.is_empty() {
                    self.state.settings.data_formats.null_display = trimmed;
                }
            }
            PreferencesField::CsvDelimiter => {
                if !value.is_empty() {
                    self.state.settings.data_formats.csv_delimiter = value
                        .chars()
                        .next()
                        .map(|c| c.to_string())
                        .unwrap_or_else(|| ",".into());
                }
            }
            PreferencesField::Shortcut(action_id) => {
                if !trimmed.is_empty() {
                    self.state
                        .settings
                        .keybindings
                        .bindings
                        .insert(action_id, trimmed);
                }
            }
        }
        self.persist_settings();
        cx.notify();
    }

    fn apply_keybindings_now(&mut self, cx: &mut Context<Self>) {
        let bindings = self.state.settings.keybindings.clone();
        let kb_warnings = register_keybindings(cx, &bindings);
        if kb_warnings.is_empty() {
            self.state
                .push_message(false, "Atalhos de teclado aplicados em tempo real.");
            self.state.push_log(
                LogLevel::Info,
                "keybindings",
                "Atalhos atualizados com sucesso.",
            );
        } else {
            for w in kb_warnings {
                self.state
                    .push_log(LogLevel::Warning, "keybindings", w.clone());
                self.state.push_message(true, w);
            }
            self.state.select_bottom_tab(BottomPanelTab::Messages);
        }
        self.persist_settings();
        cx.notify();
    }

    fn render_pref_toggle(
        &self,
        id: &'static str,
        label: &'static str,
        desc: &'static str,
        value: bool,
        palette: &ThemePalette,
        on_toggle: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .px_3()
            .py_2()
            .rounded(px(6.0))
            .border_1()
            .border_color(palette.border)
            .bg(palette.surface)
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_xs()
                            .text_color(palette.text_primary)
                            .child(label),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(palette.text_secondary)
                            .child(desc),
                    ),
            )
            .child(
                div()
                    .id(id)
                    .px_3()
                    .py_1()
                    .rounded(px(4.0))
                    .cursor_pointer()
                    .border_1()
                    .border_color(if value {
                        palette.success
                    } else {
                        palette.border
                    })
                    .bg(if value {
                        gpui::Hsla::from(palette.surface_elevated)
                    } else {
                        gpui::Hsla::from(palette.background)
                    })
                    .text_xs()
                    .text_color(if value {
                        palette.success
                    } else {
                        palette.text_secondary
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        on_toggle(this, cx);
                        this.persist_settings();
                        cx.notify();
                    }))
                    .child(if value { "SIM" } else { "NÃO" }),
            )
            .into_any_element()
    }

    fn render_pref_stepper(
        &self,
        id_prefix: &'static str,
        label: &'static str,
        value_text: String,
        palette: &ThemePalette,
        on_dec: impl Fn(&mut Self) + 'static,
        on_inc: impl Fn(&mut Self) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .px_3()
            .py_2()
            .rounded(px(6.0))
            .border_1()
            .border_color(palette.border)
            .bg(palette.surface)
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_xs()
                    .text_color(palette.text_primary)
                    .child(label),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id(SharedString::from(format!("{id_prefix}-dec")))
                            .px_2()
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(palette.border)
                            .cursor_pointer()
                            .text_xs()
                            .text_color(palette.text_primary)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                on_dec(this);
                                this.state.settings = this.state.settings.clone().sanitized();
                                this.persist_settings();
                                cx.notify();
                            }))
                            .child("-"),
                    )
                    .child(
                        div()
                            .w(px(64.0))
                            .text_xs()
                            .text_color(palette.primary)
                            .child(value_text),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("{id_prefix}-inc")))
                            .px_2()
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(palette.border)
                            .cursor_pointer()
                            .text_xs()
                            .text_color(palette.text_primary)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                on_inc(this);
                                this.state.settings = this.state.settings.clone().sanitized();
                                this.persist_settings();
                                cx.notify();
                            }))
                            .child("+"),
                    ),
            )
            .into_any_element()
    }

    fn render_preferences_tab(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active_cat = self.prefs_ui.active_category;
        let settings = self.state.settings.clone();
        let editing_field = self.prefs_ui.editing_field.clone();
        let edit_buffer = self.prefs_ui.edit_buffer.clone();

        let body: AnyElement = match active_cat {
            PreferencesCategory::General => div()
                .flex()
                .flex_col()
                .gap_2()
                .child(self.render_pref_toggle(
                    "pref-restore-session",
                    "Restaurar sessão ao iniciar",
                    "Reabre automaticamente as abas SQL da última execução.",
                    settings.general.restore_session_on_startup,
                    palette,
                    |this, _| {
                        this.state.settings.general.restore_session_on_startup =
                            !this.state.settings.general.restore_session_on_startup;
                    },
                    cx,
                ))
                .child(self.render_pref_toggle(
                    "pref-autosave-session",
                    "Salvar sessão automaticamente",
                    "Grava session.json ao abrir, fechar, salvar scripts ou sair.",
                    settings.general.auto_save_session,
                    palette,
                    |this, _| {
                        this.state.settings.general.auto_save_session =
                            !this.state.settings.general.auto_save_session;
                    },
                    cx,
                ))
                .child(self.render_pref_toggle(
                    "pref-confirm-ddl",
                    "Confirmar operações DDL destrutivas",
                    "Exige modal de confirmação antes de DROP ou alterações críticas.",
                    settings.general.confirm_destructive_ddl,
                    palette,
                    |this, _| {
                        this.state.settings.general.confirm_destructive_ddl =
                            !this.state.settings.general.confirm_destructive_ddl;
                    },
                    cx,
                ))
                .child(
                    div()
                        .pt_2()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .id("pref-clear-session")
                                .px_3()
                                .py_1()
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(palette.error)
                                .cursor_pointer()
                                .text_xs()
                                .text_color(palette.error)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    match this.session_store.clear() {
                                        Ok(()) => {
                                            this.state.push_message(
                                                false,
                                                "Sessão salva (session.json) removida.",
                                            );
                                        }
                                        Err(err) => {
                                            this.state.push_message(true, err.to_string());
                                        }
                                    }
                                    cx.notify();
                                }))
                                .child("Limpar Sessão Salva"),
                        ),
                )
                .into_any_element(),
            PreferencesCategory::Appearance => div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .px_3()
                        .py_2()
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(palette.border)
                        .bg(palette.surface)
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_xs()
                                .text_color(palette.text_primary)
                                .child("Tema Visual (identidade Rust Orange #F97316)"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .children([ThemeMode::Dark, ThemeMode::Light].into_iter().map(
                                    |mode| {
                                        let active = settings.theme == mode;
                                        div()
                                            .id(SharedString::from(format!(
                                                "pref-theme-{}",
                                                mode.label()
                                            )))
                                            .px_3()
                                            .py_1()
                                            .rounded(px(4.0))
                                            .border_1()
                                            .border_color(if active {
                                                palette.primary
                                            } else {
                                                palette.border
                                            })
                                            .bg(if active {
                                                palette.primary_tint(0.22)
                                            } else {
                                                gpui::Hsla::from(palette.background)
                                            })
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(if active {
                                                palette.primary
                                            } else {
                                                palette.text_secondary
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.state.settings.theme = mode;
                                                this.persist_settings();
                                                cx.notify();
                                            }))
                                            .child(mode.label())
                                    },
                                )),
                        ),
                )
                .child(self.render_pref_toggle(
                    "pref-sidebar-vis",
                    "Database Navigator visível",
                    "Exibe ou oculta o painel lateral esquerdo.",
                    settings.layout.sidebar_visible,
                    palette,
                    |this, _| this.state.toggle_sidebar(),
                    cx,
                ))
                .child(self.render_pref_toggle(
                    "pref-bottom-vis",
                    "Painel Inferior visível",
                    "Exibe ou oculta Resultados, Logs, Mensagens e Histórico.",
                    settings.layout.bottom_panel_visible,
                    palette,
                    |this, _| this.state.toggle_bottom_panel(),
                    cx,
                ))
                .into_any_element(),
            PreferencesCategory::SqlEditor => div()
                .flex()
                .flex_col()
                .gap_2()
                .child(self.render_pref_stepper(
                    "pref-font",
                    "Tamanho da fonte (10–28)",
                    format!("{} px", settings.editor.font_size),
                    palette,
                    |this| {
                        this.state.settings.editor.font_size =
                            this.state.settings.editor.font_size.saturating_sub(1);
                    },
                    |this| {
                        this.state.settings.editor.font_size =
                            this.state.settings.editor.font_size.saturating_add(1);
                    },
                    cx,
                ))
                .child(self.render_pref_stepper(
                    "pref-tab",
                    "Tamanho da tabulação (1–8 espaços)",
                    format!("{} esp.", settings.editor.tab_size),
                    palette,
                    |this| {
                        this.state.settings.editor.tab_size =
                            this.state.settings.editor.tab_size.saturating_sub(1).max(1);
                    },
                    |this| {
                        this.state.settings.editor.tab_size =
                            this.state.settings.editor.tab_size.saturating_add(1).min(8);
                    },
                    cx,
                ))
                .child(self.render_pref_toggle(
                    "pref-line-nums",
                    "Exibir numeração de linhas",
                    "Mostra a coluna lateral com o número de cada linha no SQL Editor.",
                    settings.editor.show_line_numbers,
                    palette,
                    |this, _| {
                        this.state.settings.editor.show_line_numbers =
                            !this.state.settings.editor.show_line_numbers;
                    },
                    cx,
                ))
                .child(self.render_pref_toggle(
                    "pref-word-wrap",
                    "Quebra de linha automática",
                    "Preferência persistida para wrapping no editor SQL.",
                    settings.editor.word_wrap,
                    palette,
                    |this, _| {
                        this.state.settings.editor.word_wrap =
                            !this.state.settings.editor.word_wrap;
                    },
                    cx,
                ))
                .into_any_element(),
            PreferencesCategory::Database => div()
                .flex()
                .flex_col()
                .gap_2()
                .child(self.render_pref_stepper(
                    "pref-page-size",
                    "Tamanho de página padrão do Data Grid (25–1000)",
                    format!("{}", settings.database.default_page_size),
                    palette,
                    |this| {
                        this.state.settings.database.default_page_size = this
                            .state
                            .settings
                            .database
                            .default_page_size
                            .saturating_sub(25);
                    },
                    |this| {
                        this.state.settings.database.default_page_size = this
                            .state
                            .settings
                            .database
                            .default_page_size
                            .saturating_add(25);
                    },
                    cx,
                ))
                .child(self.render_pref_stepper(
                    "pref-max-rows",
                    "Limite máximo de linhas no SQL Editor (50–10000)",
                    format!("{}", settings.database.max_result_rows),
                    palette,
                    |this| {
                        this.state.settings.database.max_result_rows = this
                            .state
                            .settings
                            .database
                            .max_result_rows
                            .saturating_sub(100);
                    },
                    |this| {
                        this.state.settings.database.max_result_rows = this
                            .state
                            .settings
                            .database
                            .max_result_rows
                            .saturating_add(100);
                    },
                    cx,
                ))
                .child(self.render_pref_stepper(
                    "pref-timeout",
                    "Timeout padrão de consulta (5–600 s)",
                    format!("{} s", settings.database.default_query_timeout_secs),
                    palette,
                    |this| {
                        this.state.settings.database.default_query_timeout_secs = this
                            .state
                            .settings
                            .database
                            .default_query_timeout_secs
                            .saturating_sub(5);
                    },
                    |this| {
                        this.state.settings.database.default_query_timeout_secs = this
                            .state
                            .settings
                            .database
                            .default_query_timeout_secs
                            .saturating_add(5);
                    },
                    cx,
                ))
                .into_any_element(),
            PreferencesCategory::DataFormats => {
                let null_editing = editing_field == Some(PreferencesField::NullDisplay);
                let delim_editing = editing_field == Some(PreferencesField::CsvDelimiter);
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .px_3()
                            .py_2()
                            .rounded(px(6.0))
                            .border_1()
                            .border_color(palette.border)
                            .bg(palette.surface)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child("Representação textual de NULL (Enter salva)"),
                            )
                            .child(
                                div()
                                    .id("pref-null-display")
                                    .w(px(120.0))
                                    .h(px(26.0))
                                    .px_2()
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(if null_editing {
                                        palette.primary
                                    } else {
                                        palette.border
                                    })
                                    .bg(palette.background)
                                    .cursor_text()
                                    .flex()
                                    .items_center()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.prefs_ui.editing_field =
                                            Some(PreferencesField::NullDisplay);
                                        this.prefs_ui.edit_buffer = this
                                            .state
                                            .settings
                                            .data_formats
                                            .null_display
                                            .clone();
                                        cx.notify();
                                    }))
                                    .child(if null_editing {
                                        edit_buffer.clone()
                                    } else {
                                        settings.data_formats.null_display.clone()
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .px_3()
                            .py_2()
                            .rounded(px(6.0))
                            .border_1()
                            .border_color(palette.border)
                            .bg(palette.surface)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child("Delimitador CSV padrão (Enter salva)"),
                            )
                            .child(
                                div()
                                    .id("pref-csv-delim")
                                    .w(px(80.0))
                                    .h(px(26.0))
                                    .px_2()
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(if delim_editing {
                                        palette.primary
                                    } else {
                                        palette.border
                                    })
                                    .bg(palette.background)
                                    .cursor_text()
                                    .flex()
                                    .items_center()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.prefs_ui.editing_field =
                                            Some(PreferencesField::CsvDelimiter);
                                        this.prefs_ui.edit_buffer = this
                                            .state
                                            .settings
                                            .data_formats
                                            .csv_delimiter
                                            .clone();
                                        cx.notify();
                                    }))
                                    .child(if delim_editing {
                                        edit_buffer.clone()
                                    } else {
                                        settings.data_formats.csv_delimiter.clone()
                                    }),
                            ),
                    )
                    .child(self.render_pref_toggle(
                        "pref-export-header",
                        "Incluir cabeçalho por padrão em exportações",
                        "Define o estado inicial do Data Transfer.",
                        settings.data_formats.export_include_header,
                        palette,
                        |this, _| {
                            this.state.settings.data_formats.export_include_header =
                                !this.state.settings.data_formats.export_include_header;
                        },
                        cx,
                    ))
                    .child(self.render_pref_stepper(
                        "pref-batch-size",
                        "Batch size padrão para importação (1–5000)",
                        format!("{}", settings.data_formats.import_batch_size),
                        palette,
                        |this| {
                            this.state.settings.data_formats.import_batch_size = this
                                .state
                                .settings
                                .data_formats
                                .import_batch_size
                                .saturating_sub(25)
                                .max(1);
                        },
                        |this| {
                            this.state.settings.data_formats.import_batch_size = this
                                .state
                                .settings
                                .data_formats
                                .import_batch_size
                                .saturating_add(25);
                        },
                        cx,
                    ))
                    .into_any_element()
            }
            PreferencesCategory::Security => div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .px_3()
                        .py_2()
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(palette.border)
                        .bg(palette.surface)
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_xs()
                                .text_color(palette.text_primary)
                                .child("Modo SSL/TLS padrão"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .children(
                                    [
                                        SslMode::Disable,
                                        SslMode::Prefer,
                                        SslMode::Require,
                                        SslMode::VerifyCa,
                                        SslMode::VerifyFull,
                                    ]
                                    .into_iter()
                                    .map(|mode| {
                                        let active = settings.security.default_ssl_mode == mode;
                                        div()
                                            .id(SharedString::from(format!(
                                                "pref-ssl-{mode:?}"
                                            )))
                                            .px_2()
                                            .py(px(3.0))
                                            .rounded(px(4.0))
                                            .border_1()
                                            .border_color(if active {
                                                palette.primary
                                            } else {
                                                palette.border
                                            })
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(if active {
                                                palette.primary
                                            } else {
                                                palette.text_secondary
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.state.settings.security.default_ssl_mode =
                                                    mode;
                                                this.persist_settings();
                                                cx.notify();
                                            }))
                                            .child(format!("{mode:?}"))
                                    }),
                                ),
                        ),
                )
                .child(self.render_pref_toggle(
                    "pref-mask-logs",
                    "Mascarar senhas em logs e diagnósticos",
                    "Evita exposição acidental de credenciais no painel de Logs.",
                    settings.security.mask_passwords_in_logs,
                    palette,
                    |this, _| {
                        this.state.settings.security.mask_passwords_in_logs =
                            !this.state.settings.security.mask_passwords_in_logs;
                    },
                    cx,
                ))
                .into_any_element(),
            PreferencesCategory::Keybindings => div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_xs()
                                .text_color(palette.text_secondary)
                                .child("Clique em um atalho, digite (ex.: ctrl-shift-k) e pressione Enter. Depois clique em Aplicar."),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .id("pref-kb-reset")
                                        .px_2()
                                        .py(px(3.0))
                                        .rounded(px(4.0))
                                        .border_1()
                                        .border_color(palette.border)
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(palette.text_secondary)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.state.settings.keybindings.reset_defaults();
                                            this.apply_keybindings_now(cx);
                                        }))
                                        .child("Restaurar Padrões"),
                                )
                                .child(
                                    div()
                                        .id("pref-kb-apply")
                                        .px_3()
                                        .py(px(3.0))
                                        .rounded(px(4.0))
                                        .bg(palette.primary)
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(palette.text_on_primary)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.apply_keybindings_now(cx);
                                        }))
                                        .child("Aplicar Atalhos"),
                                ),
                        ),
                )
                .children(KEYBINDING_DEFS.iter().map(|(id, label, _)| {
                    let action_id = (*id).to_string();
                    let action_id_click = action_id.clone();
                    let is_editing = matches!(
                        &editing_field,
                        Some(PreferencesField::Shortcut(cur)) if cur == &action_id
                    );
                    let display_val = if is_editing {
                        edit_buffer.clone()
                    } else {
                        settings.keybindings.get_or_default(id)
                    };
                    div()
                        .px_3()
                        .py_1()
                        .rounded(px(5.0))
                        .border_1()
                        .border_color(palette.border)
                        .bg(palette.surface)
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_xs()
                                .text_color(palette.text_primary)
                                .child(*label),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("pref-kb-{id}")))
                                .w(px(160.0))
                                .h(px(24.0))
                                .px_2()
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(if is_editing {
                                    palette.primary
                                } else {
                                    palette.border
                                })
                                .bg(palette.background)
                                .cursor_text()
                                .flex()
                                .items_center()
                                .text_xs()
                                .text_color(if is_editing {
                                    palette.primary
                                } else {
                                    palette.text_secondary
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.prefs_ui.editing_field =
                                        Some(PreferencesField::Shortcut(action_id_click.clone()));
                                    this.prefs_ui.edit_buffer = this
                                        .state
                                        .settings
                                        .keybindings
                                        .get_or_default(&action_id_click);
                                    cx.notify();
                                }))
                                .child(display_val),
                        )
                }))
                .into_any_element(),
        };

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .overflow_hidden()
            .bg(palette.background)
            // Sidebar de categorias
            .child(
                div()
                    .w(px(210.0))
                    .flex_shrink_0()
                    .bg(palette.surface)
                    .border_r_1()
                    .border_color(palette.border)
                    .p_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .px_2()
                            .py_1()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(icon(IconName::Settings, 14.0, palette.primary))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.primary)
                                    .child("Preferências"),
                            ),
                    )
                    .children(PreferencesCategory::ALL.iter().copied().map(|cat| {
                        let active = active_cat == cat;
                        div()
                            .id(SharedString::from(format!("pref-cat-{}", cat.label())))
                            .px_2()
                            .py(px(6.0))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .bg(if active {
                                palette.primary_tint(0.22)
                            } else {
                                gpui::Hsla::from(palette.surface)
                            })
                            .text_xs()
                            .text_color(if active {
                                palette.primary
                            } else {
                                palette.text_secondary
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.prefs_ui.active_category = cat;
                                this.prefs_ui.editing_field = None;
                                cx.notify();
                            }))
                            .child(cat.label())
                    })),
            )
            // Painel de opções da categoria ativa
            .child(
                div()
                    .id("pref-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .text_color(palette.text_primary)
                            .child(active_cat.label()),
                    )
                    .child(body),
            )
            .into_any_element()
    }
}
