use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::CoreError;
use crate::grid::{format_sql_literal, quote_pg_ident};
use crate::query::{CellValue, QueryResultSet};

// ---------------------------------------------------------------------------
// Execution Plans (EXPLAIN / EXPLAIN ANALYZE)
// ---------------------------------------------------------------------------

/// Nó individual na árvore de um plano de execução retornado pelo SGBD.
#[derive(Debug, Clone, PartialEq)]
pub struct ExecutionPlanNode {
    pub node_type: String,
    pub relation: Option<String>,
    pub alias: Option<String>,
    pub startup_cost: f64,
    pub total_cost: f64,
    pub plan_rows: f64,
    pub actual_time_ms: Option<f64>,
    pub actual_rows: Option<f64>,
    pub filter: Option<String>,
    pub index_cond: Option<String>,
    pub children: Vec<ExecutionPlanNode>,
}

/// Resultado estruturado de `EXPLAIN` / `EXPLAIN ANALYZE`.
#[derive(Debug, Clone, PartialEq)]
pub struct ExecutionPlan {
    pub sql: String,
    pub analyze: bool,
    pub planning_time_ms: Option<f64>,
    pub execution_time_ms: Option<f64>,
    pub root: Option<ExecutionPlanNode>,
    pub raw_json: String,
}

fn parse_pg_plan_node(value: &Value) -> Result<ExecutionPlanNode, CoreError> {
    let obj = value
        .as_object()
        .ok_or_else(|| CoreError::Metadata("Nó inválido no plano JSON do PostgreSQL.".into()))?;

    let node_type = obj
        .get("Node Type")
        .and_then(Value::as_str)
        .unwrap_or("Unknown")
        .to_string();
    let relation = obj
        .get("Relation Name")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let alias = obj
        .get("Alias")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let startup_cost = obj
        .get("Startup Cost")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let total_cost = obj.get("Total Cost").and_then(Value::as_f64).unwrap_or(0.0);
    let plan_rows = obj.get("Plan Rows").and_then(Value::as_f64).unwrap_or(0.0);
    let actual_time_ms = obj.get("Actual Total Time").and_then(Value::as_f64);
    let actual_rows = obj.get("Actual Rows").and_then(Value::as_f64);
    let filter = obj
        .get("Filter")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let index_cond = obj
        .get("Index Cond")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);

    let mut children = Vec::new();
    if let Some(plans) = obj.get("Plans").and_then(Value::as_array) {
        for child in plans {
            children.push(parse_pg_plan_node(child)?);
        }
    }

    Ok(ExecutionPlanNode {
        node_type,
        relation,
        alias,
        startup_cost,
        total_cost,
        plan_rows,
        actual_time_ms,
        actual_rows,
        filter,
        index_cond,
        children,
    })
}

/// Faz o parse do array JSON emitido por `EXPLAIN (FORMAT JSON)` no PostgreSQL.
pub fn parse_postgres_explain_json(
    sql: &str,
    analyze: bool,
    raw_json: &str,
) -> Result<ExecutionPlan, CoreError> {
    let parsed: Value = serde_json::from_str(raw_json)
        .map_err(|e| CoreError::Metadata(format!("Falha ao interpretar JSON do EXPLAIN: {e}")))?;

    let first = parsed
        .as_array()
        .and_then(|arr| arr.first())
        .and_then(Value::as_object)
        .ok_or_else(|| {
            CoreError::Metadata("Formato inesperado no retorno JSON do EXPLAIN.".into())
        })?;

    let planning_time_ms = first.get("Planning Time").and_then(Value::as_f64);
    let execution_time_ms = first.get("Execution Time").and_then(Value::as_f64);
    let root = match first.get("Plan") {
        Some(plan_val) => Some(parse_pg_plan_node(plan_val)?),
        None => None,
    };

    Ok(ExecutionPlan {
        sql: sql.to_string(),
        analyze,
        planning_time_ms,
        execution_time_ms,
        root,
        raw_json: raw_json.to_string(),
    })
}

// ---------------------------------------------------------------------------
// Monitoramento (Sessões, Locks e Estatísticas)
// ---------------------------------------------------------------------------

