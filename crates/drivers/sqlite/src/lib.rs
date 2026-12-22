//! Driver SQLite embutido do KORO - Database Studio.
//!
//! Executa operações de leitura, introspecção, paginação, edição transacional,
//! DDL e plano de execução (`EXPLAIN QUERY PLAN`) via `rusqlite` em `spawn_blocking`,
//! evitando bloquear o runtime Tokio ou a thread de UI GPUI.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use async_trait::async_trait;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};
use rust_dbeaver_core::{
    CellValue, ColumnInfo, ColumnSpec, ConnectionProfile, ConnectionTestResult, CoreError,
    DatabaseCapabilities, DatabaseDriver, DatabaseSession, DriverKind, ErdColumnInfo, ErdDiagram,
    ErdRelation, ErdTableNode, ExecutionPlan, ExecutionPlanNode, ForeignKeySpec, IndexSpec,
    MetadataNode, MetadataNodeKind, MetadataPath, QueryResultSet, TablePageRequest,
    TablePageResult, TableStructure, auto_layout_erd,
};
use uuid::Uuid;

fn map_sqlite_err(err: rusqlite::Error) -> CoreError {
    CoreError::Connection(format!("SQLite: {err}"))
}

fn quote_sqlite_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn open_connection(path: &str) -> Result<Connection, CoreError> {
    let trimmed = path.trim();
    let conn = if trimmed == ":memory:" {
        Connection::open_in_memory()
    } else {
        Connection::open_with_flags(
            trimmed,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
        )
    }
    .map_err(map_sqlite_err)?;
    let _ = conn.execute_batch("PRAGMA foreign_keys = ON;");
    Ok(conn)
}

fn cell_from_value_ref(val: ValueRef<'_>) -> CellValue {
    match val {
        ValueRef::Null => CellValue::Null,
        ValueRef::Integer(i) => CellValue::Int(i),
        ValueRef::Real(f) => CellValue::Float(f),
        ValueRef::Text(bytes) => CellValue::Text(String::from_utf8_lossy(bytes).into_owned()),
        ValueRef::Blob(bytes) => CellValue::Text(format!("<BLOB {} bytes>", bytes.len())),
    }
}

fn run_query_sync(
    conn: &Connection,
    sql: &str,
    max_rows: usize,
) -> Result<QueryResultSet, CoreError> {
    let started = Instant::now();
    let trimmed = sql.trim();
    let upper = trimmed.to_ascii_uppercase();
    let returns_rows = upper.starts_with("SELECT")
        || upper.starts_with("WITH")
        || upper.starts_with("PRAGMA")
        || upper.starts_with("EXPLAIN")
        || upper.starts_with("VALUES");

    if !returns_rows {
        let affected = conn.execute(trimmed, []).map_err(map_sqlite_err)? as u64;
        return Ok(QueryResultSet {
            statement: trimmed.to_string(),
            columns: Vec::new(),
            rows: Vec::new(),
            rows_affected: Some(affected),
            elapsed_ms: started.elapsed().as_millis() as u64,
            truncated: false,
        });
    }

    let mut stmt = conn.prepare(trimmed).map_err(map_sqlite_err)?;
    let col_count = stmt.column_count();
    let columns: Vec<ColumnInfo> = (0..col_count)
        .map(|i| ColumnInfo {
            name: stmt.column_name(i).unwrap_or("?").to_string(),
            type_name: "sqlite".to_string(),
        })
        .collect();

    let mut rows = Vec::new();
    let mut truncated = false;
    let mut qrows = stmt.query([]).map_err(map_sqlite_err)?;
    while let Some(row) = qrows.next().map_err(map_sqlite_err)? {
        if rows.len() >= max_rows {
            truncated = true;
            break;
        }
        let mut cells = Vec::with_capacity(col_count);
        for idx in 0..col_count {
            let val = row.get_ref(idx).map_err(map_sqlite_err)?;
            cells.push(cell_from_value_ref(val));
        }
        rows.push(cells);
    }

    Ok(QueryResultSet {
        statement: trimmed.to_string(),
        columns,
        rows,
        rows_affected: None,
        elapsed_ms: started.elapsed().as_millis() as u64,
        truncated,
    })
}

