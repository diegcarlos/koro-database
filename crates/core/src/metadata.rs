use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Tipos de nós exibíveis na árvore do Database Navigator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MetadataNodeKind {
    Connection,
    Database,
    Schema,
    Folder,
    Table,
    View,
    MaterializedView,
    Column,
    Index,
    PrimaryKey,
    ForeignKey,
    Constraint,
    Sequence,
    Trigger,
    Function,
    Procedure,
    Event,
    Role,
    User,
    Extension,
}

impl MetadataNodeKind {
    /// Rótulo plural padrão para pastas de categoria na árvore.
    pub fn plural_label(self) -> &'static str {
        match self {
            Self::Database => "Databases",
            Self::Schema => "Schemas",
            Self::Table => "Tables",
            Self::View => "Views",
            Self::MaterializedView => "Materialized Views",
            Self::Column => "Columns",
            Self::Index => "Indexes",
            Self::PrimaryKey => "Primary Keys",
            Self::ForeignKey => "Foreign Keys",
            Self::Constraint => "Constraints",
            Self::Sequence => "Sequences",
            Self::Trigger => "Triggers",
            Self::Function => "Functions",
            Self::Procedure => "Procedures",
            Self::Event => "Events",
            Self::Role => "Roles",
            Self::User => "Users",
            Self::Extension => "Extensions",
            Self::Connection => "Connections",
            Self::Folder => "Folders",
        }
    }
}

/// Caminho estruturado que identifica o que carregar sob demanda no driver.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MetadataPath {
    /// Raiz da conexão (carrega lista de databases).
    Connection,
    /// Conteúdo de um database (schemas e categorias globais do servidor).
    Database { database: String },
    /// Categoria global do servidor (ex.: Roles ou Extensions).
    ServerCategory {
        database: String,
        kind: MetadataNodeKind,
    },
    /// Conteúdo de um schema (pastas de Tables, Views, MatViews, Sequences, Functions, Procedures).
    Schema { database: String, schema: String },
    /// Objetos de uma categoria dentro de um schema.
    Category {
        database: String,
        schema: String,
        kind: MetadataNodeKind,
    },
    /// Metadados internos de uma tabela ou view (colunas, índices, PK, FK, constraints, triggers).
    Table {
        database: String,
        schema: String,
        table: String,
    },
    /// Folha sem filhos carregáveis no banco.
    Leaf,
}

/// Nó de metadados carregável sob demanda pelo Database Navigator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetadataNode {
    pub id: String,
    pub connection_id: Uuid,
    pub name: String,
    pub kind: MetadataNodeKind,
    pub database: Option<String>,
    pub schema: Option<String>,
    pub detail: Option<String>,
    pub path: MetadataPath,
    pub has_children: bool,
    pub loaded: bool,
    pub loading: bool,
    pub expanded: bool,
    pub children: Vec<MetadataNode>,
}

impl MetadataNode {
    /// Cria um nó expansível com carregamento sob demanda ainda pendente.
    pub fn branch(
        connection_id: Uuid,
        id: impl Into<String>,
        name: impl Into<String>,
        kind: MetadataNodeKind,
        database: Option<String>,
        schema: Option<String>,
        path: MetadataPath,
    ) -> Self {
        Self {
            id: id.into(),
            connection_id,
            name: name.into(),
            kind,
            database,
            schema,
            detail: None,
            path,
            has_children: true,
            loaded: false,
            loading: false,
            expanded: false,
            children: Vec::new(),
        }
    }

    /// Cria um nó folha sem filhos carregáveis.
    pub fn leaf(
        connection_id: Uuid,
        id: impl Into<String>,
        name: impl Into<String>,
        kind: MetadataNodeKind,
        database: Option<String>,
        schema: Option<String>,
        detail: Option<String>,
    ) -> Self {
        Self {
            id: id.into(),
            connection_id,
            name: name.into(),
            kind,
            database,
            schema,
            detail,
            path: MetadataPath::Leaf,
            has_children: false,
            loaded: true,
            loading: false,
            expanded: false,
            children: Vec::new(),
        }
    }

    /// Localiza um nó recursivamente pelo `id` e retorna referência mutável.
    pub fn find_mut(&mut self, target_id: &str) -> Option<&mut MetadataNode> {
        if self.id == target_id {
            return Some(self);
        }
        for child in &mut self.children {
            if let Some(found) = child.find_mut(target_id) {
                return Some(found);
            }
        }
        None
    }

    /// Localiza um nó recursivamente pelo `id`.
    pub fn find(&self, target_id: &str) -> Option<&MetadataNode> {
        if self.id == target_id {
            return Some(self);
        }
        for child in &self.children {
            if let Some(found) = child.find(target_id) {
                return Some(found);
            }
        }
        None
    }
}
