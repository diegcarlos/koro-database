use uuid::Uuid;

/// Sub-abas exibidas dentro do Database Structure Editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StructureSubTab {
    #[default]
    Columns,
    IndexesAndConstraints,
    DdlPreview,
}

/// Campos editáveis por teclado no editor de estrutura DDL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StructureFormField {
    TableName,
    NewColName,
    NewColType,
    NewColDefault,
    NewIdxName,
    NewIdxColumns,
}

impl StructureFormField {
    pub fn label(self) -> &'static str {
        match self {
            Self::TableName => "Nome da Tabela",
            Self::NewColName => "Coluna",
            Self::NewColType => "Tipo",
            Self::NewColDefault => "Default",
            Self::NewIdxName => "Índice",
            Self::NewIdxColumns => "Colunas (CSV)",
        }
    }
}

/// Estado local dos formulários do editor de estrutura.
#[derive(Debug, Clone)]
pub struct StructureFormState {
    pub active_sub_tab: StructureSubTab,
    pub focused_field: Option<StructureFormField>,
    pub new_col_name: String,
    pub new_col_type: String,
    pub new_col_default: String,
    pub new_col_not_null: bool,
    pub new_col_pk: bool,
    pub new_idx_name: String,
    pub new_idx_columns: String,
    pub new_idx_unique: bool,
}

impl Default for StructureFormState {
    fn default() -> Self {
        Self {
            active_sub_tab: StructureSubTab::Columns,
            focused_field: None,
            new_col_name: String::new(),
            new_col_type: "text".to_string(),
            new_col_default: String::new(),
            new_col_not_null: false,
            new_col_pk: false,
            new_idx_name: String::new(),
            new_idx_columns: String::new(),
            new_idx_unique: false,
        }
    }
}

/// Modal de confirmação obrigatória antes de executar SQL DDL destrutivo.
#[derive(Debug, Clone)]
pub struct DestructiveConfirmState {
    pub connection_id: Uuid,
    pub database: String,
    pub tab_idx: usize,
    pub title: String,
    pub statements: Vec<String>,
    pub closes_tab_on_success: bool,
}