fn fetch_pk_columns_sync(conn: &Connection, table: &str) -> Result<Vec<String>, CoreError> {
    let pragma = format!("PRAGMA table_info({})", quote_sqlite_ident(table));
    let mut stmt = conn.prepare(&pragma).map_err(map_sqlite_err)?;
    let mut pks: Vec<(i64, String)> = Vec::new();
    let mut rows = stmt.query([]).map_err(map_sqlite_err)?;
    while let Some(row) = rows.next().map_err(map_sqlite_err)? {
        let name: String = row.get(1).map_err(map_sqlite_err)?;
        let pk_pos: i64 = row.get(5).map_err(map_sqlite_err)?;
        if pk_pos > 0 {
            pks.push((pk_pos, name));
        }
    }
    pks.sort_by_key(|(pos, _)| *pos);
    Ok(pks.into_iter().map(|(_, name)| name).collect())
}

fn fetch_table_structure_sync(
    conn: &Connection,
    database: &str,
    schema: &str,
    table: &str,
) -> Result<TableStructure, CoreError> {
    let pragma = format!("PRAGMA table_info({})", quote_sqlite_ident(table));
    let mut stmt = conn.prepare(&pragma).map_err(map_sqlite_err)?;
    let mut columns = Vec::new();
    let mut rows = stmt.query([]).map_err(map_sqlite_err)?;
    while let Some(row) = rows.next().map_err(map_sqlite_err)? {
        let name: String = row.get(1).map_err(map_sqlite_err)?;
        let data_type: String = row.get(2).map_err(map_sqlite_err)?;
        let not_null: i64 = row.get(3).map_err(map_sqlite_err)?;
        let default_expr: Option<String> = row.get(4).map_err(map_sqlite_err)?;
        let pk: i64 = row.get(5).map_err(map_sqlite_err)?;
        columns.push(ColumnSpec {
            name,
            data_type: if data_type.is_empty() {
                "TEXT".into()
            } else {
                data_type
            },
            not_null: not_null != 0,
            default_expr,
            primary_key: pk > 0,
        });
    }

    let fk_pragma = format!("PRAGMA foreign_key_list({})", quote_sqlite_ident(table));
    let mut fk_stmt = conn.prepare(&fk_pragma).map_err(map_sqlite_err)?;
    let mut foreign_keys = Vec::new();
    let mut fk_rows = fk_stmt.query([]).map_err(map_sqlite_err)?;
    while let Some(row) = fk_rows.next().map_err(map_sqlite_err)? {
        let id: i64 = row.get(0).map_err(map_sqlite_err)?;
        let ref_table: String = row.get(2).map_err(map_sqlite_err)?;
        let from_col: String = row.get(3).map_err(map_sqlite_err)?;
        let to_col: String = row.get(4).map_err(map_sqlite_err)?;
        foreign_keys.push(ForeignKeySpec {
            name: format!("fk_{table}_{id}"),
            column: from_col,
            ref_schema: schema.to_string(),
            ref_table,
            ref_column: to_col,
        });
    }

    let idx_pragma = format!("PRAGMA index_list({})", quote_sqlite_ident(table));
    let mut idx_stmt = conn.prepare(&idx_pragma).map_err(map_sqlite_err)?;
    let mut indexes = Vec::new();
    let mut idx_rows = idx_stmt.query([]).map_err(map_sqlite_err)?;
    while let Some(row) = idx_rows.next().map_err(map_sqlite_err)? {
        let idx_name: String = row.get(1).map_err(map_sqlite_err)?;
        let unique: i64 = row.get(2).map_err(map_sqlite_err)?;
        let info_sql = format!("PRAGMA index_info({})", quote_sqlite_ident(&idx_name));
        let mut info_stmt = conn.prepare(&info_sql).map_err(map_sqlite_err)?;
        let mut cols = Vec::new();
        let mut info_rows = info_stmt.query([]).map_err(map_sqlite_err)?;
        while let Some(ir) = info_rows.next().map_err(map_sqlite_err)? {
            if let Some(col_name) = ir.get::<_, Option<String>>(2).map_err(map_sqlite_err)? {
                cols.push(col_name);
            }
        }
        indexes.push(IndexSpec {
            name: idx_name,
            columns: cols,
            unique: unique != 0,
        });
    }

    Ok(TableStructure {
        database: database.to_string(),
        schema: schema.to_string(),
        table: table.to_string(),
        is_new: false,
        columns,
        foreign_keys,
        indexes,
        constraints: Vec::new(),
    })
}

