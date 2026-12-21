//! Núcleo independente de UI do RustDBeaver.
//!
//! Este crate define contratos de drivers, sessões assíncronas, capabilities,
//! cofre de credenciais, modelos de conexão, metadados, queries, histórico,
//! configurações persistíveis e o estado puro da aplicação (`AppState`).
//! Por diretriz arquitetural, não possui nenhuma dependência de GPUI.

pub mod capabilities;
pub mod connection;
pub mod ddl;
pub mod driver;
pub mod error;
pub mod grid;
pub mod metadata;
pub mod query;
pub mod security;
pub mod settings;
pub mod state;

pub use capabilities::DatabaseCapabilities;
pub use connection::{
    ConnectionFolder, ConnectionHistoryEntry, ConnectionProfile, ConnectionTestResult,
    ConnectionsConfig, DriverKind, SshTunnelConfig, SslMode,
};
pub use ddl::{
    ColumnSpec, ConstraintSpec, ForeignKeySpec, IndexSpec, TableStructure,
    generate_alter_table_ddl, generate_create_table_ddl, generate_drop_table_ddl,
};
pub use driver::{DatabaseDriver, DatabaseSession, DriverDescriptor, DriverRegistry};
pub use error::CoreError;
pub use grid::{
    PendingChanges, SortDirection, SortSpec, TablePageRequest, TablePageResult,
    build_postgres_mutations, format_row_as_csv, format_row_as_sql_insert, format_sql_literal,
    quote_pg_ident,
};
pub use metadata::{MetadataNode, MetadataNodeKind, MetadataPath};
pub use query::{
    CellValue, ColumnInfo, QueryHistoryConfig, QueryHistoryEntry, QueryMessage, QueryResultSet,
};
pub use security::{InMemorySecretStore, SecretStore};
pub use settings::{
    AppSettings, BOTTOM_PANEL_HEIGHT_MAX, BOTTOM_PANEL_HEIGHT_MIN, EDITOR_FONT_SIZE_MAX,
    EDITOR_FONT_SIZE_MIN, EditorSettings, LayoutSettings, SIDEBAR_WIDTH_MAX, SIDEBAR_WIDTH_MIN,
    ThemeMode,
};
pub use state::{AppState, BottomPanelTab, LogEntry, LogLevel, MAX_QUERY_HISTORY, WorkspaceTab};

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use async_trait::async_trait;
    use uuid::Uuid;

    use super::*;

    struct DummyDriver;

    #[async_trait]
    impl DatabaseDriver for DummyDriver {
        fn id(&self) -> &'static str {
            "dummy"
        }

        fn kind(&self) -> DriverKind {
            DriverKind::Sqlite
        }

        fn display_name(&self) -> &'static str {
            "Dummy SQLite"
        }

        fn default_port(&self) -> Option<u16> {
            None
        }

        fn capabilities(&self) -> DatabaseCapabilities {
            DatabaseCapabilities {
                supports_transactions: true,
                ..Default::default()
            }
        }

        async fn test_connection(
            &self,
            _profile: &ConnectionProfile,
            _password: Option<&str>,
        ) -> Result<ConnectionTestResult, CoreError> {
            Err(CoreError::NotImplemented("dummy".into()))
        }

        async fn connect(
            &self,
            _profile: &ConnectionProfile,
            _password: Option<&str>,
        ) -> Result<Arc<dyn DatabaseSession>, CoreError> {
            Err(CoreError::NotImplemented("dummy".into()))
        }
    }

    fn empty_state() -> AppState {
        AppState::new(
            AppSettings::default(),
            vec![],
            ConnectionsConfig::default(),
            QueryHistoryConfig::default(),
        )
    }

    #[test]
    fn settings_sanitize_clamps_invalid_values() {
        let mut settings = AppSettings::default();
        settings.layout.sidebar_width = 9999.0;
        settings.layout.bottom_panel_height = -10.0;
        settings.editor.font_size = 99;
        settings.editor.tab_size = 0;

        let sanitized = settings.sanitized();
        assert_eq!(sanitized.layout.sidebar_width, SIDEBAR_WIDTH_MAX);
        assert_eq!(sanitized.layout.bottom_panel_height, BOTTOM_PANEL_HEIGHT_MIN);
        assert_eq!(sanitized.editor.font_size, EDITOR_FONT_SIZE_MAX);
        assert_eq!(sanitized.editor.tab_size, EditorSettings::default().tab_size);
    }

    #[test]
    fn driver_registry_registers_and_lists_drivers() {
        let mut registry = DriverRegistry::new();
        registry.register(Arc::new(DummyDriver));

        assert!(registry.get("dummy").is_some());
        assert!(registry.get("missing").is_none());

        let list = registry.list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].display_name, "Dummy SQLite");
        assert!(list[0].capabilities.supports_transactions);
        assert!(!list[0].capabilities.supports_schemas);
    }

    #[test]
    fn connection_profile_validates_and_duplicates() {
        let mut profile = ConnectionProfile::new_postgres_default();
        assert!(profile.validate().is_ok());

        let copy = profile.duplicate();
        assert_ne!(copy.id, profile.id);
        assert!(copy.name.ends_with("(Cópia)"));

        profile.host = "   ".into();
        assert!(profile.validate().is_err());

        profile.host = "localhost".into();
        profile.port = Some(0);
        assert!(profile.validate().is_err());
    }

    #[test]
    fn app_state_manages_connections_filters_and_lazy_tree() {
        let mut state = empty_state();
        let mut p1 = ConnectionProfile::new_postgres_default();
        p1.name = "Produção".into();
        p1.favorite = true;
        let p2 = ConnectionProfile {
            id: Uuid::new_v4(),
            name: "Homologação".into(),
            ..ConnectionProfile::new_postgres_default()
        };

        let p1_id = p1.id;
        state.upsert_connection(p1);
        state.upsert_connection(p2.clone());
        assert_eq!(state.connections.len(), 2);

        state.toggle_favorites_only();
        assert_eq!(state.filtered_connections().len(), 1);
        state.toggle_favorites_only();

        state.set_navigator_filter("homolog".into());
        assert_eq!(state.filtered_connections().len(), 1);
        assert_eq!(state.filtered_connections()[0].id, p2.id);
        state.set_navigator_filter(String::new());

        state.mark_connecting(p1_id);
        assert!(state.connecting_ids.contains(&p1_id));
        state.mark_connected(p1_id, "PostgreSQL 16".into());
        assert!(state.connected_ids.contains(&p1_id));
        assert!(!state.connecting_ids.contains(&p1_id));

        let root = MetadataNode::branch(
            p1_id,
            "db:postgres",
            "postgres",
            MetadataNodeKind::Database,
            Some("postgres".into()),
            None,
            MetadataPath::Database {
                database: "postgres".into(),
            },
        );
        state.set_connection_roots(p1_id, vec![root]);
        state.set_node_loading(p1_id, "db:postgres", true);
        let child = MetadataNode::leaf(
            p1_id,
            "sch:public",
            "public",
            MetadataNodeKind::Schema,
            Some("postgres".into()),
            Some("public".into()),
            None,
        );
        state.set_node_children(p1_id, "db:postgres", vec![child]);

        let tree = state.navigator_trees.get(&p1_id).unwrap();
        assert!(tree[0].loaded);
        assert!(!tree[0].loading);
        assert!(tree[0].expanded);
        assert_eq!(tree[0].children.len(), 1);

        state.toggle_node_expanded(p1_id, "db:postgres");
        assert!(!state.navigator_trees.get(&p1_id).unwrap()[0].expanded);

        let removed = state.delete_connection(p1_id);
        assert!(removed.is_some());
        assert!(!state.connected_ids.contains(&p1_id));
        assert!(!state.navigator_trees.contains_key(&p1_id));
    }

    #[test]
    fn app_state_records_query_history_and_messages() {
        let mut state = empty_state();
        let profile = ConnectionProfile::new_postgres_default();
        let pid = profile.id;
        state.upsert_connection(profile);

        state.record_query_history(Some(pid), "SELECT 1".into(), 5, 1, true, None);
        assert_eq!(state.query_history.len(), 1);
        assert_eq!(state.query_history[0].connection_name, "PostgreSQL Local");

        state.push_message(false, "1 linha retornada");
        state.push_message(true, "erro de sintaxe");
        assert_eq!(state.messages.len(), 2);
        assert!(state.messages[1].is_error);

        state.clear_query_history();
        assert!(state.query_history.is_empty());
        state.clear_messages();
        assert!(state.messages.is_empty());
    }

    #[test]
    fn app_state_manages_tabs_safely() {
        let mut state = empty_state();
        assert_eq!(state.tabs.len(), 1);
        assert_eq!(state.active_tab_ref().unwrap().title(), "Boas-vindas");

        let idx1 = state.open_sql_tab();
        assert_eq!(idx1, 1);
        assert_eq!(state.active_tab_ref().unwrap().title(), "Script-1.sql");

        let idx2 = state.open_sql_tab();
        assert_eq!(idx2, 2);
        state.select_tab(1);
        assert_eq!(state.active_tab, 1);

        state.close_tab(0);
        assert_eq!(state.active_tab, 0);
        assert_eq!(state.active_tab_ref().unwrap().title(), "Script-1.sql");

        state.close_tab(0);
        state.close_tab(0);
        assert_eq!(state.tabs.len(), 1);
        assert_eq!(state.active_tab_ref().unwrap().title(), "Boas-vindas");
    }

    #[test]
    fn app_state_toggles_theme_and_panels_with_clamping() {
        let mut state = empty_state();
        assert_eq!(state.settings.theme, ThemeMode::Dark);
        state.toggle_theme();
        assert_eq!(state.settings.theme, ThemeMode::Light);

        state.toggle_sidebar();
        assert!(!state.settings.layout.sidebar_visible);
        state.set_sidebar_width(50.0);
        assert_eq!(state.settings.layout.sidebar_width, SIDEBAR_WIDTH_MIN);

        state.toggle_bottom_panel();
        assert!(!state.settings.layout.bottom_panel_visible);
        state.select_bottom_tab(BottomPanelTab::Messages);
        assert!(state.settings.layout.bottom_panel_visible);
        assert_eq!(
            state.settings.layout.active_bottom_tab,
            BottomPanelTab::Messages
        );

        state.set_bottom_panel_height(1000.0);
        assert_eq!(
            state.settings.layout.bottom_panel_height,
            BOTTOM_PANEL_HEIGHT_MAX
        );
    }

    #[test]
    fn app_state_clears_and_records_logs() {
        let mut state = empty_state();
        assert_eq!(state.logs.len(), 1);
        state.push_log(LogLevel::Warning, "test", "Aviso de teste");
        assert_eq!(state.logs.len(), 2);

        state.clear_logs();
        assert_eq!(state.logs.len(), 1);
        assert_eq!(state.logs[0].source, "logs");
    }

    #[test]
    fn in_memory_secret_store_roundtrip() {
        let store = InMemorySecretStore::new();
        let id = Uuid::new_v4();
        assert_eq!(store.get_password(id).unwrap(), None);
        store.set_password(id, "s3cr3t").unwrap();
        assert_eq!(store.get_password(id).unwrap().as_deref(), Some("s3cr3t"));
        store.delete_password(id).unwrap();
        assert_eq!(store.get_password(id).unwrap(), None);
    }

    #[test]
    fn grid_builds_mutations_and_rejects_updates_without_pk() {
        let cols = vec![
            ColumnInfo {
                name: "id".into(),
                type_name: "int4".into(),
            },
            ColumnInfo {
                name: "name".into(),
                type_name: "text".into(),
            },
        ];
        let rows = vec![vec![CellValue::Text("1".into()), CellValue::Text("Ada".into())]];
        let mut pending = PendingChanges::default();
        pending.stage_cell_edit(0, 1, CellValue::Text("O'Connor".into()));
        pending.stage_duplicate_row(vec![CellValue::Text("2".into()), CellValue::Null]);

        let no_pk = build_postgres_mutations("public", "users", &cols, &[], &rows, &pending);
        assert!(matches!(no_pk, Err(CoreError::Validation(_))));

        let sqls =
            build_postgres_mutations("public", "users", &cols, &["id".into()], &rows, &pending)
                .expect("deve gerar mutações");
        assert_eq!(sqls.len(), 2);
        assert!(sqls[0].contains("UPDATE \"public\".\"users\" SET \"name\" = 'O''Connor'"));
        assert!(sqls[0].contains("WHERE \"id\" = '1'"));
        assert!(sqls[1].contains("INSERT INTO \"public\".\"users\""));

        let csv = format_row_as_csv(&cols, &rows[0]);
        assert_eq!(csv, "id,name\n1,Ada");

        let insert_sql = format_row_as_sql_insert("public", "users", &cols, &rows[0]);
        assert_eq!(
            insert_sql,
            "INSERT INTO \"public\".\"users\" (\"id\", \"name\") VALUES ('1', 'Ada');"
        );
    }

    #[test]
    fn sort_spec_cycles_asc_desc_none() {
        let s1 = SortSpec::toggle_for_column(None, "name").unwrap();
        assert_eq!(s1.direction, SortDirection::Asc);
        let s2 = SortSpec::toggle_for_column(Some(&s1), "name").unwrap();
        assert_eq!(s2.direction, SortDirection::Desc);
        assert!(SortSpec::toggle_for_column(Some(&s2), "name").is_none());
    }

    #[test]
    fn ddl_generates_create_alter_and_flags_destructive() {
        let mut spec = TableStructure::new_empty("postgres".into(), "public".into(), "items".into());
        spec.columns.push(ColumnSpec {
            name: "title".into(),
            data_type: "text".into(),
            not_null: true,
            default_expr: None,
            primary_key: false,
        });
        spec.indexes.push(IndexSpec {
            name: "idx_items_title".into(),
            columns: vec!["title".into()],
            unique: false,
        });

        let create_stmts = generate_create_table_ddl(&spec).expect("CREATE DDL");
        assert_eq!(create_stmts.len(), 2);
        assert!(create_stmts[0].contains("CREATE TABLE \"public\".\"items\""));
        assert!(create_stmts[0].contains("PRIMARY KEY (\"id\")"));
        assert!(create_stmts[1].contains("CREATE INDEX \"idx_items_title\""));

        let mut draft = spec.clone();
        draft.columns.remove(1);
        draft.columns.push(ColumnSpec {
            name: "price".into(),
            data_type: "numeric(10,2)".into(),
            not_null: true,
            default_expr: Some("0".into()),
            primary_key: false,
        });
        let (alter_stmts, destructive) =
            generate_alter_table_ddl(&spec, &draft).expect("ALTER DDL");
        assert!(destructive);
        assert!(alter_stmts.iter().any(|s| s.contains("DROP COLUMN \"title\"")));
        assert!(alter_stmts.iter().any(|s| s.contains("ADD COLUMN \"price\"")));

        let drop_sql = generate_drop_table_ddl("public", "items");
        assert_eq!(drop_sql, "DROP TABLE \"public\".\"items\"");
    }
}
