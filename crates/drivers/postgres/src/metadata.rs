use rust_dbeaver_core::{
    ColumnSpec, ConstraintSpec, CoreError, ForeignKeySpec, IndexSpec, MetadataNode,
    MetadataNodeKind, MetadataPath, TableStructure,
};
use tokio_postgres::Client;
use uuid::Uuid;

use crate::connection::map_pg_error;

/// Lista os databases não-template do servidor PostgreSQL.
pub async fn list_databases(
    client: &Client,
    connection_id: Uuid,
) -> Result<Vec<MetadataNode>, CoreError> {
    let rows = client
        .query(
            "SELECT datname FROM pg_database WHERE datistemplate = false ORDER BY datname",
            &[],
        )
        .await
        .map_err(map_pg_error)?;

    Ok(rows
        .into_iter()
        .map(|row| {
            let db_name: String = row.get(0);
            MetadataNode::branch(
                connection_id,
                format!("db:{db_name}"),
                db_name.clone(),
                MetadataNodeKind::Database,
                Some(db_name.clone()),
                None,
                MetadataPath::Database { database: db_name },
            )
        })
        .collect())
}

/// Lista schemas e categorias globais (Roles e Extensions) de um database.
pub async fn list_database_children(
    client: &Client,
    connection_id: Uuid,
    database: &str,
) -> Result<Vec<MetadataNode>, CoreError> {
    let rows = client
        .query(
            "SELECT schema_name FROM information_schema.schemata ORDER BY schema_name",
            &[],
        )
        .await
        .map_err(map_pg_error)?;

    let mut nodes: Vec<MetadataNode> = rows
        .into_iter()
        .map(|row| {
            let schema_name: String = row.get(0);
            MetadataNode::branch(
                connection_id,
                format!("db:{database}/sch:{schema_name}"),
                schema_name.clone(),
                MetadataNodeKind::Schema,
                Some(database.to_string()),
                Some(schema_name.clone()),
                MetadataPath::Schema {
                    database: database.to_string(),
                    schema: schema_name,
                },
            )
        })
        .collect();

    for kind in [MetadataNodeKind::Role, MetadataNodeKind::Extension] {
        nodes.push(MetadataNode::branch(
            connection_id,
            format!("db:{database}/srv:{kind:?}"),
            kind.plural_label(),
            MetadataNodeKind::Folder,
            Some(database.to_string()),
            None,
            MetadataPath::ServerCategory {
                database: database.to_string(),
                kind,
            },
        ));
    }

    Ok(nodes)
}

/// Lista Roles ou Extensions do servidor PostgreSQL.
pub async fn list_server_category(
    client: &Client,
    connection_id: Uuid,
    database: &str,
    kind: MetadataNodeKind,
) -> Result<Vec<MetadataNode>, CoreError> {
    match kind {
        MetadataNodeKind::Role => {
            let rows = client
                .query(
                    "SELECT rolname, CASE WHEN rolsuper THEN 'SUPERUSER' WHEN rolcanlogin THEN 'LOGIN' ELSE 'GROUP' END \
                     FROM pg_roles ORDER BY rolname",
                    &[],
                )
                .await
                .map_err(map_pg_error)?;
            Ok(rows
                .into_iter()
                .map(|row| {
                    let name: String = row.get(0);
                    let detail: String = row.get(1);
                    MetadataNode::leaf(
                        connection_id,
                        format!("db:{database}/role:{name}"),
                        name,
                        MetadataNodeKind::Role,
                        Some(database.to_string()),
                        None,
                        Some(detail),
                    )
                })
                .collect())
        }
        MetadataNodeKind::Extension => {
            let rows = client
                .query(
                    "SELECT extname, extversion FROM pg_extension ORDER BY extname",
                    &[],
                )
                .await
                .map_err(map_pg_error)?;
            Ok(rows
                .into_iter()
                .map(|row| {
                    let name: String = row.get(0);
                    let version: String = row.get(1);
                    MetadataNode::leaf(
                        connection_id,
                        format!("db:{database}/ext:{name}"),
                        name,
                        MetadataNodeKind::Extension,
                        Some(database.to_string()),
                        None,
                        Some(version),
                    )
                })
                .collect())
        }
        _ => Ok(Vec::new()),
    }
}

