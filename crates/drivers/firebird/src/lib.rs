//! Driver Firebird pure-Rust do KORO - Database Studio.
//!
//! Utiliza o backend pure-Rust de `rsfbclient` (`builder_pure_rust`), sem
//! exigir `libfbclient.so` ou `fbclient.dll` instalados. Como o cliente é
//! síncrono, todas as operações são despachadas em `tokio::task::spawn_blocking`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use async_trait::async_trait;
use rsfbclient::prelude::*;
use rsfbclient::{Connection, Row, RustFbClient, SqlType, builder_pure_rust};
use rust_dbeaver_core::{
    ActiveSessionInfo, CellValue, ColumnInfo, ColumnSpec, ConnectionProfile, ConnectionTestResult,
    ConstraintSpec, CoreError, DatabaseCapabilities, DatabaseDriver, DatabaseSession, DriverKind,
    ErdColumnInfo, ErdDiagram, ErdRelation, ErdTableNode, ForeignKeySpec, IndexSpec, MetadataNode,
    MetadataNodeKind, MetadataPath, MonitoringSnapshot, QueryResultSet, TablePageRequest,
    TablePageResult, TableStructure, auto_layout_erd,
};
use uuid::Uuid;

fn map_fb_err(err: rsfbclient::FbError) -> CoreError {
    CoreError::Connection(format!("Firebird: {err}"))
}

fn quote_fb_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn escape_sql_literal(value: &str) -> String {
    value.replace('\'', "''")
}

fn fb_type_name(raw_type: u32) -> String {
    match raw_type {
        448 => "VARCHAR",
        452 => "CHAR",
        500 => "SMALLINT",
        496 => "INTEGER",
        580 => "BIGINT",
        482 => "FLOAT",
        480 => "DOUBLE PRECISION",
        520 => "BLOB",
        570 => "DATE",
        560 => "TIME",
        510 => "TIMESTAMP",
        32764 => "BOOLEAN",
        32752 => "INT128",
        _ => "VALUE",
    }
    .to_string()
}

fn fb_field_type_label(code: i64, length: i64, sub_type: i64) -> String {
    match code {
        7 => "SMALLINT".to_string(),
        8 => "INTEGER".to_string(),
        10 => "FLOAT".to_string(),
        12 => "DATE".to_string(),
        13 => "TIME".to_string(),
        14 => format!("CHAR({length})"),
        16 => "BIGINT".to_string(),
        23 => "BOOLEAN".to_string(),
        27 => "DOUBLE PRECISION".to_string(),
        35 => "TIMESTAMP".to_string(),
        37 => format!("VARCHAR({length})"),
        261 => {
            if sub_type == 1 {
                "BLOB SUB_TYPE TEXT".to_string()
            } else {
                "BLOB".to_string()
            }
        }
        _ => format!("TYPE({code})"),
    }
}

fn sql_type_to_cell(val: &SqlType) -> CellValue {
    match val {
        SqlType::Null => CellValue::Null,
        SqlType::Text(s) | SqlType::TextBlob(s) => CellValue::Text(s.clone()),
        SqlType::Integer(i) => CellValue::Int(*i),
        SqlType::Int128(i) => CellValue::Text(i.to_string()),
        SqlType::Floating(f) => CellValue::Float(*f),
        SqlType::Decimal(d) => CellValue::Text(d.to_string()),
        SqlType::Timestamp(ts) => CellValue::Text(ts.to_string()),
        SqlType::Boolean(b) => CellValue::Bool(*b),
        SqlType::Binary(b) | SqlType::Octets(b) => CellValue::Text(format!("<{} bytes>", b.len())),
        SqlType::Array(_) => CellValue::Text("<ARRAY>".to_string()),
    }
}

fn open_fb_connection(
    profile: &ConnectionProfile,
    password: Option<&str>,
) -> Result<Connection<RustFbClient>, CoreError> {
    let mut builder = builder_pure_rust();
    builder
        .host(profile.host.trim())
        .port(profile.port.unwrap_or(3050))
        .db_name(profile.database.trim())
        .user(profile.username.trim())
        .pass(password.unwrap_or_default());
    builder.connect().map_err(map_fb_err)
}

fn query_version_sync(conn: &mut Connection<RustFbClient>) -> String {
    if let Ok(Some(row)) = conn.query_first::<_, Row>(
        "SELECT rdb$get_context('SYSTEM', 'ENGINE_VERSION') FROM rdb$database",
        (),
    ) && let Some(col) = row.cols.first()
    {
        let text = sql_type_to_cell(&col.value).display_text();
        let trimmed = text.trim();
        if !trimmed.is_empty() && trimmed != "NULL" {
            return format!("Firebird {trimmed}");
        }
    }
    "Firebird".to_string()
}

