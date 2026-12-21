use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::driver::DriverDescriptor;
use crate::settings::{
    AppSettings, BOTTOM_PANEL_HEIGHT_MAX, BOTTOM_PANEL_HEIGHT_MIN, SIDEBAR_WIDTH_MAX,
    SIDEBAR_WIDTH_MIN,
};

/// Aba aberta na área central do workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkspaceTab {
    /// Tela inicial de status da fundação, drivers registrados e atalhos.
    Welcome,
    /// Aba de editor SQL (edição e execução reais serão conectadas na Fase 3).
    SqlEditor {
        id: Uuid,
        title: String,
        content: String,
        dirty: bool,
    },
}

impl WorkspaceTab {
    /// Título exibido na barra de abas.
    pub fn title(&self) -> &str {
        match self {
            Self::Welcome => "Boas-vindas",
            Self::SqlEditor { title, .. } => title.as_str(),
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
}

impl BottomPanelTab {
    /// Rótulo exibido na interface.
    pub fn label(self) -> &'static str {
        match self {
            Self::Results => "Resultados",
            Self::Logs => "Logs",
            Self::Messages => "Mensagens",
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
    pub tabs: Vec<WorkspaceTab>,
    pub active_tab: usize,
    pub logs: Vec<LogEntry>,
    next_sql_number: usize,
    next_log_sequence: u64,
}

impl AppState {
    /// Inicializa o estado com a aba de boas-vindas e registra a inicialização.
    pub fn new(settings: AppSettings, drivers: Vec<DriverDescriptor>) -> Self {
        let mut state = Self {
            settings: settings.sanitized(),
            drivers,
            tabs: vec![WorkspaceTab::Welcome],
            active_tab: 0,
            logs: Vec::new(),
            next_sql_number: 1,
            next_log_sequence: 1,
        };
        let driver_count = state.drivers.len();
        state.push_log(
            LogLevel::Info,
            "core",
            format!("Aplicação iniciada com {driver_count} driver(s) registrado(s)."),
        );
        state
    }

    /// Abre uma nova aba de editor SQL vazia e a define como ativa.
    pub fn open_sql_tab(&mut self) -> usize {
        let number = self.next_sql_number;
        self.next_sql_number += 1;
        let title = format!("Script-{number}.sql");
        self.tabs.push(WorkspaceTab::SqlEditor {
            id: Uuid::new_v4(),
            title: title.clone(),
            content: String::new(),
            dirty: false,
        });
        let new_index = self.tabs.len() - 1;
        self.active_tab = new_index;
        self.push_log(LogLevel::Info, "workspace", format!("Aba aberta: {title}"));
        new_index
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
    pub fn push_log(&mut self, level: LogLevel, source: impl Into<String>, message: impl Into<String>) {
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
