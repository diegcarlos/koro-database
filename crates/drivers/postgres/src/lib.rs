//! Driver PostgreSQL de referência do RustDBeaver.
//!
//! Implementa conexão assíncrona real com `tokio-postgres`, suporte a SSL/TLS
//! via `rustls`, medição de latência, verificação de credenciais e introspecção
//! completa de metadados (`pg_catalog` e `information_schema`) sob demanda.

mod connection;
mod metadata;
mod tools;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use async_trait::async_trait;
use futures_util::TryStreamExt;
use rust_dbeaver_core::{
    CellValue, ColumnInfo, ConnectionProfile, ConnectionTestResult, CoreError,
    DatabaseCapabilities, DatabaseDriver, DatabaseSession, DriverKind, ErdDiagram, ExecutionPlan,
    MetadataNode, MetadataPath, MonitoringSnapshot, QueryResultSet, RolesSnapshot,
    TablePageRequest, TablePageResult, TableStructure, quote_pg_ident,
};
use tokio::sync::Mutex;
use tokio::task::JoinHandle;
use tokio_postgres::{Client, NoTls, SimpleQueryMessage};
use uuid::Uuid;

use crate::connection::{map_pg_error, open_pg_client};

/// Sessão PostgreSQL ativa com cache de clientes por database para introspecção.
pub struct PostgresSession {
    profile: ConnectionProfile,
    password: Option<String>,
    server_version: String,
    primary_client: Arc<Client>,
    db_clients: Mutex<HashMap<String, (Arc<Client>, JoinHandle<()>)>>,
    primary_task: Mutex<Option<JoinHandle<()>>>,
}

impl PostgresSession {
    /// Retorna um cliente conectado ao `database` informado, abrindo sob demanda.
    async fn client_for_database(&self, database: &str) -> Result<Arc<Client>, CoreError> {
        if database == self.profile.database {
            return Ok(Arc::clone(&self.primary_client));
        }

        let mut map = self.db_clients.lock().await;
        if let Some((client, _)) = map.get(database) {
            if !client.is_closed() {
                return Ok(Arc::clone(client));
            }
        }

        let (client, handle) =
            open_pg_client(&self.profile, self.password.as_deref(), Some(database)).await?;
        map.insert(database.to_string(), (Arc::clone(&client), handle));
        Ok(client)
    }

    async fn run_simple_query_on_client(
        client: &Client,
        sql: &str,
        max_rows: usize,
        known_col_types: Option<&[(String, String)]>,
    ) -> Result<QueryResultSet, CoreError> {
        let started = Instant::now();
        let prepared_types: Vec<(String, String)> = match known_col_types {
            Some(types) => types.to_vec(),
            None => match client.prepare(sql).await {
                Ok(stmt) => stmt
                    .columns()
                    .iter()
                    .map(|c| (c.name().to_string(), c.type_().name().to_string()))
                    .collect(),
                Err(_) => Vec::new(),
            },
        };

        let stream = client.simple_query_raw(sql).await.map_err(map_pg_error)?;
        let mut stream = std::pin::pin!(stream);

        let mut columns: Vec<ColumnInfo> = Vec::new();
        let mut rows: Vec<Vec<CellValue>> = Vec::new();
        let mut rows_affected: Option<u64> = None;
        let mut truncated = false;

        while let Some(msg) = stream.try_next().await.map_err(map_pg_error)? {
            match msg {
                SimpleQueryMessage::RowDescription(desc) => {
                    if columns.is_empty() {
                        columns = desc
                            .iter()
                            .enumerate()
                            .map(|(idx, col)| {
                                let col_name = col.name().to_string();
                                let type_name = prepared_types
                                    .iter()
                                    .find(|(n, _)| n == &col_name)
                                    .or_else(|| prepared_types.get(idx))
                                    .map(|(_, t)| t.clone())
                                    .unwrap_or_else(|| "text".to_string());
                                ColumnInfo {
                                    name: col_name,
                                    type_name,
                                }
                            })
                            .collect();
                    }
                }
                SimpleQueryMessage::Row(row) => {
                    if columns.is_empty() {
                        columns = (0..row.len())
                            .map(|idx| {
                                let col_name = row.columns()[idx].name().to_string();
                                let type_name = prepared_types
                                    .iter()
                                    .find(|(n, _)| n == &col_name)
                                    .or_else(|| prepared_types.get(idx))
                                    .map(|(_, t)| t.clone())
                                    .unwrap_or_else(|| "text".to_string());
                                ColumnInfo {
                                    name: col_name,
                                    type_name,
                                }
                            })
                            .collect();
                    }
                    if rows.len() >= max_rows {
                        truncated = true;
                        break;
                    }
                    let values = (0..row.len())
                        .map(|idx| match row.get(idx) {
                            Some(val) => CellValue::Text(val.to_string()),
                            None => CellValue::Null,
                        })
                        .collect();
                    rows.push(values);
                }
                SimpleQueryMessage::CommandComplete(count) => {
                    rows_affected = Some(count);
                }
                _ => {}
            }
        }

        let elapsed_ms = started.elapsed().as_millis() as u64;
        Ok(QueryResultSet {
            statement: sql.to_string(),
            columns,
            rows,
            rows_affected,
            elapsed_ms,
            truncated,
        })
    }
}