/// Retorna as pastas lazy de objetos pertencentes a um schema.
pub fn list_schema_folders(connection_id: Uuid, database: &str, schema: &str) -> Vec<MetadataNode> {
    let categories = [
        MetadataNodeKind::Table,
        MetadataNodeKind::View,
        MetadataNodeKind::MaterializedView,
        MetadataNodeKind::Sequence,
        MetadataNodeKind::Function,
        MetadataNodeKind::Procedure,
    ];

    categories
        .into_iter()
        .map(|kind| {
            MetadataNode::branch(
                connection_id,
                format!("db:{database}/sch:{schema}/cat:{kind:?}"),
                kind.plural_label(),
                MetadataNodeKind::Folder,
                Some(database.to_string()),
                Some(schema.to_string()),
                MetadataPath::Category {
                    database: database.to_string(),
                    schema: schema.to_string(),
                    kind,
                },
            )
        })
        .collect()
}

/// Lista objetos de uma categoria específica dentro de um schema.
pub async fn list_category_objects(
    client: &Client,
    connection_id: Uuid,
    database: &str,
    schema: &str,
    kind: MetadataNodeKind,
) -> Result<Vec<MetadataNode>, CoreError> {
    match kind {
        MetadataNodeKind::Table
        | MetadataNodeKind::View
        | MetadataNodeKind::MaterializedView
        | MetadataNodeKind::Sequence => {
            let relkinds: &[&str] = match kind {
                MetadataNodeKind::Table => &["r", "p"],
                MetadataNodeKind::View => &["v"],
                MetadataNodeKind::MaterializedView => &["m"],
                MetadataNodeKind::Sequence => &["S"],
                _ => unreachable!(),
            };
            let rows = client
                .query(
                    "SELECT c.relname \
                     FROM pg_class c \
                     JOIN pg_namespace n ON n.oid = c.relnamespace \
                     WHERE n.nspname = $1 AND c.relkind::text = ANY($2) \
                     ORDER BY c.relname",
                    &[&schema, &relkinds],
                )
                .await
                .map_err(map_pg_error)?;

            Ok(rows
                .into_iter()
                .map(|row| {
                    let name: String = row.get(0);
                    if matches!(
                        kind,
                        MetadataNodeKind::Table
                            | MetadataNodeKind::View
                            | MetadataNodeKind::MaterializedView
                    ) {
                        MetadataNode::branch(
                            connection_id,
                            format!("db:{database}/sch:{schema}/{kind:?}:{name}"),
                            name.clone(),
                            kind,
                            Some(database.to_string()),
                            Some(schema.to_string()),
                            MetadataPath::Table {
                                database: database.to_string(),
                                schema: schema.to_string(),
                                table: name,
                            },
                        )
                    } else {
                        MetadataNode::leaf(
                            connection_id,
                            format!("db:{database}/sch:{schema}/seq:{name}"),
                            name,
                            kind,
                            Some(database.to_string()),
                            Some(schema.to_string()),
                            None,
                        )
                    }
                })
                .collect())
        }
        MetadataNodeKind::Function | MetadataNodeKind::Procedure => {
            let prokind = if kind == MetadataNodeKind::Function {
                "f"
            } else {
                "p"
            };
            let rows = client
                .query(
                    "SELECT p.proname, pg_get_function_identity_arguments(p.oid) \
                     FROM pg_proc p \
                     JOIN pg_namespace n ON n.oid = p.pronamespace \
                     WHERE n.nspname = $1 AND p.prokind::text = $2 \
                     ORDER BY p.proname",
                    &[&schema, &prokind],
                )
                .await
                .map_err(map_pg_error)?;

            Ok(rows
                .into_iter()
                .map(|row| {
                    let name: String = row.get(0);
                    let args: String = row.get(1);
                    let display = format!("{name}({args})");
                    MetadataNode::leaf(
                        connection_id,
                        format!("db:{database}/sch:{schema}/{kind:?}:{display}"),
                        display,
                        kind,
                        Some(database.to_string()),
                        Some(schema.to_string()),
                        None,
                    )
                })
                .collect())
        }
        _ => Ok(Vec::new()),
    }
}

