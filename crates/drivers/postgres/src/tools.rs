use std::collections::{BTreeMap, BTreeSet};

use rust_dbeaver_core::{
    ActiveSessionInfo, CoreError, DatabaseRole, DatabaseStatInfo, ErdColumnInfo, ErdDiagram,
    ErdRelation, ErdTableNode, ExecutionPlan, LockInfo, MonitoringSnapshot, ObjectGrant,
    RolesSnapshot, auto_layout_erd, parse_postgres_explain_json,
};
use tokio_postgres::{Client, SimpleQueryMessage};

use crate::connection::map_pg_error;

/// Executa `EXPLAIN (FORMAT JSON)` ou `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)` no PostgreSQL.
pub async fn explain_query(
    client: &Client,
    sql: &str,
    analyze: bool,
) -> Result<ExecutionPlan, CoreError> {
    let trimmed = sql.trim().trim_end_matches(';').trim();
    if trimmed.is_empty() {
        return Err(CoreError::Validation(
            "Informe uma consulta SQL para executar EXPLAIN.".into(),
        ));
    }

    let explain_sql = if analyze {
        format!("EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON) {trimmed}")
    } else {
        format!("EXPLAIN (FORMAT JSON) {trimmed}")
    };

    let messages = client
        .simple_query(&explain_sql)
        .await
        .map_err(map_pg_error)?;

    let mut json_buf = String::new();
    for msg in messages {
        if let SimpleQueryMessage::Row(row) = msg {
            if let Some(chunk) = row.get(0) {
                if !json_buf.is_empty() {
                    json_buf.push('\n');
                }
                json_buf.push_str(chunk);
            }
        }
    }

    parse_postgres_explain_json(trimmed, analyze, &json_buf)
}

/// Coleta sessões ativas, locks e estatísticas agregadas do servidor PostgreSQL.
pub async fn fetch_monitoring_snapshot(
    client: &Client,
    server_version: &str,
) -> Result<MonitoringSnapshot, CoreError> {
    let session_rows = client
        .query(
            "SELECT
                pid,
                COALESCE(usename, '')::text,
                COALESCE(datname, '')::text,
                COALESCE(host(client_addr), '')::text,
                COALESCE(state, '')::text,
                COALESCE(wait_event, '')::text,
                COALESCE((EXTRACT(EPOCH FROM (now() - query_start)) * 1000)::bigint, 0),
                COALESCE(query, '')::text
             FROM pg_stat_activity
             ORDER BY pid ASC
             LIMIT 200",
            &[],
        )
        .await
        .map_err(map_pg_error)?;

    let sessions = session_rows
        .into_iter()
        .map(|row| ActiveSessionInfo {
            pid: row.get(0),
            user: row.get(1),
            database: row.get(2),
            client_addr: row.get(3),
            state: row.get(4),
            wait_event: row.get(5),
            duration_ms: row.get(6),
            query: row.get(7),
        })
        .collect();

    let lock_rows = client
        .query(
            "SELECT
                l.pid,
                COALESCE(l.locktype, '')::text,
                COALESCE(c.relname, '')::text,
                COALESCE(l.mode, '')::text,
                COALESCE(l.granted, false),
                COALESCE(a.query, '')::text
             FROM pg_locks l
             LEFT JOIN pg_class c ON c.oid = l.relation
             LEFT JOIN pg_stat_activity a ON a.pid = l.pid
             ORDER BY l.granted ASC, l.pid ASC
             LIMIT 200",
            &[],
        )
        .await
        .map_err(map_pg_error)?;

    let locks = lock_rows
        .into_iter()
        .map(|row| LockInfo {
            pid: row.get(0),
            lock_type: row.get(1),
            relation: row.get(2),
            mode: row.get(3),
            granted: row.get(4),
            query: row.get(5),
        })
        .collect();

    let stat_rows = client
        .query(
            "SELECT
                COALESCE(datname, '')::text,
                COALESCE(numbackends, 0)::bigint,
                COALESCE(xact_commit, 0)::bigint,
                COALESCE(xact_rollback, 0)::bigint,
                COALESCE(blks_hit, 0)::bigint,
                COALESCE(blks_read, 0)::bigint,
                COALESCE(pg_database_size(datname), 0)::bigint
             FROM pg_stat_database
             WHERE datname IS NOT NULL
             ORDER BY datname ASC",
            &[],
        )
        .await
        .map_err(map_pg_error)?;

    let db_stats = stat_rows
        .into_iter()
        .map(|row| {
            let blks_hit: i64 = row.get(4);
            let blks_read: i64 = row.get(5);
            let total = blks_hit + blks_read;
            let cache_hit_ratio = if total > 0 {
                (blks_hit as f64 / total as f64) * 100.0
            } else {
                100.0
            };
            DatabaseStatInfo {
                database: row.get(0),
                num_backends: row.get(1),
                xact_commit: row.get(2),
                xact_rollback: row.get(3),
                blks_hit,
                blks_read,
                cache_hit_ratio,
                size_bytes: row.get(6),
            }
        })
        .collect();

    Ok(MonitoringSnapshot {
        server_version: server_version.to_string(),
        sessions,
        locks,
        db_stats,
    })
}