#[async_trait]
impl DatabaseSession for PostgresSession {
    fn profile_id(&self) -> Uuid {
        self.profile.id
    }

    fn server_version(&self) -> &str {
        &self.server_version
    }

    async fn ping(&self) -> Result<(), CoreError> {
        self.primary_client
            .simple_query("SELECT 1")
            .await
            .map_err(map_pg_error)?;
        Ok(())
    }

    async fn list_children(&self, path: &MetadataPath) -> Result<Vec<MetadataNode>, CoreError> {
        match path {
            MetadataPath::Connection => {
                metadata::list_databases(&self.primary_client, self.profile.id).await
            }
            MetadataPath::Database { database } => {
                let client = self.client_for_database(database).await?;
                metadata::list_database_children(&client, self.profile.id, database).await
            }
            MetadataPath::ServerCategory { database, kind } => {
                let client = self.client_for_database(database).await?;
                metadata::list_server_category(&client, self.profile.id, database, *kind).await
            }
            MetadataPath::Schema { database, schema } => Ok(metadata::list_schema_folders(
                self.profile.id,
                database,
                schema,
            )),
            MetadataPath::Category {
                database,
                schema,
                kind,
            } => {
                let client = self.client_for_database(database).await?;
                metadata::list_category_objects(&client, self.profile.id, database, schema, *kind)
                    .await
            }
            MetadataPath::Table {
                database,
                schema,
                table,
            } => {
                let client = self.client_for_database(database).await?;
                metadata::list_table_children(&client, self.profile.id, database, schema, table)
                    .await
            }
            MetadataPath::Leaf => Ok(Vec::new()),
        }
    }

    async fn execute_query(&self, sql: &str, max_rows: usize) -> Result<QueryResultSet, CoreError> {
        Self::run_simple_query_on_client(&self.primary_client, sql, max_rows, None).await
    }

    async fn cancel_running(&self) -> Result<(), CoreError> {
        self.primary_client
            .cancel_token()
            .cancel_query(NoTls)
            .await
            .map_err(map_pg_error)
    }

    async fn fetch_table_page(
        &self,
        request: &TablePageRequest,
    ) -> Result<TablePageResult, CoreError> {
        let client = self.client_for_database(&request.database).await?;
        let (pk_columns, col_types) = tokio::try_join!(
            metadata::fetch_primary_key_columns(&client, &request.schema, &request.table),
            metadata::fetch_table_column_types(&client, &request.schema, &request.table),
        )?;

        let page_size = request.page_size.max(1);
        let offset = request.page.saturating_mul(page_size);
        let qualified = format!(
            "{}.{}",
            quote_pg_ident(&request.schema),
            quote_pg_ident(&request.table)
        );
        let mut sql = format!("SELECT * FROM {qualified}");
        let filter = request.filter_where.trim();
        if !filter.is_empty() {
            sql.push_str(&format!(" WHERE {filter}"));
        }
        if let Some(sort) = &request.sort {
            sql.push_str(&format!(
                " ORDER BY {} {}",
                quote_pg_ident(&sort.column),
                sort.direction.as_sql()
            ));
        }
        sql.push_str(&format!(" LIMIT {} OFFSET {}", page_size + 1, offset));

        let mut result =
            Self::run_simple_query_on_client(&client, &sql, page_size + 1, Some(&col_types))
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
        let client = self.client_for_database(database).await?;
        client.batch_execute("BEGIN").await.map_err(map_pg_error)?;

        let mut total_affected = 0u64;
        for stmt in statements {
            match client.execute(stmt.as_str(), &[]).await {
                Ok(count) => total_affected += count,
                Err(err) => {
                    let _ = client.batch_execute("ROLLBACK").await;
                    return Err(map_pg_error(err));
                }
            }
        }

        client.batch_execute("COMMIT").await.map_err(map_pg_error)?;
        Ok(total_affected)
    }

