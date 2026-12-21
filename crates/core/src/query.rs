use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Valor tipado de uma célula retornada por uma consulta SQL.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CellValue {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
}

impl CellValue {
    /// Indica se o valor representa `NULL` no banco de dados.
    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    /// Representação textual exibida na grade de resultados.
    pub fn display_text(&self) -> String {
        match self {
            Self::Null => "NULL".to_string(),
            Self::Bool(v) => v.to_string(),
            Self::Int(v) => v.to_string(),
            Self::Float(v) => v.to_string(),
            Self::Text(v) => v.clone(),
        }
    }
}

/// Metadados de uma coluna presente em um `QueryResultSet`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnInfo {
    pub name: String,
    pub type_name: String,
}

/// Resultado tabular ou resumo de comando retornado pela execução de uma instrução SQL.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueryResultSet {
    pub statement: String,
    pub columns: Vec<ColumnInfo>,
    pub rows: Vec<Vec<CellValue>>,
    pub rows_affected: Option<u64>,
    pub elapsed_ms: u64,
    pub truncated: bool,
}

/// Mensagem ou erro exibido na aba Mensagens do painel inferior.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryMessage {
    pub sequence: u64,
    pub is_error: bool,
    pub text: String,
}

/// Registro persistível no histórico do Query Manager.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueryHistoryEntry {
    pub id: Uuid,
    pub connection_id: Option<Uuid>,
    pub connection_name: String,
    pub sql: String,
    pub timestamp_unix: u64,
    pub elapsed_ms: u64,
    pub row_count: usize,
    pub success: bool,
    pub error: Option<String>,
}

/// Conjunto raiz persistido em `query_history.json`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct QueryHistoryConfig {
    pub entries: Vec<QueryHistoryEntry>,
}
