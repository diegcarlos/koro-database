use serde::{Deserialize, Serialize};

/// Tipos de nós exibíveis na árvore do Database Navigator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MetadataNodeKind {
    Connection,
    Database,
    Schema,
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

/// Nó de metadados carregável sob demanda pelo Database Navigator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetadataNode {
    pub id: String,
    pub name: String,
    pub kind: MetadataNodeKind,
    pub schema: Option<String>,
    pub has_children: bool,
    pub loaded: bool,
}