/// Cancela ou encerra uma sessão backend PostgreSQL pelo PID.
pub async fn control_session_backend(
    client: &Client,
    pid: i32,
    terminate: bool,
) -> Result<bool, CoreError> {
    let sql = if terminate {
        "SELECT COALESCE(pg_terminate_backend($1), false)"
    } else {
        "SELECT COALESCE(pg_cancel_backend($1), false)"
    };
    let row = client.query_one(sql, &[&pid]).await.map_err(map_pg_error)?;
    Ok(row.get(0))
}

/// Extrai tabelas, colunas, chaves primárias e estrangeiras de um schema para o diagrama ER.
pub async fn fetch_schema_erd(
    client: &Client,
    database: &str,
    schema: &str,
) -> Result<ErdDiagram, CoreError> {
    let col_rows = client
        .query(
            "SELECT
                c.table_name::text,
                c.column_name::text,
                c.data_type::text,
                (c.is_nullable = 'YES')
             FROM information_schema.columns c
             JOIN information_schema.tables t
               ON t.table_schema = c.table_schema AND t.table_name = c.table_name
             WHERE c.table_schema = $1
               AND t.table_type = 'BASE TABLE'
             ORDER BY c.table_name ASC, c.ordinal_position ASC",
            &[&schema],
        )
        .await
        .map_err(map_pg_error)?;

    let pk_rows = client
        .query(
            "SELECT
                cls.relname::text,
                att.attname::text
             FROM pg_constraint con
             JOIN pg_class cls ON cls.oid = con.conrelid
             JOIN pg_namespace ns ON ns.oid = cls.relnamespace
             JOIN unnest(con.conkey) AS cols(attnum) ON true
             JOIN pg_attribute att ON att.attrelid = cls.oid AND att.attnum = cols.attnum
             WHERE ns.nspname = $1
               AND con.contype = 'p'",
            &[&schema],
        )
        .await
        .map_err(map_pg_error)?;

    let mut pk_set: BTreeSet<(String, String)> = BTreeSet::new();
    for row in pk_rows {
        let tbl: String = row.get(0);
        let col: String = row.get(1);
        pk_set.insert((tbl, col));
    }

    let fk_rows = client
        .query(
            "SELECT
                con.conname::text,
                src_cls.relname::text,
                src_att.attname::text,
                tgt_cls.relname::text,
                tgt_att.attname::text
             FROM pg_constraint con
             JOIN pg_class src_cls ON src_cls.oid = con.conrelid
             JOIN pg_namespace src_ns ON src_ns.oid = src_cls.relnamespace
             JOIN pg_class tgt_cls ON tgt_cls.oid = con.confrelid
             JOIN unnest(con.conkey, con.confkey) AS pairs(src_attnum, tgt_attnum) ON true
             JOIN pg_attribute src_att ON src_att.attrelid = src_cls.oid AND src_att.attnum = pairs.src_attnum
             JOIN pg_attribute tgt_att ON tgt_att.attrelid = tgt_cls.oid AND tgt_att.attnum = pairs.tgt_attnum
             WHERE src_ns.nspname = $1
               AND con.contype = 'f'
             ORDER BY src_cls.relname ASC, con.conname ASC",
            &[&schema],
        )
        .await
        .map_err(map_pg_error)?;

    let mut fk_set: BTreeSet<(String, String)> = BTreeSet::new();
    let mut relations = Vec::new();
    for row in fk_rows {
        let name: String = row.get(0);
        let src_table: String = row.get(1);
        let src_col: String = row.get(2);
        let tgt_table: String = row.get(3);
        let tgt_col: String = row.get(4);
        fk_set.insert((src_table.clone(), src_col.clone()));
        relations.push(ErdRelation {
            name,
            source_table: src_table,
            source_column: src_col,
            target_table: tgt_table,
            target_column: tgt_col,
        });
    }

    let mut tables_map: BTreeMap<String, Vec<ErdColumnInfo>> = BTreeMap::new();
    for row in col_rows {
        let tbl: String = row.get(0);
        let col: String = row.get(1);
        let data_type: String = row.get(2);
        let nullable: bool = row.get(3);
        let is_pk = pk_set.contains(&(tbl.clone(), col.clone()));
        let is_fk = fk_set.contains(&(tbl.clone(), col.clone()));
        tables_map.entry(tbl).or_default().push(ErdColumnInfo {
            name: col,
            data_type,
            is_pk,
            is_fk,
            nullable,
        });
    }

    let tables = tables_map
        .into_iter()
        .map(|(name, columns)| ErdTableNode {
            name,
            x: 0.0,
            y: 0.0,
            columns,
        })
        .collect();

    let mut diagram = ErdDiagram {
        database: database.to_string(),
        schema: schema.to_string(),
        tables,
        relations,
        zoom: 1.0,
        pan_x: 0.0,
        pan_y: 0.0,
    };
    auto_layout_erd(&mut diagram);
    Ok(diagram)
}