/// Sessão ativa retornada por ferramentas de monitoramento (ex.: `pg_stat_activity`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveSessionInfo {
    pub pid: i32,
    pub user: String,
    pub database: String,
    pub client_addr: String,
    pub state: String,
    pub wait_event: String,
    pub duration_ms: i64,
    pub query: String,
}

/// Lock observado no servidor (ex.: `pg_locks`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockInfo {
    pub pid: i32,
    pub lock_type: String,
    pub relation: String,
    pub mode: String,
    pub granted: bool,
    pub query: String,
}

/// Estatísticas agregadas de um database (ex.: `pg_stat_database`).
#[derive(Debug, Clone, PartialEq)]
pub struct DatabaseStatInfo {
    pub database: String,
    pub num_backends: i64,
    pub xact_commit: i64,
    pub xact_rollback: i64,
    pub blks_hit: i64,
    pub blks_read: i64,
    pub cache_hit_ratio: f64,
    pub size_bytes: i64,
}

/// Snapshot consolidado de monitoramento do servidor.
#[derive(Debug, Clone, PartialEq)]
pub struct MonitoringSnapshot {
    pub server_version: String,
    pub sessions: Vec<ActiveSessionInfo>,
    pub locks: Vec<LockInfo>,
    pub db_stats: Vec<DatabaseStatInfo>,
}

// ---------------------------------------------------------------------------
// ER Diagram
// ---------------------------------------------------------------------------

/// Coluna exibida em um card de tabela do diagrama ER.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErdColumnInfo {
    pub name: String,
    pub data_type: String,
    pub is_pk: bool,
    pub is_fk: bool,
    pub nullable: bool,
}

/// Nó visual representando uma tabela no diagrama ER.
#[derive(Debug, Clone, PartialEq)]
pub struct ErdTableNode {
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub columns: Vec<ErdColumnInfo>,
}

/// Relacionamento de chave estrangeira entre duas tabelas no diagrama ER.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErdRelation {
    pub name: String,
    pub source_table: String,
    pub source_column: String,
    pub target_table: String,
    pub target_column: String,
}

/// Estado completo de um diagrama entidade-relacionamento de um schema.
#[derive(Debug, Clone, PartialEq)]
pub struct ErdDiagram {
    pub database: String,
    pub schema: String,
    pub tables: Vec<ErdTableNode>,
    pub relations: Vec<ErdRelation>,
    pub zoom: f32,
    pub pan_x: f32,
    pub pan_y: f32,
}

/// Organiza as tabelas do diagrama ER em grade sem sobreposição,
/// posicionando primeiro as tabelas mais referenciadas por chaves estrangeiras.
pub fn auto_layout_erd(diagram: &mut ErdDiagram) {
    if diagram.tables.is_empty() {
        return;
    }

    let mut inbound_counts: BTreeMap<String, usize> = BTreeMap::new();
    for rel in &diagram.relations {
        *inbound_counts.entry(rel.target_table.clone()).or_insert(0) += 1;
    }

    diagram.tables.sort_by(|a, b| {
        let ca = inbound_counts.get(&a.name).copied().unwrap_or(0);
        let cb = inbound_counts.get(&b.name).copied().unwrap_or(0);
        cb.cmp(&ca).then_with(|| a.name.cmp(&b.name))
    });

    const CARD_WIDTH: f32 = 240.0;
    const GAP_X: f32 = 48.0;
    const GAP_Y: f32 = 40.0;
    const HEADER_H: f32 = 34.0;
    const ROW_H: f32 = 20.0;
    const START_X: f32 = 32.0;
    const START_Y: f32 = 32.0;

    let cols = (diagram.tables.len() as f32).sqrt().ceil().max(1.0) as usize;
    let mut row_max_height = 0.0_f32;
    let mut cur_y = START_Y;

    for (idx, table) in diagram.tables.iter_mut().enumerate() {
        let col_idx = idx % cols;
        if col_idx == 0 && idx > 0 {
            cur_y += row_max_height + GAP_Y;
            row_max_height = 0.0;
        }
        table.x = START_X + (col_idx as f32) * (CARD_WIDTH + GAP_X);
        table.y = cur_y;
        let est_height = HEADER_H + (table.columns.len().max(1) as f32) * ROW_H + 12.0;
        if est_height > row_max_height {
            row_max_height = est_height;
        }
    }
}