/// Sessão ativa contra um banco SQLite local ou em memória.
pub struct SqliteSession {
    profile: ConnectionProfile,
    server_version: String,
    conn: Arc<Mutex<Connection>>,
}

#[async_trait]
impl DatabaseSession for SqliteSession {
    fn profile_id(&self) -> Uuid {
        self.profile.id
    }

    fn server_version(&self) -> &str {
        &self.server_version
    }

    async fn ping(&self) -> Result<(), CoreError> {
        let conn = Arc::clone(&self.conn);
        tokio::task::spawn_blocking(move || {
            let guard = conn
                .lock()
                .map_err(|_| CoreError::Connection("Falha ao travar sessão SQLite.".into()))?;
            let _: i64 = guard
                .query_row("SELECT 1", [], |r| r.get(0))
                .map_err(map_sqlite_err)?;
            Ok(())
        })
        .await
        .map_err(|e| CoreError::Connection(format!("SQLite task error: {e}")))?
    }

    async fn list_children(&self, path: &MetadataPath) -> Result<Vec<MetadataNode>, CoreError> {
        let profile_id = self.profile.id;
        let path_cloned = path.clone();
        let conn = Arc::clone(&self.conn);

        tokio::task::spawn_blocking(move || {
            let guard = conn
                .lock()
                .map_err(|_| CoreError::Connection("Falha ao travar sessão SQLite.".into()))?;

            match path_cloned {
                MetadataPath::Connection => Ok(vec![MetadataNode::branch(
                    profile_id,
                    format!("{profile_id}:db:main"),
                    "main",
                    MetadataNodeKind::Database,
                    Some("main".into()),
                    Some("main".into()),
                    MetadataPath::Database {
                        database: "main".into(),
                    },
                )]),
                MetadataPath::Database { database } | MetadataPath::Schema { database, .. } => {
                    Ok(vec![
                        (MetadataNodeKind::Table, "Tables"),
                        (MetadataNodeKind::View, "Views"),
                        (MetadataNodeKind::Index, "Indexes"),
                        (MetadataNodeKind::Trigger, "Triggers"),
                    ]
                    .into_iter()
                    .map(|(kind, label)| {
                        MetadataNode::branch(
                            profile_id,
                            format!("{profile_id}:{database}:cat:{label}"),
                            label,
                            MetadataNodeKind::Folder,
                            Some(database.clone()),
                            Some("main".into()),
                            MetadataPath::Category {
                                database: database.clone(),
                                schema: "main".into(),
                                kind,
                            },
                        )
                    })
                    .collect())
                }
                MetadataPath::Category {
                    database,
                    schema,
                    kind,
                } => {
                    let obj_type = match kind {
                        MetadataNodeKind::Table => "table",
                        MetadataNodeKind::View => "view",
                        MetadataNodeKind::Index => "index",
                        MetadataNodeKind::Trigger => "trigger",
                        _ => return Ok(Vec::new()),
                    };
                    let mut stmt = guard
                        .prepare(
                            "SELECT name FROM sqlite_master
                             WHERE type = ?1 AND name NOT LIKE 'sqlite_%'
                             ORDER BY name ASC",
                        )
                        .map_err(map_sqlite_err)?;
                    let mut rows = stmt.query([obj_type]).map_err(map_sqlite_err)?;
                    let mut out = Vec::new();
                    while let Some(row) = rows.next().map_err(map_sqlite_err)? {
                        let name: String = row.get(0).map_err(map_sqlite_err)?;
                        if matches!(kind, MetadataNodeKind::Table | MetadataNodeKind::View) {
                            out.push(MetadataNode::branch(
                                profile_id,
                                format!("{profile_id}:{database}:{obj_type}:{name}"),
                                name.clone(),
                                kind,
                                Some(database.clone()),
                                Some(schema.clone()),
                                MetadataPath::Table {
                                    database: database.clone(),
                                    schema: schema.clone(),
                                    table: name,
                                },
                            ));
                        } else {
                            out.push(MetadataNode::leaf(
                                profile_id,
                                format!("{profile_id}:{database}:{obj_type}:{name}"),
                                name,
                                kind,
                                Some(database.clone()),
                                Some(schema.clone()),
                                None,
                            ));
                        }
                    }
                    Ok(out)
                }
                MetadataPath::Table {
                    database,
                    schema,
                    table,
                } => {
                    let spec = fetch_table_structure_sync(&guard, &database, &schema, &table)?;
                    let mut nodes = Vec::new();
                    for col in spec.columns {
                        let detail = if col.primary_key {
                            format!("{} PK", col.data_type)
                        } else {
                            col.data_type
                        };
                        nodes.push(MetadataNode::leaf(
                            profile_id,
                            format!("{profile_id}:{database}:col:{table}:{}", col.name),
                            col.name,
                            if col.primary_key {
                                MetadataNodeKind::PrimaryKey
                            } else {
                                MetadataNodeKind::Column
                            },
                            Some(database.clone()),
                            Some(schema.clone()),
                            Some(detail),
                        ));
                    }
                    for fk in spec.foreign_keys {
                        nodes.push(MetadataNode::leaf(
                            profile_id,
                            format!("{profile_id}:{database}:fk:{table}:{}", fk.name),
                            format!("{} -> {}.{}", fk.column, fk.ref_table, fk.ref_column),
                            MetadataNodeKind::ForeignKey,
                            Some(database.clone()),
                            Some(schema.clone()),
                            Some(fk.name),
                        ));
                    }
                    for idx in spec.indexes {
                        nodes.push(MetadataNode::leaf(
                            profile_id,
                            format!("{profile_id}:{database}:idx:{table}:{}", idx.name),
                            idx.name,
                            MetadataNodeKind::Index,
                            Some(database.clone()),
                            Some(schema.clone()),
                            Some(if idx.unique { "UNIQUE" } else { "INDEX" }.into()),
                        ));
                    }
                    Ok(nodes)
                }
                MetadataPath::ServerCategory { .. } | MetadataPath::Leaf => Ok(Vec::new()),
            }
        })
        .await
        .map_err(|e| CoreError::Connection(format!("SQLite task error: {e}")))?
    }

