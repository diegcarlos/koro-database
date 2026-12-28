//! Motor SQL do RustDBeaver (independente de GPUI).
//!
//! Fornece tokenização para syntax highlighting, divisão de múltiplas
//! instruções (com suporte a blocos `$$...$$`), formatação básica,
//! autocomplete/IntelliSense e utilitários de edição.

pub mod autocomplete;
pub mod editor_ops;
pub mod formatter;
pub mod lexer;
pub mod splitter;

pub use autocomplete::{
    CatalogHints, CompletionItem, CompletionKind, should_auto_trigger, suggest_completions,
    suggest_completions_for_dialect,
};
pub use editor_ops::{line_col_to_byte_offset, toggle_line_comment};
pub use formatter::format_sql;
pub use lexer::{SqlToken, TokenKind, is_keyword, tokenize_line};
pub use splitter::{SqlStatement, split_statements, statement_at_offset};

/// Dialetos SQL suportados pelo motor de análise e formatação.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SqlDialect {
    #[default]
    PostgreSql,
    Firebird,
    Sqlite,
    MySql,
    SqlServer,
    Oracle,
    Generic,
}

impl SqlDialect {
    /// Rótulo amigável exibido na barra e no popup de autocomplete.
    pub fn label(self) -> &'static str {
        match self {
            Self::PostgreSql => "PostgreSQL",
            Self::Firebird => "Firebird",
            Self::Sqlite => "SQLite",
            Self::MySql => "MySQL / MariaDB",
            Self::SqlServer => "SQL Server",
            Self::Oracle => "Oracle",
            Self::Generic => "SQL",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lexer_classifies_sql_tokens_correctly() {
        let tokens = tokenize_line(
            "SELECT count(id), 'a;b', 42 -- nota",
            SqlDialect::PostgreSql,
        );
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::Keyword && t.text == "SELECT")
        );
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::Function && t.text == "count")
        );
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::String && t.text == "'a;b'")
        );
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::Number && t.text == "42")
        );
        assert!(
            tokens
                .iter()
                .any(|t| t.kind == TokenKind::Comment && t.text == "-- nota")
        );
    }

    #[test]
    fn splitter_respects_strings_comments_and_dollar_quotes() {
        let sql = "SELECT 'a;b'; -- ; ignorado\nCREATE FUNCTION f() AS $$ BEGIN SELECT 1; END; $$ LANGUAGE plpgsql; SELECT 2;";
        let stmts = split_statements(sql);
        assert_eq!(stmts.len(), 3);
        assert_eq!(stmts[0].text, "SELECT 'a;b'");
        assert!(stmts[1].text.contains("$$ BEGIN SELECT 1; END; $$"));
        assert_eq!(stmts[2].text, "SELECT 2");
    }

    #[test]
    fn statement_at_offset_selects_expected_query() {
        let sql = "SELECT 1; SELECT 2; SELECT 3;";
        let stmt = statement_at_offset(sql, 12).expect("deve encontrar instrução");
        assert_eq!(stmt.text, "SELECT 2");

        let multiline = "SELECT * FROM a;\nSELECT * FROM b;";
        let stmt2 = statement_at_offset(multiline, multiline.len()).expect("linha 2");
        assert_eq!(stmt2.text, "SELECT * FROM b");

        let blank_delim = "SELECT * FROM a\n\nSELECT * FROM b";
        let stmt_a = statement_at_offset(blank_delim, 5).expect("bloco 1");
        let stmt_b = statement_at_offset(blank_delim, blank_delim.len()).expect("bloco 2");
        assert_eq!(stmt_a.text, "SELECT * FROM a");
        assert_eq!(stmt_b.text, "SELECT * FROM b");
    }

    #[test]
    fn formatter_uppercases_keywords_and_breaks_clauses() {
        let raw = "select id, name from users left join orders on orders.user_id = users.id where active = true limit 10;";
        let formatted = format_sql(raw);
        assert!(formatted.contains("SELECT id, name\nFROM users\nLEFT JOIN orders"));
        assert!(formatted.contains("\nWHERE active = TRUE\nLIMIT 10;"));
    }

    #[test]
    fn autocomplete_prioritizes_catalog_and_matches_keywords() {
        let catalog = CatalogHints {
            schemas: vec!["public".into()],
            tables: vec!["users".into(), "user_roles".into()],
            columns: vec![("user_id".into(), "int4".into())],
            ..CatalogHints::default()
        };
        let suggestions = suggest_completions("SELECT * FROM us", 16, &catalog);
        assert!(
            suggestions
                .iter()
                .any(|s| s.kind == CompletionKind::Table && s.label == "users")
        );

        let kw = suggest_completions("sel", 3, &CatalogHints::default());
        assert!(
            kw.iter()
                .any(|s| s.kind == CompletionKind::Keyword && s.label == "SELECT")
        );
    }

    #[test]
    fn autocomplete_resolves_schema_table_and_alias_dot_notation() {
        let mut catalog = CatalogHints {
            schemas: vec!["public".into(), "audit".into()],
            tables: vec!["users".into(), "orders".into(), "logs".into()],
            columns: vec![
                ("id".into(), "int4".into()),
                ("email".into(), "text".into()),
                ("action".into(), "text".into()),
            ],
            ..CatalogHints::default()
        };
        catalog
            .schema_tables
            .insert("public".into(), vec!["users".into(), "orders".into()]);
        catalog
            .schema_tables
            .insert("audit".into(), vec!["logs".into()]);
        catalog.table_columns.insert(
            "users".into(),
            vec![
                ("id".into(), "int4".into()),
                ("email".into(), "text".into()),
            ],
        );
        catalog
            .table_columns
            .insert("logs".into(), vec![("action".into(), "text".into())]);

        let by_schema = suggest_completions_for_dialect(
            "SELECT * FROM audit.",
            20,
            &catalog,
            SqlDialect::PostgreSql,
        );
        assert_eq!(by_schema.len(), 1);
        assert_eq!(by_schema[0].kind, CompletionKind::Table);
        assert_eq!(by_schema[0].label, "logs");

        let by_table = suggest_completions_for_dialect(
            "SELECT users.em FROM users",
            15,
            &catalog,
            SqlDialect::PostgreSql,
        );
        assert_eq!(by_table.len(), 1);
        assert_eq!(by_table[0].kind, CompletionKind::Column);
        assert_eq!(by_table[0].label, "email");

        let by_alias = suggest_completions_for_dialect(
            "SELECT u. FROM public.users u",
            9,
            &catalog,
            SqlDialect::PostgreSql,
        );
        assert!(by_alias.iter().any(|s| s.label == "id"));
        assert!(by_alias.iter().any(|s| s.label == "email"));
        assert!(!by_alias.iter().any(|s| s.label == "action"));

        let unknown_dot = suggest_completions_for_dialect(
            "SELECT nonexistent.",
            19,
            &catalog,
            SqlDialect::PostgreSql,
        );
        assert!(unknown_dot.is_empty());
    }

    #[test]
    fn autocomplete_adapts_keywords_and_snippets_to_dialect() {
        let empty = CatalogHints::default();

        let pg = suggest_completions_for_dialect("ILI", 3, &empty, SqlDialect::PostgreSql);
        assert!(pg.iter().any(|s| s.label == "ILIKE"));

        let fb = suggest_completions_for_dialect("GEN_", 4, &empty, SqlDialect::Firebird);
        assert!(fb.iter().any(|s| s.label == "GEN_ID()"));

        let mssql = suggest_completions_for_dialect("GETD", 4, &empty, SqlDialect::SqlServer);
        assert!(mssql.iter().any(|s| s.label == "GETDATE()"));

        let oracle = suggest_completions_for_dialect("NVL", 3, &empty, SqlDialect::Oracle);
        assert!(oracle.iter().any(|s| s.label == "NVL()"));

        let mysql = suggest_completions_for_dialect("IFNU", 4, &empty, SqlDialect::MySql);
        assert!(mysql.iter().any(|s| s.label == "IFNULL()"));

        let sqlite = suggest_completions_for_dialect("PRAG", 4, &empty, SqlDialect::Sqlite);
        assert!(sqlite.iter().any(|s| s.label == "PRAGMA"));

        let fb_sel = suggest_completions_for_dialect("sel", 3, &empty, SqlDialect::Firebird);
        assert!(
            fb_sel
                .iter()
                .any(|s| s.kind == CompletionKind::Snippet && s.insert_text.contains("FIRST"))
        );

        let ora_sel = suggest_completions_for_dialect("sel", 3, &empty, SqlDialect::Oracle);
        assert!(ora_sel.iter().any(|s| s.kind == CompletionKind::Snippet && s.insert_text.contains("FETCH FIRST")));
    }

    #[test]
    fn auto_trigger_ignores_spaces_strings_and_comments() {
        assert!(should_auto_trigger("SELECT u", 8));
        assert!(should_auto_trigger("SELECT u.", 9));
        assert!(should_auto_trigger("SELECT * FROM \"", 15));
        assert!(!should_auto_trigger("SELECT ", 7));
        assert!(!should_auto_trigger("SELECT 'abc", 11));
        assert!(!should_auto_trigger("SELECT 1 -- abc", 15));
    }

    #[test]
    fn quoted_from_and_select_context_return_only_relevant_items() {
        let mut catalog = CatalogHints {
            schemas: vec!["public".into()],
            tables: vec!["Acessos".into(), "Usuarios".into()],
            columns: vec![("id".into(), "int4".into()), ("nome".into(), "text".into())],
            ..CatalogHints::default()
        };
        catalog
            .schema_tables
            .insert("public".into(), vec!["Acessos".into(), "Usuarios".into()]);
        catalog.table_columns.insert(
            "acessos".into(),
            vec![("id".into(), "int4".into()), ("nome".into(), "text".into())],
        );

        let sql_from = "SELECT * FROM \"\" LIMIT 100;";
        let from_items =
            suggest_completions_for_dialect(sql_from, 15, &catalog, SqlDialect::PostgreSql);
        assert!(
            from_items
                .iter()
                .any(|i| i.kind == CompletionKind::Table && i.label == "Acessos")
        );
        assert!(!from_items.iter().any(|i| i.kind == CompletionKind::Snippet));
        assert!(!from_items.iter().any(|i| i.label == "ILIKE"));

        let sql_select = "SELECT  FROM \"Acessos\"";
        let select_items =
            suggest_completions_for_dialect(sql_select, 7, &catalog, SqlDialect::PostgreSql);
        assert_eq!(select_items[0].kind, CompletionKind::Column);
        assert_eq!(select_items[0].label, "id");
        assert!(
            !select_items
                .iter()
                .any(|i| i.kind == CompletionKind::Snippet)
        );
    }

    #[test]
    fn toggle_line_comment_adds_and_removes_prefix() {
        let commented = toggle_line_comment("SELECT 1;\nSELECT 2;", 1);
        assert_eq!(commented, "SELECT 1;\n-- SELECT 2;");
        let uncommented = toggle_line_comment(&commented, 1);
        assert_eq!(uncommented, "SELECT 1;\nSELECT 2;");
    }
}
