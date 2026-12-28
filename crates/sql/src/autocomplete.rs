use std::collections::{BTreeMap, BTreeSet};

use crate::SqlDialect;
use crate::lexer::{known_functions, known_keywords};
use crate::splitter::statement_at_offset;

/// Categoria exibida em cada sugestão do popup de autocomplete.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CompletionKind {
    Table,
    Column,
    Schema,
    Function,
    Keyword,
    Snippet,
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
            Self::Snippet => "SNP",
        }
    }
}

/// Sugestão individual retornada pelo motor de autocomplete SQL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionItem {
    pub label: String,
    pub insert_text: String,
    pub kind: CompletionKind,
    pub detail: String,
}

impl CompletionItem {
    fn simple(label: impl Into<String>, kind: CompletionKind, detail: impl Into<String>) -> Self {
        let label = label.into();
        Self {
            insert_text: label.clone(),
            label,
            kind,
            detail: detail.into(),
        }
    }

    fn snippet(
        label: impl Into<String>,
        insert_text: impl Into<String>,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            label: label.into(),
            insert_text: insert_text.into(),
            kind: CompletionKind::Snippet,
            detail: detail.into(),
        }
    }
}

/// Dicas de catálogo coletadas da árvore de metadados já carregada.
#[derive(Debug, Clone, Default)]
pub struct CatalogHints {
    pub schemas: Vec<String>,
    pub tables: Vec<String>,
    pub columns: Vec<(String, String)>,
    pub schema_tables: BTreeMap<String, Vec<String>>,
    pub table_columns: BTreeMap<String, Vec<(String, String)>>,
    pub functions: Vec<String>,
}

/// Indica se o autocomplete deve abrir automaticamente após o usuário digitar.
pub fn should_auto_trigger(sql: &str, byte_offset: usize) -> bool {
    let clamped = byte_offset.min(sql.len());
    let before = &sql[..clamped];
    if is_inside_string_or_line_comment(before) {
        return false;
    }
    if before.ends_with('.') {
        return true;
    }
    // Ao abrir aspas de identificador (`FROM "` ou `"schema"."`), lista objetos imediatamente.
    if before.ends_with('"') {
        let without_quote = before[..before.len() - 1].trim_end();
        if without_quote.ends_with('.') {
            return true;
        }
        if let Some(word) = previous_word(without_quote) {
            return matches!(
                word.as_str(),
                "FROM"
                    | "JOIN"
                    | "INTO"
                    | "UPDATE"
                    | "TABLE"
                    | "TRUNCATE"
                    | "SELECT"
                    | "WHERE"
                    | "AND"
                    | "OR"
                    | "ON"
                    | "SET"
                    | "HAVING"
                    | "BY"
            );
        }
    }
    !extract_prefix(before).is_empty()
}

/// Sugere itens com dialeto genérico (compatibilidade).
pub fn suggest_completions(
    sql: &str,
    byte_offset: usize,
    catalog: &CatalogHints,
) -> Vec<CompletionItem> {
    suggest_completions_for_dialect(sql, byte_offset, catalog, SqlDialect::Generic)
}

