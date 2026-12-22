//! Driver Oracle Database pure-Rust do KORO - Database Studio.
//!
//! Utiliza o protocolo TNS implementado em Rust puro (`oracle-rs`), sem
//! necessidade de Oracle Instant Client, OCI ou ODPI-C. Suporta introspecção
//! via `ALL_*`, paginação Oracle 12c+ (`OFFSET/FETCH`), transações,
//! estrutura DDL, ER Diagram, `EXPLAIN PLAN` e monitoramento via `V$SESSION`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use oracle_rs::{Config, Connection, LobValue, Value};
use rust_dbeaver_core::{
    ActiveSessionInfo, CellValue, ColumnInfo, ColumnSpec, ConnectionProfile, ConnectionTestResult,
    ConstraintSpec, CoreError, DatabaseCapabilities, DatabaseDriver, DatabaseSession, DriverKind,
    ErdColumnInfo, ErdDiagram, ErdRelation, ErdTableNode, ExecutionPlan, ForeignKeySpec, IndexSpec,
    MetadataNode, MetadataNodeKind, MetadataPath, MonitoringSnapshot, QueryResultSet, SslMode,
    TablePageRequest, TablePageResult, TableStructure, auto_layout_erd,
};
use tokio::sync::Mutex;
use uuid::Uuid;

fn map_oracle_err(err: oracle_rs::Error) -> CoreError {
    CoreError::Connection(format!("Oracle: {err}"))
}

fn quote_oracle_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn escape_sql_literal(value: &str) -> String {
    value.replace('\'', "''")
}

fn oracle_value_to_cell(val: &Value) -> CellValue {
    match val {
        Value::Null => CellValue::Null,
        Value::String(s) => CellValue::Text(s.clone()),
        Value::Integer(i) => CellValue::Int(*i),
        Value::Float(f) => CellValue::Float(*f),
        Value::Number(n) => CellValue::Text(n.as_str().to_string()),
        Value::Boolean(b) => CellValue::Bool(*b),
        Value::Bytes(b) => CellValue::Text(format!("<{} bytes>", b.len())),
        Value::Lob(LobValue::Null) => CellValue::Null,
        Value::Lob(LobValue::Empty) => CellValue::Text(String::new()),
        Value::Lob(LobValue::Inline(data)) => {
            CellValue::Text(String::from_utf8_lossy(data).into_owned())
        }
        Value::Lob(LobValue::Locator(loc)) => {
            CellValue::Text(format!("<LOB: {} bytes>", loc.size()))
        }
        other => CellValue::Text(other.to_string()),
    }
}

fn build_config(profile: &ConnectionProfile, password: Option<&str>) -> Result<Config, CoreError> {
    let port = profile.port.unwrap_or(1521);
    let base = Config::new(
        profile.host.trim(),
        port,
        profile.database.trim(),
        profile.username.trim(),
        password.unwrap_or_default(),
    )
    .connect_timeout(Duration::from_secs(profile.connect_timeout_secs.max(1)));

    match profile.ssl_mode {
        SslMode::Require | SslMode::VerifyCa | SslMode::VerifyFull => {
            base.with_tls().map_err(map_oracle_err)
        }
        SslMode::Disable | SslMode::Prefer => Ok(base),
    }
}

async fn connect_oracle(
    profile: &ConnectionProfile,
    password: Option<&str>,
) -> Result<Connection, CoreError> {
    let config = build_config(profile, password)?;
    Connection::connect_with_config(config)
        .await
        .map_err(map_oracle_err)
}

async fn query_version(conn: &Connection) -> String {
    if let Ok(res) = conn
        .query("SELECT banner FROM v$version WHERE ROWNUM = 1", &[])
        .await
        && let Some(row) = res.rows.first()
        && let Some(val) = row.get(0)
    {
        return oracle_value_to_cell(val).display_text();
    }
    "Oracle Database".to_string()
}

/// Sessão ativa com Oracle Database sobre protocolo TNS pure-Rust.
pub struct OracleSession {
    profile: ConnectionProfile,
    server_version: String,
    conn: Arc<Mutex<Connection>>,
}