/// Lista colunas, índices, constraints (PK/FK/Unique/Check) e triggers de uma tabela/view.
pub async fn list_table_children(
    client: &Client,
    connection_id: Uuid,
    database: &str,
    schema: &str,
    table: &str,
) -> Result<Vec<MetadataNode>, CoreError> {
    let mut nodes = Vec::new();

    // Colunas via pg_catalog (muito mais rápido que information_schema em bancos grandes)
    let col_rows = client
        .query(
            "SELECT a.attname, t.typname, a.attnotnull \
             FROM pg_catalog.pg_attribute a \
             JOIN pg_catalog.pg_class c ON c.oid = a.attrelid \
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
             JOIN pg_catalog.pg_type t ON t.oid = a.atttypid \
             WHERE n.nspname = $1 AND c.relname = $2 \
               AND a.attnum > 0 AND NOT a.attisdropped \
             ORDER BY a.attnum",
            &[&schema, &table],
        )
        .await
        .map_err(map_pg_error)?;

    for row in col_rows {
        let name: String = row.get(0);
        let data_type: String = row.get(1);
        let not_null: bool = row.get(2);
        let detail = if not_null {
            format!("{data_type} NOT NULL")
        } else {
            data_type
        };
        nodes.push(MetadataNode::leaf(
            connection_id,
            format!("db:{database}/sch:{schema}/tbl:{table}/col:{name}"),
            name,
            MetadataNodeKind::Column,
            Some(database.to_string()),
            Some(schema.to_string()),
            Some(detail),
        ));
    }

    // Constraints (PK, FK, UNIQUE, CHECK)
    let con_rows = client
        .query(
            "SELECT con.conname, con.contype::text \
             FROM pg_constraint con \
             JOIN pg_class rel ON rel.oid = con.conrelid \
             JOIN pg_namespace nsp ON nsp.oid = rel.relnamespace \
             WHERE nsp.nspname = $1 AND rel.relname = $2 \
             ORDER BY con.contype, con.conname",
            &[&schema, &table],
        )
        .await
        .map_err(map_pg_error)?;

    for row in con_rows {
        let name: String = row.get(0);
        let contype: String = row.get(1);
        let (kind, detail) = match contype.as_str() {
            "p" => (MetadataNodeKind::PrimaryKey, "PRIMARY KEY"),
            "f" => (MetadataNodeKind::ForeignKey, "FOREIGN KEY"),
            "u" => (MetadataNodeKind::Constraint, "UNIQUE"),
            "c" => (MetadataNodeKind::Constraint, "CHECK"),
            _ => (MetadataNodeKind::Constraint, contype.as_str()),
        };
        nodes.push(MetadataNode::leaf(
            connection_id,
            format!("db:{database}/sch:{schema}/tbl:{table}/con:{name}"),
            name,
            kind,
            Some(database.to_string()),
            Some(schema.to_string()),
            Some(detail.to_string()),
        ));
    }

    // Índices
    let idx_rows = client
        .query(
            "SELECT ic.relname, ix.indisunique \
             FROM pg_index ix \
             JOIN pg_class tc ON tc.oid = ix.indrelid \
             JOIN pg_class ic ON ic.oid = ix.indexrelid \
             JOIN pg_namespace n ON n.oid = tc.relnamespace \
             WHERE n.nspname = $1 AND tc.relname = $2 \
             ORDER BY ic.relname",
            &[&schema, &table],
        )
        .await
        .map_err(map_pg_error)?;

    for row in idx_rows {
        let name: String = row.get(0);
        let is_unique: bool = row.get(1);
        let detail = if is_unique { "UNIQUE INDEX" } else { "INDEX" };
        nodes.push(MetadataNode::leaf(
            connection_id,
            format!("db:{database}/sch:{schema}/tbl:{table}/idx:{name}"),
            name,
            MetadataNodeKind::Index,
            Some(database.to_string()),
            Some(schema.to_string()),
            Some(detail.to_string()),
        ));
    }

    // Triggers
    let trg_rows = client
        .query(
            "SELECT t.tgname \
             FROM pg_trigger t \
             JOIN pg_class c ON c.oid = t.tgrelid \
             JOIN pg_namespace n ON n.oid = c.relnamespace \
             WHERE n.nspname = $1 AND c.relname = $2 AND NOT t.tgisinternal \
             ORDER BY t.tgname",
            &[&schema, &table],
        )
        .await
        .map_err(map_pg_error)?;

    for row in trg_rows {
        let name: String = row.get(0);
        nodes.push(MetadataNode::leaf(
            connection_id,
            format!("db:{database}/sch:{schema}/tbl:{table}/trg:{name}"),
            name,
            MetadataNodeKind::Trigger,
            Some(database.to_string()),
            Some(schema.to_string()),
            Some("TRIGGER".to_string()),
        ));
    }

    Ok(nodes)
}