/// Sanitiza um identificador para uso seguro em blocos Mermaid `erDiagram`.
fn mermaid_ident(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        "obj".to_string()
    } else {
        out
    }
}

/// Exporta o diagrama ER atual em sintaxe Mermaid `erDiagram`.
pub fn export_erd_mermaid(diagram: &ErdDiagram) -> String {
    let mut out = String::from("erDiagram\n");
    for table in &diagram.tables {
        out.push_str(&format!("    {} {{\n", mermaid_ident(&table.name)));
        for col in &table.columns {
            let mut tags = Vec::new();
            if col.is_pk {
                tags.push("PK");
            }
            if col.is_fk {
                tags.push("FK");
            }
            let suffix = if tags.is_empty() {
                String::new()
            } else {
                format!(" {}", tags.join(","))
            };
            out.push_str(&format!(
                "        {} {}{}\n",
                mermaid_ident(&col.data_type),
                mermaid_ident(&col.name),
                suffix
            ));
        }
        out.push_str("    }\n");
    }
    for rel in &diagram.relations {
        out.push_str(&format!(
            "    {} }}o--|| {} : \"{} -> {}\"\n",
            mermaid_ident(&rel.source_table),
            mermaid_ident(&rel.target_table),
            rel.source_column,
            rel.target_column
        ));
    }
    out
}

// ---------------------------------------------------------------------------
// Data Transfer (Export / Import)
// ---------------------------------------------------------------------------

/// Formatos suportados pelo módulo de Data Transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransferFormat {
    Csv,
    Json,
    Sql,
    Xml,
    Txt,
}

impl TransferFormat {
    /// Lista ordenada de todos os formatos suportados.
    pub const ALL: &'static [TransferFormat] =
        &[Self::Csv, Self::Json, Self::Sql, Self::Xml, Self::Txt];

    /// Rótulo exibido na interface.
    pub fn label(self) -> &'static str {
        match self {
            Self::Csv => "CSV",
            Self::Json => "JSON",
            Self::Sql => "SQL",
            Self::Xml => "XML",
            Self::Txt => "TXT",
        }
    }

    /// Extensão de arquivo sugerida para o formato.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Json => "json",
            Self::Sql => "sql",
            Self::Xml => "xml",
            Self::Txt => "txt",
        }
    }
}

/// Direção da operação de transferência de dados.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferMode {
    Export,
    Import,
}

/// Opções de exportação para arquivo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferExportOptions {
    pub format: TransferFormat,
    pub delimiter: char,
    pub include_header: bool,
    pub null_repr: String,
    pub table_name: String,
}

/// Opções de importação a partir de arquivo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferImportOptions {
    pub format: TransferFormat,
    pub delimiter: char,
    pub has_header: bool,
    pub null_repr: String,
    pub batch_size: usize,
}

/// Relatório emitido após a conclusão de uma exportação ou importação.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferReport {
    pub mode: TransferMode,
    pub format: TransferFormat,
    pub rows_processed: usize,
    pub statements_executed: usize,
    pub elapsed_ms: u64,
    pub file_path: String,
}