    async fn execute_query(&self, sql: &str, max_rows: usize) -> Result<QueryResultSet, CoreError> {
        let sql = sql.to_string();
        let conn = Arc::clone(&self.conn);
        tokio::task::spawn_blocking(move || {
            let guard = conn
                .lock()
                .map_err(|_| CoreError::Connection("Falha ao travar sessão SQLite.".into()))?;
            run_query_sync(&guard, &sql, max_rows)
        })
        .await
        .map_err(|e| CoreError::Connection(format!("SQLite task error: {e}")))?
    }

    async fn cancel_running(&self) -> Result<(), CoreError> {
        Ok(())
    }

    async fn fetch_table_page(
        &self,
        request: &TablePageRequest,
    ) -> Result<TablePageResult, CoreError> {
        let req = request.clone();
        let conn = Arc::clone(&self.conn);
        tokio::task::spawn_blocking(move || {
            let guard = conn
                .lock()
                .map_err(|_| CoreError::Connection("Falha ao travar sessão SQLite.".into()))?;
            let pk_columns = fetch_pk_columns_sync(&guard, &req.table)?;
            let page_size = req.page_size.max(1);
            let offset = req.page.saturating_mul(page_size);
            let mut sql = format!("SELECT * FROM {}", quote_sqlite_ident(&req.table));
            let filter = req.filter_where.trim();
            if !filter.is_empty() {
                sql.push_str(&format!(" WHERE {filter}"));
            }
            if let Some(sort) = &req.sort {
                sql.push_str(&format!(
                    " ORDER BY {} {}",
                    quote_sqlite_ident(&sort.column),
                    sort.direction.as_sql()
                ));
            }
            sql.push_str(&format!(" LIMIT {} OFFSET {}", page_size + 1, offset));

            let mut result = run_query_sync(&guard, &sql, page_size + 1)?;
            let has_more = result.rows.len() > page_size;
            if has_more {
                result.rows.truncate(page_size);
            }
            Ok(TablePageResult {
                request: req,
                primary_key_columns: pk_columns,
                result,
                has_more,
            })
        })
        .await
        .map_err(|e| CoreError::Connection(format!("SQLite task error: {e}")))?
    }