/// Retorna as colunas que compõem a chave primária (PRIMARY KEY) de uma tabela, na ordem definida.
pub async fn fetch_primary_key_columns(
    client: &Client,
    schema: &str,
    table: &str,
) -> Result<Vec<String>, CoreError> {
    let rows = client
        .query(
            "SELECT a.attname \
             FROM pg_constraint con \
             JOIN pg_class rel ON rel.oid = con.conrelid \
             JOIN pg_namespace nsp ON nsp.oid = rel.relnamespace \
             JOIN unnest(con.conkey) WITH ORDINALITY AS k(attnum, ord) ON true \
             JOIN pg_attribute a ON a.attrelid = rel.oid AND a.attnum = k.attnum \
             WHERE nsp.nspname = $1 AND rel.relname = $2 AND con.contype = 'p' \
             ORDER BY k.ord",
            &[&schema, &table],
        )
        .await
        .map_err(map_pg_error)?;

    Ok(rows.into_iter().map(|row| row.get(0)).collect())
}

/// Retorna `(coluna, tipo)` diretamente de `pg_catalog` para evitar `client.prepare(sql)`.
pub async fn fetch_table_column_types(
    client: &Client,
    schema: &str,
    table: &str,
) -> Result<Vec<(String, String)>, CoreError> {
    let rows = client
        .query(
            "SELECT a.attname, t.typname \
             FROM pg_catalog.pg_attribute a \
             JOIN pg_catalog.pg_class c ON c.oid = a.attrelid \
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
             JOIN pg_catalog.pg_type t ON t.oid = a.atttypid \
             WHERE n.nspname = $1 AND c.relname = $2 \
               AND a.attnum > 0 AND NOT a.attisdropped \
             ORDER BY a.attnum",
            &[&schema, &table],
        )
        .await
        .map_err(map_pg_error)?;

    Ok(rows
        .into_iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect())
}

