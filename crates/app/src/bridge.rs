use std::collections::HashMap;
use std::sync::Arc;

use rust_dbeaver_core::{
    ConnectionProfile, ConnectionTestResult, CoreError, DatabaseSession, DriverRegistry,
    ErdDiagram, ExecutionPlan, MetadataNode, MetadataPath, MonitoringSnapshot, QueryResultSet,
    RolesSnapshot, SecretStore, TablePageRequest, TablePageResult, TableStructure,
};
use tokio::runtime::{Builder, Runtime};
use tokio::sync::{Mutex, oneshot};
use uuid::Uuid;

/// Ponte assíncrona entre a thread de renderização GPUI e um runtime Tokio dedicado.
///
/// Todas as operações de rede, autenticação e introspecção de banco executam
/// exclusivamente no runtime interno, evitando qualquer bloqueio da UI.
pub struct AsyncBridge {
    runtime: Runtime,
    registry: Arc<DriverRegistry>,
    secrets: Arc<dyn SecretStore>,
    sessions: Arc<Mutex<HashMap<Uuid, Arc<dyn DatabaseSession>>>>,
}

impl AsyncBridge {
    /// Inicializa o runtime Tokio em background para operações de banco.
    pub fn new(registry: Arc<DriverRegistry>, secrets: Arc<dyn SecretStore>) -> Self {
        let runtime = Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("rust-dbeaver-db")
            .enable_all()
            .build()
            .expect("falha ao criar runtime Tokio para banco de dados");

        Self {
            runtime,
            registry,
            secrets,
            sessions: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Executa teste de conectividade no runtime Tokio sem bloquear a UI.
    pub fn test_connection(
        &self,
        profile: ConnectionProfile,
        password: Option<String>,
    ) -> oneshot::Receiver<Result<ConnectionTestResult, CoreError>> {
        let (tx, rx) = oneshot::channel();
        let registry = Arc::clone(&self.registry);

        self.runtime.spawn(async move {
            let result = match registry.get(profile.driver.driver_id()) {
                Some(driver) => driver.test_connection(&profile, password.as_deref()).await,
                None => Err(CoreError::DriverNotFound(
                    profile.driver.driver_id().to_string(),
                )),
            };
            let _ = tx.send(result);
        });

        rx
    }

    /// Abre uma sessão real e já carrega os nós raiz (ex.: databases).
    pub fn connect(
        &self,
        profile: ConnectionProfile,
    ) -> oneshot::Receiver<Result<(String, Vec<MetadataNode>), CoreError>> {
        let (tx, rx) = oneshot::channel();
        let registry = Arc::clone(&self.registry);
        let secrets = Arc::clone(&self.secrets);
        let sessions = Arc::clone(&self.sessions);

        self.runtime.spawn(async move {
            let result = async {
                let driver = registry
                    .get(profile.driver.driver_id())
                    .ok_or_else(|| CoreError::DriverNotFound(profile.driver.driver_id().into()))?;
                let password = secrets.get_password(profile.id)?;
                let session = driver.connect(&profile, password.as_deref()).await?;
                let version = session.server_version().to_string();
                let roots = session.list_children(&MetadataPath::Connection).await?;
                sessions.lock().await.insert(profile.id, session);
                Ok((version, roots))
            }
            .await;

            let _ = tx.send(result);
        });

        rx
    }

    /// Encerra e remove uma sessão ativa.
    pub fn disconnect(&self, connection_id: Uuid) -> oneshot::Receiver<Result<(), CoreError>> {
        let (tx, rx) = oneshot::channel();
        let sessions = Arc::clone(&self.sessions);

        self.runtime.spawn(async move {
            let session = sessions.lock().await.remove(&connection_id);
            let result = match session {
                Some(s) => s.close().await,
                None => Ok(()),
            };
            let _ = tx.send(result);
        });

        rx
    }

    /// Carrega sob demanda os filhos de um nó na árvore de metadados.
    pub fn load_children(
        &self,
        connection_id: Uuid,
        path: MetadataPath,
    ) -> oneshot::Receiver<Result<Vec<MetadataNode>, CoreError>> {
        let (tx, rx) = oneshot::channel();
        let sessions = Arc::clone(&self.sessions);

        self.runtime.spawn(async move {
            let session = sessions.lock().await.get(&connection_id).cloned();
            let result = match session {
                Some(s) => s.list_children(&path).await,
                None => Err(CoreError::Connection("Conexão não está ativa.".into())),
            };
            let _ = tx.send(result);
        });

        rx
    }

    /// Executa uma consulta SQL no runtime Tokio sem bloquear a interface.
    pub fn execute_query(
        &self,
        connection_id: Uuid,
        sql: String,
        max_rows: usize,
    ) -> oneshot::Receiver<Result<QueryResultSet, CoreError>> {
        let (tx, rx) = oneshot::channel();
        let sessions = Arc::clone(&self.sessions);

        self.runtime.spawn(async move {
            let session = sessions.lock().await.get(&connection_id).cloned();
            let result = match session {
                Some(s) => s.execute_query(&sql, max_rows).await,
                None => Err(CoreError::Connection("Conexão não está ativa.".into())),
            };
            let _ = tx.send(result);
        });

        rx
    }

    /// Solicita cancelamento da consulta em execução no servidor.
    pub fn cancel_query(&self, connection_id: Uuid) -> oneshot::Receiver<Result<(), CoreError>> {
        let (tx, rx) = oneshot::channel();
        let sessions = Arc::clone(&self.sessions);

        self.runtime.spawn(async move {
            let session = sessions.lock().await.get(&connection_id).cloned();
            let result = match session {
                Some(s) => s.cancel_running().await,
                None => Err(CoreError::Connection("Conexão não está ativa.".into())),
            };
            let _ = tx.send(result);
        });

        rx
    }

    /// Busca uma página de dados de uma tabela ou view no runtime Tokio.
    pub fn fetch_table_page(
        &self,
        connection_id: Uuid,
        request: TablePageRequest,
    ) -> oneshot::Receiver<Result<TablePageResult, CoreError>> {
        let (tx, rx) = oneshot::channel();
        let sessions = Arc::clone(&self.sessions);

        self.runtime.spawn(async move {
            let session = sessions.lock().await.get(&connection_id).cloned();
            let result = match session {
                Some(s) => s.fetch_table_page(&request).await,
                None => Err(CoreError::Connection("Conexão não está ativa.".into())),
            };
            let _ = tx.send(result);
        });

        rx
    }

    /// Aplica alterações pendentes do Data Grid em uma única transação no servidor.
    pub fn apply_table_changes(
        &self,
        connection_id: Uuid,
        database: String,
        statements: Vec<String>,
    ) -> oneshot::Receiver<Result<u64, CoreError>> {
        let (tx, rx) = oneshot::channel();
        let sessions = Arc::clone(&self.sessions);

        self.runtime.spawn(async move {
            let session = sessions.lock().await.get(&connection_id).cloned();
            let result = match session {
                Some(s) => s.apply_table_changes(&database, &statements).await,
                None => Err(CoreError::Connection("Conexão não está ativa.".into())),
            };
            let _ = tx.send(result);
        });

        rx
    }

    /// Carrega a estrutura DDL completa de uma tabela no runtime Tokio.
    pub fn fetch_table_structure(
        &self,
        connection_id: Uuid,
        database: String,
        schema: String,
        table: String,
    ) -> oneshot::Receiver<Result<TableStructure, CoreError>> {
        let (tx, rx) = oneshot::channel();
        let sessions = Arc::clone(&self.sessions);

        self.runtime.spawn(async move {
            let session = sessions.lock().await.get(&connection_id).cloned();
            let result = match session {
                Some(s) => s.fetch_table_structure(&database, &schema, &table).await,
                None => Err(CoreError::Connection("Conexão não está ativa.".into())),
            };
            let _ = tx.send(result);
        });

        rx
    }

    /// Executa `EXPLAIN` / `EXPLAIN ANALYZE` no runtime Tokio.
    pub fn explain_query(
        &self,
        connection_id: Uuid,
        sql: String,
        analyze: bool,
    ) -> oneshot::Receiver<Result<ExecutionPlan, CoreError>> {
        let (tx, rx) = oneshot::channel();
        let sessions = Arc::clone(&self.sessions);

        self.runtime.spawn(async move {
            let session = sessions.lock().await.get(&connection_id).cloned();
            let result = match session {
                Some(s) => s.explain_query(&sql, analyze).await,
                None => Err(CoreError::Connection("Conexão não está ativa.".into())),
            };
            let _ = tx.send(result);
        });

        rx
    }

    /// Coleta snapshot de monitoramento (sessões, locks e estatísticas) no runtime Tokio.
    pub fn fetch_monitoring_snapshot(
        &self,
        connection_id: Uuid,
    ) -> oneshot::Receiver<Result<MonitoringSnapshot, CoreError>> {
        let (tx, rx) = oneshot::channel();
        let sessions = Arc::clone(&self.sessions);

        self.runtime.spawn(async move {
            let session = sessions.lock().await.get(&connection_id).cloned();
            let result = match session {
                Some(s) => s.fetch_monitoring_snapshot().await,
                None => Err(CoreError::Connection("Conexão não está ativa.".into())),
            };
            let _ = tx.send(result);
        });

        rx
    }

    /// Cancela ou encerra uma sessão ativa no servidor pelo PID.
    pub fn control_session_backend(
        &self,
        connection_id: Uuid,
        pid: i32,
        terminate: bool,
    ) -> oneshot::Receiver<Result<bool, CoreError>> {
        let (tx, rx) = oneshot::channel();
        let sessions = Arc::clone(&self.sessions);

        self.runtime.spawn(async move {
            let session = sessions.lock().await.get(&connection_id).cloned();
            let result = match session {
                Some(s) => s.control_session_backend(pid, terminate).await,
                None => Err(CoreError::Connection("Conexão não está ativa.".into())),
            };
            let _ = tx.send(result);
        });

        rx
    }

    /// Extrai o diagrama ER de um schema no runtime Tokio.
    pub fn fetch_schema_erd(
        &self,
        connection_id: Uuid,
        database: String,
        schema: String,
    ) -> oneshot::Receiver<Result<ErdDiagram, CoreError>> {
        let (tx, rx) = oneshot::channel();
        let sessions = Arc::clone(&self.sessions);

        self.runtime.spawn(async move {
            let session = sessions.lock().await.get(&connection_id).cloned();
            let result = match session {
                Some(s) => s.fetch_schema_erd(&database, &schema).await,
                None => Err(CoreError::Connection("Conexão não está ativa.".into())),
            };
            let _ = tx.send(result);
        });

        rx
    }

    /// Lista roles/usuários e permissões de tabela no runtime Tokio.
    pub fn fetch_roles_snapshot(
        &self,
        connection_id: Uuid,
    ) -> oneshot::Receiver<Result<RolesSnapshot, CoreError>> {
        let (tx, rx) = oneshot::channel();
        let sessions = Arc::clone(&self.sessions);

        self.runtime.spawn(async move {
            let session = sessions.lock().await.get(&connection_id).cloned();
            let result = match session {
                Some(s) => s.fetch_roles_snapshot().await,
                None => Err(CoreError::Connection("Conexão não está ativa.".into())),
            };
            let _ = tx.send(result);
        });

        rx
    }

    /// Verifica atualizações disponíveis no GitHub Releases no runtime Tokio.
    pub fn check_for_updates(
        &self,
    ) -> oneshot::Receiver<Result<crate::updater::UpdateCheckOutcome, String>> {
        let (tx, rx) = oneshot::channel();
        self.runtime.spawn(async move {
            let result = crate::updater::check_for_updates().await;
            let _ = tx.send(result);
        });
        rx
    }

    /// Baixa e instala (ou abre) um artefato de atualização do GitHub no runtime Tokio.
    pub fn download_and_install_update(
        &self,
        asset: crate::updater::ReleaseAsset,
    ) -> oneshot::Receiver<Result<crate::updater::InstallOutcome, String>> {
        let (tx, rx) = oneshot::channel();
        self.runtime.spawn(async move {
            let result = crate::updater::download_and_install_asset(asset).await;
            let _ = tx.send(result);
        });
        rx
    }
}