    async fn apply_table_changes(
        &self,
        _database: &str,
        statements: &[String],
    ) -> Result<u64, CoreError> {
        if statements.is_empty() {
            return Ok(0);
        }
        let stmts = statements.to_vec();
        let conn = Arc::clone(&self.conn);
        tokio::task::spawn_blocking(move || {
            let guard = conn
                .lock()
                .map_err(|_| CoreError::Connection("Falha ao travar sessão SQLite.".into()))?;
            guard.execute_batch("BEGIN").map_err(map_sqlite_err)?;
            let mut affected = 0u64;
            for stmt in &stmts {
                match guard.execute(stmt.as_str(), []) {
                    Ok(count) => affected += count as u64,
                    Err(err) => {
                        let _ = guard.execute_batch("ROLLBACK");
                        return Err(map_sqlite_err(err));
                    }
                }
            }
            guard.execute_batch("COMMIT").map_err(map_sqlite_err)?;
            Ok(affected)
        })
        .await
        .map_err(|e| CoreError::Connection(format!("SQLite task error: {e}")))?
    }

    async fn fetch_table_structure(
        &self,
        database: &str,
        schema: &str,
        table: &str,
    ) -> Result<TableStructure, CoreError> {
        let db = database.to_string();
        let sc = schema.to_string();
        let tbl = table.to_string();
        let conn = Arc::clone(&self.conn);
        tokio::task::spawn_blocking(move || {
            let guard = conn
                .lock()
                .map_err(|_| CoreError::Connection("Falha ao travar sessão SQLite.".into()))?;
            fetch_table_structure_sync(&guard, &db, &sc, &tbl)
        })
        .await
        .map_err(|e| CoreError::Connection(format!("SQLite task error: {e}")))?
    }

    async fn explain_query(&self, sql: &str, analyze: bool) -> Result<ExecutionPlan, CoreError> {
        let trimmed = sql.trim().trim_end_matches(';').trim().to_string();
        let conn = Arc::clone(&self.conn);
        tokio::task::spawn_blocking(move || {
            let guard = conn
                .lock()
                .map_err(|_| CoreError::Connection("Falha ao travar sessão SQLite.".into()))?;
            let explain_sql = format!("EXPLAIN QUERY PLAN {trimmed}");
            let mut stmt = guard.prepare(&explain_sql).map_err(map_sqlite_err)?;
            let mut rows = stmt.query([]).map_err(map_sqlite_err)?;
            let mut children = Vec::new();
            let mut raw_lines = Vec::new();
            while let Some(row) = rows.next().map_err(map_sqlite_err)? {
                let id: i64 = row.get(0).unwrap_or(0);
                let parent: i64 = row.get(1).unwrap_or(0);
                let detail: String = row.get(3).unwrap_or_default();
                raw_lines.push(format!("{id}|{parent}|{detail}"));
                children.push(ExecutionPlanNode {
                    node_type: detail,
                    relation: None,
                    alias: None,
                    startup_cost: 0.0,
                    total_cost: 1.0,
                    plan_rows: 0.0,
                    actual_time_ms: None,
                    actual_rows: None,
                    filter: None,
                    index_cond: None,
                    children: Vec::new(),
                });
            }
            let root = ExecutionPlanNode {
                node_type: "SQLite Query Plan".into(),
                relation: None,
                alias: None,
                startup_cost: 0.0,
                total_cost: children.len().max(1) as f64,
                plan_rows: 0.0,
                actual_time_ms: None,
                actual_rows: None,
                filter: None,
                index_cond: None,
                children,
            };
            Ok(ExecutionPlan {
                sql: trimmed,
                analyze,
                planning_time_ms: None,
                execution_time_ms: None,
                root: Some(root),
                raw_json: raw_lines.join("\n"),
            })
        })
        .await
        .map_err(|e| CoreError::Connection(format!("SQLite task error: {e}")))?
    }