/// Lista roles/usuários, associações e privilégios de tabela no PostgreSQL.
pub async fn fetch_roles_snapshot(client: &Client) -> Result<RolesSnapshot, CoreError> {
    let role_rows = client
        .query(
            "SELECT
                r.rolname::text,
                r.rolsuper,
                r.rolcanlogin,
                r.rolcreatedb,
                r.rolcreaterole,
                COALESCE(string_agg(p.rolname, ','), '')::text
             FROM pg_roles r
             LEFT JOIN pg_auth_members m ON m.member = r.oid
             LEFT JOIN pg_roles p ON p.oid = m.roleid
             GROUP BY r.oid, r.rolname, r.rolsuper, r.rolcanlogin, r.rolcreatedb, r.rolcreaterole
             ORDER BY r.rolname ASC",
            &[],
        )
        .await
        .map_err(map_pg_error)?;

    let roles = role_rows
        .into_iter()
        .map(|row| {
            let members_raw: String = row.get(5);
            let member_of = if members_raw.is_empty() {
                Vec::new()
            } else {
                members_raw.split(',').map(ToOwned::to_owned).collect()
            };
            DatabaseRole {
                name: row.get(0),
                is_superuser: row.get(1),
                can_login: row.get(2),
                can_create_db: row.get(3),
                can_create_role: row.get(4),
                member_of,
            }
        })
        .collect();

    let grant_rows = client
        .query(
            "SELECT
                grantee::text,
                table_schema::text,
                table_name::text,
                privilege_type::text,
                (is_grantable = 'YES')
             FROM information_schema.role_table_grants
             WHERE table_schema NOT IN ('pg_catalog', 'information_schema')
             ORDER BY table_schema ASC, table_name ASC, grantee ASC
             LIMIT 300",
            &[],
        )
        .await
        .map_err(map_pg_error)?;

    let grants = grant_rows
        .into_iter()
        .map(|row| ObjectGrant {
            grantee: row.get(0),
            schema: row.get(1),
            object_name: row.get(2),
            privilege: row.get(3),
            is_grantable: row.get(4),
        })
        .collect();

    Ok(RolesSnapshot { roles, grants })
}