/// Sugere keywords, snippets, funções, schemas, tabelas e colunas com base no
/// contexto sintático, aliases da query atual e dialeto do banco conectado.
pub fn suggest_completions_for_dialect(
    sql: &str,
    byte_offset: usize,
    catalog: &CatalogHints,
    dialect: SqlDialect,
) -> Vec<CompletionItem> {
    let clamped = byte_offset.min(sql.len());
    let before = &sql[..clamped];
    if is_inside_string_or_line_comment(before) {
        return Vec::new();
    }

    let prefix = extract_prefix(before);
    let prefix_lower = prefix.to_ascii_lowercase();
    let before_prefix = &before[..before.len() - prefix.len()];

    let stmt_text = statement_at_offset(sql, clamped)
        .map(|s| s.text)
        .unwrap_or_else(|| sql.to_string());
    let aliases = extract_table_aliases(&stmt_text);
    let referenced_tables = extract_referenced_tables(&stmt_text);

    // 1. Qualificação com ponto: `schema.`, `tabela.` ou `alias.`
    if let Some(qualifier) = extract_dot_qualifier(before_prefix) {
        let qual_lower = qualifier.to_ascii_lowercase();
        let mut scoped = Vec::new();

        if let Some(tables) = catalog.schema_tables.get(&qual_lower) {
            for t in tables {
                scoped.push(CompletionItem::simple(
                    t.clone(),
                    CompletionKind::Table,
                    format!("{qualifier} · Tabela"),
                ));
            }
        }

        let target_table = aliases
            .get(&qual_lower)
            .cloned()
            .unwrap_or_else(|| qual_lower.clone());
        if let Some(cols) = catalog.table_columns.get(&target_table) {
            for (c, ty) in cols {
                scoped.push(CompletionItem::simple(
                    c.clone(),
                    CompletionKind::Column,
                    format!("{target_table} · {ty}"),
                ));
            }
        }

        return rank_and_dedup(scoped, &prefix_lower, 14);
    }

    // 2. Contexto sintático pela palavra imediatamente anterior
    let prev_word = previous_word(before_prefix);
    let context = classify_context(prev_word.as_deref(), before_prefix);

    let mut candidates = Vec::new();
    let push_tables = |out: &mut Vec<CompletionItem>| {
        for table in &catalog.tables {
            out.push(CompletionItem::simple(
                table.clone(),
                CompletionKind::Table,
                "Tabela",
            ));
        }
    };
    let push_schemas = |out: &mut Vec<CompletionItem>| {
        for schema in &catalog.schemas {
            out.push(CompletionItem::simple(
                schema.clone(),
                CompletionKind::Schema,
                "Schema",
            ));
        }
    };
    let push_columns = |out: &mut Vec<CompletionItem>| {
        for tbl in &referenced_tables {
            if let Some(cols) = catalog.table_columns.get(tbl) {
                for (c, ty) in cols {
                    out.push(CompletionItem::simple(
                        c.clone(),
                        CompletionKind::Column,
                        format!("{tbl} · {ty}"),
                    ));
                }
            }
        }
        for (c, ty) in &catalog.columns {
            out.push(CompletionItem::simple(
                c.clone(),
                CompletionKind::Column,
                ty.clone(),
            ));
        }
    };
    let push_functions = |out: &mut Vec<CompletionItem>| {
        for func in &catalog.functions {
            out.push(CompletionItem::simple(
                format!("{func}()"),
                CompletionKind::Function,
                format!("{} · Função", dialect.label()),
            ));
        }
        for func in dialect_functions(dialect) {
            out.push(CompletionItem::simple(
                format!("{func}()"),
                CompletionKind::Function,
                format!("{} · Função", dialect.label()),
            ));
        }
        for func in known_functions() {
            out.push(CompletionItem::simple(
                format!("{func}()"),
                CompletionKind::Function,
                "Função SQL",
            ));
        }
    };
    let push_keywords = |out: &mut Vec<CompletionItem>| {
        for kw in dialect_keywords(dialect) {
            out.push(CompletionItem::simple(
                (*kw).to_string(),
                CompletionKind::Keyword,
                format!("{} · Keyword", dialect.label()),
            ));
        }
        for kw in known_keywords() {
            out.push(CompletionItem::simple(
                (*kw).to_string(),
                CompletionKind::Keyword,
                "Keyword",
            ));
        }
    };
    let push_snippets = |out: &mut Vec<CompletionItem>| {
        for (label, insert, detail) in dialect_snippets(dialect) {
            out.push(CompletionItem::snippet(*label, *insert, *detail));
        }
    };

    match context {
        SqlContext::Table => {
            push_tables(&mut candidates);
            push_schemas(&mut candidates);
        }
        SqlContext::ColumnOrExpr => {
            push_columns(&mut candidates);
            push_functions(&mut candidates);
            for kw in [
                "AS", "DISTINCT", "FROM", "WHERE", "AND", "OR", "ASC", "DESC", "CASE", "WHEN",
                "THEN", "ELSE", "END", "IS", "NOT", "NULL", "IN", "LIKE",
            ] {
                candidates.push(CompletionItem::simple(
                    kw,
                    CompletionKind::Keyword,
                    "Keyword",
                ));
            }
            if dialect == SqlDialect::PostgreSql {
                candidates.push(CompletionItem::simple(
                    "ILIKE",
                    CompletionKind::Keyword,
                    "PostgreSQL · Keyword",
                ));
            }
        }
        SqlContext::General => {
            push_snippets(&mut candidates);
            push_tables(&mut candidates);
            push_columns(&mut candidates);
            push_schemas(&mut candidates);
            push_keywords(&mut candidates);
            push_functions(&mut candidates);
        }
    }

    rank_and_dedup(candidates, &prefix_lower, 14)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SqlContext {
    Table,
    ColumnOrExpr,
    General,
}

fn classify_context(prev_word: Option<&str>, before_prefix: &str) -> SqlContext {
    let trimmed = before_prefix.trim_end();
    if let Some(word) = prev_word {
        match word {
            "FROM" | "JOIN" | "INTO" | "UPDATE" | "TABLE" | "TRUNCATE" | "DESC" => {
                return SqlContext::Table;
            }
            "SELECT" | "WHERE" | "AND" | "OR" | "ON" | "SET" | "HAVING" | "BY" | "WHEN"
            | "THEN" | "ELSE" | "VALUES" | "RETURNING" | "DISTINCT" => {
                return SqlContext::ColumnOrExpr;
            }
            _ => {}
        }
    }
    if trimmed.ends_with(',') || trimmed.ends_with('=') || trimmed.ends_with('(') {
        return SqlContext::ColumnOrExpr;
    }
    SqlContext::General
}

fn rank_and_dedup(
    candidates: Vec<CompletionItem>,
    prefix_lower: &str,
    limit: usize,
) -> Vec<CompletionItem> {
    let mut prefix_hits = Vec::new();
    let mut contains_hits = Vec::new();
    let mut seen: BTreeSet<(CompletionKind, String)> = BTreeSet::new();

    for item in candidates {
        let key = (item.kind, item.label.to_ascii_lowercase());
        if seen.contains(&key) {
            continue;
        }
        let cand_lower = item.label.to_ascii_lowercase();
        let matches_prefix = prefix_lower.is_empty() || cand_lower.starts_with(prefix_lower);
        let matches_contains = !prefix_lower.is_empty() && cand_lower.contains(prefix_lower);
        if matches_prefix {
            seen.insert(key);
            prefix_hits.push(item);
        } else if matches_contains {
            seen.insert(key);
            contains_hits.push(item);
        }
    }

    prefix_hits.extend(contains_hits);
    prefix_hits.truncate(limit);
    prefix_hits
}

/// Extrai o identificador parcial imediatamente antes do cursor.
pub fn extract_prefix(before_cursor: &str) -> &str {
    let mut start = before_cursor.len();
    for (idx, ch) in before_cursor.char_indices().rev() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '$' {
            start = idx;
        } else {
            break;
        }
    }
    &before_cursor[start..]
}

