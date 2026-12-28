use std::collections::{BTreeMap, BTreeSet};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::connection::{
    ConnectionFolder, ConnectionHistoryEntry, ConnectionProfile, ConnectionsConfig,
};
use crate::ddl::TableStructure;
use crate::driver::DriverDescriptor;
use crate::grid::{PendingChanges, SortSpec};
use crate::metadata::MetadataNode;
use crate::query::{QueryHistoryConfig, QueryHistoryEntry, QueryMessage, QueryResultSet};
use crate::session::{SavedTab, SessionSnapshot};
use crate::settings::{
    AppSettings, BOTTOM_PANEL_HEIGHT_MAX, BOTTOM_PANEL_HEIGHT_MIN, SIDEBAR_WIDTH_MAX,
    SIDEBAR_WIDTH_MIN,
};
use crate::tools::{
    ErdDiagram, ExecutionPlan, MonitoringSnapshot, RolesSnapshot, TransferReport,
};

const MAX_CONNECTION_HISTORY: usize = 50;
pub const MAX_QUERY_HISTORY: usize = 500;

/// Aba aberta na área central do workspace.
#[derive(Debug, Clone, PartialEq)]
pub enum WorkspaceTab {
    /// Tela inicial de status, conexões, drivers registrados e atalhos.
    Welcome,
    /// Aba de editor SQL com conteúdo editável, vínculo opcional a conexão e último resultado.
    SqlEditor {
        id: Uuid,
        title: String,
        content: String,
        dirty: bool,
        file_path: Option<String>,
        connection_id: Option<Uuid>,
        cursor_line: usize,
        cursor_col: usize,
        running: bool,
        last_result: Option<QueryResultSet>,
        last_error: Option<String>,
    },
    /// Aba de visualização e edição paginada/virtualizada de uma tabela ou view.
    TableData {
        id: Uuid,
        title: String,
        connection_id: Uuid,
        database: String,
        schema: String,
        table: String,
        page: usize,
        page_size: usize,
        sort: Option<SortSpec>,
        filter_where: String,
        primary_key_columns: Vec<String>,
        result: Option<QueryResultSet>,
        has_more: bool,
        loading: bool,
        pending: PendingChanges,
        selected_cell: Option<(usize, usize)>,
        hidden_columns: BTreeSet<usize>,
    },
    /// Aba do Database Structure Editor para criação/alteração de tabelas e DDL.
    TableStructure {
        id: Uuid,
        title: String,
        connection_id: Uuid,
        database: String,
        schema: String,
        table: String,
        original: Option<TableStructure>,
        draft: TableStructure,
        loading: bool,
    },
    /// Aba de plano de execução (`EXPLAIN` / `EXPLAIN ANALYZE`).
    ExecutionPlan {
        id: Uuid,
        title: String,
        connection_id: Uuid,
        sql: String,
        analyze: bool,
        loading: bool,
        show_raw_json: bool,
        plan: Option<ExecutionPlan>,
        error: Option<String>,
    },
    /// Aba de monitoramento de sessões, locks e estatísticas.
    Monitoring {
        id: Uuid,
        title: String,
        connection_id: Uuid,
        loading: bool,
        snapshot: Option<MonitoringSnapshot>,
        error: Option<String>,
    },
    /// Aba de diagrama entidade-relacionamento (ERD) interativo.
    ErDiagram {
        id: Uuid,
        title: String,
        connection_id: Uuid,
        database: String,
        schema: String,
        loading: bool,
        diagram: Option<ErdDiagram>,
        error: Option<String>,
    },
    /// Aba de importação e exportação de dados (Data Transfer).
    DataTransfer {
        id: Uuid,
        title: String,
        connection_id: Option<Uuid>,
        database: String,
        schema: String,
        table: String,
        source_result: Option<QueryResultSet>,
        running: bool,
        last_report: Option<TransferReport>,
        last_error: Option<String>,
    },
    /// Aba de gerenciamento de usuários, roles e permissões.
    UserManager {
        id: Uuid,
        title: String,
        connection_id: Uuid,
        loading: bool,
        snapshot: Option<RolesSnapshot>,
        error: Option<String>,
    },
    /// Aba de Preferências e Atalhos configuráveis da aplicação.
    Preferences,
}