    async fn fetch_schema_erd(
        &self,
        database: &str,
        schema: &str,
    ) -> Result<ErdDiagram, CoreError> {
        let db = database.to_string();
        let sc = schema.to_string();
        let conn = Arc::clone(&self.conn);
        tokio::task::spawn_blocking(move || {
            let guard = conn
                .lock()
                .map_err(|_| CoreError::Connection("Falha ao travar sessão SQLite.".into()))?;
            let mut stmt = guard
                .prepare(
                    "SELECT name FROM sqlite_master
                     WHERE type = 'table' AND name NOT LIKE 'sqlite_%'
                     ORDER BY name ASC",
                )
                .map_err(map_sqlite_err)?;
            let mut rows = stmt.query([]).map_err(map_sqlite_err)?;
            let mut table_names = Vec::new();
            while let Some(row) = rows.next().map_err(map_sqlite_err)? {
                table_names.push(row.get::<_, String>(0).map_err(map_sqlite_err)?);
            }

            let mut tables_map: BTreeMap<String, Vec<ErdColumnInfo>> = BTreeMap::new();
            let mut relations = Vec::new();
            let mut fk_set: BTreeSet<(String, String)> = BTreeSet::new();

            for tbl in &table_names {
                let spec = fetch_table_structure_sync(&guard, &db, &sc, tbl)?;
                for fk in spec.foreign_keys {
                    fk_set.insert((tbl.clone(), fk.column.clone()));
                    relations.push(ErdRelation {
                        name: fk.name,
                        source_table: tbl.clone(),
                        source_column: fk.column,
                        target_table: fk.ref_table,
                        target_column: fk.ref_column,
                    });
                }
                let cols = spec
                    .columns
                    .into_iter()
                    .map(|c| ErdColumnInfo {
                        is_fk: fk_set.contains(&(tbl.clone(), c.name.clone())),
                        name: c.name,
                        data_type: c.data_type,
                        is_pk: c.primary_key,
                        nullable: !c.not_null,
                    })
                    .collect();
                tables_map.insert(tbl.clone(), cols);
            }

            let tables = tables_map
                .into_iter()
                .map(|(name, columns)| ErdTableNode {
                    name,
                    x: 0.0,
                    y: 0.0,
                    columns,
                })
                .collect();

            let mut diagram = ErdDiagram {
                database: db,
                schema: sc,
                tables,
                relations,
                zoom: 1.0,
                pan_x: 0.0,
                pan_y: 0.0,
            };
            auto_layout_erd(&mut diagram);
            Ok(diagram)
        })
        .await
        .map_err(|e| CoreError::Connection(format!("SQLite task error: {e}")))?
    }

    async fn close(&self) -> Result<(), CoreError> {
        Ok(())
    }
}

/// Implementação do contrato `DatabaseDriver` para SQLite.
#[derive(Debug, Default)]
pub struct SqliteDriver;

