use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::CoreError;

/// SGBDs planejados para a arquitetura extensível de drivers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DriverKind {
    PostgreSql,
    MySql,
    MariaDb,
    Sqlite,
    SqlServer,
    Oracle,
    Firebird,
    CockroachDb,
    DuckDb,
    H2,
}

impl DriverKind {
    /// Drivers principais exibidos com logo no seletor de nova conexão.
    pub const PRIMARY_UI_DRIVERS: &'static [DriverKind] = &[
        Self::PostgreSql,
        Self::MySql,
        Self::MariaDb,
        Self::Sqlite,
        Self::Firebird,
        Self::SqlServer,
        Self::Oracle,
    ];

    /// Indica se o banco opera sobre arquivo local em vez de host/porta TCP.
    pub fn is_file_based(&self) -> bool {
        matches!(self, Self::Sqlite | Self::DuckDb)
    }

    /// Identificador textual estável usado no `DriverRegistry`.
    pub fn driver_id(&self) -> &'static str {
        match self {
            Self::PostgreSql => "postgres",
            Self::MySql => "mysql",
            Self::MariaDb => "mariadb",
            Self::Sqlite => "sqlite",
            Self::SqlServer => "mssql",
            Self::Oracle => "oracle",
            Self::Firebird => "firebird",
            Self::CockroachDb => "cockroachdb",
            Self::DuckDb => "duckdb",
            Self::H2 => "h2",
        }
    }

    /// Nome legível exibido na interface.
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::PostgreSql => "PostgreSQL",
            Self::MySql => "MySQL",
            Self::MariaDb => "MariaDB",
            Self::Sqlite => "SQLite",
            Self::SqlServer => "Microsoft SQL Server",
            Self::Oracle => "Oracle Database",
            Self::Firebird => "Firebird",
            Self::CockroachDb => "CockroachDB",
            Self::DuckDb => "DuckDB",
            Self::H2 => "H2",
        }
    }

    /// Porta TCP padrão do SGBD, quando aplicável.
    pub fn default_port(&self) -> Option<u16> {
        match self {
            Self::PostgreSql => Some(5432),
            Self::MySql | Self::MariaDb => Some(3306),
            Self::Sqlite | Self::DuckDb => None,
            Self::SqlServer => Some(1433),
            Self::Oracle => Some(1521),
            Self::Firebird => Some(3050),
            Self::CockroachDb => Some(26257),
            Self::H2 => Some(9092),
        }
    }
}

/// Modo de criptografia SSL/TLS para conexões de rede.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SslMode {
    Disable,
    #[default]
    Prefer,
    Require,
    VerifyCa,
    VerifyFull,
}

impl SslMode {
    /// Todos os modos exibidos no seletor de SSL/TLS.
    pub const ALL: &'static [SslMode] = &[
        Self::Disable,
        Self::Prefer,
        Self::Require,
        Self::VerifyCa,
        Self::VerifyFull,
    ];

    /// Rótulo curto exibido na interface.
    pub fn label(self) -> &'static str {
        match self {
            Self::Disable => "Disable",
            Self::Prefer => "Prefer",
            Self::Require => "Require",
            Self::VerifyCa => "Verify CA",
            Self::VerifyFull => "Verify Full",
        }
    }
}

/// Configuração de túnel SSH opcional para conexões protegidas.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SshTunnelConfig {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub private_key_path: Option<String>,
}

/// Pasta organizacional para agrupar conexões no Database Navigator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionFolder {
    pub id: Uuid,
    pub name: String,
    pub parent_id: Option<Uuid>,
}

/// Resultado de um teste de conexão executado contra o servidor real.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionTestResult {
    pub server_version: String,
    pub elapsed_ms: u64,
}

/// Registro histórico de tentativas de conexão.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionHistoryEntry {
    pub connection_id: Uuid,
    pub connection_name: String,
    pub timestamp_unix: u64,
    pub success: bool,
    pub detail: String,
}

/// Conjunto raiz persistido em `connections.json` (sem senhas em texto claro).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ConnectionsConfig {
    pub folders: Vec<ConnectionFolder>,
    pub profiles: Vec<ConnectionProfile>,
    pub history: Vec<ConnectionHistoryEntry>,
}