impl WorkspaceTab {
    /// Título exibido na barra de abas.
    pub fn title(&self) -> &str {
        match self {
            Self::Welcome => "Boas-vindas",
            Self::SqlEditor { title, .. } => title.as_str(),
            Self::TableData { title, .. } => title.as_str(),
            Self::TableStructure { title, .. } => title.as_str(),
            Self::ExecutionPlan { title, .. } => title.as_str(),
            Self::Monitoring { title, .. } => title.as_str(),
            Self::ErDiagram { title, .. } => title.as_str(),
            Self::DataTransfer { title, .. } => title.as_str(),
            Self::UserManager { title, .. } => title.as_str(),
            Self::Preferences => "Preferências",
        }
    }
}

/// Abas disponíveis no painel inferior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BottomPanelTab {
    Results,
    #[default]
    Logs,
    Messages,
    History,
}

impl BottomPanelTab {
    /// Rótulo exibido na interface.
    pub fn label(self) -> &'static str {
        match self {
            Self::Results => "Resultados",
            Self::Logs => "Logs",
            Self::Messages => "Mensagens",
            Self::History => "Histórico",
        }
    }
}

/// Nível de severidade de um registro no painel de Logs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Warning,
    Error,
}

impl LogLevel {
    /// Rótulo textual curto exibido ao lado da mensagem.
    pub fn label(self) -> &'static str {
        match self {
            Self::Info => "INFO",
            Self::Warning => "AVISO",
            Self::Error => "ERRO",
        }
    }
}

/// Entrada real de log registrada durante a sessão.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    pub sequence: u64,
    pub level: LogLevel,
    pub source: String,
    pub message: String,
}

/// Estado puro da aplicação independente de qualquer toolkit gráfico.
pub struct AppState {
    pub settings: AppSettings,
    pub drivers: Vec<DriverDescriptor>,
    pub connections: Vec<ConnectionProfile>,
    pub folders: Vec<ConnectionFolder>,
    pub connection_history: Vec<ConnectionHistoryEntry>,
    pub query_history: Vec<QueryHistoryEntry>,
    pub messages: Vec<QueryMessage>,
    pub connected_ids: BTreeSet<Uuid>,
    pub connecting_ids: BTreeSet<Uuid>,
    pub server_versions: BTreeMap<Uuid, String>,
    pub navigator_trees: BTreeMap<Uuid, Vec<MetadataNode>>,
    pub navigator_filter: String,
    pub navigator_favorites_only: bool,
    pub selected_connection_id: Option<Uuid>,
    pub tabs: Vec<WorkspaceTab>,
    pub active_tab: usize,
    pub logs: Vec<LogEntry>,
    next_sql_number: usize,
    next_log_sequence: u64,
    next_message_sequence: u64,
}

impl AppState {
    /// Inicializa o estado com configurações, conexões, histórico e drivers registrados.
    pub fn new(
        settings: AppSettings,
        drivers: Vec<DriverDescriptor>,
        connections_config: ConnectionsConfig,
        query_history_config: QueryHistoryConfig,
    ) -> Self {
        let mut state = Self {
            settings: settings.sanitized(),
            drivers,
            connections: connections_config.profiles,
            folders: connections_config.folders,
            connection_history: connections_config.history,
            query_history: query_history_config.entries,
            messages: Vec::new(),
            connected_ids: BTreeSet::new(),
            connecting_ids: BTreeSet::new(),
            server_versions: BTreeMap::new(),
            navigator_trees: BTreeMap::new(),
            navigator_filter: String::new(),
            navigator_favorites_only: false,
            selected_connection_id: None,
            tabs: vec![WorkspaceTab::Welcome],
            active_tab: 0,
            logs: Vec::new(),
            next_sql_number: 1,
            next_log_sequence: 1,
            next_message_sequence: 1,
        };
        let driver_count = state.drivers.len();
        let conn_count = state.connections.len();
        let hist_count = state.query_history.len();
        state.push_log(
            LogLevel::Info,
            "core",
            format!(
                "Aplicação iniciada com {driver_count} driver(s), {conn_count} conexão(ões) e {hist_count} consulta(s) no histórico."
            ),
        );
        state
    }

