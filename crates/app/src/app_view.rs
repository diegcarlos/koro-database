use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    AnyElement, ClipboardItem, Context, FocusHandle, KeyDownEvent, MouseButton, MouseMoveEvent,
    MouseUpEvent, ScrollHandle, SharedString, UniformListScrollHandle, Window, div, point,
    prelude::*, px,
};
use rust_dbeaver_core::{
    AppState, BottomPanelTab, LogLevel, SecretStore, TransferMode, WorkspaceTab,
};
use rust_dbeaver_sql::{CatalogHints, CompletionItem};
use rust_dbeaver_storage::{
    ConnectionsStore, HistoryStore, JsonConnectionsStore, JsonHistoryStore, JsonSessionStore,
    JsonSettingsStore, SessionStore, SettingsStore,
};
use uuid::Uuid;

use crate::actions::{
    ClearLogs, CloseActiveTab, CloseOverlay, FormatSql, NewSqlTab, OpenPreferences, Quit,
    RunCurrentStatement, RunFullScript, SaveSqlScript, ToggleBottomPanel, ToggleCommandPalette,
    ToggleComment, ToggleSidebar, ToggleTheme, TriggerAutocomplete,
};
use crate::advanced_tools::{ErdDragState, MonitoringSubTab, TransferFormState, UserFormState};
use crate::assets::IconName;
use crate::bridge::AsyncBridge;
use crate::connection_dialog::ConnectionDialogState;
use crate::data_grid::InlineEditState;
use crate::preferences_ui::PreferencesUiState;
use crate::sql_editor::EditorHistoryMap;
use crate::structure_editor::{DestructiveConfirmState, StructureFormState};
use crate::theme::ThemePalette;
use crate::updater::{InstallOutcome, ReleaseInfo};

pub(crate) const GRID_ROW_NUM_WIDTH: f32 = 46.0;
pub(crate) const GRID_COL_WIDTH: f32 = 160.0;
pub(crate) const RESULTS_ROW_NUM_WIDTH: f32 = 38.0;
pub(crate) const RESULTS_COL_WIDTH: f32 = 150.0;

/// Tooltip reutilizável com título e descrição para ações e ícones da interface.
/// Menus disponíveis na barra superior.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MenuKind {
    Arquivo,
    Exibir,
    BancoDeDados,
    Ferramentas,
    Ajuda,
}

impl MenuKind {
    pub(crate) const ALL: &'static [MenuKind] = &[
        Self::Arquivo,
        Self::Exibir,
        Self::BancoDeDados,
        Self::Ferramentas,
        Self::Ajuda,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Arquivo => "Arquivo",
            Self::Exibir => "Exibir",
            Self::BancoDeDados => "Banco de Dados",
            Self::Ferramentas => "Ferramentas",
            Self::Ajuda => "Ajuda",
        }
    }

    pub(crate) fn offset_x(self) -> f32 {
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
pub(crate) enum ResizeTarget {
    Sidebar,
    BottomPanel,
}

/// Estado transitório de redimensionamento de um painel.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ResizeState {
    pub(crate) target: ResizeTarget,
    pub(crate) start_pos: f32,
    pub(crate) start_size: f32,
}

/// Barra de rolagem visual atualmente sendo arrastada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScrollbarTarget {
    GridX,
    GridY,
    ResultsX,
}

/// Estado transitório de arraste de uma barra de rolagem visual.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ScrollbarDragState {
    pub(crate) target: ScrollbarTarget,
    pub(crate) start_mouse: f32,
    pub(crate) start_scroll: f32,
    pub(crate) max_scroll: f32,
    pub(crate) track_travel: f32,
}

