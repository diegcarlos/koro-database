use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::query::{CellValue, ColumnInfo, QueryResultSet};

/// Direção de ordenação de uma coluna no servidor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortDirection {
    Asc,
    Desc,
}

impl SortDirection {
    /// Palavra-chave SQL correspondente.
    pub fn as_sql(self) -> &'static str {
        match self {
            Self::Asc => "ASC",
            Self::Desc => "DESC",
        }
    }
}

/// Especificação de ordenação aplicada no banco de dados.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortSpec {
    pub column: String,
    pub direction: SortDirection,
}

impl SortSpec {
    /// Alterna a ordenação para uma coluna (`ASC -> DESC -> None`).
    pub fn toggle_for_column(current: Option<&SortSpec>, column: &str) -> Option<Self> {
        match current {
            Some(spec) if spec.column == column && spec.direction == SortDirection::Asc => {
                Some(Self {
                    column: column.to_string(),
                    direction: SortDirection::Desc,
                })
            }
            Some(spec) if spec.column == column && spec.direction == SortDirection::Desc => None,
            _ => Some(Self {
                column: column.to_string(),
                direction: SortDirection::Asc,
            }),
        }
    }
}

/// Requisição de uma página de dados para uma tabela ou view no servidor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TablePageRequest {
    pub database: String,
    pub schema: String,
    pub table: String,
    pub page: usize,
    pub page_size: usize,
    pub sort: Option<SortSpec>,
    pub filter_where: String,
}

/// Resposta paginada retornada pelo driver.
#[derive(Debug, Clone, PartialEq)]
pub struct TablePageResult {
    pub request: TablePageRequest,
    pub primary_key_columns: Vec<String>,
    pub result: QueryResultSet,
    pub has_more: bool,
}

/// Alterações pendentes de uma sessão de edição no Data Grid.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PendingChanges {
    /// Edições de células em linhas originais `(row_index, col_index) -> novo_valor`.
    pub updated_cells: BTreeMap<(usize, usize), CellValue>,
    /// Novas linhas ainda não persistidas no banco.
    pub inserted_rows: Vec<Vec<CellValue>>,
    /// Índices de linhas originais marcadas para exclusão.
    pub deleted_rows: BTreeSet<usize>,
}

impl PendingChanges {
    /// Indica se não há nenhuma alteração pendente.
    pub fn is_empty(&self) -> bool {
        self.updated_cells.is_empty()
            && self.inserted_rows.is_empty()
            && self.deleted_rows.is_empty()
    }

    /// Número total de operações pendentes (células editadas + linhas inseridas + exclusões).
    pub fn total_count(&self) -> usize {
        self.updated_cells.len() + self.inserted_rows.len() + self.deleted_rows.len()
    }

    /// Registra edição em uma célula de linha original.
    pub fn stage_cell_edit(&mut self, row_index: usize, col_index: usize, value: CellValue) {
        self.updated_cells.insert((row_index, col_index), value);
    }

    /// Adiciona uma nova linha vazia (preenchida com `NULL`) para inserção.
    pub fn stage_insert_row(&mut self, column_count: usize) -> usize {
        self.inserted_rows.push(vec![CellValue::Null; column_count]);
        self.inserted_rows.len() - 1
    }

    /// Duplica os valores de uma linha existente como uma nova linha pendente.
    pub fn stage_duplicate_row(&mut self, row: Vec<CellValue>) -> usize {
        self.inserted_rows.push(row);
        self.inserted_rows.len() - 1
    }

    /// Alterna a marcação de exclusão para uma linha original.
    pub fn toggle_delete_row(&mut self, row_index: usize) {
        if !self.deleted_rows.remove(&row_index) {
            self.deleted_rows.insert(row_index);
        }
    }

    /// Descarta todas as alterações pendentes.
    pub fn discard_all(&mut self) {
        self.updated_cells.clear();
        self.inserted_rows.clear();
        self.deleted_rows.clear();
    }
}

/// Faz escape seguro de identificadores PostgreSQL usando aspas duplas.
pub fn quote_pg_ident(ident: &str) -> String {
    format!("\"{}\"", ident.replace('"', "\"\""))
}

/// Serializa um `CellValue` como literal SQL seguro para PostgreSQL.
pub fn format_sql_literal(value: &CellValue) -> String {
    match value {
        CellValue::Null => "NULL".to_string(),
        CellValue::Bool(v) => v.to_string(),
        CellValue::Int(v) => v.to_string(),
        CellValue::Float(v) => v.to_string(),
        CellValue::Text(v) => format!("'{}'", v.replace('\'', "''")),
    }
}

