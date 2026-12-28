//! Driver Microsoft SQL Server (Tiberius) do KORO - Database Studio.
//!
//! Implementa conexão assíncrona pure-Rust sobre o protocolo TDS (`tiberius`),
//! utilizando `tokio::net::TcpStream` + `tokio_util::compat`, com suporte a
//! introspecção de metadados, paginação T-SQL (`OFFSET/FETCH`), transações,
//! estrutura DDL, ER Diagram e monitoramento de sessões.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Instant;

use async_trait::async_trait;
use futures_util::stream::TryStreamExt;
use rust_dbeaver_core::{
    ActiveSessionInfo, CellValue, ColumnInfo, ColumnSpec, ConnectionProfile, ConnectionTestResult,
    ConstraintSpec, CoreError, DatabaseCapabilities, DatabaseDriver, DatabaseSession, DriverKind,
    ErdColumnInfo, ErdDiagram, ErdRelation, ErdTableNode, ForeignKeySpec, IndexSpec, MetadataNode,
    MetadataNodeKind, MetadataPath, MonitoringSnapshot, QueryResultSet, SslMode, TablePageRequest,
    TablePageResult, TableStructure, auto_layout_erd,
};
use tiberius::{AuthMethod, Client, ColumnData, Config, EncryptionLevel, QueryItem, Row};
use tokio::net::TcpStream;
use tokio::sync::Mutex;
use tokio_util::compat::{Compat, TokioAsyncWriteCompatExt};
use uuid::Uuid;

fn map_mssql_err(err: tiberius::error::Error) -> CoreError {
    CoreError::Connection(format!("SQL Server: {err}"))
}

fn quote_mssql_ident(name: &str) -> String {
    format!("[{}]", name.replace(']', "]]"))
}

fn escape_sql_literal(value: &str) -> String {
    value.replace('\'', "''")
}

/// Converte dias desde 01/01/0001 (ou 01/01/1900) para `(ano, mes, dia)` usando
/// o algoritmo civil de Howard Hinnant.
fn days_since_epoch_to_ymd(days: i64, start_year: i32) -> (i32, u32, u32) {
    // Dias entre 0001-01-01 / 1900-01-01 e 1970-01-01.
    let epoch_offset = match start_year {
        1900 => 25_567i64,
        1 => 719_162i64,
        _ => 0,
    };
    let z = days - epoch_offset + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year as i32, m as u32, d as u32)
}

fn format_hms_from_nanos(total_nanos: u64) -> String {
    let total_secs = total_nanos / 1_000_000_000;
    let hh = total_secs / 3600;
    let mm = (total_secs % 3600) / 60;
    let ss = total_secs % 60;
    let millis = (total_nanos % 1_000_000_000) / 1_000_000;
    if millis == 0 {
        format!("{hh:02}:{mm:02}:{ss:02}")
    } else {
        format!("{hh:02}:{mm:02}:{ss:02}.{millis:03}")
    }
}

fn time_to_nanos(increments: u64, scale: u8) -> u64 {
    if scale >= 9 {
        increments
    } else {
        increments.saturating_mul(10u64.pow(9 - u32::from(scale)))
    }
}

