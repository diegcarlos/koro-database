use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Representação serializável de uma aba aberta para recuperação de sessão.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SavedTab {
    /// Aba de boas-vindas.
    Welcome,
    /// Aba de editor SQL com conteúdo e posição do cursor preservados.
    SqlEditor {
        title: String,
        content: String,
        file_path: Option<String>,
        connection_id: Option<Uuid>,
        cursor_line: usize,
        cursor_col: usize,
    },
}

/// Estado persistido da sessão de trabalho do usuário entre reinicializações.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionSnapshot {
    pub tabs: Vec<SavedTab>,
    pub active_tab: usize,
    pub selected_connection_id: Option<Uuid>,
    pub saved_at_unix: u64,
}
