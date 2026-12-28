//! Drivers MySQL e MariaDB do KORO - Database Studio.
//!
//! Compartilham a implementação assíncrona baseada em `mysql_async` com pool
//! de conexões, introspecção via `information_schema`, paginação, edição
//! transacional, `EXPLAIN FORMAT=JSON`, monitoramento e ER Diagram.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Instant;

use async_trait::async_trait;
use mysql_async::prelude::Queryable;
use mysql_async::{OptsBuilder, Pool, Row, SslOpts, Value};
use rust_dbeaver_core::{
    ActiveSessionInfo, CellValue, ColumnInfo, ColumnSpec, ConnectionProfile, ConnectionTestResult,
    CoreError, DatabaseCapabilities, DatabaseDriver, DatabaseSession, DriverKind, ErdColumnInfo,
    ErdDiagram, ErdRelation, ErdTableNode, ExecutionPlan, ForeignKeySpec, IndexSpec, MetadataNode,
    MetadataNodeKind, MetadataPath, MonitoringSnapshot, QueryResultSet, SslMode, TablePageRequest,
    TablePageResult, TableStructure, auto_layout_erd, parse_postgres_explain_json,
};
use uuid::Uuid;

fn map_mysql_err(err: mysql_async::Error) -> CoreError {
    CoreError::Connection(format!("MySQL/MariaDB: {err}"))
}

fn quote_mysql_ident(name: &str) -> String {
    format!("`{}`", name.replace('`', "``"))
}

fn build_opts(
    profile: &ConnectionProfile,
    password: Option<&str>,
    database_override: Option<&str>,
) -> OptsBuilder {
    let mut builder = OptsBuilder::default()
        .ip_or_hostname(profile.host.clone())
        .tcp_port(profile.port.unwrap_or(3306))
        .user(Some(profile.username.clone()))
        .pass(password.map(ToOwned::to_owned))
        .prefer_socket(false);

    let db = database_override
        .unwrap_or(profile.database.as_str())
        .trim();
    if !db.is_empty() {
        builder = builder.db_name(Some(db.to_string()));
    }

    match profile.ssl_mode {
        SslMode::Disable => builder = builder.ssl_opts(None::<SslOpts>),
        SslMode::Prefer | SslMode::Require => {
            let ssl = SslOpts::default().with_danger_accept_invalid_certs(true);
            builder = builder.ssl_opts(Some(ssl));
        }
        SslMode::VerifyCa | SslMode::VerifyFull => {
            builder = builder.ssl_opts(Some(SslOpts::default()));
        }
    }

    builder
}

fn mysql_value_to_cell(val: Value) -> CellValue {
    match val {
        Value::NULL => CellValue::Null,
        Value::Bytes(b) => CellValue::Text(String::from_utf8_lossy(&b).into_owned()),
        Value::Int(i) => CellValue::Int(i),
        Value::UInt(u) => CellValue::Text(u.to_string()),
        Value::Float(f) => CellValue::Float(f64::from(f)),
        Value::Double(d) => CellValue::Float(d),
        Value::Date(y, m, d, hh, mm, ss, _) => {
            CellValue::Text(format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}:{ss:02}"))
        }
        Value::Time(neg, days, hh, mm, ss, _) => {
            let sign = if neg { "-" } else { "" };
            let total_h = u64::from(days) * 24 + u64::from(hh);
            CellValue::Text(format!("{sign}{total_h:02}:{mm:02}:{ss:02}"))
        }
    }
}

fn row_string(row: &Row, idx: usize) -> String {
    row.as_ref(idx)
        .cloned()
        .map(|v| mysql_value_to_cell(v).display_text())
        .unwrap_or_default()
}

/// Sessão ativa compartilhada entre os drivers MySQL e MariaDB.
pub struct MySqlSession {
    profile: ConnectionProfile,
    server_version: String,
    pool: Pool,
}

