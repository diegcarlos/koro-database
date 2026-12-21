use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use uuid::Uuid;

use crate::capabilities::DatabaseCapabilities;
use crate::connection::{ConnectionProfile, ConnectionTestResult, DriverKind};
use crate::error::CoreError;
use crate::ddl::TableStructure;
use crate::grid::{TablePageRequest, TablePageResult};
use crate::metadata::{MetadataNode, MetadataPath};
use crate::query::QueryResultSet;
use crate::tools::{ErdDiagram, ExecutionPlan, MonitoringSnapshot, RolesSnapshot};

/// Metadados descritivos de um driver registrado no sistema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriverDescriptor {
    pub id: String,
    pub kind: DriverKind,
    pub display_name: String,
    pub default_port: Option<u16>,
    pub capabilities: DatabaseCapabilities,
}

/// Sessão ativa e autenticada contra um servidor de banco de dados.
#[async_trait]
pub trait DatabaseSession: Send + Sync {
    /// Identificador do perfil de conexão dono desta sessão.
    fn profile_id(&self) -> Uuid;

    /// Versão reportada pelo servidor após o handshake inicial.
    fn server_version(&self) -> &str;

    /// Verifica se a conexão continua ativa.
    async fn ping(&self) -> Result<(), CoreError>;

    /// Lista os filhos sob demanda para um nó da árvore de metadados.
    async fn list_children(&self, path: &MetadataPath) -> Result<Vec<MetadataNode>, CoreError>;

    /// Executa uma instrução SQL limitando o retorno a `max_rows` registros.
    async fn execute_query(&self, sql: &str, max_rows: usize) -> Result<QueryResultSet, CoreError>;

    /// Solicita o cancelamento da consulta em andamento no servidor.
    async fn cancel_running(&self) -> Result<(), CoreError>;

    /// Busca uma página de dados de uma tabela/view aplicando filtro e ordenação no banco.
    async fn fetch_table_page(
        &self,
        request: &TablePageRequest,
    ) -> Result<TablePageResult, CoreError>;

    /// Aplica um lote de mutações SQL dentro de uma única transação (`BEGIN`/`COMMIT`/`ROLLBACK`).
    async fn apply_table_changes(
        &self,
        database: &str,
        statements: &[String],
    ) -> Result<u64, CoreError>;

    /// Carrega a estrutura completa (colunas, PK, FK, índices e constraints) de uma tabela.
    async fn fetch_table_structure(
        &self,
        database: &str,
        schema: &str,
        table: &str,
    ) -> Result<TableStructure, CoreError>;

    /// Gera o plano de execução (`EXPLAIN` / `EXPLAIN ANALYZE`) para uma instrução SQL.
    async fn explain_query(&self, _sql: &str, _analyze: bool) -> Result<ExecutionPlan, CoreError> {
        Err(CoreError::NotImplemented(
            "Execution Plan não suportado por este driver.".into(),
        ))
    }

    /// Coleta snapshot de sessões ativas, locks e estatísticas do servidor.
    async fn fetch_monitoring_snapshot(&self) -> Result<MonitoringSnapshot, CoreError> {
        Err(CoreError::NotImplemented(
            "Monitoramento não suportado por este driver.".into(),
        ))
    }

    /// Cancela ou encerra uma sessão ativa no servidor pelo PID.
    async fn control_session_backend(
        &self,
        _pid: i32,
        _terminate: bool,
    ) -> Result<bool, CoreError> {
        Err(CoreError::NotImplemented(
            "Controle de sessões não suportado por este driver.".into(),
        ))
    }

    /// Extrai tabelas, colunas, PKs e FKs de um schema para montagem do diagrama ER.
    async fn fetch_schema_erd(
        &self,
        _database: &str,
        _schema: &str,
    ) -> Result<ErdDiagram, CoreError> {
        Err(CoreError::NotImplemented(
            "ER Diagram não suportado por este driver.".into(),
        ))
    }

    /// Lista roles/usuários e permissões de tabela do servidor.
    async fn fetch_roles_snapshot(&self) -> Result<RolesSnapshot, CoreError> {
        Err(CoreError::NotImplemented(
            "Gerenciamento de usuários/roles não suportado por este driver.".into(),
        ))
    }

    /// Encerra a sessão e libera recursos de rede.
    async fn close(&self) -> Result<(), CoreError>;
}

/// Contrato base que todo SGBD deve implementar para se integrar ao núcleo.
#[async_trait]
pub trait DatabaseDriver: Send + Sync {
    /// Identificador único estável do driver (ex.: `"postgres"`).
    fn id(&self) -> &'static str;

    /// Tipo enumerado do SGBD.
    fn kind(&self) -> DriverKind;

    /// Nome amigável exibido ao usuário.
    fn display_name(&self) -> &'static str;

    /// Porta padrão de conexão, quando o banco utiliza rede.
    fn default_port(&self) -> Option<u16>;

    /// Capacidades reais suportadas por este SGBD.
    fn capabilities(&self) -> DatabaseCapabilities;

    /// Constrói o descritor imutável do driver para listagem na UI.
    fn descriptor(&self) -> DriverDescriptor {
        DriverDescriptor {
            id: self.id().to_string(),
            kind: self.kind(),
            display_name: self.display_name().to_string(),
            default_port: self.default_port(),
            capabilities: self.capabilities(),
        }
    }

    /// Testa conectividade e credenciais sem manter sessão aberta.
    async fn test_connection(
        &self,
        profile: &ConnectionProfile,
        password: Option<&str>,
    ) -> Result<ConnectionTestResult, CoreError>;

    /// Estabelece e retorna uma sessão ativa para operações e introspecção.
    async fn connect(
        &self,
        profile: &ConnectionProfile,
        password: Option<&str>,
    ) -> Result<Arc<dyn DatabaseSession>, CoreError>;
}

/// Registro extensível de drivers disponíveis na aplicação.
#[derive(Default)]
pub struct DriverRegistry {
    drivers: BTreeMap<String, Arc<dyn DatabaseDriver>>,
}

impl DriverRegistry {
    /// Cria um registro vazio.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registra um novo driver; substitui caso já exista com o mesmo `id`.
    pub fn register(&mut self, driver: Arc<dyn DatabaseDriver>) {
        self.drivers.insert(driver.id().to_string(), driver);
    }

    /// Retorna um driver pelo identificador único.
    pub fn get(&self, id: &str) -> Option<Arc<dyn DatabaseDriver>> {
        self.drivers.get(id).cloned()
    }

    /// Lista os descritores de todos os drivers registrados em ordem determinística.
    pub fn list(&self) -> Vec<DriverDescriptor> {
        self.drivers.values().map(|d| d.descriptor()).collect()
    }
}