#[async_trait]
impl DatabaseDriver for SqliteDriver {
    fn id(&self) -> &'static str {
        "sqlite"
    }

    fn kind(&self) -> DriverKind {
        DriverKind::Sqlite
    }

    fn display_name(&self) -> &'static str {
        "SQLite"
    }

    fn default_port(&self) -> Option<u16> {
        None
    }

    fn capabilities(&self) -> DatabaseCapabilities {
        DatabaseCapabilities {
            supports_transactions: true,
            supports_schemas: false,
            supports_procedures: false,
            supports_functions: false,
            supports_materialized_views: false,
            supports_explain_plan: true,
            supports_ssh_tunnel: false,
            supports_roles: false,
            supports_extensions: true,
        }
    }

    async fn test_connection(
        &self,
        profile: &ConnectionProfile,
        _password: Option<&str>,
    ) -> Result<ConnectionTestResult, CoreError> {
        profile.validate()?;
        let db_path = profile.database.clone();
        let started = Instant::now();
        let version = tokio::task::spawn_blocking(move || {
            let conn = open_connection(&db_path)?;
            let ver: String = conn
                .query_row("SELECT sqlite_version()", [], |r| r.get(0))
                .map_err(map_sqlite_err)?;
            Ok::<String, CoreError>(format!("SQLite {ver}"))
        })
        .await
        .map_err(|e| CoreError::Connection(format!("SQLite task error: {e}")))??;

        Ok(ConnectionTestResult {
            server_version: version,
            elapsed_ms: started.elapsed().as_millis() as u64,
        })
    }

    async fn connect(
        &self,
        profile: &ConnectionProfile,
        _password: Option<&str>,
    ) -> Result<Arc<dyn DatabaseSession>, CoreError> {
        profile.validate()?;
        let db_path = profile.database.clone();
        let (conn, version) = tokio::task::spawn_blocking(move || {
            let conn = open_connection(&db_path)?;
            let ver: String = conn
                .query_row("SELECT sqlite_version()", [], |r| r.get(0))
                .map_err(map_sqlite_err)?;
            Ok::<(Connection, String), CoreError>((conn, format!("SQLite {ver}")))
        })
        .await
        .map_err(|e| CoreError::Connection(format!("SQLite task error: {e}")))??;

        Ok(Arc::new(SqliteSession {
            profile: profile.clone(),
            server_version: version,
            conn: Arc::new(Mutex::new(conn)),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn sqlite_end_to_end_introspection_crud_explain_and_erd() {
        let dir = tempfile::tempdir().unwrap();
        let db_file = dir.path().join("test.db");

        let mut profile = ConnectionProfile::new_for_driver(DriverKind::Sqlite);
        profile.database = db_file.display().to_string();

        let driver = SqliteDriver;
        let test_res = driver.test_connection(&profile, None).await.unwrap();
        assert!(test_res.server_version.starts_with("SQLite "));

        let session = driver.connect(&profile, None).await.unwrap();
        session.ping().await.unwrap();

        session
            .execute_query(
                "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL)",
                10,
            )
            .await
            .unwrap();
        session
            .execute_query(
                "CREATE TABLE orders (id INTEGER PRIMARY KEY, user_id INTEGER REFERENCES users(id))",
                10,
            )
            .await
            .unwrap();

        let affected = session
            .apply_table_changes(
                "main",
                &[
                    "INSERT INTO users (id, name) VALUES (1, 'Ada')".into(),
                    "INSERT INTO users (id, name) VALUES (2, 'Grace')".into(),
                ],
            )
            .await
            .unwrap();
        assert_eq!(affected, 2);

        let page = session
            .fetch_table_page(&TablePageRequest {
                database: "main".into(),
                schema: "main".into(),
                table: "users".into(),
                page: 0,
                page_size: 10,
                sort: None,
                filter_where: String::new(),
            })
            .await
            .unwrap();
        assert_eq!(page.primary_key_columns, vec!["id"]);
        assert_eq!(page.result.rows.len(), 2);

        let structure = session
            .fetch_table_structure("main", "main", "orders")
            .await
            .unwrap();
        assert_eq!(structure.foreign_keys.len(), 1);

        let tables = session
            .list_children(&MetadataPath::Category {
                database: "main".into(),
                schema: "main".into(),
                kind: MetadataNodeKind::Table,
            })
            .await
            .unwrap();
        assert_eq!(tables.len(), 2);

        let plan = session
            .explain_query("SELECT * FROM users WHERE id = 1", false)
            .await
            .unwrap();
        assert!(plan.root.is_some());

        let erd = session.fetch_schema_erd("main", "main").await.unwrap();
        assert_eq!(erd.tables.len(), 2);
        assert_eq!(erd.relations.len(), 1);
    }
}
