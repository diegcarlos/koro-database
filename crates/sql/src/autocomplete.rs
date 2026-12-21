use crate::lexer::{known_functions, known_keywords};

/// Categoria exibida em cada sugestão do popup de autocomplete.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletionKind {
    Keyword,
    Function,
    Schema,
    Table,
    Column,
}

impl CompletionKind {
    /// Rótulo curto exibido ao lado da sugestão.
    pub fn label(self) -> &'static str {
        match self {
            Self::Keyword => "KW",
            Self::Function => "FN",
            Self::Schema => "SCH",
            Self::Table => "TBL",
            Self::Column => "COL",
        }
    }
}

/// Sugestão individual retornada pelo motor de autocomplete SQL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionItem {
    pub label: String,
    pub kind: CompletionKind,
    pub detail: String,
}

/// Dicas de catálogo coletadas da árvore de metadados já carregada.
#[derive(Debug, Clone, Default)]
pub struct CatalogHints {
    pub schemas: Vec<String>,
    pub tables: Vec<String>,
    pub columns: Vec<(String, String)>,
}

/// Sugere keywords, funções, schemas, tabelas e colunas com base no prefixo sob o cursor.
pub fn suggest_completions(
    sql: &str,
    byte_offset: usize,
    catalog: &CatalogHints,
) -> Vec<CompletionItem> {
    let clamped = byte_offset.min(sql.len());
    let prefix = extract_prefix(&sql[..clamped]).to_lowercase();
    let mut items = Vec::new();

    for table in &catalog.tables {
        if matches_prefix(table, &prefix) {
            items.push(CompletionItem {
                label: table.clone(),
                kind: CompletionKind::Table,
                detail: "Tabela".into(),
            });
        }
    }

    for (col, ty) in &catalog.columns {
        if matches_prefix(col, &prefix) {
            items.push(CompletionItem {
                label: col.clone(),
                kind: CompletionKind::Column,
                detail: ty.clone(),
            });
        }
    }

    for schema in &catalog.schemas {
        if matches_prefix(schema, &prefix) {
            items.push(CompletionItem {
                label: schema.clone(),
                kind: CompletionKind::Schema,
                detail: "Schema".into(),
            });
        }
    }

    for kw in known_keywords() {
        if matches_prefix(kw, &prefix) {
            items.push(CompletionItem {
                label: (*kw).to_string(),
                kind: CompletionKind::Keyword,
                detail: "Keyword".into(),
            });
        }
    }

    for func in known_functions() {
        if matches_prefix(func, &prefix) {
            items.push(CompletionItem {
                label: format!("{func}()"),
                kind: CompletionKind::Function,
                detail: "Função".into(),
            });
        }
    }

    items.truncate(16);
    items
}

/// Extrai o identificador parcial imediatamente antes do cursor.
pub fn extract_prefix(before_cursor: &str) -> &str {
    let mut start = before_cursor.len();
    for (idx, ch) in before_cursor.char_indices().rev() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            start = idx;
        } else {
            break;
        }
    }
    &before_cursor[start..]
}

fn matches_prefix(candidate: &str, prefix_lower: &str) -> bool {
    prefix_lower.is_empty() || candidate.to_lowercase().starts_with(prefix_lower)
}