fn strip_ident_quotes_end(s: &str) -> &str {
    s.trim_end_matches(|c: char| c == '"' || c == '`' || c == '[' || c == ']')
}

fn extract_dot_qualifier(before_prefix: &str) -> Option<&str> {
    let trimmed = strip_ident_quotes_end(before_prefix);
    let without_dot = trimmed.strip_suffix('.')?;
    let clean = strip_ident_quotes_end(without_dot);
    let qual = extract_prefix(clean);
    if qual.is_empty() { None } else { Some(qual) }
}

fn previous_word(before_prefix: &str) -> Option<String> {
    let trimmed = strip_ident_quotes_end(before_prefix.trim_end()).trim_end();
    if trimmed.is_empty() {
        return None;
    }
    let word = extract_prefix(trimmed);
    if word.is_empty() {
        None
    } else {
        Some(word.to_ascii_uppercase())
    }
}

fn clean_ident_token(raw: &str) -> String {
    let unquoted = raw.trim_matches(|c: char| c == '"' || c == '`' || c == '[' || c == ']');
    let last = unquoted.rsplit('.').next().unwrap_or(unquoted);
    last.trim_matches(|c: char| c == '"' || c == '`' || c == '[' || c == ']')
        .to_ascii_lowercase()
}

fn extract_table_aliases(sql: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let tokens: Vec<&str> = sql
        .split(|c: char| c.is_whitespace() || c == ',' || c == ';' || c == '(' || c == ')')
        .filter(|s| !s.is_empty())
        .collect();
    let reserved = [
        "WHERE", "ON", "JOIN", "LEFT", "RIGHT", "INNER", "OUTER", "FULL", "CROSS", "GROUP",
        "ORDER", "HAVING", "LIMIT", "OFFSET", "UNION", "SET", "VALUES", "INTO", "SELECT", "FETCH",
        "FOR",
    ];
    let mut i = 0;
    while i + 1 < tokens.len() {
        let kw = tokens[i].to_ascii_uppercase();
        if kw == "FROM" || kw == "JOIN" || kw == "UPDATE" {
            let tbl_name = clean_ident_token(tokens[i + 1]);
            let mut alias_idx = i + 2;
            if alias_idx < tokens.len() && tokens[alias_idx].eq_ignore_ascii_case("AS") {
                alias_idx += 1;
            }
            if alias_idx < tokens.len() {
                let cand = tokens[alias_idx]
                    .trim_matches(|c: char| c == '"' || c == '`' || c == '[' || c == ']');
                let upper = cand.to_ascii_uppercase();
                if !reserved.contains(&upper.as_str())
                    && cand.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    map.insert(cand.to_ascii_lowercase(), tbl_name);
                }
            }
        }
        i += 1;
    }
    map
}

