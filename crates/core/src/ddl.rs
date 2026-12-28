use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::grid::quote_pg_ident;

/// Especificação de uma coluna para criação ou alteração de tabela.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnSpec {
    pub name: String,
    pub data_type: String,
    pub not_null: bool,
    pub default_expr: Option<String>,
    pub primary_key: bool,
}

/// Especificação de chave estrangeira (`FOREIGN KEY`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForeignKeySpec {
    pub name: String,
    pub column: String,
    pub ref_schema: String,
    pub ref_table: String,
    pub ref_column: String,
}

/// Especificação de índice PostgreSQL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexSpec {
    pub name: String,
    pub columns: Vec<String>,
    pub unique: bool,
}

/// Especificação genérica de constraint (`UNIQUE`, `CHECK`, etc.).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConstraintSpec {
    pub name: String,
    pub kind: String,
    pub definition: String,
}

/// Estrutura completa de uma tabela (existente ou em criação).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableStructure {
    pub database: String,
    pub schema: String,
    pub table: String,
    pub is_new: bool,
    pub columns: Vec<ColumnSpec>,
    pub foreign_keys: Vec<ForeignKeySpec>,
    pub indexes: Vec<IndexSpec>,
    pub constraints: Vec<ConstraintSpec>,
}

impl TableStructure {
    /// Cria uma estrutura inicial para criação de nova tabela com coluna `id` padrão.
    pub fn new_empty(database: String, schema: String, table: String) -> Self {
        Self {
            database,
            schema,
            table,
            is_new: true,
            columns: vec![ColumnSpec {
                name: "id".to_string(),
                data_type: "bigserial".to_string(),
                not_null: true,
                default_expr: None,
                primary_key: true,
            }],
            foreign_keys: Vec::new(),
            indexes: Vec::new(),
            constraints: Vec::new(),
        }
    }
}

/// Gera instruções `CREATE TABLE` (e `CREATE INDEX` associados) para PostgreSQL.
pub fn generate_create_table_ddl(spec: &TableStructure) -> Result<Vec<String>, CoreError> {
    let table_name = spec.table.trim();
    if table_name.is_empty() {
        return Err(CoreError::Validation(
            "O nome da tabela é obrigatório.".into(),
        ));
    }
    if spec.columns.is_empty() {
        return Err(CoreError::Validation(
            "Adicione pelo menos uma coluna para criar a tabela.".into(),
        ));
    }

    let qualified = format!(
        "{}.{}",
        quote_pg_ident(&spec.schema),
        quote_pg_ident(table_name)
    );
    let mut defs = Vec::new();
    let mut pk_cols = Vec::new();

    for col in &spec.columns {
        if col.name.trim().is_empty() || col.data_type.trim().is_empty() {
            return Err(CoreError::Validation(
                "Todas as colunas devem ter nome e tipo de dado.".into(),
            ));
        }
        let mut line = format!(
            "{} {}",
            quote_pg_ident(col.name.trim()),
            col.data_type.trim()
        );
        if let Some(def) = &col.default_expr
            && !def.trim().is_empty()
        {
            line.push_str(&format!(" DEFAULT {}", def.trim()));
        }
        if col.not_null {
            line.push_str(" NOT NULL");
        }
        if col.primary_key {
            pk_cols.push(quote_pg_ident(col.name.trim()));
        }
        defs.push(line);
    }

    if !pk_cols.is_empty() {
        defs.push(format!("PRIMARY KEY ({})", pk_cols.join(", ")));
    }

    for fk in &spec.foreign_keys {
        defs.push(format!(
            "CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {}.{} ({})",
            quote_pg_ident(&fk.name),
            quote_pg_ident(&fk.column),
            quote_pg_ident(&fk.ref_schema),
            quote_pg_ident(&fk.ref_table),
            quote_pg_ident(&fk.ref_column),
        ));
    }

    let mut statements = vec![format!(
        "CREATE TABLE {qualified} (\n    {}\n)",
        defs.join(",\n    ")
    )];
    for idx in &spec.indexes {
        if !idx.name.trim().is_empty() && !idx.columns.is_empty() {
            let unique_kw = if idx.unique { "UNIQUE " } else { "" };
            let cols = idx
                .columns
                .iter()
                .map(|c| quote_pg_ident(c.trim()))
                .collect::<Vec<_>>()
                .join(", ");
            statements.push(format!(
                "CREATE {unique_kw}INDEX {} ON {qualified} ({cols})",
                quote_pg_ident(idx.name.trim())
            ));
        }
    }

    Ok(statements)
}