fn query_rows_sync(
    conn: &mut Connection<RustFbClient>,
    sql: &str,
    max_rows: usize,
) -> Result<QueryResultSet, CoreError> {
    let started = Instant::now();
    let iter = conn.query_iter::<_, Row>(sql, ()).map_err(map_fb_err)?;
    let mut columns = Vec::new();
    let mut rows = Vec::new();
    let mut truncated = false;

    for row_res in iter {
        let row = row_res.map_err(map_fb_err)?;
        if columns.is_empty() {
            columns = row
                .cols
                .iter()
                .map(|c| ColumnInfo {
                    name: c.name.trim().to_string(),
                    type_name: fb_type_name(c.raw_type),
                })
                .collect();
        }
        if rows.len() < max_rows {
            let values = row
                .cols
                .iter()
                .map(|c| sql_type_to_cell(&c.value))
                .collect();
            rows.push(values);
        } else {
            truncated = true;
            break;
        }
    }

    Ok(QueryResultSet {
        statement: sql.to_string(),
        columns,
        rows,
        rows_affected: None,
        elapsed_ms: started.elapsed().as_millis() as u64,
        truncated,
    })
}

fn fetch_names_sync(
    conn: &mut Connection<RustFbClient>,
    sql: &str,
) -> Result<Vec<String>, CoreError> {
    let rs = query_rows_sync(conn, sql, 10_000)?;
    Ok(rs
        .rows
        .into_iter()
        .filter_map(|r| {
            r.into_iter()
                .next()
                .map(|v| v.display_text().trim().to_string())
        })
        .filter(|s| !s.is_empty())
        .collect())
}

fn fetch_primary_keys_sync(
    conn: &mut Connection<RustFbClient>,
    table: &str,
) -> Result<Vec<String>, CoreError> {
    let tbl = escape_sql_literal(table);
    let sql = format!(
        "SELECT TRIM(seg.RDB$FIELD_NAME) \
         FROM RDB$RELATION_CONSTRAINTS rc \
         JOIN RDB$INDEX_SEGMENTS seg ON seg.RDB$INDEX_NAME = rc.RDB$INDEX_NAME \
         WHERE rc.RDB$CONSTRAINT_TYPE = 'PRIMARY KEY' \
           AND TRIM(rc.RDB$RELATION_NAME) = '{tbl}' \
         ORDER BY seg.RDB$FIELD_POSITION"
    );
    fetch_names_sync(conn, &sql)
}

/// Sessão ativa com Firebird sobre protocolo wire pure-Rust.
pub struct FirebirdSession {
    profile: ConnectionProfile,
    server_version: String,
    conn: Arc<Mutex<Connection<RustFbClient>>>,
}

impl FirebirdSession {
    async fn run_blocking<T, F>(&self, f: F) -> Result<T, CoreError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection<RustFbClient>) -> Result<T, CoreError> + Send + 'static,
    {
        let conn = Arc::clone(&self.conn);
        tokio::task::spawn_blocking(move || {
            let mut guard = conn.lock().map_err(|_| {
                CoreError::Connection("Firebird: mutex da sessão corrompido.".into())
            })?;
            f(&mut guard)
        })
        .await
        .map_err(|e| CoreError::Connection(format!("Firebird: falha na tarefa assíncrona: {e}")))?
    }
}

#[async_trait]
impl DatabaseSession for FirebirdSession {
    fn profile_id(&self) -> Uuid {
        self.profile.id
    }

    fn server_version(&self) -> &str {
        &self.server_version
    }

    async fn ping(&self) -> Result<(), CoreError> {
        self.run_blocking(|conn| {
            let _ = conn
                .query_first::<_, Row>("SELECT 1 FROM rdb$database", ())
                .map_err(map_fb_err)?;
            Ok(())
        })
        .await
    }