    /// Extrai a configuração serializável de conexões para persistência.
    pub fn connections_config(&self) -> ConnectionsConfig {
        ConnectionsConfig {
            folders: self.folders.clone(),
            profiles: self.connections.clone(),
            history: self.connection_history.clone(),
        }
    }

    /// Extrai a configuração serializável do histórico do Query Manager.
    pub fn query_history_config(&self) -> QueryHistoryConfig {
        QueryHistoryConfig {
            entries: self.query_history.clone(),
        }
    }

    /// Retorna as conexões visíveis aplicando filtro textual e favoritos.
    pub fn filtered_connections(&self) -> Vec<&ConnectionProfile> {
        let needle = self.navigator_filter.trim().to_lowercase();
        self.connections
            .iter()
            .filter(|conn| !self.navigator_favorites_only || conn.favorite)
            .filter(|conn| {
                if needle.is_empty() {
                    return true;
                }
                conn.name.to_lowercase().contains(&needle)
                    || conn.host.to_lowercase().contains(&needle)
                    || conn.database.to_lowercase().contains(&needle)
            })
            .collect()
    }

    /// Insere ou atualiza um perfil de conexão.
    pub fn upsert_connection(&mut self, profile: ConnectionProfile) {
        let name = profile.name.clone();
        if let Some(existing) = self.connections.iter_mut().find(|c| c.id == profile.id) {
            *existing = profile;
            self.push_log(
                LogLevel::Info,
                "connections",
                format!("Conexão atualizada: {name}"),
            );
        } else {
            self.connections.push(profile);
            self.push_log(
                LogLevel::Info,
                "connections",
                format!("Conexão criada: {name}"),
            );
        }
    }

    /// Remove um perfil de conexão e limpa seu estado de sessão/árvore.
    pub fn delete_connection(&mut self, id: Uuid) -> Option<ConnectionProfile> {
        let idx = self.connections.iter().position(|c| c.id == id)?;
        let removed = self.connections.remove(idx);
        self.mark_disconnected(id);
        if self.selected_connection_id == Some(id) {
            self.selected_connection_id = None;
        }
        self.push_log(
            LogLevel::Info,
            "connections",
            format!("Conexão removida: {}", removed.name),
        );
        Some(removed)
    }

    /// Duplica um perfil existente retornando a nova cópia criada.
    pub fn duplicate_connection(&mut self, id: Uuid) -> Option<ConnectionProfile> {
        let original = self.connections.iter().find(|c| c.id == id)?;
        let copy = original.duplicate();
        self.connections.push(copy.clone());
        self.push_log(
            LogLevel::Info,
            "connections",
            format!("Conexão duplicada: {}", copy.name),
        );
        Some(copy)
    }

    /// Alterna a marcação de favorito de uma conexão.
    pub fn toggle_favorite_connection(&mut self, id: Uuid) {
        if let Some(conn) = self.connections.iter_mut().find(|c| c.id == id) {
            conn.favorite = !conn.favorite;
        }
    }

    /// Reordena uma conexão movendo `source_id` para a posição de `target_id`.
    pub fn reorder_connection(&mut self, source_id: Uuid, target_id: Uuid) -> bool {
        if source_id == target_id {
            return false;
        }
        let Some(from_idx) = self.connections.iter().position(|c| c.id == source_id) else {
            return false;
        };
        let Some(to_idx) = self.connections.iter().position(|c| c.id == target_id) else {
            return false;
        };
        let item = self.connections.remove(from_idx);
        self.connections.insert(to_idx, item);
        true
    }