impl MySqlSession {
    async fn run_query_with_db(
        &self,
        database: Option<&str>,
        sql: &str,
        max_rows: usize,
    ) -> Result<QueryResultSet, CoreError> {
        let started = Instant::now();
        let mut conn = self.pool.get_conn().await.map_err(map_mysql_err)?;
        if let Some(db) = database {
            if !db.trim().is_empty() {
                conn.query_drop(format!("USE {}", quote_mysql_ident(db)))
                    .await
                    .map_err(map_mysql_err)?;
            }
        }

        let mut result = conn.query_iter(sql).await.map_err(map_mysql_err)?;
        let columns: Vec<ColumnInfo> = result
            .columns_ref()
            .iter()
            .map(|c| ColumnInfo {
                name: c.name_str().into_owned(),
                type_name: format!("{:?}", c.column_type()),
            })
            .collect();

        if columns.is_empty() {
            let affected = result.affected_rows();
            let _ = result.drop_result().await;
            return Ok(QueryResultSet {
                statement: sql.to_string(),
                columns,
                rows: Vec::new(),
                rows_affected: Some(affected),
                elapsed_ms: started.elapsed().as_millis() as u64,
                truncated: false,
            });
        }

        let raw_rows: Vec<Row> = result.collect().await.map_err(map_mysql_err)?;
        let truncated = raw_rows.len() > max_rows;
        let rows: Vec<Vec<CellValue>> = raw_rows
            .into_iter()
            .take(max_rows)
            .map(|row| {
                let len = row.len();
                (0..len)
                    .map(|idx| {
                        row.as_ref(idx)
                            .cloned()
                            .map(mysql_value_to_cell)
                            .unwrap_or(CellValue::Null)
                    })
                    .collect()
            })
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
}

#[async_trait]
impl DatabaseSession for MySqlSession {
    fn profile_id(&self) -> Uuid {
        self.profile.id
    }

    fn server_version(&self) -> &str {
        &self.server_version
    }

    async fn ping(&self) -> Result<(), CoreError> {
        let mut conn = self.pool.get_conn().await.map_err(map_mysql_err)?;
        conn.ping().await.map_err(map_mysql_err)
    }

