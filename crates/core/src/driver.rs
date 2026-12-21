use std::collections::BTreeMap;
use std::sync::Arc;

use crate::capabilities::DatabaseCapabilities;
use crate::connection::DriverKind;

/// Metadados descritivos de um driver registrado no sistema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriverDescriptor {
    pub id: String,
    pub kind: DriverKind,
    pub display_name: String,
    pub default_port: Option<u16>,
    pub capabilities: DatabaseCapabilities,
}

/// Contrato base que todo SGBD deve implementar para se integrar ao núcleo.
///
/// Nas próximas fases esta trait receberá métodos assíncronos de conexão,
/// execução de queries e introspecção de metadados.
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