    async fn fetch_table_structure(
        &self,
        database: &str,
        schema: &str,
        table: &str,
    ) -> Result<TableStructure, CoreError> {
        let client = self.client_for_database(database).await?;
        metadata::fetch_table_structure(&client, database, schema, table).await
    }

    async fn explain_query(&self, sql: &str, analyze: bool) -> Result<ExecutionPlan, CoreError> {
        tools::explain_query(&self.primary_client, sql, analyze).await
    }

    async fn fetch_monitoring_snapshot(&self) -> Result<MonitoringSnapshot, CoreError> {
        tools::fetch_monitoring_snapshot(&self.primary_client, &self.server_version).await
    }

    async fn control_session_backend(&self, pid: i32, terminate: bool) -> Result<bool, CoreError> {
        tools::control_session_backend(&self.primary_client, pid, terminate).await
    }

    async fn fetch_schema_erd(
        &self,
        database: &str,
        schema: &str,
    ) -> Result<ErdDiagram, CoreError> {
        let client = self.client_for_database(database).await?;
        tools::fetch_schema_erd(&client, database, schema).await
    }

    async fn fetch_roles_snapshot(&self) -> Result<RolesSnapshot, CoreError> {
        tools::fetch_roles_snapshot(&self.primary_client).await
    }

    async fn close(&self) -> Result<(), CoreError> {
        let mut map = self.db_clients.lock().await;
        for (_, (_, handle)) in map.drain() {
            handle.abort();
        }
        if let Some(handle) = self.primary_task.lock().await.take() {
            handle.abort();
        }
        Ok(())
    }
}

/// Implementação do contrato `DatabaseDriver` para PostgreSQL.
#[derive(Debug, Default)]
pub struct PostgresDriver;