impl OracleSession {
    async fn query_rows(&self, sql: &str, max_rows: usize) -> Result<QueryResultSet, CoreError> {
        let started = Instant::now();
        let conn = self.conn.lock().await;
        let res = conn.query(sql, &[]).await.map_err(map_oracle_err)?;
        let columns = res
            .columns
            .iter()
            .map(|c| ColumnInfo {
                name: c.name.clone(),
                type_name: format!("{:?}", c.oracle_type),
            })
            .collect();
        let truncated = res.rows.len() > max_rows || res.has_more_rows;
        let rows = res
            .rows
            .iter()
            .take(max_rows)
            .map(|row| row.values().iter().map(oracle_value_to_cell).collect())
            .collect();
        Ok(QueryResultSet {
            statement: sql.to_string(),
            columns,
            rows,
            rows_affected: None,
            elapsed_ms: started.elapsed().as_millis() as u64,
            truncated,
        })
    }

    async fn fetch_single_column(&self, sql: &str) -> Result<Vec<String>, CoreError> {
        let rs = self.query_rows(sql, 10_000).await?;
        Ok(rs
            .rows
            .into_iter()
            .filter_map(|r| r.into_iter().next().map(|v| v.display_text()))
            .collect())
    }

    async fn fetch_primary_keys(
        &self,
        schema: &str,
        table: &str,
    ) -> Result<Vec<String>, CoreError> {
        let sql = format!(
            "SELECT cc.COLUMN_NAME \
             FROM ALL_CONSTRAINTS c \
             JOIN ALL_CONS_COLUMNS cc \
               ON c.OWNER = cc.OWNER AND c.CONSTRAINT_NAME = cc.CONSTRAINT_NAME \
             WHERE c.CONSTRAINT_TYPE = 'P' \
               AND c.OWNER = '{}' \
               AND c.TABLE_NAME = '{}' \
             ORDER BY cc.POSITION",
            escape_sql_literal(schema),
            escape_sql_literal(table)
        );
        self.fetch_single_column(&sql).await
    }
}

#[async_trait]
impl DatabaseSession for OracleSession {
    fn profile_id(&self) -> Uuid {
        self.profile.id
    }

    fn server_version(&self) -> &str {
        &self.server_version
    }

    async fn ping(&self) -> Result<(), CoreError> {
        let conn = self.conn.lock().await;
        conn.ping().await.map_err(map_oracle_err)
    }