fn extract_referenced_tables(sql: &str) -> Vec<String> {
    let mut out = Vec::new();
    let tokens: Vec<&str> = sql
        .split(|c: char| c.is_whitespace() || c == ',' || c == ';' || c == '(' || c == ')')
        .filter(|s| !s.is_empty())
        .collect();
    let mut i = 0;
    while i + 1 < tokens.len() {
        let kw = tokens[i].to_ascii_uppercase();
        if kw == "FROM" || kw == "JOIN" || kw == "UPDATE" || kw == "INTO" {
            let name = clean_ident_token(tokens[i + 1]);
            if !name.is_empty() && !out.contains(&name) {
                out.push(name);
            }
        }
        i += 1;
    }
    out
}

fn is_inside_string_or_line_comment(before: &str) -> bool {
    let mut in_single = false;
    let mut in_comment = false;
    let mut chars = before.chars().peekable();
    while let Some(ch) = chars.next() {
        if in_comment {
            if ch == '\n' {
                in_comment = false;
            }
            continue;
        }
        if !in_single && ch == '-' && chars.peek() == Some(&'-') {
            chars.next();
            in_comment = true;
            continue;
        }
        if ch == '\'' {
            if in_single && chars.peek() == Some(&'\'') {
                chars.next();
            } else {
                in_single = !in_single;
            }
        }
    }
    in_single || in_comment
}

fn dialect_keywords(dialect: SqlDialect) -> &'static [&'static str] {
    match dialect {
        SqlDialect::PostgreSql => &[
            "ILIKE",
            "RETURNING",
            "JSONB",
            "SERIAL",
            "BIGSERIAL",
            "EXPLAIN ANALYZE",
            "CONFLICT",
            "DO NOTHING",
            "LATERAL",
            "FILTER",
            "MATERIALIZED",
        ],
        SqlDialect::MySql => &[
            "AUTO_INCREMENT",
            "SHOW TABLES",
            "SHOW DATABASES",
            "DESCRIBE",
            "ENGINE",
            "USE",
            "IF EXISTS",
            "ON DUPLICATE KEY",
            "REPLACE INTO",
        ],
        SqlDialect::Sqlite => &[
            "PRAGMA",
            "AUTOINCREMENT",
            "WITHOUT ROWID",
            "VACUUM",
            "ATTACH",
            "INDEXED BY",
            "EXPLAIN QUERY PLAN",
        ],
        SqlDialect::Firebird => &[
            "FIRST",
            "SKIP",
            "RETURNING",
            "ROWS",
            "GENERATOR",
            "SEQUENCE",
            "EXECUTE BLOCK",
            "RDB$DATABASE",
            "GEN_ID",
        ],
        SqlDialect::SqlServer => &[
            "TOP",
            "NOLOCK",
            "OUTPUT",
            "IDENTITY",
            "NVARCHAR",
            "GO",
            "FETCH NEXT",
            "ROWS ONLY",
            "MERGE",
            "OUTER APPLY",
            "CROSS APPLY",
        ],
        SqlDialect::Oracle => &[
            "ROWNUM",
            "DUAL",
            "SYSDATE",
            "FETCH FIRST",
            "ROWS ONLY",
            "MERGE",
            "MINUS",
            "CONNECT BY",
            "START WITH",
            "NVL",
            "EXPLAIN PLAN FOR",
        ],
        SqlDialect::Generic => &[],
    }
}