/// Estado do fluxo de verificação e instalação de  GitHub.
#[derive(Debug, Clone)]
pub(crate) enum UpdateModalState {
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
pub(crate) enum PaletteCommand {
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

pub(crate) struct MenuEntry {
    pub(crate) label: &'static str,
    pub(crate) shortcut: &'static str,
    pub(crate) icon_name: IconName,
    pub(crate) kind: MenuEntryAction,
}

pub(crate) enum MenuEntryAction {
    Command(PaletteCommand),
}

/// View raiz do aplicativo desktop em GPUI.
///
/// Apresenta o estado mantido em `AppState` e delega toda operação de rede,
/// autenticação, introspecção e execução SQL ao `AsyncBridge` (runtime Tokio).
pub struct RootView {
    pub(crate) state: AppState,
    pub(crate) settings_store: JsonSettingsStore,
    pub(crate) connections_store: JsonConnectionsStore,
    pub(crate) history_store: JsonHistoryStore,
    pub(crate) session_store: JsonSessionStore,
    pub(crate) scripts_dir: PathBuf,
    pub(crate) exports_dir: PathBuf,
    pub(crate) secret_store: Arc<dyn SecretStore>,
    pub(crate) bridge: Arc<AsyncBridge>,
    pub(crate) focus_handle: FocusHandle,
    pub(crate) open_menu: Option<MenuKind>,
    pub(crate) command_palette_open: bool,
    pub(crate) connection_dialog: Option<ConnectionDialogState>,
    pub(crate) filter_focused: bool,
    pub(crate) editor_focused: bool,
    pub(crate) editor_selection_anchor: Option<(usize, usize)>,
    pub(crate) editor_dragging: bool,
    pub(crate) editor_history: EditorHistoryMap,
    pub(crate) input_select_all: bool,
    pub(crate) grid_filter_focused: bool,
    pub(crate) grid_page_size_focused: bool,
    pub(crate) grid_page_size_input: String,
    pub(crate) grid_scroll_handle: UniformListScrollHandle,
    pub(crate) grid_x_scroll_handle: ScrollHandle,
    pub(crate) results_x_scroll_handle: ScrollHandle,
    pub(crate) cell_edit: Option<InlineEditState>,
    pub(crate) structure_form: StructureFormState,
    pub(crate) destructive_confirm: Option<DestructiveConfirmState>,
    pub(crate) autocomplete_items: Vec<CompletionItem>,
    pub(crate) autocomplete_selected: usize,
    pub(crate) catalog_cache: HashMap<Uuid, CatalogHints>,
    pub(crate) resize: Option<ResizeState>,
    pub(crate) scrollbar_drag: Option<ScrollbarDragState>,
    pub(crate) monitoring_subtab: MonitoringSubTab,
    pub(crate) transfer_form: TransferFormState,
    pub(crate) user_form: UserFormState,
    pub(crate) erd_drag: Option<ErdDragState>,
    pub(crate) conn_drag_source: Option<Uuid>,
    pub(crate) conn_drag_over: Option<Uuid>,
    pub(crate) prefs_ui: PreferencesUiState,
    pub(crate) update_modal_open: bool,
    pub(crate) update_state: UpdateModalState,
    pub(crate) available_update: Option<ReleaseInfo>,
    pub(crate) persistence_status: SharedString,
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

    pub(crate) fn persist_settings(&mut self) {
        match self.settings_store.save(&self.state.settings) {
            Ok(()) => self.persistence_status = SharedString::from("Configurações salvas"),
            Err(err) => {
                self.state
                    .push_log(LogLevel::Error, "storage", err.to_string());
                self.persistence_status = SharedString::from("Erro ao salvar configurações");
            }
        }
    }

    pub(crate) fn persist_session(&mut self) {
        if !self.state.settings.general.auto_save_session {
            return;
        }
        let snapshot = self.state.capture_session_snapshot();
        if let Err(err) = self.session_store.save(&snapshot) {
            self.state
                .push_log(LogLevel::Error, "session", err.to_string());
        }
    }

    pub(crate) fn persist_connections(&mut self) {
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

    pub(crate) fn persist_history(&mut self) {
        if let Err(err) = self.history_store.save(&self.state.query_history_config()) {
            self.state
                .push_log(LogLevel::Error, "storage", err.to_string());
        }
    }

    /// Verifica atualizações disponíveis no GitHub Releases de forma assíncrona.

    pub(crate) fn handle_key_down(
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

    pub(crate) fn apply_single_line_input_key(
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
                        let clean: String = raw.replace("\r\n", " ").replace(['\n', '\r'], " ");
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

    pub(crate) fn execute_command(&mut self, command: PaletteCommand, cx: &mut Context<Self>) {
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

    pub(crate) fn handle_mouse_move(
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

    pub(crate) fn finish_resize(&mut self, cx: &mut Context<Self>) {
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

    pub(crate) fn render_active_tab_content(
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