/// Perfil persistível de conexão (sem senha em texto claro; credenciais ficam no `SecretStore`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionProfile {
    pub id: Uuid,
    pub name: String,
    pub driver: DriverKind,
    pub folder_id: Option<Uuid>,
    pub host: String,
    pub port: Option<u16>,
    pub database: String,
    pub username: String,
    pub ssl_mode: SslMode,
    pub ssh_tunnel: Option<SshTunnelConfig>,
    pub connect_timeout_secs: u64,
    pub favorite: bool,
    pub properties: BTreeMap<String, String>,
}

impl ConnectionProfile {
    /// Cria um perfil PostgreSQL padrão pronto para edição pelo usuário.
    pub fn new_postgres_default() -> Self {
        Self::new_for_driver(DriverKind::PostgreSql)
    }

    /// Cria um perfil com valores padrão apropriados para o SGBD selecionado.
    pub fn new_for_driver(driver: DriverKind) -> Self {
        let (name, host, port, database, username) = match driver {
            DriverKind::PostgreSql => (
                "PostgreSQL Local",
                "127.0.0.1",
                Some(5432),
                "postgres",
                "postgres",
            ),
            DriverKind::MySql => ("MySQL Local", "127.0.0.1", Some(3306), "", "root"),
            DriverKind::MariaDb => ("MariaDB Local", "127.0.0.1", Some(3306), "", "root"),
            DriverKind::Sqlite => ("SQLite Local", "", None, "local.db", ""),
            DriverKind::Firebird => (
                "Firebird Local",
                "127.0.0.1",
                Some(3050),
                "/var/lib/firebird/data/app.fdb",
                "SYSDBA",
            ),
            DriverKind::SqlServer => ("SQL Server Local", "127.0.0.1", Some(1433), "master", "sa"),
            DriverKind::Oracle => ("Oracle Local", "127.0.0.1", Some(1521), "XEPDB1", "system"),
            DriverKind::CockroachDb => (
                "CockroachDB Local",
                "127.0.0.1",
                Some(26257),
                "defaultdb",
                "root",
            ),
            DriverKind::DuckDb => ("DuckDB Local", "", None, "local.duckdb", ""),
            DriverKind::H2 => ("H2 Local", "127.0.0.1", Some(9092), "test", "sa"),
        };
        Self {
            id: Uuid::new_v4(),
            name: name.to_string(),
            driver,
            folder_id: None,
            host: host.to_string(),
            port,
            database: database.to_string(),
            username: username.to_string(),
            ssl_mode: SslMode::Prefer,
            ssh_tunnel: None,
            connect_timeout_secs: 10,
            favorite: false,
            properties: BTreeMap::new(),
        }
    }

    /// Valida os campos obrigatórios antes de testar, conectar ou salvar.
    pub fn validate(&self) -> Result<(), CoreError> {
        if self.name.trim().is_empty() {
            return Err(CoreError::Validation(
                "O nome da conexão é obrigatório.".into(),
            ));
        }
        if !self.driver.is_file_based() {
            if self.host.trim().is_empty() {
                return Err(CoreError::Validation("O host é obrigatório.".into()));
            }
            if matches!(self.port, None | Some(0)) {
                return Err(CoreError::Validation(
                    "Informe uma porta TCP válida (1–65535).".into(),
                ));
            }
            if self.username.trim().is_empty() {
                return Err(CoreError::Validation("O usuário é obrigatório.".into()));
            }
        }
        let allow_empty_db = matches!(self.driver, DriverKind::MySql | DriverKind::MariaDb);
        if !allow_empty_db && self.database.trim().is_empty() {
            return Err(CoreError::Validation(if self.driver.is_file_based() {
                "Informe o caminho do arquivo de banco ou ':memory:'.".into()
            } else {
                "O nome do banco de dados é obrigatório.".into()
            }));
        }
        if self.connect_timeout_secs == 0 {
            return Err(CoreError::Validation(
                "O timeout deve ser maior que zero.".into(),
            ));
        }
        Ok(())
    }

    /// Cria uma cópia deste perfil com novo ID e sufixo `(Cópia)`.
    pub fn duplicate(&self) -> Self {
        let mut copy = self.clone();
        copy.id = Uuid::new_v4();
        copy.name = format!("{} (Cópia)", self.name.trim());
        copy.favorite = false;
        copy
    }

    /// Resumo curto de endereço exibido no Database Navigator.
    pub fn endpoint_label(&self) -> String {
        match self.port {
            Some(port) => format!("{}:{}/{}", self.host, port, self.database),
            None => self.database.clone(),
        }
    }
}
