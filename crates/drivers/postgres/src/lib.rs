//! Driver PostgreSQL de referência do RustDBeaver.
//!
//! Na Fase 1 registra o descritor oficial e suas `DatabaseCapabilities`.
//! Na Fase 2 receberá a implementação assíncrona real com `tokio-postgres`,
//! SSL/TLS, reconexão e introspecção de `pg_catalog` / `information_schema`.

use rust_dbeaver_core::{DatabaseCapabilities, DatabaseDriver, DriverKind};

/// Implementação do contrato `DatabaseDriver` para PostgreSQL.
#[derive(Debug, Default)]
pub struct PostgresDriver;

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
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use rust_dbeaver_core::DriverRegistry;

    use super::*;

    #[test]
    fn registers_postgres_driver_with_expected_capabilities() {
        let mut registry = DriverRegistry::new();
        registry.register(Arc::new(PostgresDriver));

        let driver = registry.get("postgres").expect("driver postgres registrado");
        assert_eq!(driver.display_name(), "PostgreSQL");
        assert_eq!(driver.default_port(), Some(5432));

        let caps = driver.capabilities();
        assert!(caps.supports_transactions);
        assert!(caps.supports_schemas);
        assert!(caps.supports_materialized_views);
        assert!(caps.supports_explain_plan);
        assert!(caps.supports_extensions);
    }
}
