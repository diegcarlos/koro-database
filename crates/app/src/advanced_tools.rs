use rust_dbeaver_core::{TransferFormat, TransferMode};

/// Sub-abas da tela de Monitoramento.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MonitoringSubTab {
    #[default]
    Sessions,
    Locks,
    Stats,
}

/// Campos editáveis do formulário de Data Transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferField {
    FilePath,
    Delimiter,
    NullRepr,
    BatchSize,
}

/// Estado local do formulário de importação e exportação.
#[derive(Debug, Clone)]
pub struct TransferFormState {
    pub mode: TransferMode,
    pub format: TransferFormat,
    pub delimiter: String,
    pub include_header: bool,
    pub null_repr: String,
    pub batch_size: String,
    pub file_path: String,
    pub active_field: Option<TransferField>,
}

impl Default for TransferFormState {
    fn default() -> Self {
        Self {
            mode: TransferMode::Export,
            format: TransferFormat::Csv,
            delimiter: ",".into(),
            include_header: true,
            null_repr: "NULL".into(),
            batch_size: "100".into(),
            file_path: String::new(),
            active_field: None,
        }
    }
}

impl TransferFormState {
    /// Retorna o caractere delimitador efetivo (fallback `,`).
    pub fn delimiter_char(&self) -> char {
        self.delimiter.chars().next().unwrap_or(',')
    }

    /// Retorna o tamanho do lote para importação (mínimo 1).
    pub fn parsed_batch_size(&self) -> usize {
        self.batch_size
            .trim()
            .parse::<usize>()
            .unwrap_or(100)
            .max(1)
    }

    /// Acesso mutável ao campo textual atualmente focado.
    pub fn active_text_mut(&mut self) -> Option<&mut String> {
        match self.active_field? {
            TransferField::FilePath => Some(&mut self.file_path),
            TransferField::Delimiter => Some(&mut self.delimiter),
            TransferField::NullRepr => Some(&mut self.null_repr),
            TransferField::BatchSize => Some(&mut self.batch_size),
        }
    }
}

/// Campos editáveis do formulário de Usuários, Roles e Grants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserField {
    RoleName,
    RolePassword,
    GrantRole,
    GrantSchema,
    GrantTable,
    GrantPrivilege,
}

/// Estado local do formulário de gerenciamento de roles e permissões.
#[derive(Debug, Clone)]
pub struct UserFormState {
    pub role_name: String,
    pub role_password: String,
    pub can_login: bool,
    pub is_superuser: bool,
    pub can_create_db: bool,
    pub grant_role: String,
    pub grant_schema: String,
    pub grant_table: String,
    pub grant_privilege: String,
    pub active_field: Option<UserField>,
}

impl Default for UserFormState {
    fn default() -> Self {
        Self {
            role_name: String::new(),
            role_password: String::new(),
            can_login: true,
            is_superuser: false,
            can_create_db: false,
            grant_role: String::new(),
            grant_schema: "public".into(),
            grant_table: String::new(),
            grant_privilege: "SELECT".into(),
            active_field: None,
        }
    }
}

impl UserFormState {
    /// Acesso mutável ao campo textual atualmente focado.
    pub fn active_text_mut(&mut self) -> Option<&mut String> {
        match self.active_field? {
            UserField::RoleName => Some(&mut self.role_name),
            UserField::RolePassword => Some(&mut self.role_password),
            UserField::GrantRole => Some(&mut self.grant_role),
            UserField::GrantSchema => Some(&mut self.grant_schema),
            UserField::GrantTable => Some(&mut self.grant_table),
            UserField::GrantPrivilege => Some(&mut self.grant_privilege),
        }
    }
}

/// Estado de arraste no canvas do ER Diagram.
#[derive(Debug, Clone, Copy)]
pub enum ErdDragState {
    Table {
        index: usize,
        start_mouse_x: f32,
        start_mouse_y: f32,
        orig_x: f32,
        orig_y: f32,
    },
    Pan {
        start_mouse_x: f32,
        start_mouse_y: f32,
        orig_pan_x: f32,
        orig_pan_y: f32,
    },
}