/// Carrega a estrutura completa de uma tabela (colunas, PK, FKs, índices e constraints).
pub async fn fetch_table_structure(
    client: &Client,
    database: &str,
    schema: &str,
    table: &str,
) -> Result<TableStructure, CoreError> {
    let pk_cols = fetch_primary_key_columns(client, schema, table).await?;

    let col_rows = client
        .query(
            "SELECT column_name, data_type, is_nullable, column_default \
             FROM information_schema.columns \
             WHERE table_schema = $1 AND table_name = $2 \
             ORDER BY ordinal_position",
            &[&schema, &table],
        )
        .await
        .map_err(map_pg_error)?;

    let columns: Vec<ColumnSpec> = col_rows
        .into_iter()
        .map(|row| {
            let name: String = row.get(0);
            let data_type: String = row.get(1);
            let is_nullable: String = row.get(2);
            let default_expr: Option<String> = row.get(3);
            let primary_key = pk_cols.contains(&name);
            ColumnSpec {
                name,
                data_type,
                not_null: is_nullable == "NO",
                default_expr,
                primary_key,
            }
        })
        .collect();

    let fk_rows = client
        .query(
            "SELECT con.conname, a.attname, nsp2.nspname, rel2.relname, a2.attname \
             FROM pg_constraint con \
             JOIN pg_class rel ON rel.oid = con.conrelid \
             JOIN pg_namespace nsp ON nsp.oid = rel.relnamespace \
             JOIN pg_attribute a ON a.attrelid = rel.oid AND a.attnum = con.conkey[1] \
             JOIN pg_class rel2 ON rel2.oid = con.confrelid \
             JOIN pg_namespace nsp2 ON nsp2.oid = rel2.relnamespace \
             JOIN pg_attribute a2 ON a2.attrelid = rel2.oid AND a2.attnum = con.confkey[1] \
             WHERE nsp.nspname = $1 AND rel.relname = $2 AND con.contype = 'f' \
             ORDER BY con.conname",
            &[&schema, &table],
        )
        .await
        .map_err(map_pg_error)?;

    let foreign_keys: Vec<ForeignKeySpec> = fk_rows
        .into_iter()
        .map(|row| ForeignKeySpec {
            name: row.get(0),
            column: row.get(1),
            ref_schema: row.get(2),
            ref_table: row.get(3),
            ref_column: row.get(4),
        })
        .collect();

    let idx_rows = client
        .query(
            "SELECT ic.relname, ix.indisunique, \
                    (SELECT string_agg(a.attname, ',' ORDER BY ord.n) \
                     FROM unnest(ix.indkey) WITH ORDINALITY AS ord(attnum, n) \
                     JOIN pg_attribute a ON a.attrelid = tc.oid AND a.attnum = ord.attnum) \
             FROM pg_index ix \
             JOIN pg_class tc ON tc.oid = ix.indrelid \
             JOIN pg_class ic ON ic.oid = ix.indexrelid \
             JOIN pg_namespace n ON n.oid = tc.relnamespace \
             WHERE n.nspname = $1 AND tc.relname = $2 AND NOT ix.indisprimary \
             ORDER BY ic.relname",
            &[&schema, &table],
        )
        .await
        .map_err(map_pg_error)?;

    let indexes: Vec<IndexSpec> = idx_rows
        .into_iter()
        .map(|row| {
            let col_csv: Option<String> = row.get(2);
            let columns = col_csv
                .unwrap_or_default()
                .split(',')
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
                .collect();
            IndexSpec {
                name: row.get(0),
                unique: row.get(1),
                columns,
            }
        })
        .collect();

    let con_rows = client
        .query(
            "SELECT con.conname, con.contype::text, pg_get_constraintdef(con.oid) \
             FROM pg_constraint con \
             JOIN pg_class rel ON rel.oid = con.conrelid \
             JOIN pg_namespace nsp ON nsp.oid = rel.relnamespace \
             WHERE nsp.nspname = $1 AND rel.relname = $2 AND con.contype IN ('u', 'c') \
             ORDER BY con.conname",
            &[&schema, &table],
        )
        .await
        .map_err(map_pg_error)?;

    let constraints: Vec<ConstraintSpec> = con_rows
        .into_iter()
        .map(|row| {
            let contype: String = row.get(1);
            ConstraintSpec {
                name: row.get(0),
                kind: if contype == "u" {
                    "UNIQUE".to_string()
                } else {
                    "CHECK".to_string()
                },
                definition: row.get(2),
            }
        })
        .collect();

    Ok(TableStructure {
        database: database.to_string(),
        schema: schema.to_string(),
        table: table.to_string(),
        is_new: false,
        columns,
        foreign_keys,
        indexes,
        constraints,
    })
}
