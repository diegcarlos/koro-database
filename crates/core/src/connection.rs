use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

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
