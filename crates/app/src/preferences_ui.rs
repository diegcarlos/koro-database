/// Categorias exibidas na tela de Preferências.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PreferencesCategory {
    #[default]
    General,
    Appearance,
    SqlEditor,
    Database,
    DataFormats,
    Security,
    Keybindings,
}

impl PreferencesCategory {
    /// Lista ordenada de todas as categorias de configuração.
    pub const ALL: &'static [PreferencesCategory] = &[
        Self::General,
        Self::Appearance,
        Self::SqlEditor,
        Self::Database,
        Self::DataFormats,
        Self::Security,
        Self::Keybindings,
    ];

    /// Rótulo exibido na navegação lateral de Preferências.
    pub fn label(self) -> &'static str {
        match self {
            Self::General => "Geral & Sessão",
            Self::Appearance => "Aparência",
            Self::SqlEditor => "SQL Editor",
            Self::Database => "Banco de Dados",
            Self::DataFormats => "Formatos & Transfer",
            Self::Security => "Segurança & SSL",
            Self::Keybindings => "Atalhos de Teclado",
        }
    }
}

/// Campo textual atualmente em edição na tela de Preferências.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreferencesField {
    NullDisplay,
    CsvDelimiter,
    Shortcut(String),
}

/// Estado local da interface de Preferências.
#[derive(Debug, Clone, Default)]
pub struct PreferencesUiState {
    pub active_category: PreferencesCategory,
    pub editing_field: Option<PreferencesField>,
    pub edit_buffer: String,
}
