use serde::{Deserialize, Serialize};

/// Declara dinamicamente quais recursos um driver de banco de dados suporta.
///
/// A interface gráfica consulta estas flags para adaptar menus, nós do
/// Database Navigator e operações disponíveis para cada SGBD.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DatabaseCapabilities {
    pub supports_transactions: bool,
    pub supports_schemas: bool,
    pub supports_procedures: bool,
    pub supports_functions: bool,
    pub supports_materialized_views: bool,
    pub supports_explain_plan: bool,
    pub supports_ssh_tunnel: bool,
    pub supports_roles: bool,
    pub supports_extensions: bool,
}

impl DatabaseCapabilities {
    /// Retorna uma lista textual resumida das capabilities habilitadas.
    pub fn enabled_labels(&self) -> Vec<&'static str> {
        let mut labels = Vec::new();
        if self.supports_transactions {
            labels.push("Transactions");
        }
        if self.supports_schemas {
            labels.push("Schemas");
        }
        if self.supports_procedures {
            labels.push("Procedures");
        }
        if self.supports_functions {
            labels.push("Functions");
        }
        if self.supports_materialized_views {
            labels.push("Materialized Views");
        }
        if self.supports_explain_plan {
            labels.push("Explain Plan");
        }
        if self.supports_ssh_tunnel {
            labels.push("SSH Tunnel");
        }
        if self.supports_roles {
            labels.push("Roles");
        }
        if self.supports_extensions {
            labels.push("Extensions");
        }
        labels
    }
}