fn column_data_to_cell(data: &ColumnData<'_>) -> CellValue {
    match data {
        ColumnData::U8(v) => v
            .map(|n| CellValue::Int(i64::from(n)))
            .unwrap_or(CellValue::Null),
        ColumnData::I16(v) => v
            .map(|n| CellValue::Int(i64::from(n)))
            .unwrap_or(CellValue::Null),
        ColumnData::I32(v) => v
            .map(|n| CellValue::Int(i64::from(n)))
            .unwrap_or(CellValue::Null),
        ColumnData::I64(v) => v.map(CellValue::Int).unwrap_or(CellValue::Null),
        ColumnData::F32(v) => v
            .map(|n| CellValue::Float(f64::from(n)))
            .unwrap_or(CellValue::Null),
        ColumnData::F64(v) => v.map(CellValue::Float).unwrap_or(CellValue::Null),
        ColumnData::Bit(v) => v.map(CellValue::Bool).unwrap_or(CellValue::Null),
        ColumnData::String(v) => v
            .as_ref()
            .map(|s| CellValue::Text(s.to_string()))
            .unwrap_or(CellValue::Null),
        ColumnData::Guid(v) => v
            .map(|g| CellValue::Text(g.to_string()))
            .unwrap_or(CellValue::Null),
        ColumnData::Binary(v) => v
            .as_ref()
            .map(|b| CellValue::Text(format!("<{} bytes>", b.len())))
            .unwrap_or(CellValue::Null),
        ColumnData::Numeric(v) => v
            .map(|n| CellValue::Text(n.to_string()))
            .unwrap_or(CellValue::Null),
        ColumnData::Xml(v) => v
            .as_ref()
            .map(|x| CellValue::Text(x.to_string()))
            .unwrap_or(CellValue::Null),
        ColumnData::DateTime(v) => v
            .map(|dt| {
                let (y, m, d) = days_since_epoch_to_ymd(i64::from(dt.days()), 1900);
                let nanos = u64::from(dt.seconds_fragments()) * 1_000_000_000 / 300;
                CellValue::Text(format!(
                    "{y:04}-{m:02}-{d:02} {}",
                    format_hms_from_nanos(nanos)
                ))
            })
            .unwrap_or(CellValue::Null),
        ColumnData::SmallDateTime(v) => v
            .map(|dt| {
                let (y, m, d) = days_since_epoch_to_ymd(i64::from(dt.days()), 1900);
                let nanos = u64::from(dt.seconds_fragments()) * 60 * 1_000_000_000;
                CellValue::Text(format!(
                    "{y:04}-{m:02}-{d:02} {}",
                    format_hms_from_nanos(nanos)
                ))
            })
            .unwrap_or(CellValue::Null),
        ColumnData::Date(v) => v
            .map(|d| {
                let (y, m, day) = days_since_epoch_to_ymd(i64::from(d.days()), 1);
                CellValue::Text(format!("{y:04}-{m:02}-{day:02}"))
            })
            .unwrap_or(CellValue::Null),
        ColumnData::Time(v) => v
            .map(|t| {
                CellValue::Text(format_hms_from_nanos(time_to_nanos(
                    t.increments(),
                    t.scale(),
                )))
            })
            .unwrap_or(CellValue::Null),
        ColumnData::DateTime2(v) => v
            .map(|dt| {
                let (y, m, d) = days_since_epoch_to_ymd(i64::from(dt.date().days()), 1);
                let nanos = time_to_nanos(dt.time().increments(), dt.time().scale());
                CellValue::Text(format!(
                    "{y:04}-{m:02}-{d:02} {}",
                    format_hms_from_nanos(nanos)
                ))
            })
            .unwrap_or(CellValue::Null),
        ColumnData::DateTimeOffset(v) => v
            .map(|dto| {
                let dt = dto.datetime2();
                let (y, m, d) = days_since_epoch_to_ymd(i64::from(dt.date().days()), 1);
                let nanos = time_to_nanos(dt.time().increments(), dt.time().scale());
                let off = dto.offset();
                let sign = if off < 0 { '-' } else { '+' };
                let abs = off.abs();
                CellValue::Text(format!(
                    "{y:04}-{m:02}-{d:02} {} {sign}{:02}:{:02}",
                    format_hms_from_nanos(nanos),
                    abs / 60,
                    abs % 60
                ))
            })
            .unwrap_or(CellValue::Null),
    }
}

fn row_string(row: &Row, idx: usize) -> String {
    row.cells()
        .nth(idx)
        .map(|(_, v)| column_data_to_cell(v).display_text())
        .unwrap_or_default()
}

fn row_i64(row: &Row, idx: usize) -> i64 {
    row.cells()
        .nth(idx)
        .map(|(_, v)| match column_data_to_cell(v) {
            CellValue::Int(i) => i,
            CellValue::Float(f) => f as i64,
            CellValue::Text(s) => s.trim().parse().unwrap_or(0),
            _ => 0,
        })
        .unwrap_or(0)
}

fn build_config(profile: &ConnectionProfile, password: Option<&str>) -> Config {
    let mut config = Config::new();
    config.host(&profile.host);
    config.port(profile.port.unwrap_or(1433));
    if !profile.database.trim().is_empty() {
        config.database(profile.database.trim());
    }
    config.authentication(AuthMethod::sql_server(
        profile.username.trim(),
        password.unwrap_or_default(),
    ));
    match profile.ssl_mode {
        SslMode::Disable => {
            config.encryption(EncryptionLevel::Off);
            config.trust_cert();
        }
        SslMode::Prefer | SslMode::Require => {
            config.encryption(EncryptionLevel::Required);
            config.trust_cert();
        }
        SslMode::VerifyCa | SslMode::VerifyFull => {
            config.encryption(EncryptionLevel::Required);
        }
    }
    config
}