fn escape_csv_field(value: &str, delimiter: char) -> String {
    if value.contains(delimiter)
        || value.contains('"')
        || value.contains('\n')
        || value.contains('\r')
    {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

fn escape_xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn xml_tag(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for (i, ch) in raw.chars().enumerate() {
        let valid = ch.is_ascii_alphanumeric() || ch == '_' || (i > 0 && (ch == '-' || ch == '.'));
        if valid {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() || out.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        format!("c_{out}")
    } else {
        out
    }
}

/// Serializa um `QueryResultSet` no formato solicitado (CSV, JSON, SQL, XML ou TXT).
pub fn export_result_set(result: &QueryResultSet, options: &TransferExportOptions) -> String {
    match options.format {
        TransferFormat::Csv => {
            let mut lines = Vec::with_capacity(result.rows.len() + 1);
            if options.include_header {
                let header = result
                    .columns
                    .iter()
                    .map(|c| escape_csv_field(&c.name, options.delimiter))
                    .collect::<Vec<_>>()
                    .join(&options.delimiter.to_string());
                lines.push(header);
            }
            for row in &result.rows {
                let line = row
                    .iter()
                    .map(|cell| {
                        let txt = if cell.is_null() {
                            options.null_repr.clone()
                        } else {
                            cell.display_text()
                        };
                        escape_csv_field(&txt, options.delimiter)
                    })
                    .collect::<Vec<_>>()
                    .join(&options.delimiter.to_string());
                lines.push(line);
            }
            lines.join("\n")
        }
        TransferFormat::Json => {
            let items: Vec<Value> = result
                .rows
                .iter()
                .map(|row| {
                    let mut map = serde_json::Map::new();
                    for (idx, col) in result.columns.iter().enumerate() {
                        let val = match row.get(idx).unwrap_or(&CellValue::Null) {
                            CellValue::Null => Value::Null,
                            CellValue::Bool(b) => Value::Bool(*b),
                            CellValue::Int(i) => Value::Number((*i).into()),
                            CellValue::Float(f) => serde_json::Number::from_f64(*f)
                                .map(Value::Number)
                                .unwrap_or(Value::Null),
                            CellValue::Text(v) => Value::String(v.clone()),
                        };
                        map.insert(col.name.clone(), val);
                    }
                    Value::Object(map)
                })
                .collect();
            serde_json::to_string_pretty(&items).unwrap_or_else(|_| "[]".to_string())
        }
        TransferFormat::Sql => {
            let table = if options.table_name.trim().is_empty() {
                "\"tabela\"".to_string()
            } else if let Some((s, t)) = options.table_name.split_once('.') {
                format!("{}.{}", quote_pg_ident(s.trim()), quote_pg_ident(t.trim()))
            } else {
                quote_pg_ident(options.table_name.trim())
            };
            let cols = result
                .columns
                .iter()
                .map(|c| quote_pg_ident(&c.name))
                .collect::<Vec<_>>()
                .join(", ");
            let mut stmts = Vec::with_capacity(result.rows.len());
            for row in &result.rows {
                let vals = row
                    .iter()
                    .map(format_sql_literal)
                    .collect::<Vec<_>>()
                    .join(", ");
                stmts.push(format!("INSERT INTO {table} ({cols}) VALUES ({vals});"));
            }
            stmts.join("\n")
        }
        TransferFormat::Xml => {
            let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<rows>\n");
            for row in &result.rows {
                out.push_str("  <row>\n");
                for (idx, col) in result.columns.iter().enumerate() {
                    let tag = xml_tag(&col.name);
                    let cell = row.get(idx).unwrap_or(&CellValue::Null);
                    if cell.is_null() {
                        out.push_str(&format!("    <{tag} null=\"true\"/>\n"));
                    } else {
                        out.push_str(&format!(
                            "    <{tag}>{}</{tag}>\n",
                            escape_xml(&cell.display_text())
                        ));
                    }
                }
                out.push_str("  </row>\n");
            }
            out.push_str("</rows>");
            out
        }
        TransferFormat::Txt => {
            let mut lines = Vec::with_capacity(result.rows.len() + 1);
            if options.include_header {
                let header = result
                    .columns
                    .iter()
                    .map(|c| c.name.as_str())
                    .collect::<Vec<_>>()
                    .join("\t");
                lines.push(header);
            }
            for row in &result.rows {
                let line = row
                    .iter()
                    .map(|cell| {
                        if cell.is_null() {
                            options.null_repr.clone()
                        } else {
                            cell.display_text()
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\t");
                lines.push(line);
            }
            lines.join("\n")
        }
    }
}

/// Faz o parse de conteúdo CSV respeitando aspas RFC 4180 (`""`) e delimitadores internos.
pub fn parse_csv_rows(
    content: &str,
    delimiter: char,
    has_header: bool,
) -> Result<(Vec<String>, Vec<Vec<String>>), CoreError> {
    let mut records: Vec<Vec<String>> = Vec::new();
    let mut current_row: Vec<String> = Vec::new();
    let mut current_field = String::new();
    let mut in_quotes = false;
    let mut chars = content.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    current_field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                current_field.push(ch);
            }
        } else if ch == '"' && current_field.is_empty() {
            in_quotes = true;
        } else if ch == delimiter {
            current_row.push(std::mem::take(&mut current_field));
        } else if ch == '\n' {
            current_row.push(std::mem::take(&mut current_field));
            if !(current_row.len() == 1 && current_row[0].is_empty()) {
                records.push(std::mem::take(&mut current_row));
            } else {
                current_row.clear();
            }
        } else if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            current_row.push(std::mem::take(&mut current_field));
            if !(current_row.len() == 1 && current_row[0].is_empty()) {
                records.push(std::mem::take(&mut current_row));
            } else {
                current_row.clear();
            }
        } else {
            current_field.push(ch);
        }
    }

    if in_quotes {
        return Err(CoreError::Validation(
            "Arquivo CSV malformado: aspas não fechadas.".into(),
        ));
    }

    if !current_field.is_empty() || !current_row.is_empty() {
        current_row.push(current_field);
        records.push(current_row);
    }

    if records.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }

    if has_header {
        let headers = records.remove(0);
        Ok((headers, records))
    } else {
        let max_cols = records.iter().map(Vec::len).max().unwrap_or(0);
        let headers = (0..max_cols).map(|i| format!("col_{}", i + 1)).collect();
        Ok((headers, records))
    }
}

/// Faz o parse de um array JSON de objetos para colunas e linhas textuais.
pub fn parse_json_rows(content: &str) -> Result<(Vec<String>, Vec<Vec<String>>), CoreError> {
    let value: Value = serde_json::from_str(content)
        .map_err(|e| CoreError::Validation(format!("JSON inválido para importação: {e}")))?;

    let arr = value.as_array().ok_or_else(|| {
        CoreError::Validation("O JSON de importação deve ser um array de objetos.".into())
    })?;

    let mut columns_set = BTreeSet::new();
    let mut columns = Vec::new();
    for item in arr {
        let obj = item
            .as_object()
            .ok_or_else(|| CoreError::Validation("Cada item do JSON deve ser um objeto.".into()))?;
        for key in obj.keys() {
            if columns_set.insert(key.clone()) {
                columns.push(key.clone());
            }
        }
    }

    let mut rows = Vec::with_capacity(arr.len());
    for item in arr {
        let obj = item.as_object().expect("validado acima");
        let row = columns
            .iter()
            .map(|col| match obj.get(col) {
                None | Some(Value::Null) => String::new(),
                Some(Value::String(s)) => s.clone(),
                Some(other) => other.to_string(),
            })
            .collect();
        rows.push(row);
    }

    Ok((columns, rows))
}

/// Constrói instruções `INSERT` em lotes transacionais para importação de dados.
pub fn build_import_insert_statements(
    schema: &str,
    table: &str,
    columns: &[String],
    rows: &[Vec<String>],
    null_repr: &str,
    batch_size: usize,
) -> Result<Vec<String>, CoreError> {
    if table.trim().is_empty() {
        return Err(CoreError::Validation(
            "Informe o nome da tabela de destino para importação.".into(),
        ));
    }
    if columns.is_empty() {
        return Err(CoreError::Validation(
            "Nenhuma coluna detectada para importação.".into(),
        ));
    }
    if rows.is_empty() {
        return Ok(Vec::new());
    }

    let fq_table = if schema.trim().is_empty() {
        quote_pg_ident(table.trim())
    } else {
        format!(
            "{}.{}",
            quote_pg_ident(schema.trim()),
            quote_pg_ident(table.trim())
        )
    };
    let col_list = columns
        .iter()
        .map(|c| quote_pg_ident(c.trim()))
        .collect::<Vec<_>>()
        .join(", ");
    let step = batch_size.max(1);
    let mut stmts = Vec::new();

    for chunk in rows.chunks(step) {
        let mut tuples = Vec::with_capacity(chunk.len());
        for row in chunk {
            let vals = (0..columns.len())
                .map(|idx| {
                    let raw = row.get(idx).map(String::as_str).unwrap_or("");
                    if raw == null_repr {
                        "NULL".to_string()
                    } else {
                        format_sql_literal(&CellValue::Text(raw.to_string()))
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            tuples.push(format!("({vals})"));
        }
        stmts.push(format!(
            "INSERT INTO {fq_table} ({col_list}) VALUES {};",
            tuples.join(", ")
        ));
    }

    Ok(stmts)
}

// ---------------------------------------------------------------------------
// Gerenciamento de Usuários, Roles e Permissões
// ---------------------------------------------------------------------------

/// Role/usuário listado em bancos com suporte a controle de acesso.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatabaseRole {
    pub name: String,
    pub is_superuser: bool,
    pub can_login: bool,
    pub can_create_db: bool,
    pub can_create_role: bool,
    pub member_of: Vec<String>,
}

/// Permissão concedida sobre um objeto de banco de dados.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectGrant {
    pub grantee: String,
    pub schema: String,
    pub object_name: String,
    pub privilege: String,
    pub is_grantable: bool,
}

/// Snapshot consolidado de roles e grants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RolesSnapshot {
    pub roles: Vec<DatabaseRole>,
    pub grants: Vec<ObjectGrant>,
}

/// Gera SQL `CREATE ROLE` para PostgreSQL com opções seguras.
pub fn generate_create_role_sql(
    name: &str,
    password: Option<&str>,
    login: bool,
    superuser: bool,
    createdb: bool,
) -> Result<String, CoreError> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(CoreError::Validation("Informe o nome da role.".into()));
    }
    let mut opts = Vec::new();
    opts.push(if login { "LOGIN" } else { "NOLOGIN" }.to_string());
    opts.push(
        if superuser {
            "SUPERUSER"
        } else {
            "NOSUPERUSER"
        }
        .to_string(),
    );
    opts.push(if createdb { "CREATEDB" } else { "NOCREATEDB" }.to_string());

    if let Some(pw) = password {
        if !pw.is_empty() {
            let escaped = pw.replace('\'', "''");
            opts.push(format!("PASSWORD '{escaped}'"));
        }
    }

    Ok(format!(
        "CREATE ROLE {} WITH {};",
        quote_pg_ident(trimmed),
        opts.join(" ")
    ))
}