fn dialect_functions(dialect: SqlDialect) -> &'static [&'static str] {
    match dialect {
        SqlDialect::PostgreSql => &[
            "DATE_TRUNC",
            "TO_CHAR",
            "STRING_AGG",
            "JSONB_BUILD_OBJECT",
            "UNNEST",
            "GENERATE_SERIES",
            "AGE",
            "REGEXP_REPLACE",
        ],
        SqlDialect::MySql => &[
            "IFNULL",
            "GROUP_CONCAT",
            "DATE_FORMAT",
            "NOW",
            "CURDATE",
            "LAST_INSERT_ID",
            "JSON_EXTRACT",
        ],
        SqlDialect::Sqlite => &[
            "IFNULL",
            "TYPEOF",
            "STRFTIME",
            "LAST_INSERT_ROWID",
            "PRINTF",
            "GROUP_CONCAT",
        ],
        SqlDialect::Firebird => &[
            "GEN_ID",
            "LIST",
            "DATEADD",
            "DATEDIFF",
            "EXTRACT",
            "RDB$GET_CONTEXT",
        ],
        SqlDialect::SqlServer => &[
            "GETDATE",
            "SYSDATETIME",
            "ISNULL",
            "DATEADD",
            "DATEDIFF",
            "NEWID",
            "FORMAT",
            "STRING_AGG",
        ],
        SqlDialect::Oracle => &[
            "NVL",
            "NVL2",
            "DECODE",
            "TO_DATE",
            "TO_CHAR",
            "LISTAGG",
            "TRUNC",
            "SYSTIMESTAMP",
        ],
        SqlDialect::Generic => &[],
    }
}

fn dialect_snippets(dialect: SqlDialect) -> &'static [(&'static str, &'static str, &'static str)] {
    match dialect {
        SqlDialect::Firebird => &[
            (
                "SELECT FIRST 100",
                "SELECT FIRST 100 * FROM ",
                "Firebird · Paginação",
            ),
            (
                "SELECT COUNT(*)",
                "SELECT COUNT(*) FROM ",
                "Contar registros",
            ),
            ("INSERT INTO", "INSERT INTO  () VALUES ();", "Inserir linha"),
            ("UPDATE SET", "UPDATE  SET  WHERE ;", "Atualizar linha"),
            ("DELETE FROM", "DELETE FROM  WHERE ;", "Excluir linha"),
        ],
        SqlDialect::SqlServer => &[
            (
                "SELECT TOP 100",
                "SELECT TOP 100 * FROM ",
                "SQL Server · Paginação",
            ),
            (
                "SELECT COUNT(*)",
                "SELECT COUNT(*) FROM ",
                "Contar registros",
            ),
            ("INSERT INTO", "INSERT INTO  () VALUES ();", "Inserir linha"),
            ("UPDATE SET", "UPDATE  SET  WHERE ;", "Atualizar linha"),
            ("DELETE FROM", "DELETE FROM  WHERE ;", "Excluir linha"),
        ],
        SqlDialect::Oracle => &[
            (
                "SELECT FETCH FIRST 100",
                "SELECT * FROM  FETCH FIRST 100 ROWS ONLY;",
                "Oracle · Paginação",
            ),
            (
                "SELECT SYSDATE FROM DUAL",
                "SELECT SYSDATE FROM DUAL;",
                "Oracle · Data atual",
            ),
            (
                "SELECT COUNT(*)",
                "SELECT COUNT(*) FROM ",
                "Contar registros",
            ),
            ("INSERT INTO", "INSERT INTO  () VALUES ();", "Inserir linha"),
            ("UPDATE SET", "UPDATE  SET  WHERE ;", "Atualizar linha"),
        ],
        _ => &[
            (
                "SELECT * FROM",
                "SELECT * FROM  LIMIT 100;",
                "Consultar registros",
            ),
            (
                "SELECT COUNT(*)",
                "SELECT COUNT(*) FROM ",
                "Contar registros",
            ),
            ("INSERT INTO", "INSERT INTO  () VALUES ();", "Inserir linha"),
            ("UPDATE SET", "UPDATE  SET  WHERE ;", "Atualizar linha"),
            ("DELETE FROM", "DELETE FROM  WHERE ;", "Excluir linha"),
        ],
    }
}
