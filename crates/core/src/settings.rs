use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::connection::SslMode;
use crate::state::BottomPanelTab;

/// Limites válidos para redimensionamento da barra lateral (Database Navigator).
pub const SIDEBAR_WIDTH_MIN: f32 = 180.0;
pub const SIDEBAR_WIDTH_MAX: f32 = 480.0;

/// Limites válidos para redimensionamento do painel inferior.
pub const BOTTOM_PANEL_HEIGHT_MIN: f32 = 120.0;
pub const BOTTOM_PANEL_HEIGHT_MAX: f32 = 420.0;

/// Limites válidos para o tamanho da fonte do editor SQL.
pub const EDITOR_FONT_SIZE_MIN: u16 = 10;
pub const EDITOR_FONT_SIZE_MAX: u16 = 28;

/// Limites válidos para tamanho de página no Data Grid.
pub const PAGE_SIZE_MIN: usize = 1;
pub const PAGE_SIZE_MAX: usize = 10_000;

/// Limites válidos para máximo de linhas retornadas no SQL Editor.
pub const MAX_RESULT_ROWS_MIN: usize = 50;
pub const MAX_RESULT_ROWS_MAX: usize = 10_000;

/// Limites válidos para timeout padrão de consultas (segundos).
pub const QUERY_TIMEOUT_MIN: u64 = 5;
pub const QUERY_TIMEOUT_MAX: u64 = 600;

/// Limites válidos para batch size na importação de Data Transfer.
pub const IMPORT_BATCH_MIN: usize = 1;
pub const IMPORT_BATCH_MAX: usize = 5000;

/// Definições canônicas de atalhos configuráveis: `(action_id, label_pt, default_key)`.
pub const KEYBINDING_DEFS: &[(&str, &str, &str)] = &[
    (
        "toggle_command_palette",
        "Abrir Command Palette",
        "ctrl-shift-p",
    ),
    ("open_preferences", "Abrir Preferências", "ctrl-,"),
    ("toggle_sidebar", "Alternar Database Navigator", "ctrl-b"),
    ("toggle_bottom_panel", "Alternar Painel Inferior", "ctrl-j"),
    ("toggle_theme", "Alternar Tema Claro/Escuro", "ctrl-shift-t"),
    ("new_sql_tab", "Nova aba SQL", "ctrl-t"),
    ("close_active_tab", "Fechar aba ativa", "ctrl-w"),
    (
        "run_current_statement",
        "Executar instrução SQL",
        "ctrl-enter",
    ),
    (
        "run_full_script",
        "Executar script completo",
        "ctrl-shift-enter",
    ),
    ("format_sql", "Formatar SQL", "ctrl-shift-f"),
    ("toggle_comment", "Comentar/Descomentar linha", "ctrl-/"),
    (
        "trigger_autocomplete",
        "Acionar Autocomplete SQL",
        "ctrl-space",
    ),
    ("save_sql_script", "Salvar script SQL", "ctrl-s"),
    ("quit", "Encerrar aplicação", "ctrl-q"),
];

/// Tema visual ativo na aplicação.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

impl ThemeMode {
    /// Alterna entre os temas escuro e claro.
    pub fn toggle(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }

    /// Rótulo amigável exibido na interface.
    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "Escuro",
            Self::Light => "Claro",
        }
    }
}

/// Preferências gerais da aplicação e recuperação de sessão.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralSettings {
    pub restore_session_on_startup: bool,
    pub auto_save_session: bool,
    pub confirm_destructive_ddl: bool,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        Self {
            restore_session_on_startup: true,
            auto_save_session: true,
            confirm_destructive_ddl: true,
        }
    }
}

/// Preferências de layout e dimensão dos painéis principais.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayoutSettings {
    pub sidebar_visible: bool,
    pub sidebar_width: f32,
    pub bottom_panel_visible: bool,
    pub bottom_panel_height: f32,
    pub active_bottom_tab: BottomPanelTab,
}

impl Default for LayoutSettings {
    fn default() -> Self {
        Self {
            sidebar_visible: true,
            sidebar_width: 260.0,
            bottom_panel_visible: true,
            bottom_panel_height: 190.0,
            active_bottom_tab: BottomPanelTab::Logs,
        }
    }
}

/// Preferências base do editor SQL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorSettings {
    pub font_size: u16,
    pub tab_size: u8,
    pub show_line_numbers: bool,
    pub word_wrap: bool,
}

impl Default for EditorSettings {
    fn default() -> Self {
        Self {
            font_size: 13,
            tab_size: 4,
            show_line_numbers: true,
            word_wrap: false,
        }
    }
}

/// Preferências de execução de consultas e paginação de banco de dados.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DatabaseSettings {
    pub default_page_size: usize,
    pub max_result_rows: usize,
    pub default_query_timeout_secs: u64,
}