/// Gera SQL `DROP ROLE` para PostgreSQL.
pub fn generate_drop_role_sql(name: &str) -> Result<String, CoreError> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(CoreError::Validation("Informe o nome da role.".into()));
    }
    Ok(format!("DROP ROLE {};", quote_pg_ident(trimmed)))
}

fn validate_privilege(privilege: &str) -> Result<String, CoreError> {
    let upper = privilege.trim().to_ascii_uppercase();
    let allowed = [
        "SELECT",
        "INSERT",
        "UPDATE",
        "DELETE",
        "TRUNCATE",
        "REFERENCES",
        "TRIGGER",
        "ALL",
    ];
    if !allowed.contains(&upper.as_str()) {
        return Err(CoreError::Validation(format!(
            "Privilégio inválido: '{privilege}'. Use SELECT, INSERT, UPDATE, DELETE ou ALL."
        )));
    }
    Ok(upper)
}

/// Gera SQL `GRANT` sobre tabela/view para PostgreSQL.
pub fn generate_grant_sql(
    privilege: &str,
    schema: &str,
    table: &str,
    role: &str,
) -> Result<String, CoreError> {
    let priv_sql = validate_privilege(privilege)?;
    let (s, t, r) = (schema.trim(), table.trim(), role.trim());
    if s.is_empty() || t.is_empty() || r.is_empty() {
        return Err(CoreError::Validation(
            "Schema, tabela e role são obrigatórios para GRANT.".into(),
        ));
    }
    Ok(format!(
        "GRANT {priv_sql} ON TABLE {}.{} TO {};",
        quote_pg_ident(s),
        quote_pg_ident(t),
        quote_pg_ident(r)
    ))
}

/// Gera SQL `REVOKE` sobre tabela/view para PostgreSQL.
pub fn generate_revoke_sql(
    privilege: &str,
    schema: &str,
    table: &str,
    role: &str,
) -> Result<String, CoreError> {
    let priv_sql = validate_privilege(privilege)?;
    let (s, t, r) = (schema.trim(), table.trim(), role.trim());
    if s.is_empty() || t.is_empty() || r.is_empty() {
        return Err(CoreError::Validation(
            "Schema, tabela e role são obrigatórios para REVOKE.".into(),
        ));
    }
    Ok(format!(
        "REVOKE {priv_sql} ON TABLE {}.{} FROM {};",
        quote_pg_ident(s),
        quote_pg_ident(t),
        quote_pg_ident(r)
    ))
}