#[async_trait]
impl DatabaseDriver for PostgresDriver {
    fn id(&self) -> &'static str {
        "postgres"
    }

    fn kind(&self) -> DriverKind {
        DriverKind::PostgreSql
    }

    fn display_name(&self) -> &'static str {
        "PostgreSQL"
    }

    fn default_port(&self) -> Option<u16> {
        Some(5432)
    }

    fn capabilities(&self) -> DatabaseCapabilities {
        DatabaseCapabilities {
            supports_transactions: true,
            supports_schemas: true,
            supports_procedures: true,
            supports_functions: true,
            supports_materialized_views: true,
            supports_explain_plan: true,
            supports_ssh_tunnel: true,
            supports_roles: true,
            supports_extensions: true,
        }
    }

    async fn test_connection(
        &self,
        profile: &ConnectionProfile,
        password: Option<&str>,
    ) -> Result<ConnectionTestResult, CoreError> {
        profile.validate()?;
        let started = Instant::now();
        let (client, handle) = open_pg_client(profile, password, None).await?;
        let row = client
            .query_one("SELECT version()", &[])
            .await
            .map_err(map_pg_error);
        handle.abort();

        let version: String = row?.get(0);
        let elapsed_ms = started.elapsed().as_millis() as u64;
        Ok(ConnectionTestResult {
            server_version: version,
            elapsed_ms,
        })
    }

    async fn connect(
        &self,
        profile: &ConnectionProfile,
        password: Option<&str>,
    ) -> Result<Arc<dyn DatabaseSession>, CoreError> {
        profile.validate()?;
        let (client, handle) = open_pg_client(profile, password, None).await?;
        let version: String = client
            .query_one("SELECT version()", &[])
            .await
            .map_err(map_pg_error)?
            .get(0);

        Ok(Arc::new(PostgresSession {
            profile: profile.clone(),
            password: password.map(ToOwned::to_owned),
            server_version: version,
            primary_client: client,
            db_clients: Mutex::new(HashMap::new()),
            primary_task: Mutex::new(Some(handle)),
        }))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use rust_dbeaver_core::{DriverRegistry, MetadataNodeKind, SslMode};

    use super::*;

    #[test]
    fn registers_postgres_driver_with_expected_capabilities() {
        let mut registry = DriverRegistry::new();
        registry.register(Arc::new(PostgresDriver));

        let driver = registry
            .get("postgres")
            .expect("driver postgres registrado");
        assert_eq!(driver.display_name(), "PostgreSQL");
        assert_eq!(driver.default_port(), Some(5432));

        let caps = driver.capabilities();
        assert!(caps.supports_transactions);
        assert!(caps.supports_schemas);
        assert!(caps.supports_materialized_views);
        assert!(caps.supports_explain_plan);
        assert!(caps.supports_extensions);
    }

    #[test]
    fn schema_folders_include_expected_postgres_categories() {
        let id = Uuid::new_v4();
        let folders = metadata::list_schema_folders(id, "postgres", "public");
        assert_eq!(folders.len(), 6);
        assert_eq!(folders[0].name, "Tables");
        assert_eq!(folders[2].name, "Materialized Views");
    }

    fn parse_test_profile(url: &str) -> (ConnectionProfile, Option<String>) {
        let stripped = url
            .strip_prefix("postgres://")
            .or_else(|| url.strip_prefix("postgresql://"))
            .expect("TEST_POSTGRES_URL deve começar com postgres://");
        let (creds, host_part) = stripped.split_once('@').expect("credenciais@host");
        let (user, pass) = creds.split_once(':').expect("user:pass");
        let (host_port, db) = host_part.split_once('/').expect("host:port/db");
        let (host, port_str) = host_port.split_once(':').expect("host:port");

        let mut profile = ConnectionProfile::new_postgres_default();
        profile.host = host.to_string();
        profile.port = Some(port_str.parse().expect("porta válida"));
        profile.username = user.to_string();
        profile.database = db.to_string();
        profile.ssl_mode = SslMode::Disable;
        (profile, Some(pass.to_string()))
    }

    #[tokio::test]
    #[ignore = "requer servidor PostgreSQL acessível via TEST_POSTGRES_URL"]
    async fn integration_connects_and_introspects_postgres() {
        let url = std::env::var("TEST_POSTGRES_URL")
            .expect("defina TEST_POSTGRES_URL para rodar este teste");
        let (profile, password) = parse_test_profile(&url);
        let driver = PostgresDriver;

        let test_res = driver
            .test_connection(&profile, password.as_deref())
            .await
            .expect("test_connection deve funcionar");
        assert!(test_res.server_version.contains("PostgreSQL"));

        let bad_auth = driver.test_connection(&profile, Some("senha-errada")).await;
        assert!(matches!(bad_auth, Err(CoreError::Authentication(_))));

        let session = driver
            .connect(&profile, password.as_deref())
            .await
            .expect("connect deve funcionar");
        session.ping().await.expect("ping deve funcionar");

        let dbs = session
            .list_children(&MetadataPath::Connection)
            .await
            .expect("list_databases");
        assert!(dbs.iter().any(|d| d.name == profile.database));

        let db_children = session
            .list_children(&MetadataPath::Database {
                database: profile.database.clone(),
            })
            .await
            .expect("list_database_children");
        assert!(db_children.iter().any(|n| n.name == "public"));

        let tables = session
            .list_children(&MetadataPath::Category {
                database: profile.database.clone(),
                schema: "public".into(),
                kind: MetadataNodeKind::Table,
            })
            .await
            .expect("list tables");
        assert!(
            tables.iter().any(|t| t.name == "users"),
            "tabela users esperada em public"
        );

        let table_children = session
            .list_children(&MetadataPath::Table {
                database: profile.database.clone(),
                schema: "public".into(),
                table: "users".into(),
            })
            .await
            .expect("list table children");
        assert!(
            table_children
                .iter()
                .any(|n| n.kind == MetadataNodeKind::Column && n.name == "email")
        );
        assert!(
            table_children
                .iter()
                .any(|n| n.kind == MetadataNodeKind::PrimaryKey)
        );

        let res = session
            .execute_query("SELECT 1 AS ok, 'rust' AS lang", 100)
            .await
            .expect("execute_query deve funcionar");
        assert_eq!(res.columns.len(), 2);
        assert_eq!(res.rows.len(), 1);
        assert_eq!(res.rows[0][0].display_text(), "1");
        assert_eq!(res.rows[0][1].display_text(), "rust");

        let syntax_err = session.execute_query("SELEC * FROM", 10).await;
        assert!(syntax_err.is_err());

        let page = session
            .fetch_table_page(&TablePageRequest {
                database: profile.database.clone(),
                schema: "public".into(),
                table: "users".into(),
                page: 0,
                page_size: 10,
                sort: None,
                filter_where: String::new(),
            })
            .await
            .expect("fetch_table_page deve funcionar");
        assert!(!page.result.columns.is_empty());

        session.close().await.expect("close deve funcionar");
    }
}