impl Default for DatabaseSettings {
    fn default() -> Self {
        Self {
            default_page_size: 50,
            max_result_rows: 500,
            default_query_timeout_secs: 30,
        }
    }
}

/// Preferências de formatação de dados e Data Transfer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DataFormatSettings {
    pub null_display: String,
    pub csv_delimiter: String,
    pub export_include_header: bool,
    pub import_batch_size: usize,
}

impl Default for DataFormatSettings {
    fn default() -> Self {
        Self {
            null_display: "NULL".into(),
            csv_delimiter: ",".into(),
            export_include_header: true,
            import_batch_size: 100,
        }
    }
}

/// Preferências de segurança e conexões SSL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SecuritySettings {
    pub default_ssl_mode: SslMode,
    pub mask_passwords_in_logs: bool,
}

impl Default for SecuritySettings {
    fn default() -> Self {
        Self {
            default_ssl_mode: SslMode::Prefer,
            mask_passwords_in_logs: true,
        }
    }
}

/// Mapa persistível de atalhos de teclado customizáveis.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeybindingSettings {
    pub bindings: BTreeMap<String, String>,
}

impl Default for KeybindingSettings {
    fn default() -> Self {
        let mut bindings = BTreeMap::new();
        for (id, _, default_key) in KEYBINDING_DEFS {
            bindings.insert((*id).to_string(), (*default_key).to_string());
        }
        Self { bindings }
    }
}

impl KeybindingSettings {
    /// Retorna a combinação configurada ou o valor padrão da ação.
    pub fn get_or_default(&self, action_id: &str) -> String {
        if let Some(val) = self.bindings.get(action_id) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
        KEYBINDING_DEFS
            .iter()
            .find(|(id, _, _)| *id == action_id)
            .map(|(_, _, def)| (*def).to_string())
            .unwrap_or_default()
    }

    /// Restaura todos os atalhos para os valores originais de fábrica.
    pub fn reset_defaults(&mut self) {
        *self = Self::default();
    }
}

/// Conjunto raiz de configurações persistidas localmente entre sessões.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub general: GeneralSettings,
    pub theme: ThemeMode,
    pub layout: LayoutSettings,
    pub editor: EditorSettings,
    pub database: DatabaseSettings,
    pub data_formats: DataFormatSettings,
    pub security: SecuritySettings,
    pub keybindings: KeybindingSettings,
}

impl AppSettings {
    /// Garante que dimensões e parâmetros numéricos permaneçam em faixas válidas.
    pub fn sanitized(mut self) -> Self {
        if !self.layout.sidebar_width.is_finite() {
            self.layout.sidebar_width = LayoutSettings::default().sidebar_width;
        }
        self.layout.sidebar_width = self
            .layout
            .sidebar_width
            .clamp(SIDEBAR_WIDTH_MIN, SIDEBAR_WIDTH_MAX);

        if !self.layout.bottom_panel_height.is_finite() {
            self.layout.bottom_panel_height = LayoutSettings::default().bottom_panel_height;
        }
        self.layout.bottom_panel_height = self
            .layout
            .bottom_panel_height
            .clamp(BOTTOM_PANEL_HEIGHT_MIN, BOTTOM_PANEL_HEIGHT_MAX);

        self.editor.font_size = self
            .editor
            .font_size
            .clamp(EDITOR_FONT_SIZE_MIN, EDITOR_FONT_SIZE_MAX);

        if self.editor.tab_size == 0 || self.editor.tab_size > 8 {
            self.editor.tab_size = EditorSettings::default().tab_size;
        }

        self.database.default_page_size = self
            .database
            .default_page_size
            .clamp(PAGE_SIZE_MIN, PAGE_SIZE_MAX);
        self.database.max_result_rows = self
            .database
            .max_result_rows
            .clamp(MAX_RESULT_ROWS_MIN, MAX_RESULT_ROWS_MAX);
        self.database.default_query_timeout_secs = self
            .database
            .default_query_timeout_secs
            .clamp(QUERY_TIMEOUT_MIN, QUERY_TIMEOUT_MAX);

        if self.data_formats.null_display.trim().is_empty() {
            self.data_formats.null_display = DataFormatSettings::default().null_display;
        }
        if self.data_formats.csv_delimiter.is_empty() {
            self.data_formats.csv_delimiter = DataFormatSettings::default().csv_delimiter;
        }
        self.data_formats.import_batch_size = self
            .data_formats
            .import_batch_size
            .clamp(IMPORT_BATCH_MIN, IMPORT_BATCH_MAX);

        for (id, _, default_key) in KEYBINDING_DEFS {
            let entry = self
                .keybindings
                .bindings
                .entry((*id).to_string())
                .or_insert_with(|| (*default_key).to_string());
            if entry.trim().is_empty() {
                *entry = (*default_key).to_string();
            }
        }

        self
    }
}