async fn open_client(
    profile: &ConnectionProfile,
    password: Option<&str>,
) -> Result<Client<Compat<TcpStream>>, CoreError> {
    let config = build_config(profile, password);
    let addr = config.get_addr();
    let timeout = std::time::Duration::from_secs(profile.connect_timeout_secs.max(1));
    let tcp = tokio::time::timeout(timeout, TcpStream::connect(&addr))
        .await
        .map_err(|_| CoreError::Connection(format!("SQL Server: timeout ao conectar em {addr}")))?
        .map_err(|e| CoreError::Connection(format!("SQL Server: falha TCP em {addr}: {e}")))?;
    let _ = tcp.set_nodelay(true);
    Client::connect(config, tcp.compat_write())
        .await
        .map_err(map_mssql_err)
}

/// Sessão ativa com Microsoft SQL Server sobre TDS.
pub struct SqlServerSession {
    profile: ConnectionProfile,
    server_version: String,
    client: Arc<Mutex<Client<Compat<TcpStream>>>>,
}

impl SqlServerSession {
    async fn query_rows(&self, sql: &str, max_rows: usize) -> Result<QueryResultSet, CoreError> {
        let started = Instant::now();
        let mut client = self.client.lock().await;
        let mut stream = client.simple_query(sql).await.map_err(map_mssql_err)?;

        let mut columns = Vec::new();
        let mut rows = Vec::new();
        let mut truncated = false;

        while let Some(item) = stream.try_next().await.map_err(map_mssql_err)? {
            match item {
                QueryItem::Metadata(meta) if columns.is_empty() => {
                    columns = meta
                        .columns()
                        .iter()
                        .map(|c| ColumnInfo {
                            name: c.name().to_string(),
                            type_name: format!("{:?}", c.column_type()),
                        })
                        .collect();
                }
                QueryItem::Row(row) => {
                    if columns.is_empty() {
                        columns = row
                            .columns()
                            .iter()
                            .map(|c| ColumnInfo {
                                name: c.name().to_string(),
                                type_name: format!("{:?}", c.column_type()),
                            })
                            .collect();
                    }
                    if rows.len() < max_rows {
                        let values = row.cells().map(|(_, v)| column_data_to_cell(v)).collect();
                        rows.push(values);
                    } else {
                        truncated = true;
                    }
                }
                _ => {}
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
        database: &str,
        schema: &str,
        table: &str,
    ) -> Result<Vec<String>, CoreError> {
        let db = quote_mssql_ident(database);
        let sql = format!(
            "SELECT kcu.COLUMN_NAME \
             FROM {db}.INFORMATION_SCHEMA.TABLE_CONSTRAINTS tc \
             JOIN {db}.INFORMATION_SCHEMA.KEY_COLUMN_USAGE kcu \
               ON tc.CONSTRAINT_NAME = kcu.CONSTRAINT_NAME \
              AND tc.TABLE_SCHEMA = kcu.TABLE_SCHEMA \
              AND tc.TABLE_NAME = kcu.TABLE_NAME \
             WHERE tc.CONSTRAINT_TYPE = 'PRIMARY KEY' \
               AND tc.TABLE_SCHEMA = '{}' \
               AND tc.TABLE_NAME = '{}' \
             ORDER BY kcu.ORDINAL_POSITION",
            escape_sql_literal(schema),
            escape_sql_literal(table)
        );
        self.fetch_single_column(&sql).await
    }
}

#[async_trait]
impl DatabaseSession for SqlServerSession {
    fn profile_id(&self) -> Uuid {
        self.profile.id
    }

    fn server_version(&self) -> &str {
        &self.server_version
    }

    async fn ping(&self) -> Result<(), CoreError> {
        let _ = self.query_rows("SELECT 1", 1).await?;
        Ok(())
    }

    async fn list_children(&self, path: &MetadataPath) -> Result<Vec<MetadataNode>, CoreError> {
        let pid = self.profile.id;
        match path {
            MetadataPath::Connection => {
                let dbs = self
                    .fetch_single_column("SELECT name FROM sys.databases ORDER BY name")
                    .await?;
                Ok(dbs
                    .into_iter()
                    .map(|db| {
                        MetadataNode::branch(
                            pid,
                            format!("{pid}:db:{db}"),
                            db.clone(),
                            MetadataNodeKind::Database,
                            Some(db.clone()),
                            None,
                            MetadataPath::Database { database: db },
                        )
                    })
                    .collect())
            }
            MetadataPath::Database { database } => {
                let db = quote_mssql_ident(database);
                let sql = format!(
                    "SELECT name FROM {db}.sys.schemas \
                     WHERE name NOT IN ('sys', 'INFORMATION_SCHEMA', 'guest', 'db_owner', \
                       'db_accessadmin', 'db_securityadmin', 'db_ddladmin', 'db_backupoperator', \
                       'db_datareader', 'db_datawriter', 'db_denydatareader', 'db_denydatawriter') \
                     ORDER BY name"
                );
                let schemas = self.fetch_single_column(&sql).await.unwrap_or_default();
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
                    "Roles",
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
                let db = quote_mssql_ident(database);
                let sql = format!(
                    "SELECT name FROM {db}.sys.database_principals \
                     WHERE type IN ('R', 'S', 'U') AND name NOT LIKE '##%' \
                     ORDER BY name"
                );
                let roles = self.fetch_single_column(&sql).await.unwrap_or_default();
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
                let db = quote_mssql_ident(database);
                let sch = escape_sql_literal(schema);
                let sql = match kind {
                    MetadataNodeKind::Table => format!(
                        "SELECT TABLE_NAME FROM {db}.INFORMATION_SCHEMA.TABLES \
                         WHERE TABLE_SCHEMA = '{sch}' AND TABLE_TYPE = 'BASE TABLE' \
                         ORDER BY TABLE_NAME"
                    ),
                    MetadataNodeKind::View => format!(
                        "SELECT TABLE_NAME FROM {db}.INFORMATION_SCHEMA.TABLES \
                         WHERE TABLE_SCHEMA = '{sch}' AND TABLE_TYPE = 'VIEW' \
                         ORDER BY TABLE_NAME"
                    ),
                    MetadataNodeKind::Sequence => format!(
                        "SELECT s.name FROM {db}.sys.sequences s \
                         JOIN {db}.sys.schemas sc ON sc.schema_id = s.schema_id \
                         WHERE sc.name = '{sch}' ORDER BY s.name"
                    ),
                    MetadataNodeKind::Function => format!(
                        "SELECT ROUTINE_NAME FROM {db}.INFORMATION_SCHEMA.ROUTINES \
                         WHERE ROUTINE_SCHEMA = '{sch}' AND ROUTINE_TYPE = 'FUNCTION' \
                         ORDER BY ROUTINE_NAME"
                    ),
                    MetadataNodeKind::Procedure => format!(
                        "SELECT ROUTINE_NAME FROM {db}.INFORMATION_SCHEMA.ROUTINES \
                         WHERE ROUTINE_SCHEMA = '{sch}' AND ROUTINE_TYPE = 'PROCEDURE' \
                         ORDER BY ROUTINE_NAME"
                    ),
                    _ => return Ok(Vec::new()),
                };
                let names = self.fetch_single_column(&sql).await?;
                Ok(names
                    .into_iter()
                    .map(|name| {
                        if matches!(kind, MetadataNodeKind::Table | MetadataNodeKind::View) {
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
                let db = quote_mssql_ident(database);
                let sch = escape_sql_literal(schema);
                let tbl = escape_sql_literal(table);
                let mut nodes = Vec::new();

                let col_sql = format!(
                    "SELECT COLUMN_NAME, DATA_TYPE, IS_NULLABLE \
                     FROM {db}.INFORMATION_SCHEMA.COLUMNS \
                     WHERE TABLE_SCHEMA = '{sch}' AND TABLE_NAME = '{tbl}' \
                     ORDER BY ORDINAL_POSITION"
                );
                if let Ok(rs) = self.query_rows(&col_sql, 2000).await {
                    for row in rs.rows {
                        let col = row.first().map(CellValue::display_text).unwrap_or_default();
                        let dtype = row.get(1).map(CellValue::display_text).unwrap_or_default();
                        let nullable = row
                            .get(2)
                            .map(|v| v.display_text().eq_ignore_ascii_case("YES"))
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
                    "SELECT i.name, i.is_unique, i.is_primary_key \
                     FROM {db}.sys.indexes i \
                     JOIN {db}.sys.tables t ON t.object_id = i.object_id \
                     JOIN {db}.sys.schemas s ON s.schema_id = t.schema_id \
                     WHERE s.name = '{sch}' AND t.name = '{tbl}' AND i.name IS NOT NULL \
                     ORDER BY i.name"
                );
                if let Ok(rs) = self.query_rows(&idx_sql, 500).await {
                    for row in rs.rows {
                        let name = row.first().map(CellValue::display_text).unwrap_or_default();
                        let is_unique = matches!(row.get(1), Some(CellValue::Bool(true)));
                        let is_pk = matches!(row.get(2), Some(CellValue::Bool(true)));
                        let kind = if is_pk {
                            MetadataNodeKind::PrimaryKey
                        } else {
                            MetadataNodeKind::Index
                        };
                        let detail = if is_pk {
                            "PRIMARY KEY"
                        } else if is_unique {
                            "UNIQUE"
                        } else {
                            "INDEX"
                        };
                        nodes.push(MetadataNode::leaf(
                            pid,
                            format!("{pid}:{database}:{schema}:{table}:idx:{name}"),
                            name,
                            kind,
                            Some(database.clone()),
                            Some(schema.clone()),
                            Some(detail.to_string()),
                        ));
                    }
                }

                let fk_sql = format!(
                    "SELECT fk.name FROM {db}.sys.foreign_keys fk \
                     JOIN {db}.sys.tables t ON t.object_id = fk.parent_object_id \
                     JOIN {db}.sys.schemas s ON s.schema_id = t.schema_id \
                     WHERE s.name = '{sch}' AND t.name = '{tbl}' \
                     ORDER BY fk.name"
                );
                if let Ok(fks) = self.fetch_single_column(&fk_sql).await {
                    for name in fks {
                        nodes.push(MetadataNode::leaf(
                            pid,
                            format!("{pid}:{database}:{schema}:{table}:fk:{name}"),
                            name,
                            MetadataNodeKind::ForeignKey,
                            Some(database.clone()),
                            Some(schema.clone()),
                            Some("FOREIGN KEY".to_string()),
                        ));
                    }
                }

                let trg_sql = format!(
                    "SELECT tr.name FROM {db}.sys.triggers tr \
                     JOIN {db}.sys.tables t ON t.object_id = tr.parent_id \
                     JOIN {db}.sys.schemas s ON s.schema_id = t.schema_id \
                     WHERE s.name = '{sch}' AND t.name = '{tbl}' \
                     ORDER BY tr.name"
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
        let returns_rows = trimmed.starts_with("SELECT")
            || trimmed.starts_with("WITH")
            || trimmed.starts_with("EXEC")
            || trimmed.starts_with("DECLARE");

        if returns_rows {
            return self.query_rows(sql, max_rows).await;
        }

        let started = Instant::now();
        let mut client = self.client.lock().await;
        let res = client.execute(sql, &[]).await.map_err(map_mssql_err)?;
        Ok(QueryResultSet {
            statement: sql.to_string(),
            columns: Vec::new(),
            rows: Vec::new(),
            rows_affected: Some(res.total()),
            elapsed_ms: started.elapsed().as_millis() as u64,
            truncated: false,
        })
    }

    async fn cancel_running(&self) -> Result<(), CoreError> {
        Err(CoreError::NotImplemented(
            "Cancelamento ativo não disponível neste driver SQL Server.".into(),
        ))
    }

    async fn fetch_table_page(
        &self,
        request: &TablePageRequest,
    ) -> Result<TablePageResult, CoreError> {
        let db = quote_mssql_ident(&request.database);
        let sch = quote_mssql_ident(&request.schema);
        let tbl = quote_mssql_ident(&request.table);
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
                quote_mssql_ident(&sort.column),
                sort.direction.as_sql()
            ),
            _ => " ORDER BY (SELECT NULL)".to_string(),
        };

        let sql = format!(
            "SELECT * FROM {db}.{sch}.{tbl}{where_clause}{order_clause} \
             OFFSET {offset} ROWS FETCH NEXT {limit} ROWS ONLY"
        );
        let mut result_set = self.query_rows(&sql, limit).await?;
        let has_more = result_set.rows.len() > request.page_size;
        if has_more {
            result_set.rows.truncate(request.page_size);
        }
        result_set.truncated = false;

        let primary_key_columns = self
            .fetch_primary_keys(&request.database, &request.schema, &request.table)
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
        database: &str,
        statements: &[String],
    ) -> Result<u64, CoreError> {
        let mut client = self.client.lock().await;
        if !database.trim().is_empty() {
            client
                .execute(format!("USE {}", quote_mssql_ident(database)), &[])
                .await
                .map_err(map_mssql_err)?;
        }
        client
            .execute("BEGIN TRANSACTION", &[])
            .await
            .map_err(map_mssql_err)?;

        let mut affected = 0u64;
        for stmt in statements {
            match client.execute(stmt.as_str(), &[]).await {
                Ok(res) => affected = affected.saturating_add(res.total()),
                Err(err) => {
                    let _ = client.execute("ROLLBACK TRANSACTION", &[]).await;
                    return Err(map_mssql_err(err));
                }
            }
        }
        client
            .execute("COMMIT TRANSACTION", &[])
            .await
            .map_err(map_mssql_err)?;
        Ok(affected)
    }

    async fn fetch_table_structure(
        &self,
        database: &str,
        schema: &str,
        table: &str,
    ) -> Result<TableStructure, CoreError> {
        let db = quote_mssql_ident(database);
        let sch = escape_sql_literal(schema);
        let tbl = escape_sql_literal(table);
        let pk_set: BTreeSet<String> = self
            .fetch_primary_keys(database, schema, table)
            .await
            .unwrap_or_default()
            .into_iter()
            .collect();

        let col_sql = format!(
            "SELECT COLUMN_NAME, DATA_TYPE, IS_NULLABLE, COLUMN_DEFAULT \
             FROM {db}.INFORMATION_SCHEMA.COLUMNS \
             WHERE TABLE_SCHEMA = '{sch}' AND TABLE_NAME = '{tbl}' \
             ORDER BY ORDINAL_POSITION"
        );
        let col_rs = self.query_rows(&col_sql, 2000).await?;
        let columns = col_rs
            .rows
            .into_iter()
            .map(|row| {
                let name = row.first().map(CellValue::display_text).unwrap_or_default();
                let data_type = row.get(1).map(CellValue::display_text).unwrap_or_default();
                let not_null = row
                    .get(2)
                    .map(|v| v.display_text().eq_ignore_ascii_case("NO"))
                    .unwrap_or(false);
                let default_expr = row.get(3).and_then(|v| match v {
                    CellValue::Null => None,
                    other => Some(other.display_text()),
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
            "SELECT fk.name, pc.name, rs.name, rt.name, rc.name \
             FROM {db}.sys.foreign_keys fk \
             JOIN {db}.sys.foreign_key_columns fkc ON fkc.constraint_object_id = fk.object_id \
             JOIN {db}.sys.tables pt ON pt.object_id = fk.parent_object_id \
             JOIN {db}.sys.schemas ps ON ps.schema_id = pt.schema_id \
             JOIN {db}.sys.columns pc ON pc.object_id = pt.object_id AND pc.column_id = fkc.parent_column_id \
             JOIN {db}.sys.tables rt ON rt.object_id = fk.referenced_object_id \
             JOIN {db}.sys.schemas rs ON rs.schema_id = rt.schema_id \
             JOIN {db}.sys.columns rc ON rc.object_id = rt.object_id AND rc.column_id = fkc.referenced_column_id \
             WHERE ps.name = '{sch}' AND pt.name = '{tbl}' \
             ORDER BY fk.name"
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
            "SELECT i.name, i.is_unique, c.name \
             FROM {db}.sys.indexes i \
             JOIN {db}.sys.index_columns ic ON ic.object_id = i.object_id AND ic.index_id = i.index_id \
             JOIN {db}.sys.columns c ON c.object_id = ic.object_id AND c.column_id = ic.column_id \
             JOIN {db}.sys.tables t ON t.object_id = i.object_id \
             JOIN {db}.sys.schemas s ON s.schema_id = t.schema_id \
             WHERE s.name = '{sch}' AND t.name = '{tbl}' AND i.name IS NOT NULL AND ic.is_included_column = 0 \
             ORDER BY i.name, ic.key_ordinal"
        );
        let mut idx_map: BTreeMap<String, (bool, Vec<String>)> = BTreeMap::new();
        if let Ok(rs) = self.query_rows(&idx_sql, 1000).await {
            for r in rs.rows {
                let name = r.first().map(CellValue::display_text).unwrap_or_default();
                let unique = matches!(r.get(1), Some(CellValue::Bool(true)));
                let col = r.get(2).map(CellValue::display_text).unwrap_or_default();
                let entry = idx_map.entry(name).or_insert((unique, Vec::new()));
                entry.1.push(col);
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

        let chk_sql = format!(
            "SELECT cc.name, cc.definition \
             FROM {db}.sys.check_constraints cc \
             JOIN {db}.sys.tables t ON t.object_id = cc.parent_object_id \
             JOIN {db}.sys.schemas s ON s.schema_id = t.schema_id \
             WHERE s.name = '{sch}' AND t.name = '{tbl}' \
             ORDER BY cc.name"
        );
        let constraints = self
            .query_rows(&chk_sql, 200)
            .await
            .map(|rs| {
                rs.rows
                    .into_iter()
                    .map(|r| ConstraintSpec {
                        name: r.first().map(CellValue::display_text).unwrap_or_default(),
                        kind: "CHECK".to_string(),
                        definition: r.get(1).map(CellValue::display_text).unwrap_or_default(),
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

    async fn fetch_schema_erd(
        &self,
        database: &str,
        schema: &str,
    ) -> Result<ErdDiagram, CoreError> {
        let db = quote_mssql_ident(database);
        let sch = escape_sql_literal(schema);

        let tbl_sql = format!(
            "SELECT TABLE_NAME FROM {db}.INFORMATION_SCHEMA.TABLES \
             WHERE TABLE_SCHEMA = '{sch}' AND TABLE_TYPE = 'BASE TABLE' \
             ORDER BY TABLE_NAME"
        );
        let table_names = self.fetch_single_column(&tbl_sql).await?;

        let pk_sql = format!(
            "SELECT tc.TABLE_NAME, kcu.COLUMN_NAME \
             FROM {db}.INFORMATION_SCHEMA.TABLE_CONSTRAINTS tc \
             JOIN {db}.INFORMATION_SCHEMA.KEY_COLUMN_USAGE kcu \
               ON tc.CONSTRAINT_NAME = kcu.CONSTRAINT_NAME AND tc.TABLE_SCHEMA = kcu.TABLE_SCHEMA \
             WHERE tc.CONSTRAINT_TYPE = 'PRIMARY KEY' AND tc.TABLE_SCHEMA = '{sch}'"
        );
        let mut pks: BTreeSet<(String, String)> = BTreeSet::new();
        if let Ok(rs) = self.query_rows(&pk_sql, 5000).await {
            for r in rs.rows {
                let t = r.first().map(CellValue::display_text).unwrap_or_default();
                let c = r.get(1).map(CellValue::display_text).unwrap_or_default();
                pks.insert((t, c));
            }
        }

        let fk_sql = format!(
            "SELECT fk.name, pt.name, pc.name, rt.name, rc.name \
             FROM {db}.sys.foreign_keys fk \
             JOIN {db}.sys.foreign_key_columns fkc ON fkc.constraint_object_id = fk.object_id \
             JOIN {db}.sys.tables pt ON pt.object_id = fk.parent_object_id \
             JOIN {db}.sys.schemas ps ON ps.schema_id = pt.schema_id \
             JOIN {db}.sys.columns pc ON pc.object_id = pt.object_id AND pc.column_id = fkc.parent_column_id \
             JOIN {db}.sys.tables rt ON rt.object_id = fk.referenced_object_id \
             JOIN {db}.sys.columns rc ON rc.object_id = rt.object_id AND rc.column_id = fkc.referenced_column_id \
             WHERE ps.name = '{sch}'"
        );
        let mut relations = Vec::new();
        let mut fk_cols: BTreeSet<(String, String)> = BTreeSet::new();
        if let Ok(rs) = self.query_rows(&fk_sql, 2000).await {
            for r in rs.rows {
                let name = r.first().map(CellValue::display_text).unwrap_or_default();
                let from_table = r.get(1).map(CellValue::display_text).unwrap_or_default();
                let from_col = r.get(2).map(CellValue::display_text).unwrap_or_default();
                let to_table = r.get(3).map(CellValue::display_text).unwrap_or_default();
                let to_col = r.get(4).map(CellValue::display_text).unwrap_or_default();
                fk_cols.insert((from_table.clone(), from_col.clone()));
                relations.push(ErdRelation {
                    name,
                    source_table: from_table,
                    source_column: from_col,
                    target_table: to_table,
                    target_column: to_col,
                });
            }
        }

        let col_sql = format!(
            "SELECT TABLE_NAME, COLUMN_NAME, DATA_TYPE, IS_NULLABLE \
             FROM {db}.INFORMATION_SCHEMA.COLUMNS \
             WHERE TABLE_SCHEMA = '{sch}' \
             ORDER BY TABLE_NAME, ORDINAL_POSITION"
        );
        let mut cols_by_table: BTreeMap<String, Vec<ErdColumnInfo>> = BTreeMap::new();
        if let Ok(rs) = self.query_rows(&col_sql, 10_000).await {
            for r in rs.rows {
                let t = r.first().map(CellValue::display_text).unwrap_or_default();
                let c = r.get(1).map(CellValue::display_text).unwrap_or_default();
                let dt = r.get(2).map(CellValue::display_text).unwrap_or_default();
                let nullable = r
                    .get(3)
                    .map(|v| v.display_text().eq_ignore_ascii_case("YES"))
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
        let mut client = self.client.lock().await;
        let sql = "SELECT s.session_id, s.login_name, DB_NAME(r.database_id), \
                   s.host_name, s.status, COALESCE(r.wait_type, ''), \
                   COALESCE(r.total_elapsed_time, 0), COALESCE(t.text, '') \
                   FROM sys.dm_exec_sessions s \
                   LEFT JOIN sys.dm_exec_requests r ON r.session_id = s.session_id \
                   OUTER APPLY sys.dm_exec_sql_text(r.sql_handle) t \
                   WHERE s.is_user_process = 1 \
                   ORDER BY s.session_id";
        let mut sessions = Vec::new();
        if let Ok(mut stream) = client.simple_query(sql).await {
            while let Ok(Some(item)) = stream.try_next().await {
                if let QueryItem::Row(row) = item {
                    sessions.push(ActiveSessionInfo {
                        pid: row_i64(&row, 0) as i32,
                        user: row_string(&row, 1),
                        database: row_string(&row, 2),
                        client_addr: row_string(&row, 3),
                        state: row_string(&row, 4),
                        wait_event: row_string(&row, 5),
                        duration_ms: row_i64(&row, 6),
                        query: row_string(&row, 7),
                    });
                }
            }
        }
        Ok(MonitoringSnapshot {
            server_version: self.server_version.clone(),
            sessions,
            locks: Vec::new(),
            db_stats: Vec::new(),
        })
    }

    async fn control_session_backend(&self, pid: i32, terminate: bool) -> Result<bool, CoreError> {
        if !terminate {
            return Err(CoreError::NotImplemented(
                "No SQL Server utilize Encerrar (KILL) para finalizar uma sessão.".into(),
            ));
        }
        let mut client = self.client.lock().await;
        client
            .execute(format!("KILL {pid}"), &[])
            .await
            .map_err(map_mssql_err)?;
        Ok(true)
    }

    async fn close(&self) -> Result<(), CoreError> {
        Ok(())
    }
}

/// Driver nativo para Microsoft SQL Server via protocolo TDS (`tiberius`).
pub struct SqlServerDriver;

#[async_trait]
impl DatabaseDriver for SqlServerDriver {
    fn id(&self) -> &'static str {
        "mssql"
    }

    fn kind(&self) -> DriverKind {
        DriverKind::SqlServer
    }

    fn display_name(&self) -> &'static str {
        "Microsoft SQL Server"
    }

    fn default_port(&self) -> Option<u16> {
        Some(1433)
    }

    fn capabilities(&self) -> DatabaseCapabilities {
        DatabaseCapabilities {
            supports_transactions: true,
            supports_schemas: true,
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
        let started = Instant::now();
        let mut client = open_client(profile, password).await?;
        let row = client
            .simple_query("SELECT @@VERSION")
            .await
            .map_err(map_mssql_err)?
            .into_row()
            .await
            .map_err(map_mssql_err)?;
        let version = row
            .map(|r| {
                row_string(&r, 0)
                    .lines()
                    .next()
                    .unwrap_or("SQL Server")
                    .to_string()
            })
            .unwrap_or_else(|| "SQL Server".to_string());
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
        let mut client = open_client(profile, password).await?;
        let row = client
            .simple_query("SELECT @@VERSION")
            .await
            .map_err(map_mssql_err)?
            .into_row()
            .await
            .map_err(map_mssql_err)?;
        let server_version = row
            .map(|r| {
                row_string(&r, 0)
                    .lines()
                    .next()
                    .unwrap_or("SQL Server")
                    .to_string()
            })
            .unwrap_or_else(|| "SQL Server".to_string());
        Ok(Arc::new(SqlServerSession {
            profile: profile.clone(),
            server_version,
            client: Arc::new(Mutex::new(client)),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_dbeaver_core::DriverRegistry;

    #[test]
    fn registers_mssql_driver_with_expected_defaults() {
        let mut registry = DriverRegistry::new();
        registry.register(Arc::new(SqlServerDriver));
        let driver = registry.get("mssql").expect("driver mssql registrado");
        assert_eq!(driver.kind(), DriverKind::SqlServer);
        assert_eq!(driver.default_port(), Some(1433));
        assert!(driver.capabilities().supports_schemas);
        assert!(driver.capabilities().supports_transactions);
        assert!(driver.capabilities().supports_procedures);
        assert!(driver.capabilities().supports_roles);
    }
}