    /// Marca uma conexão como em processo de abertura.
    pub fn mark_connecting(&mut self, id: Uuid) {
        self.connecting_ids.insert(id);
    }

    /// Marca uma conexão como aberta e registra a versão do servidor.
    pub fn mark_connected(&mut self, id: Uuid, server_version: String) {
        self.connecting_ids.remove(&id);
        self.connected_ids.insert(id);
        self.server_versions.insert(id, server_version);
        self.selected_connection_id = Some(id);
    }

    /// Marca uma conexão como desconectada e remove sua árvore de metadados em cache.
    pub fn mark_disconnected(&mut self, id: Uuid) {
        self.connecting_ids.remove(&id);
        self.connected_ids.remove(&id);
        self.server_versions.remove(&id);
        self.navigator_trees.remove(&id);
    }

    /// Registra uma tentativa de conexão no histórico (limitado a `MAX_CONNECTION_HISTORY`).
    pub fn record_connection_history(&mut self, id: Uuid, success: bool, detail: String) {
        let name = self
            .connections
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| id.to_string());
        let timestamp_unix = now_unix();
        self.connection_history.insert(
            0,
            ConnectionHistoryEntry {
                connection_id: id,
                connection_name: name,
                timestamp_unix,
                success,
                detail,
            },
        );
        self.connection_history.truncate(MAX_CONNECTION_HISTORY);
    }

    /// Registra uma execução SQL no histórico persistido do Query Manager.
    pub fn record_query_history(
        &mut self,
        connection_id: Option<Uuid>,
        sql: String,
        elapsed_ms: u64,
        row_count: usize,
        success: bool,
        error: Option<String>,
    ) {
        let connection_name = connection_id
            .and_then(|id| self.connections.iter().find(|c| c.id == id))
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "Sem conexão".to_string());

        self.query_history.insert(
            0,
            QueryHistoryEntry {
                id: Uuid::new_v4(),
                connection_id,
                connection_name,
                sql,
                timestamp_unix: now_unix(),
                elapsed_ms,
                row_count,
                success,
                error,
            },
        );
        self.query_history.truncate(MAX_QUERY_HISTORY);
    }

    /// Limpa todo o histórico de consultas executadas.
    pub fn clear_query_history(&mut self) {
        self.query_history.clear();
        self.push_log(LogLevel::Info, "history", "Histórico de queries limpo.");
    }

    /// Registra uma mensagem do servidor ou da execução SQL na aba Mensagens.
    pub fn push_message(&mut self, is_error: bool, text: impl Into<String>) {
        let sequence = self.next_message_sequence;
        self.next_message_sequence += 1;
        self.messages.push(QueryMessage {
            sequence,
            is_error,
            text: text.into(),
        });
    }

    /// Limpa a lista de mensagens exibidas no painel inferior.
    pub fn clear_messages(&mut self) {
        self.messages.clear();
    }

    /// Define os nós raiz (ex.: databases) carregados para uma conexão.
    pub fn set_connection_roots(&mut self, connection_id: Uuid, roots: Vec<MetadataNode>) {
        self.navigator_trees.insert(connection_id, roots);
    }

    /// Atualiza a flag de carregamento em um nó específico da árvore.
    pub fn set_node_loading(&mut self, connection_id: Uuid, node_id: &str, loading: bool) {
        if let Some(roots) = self.navigator_trees.get_mut(&connection_id) {
            for root in roots {
                if let Some(node) = root.find_mut(node_id) {
                    node.loading = loading;
                    return;
                }
            }
        }
    }

    /// Preenche os filhos carregados de um nó e o expande automaticamente.
    pub fn set_node_children(
        &mut self,
        connection_id: Uuid,
        node_id: &str,
        children: Vec<MetadataNode>,
    ) {
        if let Some(roots) = self.navigator_trees.get_mut(&connection_id) {
            for root in roots {
                if let Some(node) = root.find_mut(node_id) {
                    node.has_children = !children.is_empty();
                    node.children = children;
                    node.loaded = true;
                    node.loading = false;
                    node.expanded = true;
                    return;
                }
            }
        }
    }

    /// Alterna o estado expandido/recolhido de um nó já carregado.
    pub fn toggle_node_expanded(&mut self, connection_id: Uuid, node_id: &str) {
        if let Some(roots) = self.navigator_trees.get_mut(&connection_id) {
            for root in roots {
                if let Some(node) = root.find_mut(node_id) {
                    node.expanded = !node.expanded;
                    return;
                }
            }
        }
    }

    /// Atualiza o texto de filtro do Database Navigator.
    pub fn set_navigator_filter(&mut self, filter: String) {
        self.navigator_filter = filter;
    }

    /// Alterna o filtro de exibição apenas para conexões favoritas.
    pub fn toggle_favorites_only(&mut self) {
        self.navigator_favorites_only = !self.navigator_favorites_only;
    }

    /// Abre uma nova aba de editor SQL vazia vinculada à conexão selecionada.
    pub fn open_sql_tab(&mut self) -> usize {
        let number = self.next_sql_number;
        self.next_sql_number += 1;
        let title = format!("Script-{number}.sql");
        self.open_sql_tab_with_content(title, String::new(), self.selected_connection_id)
    }

    /// Abre uma aba de editor SQL preenchida com conteúdo e conexão opcional.
    pub fn open_sql_tab_with_content(
        &mut self,
        title: String,
        content: String,
        connection_id: Option<Uuid>,
    ) -> usize {
        self.tabs.push(WorkspaceTab::SqlEditor {
            id: Uuid::new_v4(),
            title: title.clone(),
            content,
            dirty: false,
            file_path: None,
            connection_id,
            cursor_line: 0,
            cursor_col: 0,
            running: false,
            last_result: None,
            last_error: None,
        });
        let new_index = self.tabs.len() - 1;
        self.active_tab = new_index;
        self.push_log(LogLevel::Info, "workspace", format!("Aba aberta: {title}"));
        new_index
    }

    /// Abre (ou foca se já aberta) uma aba de dados para a tabela/view especificada.
    pub fn open_table_data_tab(
        &mut self,
        connection_id: Uuid,
        database: String,
        schema: String,
        table: String,
    ) -> usize {
        if let Some(existing_idx) = self.tabs.iter().position(|tab| match tab {
            WorkspaceTab::TableData {
                connection_id: cid,
                database: db,
                schema: sch,
                table: tbl,
                ..
            } => *cid == connection_id && *db == database && *sch == schema && *tbl == table,
            _ => false,
        }) {
            self.active_tab = existing_idx;
            return existing_idx;
        }

        let title = format!("{schema}.{table}");
        self.tabs.push(WorkspaceTab::TableData {
            id: Uuid::new_v4(),
            title: title.clone(),
            connection_id,
            database,
            schema,
            table,
            page: 0,
            page_size: 50,
            sort: None,
            filter_where: String::new(),
            primary_key_columns: Vec::new(),
            result: None,
            has_more: false,
            loading: true,
            pending: PendingChanges::default(),
            selected_cell: None,
            hidden_columns: BTreeSet::new(),
        });
        let new_index = self.tabs.len() - 1;
        self.active_tab = new_index;
        self.push_log(
            LogLevel::Info,
            "data_grid",
            format!("Aba de dados aberta: {title}"),
        );
        new_index
    }

    /// Abre (ou foca) uma aba de estrutura/DDL para uma tabela existente.
    pub fn open_table_structure_tab(
        &mut self,
        connection_id: Uuid,
        database: String,
        schema: String,
        table: String,
    ) -> usize {
        let title = format!("DDL {schema}.{table}");
        let mut placeholder = TableStructure::new_empty(database.clone(), schema.clone(), table.clone());
        placeholder.is_new = false;
        self.tabs.push(WorkspaceTab::TableStructure {
            id: Uuid::new_v4(),
            title: title.clone(),
            connection_id,
            database,
            schema,
            table,
            original: None,
            draft: placeholder,
            loading: true,
        });
        let new_index = self.tabs.len() - 1;
        self.active_tab = new_index;
        self.push_log(LogLevel::Info, "ddl", format!("Aba DDL aberta: {title}"));
        new_index
    }

    /// Abre uma aba para criação de nova tabela em um schema.
    pub fn open_new_table_tab(
        &mut self,
        connection_id: Uuid,
        database: String,
        schema: String,
    ) -> usize {
        let title = format!("Nova Tabela ({schema})");
        let draft = TableStructure::new_empty(database.clone(), schema.clone(), "nova_tabela".into());
        self.tabs.push(WorkspaceTab::TableStructure {
            id: Uuid::new_v4(),
            title,
            connection_id,
            database,
            schema,
            table: "nova_tabela".into(),
            original: None,
            draft,
            loading: false,
        });
        let new_index = self.tabs.len() - 1;
        self.active_tab = new_index;
        new_index
    }

    /// Abre uma nova aba de Execution Plan para uma consulta SQL.
    pub fn open_execution_plan_tab(
        &mut self,
        connection_id: Uuid,
        sql: String,
        analyze: bool,
    ) -> usize {
        let title = if analyze {
            "EXPLAIN ANALYZE".to_string()
        } else {
            "EXPLAIN".to_string()
        };
        self.tabs.push(WorkspaceTab::ExecutionPlan {
            id: Uuid::new_v4(),
            title,
            connection_id,
            sql,
            analyze,
            loading: true,
            show_raw_json: false,
            plan: None,
            error: None,
        });
        let new_index = self.tabs.len() - 1;
        self.active_tab = new_index;
        new_index
    }

    /// Abre ou reutiliza a aba de Monitoramento para uma conexão.
    pub fn open_monitoring_tab(&mut self, connection_id: Uuid, conn_name: &str) -> usize {
        if let Some(idx) = self.tabs.iter().position(|t| {
            matches!(t, WorkspaceTab::Monitoring { connection_id: cid, .. } if *cid == connection_id)
        }) {
            self.active_tab = idx;
            return idx;
        }
        self.tabs.push(WorkspaceTab::Monitoring {
            id: Uuid::new_v4(),
            title: format!("Monitor: {conn_name}"),
            connection_id,
            loading: true,
            snapshot: None,
            error: None,
        });
        let new_index = self.tabs.len() - 1;
        self.active_tab = new_index;
        new_index
    }

    /// Abre ou reutiliza a aba de ER Diagram para um schema específico.
    pub fn open_erd_tab(
        &mut self,
        connection_id: Uuid,
        database: String,
        schema: String,
    ) -> usize {
        if let Some(idx) = self.tabs.iter().position(|t| {
            matches!(
                t,
                WorkspaceTab::ErDiagram { connection_id: cid, database: db, schema: sc, .. }
                if *cid == connection_id && *db == database && *sc == schema
            )
        }) {
            self.active_tab = idx;
            return idx;
        }
        let title = format!("ERD: {schema}");
        self.tabs.push(WorkspaceTab::ErDiagram {
            id: Uuid::new_v4(),
            title,
            connection_id,
            database,
            schema,
            loading: true,
            diagram: None,
            error: None,
        });
        let new_index = self.tabs.len() - 1;
        self.active_tab = new_index;
        new_index
    }

    /// Abre uma aba de Data Transfer pré-configurada com tabela ou resultado em memória.
    pub fn open_data_transfer_tab(
        &mut self,
        connection_id: Option<Uuid>,
        database: String,
        schema: String,
        table: String,
        source_result: Option<QueryResultSet>,
    ) -> usize {
        let title = if table.is_empty() {
            "Data Transfer".to_string()
        } else {
            format!("Transfer: {table}")
        };
        self.tabs.push(WorkspaceTab::DataTransfer {
            id: Uuid::new_v4(),
            title,
            connection_id,
            database,
            schema,
            table,
            source_result,
            running: false,
            last_report: None,
            last_error: None,
        });
        let new_index = self.tabs.len() - 1;
        self.active_tab = new_index;
        new_index
    }

    /// Abre ou reutiliza a aba de gerenciamento de usuários e roles de uma conexão.
    pub fn open_user_manager_tab(&mut self, connection_id: Uuid, conn_name: &str) -> usize {
        if let Some(idx) = self.tabs.iter().position(|t| {
            matches!(t, WorkspaceTab::UserManager { connection_id: cid, .. } if *cid == connection_id)
        }) {
            self.active_tab = idx;
            return idx;
        }
        self.tabs.push(WorkspaceTab::UserManager {
            id: Uuid::new_v4(),
            title: format!("Roles: {conn_name}"),
            connection_id,
            loading: true,
            snapshot: None,
            error: None,
        });
        let new_index = self.tabs.len() - 1;
        self.active_tab = new_index;
        new_index
    }

    /// Abre ou reutiliza a aba de Preferências da aplicação.
    pub fn open_preferences_tab(&mut self) -> usize {
        if let Some(idx) = self
            .tabs
            .iter()
            .position(|t| matches!(t, WorkspaceTab::Preferences))
        {
            self.active_tab = idx;
            return idx;
        }
        self.tabs.push(WorkspaceTab::Preferences);
        let new_index = self.tabs.len() - 1;
        self.active_tab = new_index;
        new_index
    }

    /// Captura um snapshot serializável das abas recuperáveis da sessão atual.
    pub fn capture_session_snapshot(&self) -> SessionSnapshot {
        let mut tabs = Vec::new();
        for tab in &self.tabs {
            match tab {
                WorkspaceTab::Welcome => tabs.push(SavedTab::Welcome),
                WorkspaceTab::SqlEditor {
                    title,
                    content,
                    file_path,
                    connection_id,
                    cursor_line,
                    cursor_col,
                    ..
                } => tabs.push(SavedTab::SqlEditor {
                    title: title.clone(),
                    content: content.clone(),
                    file_path: file_path.clone(),
                    connection_id: *connection_id,
                    cursor_line: *cursor_line,
                    cursor_col: *cursor_col,
                }),
                _ => {}
            }
        }
        if tabs.is_empty() {
            tabs.push(SavedTab::Welcome);
        }
        let active_tab = self.active_tab.min(tabs.len() - 1);
        SessionSnapshot {
            tabs,
            active_tab,
            selected_connection_id: self.selected_connection_id,
            saved_at_unix: now_unix(),
        }
    }

    /// Restaura abas SQL e seleção de conexão a partir de um snapshot persistido.
    pub fn restore_session_snapshot(&mut self, snapshot: SessionSnapshot) {
        if snapshot.tabs.is_empty() {
            return;
        }
        let valid_conn_ids: BTreeSet<Uuid> = self.connections.iter().map(|c| c.id).collect();
        let mut restored = Vec::new();
        let mut max_sql_num = 0usize;

        for saved in snapshot.tabs {
            match saved {
                SavedTab::Welcome => restored.push(WorkspaceTab::Welcome),
                SavedTab::SqlEditor {
                    title,
                    content,
                    file_path,
                    connection_id,
                    cursor_line,
                    cursor_col,
                } => {
                    if let Some(num) = title
                        .strip_prefix("Script-")
                        .and_then(|s| s.parse::<usize>().ok())
                    {
                        max_sql_num = max_sql_num.max(num);
                    }
                    let conn_id = connection_id.filter(|cid| valid_conn_ids.contains(cid));
                    restored.push(WorkspaceTab::SqlEditor {
                        id: Uuid::new_v4(),
                        title,
                        content,
                        dirty: false,
                        file_path,
                        connection_id: conn_id,
                        cursor_line,
                        cursor_col,
                        running: false,
                        last_result: None,
                        last_error: None,
                    });
                }
            }
        }

        if restored.is_empty() {
            restored.push(WorkspaceTab::Welcome);
        }
        self.tabs = restored;
        self.active_tab = snapshot.active_tab.min(self.tabs.len() - 1);
        self.selected_connection_id = snapshot
            .selected_connection_id
            .filter(|cid| valid_conn_ids.contains(cid));
        if max_sql_num >= self.next_sql_number {
            self.next_sql_number = max_sql_num + 1;
        }
    }

    /// Seleciona uma aba pelo índice, ignorando índices fora da faixa.
    pub fn select_tab(&mut self, index: usize) {
        if index < self.tabs.len() {
            self.active_tab = index;
        }
    }

    /// Fecha a aba indicada; se nenhuma aba restar, reabre a aba de boas-vindas.
    pub fn close_tab(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        let closed_title = self.tabs.remove(index).title().to_string();
        if self.tabs.is_empty() {
            self.tabs.push(WorkspaceTab::Welcome);
            self.active_tab = 0;
        } else if self.active_tab >= self.tabs.len() {
            self.active_tab = self.tabs.len() - 1;
        } else if index < self.active_tab {
            self.active_tab -= 1;
        }
        self.push_log(
            LogLevel::Info,
            "workspace",
            format!("Aba fechada: {closed_title}"),
        );
    }

    /// Retorna a aba atualmente selecionada.
    pub fn active_tab_ref(&self) -> Option<&WorkspaceTab> {
        self.tabs.get(self.active_tab)
    }

    /// Alterna a visibilidade do Database Navigator lateral.
    pub fn toggle_sidebar(&mut self) {
        self.settings.layout.sidebar_visible = !self.settings.layout.sidebar_visible;
    }

    /// Define a largura da barra lateral respeitando os limites permitidos.
    pub fn set_sidebar_width(&mut self, width: f32) {
        if width.is_finite() {
            self.settings.layout.sidebar_width = width.clamp(SIDEBAR_WIDTH_MIN, SIDEBAR_WIDTH_MAX);
        }
    }

    /// Alterna a visibilidade do painel inferior.
    pub fn toggle_bottom_panel(&mut self) {
        self.settings.layout.bottom_panel_visible = !self.settings.layout.bottom_panel_visible;
    }

    /// Define a altura do painel inferior respeitando os limites permitidos.
    pub fn set_bottom_panel_height(&mut self, height: f32) {
        if height.is_finite() {
            self.settings.layout.bottom_panel_height =
                height.clamp(BOTTOM_PANEL_HEIGHT_MIN, BOTTOM_PANEL_HEIGHT_MAX);
        }
    }

    /// Seleciona a aba ativa no painel inferior.
    pub fn select_bottom_tab(&mut self, tab: BottomPanelTab) {
        self.settings.layout.active_bottom_tab = tab;
        self.settings.layout.bottom_panel_visible = true;
    }

    /// Alterna entre os temas Dark e Light e registra a alteração no log.
    pub fn toggle_theme(&mut self) {
        self.settings.theme = self.settings.theme.toggle();
        let label = self.settings.theme.label();
        self.push_log(
            LogLevel::Info,
            "theme",
            format!("Tema alterado para: {label}."),
        );
    }

    /// Adiciona uma nova entrada ao histórico de logs da sessão.
    pub fn push_log(
        &mut self,
        level: LogLevel,
        source: impl Into<String>,
        message: impl Into<String>,
    ) {
        let sequence = self.next_log_sequence;
        self.next_log_sequence += 1;
        self.logs.push(LogEntry {
            sequence,
            level,
            source: source.into(),
            message: message.into(),
        });
    }

    /// Limpa todos os logs da sessão e registra a limpeza.
    pub fn clear_logs(&mut self) {
        self.logs.clear();
        self.push_log(LogLevel::Info, "logs", "Logs da sessão limpos.");
    }
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