    async fn list_children(&self, path: &MetadataPath) -> Result<Vec<MetadataNode>, CoreError> {
        let pid = self.profile.id;
        match path {
            MetadataPath::Connection => {
                let db = self.profile.database.clone();
                Ok(vec![MetadataNode::branch(
                    pid,
                    format!("{pid}:db:{db}"),
                    db.clone(),
                    MetadataNodeKind::Database,
                    Some(db.clone()),
                    None,
                    MetadataPath::Database { database: db },
                )])
            }
            MetadataPath::Database { database } => {
                let schemas = self
                    .fetch_single_column("SELECT DISTINCT OWNER FROM ALL_OBJECTS ORDER BY OWNER")
                    .await
                    .or_else(|_| {
                        Ok::<Vec<String>, CoreError>(vec![
                            self.profile.username.to_ascii_uppercase(),
                        ])
                    })?;

                let mut nodes: Vec<MetadataNode> = schemas
                    .into_iter()
                    .map(|schema| {
                        MetadataNode::branch(
                            pid,
                            format!("{pid}:{database}:schema:{schema}"),
                            schema.clone(),
                            MetadataNodeKind::Schema,
                            Some(database.clone()),
                            Some(schema.clone()),
                            MetadataPath::Schema {
                                database: database.clone(),
                                schema,
                            },
                        )
                    })
                    .collect();

                nodes.push(MetadataNode::branch(
                    pid,
                    format!("{pid}:{database}:srv:Roles"),
                    "Users / Roles",
                    MetadataNodeKind::Folder,
                    Some(database.clone()),
                    None,
                    MetadataPath::ServerCategory {
                        database: database.clone(),
                        kind: MetadataNodeKind::Role,
                    },
                ));
                Ok(nodes)
            }
            MetadataPath::ServerCategory { database, kind } => {
                if *kind != MetadataNodeKind::Role {
                    return Ok(Vec::new());
                }
                let users = self
                    .fetch_single_column("SELECT USERNAME FROM ALL_USERS ORDER BY USERNAME")
                    .await
                    .unwrap_or_default();
                Ok(users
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
                    (MetadataNodeKind::MaterializedView, "Materialized Views"),
                    (MetadataNodeKind::Sequence, "Sequences"),
                    (MetadataNodeKind::Trigger, "Triggers"),
                    (MetadataNodeKind::Function, "Functions"),
                    (MetadataNodeKind::Procedure, "Procedures"),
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
                let owner = escape_sql_literal(schema);
                let sql = match kind {
                    MetadataNodeKind::Table => format!(
                        "SELECT TABLE_NAME FROM ALL_TABLES WHERE OWNER = '{owner}' ORDER BY TABLE_NAME"
                    ),
                    MetadataNodeKind::View => format!(
                        "SELECT VIEW_NAME FROM ALL_VIEWS WHERE OWNER = '{owner}' ORDER BY VIEW_NAME"
                    ),
                    MetadataNodeKind::MaterializedView => format!(
                        "SELECT MVIEW_NAME FROM ALL_MVIEWS WHERE OWNER = '{owner}' ORDER BY MVIEW_NAME"
                    ),
                    MetadataNodeKind::Sequence => format!(
                        "SELECT SEQUENCE_NAME FROM ALL_SEQUENCES WHERE SEQUENCE_OWNER = '{owner}' ORDER BY SEQUENCE_NAME"
                    ),
                    MetadataNodeKind::Trigger => format!(
                        "SELECT TRIGGER_NAME FROM ALL_TRIGGERS WHERE OWNER = '{owner}' ORDER BY TRIGGER_NAME"
                    ),
                    MetadataNodeKind::Function => format!(
                        "SELECT OBJECT_NAME FROM ALL_OBJECTS WHERE OWNER = '{owner}' AND OBJECT_TYPE = 'FUNCTION' ORDER BY OBJECT_NAME"
                    ),
                    MetadataNodeKind::Procedure => format!(
                        "SELECT OBJECT_NAME FROM ALL_OBJECTS WHERE OWNER = '{owner}' AND OBJECT_TYPE = 'PROCEDURE' ORDER BY OBJECT_NAME"
                    ),
                    _ => return Ok(Vec::new()),
                };
                let names = self.fetch_single_column(&sql).await?;
                Ok(names
                    .into_iter()
                    .map(|name| {
                        if matches!(
                            kind,
                            MetadataNodeKind::Table
                                | MetadataNodeKind::View
                                | MetadataNodeKind::MaterializedView
                        ) {
                            MetadataNode::branch(
                                pid,
                                format!("{pid}:{database}:{schema}:{kind:?}:{name}"),
                                name.clone(),
                                *kind,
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
                                *kind,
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
                let owner = escape_sql_literal(schema);
                let tbl = escape_sql_literal(table);
                let mut nodes = Vec::new();

                let col_sql = format!(
                    "SELECT COLUMN_NAME, DATA_TYPE, NULLABLE \
                     FROM ALL_TAB_COLUMNS \
                     WHERE OWNER = '{owner}' AND TABLE_NAME = '{tbl}' \
                     ORDER BY COLUMN_ID"
                );
                if let Ok(rs) = self.query_rows(&col_sql, 2000).await {
                    for row in rs.rows {
                        let col = row.first().map(CellValue::display_text).unwrap_or_default();
                        let dtype = row.get(1).map(CellValue::display_text).unwrap_or_default();
                        let nullable = row
                            .get(2)
                            .map(|v| v.display_text().eq_ignore_ascii_case("Y"))
                            .unwrap_or(true);
                        let detail = if nullable {
                            dtype
                        } else {
                            format!("{dtype} NOT NULL")
                        };
                        nodes.push(MetadataNode::leaf(
                            pid,
                            format!("{pid}:{database}:{schema}:{table}:col:{col}"),
                            col,
                            MetadataNodeKind::Column,
                            Some(database.clone()),
                            Some(schema.clone()),
                            Some(detail),
                        ));
                    }
                }

                let idx_sql = format!(
                    "SELECT INDEX_NAME, UNIQUENESS FROM ALL_INDEXES \
                     WHERE TABLE_OWNER = '{owner}' AND TABLE_NAME = '{tbl}' \
                     ORDER BY INDEX_NAME"
                );
                if let Ok(rs) = self.query_rows(&idx_sql, 500).await {
                    for row in rs.rows {
                        let name = row.first().map(CellValue::display_text).unwrap_or_default();
                        let detail = row.get(1).map(CellValue::display_text).unwrap_or_default();
                        nodes.push(MetadataNode::leaf(
                            pid,
                            format!("{pid}:{database}:{schema}:{table}:idx:{name}"),
                            name,
                            MetadataNodeKind::Index,
                            Some(database.clone()),
                            Some(schema.clone()),
                            Some(detail),
                        ));
                    }
                }

                let con_sql = format!(
                    "SELECT CONSTRAINT_NAME, CONSTRAINT_TYPE FROM ALL_CONSTRAINTS \
                     WHERE OWNER = '{owner}' AND TABLE_NAME = '{tbl}' \
                     ORDER BY CONSTRAINT_NAME"
                );
                if let Ok(rs) = self.query_rows(&con_sql, 500).await {
                    for row in rs.rows {
                        let name = row.first().map(CellValue::display_text).unwrap_or_default();
                        let ctype = row.get(1).map(CellValue::display_text).unwrap_or_default();
                        let (kind, detail) = match ctype.as_str() {
                            "P" => (MetadataNodeKind::PrimaryKey, "PRIMARY KEY"),
                            "R" => (MetadataNodeKind::ForeignKey, "FOREIGN KEY"),
                            "U" => (MetadataNodeKind::Constraint, "UNIQUE"),
                            "C" => (MetadataNodeKind::Constraint, "CHECK"),
                            _ => (MetadataNodeKind::Constraint, "CONSTRAINT"),
                        };
                        nodes.push(MetadataNode::leaf(
                            pid,
                            format!("{pid}:{database}:{schema}:{table}:con:{name}"),
                            name,
                            kind,
                            Some(database.clone()),
                            Some(schema.clone()),
                            Some(detail.to_string()),
                        ));
                    }
                }

                let trg_sql = format!(
                    "SELECT TRIGGER_NAME FROM ALL_TRIGGERS \
                     WHERE TABLE_OWNER = '{owner}' AND TABLE_NAME = '{tbl}' \
                     ORDER BY TRIGGER_NAME"
                );
                if let Ok(trgs) = self.fetch_single_column(&trg_sql).await {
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
        }
    }

    async fn execute_query(&self, sql: &str, max_rows: usize) -> Result<QueryResultSet, CoreError> {
        let trimmed = sql.trim_start().to_ascii_uppercase();
        let returns_rows = trimmed.starts_with("SELECT") || trimmed.starts_with("WITH");

        if returns_rows {
            return self.query_rows(sql, max_rows).await;
        }

        let started = Instant::now();
        let conn = self.conn.lock().await;
        let res = conn.execute(sql, &[]).await.map_err(map_oracle_err)?;
        Ok(QueryResultSet {
            statement: sql.to_string(),
            columns: Vec::new(),
            rows: Vec::new(),
            rows_affected: Some(res.rows_affected),
            elapsed_ms: started.elapsed().as_millis() as u64,
            truncated: false,
        })
    }

    async fn cancel_running(&self) -> Result<(), CoreError> {
        Err(CoreError::NotImplemented(
            "Cancelamento ativo ainda não suportado pelo driver Oracle.".into(),
        ))
    }

    async fn fetch_table_page(
        &self,
        request: &TablePageRequest,
    ) -> Result<TablePageResult, CoreError> {
        let sch = quote_oracle_ident(&request.schema);
        let tbl = quote_oracle_ident(&request.table);
        let offset = request.page.saturating_mul(request.page_size);
        let limit = request.page_size.saturating_add(1);

        let filter = request.filter_where.trim();
        let where_clause = if filter.is_empty() {
            String::new()
        } else {
            format!(" WHERE {filter}")
        };

        let order_clause = match &request.sort {
            Some(sort) if !sort.column.trim().is_empty() => format!(
                " ORDER BY {} {}",
                quote_oracle_ident(&sort.column),
                sort.direction.as_sql()
            ),
            _ => String::new(),
        };

        let sql = format!(
            "SELECT * FROM {sch}.{tbl}{where_clause}{order_clause} \
             OFFSET {offset} ROWS FETCH NEXT {limit} ROWS ONLY"
        );
        let mut result_set = self.query_rows(&sql, limit).await?;
        let has_more = result_set.rows.len() > request.page_size;
        if has_more {
            result_set.rows.truncate(request.page_size);
        }
        result_set.truncated = false;

        let primary_key_columns = self
            .fetch_primary_keys(&request.schema, &request.table)
            .await
            .unwrap_or_default();

        Ok(TablePageResult {
            request: request.clone(),
            primary_key_columns,
            result: result_set,
            has_more,
        })
    }

    async fn apply_table_changes(
        &self,
        _database: &str,
        statements: &[String],
    ) -> Result<u64, CoreError> {
        let conn = self.conn.lock().await;
        let mut affected = 0u64;
        for stmt in statements {
            match conn.execute(stmt, &[]).await {
                Ok(res) => affected = affected.saturating_add(res.rows_affected),
                Err(err) => {
                    let _ = conn.rollback().await;
                    return Err(map_oracle_err(err));
                }
            }
        }
        conn.commit().await.map_err(map_oracle_err)?;
        Ok(affected)
    }

    async fn fetch_table_structure(
        &self,
        database: &str,
        schema: &str,
        table: &str,
    ) -> Result<TableStructure, CoreError> {
        let owner = escape_sql_literal(schema);
        let tbl = escape_sql_literal(table);
        let pk_set: BTreeSet<String> = self
            .fetch_primary_keys(schema, table)
            .await
            .unwrap_or_default()
            .into_iter()
            .collect();

        let col_sql = format!(
            "SELECT COLUMN_NAME, DATA_TYPE, NULLABLE, DATA_DEFAULT \
             FROM ALL_TAB_COLUMNS \
             WHERE OWNER = '{owner}' AND TABLE_NAME = '{tbl}' \
             ORDER BY COLUMN_ID"
        );
        let col_rs = self.query_rows(&col_sql, 2000).await?;
        let columns = col_rs
            .rows
            .into_iter()
            .map(|r| {
                let name = r.first().map(CellValue::display_text).unwrap_or_default();
                let data_type = r.get(1).map(CellValue::display_text).unwrap_or_default();
                let not_null = r
                    .get(2)
                    .map(|v| v.display_text().eq_ignore_ascii_case("N"))
                    .unwrap_or(false);
                let default_expr = r.get(3).and_then(|v| match v {
                    CellValue::Null => None,
                    other => {
                        let s = other.display_text().trim().to_string();
                        if s.is_empty() { None } else { Some(s) }
                    }
                });
                ColumnSpec {
                    primary_key: pk_set.contains(&name),
                    name,
                    data_type,
                    not_null,
                    default_expr,
                }
            })
            .collect();

        let fk_sql = format!(
            "SELECT c.CONSTRAINT_NAME, cc.COLUMN_NAME, rc.OWNER, rc.TABLE_NAME, rcc.COLUMN_NAME \
             FROM ALL_CONSTRAINTS c \
             JOIN ALL_CONS_COLUMNS cc ON c.OWNER = cc.OWNER AND c.CONSTRAINT_NAME = cc.CONSTRAINT_NAME \
             JOIN ALL_CONSTRAINTS rc ON c.R_OWNER = rc.OWNER AND c.R_CONSTRAINT_NAME = rc.CONSTRAINT_NAME \
             JOIN ALL_CONS_COLUMNS rcc ON rc.OWNER = rcc.OWNER AND rc.CONSTRAINT_NAME = rcc.CONSTRAINT_NAME AND rcc.POSITION = cc.POSITION \
             WHERE c.CONSTRAINT_TYPE = 'R' AND c.OWNER = '{owner}' AND c.TABLE_NAME = '{tbl}' \
             ORDER BY c.CONSTRAINT_NAME, cc.POSITION"
        );
        let foreign_keys = self
            .query_rows(&fk_sql, 500)
            .await
            .map(|rs| {
                rs.rows
                    .into_iter()
                    .map(|r| ForeignKeySpec {
                        name: r.first().map(CellValue::display_text).unwrap_or_default(),
                        column: r.get(1).map(CellValue::display_text).unwrap_or_default(),
                        ref_schema: r.get(2).map(CellValue::display_text).unwrap_or_default(),
                        ref_table: r.get(3).map(CellValue::display_text).unwrap_or_default(),
                        ref_column: r.get(4).map(CellValue::display_text).unwrap_or_default(),
                    })
                    .collect()
            })
            .unwrap_or_default();

        let idx_sql = format!(
            "SELECT i.INDEX_NAME, i.UNIQUENESS, ic.COLUMN_NAME \
             FROM ALL_INDEXES i \
             JOIN ALL_IND_COLUMNS ic ON i.OWNER = ic.INDEX_OWNER AND i.INDEX_NAME = ic.INDEX_NAME \
             WHERE i.TABLE_OWNER = '{owner}' AND i.TABLE_NAME = '{tbl}' \
             ORDER BY i.INDEX_NAME, ic.COLUMN_POSITION"
        );
        let mut idx_map: BTreeMap<String, (bool, Vec<String>)> = BTreeMap::new();
        if let Ok(rs) = self.query_rows(&idx_sql, 1000).await {
            for r in rs.rows {
                let name = r.first().map(CellValue::display_text).unwrap_or_default();
                let unique = r
                    .get(1)
                    .map(|v| v.display_text().eq_ignore_ascii_case("UNIQUE"))
                    .unwrap_or(false);
                let col = r.get(2).map(CellValue::display_text).unwrap_or_default();
                idx_map
                    .entry(name)
                    .or_insert((unique, Vec::new()))
                    .1
                    .push(col);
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
            "SELECT CONSTRAINT_NAME, CONSTRAINT_TYPE, SEARCH_CONDITION_VC \
             FROM ALL_CONSTRAINTS \
             WHERE OWNER = '{owner}' AND TABLE_NAME = '{tbl}' AND CONSTRAINT_TYPE IN ('C', 'U') \
             ORDER BY CONSTRAINT_NAME"
        );
        let constraints = self
            .query_rows(&con_sql, 200)
            .await
            .map(|rs| {
                rs.rows
                    .into_iter()
                    .map(|r| {
                        let ctype = r.get(1).map(CellValue::display_text).unwrap_or_default();
                        ConstraintSpec {
                            name: r.first().map(CellValue::display_text).unwrap_or_default(),
                            kind: if ctype == "U" { "UNIQUE" } else { "CHECK" }.to_string(),
                            definition: r.get(2).map(CellValue::display_text).unwrap_or_default(),
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();

        Ok(TableStructure {
            database: database.to_string(),
            schema: schema.to_string(),
            table: table.to_string(),
            is_new: false,
            columns,
            foreign_keys,
            indexes,
            constraints,
        })
    }

    async fn explain_query(&self, sql: &str, analyze: bool) -> Result<ExecutionPlan, CoreError> {
        let conn = self.conn.lock().await;
        conn.execute(&format!("EXPLAIN PLAN FOR {sql}"), &[])
            .await
            .map_err(map_oracle_err)?;
        let res = conn
            .query(
                "SELECT PLAN_TABLE_OUTPUT FROM TABLE(DBMS_XPLAN.DISPLAY)",
                &[],
            )
            .await
            .map_err(map_oracle_err)?;
        let lines: Vec<String> = res
            .rows
            .iter()
            .filter_map(|r| r.get(0).map(|v| oracle_value_to_cell(v).display_text()))
            .collect();
        let raw_text = lines.join("\n");
        Ok(ExecutionPlan {
            sql: sql.to_string(),
            analyze,
            planning_time_ms: None,
            execution_time_ms: None,
            root: None,
            raw_json: raw_text,
        })
    }

    async fn fetch_schema_erd(
        &self,
        database: &str,
        schema: &str,
    ) -> Result<ErdDiagram, CoreError> {
        let owner = escape_sql_literal(schema);
        let table_names = self
            .fetch_single_column(&format!(
                "SELECT TABLE_NAME FROM ALL_TABLES WHERE OWNER = '{owner}' ORDER BY TABLE_NAME"
            ))
            .await?;

        let mut pks: BTreeSet<(String, String)> = BTreeSet::new();
        let pk_sql = format!(
            "SELECT c.TABLE_NAME, cc.COLUMN_NAME \
             FROM ALL_CONSTRAINTS c \
             JOIN ALL_CONS_COLUMNS cc ON c.OWNER = cc.OWNER AND c.CONSTRAINT_NAME = cc.CONSTRAINT_NAME \
             WHERE c.CONSTRAINT_TYPE = 'P' AND c.OWNER = '{owner}'"
        );
        if let Ok(rs) = self.query_rows(&pk_sql, 5000).await {
            for r in rs.rows {
                let t = r.first().map(CellValue::display_text).unwrap_or_default();
                let c = r.get(1).map(CellValue::display_text).unwrap_or_default();
                pks.insert((t, c));
            }
        }

        let fk_sql = format!(
            "SELECT c.CONSTRAINT_NAME, c.TABLE_NAME, cc.COLUMN_NAME, rc.TABLE_NAME, rcc.COLUMN_NAME \
             FROM ALL_CONSTRAINTS c \
             JOIN ALL_CONS_COLUMNS cc ON c.OWNER = cc.OWNER AND c.CONSTRAINT_NAME = cc.CONSTRAINT_NAME \
             JOIN ALL_CONSTRAINTS rc ON c.R_OWNER = rc.OWNER AND c.R_CONSTRAINT_NAME = rc.CONSTRAINT_NAME \
             JOIN ALL_CONS_COLUMNS rcc ON rc.OWNER = rcc.OWNER AND rc.CONSTRAINT_NAME = rcc.CONSTRAINT_NAME AND rcc.POSITION = cc.POSITION \
             WHERE c.CONSTRAINT_TYPE = 'R' AND c.OWNER = '{owner}'"
        );
        let mut relations = Vec::new();
        let mut fk_cols: BTreeSet<(String, String)> = BTreeSet::new();
        if let Ok(rs) = self.query_rows(&fk_sql, 2000).await {
            for r in rs.rows {
                let name = r.first().map(CellValue::display_text).unwrap_or_default();
                let from_table = r.get(1).map(CellValue::display_text).unwrap_or_default();
                let from_column = r.get(2).map(CellValue::display_text).unwrap_or_default();
                let to_table = r.get(3).map(CellValue::display_text).unwrap_or_default();
                let to_column = r.get(4).map(CellValue::display_text).unwrap_or_default();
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

        let col_sql = format!(
            "SELECT TABLE_NAME, COLUMN_NAME, DATA_TYPE, NULLABLE \
             FROM ALL_TAB_COLUMNS \
             WHERE OWNER = '{owner}' \
             ORDER BY TABLE_NAME, COLUMN_ID"
        );
        let mut cols_by_table: BTreeMap<String, Vec<ErdColumnInfo>> = BTreeMap::new();
        if let Ok(rs) = self.query_rows(&col_sql, 10_000).await {
            for r in rs.rows {
                let t = r.first().map(CellValue::display_text).unwrap_or_default();
                let c = r.get(1).map(CellValue::display_text).unwrap_or_default();
                let dt = r.get(2).map(CellValue::display_text).unwrap_or_default();
                let nullable = r
                    .get(3)
                    .map(|v| v.display_text().eq_ignore_ascii_case("Y"))
                    .unwrap_or(true);
                cols_by_table
                    .entry(t.clone())
                    .or_default()
                    .push(ErdColumnInfo {
                        is_pk: pks.contains(&(t.clone(), c.clone())),
                        is_fk: fk_cols.contains(&(t, c.clone())),
                        nullable,
                        name: c,
                        data_type: dt,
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
            database: database.to_string(),
            schema: schema.to_string(),
            tables,
            relations,
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
        };
        auto_layout_erd(&mut diagram);

        Ok(diagram)
    }

    async fn fetch_monitoring_snapshot(&self) -> Result<MonitoringSnapshot, CoreError> {
        let mut sessions = Vec::new();
        let sql = "SELECT SID, USERNAME, SCHEMANAME, MACHINE, STATUS, EVENT, LAST_CALL_ET \
                   FROM V$SESSION WHERE TYPE = 'USER' ORDER BY SID";
        if let Ok(rs) = self.query_rows(sql, 500).await {
            for r in rs.rows {
                let pid = match r.first() {
                    Some(CellValue::Int(i)) => *i as i32,
                    Some(CellValue::Text(s)) => s.trim().parse().unwrap_or(0),
                    _ => 0,
                };
                let duration_s = match r.get(6) {
                    Some(CellValue::Int(i)) => *i,
                    Some(CellValue::Text(s)) => s.trim().parse().unwrap_or(0),
                    _ => 0,
                };
                sessions.push(ActiveSessionInfo {
                    pid,
                    user: r.get(1).map(CellValue::display_text).unwrap_or_default(),
                    database: r.get(2).map(CellValue::display_text).unwrap_or_default(),
                    client_addr: r.get(3).map(CellValue::display_text).unwrap_or_default(),
                    state: r.get(4).map(CellValue::display_text).unwrap_or_default(),
                    wait_event: r.get(5).map(CellValue::display_text).unwrap_or_default(),
                    duration_ms: duration_s.saturating_mul(1000),
                    query: String::new(),
                });
            }
        }
        Ok(MonitoringSnapshot {
            server_version: self.server_version.clone(),
            sessions,
            locks: Vec::new(),
            db_stats: Vec::new(),
        })
    }

    async fn close(&self) -> Result<(), CoreError> {
        let conn = self.conn.lock().await;
        conn.close().await.map_err(map_oracle_err)
    }
}

/// Driver nativo pure-Rust para Oracle Database (`oracle-rs`).
pub struct OracleDriver;

#[async_trait]
impl DatabaseDriver for OracleDriver {
    fn id(&self) -> &'static str {
        "oracle"
    }

    fn kind(&self) -> DriverKind {
        DriverKind::Oracle
    }

    fn display_name(&self) -> &'static str {
        "Oracle Database"
    }

    fn default_port(&self) -> Option<u16> {
        Some(1521)
    }

    fn capabilities(&self) -> DatabaseCapabilities {
        DatabaseCapabilities {
            supports_transactions: true,
            supports_schemas: true,
            supports_procedures: true,
            supports_functions: true,
            supports_materialized_views: true,
            supports_explain_plan: true,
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
        let started = Instant::now();
        let conn = connect_oracle(profile, password).await?;
        let version = query_version(&conn).await;
        let _ = conn.close().await;
        Ok(ConnectionTestResult {
            server_version: version,
            elapsed_ms: started.elapsed().as_millis() as u64,
        })
    }

    async fn connect(
        &self,
        profile: &ConnectionProfile,
        password: Option<&str>,
    ) -> Result<Arc<dyn DatabaseSession>, CoreError> {
        profile.validate()?;
        let conn = connect_oracle(profile, password).await?;
        let server_version = query_version(&conn).await;
        Ok(Arc::new(OracleSession {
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
    fn registers_oracle_driver_with_expected_defaults() {
        let mut registry = DriverRegistry::new();
        registry.register(Arc::new(OracleDriver));
        let driver = registry.get("oracle").expect("driver oracle registrado");
        assert_eq!(driver.kind(), DriverKind::Oracle);
        assert_eq!(driver.default_port(), Some(1521));
        assert!(driver.capabilities().supports_schemas);
        assert!(driver.capabilities().supports_materialized_views);
        assert!(driver.capabilities().supports_explain_plan);
        assert!(driver.capabilities().supports_transactions);
        assert!(driver.capabilities().supports_roles);
    }
}