    async fn list_children(&self, path: &MetadataPath) -> Result<Vec<MetadataNode>, CoreError> {
        let pid = self.profile.id;
        let path_owned = path.clone();
        let default_db = self.profile.database.clone();

        self.run_blocking(move |conn| match path_owned {
            MetadataPath::Connection => Ok(vec![MetadataNode::branch(
                pid,
                format!("{pid}:db:{default_db}"),
                default_db.clone(),
                MetadataNodeKind::Database,
                Some(default_db.clone()),
                None,
                MetadataPath::Database {
                    database: default_db,
                },
            )]),
            MetadataPath::Database { database } => Ok(vec![
                MetadataNode::branch(
                    pid,
                    format!("{pid}:{database}:schema:PUBLIC"),
                    "PUBLIC",
                    MetadataNodeKind::Schema,
                    Some(database.clone()),
                    Some("PUBLIC".to_string()),
                    MetadataPath::Schema {
                        database: database.clone(),
                        schema: "PUBLIC".to_string(),
                    },
                ),
                MetadataNode::branch(
                    pid,
                    format!("{pid}:{database}:srv:Roles"),
                    "Roles",
                    MetadataNodeKind::Folder,
                    Some(database.clone()),
                    None,
                    MetadataPath::ServerCategory {
                        database,
                        kind: MetadataNodeKind::Role,
                    },
                ),
            ]),
            MetadataPath::ServerCategory { database, kind } => {
                if kind != MetadataNodeKind::Role {
                    return Ok(Vec::new());
                }
                let roles = fetch_names_sync(
                    conn,
                    "SELECT TRIM(RDB$ROLE_NAME) FROM RDB$ROLES \
                     WHERE COALESCE(RDB$SYSTEM_FLAG, 0) = 0 ORDER BY 1",
                )
                .unwrap_or_default();
                Ok(roles
                    .into_iter()
                    .map(|name| {
                        MetadataNode::leaf(
                            pid,
                            format!("{pid}:{database}:role:{name}"),
                            name,
                            MetadataNodeKind::Role,
                            Some(database.clone()),
                            None,
                            None,
                        )
                    })
                    .collect())
            }
            MetadataPath::Schema { database, schema } => {
                let cats = [
                    (MetadataNodeKind::Table, "Tables"),
                    (MetadataNodeKind::View, "Views"),
                    (MetadataNodeKind::Sequence, "Sequences"),
                    (MetadataNodeKind::Trigger, "Triggers"),
                    (MetadataNodeKind::Procedure, "Procedures"),
                    (MetadataNodeKind::Function, "Functions"),
                ];
                Ok(cats
                    .into_iter()
                    .map(|(kind, label)| {
                        MetadataNode::branch(
                            pid,
                            format!("{pid}:{database}:{schema}:cat:{label}"),
                            label,
                            MetadataNodeKind::Folder,
                            Some(database.clone()),
                            Some(schema.clone()),
                            MetadataPath::Category {
                                database: database.clone(),
                                schema: schema.clone(),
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
                let sql = match kind {
                    MetadataNodeKind::Table => {
                        "SELECT TRIM(RDB$RELATION_NAME) FROM RDB$RELATIONS \
                         WHERE COALESCE(RDB$SYSTEM_FLAG, 0) = 0 AND RDB$VIEW_BLR IS NULL \
                         ORDER BY 1"
                    }
                    MetadataNodeKind::View => {
                        "SELECT TRIM(RDB$RELATION_NAME) FROM RDB$RELATIONS \
                         WHERE COALESCE(RDB$SYSTEM_FLAG, 0) = 0 AND RDB$VIEW_BLR IS NOT NULL \
                         ORDER BY 1"
                    }
                    MetadataNodeKind::Sequence => {
                        "SELECT TRIM(RDB$GENERATOR_NAME) FROM RDB$GENERATORS \
                         WHERE COALESCE(RDB$SYSTEM_FLAG, 0) = 0 ORDER BY 1"
                    }
                    MetadataNodeKind::Trigger => {
                        "SELECT TRIM(RDB$TRIGGER_NAME) FROM RDB$TRIGGERS \
                         WHERE COALESCE(RDB$SYSTEM_FLAG, 0) = 0 ORDER BY 1"
                    }
                    MetadataNodeKind::Procedure => {
                        "SELECT TRIM(RDB$PROCEDURE_NAME) FROM RDB$PROCEDURES \
                         WHERE COALESCE(RDB$SYSTEM_FLAG, 0) = 0 ORDER BY 1"
                    }
                    MetadataNodeKind::Function => {
                        "SELECT TRIM(RDB$FUNCTION_NAME) FROM RDB$FUNCTIONS \
                         WHERE COALESCE(RDB$SYSTEM_FLAG, 0) = 0 ORDER BY 1"
                    }
                    _ => return Ok(Vec::new()),
                };
                let names = fetch_names_sync(conn, sql)?;
                Ok(names
                    .into_iter()
                    .map(|name| {
                        if matches!(kind, MetadataNodeKind::Table | MetadataNodeKind::View) {
                            MetadataNode::branch(
                                pid,
                                format!("{pid}:{database}:{schema}:{kind:?}:{name}"),
                                name.clone(),
                                kind,
                                Some(database.clone()),
                                Some(schema.clone()),
                                MetadataPath::Table {
                                    database: database.clone(),
                                    schema: schema.clone(),
                                    table: name,
                                },
                            )
                        } else {
                            MetadataNode::leaf(
                                pid,
                                format!("{pid}:{database}:{schema}:{kind:?}:{name}"),
                                name,
                                kind,
                                Some(database.clone()),
                                Some(schema.clone()),
                                None,
                            )
                        }
                    })
                    .collect())
            }
            MetadataPath::Table {
                database,
                schema,
                table,
            } => {
                let tbl = escape_sql_literal(&table);
                let mut nodes = Vec::new();

                let col_sql = format!(
                    "SELECT TRIM(rf.RDB$FIELD_NAME), f.RDB$FIELD_TYPE, \
                            COALESCE(f.RDB$FIELD_LENGTH, 0), COALESCE(f.RDB$FIELD_SUB_TYPE, 0), \
                            COALESCE(rf.RDB$NULL_FLAG, 0) \
                     FROM RDB$RELATION_FIELDS rf \
                     JOIN RDB$FIELDS f ON f.RDB$FIELD_NAME = rf.RDB$FIELD_SOURCE \
                     WHERE TRIM(rf.RDB$RELATION_NAME) = '{tbl}' \
                     ORDER BY rf.RDB$FIELD_POSITION"
                );
                if let Ok(rs) = query_rows_sync(conn, &col_sql, 2000) {
                    for r in rs.rows {
                        let name = r
                            .first()
                            .map(|v| v.display_text().trim().to_string())
                            .unwrap_or_default();
                        let code = match r.get(1) {
                            Some(CellValue::Int(i)) => *i,
                            _ => 0,
                        };
                        let len = match r.get(2) {
                            Some(CellValue::Int(i)) => *i,
                            _ => 0,
                        };
                        let sub = match r.get(3) {
                            Some(CellValue::Int(i)) => *i,
                            _ => 0,
                        };
                        let not_null = matches!(r.get(4), Some(CellValue::Int(1)));
                        let tlabel = fb_field_type_label(code, len, sub);
                        let detail = if not_null {
                            format!("{tlabel} NOT NULL")
                        } else {
                            tlabel
                        };
                        nodes.push(MetadataNode::leaf(
                            pid,
                            format!("{pid}:{database}:{schema}:{table}:col:{name}"),
                            name,
                            MetadataNodeKind::Column,
                            Some(database.clone()),
                            Some(schema.clone()),
                            Some(detail),
                        ));
                    }
                }

                let idx_sql = format!(
                    "SELECT TRIM(RDB$INDEX_NAME), COALESCE(RDB$UNIQUE_FLAG, 0) \
                     FROM RDB$INDICES \
                     WHERE TRIM(RDB$RELATION_NAME) = '{tbl}' \
                     ORDER BY 1"
                );
                if let Ok(rs) = query_rows_sync(conn, &idx_sql, 500) {
                    for r in rs.rows {
                        let name = r
                            .first()
                            .map(|v| v.display_text().trim().to_string())
                            .unwrap_or_default();
                        let unique = matches!(r.get(1), Some(CellValue::Int(1)));
                        nodes.push(MetadataNode::leaf(
                            pid,
                            format!("{pid}:{database}:{schema}:{table}:idx:{name}"),
                            name,
                            MetadataNodeKind::Index,
                            Some(database.clone()),
                            Some(schema.clone()),
                            Some(if unique { "UNIQUE" } else { "INDEX" }.to_string()),
                        ));
                    }
                }

                let con_sql = format!(
                    "SELECT TRIM(RDB$CONSTRAINT_NAME), TRIM(RDB$CONSTRAINT_TYPE) \
                     FROM RDB$RELATION_CONSTRAINTS \
                     WHERE TRIM(RDB$RELATION_NAME) = '{tbl}' \
                     ORDER BY 1"
                );
                if let Ok(rs) = query_rows_sync(conn, &con_sql, 500) {
                    for r in rs.rows {
                        let name = r
                            .first()
                            .map(|v| v.display_text().trim().to_string())
                            .unwrap_or_default();
                        let ctype = r
                            .get(1)
                            .map(|v| v.display_text().trim().to_string())
                            .unwrap_or_default();
                        let kind = match ctype.as_str() {
                            "PRIMARY KEY" => MetadataNodeKind::PrimaryKey,
                            "FOREIGN KEY" => MetadataNodeKind::ForeignKey,
                            _ => MetadataNodeKind::Constraint,
                        };
                        nodes.push(MetadataNode::leaf(
                            pid,
                            format!("{pid}:{database}:{schema}:{table}:con:{name}"),
                            name,
                            kind,
                            Some(database.clone()),
                            Some(schema.clone()),
                            Some(ctype),
                        ));
                    }
                }

                let trg_sql = format!(
                    "SELECT TRIM(RDB$TRIGGER_NAME) FROM RDB$TRIGGERS \
                     WHERE TRIM(RDB$RELATION_NAME) = '{tbl}' AND COALESCE(RDB$SYSTEM_FLAG, 0) = 0 \
                     ORDER BY 1"
                );
                if let Ok(trgs) = fetch_names_sync(conn, &trg_sql) {
                    for name in trgs {
                        nodes.push(MetadataNode::leaf(
                            pid,
                            format!("{pid}:{database}:{schema}:{table}:trg:{name}"),
                            name,
                            MetadataNodeKind::Trigger,
                            Some(database.clone()),
                            Some(schema.clone()),
                            None,
                        ));
                    }
                }

                Ok(nodes)
            }
            MetadataPath::Leaf => Ok(Vec::new()),
        })
        .await
    }

    async fn execute_query(&self, sql: &str, max_rows: usize) -> Result<QueryResultSet, CoreError> {
        let sql_owned = sql.to_string();
        self.run_blocking(move |conn| {
            let trimmed = sql_owned.trim_start().to_ascii_uppercase();
            if trimmed.starts_with("SELECT") || trimmed.starts_with("WITH") {
                return query_rows_sync(conn, &sql_owned, max_rows);
            }
            let started = Instant::now();
            let affected = conn.execute(&sql_owned, ()).map_err(map_fb_err)?;
            Ok(QueryResultSet {
                statement: sql_owned,
                columns: Vec::new(),
                rows: Vec::new(),
                rows_affected: Some(affected as u64),
                elapsed_ms: started.elapsed().as_millis() as u64,
                truncated: false,
            })
        })
        .await
    }

    async fn cancel_running(&self) -> Result<(), CoreError> {
        Err(CoreError::NotImplemented(
            "Cancelamento ativo não disponível neste driver Firebird.".into(),
        ))
    }

    async fn fetch_table_page(
        &self,
        request: &TablePageRequest,
    ) -> Result<TablePageResult, CoreError> {
        let req = request.clone();
        self.run_blocking(move |conn| {
            let tbl = quote_fb_ident(&req.table);
            let first = req.page_size.saturating_add(1);
            let skip = req.page.saturating_mul(req.page_size);

            let filter = req.filter_where.trim();
            let where_clause = if filter.is_empty() {
                String::new()
            } else {
                format!(" WHERE {filter}")
            };

            let order_clause = match &req.sort {
                Some(sort) if !sort.column.trim().is_empty() => format!(
                    " ORDER BY {} {}",
                    quote_fb_ident(&sort.column),
                    sort.direction.as_sql()
                ),
                _ => String::new(),
            };

            let sql = format!(
                "SELECT FIRST {first} SKIP {skip} * FROM {tbl}{where_clause}{order_clause}"
            );
            let mut result_set = query_rows_sync(conn, &sql, first)?;
            let has_more = result_set.rows.len() > req.page_size;
            if has_more {
                result_set.rows.truncate(req.page_size);
            }
            result_set.truncated = false;

            let primary_key_columns = fetch_primary_keys_sync(conn, &req.table).unwrap_or_default();
            Ok(TablePageResult {
                request: req,
                primary_key_columns,
                result: result_set,
                has_more,
            })
        })
        .await
    }

    async fn apply_table_changes(
        &self,
        _database: &str,
        statements: &[String],
    ) -> Result<u64, CoreError> {
        let stmts = statements.to_vec();
        self.run_blocking(move |conn| {
            conn.begin_transaction().map_err(map_fb_err)?;
            let mut affected = 0u64;
            for stmt in &stmts {
                match conn.execute(stmt.as_str(), ()) {
                    Ok(n) => affected = affected.saturating_add(n as u64),
                    Err(err) => {
                        let _ = conn.rollback();
                        return Err(map_fb_err(err));
                    }
                }
            }
            conn.commit().map_err(map_fb_err)?;
            Ok(affected)
        })
        .await
    }

    async fn fetch_table_structure(
        &self,
        database: &str,
        schema: &str,
        table: &str,
    ) -> Result<TableStructure, CoreError> {
        let db = database.to_string();
        let sch = schema.to_string();
        let tbl = table.to_string();
        self.run_blocking(move |conn| {
            let escaped = escape_sql_literal(&tbl);
            let pk_set: BTreeSet<String> = fetch_primary_keys_sync(conn, &tbl)
                .unwrap_or_default()
                .into_iter()
                .collect();

            let col_sql = format!(
                "SELECT TRIM(rf.RDB$FIELD_NAME), f.RDB$FIELD_TYPE, \
                        COALESCE(f.RDB$FIELD_LENGTH, 0), COALESCE(f.RDB$FIELD_SUB_TYPE, 0), \
                        COALESCE(rf.RDB$NULL_FLAG, 0), rf.RDB$DEFAULT_SOURCE \
                 FROM RDB$RELATION_FIELDS rf \
                 JOIN RDB$FIELDS f ON f.RDB$FIELD_NAME = rf.RDB$FIELD_SOURCE \
                 WHERE TRIM(rf.RDB$RELATION_NAME) = '{escaped}' \
                 ORDER BY rf.RDB$FIELD_POSITION"
            );
            let col_rs = query_rows_sync(conn, &col_sql, 2000)?;
            let columns = col_rs
                .rows
                .into_iter()
                .map(|r| {
                    let name = r
                        .first()
                        .map(|v| v.display_text().trim().to_string())
                        .unwrap_or_default();
                    let code = match r.get(1) {
                        Some(CellValue::Int(i)) => *i,
                        _ => 0,
                    };
                    let len = match r.get(2) {
                        Some(CellValue::Int(i)) => *i,
                        _ => 0,
                    };
                    let sub = match r.get(3) {
                        Some(CellValue::Int(i)) => *i,
                        _ => 0,
                    };
                    let not_null = matches!(r.get(4), Some(CellValue::Int(1)));
                    let default_expr = r.get(5).and_then(|v| match v {
                        CellValue::Null => None,
                        other => {
                            let s = other.display_text().trim().to_string();
                            if s.is_empty() { None } else { Some(s) }
                        }
                    });
                    ColumnSpec {
                        primary_key: pk_set.contains(&name),
                        name,
                        data_type: fb_field_type_label(code, len, sub),
                        not_null,
                        default_expr,
                    }
                })
                .collect();

            let fk_sql = format!(
                "SELECT TRIM(rc.RDB$CONSTRAINT_NAME), TRIM(s1.RDB$FIELD_NAME), \
                        TRIM(rc2.RDB$RELATION_NAME), TRIM(s2.RDB$FIELD_NAME) \
                 FROM RDB$RELATION_CONSTRAINTS rc \
                 JOIN RDB$REF_CONSTRAINTS refc ON refc.RDB$CONSTRAINT_NAME = rc.RDB$CONSTRAINT_NAME \
                 JOIN RDB$RELATION_CONSTRAINTS rc2 ON rc2.RDB$CONSTRAINT_NAME = refc.RDB$CONST_NAME_UQ \
                 JOIN RDB$INDEX_SEGMENTS s1 ON s1.RDB$INDEX_NAME = rc.RDB$INDEX_NAME \
                 JOIN RDB$INDEX_SEGMENTS s2 ON s2.RDB$INDEX_NAME = rc2.RDB$INDEX_NAME \
                  AND s2.RDB$FIELD_POSITION = s1.RDB$FIELD_POSITION \
                 WHERE rc.RDB$CONSTRAINT_TYPE = 'FOREIGN KEY' \
                   AND TRIM(rc.RDB$RELATION_NAME) = '{escaped}' \
                 ORDER BY 1, s1.RDB$FIELD_POSITION"
            );
            let foreign_keys = query_rows_sync(conn, &fk_sql, 500)
                .map(|rs| {
                    rs.rows
                        .into_iter()
                        .map(|r| ForeignKeySpec {
                            name: r.first().map(|v| v.display_text().trim().to_string()).unwrap_or_default(),
                            column: r.get(1).map(|v| v.display_text().trim().to_string()).unwrap_or_default(),
                            ref_schema: "PUBLIC".to_string(),
                            ref_table: r.get(2).map(|v| v.display_text().trim().to_string()).unwrap_or_default(),
                            ref_column: r.get(3).map(|v| v.display_text().trim().to_string()).unwrap_or_default(),
                        })
                        .collect()
                })
                .unwrap_or_default();

            let idx_sql = format!(
                "SELECT TRIM(i.RDB$INDEX_NAME), COALESCE(i.RDB$UNIQUE_FLAG, 0), TRIM(s.RDB$FIELD_NAME) \
                 FROM RDB$INDICES i \
                 JOIN RDB$INDEX_SEGMENTS s ON s.RDB$INDEX_NAME = i.RDB$INDEX_NAME \
                 WHERE TRIM(i.RDB$RELATION_NAME) = '{escaped}' \
                 ORDER BY 1, s.RDB$FIELD_POSITION"
            );
            let mut idx_map: BTreeMap<String, (bool, Vec<String>)> = BTreeMap::new();
            if let Ok(rs) = query_rows_sync(conn, &idx_sql, 1000) {
                for r in rs.rows {
                    let name = r.first().map(|v| v.display_text().trim().to_string()).unwrap_or_default();
                    let unique = matches!(r.get(1), Some(CellValue::Int(1)));
                    let col = r.get(2).map(|v| v.display_text().trim().to_string()).unwrap_or_default();
                    idx_map.entry(name).or_insert((unique, Vec::new())).1.push(col);
                }
            }
            let indexes = idx_map
                .into_iter()
                .map(|(name, (unique, columns))| IndexSpec {
                    name,
                    columns,
                    unique,
                })
                .collect();

            let con_sql = format!(
                "SELECT TRIM(RDB$CONSTRAINT_NAME), TRIM(RDB$CONSTRAINT_TYPE) \
                 FROM RDB$RELATION_CONSTRAINTS \
                 WHERE TRIM(RDB$RELATION_NAME) = '{escaped}' \
                   AND RDB$CONSTRAINT_TYPE IN ('UNIQUE', 'CHECK') \
                 ORDER BY 1"
            );
            let constraints = query_rows_sync(conn, &con_sql, 200)
                .map(|rs| {
                    rs.rows
                        .into_iter()
                        .map(|r| ConstraintSpec {
                            name: r.first().map(|v| v.display_text().trim().to_string()).unwrap_or_default(),
                            kind: r.get(1).map(|v| v.display_text().trim().to_string()).unwrap_or_default(),
                            definition: String::new(),
                        })
                        .collect()
                })
                .unwrap_or_default();

            Ok(TableStructure {
                database: db,
                schema: sch,
                table: tbl,
                is_new: false,
                columns,
                foreign_keys,
                indexes,
                constraints,
            })
        })
        .await
    }

    async fn fetch_schema_erd(
        &self,
        database: &str,
        schema: &str,
    ) -> Result<ErdDiagram, CoreError> {
        let db = database.to_string();
        let sch = schema.to_string();
        self.run_blocking(move |conn| {
            let table_names = fetch_names_sync(
                conn,
                "SELECT TRIM(RDB$RELATION_NAME) FROM RDB$RELATIONS \
                 WHERE COALESCE(RDB$SYSTEM_FLAG, 0) = 0 AND RDB$VIEW_BLR IS NULL \
                 ORDER BY 1",
            )?;

            let mut pks: BTreeSet<(String, String)> = BTreeSet::new();
            let pk_sql = "SELECT TRIM(rc.RDB$RELATION_NAME), TRIM(seg.RDB$FIELD_NAME) \
                          FROM RDB$RELATION_CONSTRAINTS rc \
                          JOIN RDB$INDEX_SEGMENTS seg ON seg.RDB$INDEX_NAME = rc.RDB$INDEX_NAME \
                          WHERE rc.RDB$CONSTRAINT_TYPE = 'PRIMARY KEY'";
            if let Ok(rs) = query_rows_sync(conn, pk_sql, 5000) {
                for r in rs.rows {
                    let t = r.first().map(|v| v.display_text().trim().to_string()).unwrap_or_default();
                    let c = r.get(1).map(|v| v.display_text().trim().to_string()).unwrap_or_default();
                    pks.insert((t, c));
                }
            }

            let fk_sql = "SELECT TRIM(rc.RDB$CONSTRAINT_NAME), TRIM(rc.RDB$RELATION_NAME), \
                                 TRIM(s1.RDB$FIELD_NAME), TRIM(rc2.RDB$RELATION_NAME), \
                                 TRIM(s2.RDB$FIELD_NAME) \
                          FROM RDB$RELATION_CONSTRAINTS rc \
                          JOIN RDB$REF_CONSTRAINTS refc ON refc.RDB$CONSTRAINT_NAME = rc.RDB$CONSTRAINT_NAME \
                          JOIN RDB$RELATION_CONSTRAINTS rc2 ON rc2.RDB$CONSTRAINT_NAME = refc.RDB$CONST_NAME_UQ \
                          JOIN RDB$INDEX_SEGMENTS s1 ON s1.RDB$INDEX_NAME = rc.RDB$INDEX_NAME \
                          JOIN RDB$INDEX_SEGMENTS s2 ON s2.RDB$INDEX_NAME = rc2.RDB$INDEX_NAME \
                           AND s2.RDB$FIELD_POSITION = s1.RDB$FIELD_POSITION \
                          WHERE rc.RDB$CONSTRAINT_TYPE = 'FOREIGN KEY'";
            let mut relations = Vec::new();
            let mut fk_cols: BTreeSet<(String, String)> = BTreeSet::new();
            if let Ok(rs) = query_rows_sync(conn, fk_sql, 2000) {
                for r in rs.rows {
                    let name = r.first().map(|v| v.display_text().trim().to_string()).unwrap_or_default();
                    let from_table = r.get(1).map(|v| v.display_text().trim().to_string()).unwrap_or_default();
                    let from_column = r.get(2).map(|v| v.display_text().trim().to_string()).unwrap_or_default();
                    let to_table = r.get(3).map(|v| v.display_text().trim().to_string()).unwrap_or_default();
                    let to_column = r.get(4).map(|v| v.display_text().trim().to_string()).unwrap_or_default();
                    fk_cols.insert((from_table.clone(), from_column.clone()));
                    relations.push(ErdRelation {
                        name,
                        source_table: from_table,
                        source_column: from_column,
                        target_table: to_table,
                        target_column: to_column,
                    });
                }
            }

            let col_sql = "SELECT TRIM(rf.RDB$RELATION_NAME), TRIM(rf.RDB$FIELD_NAME), \
                                  f.RDB$FIELD_TYPE, COALESCE(f.RDB$FIELD_LENGTH, 0), \
                                  COALESCE(f.RDB$FIELD_SUB_TYPE, 0), COALESCE(rf.RDB$NULL_FLAG, 0) \
                           FROM RDB$RELATION_FIELDS rf \
                           JOIN RDB$FIELDS f ON f.RDB$FIELD_NAME = rf.RDB$FIELD_SOURCE \
                           JOIN RDB$RELATIONS r ON r.RDB$RELATION_NAME = rf.RDB$RELATION_NAME \
                           WHERE COALESCE(r.RDB$SYSTEM_FLAG, 0) = 0 AND r.RDB$VIEW_BLR IS NULL \
                           ORDER BY 1, rf.RDB$FIELD_POSITION";
            let mut cols_by_table: BTreeMap<String, Vec<ErdColumnInfo>> = BTreeMap::new();
            if let Ok(rs) = query_rows_sync(conn, col_sql, 10_000) {
                for r in rs.rows {
                    let t = r.first().map(|v| v.display_text().trim().to_string()).unwrap_or_default();
                    let c = r.get(1).map(|v| v.display_text().trim().to_string()).unwrap_or_default();
                    let code = match r.get(2) {
                        Some(CellValue::Int(i)) => *i,
                        _ => 0,
                    };
                    let len = match r.get(3) {
                        Some(CellValue::Int(i)) => *i,
                        _ => 0,
                    };
                    let sub = match r.get(4) {
                        Some(CellValue::Int(i)) => *i,
                        _ => 0,
                    };
                    let not_null = matches!(r.get(5), Some(CellValue::Int(1)));
                    cols_by_table.entry(t.clone()).or_default().push(ErdColumnInfo {
                        is_pk: pks.contains(&(t.clone(), c.clone())),
                        is_fk: fk_cols.contains(&(t, c.clone())),
                        nullable: !not_null,
                        name: c,
                        data_type: fb_field_type_label(code, len, sub),
                    });
                }
            }

            let tables: Vec<ErdTableNode> = table_names
                .into_iter()
                .map(|name| ErdTableNode {
                    columns: cols_by_table.remove(&name).unwrap_or_default(),
                    x: 0.0,
                    y: 0.0,
                    name,
                })
                .collect();
            let mut diagram = ErdDiagram {
                database: db,
                schema: sch,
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
    }

    async fn fetch_monitoring_snapshot(&self) -> Result<MonitoringSnapshot, CoreError> {
        let version = self.server_version.clone();
        self.run_blocking(move |conn| {
            let mut sessions = Vec::new();
            let sql = "SELECT MON$ATTACHMENT_ID, TRIM(MON$USER), \
                              COALESCE(TRIM(MON$REMOTE_ADDRESS), ''), \
                              COALESCE(TRIM(MON$STATE), '') \
                       FROM MON$ATTACHMENTS ORDER BY MON$ATTACHMENT_ID";
            if let Ok(rs) = query_rows_sync(conn, sql, 500) {
                for r in rs.rows {
                    let pid = match r.first() {
                        Some(CellValue::Int(i)) => *i as i32,
                        _ => 0,
                    };
                    sessions.push(ActiveSessionInfo {
                        pid,
                        user: r
                            .get(1)
                            .map(|v| v.display_text().trim().to_string())
                            .unwrap_or_default(),
                        database: String::new(),
                        client_addr: r
                            .get(2)
                            .map(|v| v.display_text().trim().to_string())
                            .unwrap_or_default(),
                        state: r
                            .get(3)
                            .map(|v| v.display_text().trim().to_string())
                            .unwrap_or_default(),
                        wait_event: String::new(),
                        duration_ms: 0,
                        query: String::new(),
                    });
                }
            }
            Ok(MonitoringSnapshot {
                server_version: version,
                sessions,
                locks: Vec::new(),
                db_stats: Vec::new(),
            })
        })
        .await
    }

    async fn close(&self) -> Result<(), CoreError> {
        Ok(())
    }
}

/// Driver nativo pure-Rust para Firebird (`rsfbclient`).
pub struct FirebirdDriver;

#[async_trait]
impl DatabaseDriver for FirebirdDriver {
    fn id(&self) -> &'static str {
        "firebird"
    }

    fn kind(&self) -> DriverKind {
        DriverKind::Firebird
    }

    fn display_name(&self) -> &'static str {
        "Firebird"
    }

    fn default_port(&self) -> Option<u16> {
        Some(3050)
    }

    fn capabilities(&self) -> DatabaseCapabilities {
        DatabaseCapabilities {
            supports_transactions: true,
            supports_schemas: false,
            supports_procedures: true,
            supports_functions: true,
            supports_materialized_views: false,
            supports_explain_plan: false,
            supports_ssh_tunnel: false,
            supports_roles: true,
            supports_extensions: false,
        }
    }

    async fn test_connection(
        &self,
        profile: &ConnectionProfile,
        password: Option<&str>,
    ) -> Result<ConnectionTestResult, CoreError> {
        profile.validate()?;
        let p = profile.clone();
        let pwd = password.map(ToOwned::to_owned);
        tokio::task::spawn_blocking(move || {
            let started = Instant::now();
            let mut conn = open_fb_connection(&p, pwd.as_deref())?;
            let version = query_version_sync(&mut conn);
            let _ = conn.close();
            Ok(ConnectionTestResult {
                server_version: version,
                elapsed_ms: started.elapsed().as_millis() as u64,
            })
        })
        .await
        .map_err(|e| CoreError::Connection(format!("Firebird: falha na tarefa assíncrona: {e}")))?
    }

    async fn connect(
        &self,
        profile: &ConnectionProfile,
        password: Option<&str>,
    ) -> Result<Arc<dyn DatabaseSession>, CoreError> {
        profile.validate()?;
        let p = profile.clone();
        let pwd = password.map(ToOwned::to_owned);
        let (conn, server_version) = tokio::task::spawn_blocking(move || {
            let mut conn = open_fb_connection(&p, pwd.as_deref())?;
            let version = query_version_sync(&mut conn);
            Ok::<_, CoreError>((conn, version))
        })
        .await
        .map_err(|e| {
            CoreError::Connection(format!("Firebird: falha na tarefa assíncrona: {e}"))
        })??;

        Ok(Arc::new(FirebirdSession {
            profile: profile.clone(),
            server_version,
            conn: Arc::new(Mutex::new(conn)),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_dbeaver_core::DriverRegistry;

    #[test]
    fn registers_firebird_driver_with_expected_defaults() {
        let mut registry = DriverRegistry::new();
        registry.register(Arc::new(FirebirdDriver));
        let driver = registry
            .get("firebird")
            .expect("driver firebird registrado");
        assert_eq!(driver.kind(), DriverKind::Firebird);
        assert_eq!(driver.default_port(), Some(3050));
        assert!(!driver.capabilities().supports_schemas);
        assert!(driver.capabilities().supports_transactions);
        assert!(driver.capabilities().supports_procedures);
        assert!(driver.capabilities().supports_functions);
        assert!(driver.capabilities().supports_roles);
    }
}