/// Constrói instruções SQL transacionais (`DELETE`, `UPDATE`, `INSERT`) a partir
/// das alterações pendentes. Recusa `UPDATE`/`DELETE` quando a tabela não tem PK.
pub fn build_postgres_mutations(
    schema: &str,
    table: &str,
    columns: &[ColumnInfo],
    pk_columns: &[String],
    original_rows: &[Vec<CellValue>],
    pending: &PendingChanges,
) -> Result<Vec<String>, CoreError> {
    let qualified = format!("{}.{}", quote_pg_ident(schema), quote_pg_ident(table));
    let mut statements = Vec::new();

    // Coleta linhas com edições agrupadas por row_index
    let mut edits_by_row: BTreeMap<usize, Vec<(usize, &CellValue)>> = BTreeMap::new();
    for ((row_idx, col_idx), value) in &pending.updated_cells {
        if !pending.deleted_rows.contains(row_idx) {
            edits_by_row
                .entry(*row_idx)
                .or_default()
                .push((*col_idx, value));
        }
    }

    let needs_pk = !pending.deleted_rows.is_empty() || !edits_by_row.is_empty();
    let pk_indices: Vec<(String, usize)> = if needs_pk {
        if pk_columns.is_empty() {
            return Err(CoreError::Validation(
                "Edição e exclusão exigem uma chave primária (PRIMARY KEY) na tabela.".into(),
            ));
        }
        let mut pairs = Vec::with_capacity(pk_columns.len());
        for pk_name in pk_columns {
            let idx = columns
                .iter()
                .position(|c| &c.name == pk_name)
                .ok_or_else(|| {
                    CoreError::Validation(format!(
                        "Coluna de chave primária '{pk_name}' não está presente no resultado."
                    ))
                })?;
            pairs.push((pk_name.clone(), idx));
        }
        pairs
    } else {
        Vec::new()
    };

    let build_where = |row: &[CellValue]| -> Result<String, CoreError> {
        let mut parts = Vec::with_capacity(pk_indices.len());
        for (pk_name, idx) in &pk_indices {
            let val = row.get(*idx).ok_or_else(|| {
                CoreError::Validation(format!("Valor da PK '{pk_name}' ausente na linha."))
            })?;
            if val.is_null() {
                parts.push(format!("{} IS NULL", quote_pg_ident(pk_name)));
            } else {
                parts.push(format!(
                    "{} = {}",
                    quote_pg_ident(pk_name),
                    format_sql_literal(val)
                ));
            }
        }
        Ok(parts.join(" AND "))
    };

    // DELETE
    for row_idx in &pending.deleted_rows {
        let row = original_rows.get(*row_idx).ok_or_else(|| {
            CoreError::Validation(format!("Linha {row_idx} não encontrada para exclusão."))
        })?;
        statements.push(format!(
            "DELETE FROM {qualified} WHERE {}",
            build_where(row)?
        ));
    }

    // UPDATE
    for (row_idx, edits) in edits_by_row {
        let row = original_rows.get(row_idx).ok_or_else(|| {
            CoreError::Validation(format!("Linha {row_idx} não encontrada para atualização."))
        })?;
        let mut sets = Vec::with_capacity(edits.len());
        for (col_idx, value) in edits {
            let col = columns.get(col_idx).ok_or_else(|| {
                CoreError::Validation(format!("Coluna {col_idx} inválida para atualização."))
            })?;
            sets.push(format!(
                "{} = {}",
                quote_pg_ident(&col.name),
                format_sql_literal(value)
            ));
        }
        statements.push(format!(
            "UPDATE {qualified} SET {} WHERE {}",
            sets.join(", "),
            build_where(row)?
        ));
    }

    // INSERT
    for new_row in &pending.inserted_rows {
        let col_list: Vec<String> = columns.iter().map(|c| quote_pg_ident(&c.name)).collect();
        let val_list: Vec<String> = columns
            .iter()
            .enumerate()
            .map(|(idx, _)| {
                let v = new_row.get(idx).unwrap_or(&CellValue::Null);
                format_sql_literal(v)
            })
            .collect();
        statements.push(format!(
            "INSERT INTO {qualified} ({}) VALUES ({})",
            col_list.join(", "),
            val_list.join(", ")
        ));
    }

    Ok(statements)
}

/// Formata uma linha (com cabeçalho) em CSV RFC 4180.
pub fn format_row_as_csv(columns: &[ColumnInfo], row: &[CellValue]) -> String {
    let header = columns
        .iter()
        .map(|c| escape_csv_field(&c.name))
        .collect::<Vec<_>>()
        .join(",");
    let values = columns
        .iter()
        .enumerate()
        .map(|(idx, _)| match row.get(idx) {
            Some(CellValue::Null) | None => String::new(),
            Some(v) => escape_csv_field(&v.display_text()),
        })
        .collect::<Vec<_>>()
        .join(",");
    format!("{header}\n{values}")
}

/// Formata uma linha como instrução SQL `INSERT INTO ... VALUES (...);`.
pub fn format_row_as_sql_insert(
    schema: &str,
    table: &str,
    columns: &[ColumnInfo],
    row: &[CellValue],
) -> String {
    let qualified = format!("{}.{}", quote_pg_ident(schema), quote_pg_ident(table));
    let cols = columns
        .iter()
        .map(|c| quote_pg_ident(&c.name))
        .collect::<Vec<_>>()
        .join(", ");
    let vals = columns
        .iter()
        .enumerate()
        .map(|(idx, _)| format_sql_literal(row.get(idx).unwrap_or(&CellValue::Null)))
        .collect::<Vec<_>>()
        .join(", ");
    format!("INSERT INTO {qualified} ({cols}) VALUES ({vals});")
}

fn escape_csv_field(field: &str) -> String {
    if field.contains(',') || field.contains('"') || field.contains('\n') || field.contains('\r') {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}