    async fn list_children(&self, path: &MetadataPath) -> Result<Vec<MetadataNode>, CoreError> {
        let pid = self.profile.id;
        let mut conn = self.pool.get_conn().await.map_err(map_mysql_err)?;

        match path {
            MetadataPath::Connection => {
                let dbs: Vec<String> = conn.query("SHOW DATABASES").await.map_err(map_mysql_err)?;
                Ok(dbs
                    .into_iter()
                    .map(|db| {
                        MetadataNode::branch(
                            pid,
                            format!("{pid}:db:{db}"),
                            db.clone(),
                            MetadataNodeKind::Database,
                            Some(db.clone()),
                            Some(db.clone()),
                            MetadataPath::Database { database: db },
                        )
                    })
                    .collect())
            }
            MetadataPath::Database { database } | MetadataPath::Schema { database, .. } => {
                Ok(vec![
                    (MetadataNodeKind::Table, "Tables"),
                    (MetadataNodeKind::View, "Views"),
                    (MetadataNodeKind::Function, "Functions"),
                    (MetadataNodeKind::Procedure, "Procedures"),
                    (MetadataNodeKind::Trigger, "Triggers"),
                ]
                .into_iter()
                .map(|(kind, label)| {
                    MetadataNode::branch(
                        pid,
                        format!("{pid}:{database}:cat:{label}"),
                        label,
                        MetadataNodeKind::Folder,
                        Some(database.clone()),
                        Some(database.clone()),
                        MetadataPath::Category {
                            database: database.clone(),
                            schema: database.clone(),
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
                    MetadataNodeKind::Table => format!(
                        "SELECT TABLE_NAME FROM information_schema.TABLES WHERE TABLE_SCHEMA = '{}' AND TABLE_TYPE = 'BASE TABLE' ORDER BY TABLE_NAME",
                        database.replace('\'', "''")
                    ),
                    MetadataNodeKind::View => format!(
                        "SELECT TABLE_NAME FROM information_schema.TABLES WHERE TABLE_SCHEMA = '{}' AND TABLE_TYPE = 'VIEW' ORDER BY TABLE_NAME",
                        database.replace('\'', "''")
                    ),
                    MetadataNodeKind::Function => format!(
                        "SELECT ROUTINE_NAME FROM information_schema.ROUTINES WHERE ROUTINE_SCHEMA = '{}' AND ROUTINE_TYPE = 'FUNCTION' ORDER BY ROUTINE_NAME",
                        database.replace('\'', "''")
                    ),
                    MetadataNodeKind::Procedure => format!(
                        "SELECT ROUTINE_NAME FROM information_schema.ROUTINES WHERE ROUTINE_SCHEMA = '{}' AND ROUTINE_TYPE = 'PROCEDURE' ORDER BY ROUTINE_NAME",
                        database.replace('\'', "''")
                    ),
                    MetadataNodeKind::Trigger => format!(
                        "SELECT TRIGGER_NAME FROM information_schema.TRIGGERS WHERE TRIGGER_SCHEMA = '{}' ORDER BY TRIGGER_NAME",
                        database.replace('\'', "''")
                    ),
                    _ => return Ok(Vec::new()),
                };
                let names: Vec<String> = conn.query(sql).await.map_err(map_mysql_err)?;
                Ok(names
                    .into_iter()
                    .map(|name| {
                        if matches!(kind, MetadataNodeKind::Table | MetadataNodeKind::View) {
                            MetadataNode::branch(
                                pid,
                                format!("{pid}:{database}:{kind:?}:{name}"),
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
                                format!("{pid}:{database}:{kind:?}:{name}"),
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
                let spec = self.fetch_table_structure(database, schema, table).await?;
                let mut nodes = Vec::new();
                for col in spec.columns {
                    nodes.push(MetadataNode::leaf(
                        pid,
                        format!("{pid}:{database}:col:{table}:{}", col.name),
                        col.name,
                        if col.primary_key {
                            MetadataNodeKind::PrimaryKey
                        } else {
                            MetadataNodeKind::Column
                        },
                        Some(database.clone()),
                        Some(schema.clone()),
                        Some(col.data_type),
                    ));
                }
                for fk in spec.foreign_keys {
                    nodes.push(MetadataNode::leaf(
                        pid,
                        format!("{pid}:{database}:fk:{table}:{}", fk.name),
                        format!("{} -> {}.{}", fk.column, fk.ref_table, fk.ref_column),
                        MetadataNodeKind::ForeignKey,
                        Some(database.clone()),
                        Some(schema.clone()),
                        Some(fk.name),
                    ));
                }
                Ok(nodes)
            }
            MetadataPath::ServerCategory { .. } | MetadataPath::Leaf => Ok(Vec::new()),
        }
    }

    async fn execute_query(&self, sql: &str, max_rows: usize) -> Result<QueryResultSet, CoreError> {
        self.run_query_with_db(None, sql, max_rows).await
    }

    async fn cancel_running(&self) -> Result<(), CoreError> {
        Ok(())
    }

    async fn fetch_table_page(
        &self,
        request: &TablePageRequest,
    ) -> Result<TablePageResult, CoreError> {
        let mut conn = self.pool.get_conn().await.map_err(map_mysql_err)?;
        let pk_sql = format!(
            "SELECT COLUMN_NAME FROM information_schema.KEY_COLUMN_USAGE
             WHERE TABLE_SCHEMA = '{}' AND TABLE_NAME = '{}' AND CONSTRAINT_NAME = 'PRIMARY'
             ORDER BY ORDINAL_POSITION",
            request.database.replace('\'', "''"),
            request.table.replace('\'', "''")
        );
        let pk_columns: Vec<String> = conn.query(pk_sql).await.map_err(map_mysql_err)?;

        let page_size = request.page_size.max(1);
        let offset = request.page.saturating_mul(page_size);
        let qualified = format!(
            "{}.{}",
            quote_mysql_ident(&request.database),
            quote_mysql_ident(&request.table)
        );
        let mut sql = format!("SELECT * FROM {qualified}");
        let filter = request.filter_where.trim();
        if !filter.is_empty() {
            sql.push_str(&format!(" WHERE {filter}"));
        }
        if let Some(sort) = &request.sort {
            sql.push_str(&format!(
                " ORDER BY {} {}",
                quote_mysql_ident(&sort.column),
                sort.direction.as_sql()
            ));
        }
        sql.push_str(&format!(" LIMIT {} OFFSET {}", page_size + 1, offset));

        let mut result = self
            .run_query_with_db(Some(&request.database), &sql, page_size + 1)
            .await?;
        let has_more = result.rows.len() > page_size;
        if has_more {
            result.rows.truncate(page_size);
        }

        Ok(TablePageResult {
            request: request.clone(),
            primary_key_columns: pk_columns,
            result,
            has_more,
        })
    }

    async fn apply_table_changes(
        &self,
        database: &str,
        statements: &[String],
    ) -> Result<u64, CoreError> {
        if statements.is_empty() {
            return Ok(0);
        }
        let mut conn = self.pool.get_conn().await.map_err(map_mysql_err)?;
        if !database.trim().is_empty() {
            conn.query_drop(format!("USE {}", quote_mysql_ident(database)))
                .await
                .map_err(map_mysql_err)?;
        }
        conn.query_drop("START TRANSACTION")
            .await
            .map_err(map_mysql_err)?;
        let mut affected = 0u64;
        for stmt in statements {
            if let Err(err) = conn.query_drop(stmt.as_str()).await {
                let _ = conn.query_drop("ROLLBACK").await;
                return Err(map_mysql_err(err));
            }
            affected += conn.affected_rows();
        }
        conn.query_drop("COMMIT").await.map_err(map_mysql_err)?;
        Ok(affected)
    }

    async fn fetch_table_structure(
        &self,
        database: &str,
        schema: &str,
        table: &str,
    ) -> Result<TableStructure, CoreError> {
        let mut conn = self.pool.get_conn().await.map_err(map_mysql_err)?;
        let db_esc = database.replace('\'', "''");
        let tbl_esc = table.replace('\'', "''");

        let col_rows: Vec<Row> = conn
            .query(format!(
                "SELECT COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE, COLUMN_DEFAULT, COLUMN_KEY
                 FROM information_schema.COLUMNS
                 WHERE TABLE_SCHEMA = '{db_esc}' AND TABLE_NAME = '{tbl_esc}'
                 ORDER BY ORDINAL_POSITION"
            ))
            .await
            .map_err(map_mysql_err)?;

        let columns = col_rows
            .into_iter()
            .map(|r| {
                let nullable = row_string(&r, 2);
                let def_val = r
                    .as_ref(3)
                    .cloned()
                    .and_then(|v| match mysql_value_to_cell(v) {
                        CellValue::Null => None,
                        other => Some(other.display_text()),
                    });
                let key = row_string(&r, 4);
                ColumnSpec {
                    name: row_string(&r, 0),
                    data_type: row_string(&r, 1),
                    not_null: nullable != "YES",
                    default_expr: def_val,
                    primary_key: key == "PRI",
                }
            })
            .collect();

        let fk_rows: Vec<Row> = conn
            .query(format!(
                "SELECT CONSTRAINT_NAME, COLUMN_NAME, REFERENCED_TABLE_SCHEMA, REFERENCED_TABLE_NAME, REFERENCED_COLUMN_NAME
                 FROM information_schema.KEY_COLUMN_USAGE
                 WHERE TABLE_SCHEMA = '{db_esc}' AND TABLE_NAME = '{tbl_esc}'
                   AND REFERENCED_TABLE_NAME IS NOT NULL
                 ORDER BY CONSTRAINT_NAME"
            ))
            .await
            .map_err(map_mysql_err)?;

        let foreign_keys = fk_rows
            .into_iter()
            .map(|r| ForeignKeySpec {
                name: row_string(&r, 0),
                column: row_string(&r, 1),
                ref_schema: row_string(&r, 2),
                ref_table: row_string(&r, 3),
                ref_column: row_string(&r, 4),
            })
            .collect();

        let idx_rows: Vec<Row> = conn
            .query(format!(
                "SELECT INDEX_NAME, NON_UNIQUE, COLUMN_NAME
                 FROM information_schema.STATISTICS
                 WHERE TABLE_SCHEMA = '{db_esc}' AND TABLE_NAME = '{tbl_esc}'
                 ORDER BY INDEX_NAME, SEQ_IN_INDEX"
            ))
            .await
            .map_err(map_mysql_err)?;

        let mut idx_map: BTreeMap<String, (bool, Vec<String>)> = BTreeMap::new();
        for r in idx_rows {
            let name = row_string(&r, 0);
            let non_unique = row_string(&r, 1) != "0";
            let col = row_string(&r, 2);
            let entry = idx_map.entry(name).or_insert((!non_unique, Vec::new()));
            entry.1.push(col);
        }
        let indexes = idx_map
            .into_iter()
            .map(|(name, (unique, columns))| IndexSpec {
                name,
                columns,
                unique,
            })
            .collect();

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

    async fn explain_query(&self, sql: &str, analyze: bool) -> Result<ExecutionPlan, CoreError> {
        let mut conn = self.pool.get_conn().await.map_err(map_mysql_err)?;
        let trimmed = sql.trim().trim_end_matches(';').trim();
        let explain_sql = format!("EXPLAIN FORMAT=JSON {trimmed}");
        let raw: Option<String> = conn.query_first(explain_sql).await.map_err(map_mysql_err)?;
        let raw_json = raw.unwrap_or_else(|| "{}".into());
        match parse_postgres_explain_json(trimmed, analyze, &raw_json) {
            Ok(plan) => Ok(plan),
            Err(_) => Ok(ExecutionPlan {
                sql: trimmed.to_string(),
                analyze,
                planning_time_ms: None,
                execution_time_ms: None,
                root: None,
                raw_json,
            }),
        }
    }

    async fn fetch_monitoring_snapshot(&self) -> Result<MonitoringSnapshot, CoreError> {
        let mut conn = self.pool.get_conn().await.map_err(map_mysql_err)?;
        let rows: Vec<Row> = conn
            .query("SHOW FULL PROCESSLIST")
            .await
            .map_err(map_mysql_err)?;
        let sessions = rows
            .into_iter()
            .map(|r| ActiveSessionInfo {
                pid: row_string(&r, 0).parse::<i32>().unwrap_or(0),
                user: row_string(&r, 1),
                client_addr: row_string(&r, 2),
                database: row_string(&r, 3),
                state: row_string(&r, 4),
                duration_ms: row_string(&r, 5).parse::<i64>().unwrap_or(0) * 1000,
                wait_event: row_string(&r, 6),
                query: row_string(&r, 7),
            })
            .collect();

        Ok(MonitoringSnapshot {
            server_version: self.server_version.clone(),
            sessions,
            locks: Vec::new(),
            db_stats: Vec::new(),
        })
    }

    async fn fetch_schema_erd(
        &self,
        database: &str,
        schema: &str,
    ) -> Result<ErdDiagram, CoreError> {
        let mut conn = self.pool.get_conn().await.map_err(map_mysql_err)?;
        let db_esc = database.replace('\'', "''");

        let fk_rows: Vec<Row> = conn
            .query(format!(
                "SELECT CONSTRAINT_NAME, TABLE_NAME, COLUMN_NAME, REFERENCED_TABLE_NAME, REFERENCED_COLUMN_NAME
                 FROM information_schema.KEY_COLUMN_USAGE
                 WHERE TABLE_SCHEMA = '{db_esc}' AND REFERENCED_TABLE_NAME IS NOT NULL"
            ))
            .await
            .map_err(map_mysql_err)?;

        let mut fk_set: BTreeSet<(String, String)> = BTreeSet::new();
        let mut relations = Vec::new();
        for r in fk_rows {
            let name = row_string(&r, 0);
            let src_tbl = row_string(&r, 1);
            let src_col = row_string(&r, 2);
            let tgt_tbl = row_string(&r, 3);
            let tgt_col = row_string(&r, 4);
            fk_set.insert((src_tbl.clone(), src_col.clone()));
            relations.push(ErdRelation {
                name,
                source_table: src_tbl,
                source_column: src_col,
                target_table: tgt_tbl,
                target_column: tgt_col,
            });
        }

        let col_rows: Vec<Row> = conn
            .query(format!(
                "SELECT TABLE_NAME, COLUMN_NAME, DATA_TYPE, IS_NULLABLE, COLUMN_KEY
                 FROM information_schema.COLUMNS
                 WHERE TABLE_SCHEMA = '{db_esc}'
                 ORDER BY TABLE_NAME, ORDINAL_POSITION"
            ))
            .await
            .map_err(map_mysql_err)?;

        let mut tables_map: BTreeMap<String, Vec<ErdColumnInfo>> = BTreeMap::new();
        for r in col_rows {
            let tbl = row_string(&r, 0);
            let col = row_string(&r, 1);
            let is_fk = fk_set.contains(&(tbl.clone(), col.clone()));
            tables_map.entry(tbl).or_default().push(ErdColumnInfo {
                name: col,
                data_type: row_string(&r, 2),
                is_pk: row_string(&r, 4) == "PRI",
                is_fk,
                nullable: row_string(&r, 3) == "YES",
            });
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

    async fn close(&self) -> Result<(), CoreError> {
        let _ = self.pool.clone().disconnect().await;
        Ok(())
    }
}

fn mysql_capabilities() -> DatabaseCapabilities {
    DatabaseCapabilities {
        supports_transactions: true,
        supports_schemas: false,
        supports_procedures: true,
        supports_functions: true,
        supports_materialized_views: false,
        supports_explain_plan: true,
        supports_ssh_tunnel: false,
        supports_roles: true,
        supports_extensions: false,
    }
}

async fn test_mysql_like(
    profile: &ConnectionProfile,
    password: Option<&str>,
) -> Result<ConnectionTestResult, CoreError> {
    profile.validate()?;
    let started = Instant::now();
    let pool = Pool::new(build_opts(profile, password, None));
    let mut conn = pool.get_conn().await.map_err(map_mysql_err)?;
    let version: Option<String> = conn
        .query_first("SELECT VERSION()")
        .await
        .map_err(map_mysql_err)?;
    drop(conn);
    let _ = pool.disconnect().await;
    Ok(ConnectionTestResult {
        server_version: version.unwrap_or_else(|| "MySQL".into()),
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

async fn connect_mysql_like(
    profile: &ConnectionProfile,
    password: Option<&str>,
) -> Result<Arc<dyn DatabaseSession>, CoreError> {
    profile.validate()?;
    let pool = Pool::new(build_opts(profile, password, None));
    let mut conn = pool.get_conn().await.map_err(map_mysql_err)?;
    let version: Option<String> = conn
        .query_first("SELECT VERSION()")
        .await
        .map_err(map_mysql_err)?;
    drop(conn);
    Ok(Arc::new(MySqlSession {
        profile: profile.clone(),
        server_version: version.unwrap_or_else(|| "MySQL".into()),
        pool,
    }))
}

/// Implementação do contrato `DatabaseDriver` para MySQL.
#[derive(Debug, Default)]
pub struct MySqlDriver;

#[async_trait]
impl DatabaseDriver for MySqlDriver {
    fn id(&self) -> &'static str {
        "mysql"
    }

    fn kind(&self) -> DriverKind {
        DriverKind::MySql
    }

    fn display_name(&self) -> &'static str {
        "MySQL"
    }

    fn default_port(&self) -> Option<u16> {
        Some(3306)
    }

    fn capabilities(&self) -> DatabaseCapabilities {
        mysql_capabilities()
    }

    async fn test_connection(
        &self,
        profile: &ConnectionProfile,
        password: Option<&str>,
    ) -> Result<ConnectionTestResult, CoreError> {
        test_mysql_like(profile, password).await
    }

    async fn connect(
        &self,
        profile: &ConnectionProfile,
        password: Option<&str>,
    ) -> Result<Arc<dyn DatabaseSession>, CoreError> {
        connect_mysql_like(profile, password).await
    }
}

/// Implementação do contrato `DatabaseDriver` para MariaDB.
#[derive(Debug, Default)]
pub struct MariaDbDriver;

#[async_trait]
impl DatabaseDriver for MariaDbDriver {
    fn id(&self) -> &'static str {
        "mariadb"
    }

    fn kind(&self) -> DriverKind {
        DriverKind::MariaDb
    }

    fn display_name(&self) -> &'static str {
        "MariaDB"
    }

    fn default_port(&self) -> Option<u16> {
        Some(3306)
    }

    fn capabilities(&self) -> DatabaseCapabilities {
        mysql_capabilities()
    }

    async fn test_connection(
        &self,
        profile: &ConnectionProfile,
        password: Option<&str>,
    ) -> Result<ConnectionTestResult, CoreError> {
        test_mysql_like(profile, password).await
    }

    async fn connect(
        &self,
        profile: &ConnectionProfile,
        password: Option<&str>,
    ) -> Result<Arc<dyn DatabaseSession>, CoreError> {
        connect_mysql_like(profile, password).await
    }
}

#[cfg(test)]
mod tests {
    use rust_dbeaver_core::DriverRegistry;

    use super::*;

    #[test]
    fn registers_mysql_and_mariadb_drivers() {
        let mut reg = DriverRegistry::new();
        reg.register(Arc::new(MySqlDriver));
        reg.register(Arc::new(MariaDbDriver));
        let ids: Vec<String> = reg.list().into_iter().map(|d| d.id).collect();
        assert_eq!(ids, vec!["mariadb", "mysql"]);
        assert_eq!(MySqlDriver.default_port(), Some(3306));
        assert_eq!(MariaDbDriver.default_port(), Some(3306));
        assert!(MySqlDriver.capabilities().supports_transactions);
    }
}