/// Compara a estrutura original com o rascunho e gera as instruções `ALTER TABLE`/`INDEX`.
///
/// Retorna `(statements, is_destructive)`. `is_destructive` é `true` sempre que
/// houver `DROP COLUMN`, `DROP INDEX`, `DROP CONSTRAINT` ou alteração de tipo.
pub fn generate_alter_table_ddl(
    original: &TableStructure,
    draft: &TableStructure,
) -> Result<(Vec<String>, bool), CoreError> {
    let qualified = format!(
        "{}.{}",
        quote_pg_ident(&original.schema),
        quote_pg_ident(&original.table)
    );
    let mut statements = Vec::new();
    let mut destructive = false;

    // Renomeação de tabela
    if draft.table.trim() != original.table && !draft.table.trim().is_empty() {
        statements.push(format!(
            "ALTER TABLE {qualified} RENAME TO {}",
            quote_pg_ident(draft.table.trim())
        ));
    }

    // Colunas removidas
    for orig_col in &original.columns {
        if !draft.columns.iter().any(|c| c.name == orig_col.name) {
            destructive = true;
            statements.push(format!(
                "ALTER TABLE {qualified} DROP COLUMN {}",
                quote_pg_ident(&orig_col.name)
            ));
        }
    }

    // Colunas adicionadas ou alteradas
    for draft_col in &draft.columns {
        if draft_col.name.trim().is_empty() || draft_col.data_type.trim().is_empty() {
            return Err(CoreError::Validation(
                "Todas as colunas devem ter nome e tipo de dado.".into(),
            ));
        }
        match original.columns.iter().find(|c| c.name == draft_col.name) {
            None => {
                let mut stmt = format!(
                    "ALTER TABLE {qualified} ADD COLUMN {} {}",
                    quote_pg_ident(&draft_col.name),
                    draft_col.data_type.trim()
                );
                if let Some(def) = &draft_col.default_expr
                    && !def.trim().is_empty()
                {
                    stmt.push_str(&format!(" DEFAULT {}", def.trim()));
                }
                if draft_col.not_null {
                    stmt.push_str(" NOT NULL");
                }
                statements.push(stmt);
            }
            Some(orig_col) => {
                let qcol = quote_pg_ident(&draft_col.name);
                if orig_col.data_type != draft_col.data_type {
                    destructive = true;
                    statements.push(format!(
                        "ALTER TABLE {qualified} ALTER COLUMN {qcol} TYPE {}",
                        draft_col.data_type.trim()
                    ));
                }
                if orig_col.not_null != draft_col.not_null {
                    let action = if draft_col.not_null { "SET" } else { "DROP" };
                    statements.push(format!(
                        "ALTER TABLE {qualified} ALTER COLUMN {qcol} {action} NOT NULL"
                    ));
                }
                if orig_col.default_expr != draft_col.default_expr {
                    match &draft_col.default_expr {
                        Some(expr) if !expr.trim().is_empty() => {
                            statements.push(format!(
                                "ALTER TABLE {qualified} ALTER COLUMN {qcol} SET DEFAULT {}",
                                expr.trim()
                            ));
                        }
                        _ => {
                            statements.push(format!(
                                "ALTER TABLE {qualified} ALTER COLUMN {qcol} DROP DEFAULT"
                            ));
                        }
                    }
                }
            }
        }
    }

    // Índices removidos
    for orig_idx in &original.indexes {
        if !draft.indexes.iter().any(|i| i.name == orig_idx.name) {
            destructive = true;
            statements.push(format!(
                "DROP INDEX {}.{}",
                quote_pg_ident(&original.schema),
                quote_pg_ident(&orig_idx.name)
            ));
        }
    }

    // Índices adicionados
    for draft_idx in &draft.indexes {
        if !original.indexes.iter().any(|i| i.name == draft_idx.name)
            && !draft_idx.name.trim().is_empty()
            && !draft_idx.columns.is_empty()
        {
            let unique_kw = if draft_idx.unique { "UNIQUE " } else { "" };
            let cols = draft_idx
                .columns
                .iter()
                .map(|c| quote_pg_ident(c.trim()))
                .collect::<Vec<_>>()
                .join(", ");
            statements.push(format!(
                "CREATE {unique_kw}INDEX {} ON {qualified} ({cols})",
                quote_pg_ident(draft_idx.name.trim())
            ));
        }
    }

    // Constraints removidas
    for orig_con in &original.constraints {
        if !draft.constraints.iter().any(|c| c.name == orig_con.name) {
            destructive = true;
            statements.push(format!(
                "ALTER TABLE {qualified} DROP CONSTRAINT {}",
                quote_pg_ident(&orig_con.name)
            ));
        }
    }

    Ok((statements, destructive))
}

/// Gera instrução `DROP TABLE` para o objeto informado.
pub fn generate_drop_table_ddl(schema: &str, table: &str) -> String {
    format!(
        "DROP TABLE {}.{}",
        quote_pg_ident(schema),
        quote_pg_ident(table)
    )
}
